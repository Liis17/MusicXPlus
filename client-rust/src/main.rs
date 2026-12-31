#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod audio;
mod audio_bands;
mod auth;
#[cfg(windows)]
mod autostart;
mod cache;
mod covers;
mod credentials;
mod desktop;
#[cfg(any(windows, test))]
mod download;
#[cfg(windows)]
mod growing;
mod i18n;
#[cfg(windows)]
mod identity;
#[cfg(windows)]
mod instance;
mod library;
#[cfg(windows)]
mod loudness;
#[cfg(target_os = "macos")]
mod macos;
mod media_cache;
mod otp;
mod paths;
mod player;
mod qr;
mod queue;
mod renewal;
mod scramble;
mod scroll;
mod search;
#[cfg(windows)]
mod thumbbar;
#[cfg(windows)]
mod tray;
mod update;
#[cfg(target_os = "macos")]
use macos::titlebar;

use credentials::{LoginSession, Recovery};
use i18n::Language;

gpui::actions!(musicx, [Quit, Submit]);

use gpui::{
    App, Context, FontWeight, TitlebarOptions, Window, WindowAppearance, WindowOptions, div,
    prelude::*, px, rgb, rgba, size,
};
#[cfg(windows)]
use gpui::{WindowBackgroundAppearance, WindowControlArea};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
#[cfg(windows)]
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
    #[cfg(windows)]
    colors: Option<UISettings>,
    state: State,
    session: LoginSession,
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
        expires: Instant,
        code: Box<otp::Code>,
        error: bool,
        submitting: bool,
    },
    Preparing(Instant),
    SignedIn(library::Library),
    Failed(library::Error),
    SessionReadError,
    SessionClearError,
}

#[cfg(windows)]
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

static LOGO: LazyLock<Option<Arc<gpui::RenderImage>>> =
    LazyLock::new(|| library::decode_image(include_bytes!("../musicx.ico"), 128));

#[cfg(windows)]
const UI_FONT: &str = "Segoe UI";
#[cfg(target_os = "macos")]
const UI_FONT: &str = ".SystemUIFont";

const DESKTOP_TITLE_HEIGHT: f32 = 44.;
const ACCOUNT_WIDTH: f32 = 46.;

#[cfg(windows)]
fn titlebar(
    window: &Window,
    dark: bool,
    menu: Option<gpui::Div>,
    search: Option<gpui::AnyElement>,
    account: Option<gpui::AnyElement>,
) -> gpui::Div {
    use WindowControlArea::{Close, Drag, Max, Min};
    let max = window.is_maximized();
    let width = window.viewport_size().width;
    let leading = if menu.is_some() { px(64.) } else { px(0.) };
    let trailing = px(146. + if account.is_some() { ACCOUNT_WIDTH } else { 0. });
    let field = px(360.).min(width - leading - trailing);
    // Keep the search outside the draggable hitboxes and clear of the avatar and caption buttons.
    let left = ((width - field) * 0.5).min(width - field - trailing);
    let version = account.is_some() && width - left - field - trailing >= px(64.);
    let drag = || div().h_full().window_control_area(Drag);
    let brand = menu.is_some() && width >= px(720.);
    let start = drag().flex().items_center().when(brand, |d| {
        d.child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("MusicX+"),
        )
    });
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
        .h(px(DESKTOP_TITLE_HEIGHT))
        .flex()
        .items_center()
        .when_some(menu, |bar, menu| bar.child(menu))
        .child(start.w(left - leading))
        .child(match search {
            Some(search) => div().w(field).child(search),
            None => drag().w(field),
        })
        .child(
            drag()
                .flex()
                .flex_1()
                .items_center()
                .justify_end()
                .when(version, |d| {
                    d.pr(px(8.))
                        .child(div().text_size(px(12.)).opacity(0.3).child(update::VERSION))
                }),
        )
        .children(account)
        .child(control(Min, "\u{e921}"))
        .child(control(Max, if max { "\u{e923}" } else { "\u{e922}" }))
        .child(control(Close, "\u{e8bb}"))
}

impl Login {
    #[cfg(windows)]
    fn thumbbar(&self) -> thumbbar::State {
        let player = &self.desktop.player;
        let current = player.queue.current().is_some();
        thumbbar::State {
            playing: player.playing(),
            previous: current,
            toggle: current,
            next: player.queue.has_next(),
            language: self.language,
        }
    }

    fn save_session(&mut self) {
        if let LoginSession::Active(session) = &self.session {
            self.desktop.session_save_error = credentials::save(session).is_err();
        }
    }

    fn remember(&mut self, session: &auth::Session, cx: &mut Context<Self>) {
        if self.session.renew(session) {
            self.save_session();
            self.request_exchange_token(cx);
        }
    }

    // Sign-in works without it, but the session then ends with its access token.
    fn request_exchange_token(&mut self, cx: &mut Context<Self>) {
        let LoginSession::Active(session) = &self.session else {
            return;
        };
        let session = session.clone();
        self.desktop.renewal = None;
        cx.spawn(async move |view, cx| {
            let token = session.access_token.clone();
            let mut attempts = 1;
            let result = loop {
                let session = session.clone();
                let result = smol::unblock(move || renewal::exchange_token(&session)).await;
                match result {
                    Err(
                        library::Error::Timeout
                        | library::Error::Unavailable
                        | library::Error::Http(_),
                    ) if attempts < 5 => {
                        attempts += 1;
                        smol::Timer::after(Duration::from_secs(30)).await;
                    }
                    result => break result,
                }
            };
            let _ = view.update(cx, |this, cx| {
                let current = this.session.current();
                if current.is_none_or(|s| s.access_token != token) {
                    return;
                }
                // The previous exchange token stays in use if VK did not issue a new one.
                let kept = current.is_some_and(|s| s.exchange_token.is_some());
                this.desktop.renewal = Some(match result {
                    Ok(exchange) => {
                        if this.session.attach(&token, exchange) {
                            this.save_session();
                        }
                        Ok(())
                    }
                    Err(_) if kept => Ok(()),
                    Err(error) => Err(error),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        self.task = Some(cx.spawn(async move |view, cx| {
            let saved = smol::unblock(credentials::load).await;
            let _ = view.update(cx, |this, cx| match saved {
                Ok(Some(session)) => {
                    this.session = LoginSession::restored(session);
                    this.prepare(library::Refresh::Incremental, cx);
                }
                Ok(None) => this.start_qr(false, cx),
                Err(_) => {
                    this.state = State::SessionReadError;
                    cx.notify();
                }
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

    fn signed_in(
        &mut self,
        library: library::Library,
        last: Option<library::Track>,
        cx: &mut Context<Self>,
    ) {
        Self::save_library(&library, cx);
        self.desktop.covers.clear(cx);
        self.desktop.open(library.user_id);
        let player = &mut self.desktop.player;
        if let Some(track) = last
            && player.queue.current().is_none()
        {
            player.restore(track, library.tracks.as_ref().ok());
        }
        self.state = State::SignedIn(library);
        self.load_pages(cx);
    }

    fn load_pages(&mut self, cx: &mut Context<Self>) {
        let State::SignedIn(lib) = &mut self.state else {
            return;
        };
        if lib.next.is_none() {
            return;
        }
        lib.page_error = None;
        self.pages = Some(cx.spawn(async move |view, cx| {
            loop {
                smol::Timer::after(Duration::from_millis(450)).await;
                let Ok(Some((session, fetch))) = view.update(cx, |this, _| {
                    let State::SignedIn(lib) = &this.state else {
                        return None;
                    };
                    Some((
                        this.session.current()?.clone(),
                        lib.next_request(this.language.code())?,
                    ))
                }) else {
                    break;
                };
                let result = renewal::execute(session, fetch, |updated| {
                    view.update(cx, |this, cx| this.remember(updated, cx))
                        .map_err(|_| library::Error::Unavailable)
                })
                .await;
                let Ok(true) = view.update(cx, |this, cx| {
                    let State::SignedIn(lib) = &mut this.state else {
                        return false;
                    };
                    lib.append_page(result);
                    let resume = lib.tracks.as_ref().is_ok_and(|tracks| {
                        this.desktop
                            .player
                            .extend_queue(&library::TrackSource::Library, tracks)
                    });
                    Self::save_library(lib, cx);
                    let more = lib.page_error.is_none() && lib.next.is_some();
                    if resume {
                        this.play_current(player::PlayFrom::Next, cx);
                    }
                    cx.notify();
                    more
                }) else {
                    break;
                };
            }
        }));
        cx.notify();
    }

    fn prepare(&mut self, refresh: library::Refresh, cx: &mut Context<Self>) {
        self.pages = None;
        self.desktop.player.queue.detach();
        let Some(session) = self.session.current().cloned() else {
            self.start_qr(false, cx);
            return;
        };
        let lang = self.language.code();
        let restoring = matches!(self.session, LoginSession::Restored { .. });
        self.state = State::Preparing(Instant::now());
        self.task = Some(cx.spawn(async move |view, cx| {
            let result = renewal::execute(
                session,
                move |current| library::verify_profile(current, lang),
                |updated| {
                    view.update(cx, |this, cx| this.remember(updated, cx))
                        .map_err(|_| library::Error::Unavailable)
                },
            )
            .await;
            let profile = match result {
                Ok(profile) => profile,
                Err(error) => {
                    let saved = if restoring && error.rejects_session() {
                        smol::unblock(credentials::load).await.ok().flatten()
                    } else {
                        None
                    };
                    let _ = view.update(cx, |this, cx| match this.session.recover(error, saved) {
                        Recovery::CheckNewer => this.prepare(refresh, cx),
                        Recovery::RequestQr => {
                            this.desktop.reset();
                            this.start_qr(false, cx);
                        }
                        Recovery::ShowError => {
                            this.desktop.reset();
                            this.state = State::Failed(error);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            // Persist immediately after verifying the account. A slow or
            // rejected music request must not delay or undo the login.
            let Ok(Some(current)) = view.update(cx, |this, cx| {
                if this.session.confirm(profile.user_id()) || this.desktop.session_save_error {
                    this.save_session();
                }
                let current = this.session.current().cloned()?;
                if current.exchange_token.is_none() {
                    this.request_exchange_token(cx);
                } else {
                    this.desktop.renewal = Some(Ok(()));
                }
                Some(current)
            }) else {
                return;
            };
            let load = {
                let current = current.clone();
                let profile = profile.clone();
                move || {
                    let last = cache::last_track(profile.user_id());
                    (profile.load(&current, lang, refresh), last)
                }
            };
            let (mut library, last) = smol::unblock(load).await;
            // VK can accept the profile request and still reject the music one.
            if let Some(reason) = library.tracks.as_ref().err().copied()
                && let Ok(updated) = renewal::renew(current, reason).await
            {
                let _ = view.update(cx, |this, cx| this.remember(&updated, cx));
                library = smol::unblock(move || profile.load(&updated, lang, refresh)).await;
            }
            let _ = view.update(cx, |this, cx| {
                this.signed_in(library, last, cx);
                cx.notify();
            });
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
                this.state = State::Qr { image };
                this.start_poll(auth, qr, expires, false, cx);
            });
        }));
        cx.notify();
    }

    // Leaves the state alone: an accepted code keeps its screen until VK confirms the sign-in.
    fn start_poll(
        &mut self,
        auth: Arc<auth::Auth>,
        qr: auth::Qr,
        expires: Instant,
        code_accepted: bool,
        cx: &mut Context<Self>,
    ) {
        self.task = Some(cx.spawn(async move |view, cx| {
            let mut failures = 0;
            let mut wait = !code_accepted;
            loop {
                if wait {
                    smol::unblock(|| std::thread::sleep(Duration::from_secs(2))).await;
                }
                wait = true;
                let poll_auth = auth.clone();
                let poll_qr = qr.clone();
                let poll = smol::unblock(move || poll_auth.poll(&poll_qr)).await;
                match poll {
                    Ok(auth::Poll::Scanned) if !code_accepted => {
                        let state_auth = auth.clone();
                        let state_qr = qr.clone();
                        let _ = view.update(cx, |this, cx| {
                            this.state = State::Otp {
                                auth: state_auth,
                                qr: state_qr,
                                expires,
                                code: Box::default(),
                                error: false,
                                submitting: false,
                            };
                            cx.notify();
                        });
                        break;
                    }
                    // VK may still report the scan right after accepting the code.
                    Ok(auth::Poll::Waiting | auth::Poll::Scanned) => {
                        failures = 0;
                        if Instant::now() >= expires {
                            let _ = view.update(cx, |this, cx| {
                                this.state = State::Expired;
                                cx.notify();
                            });
                            break;
                        }
                    }
                    Ok(auth::Poll::Expired) => {
                        let _ = view.update(cx, |this, cx| {
                            this.state = State::Expired;
                            cx.notify();
                        });
                        break;
                    }
                    Ok(auth::Poll::Confirmed(session)) => {
                        let _ = view.update(cx, |this, cx| {
                            this.session = LoginSession::Pending(session);
                            this.prepare(library::Refresh::Incremental, cx);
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
        if self.desktop.confirming() {
            self.accept(cx);
            return;
        }
        if self.desktop.restriction_open() {
            self.desktop.dismiss_restriction(cx);
            return;
        }
        if matches!(self.state, State::SignedIn(_)) {
            self.search_vk(cx);
            return;
        }
        let (auth, qr, expires, code) = match &mut self.state {
            State::Otp {
                auth,
                qr,
                expires,
                code,
                error,
                submitting,
            } => {
                if *submitting {
                    return;
                }
                let Some(value) = code.value() else { return };
                *submitting = true;
                *error = false;
                (auth.clone(), qr.clone(), *expires, value)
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
                        this.start_poll(auth, qr, expires, true, cx);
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
        self.session = LoginSession::Empty;
        self.pages = None;
        self.desktop.covers.clear(cx);
        self.desktop.reset();
        self.desktop.session_save_error = false;
        if credentials::clear().is_err() {
            self.state = State::SessionClearError;
            cx.notify();
            return;
        }
        self.start_qr(false, cx);
    }

    fn key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, State::SignedIn(_)) {
            let key = event.keystroke.key.as_str();
            if self.desktop.confirming() {
                if key == "escape" && !event.is_held {
                    self.desktop.dismiss_confirm(cx);
                }
                return;
            }
            if self.desktop.restriction_open() {
                if key == "escape" && !event.is_held {
                    self.desktop.dismiss_restriction(cx);
                }
                return;
            }
            if key == "f11" || (key == "escape" && window.is_fullscreen()) {
                if !event.is_held {
                    self.desktop.toggle_fullscreen(window, cx);
                }
                return;
            }
            if key == "space"
                && event.keystroke.modifiers == Default::default()
                && !self.desktop.editing_search()
            {
                if !event.is_held {
                    self.control(player::Action::Toggle, cx);
                }
                return;
            }
            if window.is_fullscreen() {
                let player = &self.desktop.player;
                let command = match key {
                    "left" => player::Action::Seek(player.position - 5.),
                    "right" => player::Action::Seek(player.position + 5.),
                    "up" => player::Action::Volume(player.volume + 0.05),
                    "down" => player::Action::Volume(player.volume - 0.05),
                    _ => return,
                };
                self.control(command, cx);
            } else {
                self.desktop.key(event, cx);
            }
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
        let key = &event.keystroke;
        if *submitting
            || key.modifiers.control
            || key.modifiers.alt
            || (cfg!(target_os = "macos") && key.modifiers.platform)
        {
            return;
        }
        if code.edit(&key.key, key.key_char.as_deref()) {
            if key.key_char.is_some() {
                *error = false;
            }
            cx.notify();
        }
    }

    fn content(
        &self,
        dark: bool,
        window: &Window,
        frame: Option<scramble::Frame>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let text = self.language.strings();
        let animated = |label| scramble::label(label, frame);
        let fallback = || rgb(if dark { 0x82ccff } else { 0x005fb8 });
        #[cfg(target_os = "macos")]
        let accent = fallback();
        #[cfg(windows)]
        let accent = {
            let shade = if dark {
                UIColorType::AccentLight2
            } else {
                UIColorType::AccentDark1
            };
            self.colors
                .as_ref()
                .and_then(|settings| settings.GetColorValue(shade).ok())
                .map(|c| rgb(u32::from_be_bytes([0, c.R, c.G, c.B])))
                .unwrap_or_else(fallback)
        };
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
            State::Qr { .. } => match self.session {
                LoginSession::Rejected(Error::ExpiredToken) => text.qr_session_expired,
                LoginSession::Rejected(_) => text.qr_session_rejected,
                _ => text.qr_hint,
            },
            State::Expired => text.qr_expired,
            State::Cancelled => text.qr_cancelled,
            State::QrError => text.qr_error,
            State::QrNotConfigured => text.qr_not_configured,
            State::Otp { error: true, .. } => text.code_error,
            State::Otp {
                submitting: true, ..
            } => text.code_confirming,
            State::Otp { .. } => text.code_hint,
            State::SessionReadError => text.session_read_error,
            State::SessionClearError => text.session_clear_error,
            State::Failed(Error::InvalidToken) => text.invalid,
            State::Failed(Error::ExpiredToken) => text.session_expired,
            State::Failed(Error::Vk(3 | 7 | 15 | 201) | Error::Http(403)) => text.denied,
            State::Failed(Error::Vk(8)) => text.bad_request,
            State::Failed(Error::InvalidResponse) => text.bad_response,
            State::Failed(Error::Unavailable | Error::Vk(_) | Error::Http(_)) => text.network,
            State::Failed(Error::Timeout) => text.timeout,
            State::Preparing(_) => text.media,
            State::SignedIn(library) => match &library.tracks {
                Ok(tracks) if tracks.is_empty() => text.empty,
                Ok(_) => text.tracks,
                Err(Error::ExpiredToken | Error::InvalidToken) => text.music_denied,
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
            let theme = desktop::Theme::new(dark, accent, frame, window.viewport_size().width);
            let desktop = if window.is_fullscreen() {
                self.desktop.full_player(
                    library,
                    theme,
                    text,
                    window.viewport_size().height / px(1.),
                    cx,
                )
            } else {
                self.desktop
                    .render(library, theme, self.language, message, detail, cx)
                    .child(titlebar(
                        window,
                        dark,
                        Some(self.desktop.title_menu(theme, cx)),
                        Some(self.desktop.title_search(theme, text, cx)),
                        Some(self.desktop.title_account(library, theme, text, cx)),
                    ))
            };
            return desktop
                .children(self.desktop.restriction_dialog(theme, text, cx))
                .children(self.desktop.confirm_dialog(theme, text, cx));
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
            .children(LOGO.clone().map(|logo| gpui::img(logo).size(px(64.))))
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
                let ready = code.complete() && !*submitting;
                card.child(code.fields(
                    self.focus.is_focused(window) && window.is_window_active(),
                    *submitting,
                    *error,
                    dark,
                    accent,
                    cx,
                ))
                .child(
                    button(text.code_submit, true)
                        .id("code-submit")
                        .mt(px(14.))
                        .when(!ready, |s| s.opacity(0.45).cursor_default())
                        .when(ready, |s| {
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
            State::SessionClearError => card.child(
                button(text.retry, true)
                    .id("retry-clear")
                    .mt(px(20.))
                    .on_click(cx.listener(|this, _, _, cx| this.logout(cx))),
            ),
            State::SessionReadError | State::Failed(_) => card
                .when(self.desktop.session_save_error, |card| {
                    card.child(
                        div()
                            .mt(px(8.))
                            .text_center()
                            .child(animated(text.session_save_error)),
                    )
                })
                .when(matches!(self.state, State::SessionReadError), |card| {
                    card.child(
                        button(text.retry, true)
                            .id("retry-storage")
                            .mt(px(20.))
                            .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
                    )
                })
                .when(self.session.current().is_some(), |card| {
                    card.child(button(text.retry, true).id("retry").mt(px(20.)).on_click(
                        cx.listener(|this, _, _, cx| this.prepare(library::Refresh::Full, cx)),
                    ))
                })
                .child(
                    button(
                        text.qr_login,
                        matches!(self.session, LoginSession::Rejected(_)),
                    )
                    .id("qr-login")
                    .mt(px(10.))
                    .on_click(cx.listener(|this, _, _, cx| this.start_qr(false, cx))),
                ),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .font_family(UI_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(rgb(if dark { 0xffffff } else { 0x191919 }))
            .child(titlebar(window, dark, None, None, None).h(px(32.)))
            .child(card)
            .child(
                div()
                    .flex()
                    .mt(px(20.))
                    .child(link(text.switch_to).id("language").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.switch_language(cx);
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
        if matches!(self.state, State::SignedIn(_)) {
            self.desktop.animate(window);
        }
        let animated = self.desktop.animations();
        if let State::Otp { code, .. } = &mut self.state
            && code.animate(Instant::now(), animated)
        {
            window.request_animation_frame();
        }
        let frame = self.scramble.as_ref().and_then(scramble::Scramble::frame);
        if frame.is_some() || matches!(self.state, State::Preparing(_) | State::LoadingQr(_)) {
            window.request_animation_frame();
        } else {
            self.scramble = None;
        }
        let mut root = div()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Login")
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.submit_code(cx)));
        #[cfg(target_os = "macos")]
        {
            root = root
                .bg(rgb(if dark { 0x202022 } else { 0xf3f3f5 }))
                .on_action(|_: &macos::Minimize, window, _| window.minimize_window());
        }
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
                                self.content(theme, window, frame, cx)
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
        root.child(self.content(dark, window, frame, cx))
    }
}

fn main() {
    #[cfg(windows)]
    if !instance::claim(update::just_updated()) {
        // Autostart does not open a window that is already in the tray.
        if !autostart::starts_in_tray() {
            instance::show_running();
        }
        return;
    }
    media_cache::init();
    update::clean();
    let app = gpui_platform::application();
    #[cfg(target_os = "macos")]
    app.on_reopen(macos::show);
    app.run(|cx: &mut App| {
        #[cfg(windows)]
        identity::register(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([
            #[cfg(windows)]
            gpui::KeyBinding::new("ctrl-q", Quit, None),
            #[cfg(target_os = "macos")]
            gpui::KeyBinding::new("cmd-q", Quit, None),
            gpui::KeyBinding::new("enter", Submit, Some("Login")),
        ]);
        let desktop = desktop::Desktop::load();
        #[cfg(windows)]
        let in_tray = autostart::starts_in_tray();
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("MusicX+".into()),
                    appears_transparent: true,
                    #[cfg(target_os = "macos")]
                    traffic_light_position: Some(gpui::point(px(14.), px(15.))),
                    #[cfg(windows)]
                    traffic_light_position: None,
                }),
                #[cfg(target_os = "macos")]
                app_owns_titlebar_drag: true,
                window_bounds: Some(desktop.window_bounds(cx)),
                window_min_size: Some(size(px(420.), px(630.))),
                #[cfg(windows)]
                window_background: WindowBackgroundAppearance::MicaBackdrop,
                #[cfg(windows)]
                show: !in_tray,
                #[cfg(windows)]
                focus: !in_tray,
                ..Default::default()
            },
            move |window, cx| {
                let language = Language::load();
                #[cfg(windows)]
                {
                    tray::install(window, language);
                    cx.on_app_quit(|_| {
                        tray::remove();
                        async {}
                    })
                    .detach();
                }
                #[cfg(windows)]
                if in_tray {
                    let (show, shown) = async_channel::bounded(1);
                    if !tray::start_hidden(window, show.clone()) {
                        let _ = show.try_send(());
                    }
                    window
                        .spawn(cx, async move |cx| {
                            if shown.recv().await.is_ok() {
                                let _ = cx.update(|window, _| window.activate_window());
                            }
                        })
                        .detach();
                }
                #[cfg(target_os = "macos")]
                macos::install(window, language, cx);
                let view = cx.new(|cx| {
                    cx.observe_window_appearance(window, |view: &mut Login, _, cx| {
                        view.theme_changed = view.desktop.animations().then(Instant::now);
                        cx.notify();
                    })
                    .detach();
                    cx.observe_window_bounds(window, |view, window, cx| {
                        // A hidden window does not report its real size and state.
                        #[cfg(windows)]
                        if tray::hidden(window) {
                            return;
                        }
                        view.remember_window(window.window_bounds(), cx);
                    })
                    .detach();
                    cx.on_release(|view, _| view.desktop.flush_prefs()).detach();
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    Login {
                        desktop,
                        pages: None,
                        language,
                        scramble: None,
                        theme_changed: None,
                        #[cfg(windows)]
                        colors: system_colors(cx),
                        state: State::LoadingQr(Instant::now()),
                        session: LoginSession::Empty,
                        task: None,
                        focus,
                    }
                });
                // Rendering stops while the window is minimized, but notifications do not.
                let mut shown = String::from("MusicX+");
                window
                    .observe(&view, cx, move |view, window, cx| {
                        let title = view.read(cx).desktop.player.window_title();
                        if title != shown {
                            window.set_window_title(&title);
                            shown = title;
                        }
                    })
                    .detach();
                #[cfg(windows)]
                {
                    let (clicks, actions) = async_channel::unbounded();
                    thumbbar::install(window, clicks);
                    cx.observe(&view, |view, cx| thumbbar::update(view.read(cx).thumbbar()))
                        .detach();
                    view.update(cx, |_, cx| {
                        cx.spawn(async move |view, cx| {
                            while let Ok(action) = actions.recv().await {
                                let _ = view.update(cx, |this, cx| this.control(action, cx));
                            }
                        })
                        .detach();
                    });
                }
                view.update(cx, |this, cx| {
                    this.restore(cx);
                    this.check_updates_at_start(cx);
                });
                view
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
