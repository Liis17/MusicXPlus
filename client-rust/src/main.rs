#![windows_subsystem = "windows"]

mod i18n;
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

struct QrScreen {
    language: Language,
    scramble: Option<scramble::Scramble>,
    theme_changed: Option<Instant>,
    colors: Option<UISettings>,
    status: qr::Status,
    task: Option<gpui::Task<()>>,
    qr_focus: gpui::FocusHandle,
}

fn system_colors(cx: &mut Context<QrScreen>) -> Option<UISettings> {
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

impl QrScreen {
    fn paste_screenshot(&mut self, cx: &mut Context<Self>) {
        if self.status == qr::Status::Checking {
            return;
        }
        self.status = qr::Status::Checking;
        let clipboard = cx.read_from_clipboard_async();
        self.task = Some(cx.spawn(async move |view, cx| {
            let item = clipboard.await.ok().flatten();
            let status = smol::unblock(move || qr::check(item)).await;
            let _ = view.update(cx, |this, cx| {
                this.status = status;
                cx.notify();
            });
        }));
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
        let message = match self.status {
            qr::Status::Ready => text.qr_hint,
            qr::Status::Checking => text.qr_checking,
            qr::Status::NoImage => text.qr_no_image,
            qr::Status::Invalid => text.qr_invalid,
            qr::Status::NotFound => text.qr_missing,
            qr::Status::Found => text.qr_result,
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
                    .child(animated(if self.status == qr::Status::Found {
                        text.qr_found
                    } else {
                        text.qr_check
                    })),
            )
            .child(
                div()
                    .mt(px(8.))
                    .text_center()
                    .text_color(secondary)
                    .child(animated(message)),
            )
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
                    .when(self.status != qr::Status::Checking, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(accent.opacity(0.12)))
                            .on_click(cx.listener(|this, _, _, cx| this.paste_screenshot(cx)))
                    }),
            );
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

impl Render for QrScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let frame = self.scramble.as_ref().and_then(scramble::Scramble::frame);
        if frame.is_some() {
            window.request_animation_frame();
        } else {
            self.scramble = None;
        }
        let maximized = window.is_maximized();
        let mut root = div()
            .size_full()
            .track_focus(&self.qr_focus)
            .key_context("QrCheck")
            .on_action(cx.listener(|this, _: &PasteScreenshot, _, cx| this.paste_screenshot(cx)));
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
                    cx.observe_window_appearance(window, |view: &mut QrScreen, _, cx| {
                        view.theme_changed = Some(Instant::now());
                        cx.notify();
                    })
                    .detach();
                    let qr_focus = cx.focus_handle();
                    window.focus(&qr_focus, cx);
                    QrScreen {
                        language: Language::load(),
                        scramble: None,
                        theme_changed: None,
                        colors: system_colors(cx),
                        status: qr::Status::Ready,
                        task: None,
                        qr_focus,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
