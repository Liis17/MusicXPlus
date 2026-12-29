#![windows_subsystem = "windows"]

mod i18n;
mod library;
mod qr;
mod scramble;
mod tray;

use i18n::Language;

gpui::actions!(musicx, [Quit, Paste, SignIn]);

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
    state: State,
    token: Option<std::sync::Arc<library::Token>>,
    task: Option<gpui::Task<()>>,
    focus: gpui::FocusHandle,
}

enum State {
    Ready,
    BadPaste(library::PasteError),
    Failed(library::Error),
    Qr(qr::Status),
    Preparing(Instant),
    SignedIn(library::Library),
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
    fn paste(&mut self, cx: &mut Context<Self>) {
        let qr = match self.state {
            State::Qr(qr::Status::Checking) | State::Preparing(_) | State::SignedIn(_) => return,
            State::Qr(_) => true,
            _ => false,
        };
        if qr {
            self.state = State::Qr(qr::Status::Checking);
        } else {
            self.token = None;
            self.state = State::Ready;
        }
        let clipboard = cx.read_from_clipboard_async();
        self.task = Some(cx.spawn(async move |view, cx| {
            let item = clipboard.await.ok().flatten();
            if qr {
                let status = smol::unblock(move || qr::check(item)).await;
                let _ = view.update(cx, |this, cx| {
                    this.state = State::Qr(status);
                    cx.notify();
                });
            } else {
                let token = item
                    .and_then(|item| {
                        item.into_entries().find_map(|entry| match entry {
                            gpui::ClipboardEntry::String(value) => {
                                Some(library::Token::parse(value.text()))
                            }
                            _ => None,
                        })
                    })
                    .unwrap_or(Err(library::PasteError::Invalid));
                let _ = view.update(cx, |this, cx| {
                    match token {
                        Ok(token) => this.token = Some(std::sync::Arc::new(token)),
                        Err(error) => this.state = State::BadPaste(error),
                    }
                    cx.notify();
                });
            }
        }));
        cx.notify();
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        if matches!(self.state, State::Preparing(_)) {
            return;
        }
        self.state = State::Preparing(Instant::now());
        self.task = Some(cx.spawn(async move |view, cx| {
            let result = smol::unblock(move || library::prepare(&token)).await;
            let _ = view.update(cx, |this, cx| {
                this.state = match result {
                    Ok(library) => State::SignedIn(library),
                    Err(error) => {
                        if !matches!(error, library::Error::Unavailable | library::Error::Timeout) {
                            this.token = None;
                        }
                        State::Failed(error)
                    }
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.task = None;
        self.token = None;
        self.state = State::Ready;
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

        use library::Error;
        let message = match &self.state {
            State::Ready => text.intro,
            State::BadPaste(library::PasteError::Invalid) => text.bad_paste,
            State::BadPaste(library::PasteError::TooShort) => text.short_token,
            State::Failed(Error::InvalidToken) => text.invalid,
            State::Failed(Error::Restricted | Error::Unsupported) => text.denied,
            State::Failed(Error::Unavailable) => text.network,
            State::Failed(Error::Timeout) => text.timeout,
            State::Preparing(_) => text.media,
            State::Qr(status) => match status {
                qr::Status::Ready => text.qr_hint,
                qr::Status::Checking => text.qr_checking,
                qr::Status::NoImage => text.qr_no_image,
                qr::Status::Invalid => text.qr_invalid,
                qr::Status::NotFound => text.qr_missing,
                qr::Status::Found => text.qr_result,
            },
            State::SignedIn(library) => match &library.tracks {
                Ok(tracks) if tracks.is_empty() => text.empty,
                Ok(_) => text.tracks,
                Err(Error::InvalidToken) => text.invalid,
                Err(Error::Unsupported) => text.unsupported,
                Err(Error::Restricted) => text.restricted,
                Err(Error::Timeout) => text.timeout,
                Err(Error::Unavailable) => text.unavailable,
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
                State::SignedIn(library) => match &library.avatar {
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
                        State::Preparing(_) => animated(text.preparing),
                        State::Qr(qr::Status::Found) => animated(text.qr_found),
                        State::Qr(_) => animated(text.qr_check),
                        State::SignedIn(library) => div()
                            .max_w(px(300.))
                            .truncate()
                            .child(library.name.clone())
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
                                .on_click(cx.listener(|this, _, _, cx| this.paste(cx)))
                        }),
                )
                .child(
                    button(text.back, false)
                        .id("qr-back")
                        .mt(px(10.))
                        .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                ),
            State::Preparing(started) => {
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
            State::SignedIn(library) => card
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
                    button(text.refresh, true)
                        .id("refresh")
                        .mt(px(14.))
                        .on_click(cx.listener(|this, _, _, cx| this.sign_in(cx))),
                )
                .child(
                    button(text.logout, false)
                        .id("logout")
                        .mt(px(8.))
                        .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                ),
            _ => card
                .child(
                    div()
                        .mt(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .w_full()
                        .child(
                            div()
                                .id("paste-token")
                                .flex_1()
                                .flex()
                                .h(px(40.))
                                .items_center()
                                .justify_between()
                                .px(px(12.))
                                .rounded(px(5.))
                                .bg(surface)
                                .border_b_2()
                                .border_color(accent)
                                .cursor_pointer()
                                .hover(|s| s.bg(accent.opacity(0.12)))
                                .child(if self.token.is_some() {
                                    div().child("••••••••••••").into_any_element()
                                } else {
                                    animated(text.paste)
                                })
                                .child(div().text_color(secondary).child("Ctrl+V"))
                                .on_click(cx.listener(|this, _, _, cx| this.paste(cx))),
                        )
                        .when(self.token.is_some(), |row| {
                            row.child(
                                link(text.clear)
                                    .id("clear")
                                    .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                            )
                        }),
                )
                .child(
                    button(text.login, true)
                        .id("login")
                        .mt(px(14.))
                        .when(self.token.is_none(), |s| s.opacity(0.45).cursor_default())
                        .when(self.token.is_some(), |s| {
                            s.on_click(cx.listener(|this, _, _, cx| this.sign_in(cx)))
                        }),
                )
                .child(
                    link(text.qr_check)
                        .id("qr-check")
                        .mt(px(16.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset(cx);
                            this.state = State::Qr(qr::Status::Ready);
                        })),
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
                        link(text.signup)
                            .id("signup")
                            .on_click(|_, _, cx| cx.open_url("https://vk.ru/join")),
                    )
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
        if frame.is_some() || matches!(self.state, State::Preparing(_)) {
            window.request_animation_frame();
        } else {
            self.scramble = None;
        }
        let maximized = window.is_maximized();
        let mut root = div()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Login")
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &SignIn, _, cx| {
                if !matches!(this.state, State::SignedIn(_)) {
                    this.sign_in(cx);
                }
            }));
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
            gpui::KeyBinding::new("ctrl-v", Paste, Some("Login")),
            gpui::KeyBinding::new("enter", SignIn, Some("Login")),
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
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    Login {
                        language: Language::load(),
                        scramble: None,
                        theme_changed: None,
                        colors: system_colors(cx),
                        state: State::Ready,
                        token: None,
                        task: None,
                        focus,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
