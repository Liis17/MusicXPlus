#![windows_subsystem = "windows"]

mod auth;
mod cache;
mod credentials;
mod desktop;
mod i18n;
mod library;
mod qr;
mod scramble;
mod tray;

use i18n::Language;

gpui::actions!(musicx, [Quit, Submit]);

use gpui::{
    App, Bounds, Context, FontWeight, TitlebarOptions, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowOptions, div, prelude::*,
    px, rgb, rgba, size, svg,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::{
    Foundation::TypedEventHandler,
    UI::ViewManagement::{UIColorType, UISettings},
};

struct Login {
    desktop: desktop::Desktop,
    pages: Option<gpui::Task<()>>,
    language: Language,
    scramble: Option<scramble::Scramble>,
    theme_changed: Option<Instant>,
    colors: Option<UISettings>,
    state: State,
    session: Option<auth::Session>,
    task: Option<gpui::Task<()>>,
    focus: gpui::FocusHandle,
}

enum State {
    LoadingQr(Instant),
    Qr {
        image: Arc<gpui::RenderImage>,
    },
    Expired,
    Cancelled,
    QrError,
    QrNotConfigured,
    Otp {
        auth: Arc<auth::Auth>,
        qr: auth::Qr,
        image: Arc<gpui::RenderImage>,
        expires: Instant,
        code: String,
        error: bool,
        submitting: bool,
    },
    Preparing(Instant),
    SignedIn(library::Library),
    Failed(library::Error),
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
    fn restore(&mut self, cx: &mut Context<Self>) {
        self.task = Some(cx.spawn(async move |view, cx| {
            let saved = smol::unblock(credentials::load).await;
            let _ = view.update(cx, |this, cx| match saved {
                Ok(Some(mut session)) => {
                    if session.device_id.is_none() {
                        session.device_id = Some(format!("{:016x}", fastrand::u64(..)));
                        let _ = credentials::save(&session);
                    }
                    this.session = Some(session);
                    this.prepare(library::Refresh::Incremental, cx);
                }
                _ => this.start_qr(false, cx),
            });
        }));
        cx.notify();
    }

    fn save_library(lib: &library::Library, cx: &mut Context<Self>) {
        let Ok(tracks) = &lib.tracks else { return };
        if lib.next.is_some() || lib.page_error.is_some() {
            return;
        }
        let (user_id, total, tracks) = (lib.user_id, lib.total, tracks.clone());
        cx.spawn(async move |_, _| {
            smol::unblock(move || cache::save(user_id, total, &tracks)).await;
        })
        .detach();
    }

    fn signed_in(&mut self, library: library::Library, cx: &mut Context<Self>) {
        Self::save_library(&library, cx);
        self.desktop.open(library.user_id);
        self.state = State::SignedIn(library);
        self.load_pages(cx);
    }

    fn load_pages(&mut self, cx: &mut Context<Self>) {
        let State::SignedIn(lib) = &mut self.state else {
            return;
        };
        let Some(session) = self.session.clone() else {
            return;
        };
        if lib.next.is_none() {
            return;
        }
        lib.page_error = None;
        self.pages = Some(cx.spawn(async move |view, cx| {
            loop {
                smol::Timer::after(Duration::from_millis(450)).await;
                let Ok(Some(fetch)) = view.update(cx, |this, _| {
                    let State::SignedIn(lib) = &this.state else {
                        return None;
                    };
                    lib.next_request(session.clone(), this.language.code())
                }) else {
                    break;
                };
                let result = smol::unblock(fetch).await;
                let Ok(true) = view.update(cx, |this, cx| {
                    let State::SignedIn(lib) = &mut this.state else {
                        return false;
                    };
                    lib.append_page(result);
                    Self::save_library(lib, cx);
                    cx.notify();
                    lib.page_error.is_none() && lib.next.is_some()
                }) else {
                    break;
                };
            }
        }));
        cx.notify();
    }

    fn prepare(&mut self, refresh: library::Refresh, cx: &mut Context<Self>) {
        self.pages = None;
        let Some(session) = self.session.as_ref() else {
            self.start_qr(false, cx);
            return;
        };
        let token = session.access_token.clone();
        let user_id = session.user_id;
        let device_id = session.device_id.clone();
        let lang = self.language.code();
        self.task = None;
        self.state = State::Preparing(Instant::now());
        self.task = Some(cx.spawn(async move |view, cx| {
            let result = smol::unblock(move || {
                library::prepare(&token, user_id, device_id.as_deref(), lang, refresh)
            })
            .await;
            let retry_qr = view
                .update(cx, |this, cx| {
                    match result {
                        Ok(library) => {
                            this.signed_in(library, cx);
                        }
                        Err(library::Error::InvalidToken) => {
                            this.session = None;
                            let _ = credentials::clear();
                            return true;
                        }
                        Err(error) => this.state = State::Failed(error),
                    }
                    cx.notify();
                    false
                })
                .unwrap_or(false);
            if retry_qr {
                let _ = view.update(cx, |this, cx| this.start_qr(false, cx));
            }
        }));
        cx.notify();
    }

    fn start_qr(&mut self, force_regenerate: bool, cx: &mut Context<Self>) {
        self.task = None;
        self.state = State::LoadingQr(Instant::now());
        self.task = Some(cx.spawn(async move |view, cx| {
            let started = smol::unblock(move || {
                let auth = Arc::new(auth::Auth::new()?);
                let qr = auth.start_qr(force_regenerate)?;
                Ok::<_, auth::Error>((auth, qr))
            })
            .await;
            let (auth, qr) = match started {
                Ok(started) => started,
                Err(error) => {
                    let _ = view.update(cx, |this, cx| {
                        this.state = if error == auth::Error::NotConfigured {
                            State::QrNotConfigured
                        } else {
                            State::QrError
                        };
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(image) = qr::image(&qr.url) else {
                let _ = view.update(cx, |this, cx| {
                    this.state = State::QrError;
                    cx.notify();
                });
                return;
            };
            let expires = Instant::now() + Duration::from_secs(qr.expires_in.max(30));
            let _ = view.update(cx, |this, cx| {
                this.start_poll(auth, qr, image, expires, cx);
            });
        }));
        cx.notify();
    }

    fn start_poll(
        &mut self,
        auth: Arc<auth::Auth>,
        qr: auth::Qr,
        image: Arc<gpui::RenderImage>,
        expires: Instant,
        cx: &mut Context<Self>,
    ) {
        self.task = None;
        self.state = State::Qr {
            image: image.clone(),
        };
        self.task = Some(cx.spawn(async move |view, cx| {
            let mut failures = 0;
            loop {
                smol::unblock(|| std::thread::sleep(Duration::from_secs(2))).await;
                let poll_auth = auth.clone();
                let poll_qr = qr.clone();
                let poll = smol::unblock(move || poll_auth.poll(&poll_qr)).await;
                match poll {
                    Ok(auth::Poll::Waiting) => {
                        failures = 0;
                        if Instant::now() >= expires {
                            let _ = view.update(cx, |this, cx| {
                                this.state = State::Expired;
                                cx.notify();
                            });
                            break;
                        }
                    }
                    Ok(auth::Poll::Scanned) => {
                        let state_auth = auth.clone();
                        let state_qr = qr.clone();
                        let state_image = image.clone();
                        let _ = view.update(cx, |this, cx| {
                            this.state = State::Otp {
                                auth: state_auth,
                                qr: state_qr,
                                image: state_image,
                                expires,
                                code: String::new(),
                                error: false,
                                submitting: false,
                            };
                            cx.notify();
                        });
                        break;
                    }
                    Ok(auth::Poll::Expired) => {
                        let _ = view.update(cx, |this, cx| {
                            this.state = State::Expired;
                            cx.notify();
                        });
                        break;
                    }
                    Ok(auth::Poll::Confirmed(session)) => {
                        let saved = session.clone();
                        let Ok(lang) = view.update(cx, |this, cx| {
                            this.session = Some(saved);
                            this.state = State::Preparing(Instant::now());
                            cx.notify();
                            this.language.code()
                        }) else {
                            break;
                        };
                        let to_save = session.clone();
                        let _ = smol::unblock(move || credentials::save(&to_save)).await;
                        let token = session.access_token.clone();
                        let user_id = session.user_id;
                        let device_id = session.device_id.clone();
                        let result = smol::unblock(move || {
                            library::prepare(
                                &token,
                                user_id,
                                device_id.as_deref(),
                                lang,
                                library::Refresh::Incremental,
                            )
                        })
                        .await;
                        let _ = view.update(cx, |this, cx| {
                            match result {
                                Ok(library) => this.signed_in(library, cx),
                                Err(library::Error::InvalidToken) => {
                                    this.session = None;
                                    let _ = credentials::clear();
                                    this.state = State::Failed(library::Error::InvalidToken)
                                }
                                Err(error) => this.state = State::Failed(error),
                            };
                            cx.notify();
                        });
                        break;
                    }
                    Err(_) => {
                        failures += 1;
                        if failures >= 3 || Instant::now() >= expires {
                            let _ = view.update(cx, |this, cx| {
                                this.state = State::QrError;
                                cx.notify();
                            });
                            break;
                        }
                    }
                }
            }
        }));
        cx.notify();
    }

    fn submit_code(&mut self, cx: &mut Context<Self>) {
        let (auth, qr, image, expires, code) = match &mut self.state {
            State::Otp {
                auth,
                qr,
                image,
                expires,
                code,
                error,
                submitting,
            } => {
                if *submitting || code.len() != 6 {
                    return;
                }
                *submitting = true;
                *error = false;
                (
                    auth.clone(),
                    qr.clone(),
                    image.clone(),
                    *expires,
                    code.clone(),
                )
            }
            _ => return,
        };
        let validate_auth = auth.clone();
        let validate_qr = qr.clone();
        self.task = Some(cx.spawn(async move |view, cx| {
            let accepted = smol::unblock(move || validate_auth.validate(&validate_qr, &code)).await;
            match accepted {
                Ok(true) => {
                    let _ = view.update(cx, |this, cx| {
                        this.start_poll(auth, qr, image, expires, cx);
                    });
                }
                _ => {
                    let _ = view.update(cx, |this, cx| {
                        if let State::Otp {
                            code,
                            error,
                            submitting,
                            ..
                        } = &mut this.state
                        {
                            code.clear();
                            *error = true;
                            *submitting = false;
                        }
                        cx.notify();
                    });
                }
            }
        }));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.task = None;
        self.state = State::Cancelled;
        cx.notify();
    }

    fn logout(&mut self, cx: &mut Context<Self>) {
        self.task = None;
        self.session = None;
        self.pages = None;
        self.desktop.reset();
        let _ = credentials::clear();
        self.start_qr(false, cx);
    }

    fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) {
        if matches!(self.state, State::SignedIn(_)) {
            self.desktop.key(event, cx);
            return;
        }
        let State::Otp {
            code,
            error,
            submitting,
            ..
        } = &mut self.state
        else {
            return;
        };
        if *submitting {
            return;
        }
        if event.keystroke.key == "backspace" {
            if code.pop().is_some() {
                *error = false;
                cx.notify();
            }
            return;
        }
        if let Some(digit) = event
            .keystroke
            .key_char
            .as_deref()
            .and_then(|value| value.chars().next())
            .filter(|c| c.is_ascii_digit())
        {
            if code.len() < 6 {
                code.push(digit);
                *error = false;
                cx.notify();
            }
        }
    }

    fn content(
        &self,
        dark: bool,
        maximized: bool,
        width: gpui::Pixels,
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
            State::LoadingQr(_) => text.qr_loading,
            State::Qr { .. } => text.qr_hint,
            State::Expired => text.qr_expired,
            State::Cancelled => text.qr_cancelled,
            State::QrError => text.qr_error,
            State::QrNotConfigured => text.qr_not_configured,
            State::Otp { error: true, .. } => text.code_error,
            State::Otp { .. } => text.code_hint,
            State::Failed(Error::InvalidToken) => text.invalid,
            State::Failed(Error::Vk(3 | 7 | 15 | 201) | Error::Http(403)) => text.denied,
            State::Failed(Error::Vk(8)) => text.bad_request,
            State::Failed(Error::InvalidResponse) => text.bad_response,
            State::Failed(Error::Unavailable | Error::Vk(_) | Error::Http(_)) => text.network,
            State::Failed(Error::Timeout) => text.timeout,
            State::Preparing(_) => text.media,
            State::SignedIn(library) => match &library.tracks {
                Ok(tracks) if tracks.is_empty() => text.empty,
                Ok(_) => text.tracks,
                Err(Error::InvalidToken) => text.invalid,
                Err(Error::Vk(3)) => text.unsupported,
                Err(Error::Vk(7 | 15 | 201) | Error::Http(403)) => text.restricted,
                Err(Error::Vk(8)) => text.bad_request,
                Err(Error::InvalidResponse) => text.bad_response,
                Err(Error::Timeout) => text.timeout,
                Err(Error::Unavailable | Error::Vk(_) | Error::Http(_)) => text.unavailable,
            },
        };
        let (method, error, total) = match &self.state {
            State::Failed(error) => ("users.get", Some(error), None),
            State::SignedIn(library) => ("audio.get", library.tracks.as_ref().err(), library.total),
            _ => ("", None, None),
        };
        let detail = match error {
            Some(Error::Vk(code)) => Some(format!("{method} · VK {code}")),
            Some(Error::Http(status)) => Some(format!("{method} · HTTP {status}")),
            _ => None,
        };
        if let State::SignedIn(library) = &self.state {
            let theme = desktop::Theme::new(dark, accent, frame, width);
            return self
                .desktop
                .render(library, theme, self.language, message, detail, cx)
                .child(titlebar(maximized, dark));
        }
        let progress = |started: Instant| {
            let phase = (started.elapsed().as_secs_f32() / 1.4).fract();
            let left = 388. * phase * phase * (3. - 2. * phase) - 88.;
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
                )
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
            .child(
                svg()
                    .data(include_bytes!("vk.svg"))
                    .size(px(64.))
                    .text_color(rgb(0x0077ff)),
            )
            .child(
                div()
                    .mt(px(20.))
                    .text_center()
                    .text_size(px(22.))
                    .line_height(px(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(match &self.state {
                        State::Preparing(_) | State::LoadingQr(_) => animated(text.preparing),
                        State::Otp { .. } => animated(text.code_title),
                        _ => animated(text.title),
                    }),
            )
            .child(
                div()
                    .mt(px(8.))
                    .text_center()
                    .text_color(secondary)
                    .when(total.is_none_or(|n| n == 0) || error.is_some(), |s| {
                        s.child(animated(message))
                    })
                    .when_some(detail, |s, detail| s.child(div().child(detail))),
            );
        let card = match &self.state {
            State::LoadingQr(started) | State::Preparing(started) => card.child(progress(*started)),
            State::Qr { image, .. } => card
                .child(
                    div()
                        .mt(px(18.))
                        .p(px(8.))
                        .rounded(px(8.))
                        .bg(rgb(0xffffff))
                        .child(gpui::img(image.clone()).size(px(220.))),
                )
                .child(
                    div()
                        .mt(px(12.))
                        .text_color(secondary)
                        .child(animated(text.qr_waiting)),
                )
                .child(
                    button(text.qr_refresh, true)
                        .id("qr-refresh")
                        .mt(px(14.))
                        .on_click(cx.listener(|this, _, _, cx| this.start_qr(true, cx))),
                )
                .child(
                    button(text.cancel, false)
                        .id("qr-cancel")
                        .mt(px(8.))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                ),
            State::QrNotConfigured => card,
            State::Expired | State::Cancelled | State::QrError => card.child(
                button(text.qr_refresh, true)
                    .id("qr-retry")
                    .mt(px(20.))
                    .on_click(cx.listener(|this, _, _, cx| this.start_qr(true, cx))),
            ),
            State::Otp {
                code,
                error,
                submitting,
                ..
            } => {
                let display = (0..6)
                    .map(|i| {
                        code.chars()
                            .nth(i)
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "·".to_owned())
                    })
                    .collect::<Vec<_>>()
                    .join("  ");
                card.child(
                    div()
                        .mt(px(20.))
                        .w_full()
                        .h(px(56.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(surface)
                        .border_b_2()
                        .border_color(if *error { rgb(0xd13438) } else { accent })
                        .text_size(px(24.))
                        .child(display),
                )
                .child(
                    button(text.code_submit, true)
                        .id("code-submit")
                        .mt(px(14.))
                        .when(code.len() != 6 || *submitting, |s| {
                            s.opacity(0.45).cursor_default()
                        })
                        .when(code.len() == 6 && !*submitting, |s| {
                            s.on_click(cx.listener(|this, _, _, cx| this.submit_code(cx)))
                        }),
                )
                .child(
                    button(text.cancel, false)
                        .id("code-cancel")
                        .mt(px(8.))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                )
            }
            State::SignedIn(_) => unreachable!(),
            State::Failed(_) => card
                .when(self.session.is_some(), |card| {
                    card.child(button(text.retry, true).id("retry").mt(px(20.)).on_click(
                        cx.listener(|this, _, _, cx| this.prepare(library::Refresh::Full, cx)),
                    ))
                })
                .child(
                    button(text.qr_login, false)
                        .id("qr-login")
                        .mt(px(10.))
                        .on_click(cx.listener(|this, _, _, cx| this.logout(cx))),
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
                            this.switch_language();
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
        if frame.is_some() || matches!(self.state, State::Preparing(_) | State::LoadingQr(_)) {
            window.request_animation_frame();
        } else {
            self.scramble = None;
        }
        let maximized = window.is_maximized();
        let mut root = div()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Login")
            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.submit_code(cx)));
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
                                self.content(theme, maximized, width, frame, cx)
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
        root.child(self.content(dark, maximized, window.viewport_size().width, frame, cx))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([
            gpui::KeyBinding::new("ctrl-q", Quit, None),
            gpui::KeyBinding::new("enter", Submit, Some("Login")),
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
                let view = cx.new(|cx| {
                    cx.observe_window_appearance(window, |view: &mut Login, _, cx| {
                        view.theme_changed = view.desktop.animations().then(Instant::now);
                        cx.notify();
                    })
                    .detach();
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    Login {
                        desktop: desktop::Desktop::load(),
                        pages: None,
                        language: Language::load(),
                        scramble: None,
                        theme_changed: None,
                        colors: system_colors(cx),
                        state: State::LoadingQr(Instant::now()),
                        session: None,
                        task: None,
                        focus,
                    }
                });
                view.update(cx, |this, cx| this.restore(cx));
                view
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
