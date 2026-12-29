#![windows_subsystem = "windows"]

mod auth;
mod credentials;
mod i18n;
mod library;
mod qr;
mod scramble;
mod tray;

use i18n::Language;

gpui::actions!(musicx, [Quit, PasteScreenshot]);

use gpui::{
    App, Bounds, Context, FontWeight, TitlebarOptions, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowOptions, div, prelude::*,
    px, rgb, rgba, size, svg,
};
use std::time::Instant;
use windows::{
    Foundation::TypedEventHandler,
    UI::ViewManagement::{UIColorType, UISettings},
};

struct Login {
    language: Language,
    scramble: Option<scramble::Scramble>,
    theme_changed: Option<Instant>,
    colors: Option<UISettings>,
    app_id: u64,
    state: State,
    task: Option<gpui::Task<()>>,
    qr_focus: gpui::FocusHandle,
}

enum State {
    Ready,
    Qr(qr::Status),
    Waiting,
    Preparing {
        started: Instant,
        profile_loaded: bool,
    },
    SignedIn(auth::Session, library::Library),
    Failed {
        error: auth::Error,
        restoring: bool,
    },
}

fn system_colors(cx: &mut Context<Login>) -> Option<UISettings> {
    let settings = UISettings::new().ok()?;
    let (tx, rx) = async_channel::bounded(1);
    // Windows delivers color changes off the UI thread.
    let handler = TypedEventHandler::new(move |_, _| {
        let _ = tx.try_send(());
        Ok(())
    });
    if let Ok(token) = settings.ColorValuesChanged(&handler) {
        let source = settings.clone();
        cx.on_release(move |_, _| {
            let _ = source.RemoveColorValuesChanged(token);
        })
        .detach();
        cx.spawn(async move |view, cx| {
            while rx.recv().await.is_ok() {
                if view.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }
    Some(settings)
}

fn titlebar(maximized: bool, dark: bool) -> impl IntoElement {
    use WindowControlArea::{Close, Drag, Max, Min};
    let control = |area, glyph: &'static str| {
        div()
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family("Segoe Fluent Icons")
            .text_size(px(10.))
            .window_control_area(area)
            .hover(move |s| {
                if area == Close {
                    s.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff))
                } else {
                    s.bg(rgba(if dark { 0xffffff16 } else { 0x00000010 }))
                }
            })
            .child(glyph)
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(32.))
        .flex()
        .child(div().flex_1().h_full().window_control_area(Drag))
        .child(control(Min, "\u{e921}"))
        .child(control(
            Max,
            if maximized { "\u{e923}" } else { "\u{e922}" },
        ))
        .child(control(Close, "\u{e8bb}"))
}

impl Login {
    fn paste_screenshot(&mut self, cx: &mut Context<Self>) {
        let State::Qr(status) = &self.state else {
            return;
        };
        if *status == qr::Status::Checking {
            return;
        }
        self.state = State::Qr(qr::Status::Checking);
        let clipboard = cx.read_from_clipboard_async();
        self.task = Some(cx.spawn(async move |view, cx| {
            let item = clipboard.await.ok().flatten();
            let status = smol::unblock(move || qr::check(item)).await;
            let _ = view.update(cx, |this, cx| {
                this.state = State::Qr(status);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn start(&mut self, dark: bool, cx: &mut Context<Self>) {
        let app = self.app_id;
        let language = self.language;
        self.state = State::Waiting;
        self.task = Some(cx.spawn(async move |view, cx| {
            let result = async {
                let attempt = auth::Attempt::start(app, language, dark).await?;
                view.update(cx, |_, cx| cx.open_url(attempt.url.as_str()))
                    .map_err(|_| auth::Error::Denied)?;
                attempt.wait(language.strings().reply).await
            }
            .await;
            let _ = view.update(cx, |this, cx| match result {
                Ok(code) => this.check(Some(code), cx),
                Err(error) => {
                    this.state = State::Failed {
                        error,
                        restoring: false,
                    };
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn check(&mut self, code: Option<auth::Code>, cx: &mut Context<Self>) {
        let app = self.app_id;
        let restoring = code.is_none();
        self.state = State::Preparing {
            started: Instant::now(),
            profile_loaded: false,
        };
        self.task = Some(cx.spawn(async move |view, cx| {
            let result = smol::unblock(move || auth::sign_in(app, code)).await;
            let result = match result {
                Ok(Some(session)) => {
                    let _ = view.update(cx, |this, cx| {
                        if let State::Preparing { profile_loaded, .. } = &mut this.state {
                            *profile_loaded = true;
                            cx.notify();
                        }
                    });
                    let deadline = Instant::now() + session.renew_after;
                    let (session, library) = smol::unblock(move || {
                        let library = library::prepare(&session);
                        (session, library)
                    })
                    .await;
                    let _ = view.update(cx, |this, cx| {
                        let delay = deadline.saturating_duration_since(Instant::now());
                        this.task = Some(cx.spawn(async move |view, cx| {
                            smol::Timer::after(delay).await;
                            let _ = view.update(cx, |this, cx| this.check(None, cx));
                        }));
                        this.state = State::SignedIn(session, library);
                        cx.notify();
                    });
                    return;
                }
                Ok(None) => State::Ready,
                Err(error) => State::Failed { error, restoring },
            };
            let _ = view.update(cx, |this, cx| {
                this.state = result;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        // Dropping the waiting task releases both callback sockets.
        self.task = None;
        self.state = if matches!(self.state, State::Waiting) {
            State::Ready
        } else {
            match credentials::clear(self.app_id) {
                Ok(()) => State::Ready,
                Err(error) => State::Failed {
                    error,
                    restoring: true,
                },
            }
        };
        cx.notify();
    }

    fn content(
        &self,
        dark: bool,
        maximized: bool,
        frame: Option<scramble::Frame>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let text = self.language.strings();
        let animated = |label| scramble::label(label, frame);
        let shade = if dark {
            UIColorType::AccentLight2
        } else {
            UIColorType::AccentDark1
        };
        let accent = self
            .colors
            .as_ref()
            .and_then(|settings| settings.GetColorValue(shade).ok())
            .map(|c| rgb(u32::from_be_bytes([0, c.R, c.G, c.B])))
            .unwrap_or_else(|| rgb(if dark { 0x82ccff } else { 0x005fb8 }));
        let secondary = rgb(if dark { 0xc7c7c7 } else { 0x565656 });
        let surface = rgba(if dark { 0xffffff0e } else { 0xffffffb0 });
        let link = |label: &'static str| {
            div()
                .cursor_pointer()
                .text_color(accent)
                .hover(|s| s.underline())
                .child(animated(label))
        };
        let button = |label: &'static str, primary: bool| {
            div()
                .flex()
                .w_full()
                .h(px(36.))
                .justify_center()
                .items_center()
                .rounded(px(5.))
                .bg(surface)
                .when(primary, |s| {
                    s.bg(accent)
                        .text_color(rgb(if dark { 0x101010 } else { 0xffffff }))
                })
                .border_1()
                .border_color(rgba(if dark { 0xffffff14 } else { 0x00000020 }))
                .cursor_pointer()
                .hover(|s| {
                    if primary {
                        s.bg(accent.opacity(0.9))
                    } else {
                        s.bg(rgba(if dark { 0xffffff1a } else { 0xffffffff }))
                    }
                })
                .child(animated(label))
        };

        use auth::Error;
        let message = match &self.state {
            State::Ready => text.intro,
            State::Qr(status) => match status {
                qr::Status::Ready => text.qr_hint,
                qr::Status::Checking => text.qr_checking,
                qr::Status::NoImage => text.qr_no_image,
                qr::Status::Invalid => text.qr_invalid,
                qr::Status::NotFound => text.qr_missing,
                qr::Status::Found => text.qr_separate,
            },
            State::Waiting => text.waiting,
            State::Preparing { profile_loaded, .. } => {
                if *profile_loaded {
                    text.media
                } else {
                    text.profile
                }
            }
            State::SignedIn(_, library) => match &library.tracks {
                Ok(tracks) if tracks.is_empty() => text.empty,
                Ok(_) => text.tracks,
                Err(library::TrackError::Unsupported) => text.unsupported,
                Err(library::TrackError::Restricted) => text.restricted,
                Err(library::TrackError::Unavailable) => text.unavailable,
            },
            State::Failed { error, .. } => match error {
                Error::Port => text.port,
                Error::Timeout => text.timeout,
                Error::Denied => text.denied,
                Error::Network => text.network,
                Error::Invalid => text.invalid,
                Error::Storage => text.storage,
            },
        };
        let card = div()
            .w(px(368.))
            .px(px(30.))
            .py(px(30.))
            .flex()
            .flex_col()
            .items_center()
            .rounded(px(10.))
            .border_1()
            .border_color(rgba(0x00000015))
            .bg(surface)
            .child(match &self.state {
                State::SignedIn(_, library) => match &library.avatar {
                    Some(photo) => gpui::img(photo.clone())
                        .size(px(80.))
                        .rounded_full()
                        .into_any_element(),
                    None => div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(80.))
                        .rounded_full()
                        .bg(surface)
                        .font_family("Segoe Fluent Icons")
                        .text_size(px(32.))
                        .text_color(accent)
                        .child("\u{e77b}")
                        .into_any_element(),
                },
                _ => svg()
                    .data(include_bytes!("vk.svg"))
                    .size(px(64.))
                    .text_color(rgb(0x0077ff))
                    .into_any_element(),
            })
            .child(
                div()
                    .mt(px(20.))
                    .text_center()
                    .text_size(px(22.))
                    .line_height(px(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(match &self.state {
                        State::Preparing { .. } => animated(text.preparing),
                        State::Qr(qr::Status::Found) => animated(text.qr_found),
                        State::Qr(_) => animated(text.qr_check),
                        State::SignedIn(session, _) => div()
                            .max_w(px(300.))
                            .truncate()
                            .child(session.name.clone())
                            .into_any_element(),
                        _ => animated(text.title),
                    }),
            )
            .child(
                div()
                    .mt(px(8.))
                    .text_center()
                    .text_color(secondary)
                    .child(animated(message)),
            );
        let card = match &self.state {
            State::Qr(status) => card
                .child(
                    div()
                        .id("paste-screenshot")
                        .mt(px(20.))
                        .w_full()
                        .h(px(96.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .rounded(px(6.))
                        .bg(surface)
                        .child(
                            div()
                                .font_family("Segoe Fluent Icons")
                                .text_size(px(24.))
                                .text_color(accent)
                                .child("\u{e77f}"),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .child(animated(text.qr_paste))
                                .child(div().text_color(secondary).child("Ctrl+V")),
                        )
                        .when(*status != qr::Status::Checking, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.bg(accent.opacity(0.12)))
                                .on_click(cx.listener(|this, _, _, cx| this.paste_screenshot(cx)))
                        }),
                )
                .when(*status == qr::Status::Found, |card| {
                    card.child(
                        button(text.login, true)
                            .id("qr-vk-login")
                            .mt(px(16.))
                            .on_click(cx.listener(move |this, _, _, cx| this.start(dark, cx))),
                    )
                })
                .child(
                    button(text.back, false)
                        .id("qr-back")
                        .mt(px(10.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.task = None;
                            this.state = State::Ready;
                            cx.notify();
                        })),
                ),
            State::Preparing { started, .. } => {
                let phase = (started.elapsed().as_secs_f32() / 1.4).fract();
                let left = 388. * phase * phase * (3. - 2. * phase) - 88.;
                card.child(
                    div()
                        .relative()
                        .mt(px(24.))
                        .w(px(300.))
                        .h(px(4.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(secondary.opacity(0.18))
                        .child(
                            div()
                                .absolute()
                                .left(px(left))
                                .w(px(88.))
                                .h_full()
                                .rounded_full()
                                .bg(accent),
                        ),
                )
            }
            State::Waiting => card.child(
                button(text.cancel, false)
                    .id("cancel")
                    .mt(px(24.))
                    .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
            ),
            State::SignedIn(_, library) => card
                .when_some(
                    library
                        .tracks
                        .as_ref()
                        .ok()
                        .filter(|tracks| !tracks.is_empty()),
                    |card, tracks| {
                        let tracks = tracks.clone();
                        card.child(
                            gpui::uniform_list("tracks", tracks.len(), move |range, _, _| {
                                range
                                    .map(|index| {
                                        let track = &tracks[index];
                                        div()
                                            .h(px(48.))
                                            .px(px(10.))
                                            .flex()
                                            .flex_col()
                                            .justify_center()
                                            .child(div().truncate().child(track.title.clone()))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_color(secondary)
                                                    .text_size(px(12.))
                                                    .child(track.artist.clone()),
                                            )
                                    })
                                    .collect()
                            })
                            .w_full()
                            .mt(px(12.))
                            .h(px(144.))
                            .rounded(px(6.))
                            .bg(surface),
                        )
                    },
                )
                .child(
                    button(text.logout, false)
                        .id("logout")
                        .mt(px(24.))
                        .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                ),
            _ => card
                .when(
                    matches!(
                        self.state,
                        State::Failed {
                            error: Error::Network | Error::Storage | Error::Invalid,
                            restoring: true
                        }
                    ),
                    |s| {
                        s.child(
                            button(text.retry, false)
                                .id("retry")
                                .mt(px(16.))
                                .on_click(cx.listener(|this, _, _, cx| this.check(None, cx))),
                        )
                    },
                )
                .child(
                    button(text.login, true)
                        .id("login")
                        .mt(px(16.))
                        .on_click(cx.listener(move |this, _, _, cx| this.start(dark, cx))),
                )
                .child(
                    button(text.qr_check, false)
                        .id("qr-check")
                        .mt(px(10.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.state = State::Qr(qr::Status::Ready);
                            window.focus(&this.qr_focus, cx);
                            cx.notify();
                        })),
                )
                .child(
                    button(text.signup, false)
                        .id("signup")
                        .mt(px(10.))
                        .on_click(|_, _, cx| cx.open_url("https://vk.ru/join")),
                )
                .when(
                    matches!(
                        self.state,
                        State::Failed {
                            restoring: true,
                            ..
                        }
                    ),
                    |s| {
                        s.child(
                            link(text.logout)
                                .id("forget")
                                .mt(px(14.))
                                .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                        )
                    },
                ),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .font_family("Segoe UI")
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(rgb(if dark { 0xffffff } else { 0x191919 }))
            .child(titlebar(maximized, dark))
            .child(card)
            .child(
                div()
                    .flex()
                    .gap(px(20.))
                    .mt(px(20.))
                    .child(
                        link(text.help)
                            .id("help")
                            .on_click(|_, _, cx| cx.open_url("https://vk.com/support")),
                    )
                    .child(link(text.switch_to).id("language").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.language = this.language.other();
                            let _ = this.language.save();
                            this.scramble = Some(scramble::Scramble::new());
                            cx.notify();
                        },
                    ))),
            )
            .child(
                div()
                    .absolute()
                    .left(px(11.))
                    .right(px(11.))
                    .bottom(px(7.))
                    .opacity(0.5)
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(secondary)
                    .child(animated(text.notice)),
            )
    }
}

impl Render for Login {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let frame = self.scramble.as_ref().and_then(scramble::Scramble::frame);
        if matches!(self.state, State::Preparing { .. }) {
            window.request_animation_frame();
        }
        if frame.is_some() {
            window.request_animation_frame();
        } else {
            self.scramble = None;
        }
        let maximized = window.is_maximized();
        let mut root = div()
            .size_full()
            .when(matches!(self.state, State::Qr(_)), |root| {
                root.track_focus(&self.qr_focus)
                    .key_context("QrCheck")
                    .on_action(
                        cx.listener(|this, _: &PasteScreenshot, _, cx| this.paste_screenshot(cx)),
                    )
            });
        if let Some(start) = self.theme_changed {
            let t = start.elapsed().as_secs_f32() / 0.55;
            if t < 1. {
                window.request_animation_frame();
                let front = t * t * (3. - 2. * t) * 1.2 - 0.1;
                let width = window.viewport_size().width;
                let split = (width * front.clamp(0., 1.)).round();
                // Keep both layouts full-size as the soft edge crosses the window.
                let old = rgb(if dark { 0xf3f3f3 } else { 0x202020 });
                root = root.bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(gpui::transparent_black(), front - 0.1),
                    gpui::linear_color_stop(old, front + 0.1),
                ));
                // The spectrum follows the same edge, behind the text and QR code.
                let spectrum = [
                    (-0.10, 0x48dbff00),
                    (-0.06, 0x48dbff20),
                    (-0.03, 0x698aff40),
                    (0.00, 0xb478ff60),
                    (0.03, 0xff78b840),
                    (0.06, 0xffba6820),
                    (0.10, 0xffba6800),
                ];
                for &[(a, from), (b, to)] in spectrum.array_windows() {
                    let left = (width * (front + a)).round();
                    let right = (width * (front + b)).round();
                    root = root.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(left)
                            .w(right - left)
                            .h_full()
                            .bg(gpui::linear_gradient(
                                90.,
                                gpui::linear_color_stop(rgba(from), 0.),
                                gpui::linear_color_stop(rgba(to), 1.),
                            )),
                    );
                }
                for (id, theme, left, right) in
                    [("new", dark, px(0.), split), ("old", !dark, split, width)]
                {
                    root = root.child(
                        div()
                            .id(id)
                            .absolute()
                            .left(left)
                            .top_0()
                            .w(right - left)
                            .h_full()
                            .overflow_hidden()
                            .child(
                                self.content(theme, maximized, frame, cx)
                                    .absolute()
                                    .top_0()
                                    .left(-left)
                                    .w(width),
                            ),
                    );
                }
                return root;
            }
            self.theme_changed = None;
        }
        root.child(self.content(dark, maximized, frame, cx))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([
            gpui::KeyBinding::new("ctrl-q", Quit, None),
            gpui::KeyBinding::new("ctrl-v", PasteScreenshot, Some("QrCheck")),
        ]);
        let bounds = Bounds::centered(None, size(px(1280.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("MusicX+".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(420.), px(630.))),
                window_background: WindowBackgroundAppearance::MicaBackdrop,
                ..Default::default()
            },
            |window, cx| {
                tray::install(window);
                cx.new(|cx| {
                    cx.observe_window_appearance(window, |view: &mut Login, _, cx| {
                        view.theme_changed = Some(Instant::now());
                        cx.notify();
                    })
                    .detach();
                    let mut login = Login {
                        language: Language::load(),
                        scramble: None,
                        theme_changed: None,
                        colors: system_colors(cx),
                        app_id: auth::client_id(),
                        state: State::Ready,
                        task: None,
                        qr_focus: cx.focus_handle(),
                    };
                    login.check(None, cx);
                    login
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
