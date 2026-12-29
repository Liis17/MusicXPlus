#![windows_subsystem = "windows"]

mod i18n;
mod scramble;
mod tray;

use i18n::Language;

gpui::actions!(musicx, [Quit]);

use gpui::{
    App, Bounds, Context, FontWeight, TitlebarOptions, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowOptions, canvas, div, fill,
    point, prelude::*, px, rgb, rgba, size, svg,
};
use qrcode::{Color, EcLevel, QrCode};
use std::{rc::Rc, time::Instant};
use windows::{
    Foundation::TypedEventHandler,
    UI::ViewManagement::{UIColorType, UISettings},
};

struct Login {
    language: Language,
    scramble: Option<scramble::Scramble>,
    theme_changed: Option<Instant>,
    colors: Option<UISettings>,
    code: Rc<QrCode>,
    show_help: bool,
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

fn qr_tile(code: Rc<QrCode>) -> impl IntoElement {
    let width = code.width();
    let side = px(width as f32 * 5.);
    let modules = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut square = |x: usize, y: usize, cells: usize, radius: f32, color| {
                let origin = bounds.origin + point(px(x as f32 * 5.), px(y as f32 * 5.));
                let edge = px(cells as f32 * 5.);
                window.paint_quad(
                    fill(Bounds::new(origin, size(edge, edge)), rgb(color))
                        .corner_radii(px(radius)),
                );
            };
            for y in 0..width {
                for x in 0..width {
                    if (x < 7 && (y < 7 || y >= width - 7)) || (x >= width - 7 && y < 7) {
                        continue;
                    }
                    if code[(x, y)] == Color::Dark {
                        square(x, y, 1, 1.1, 0x101010);
                    }
                }
            }
            for (x, y) in [(0, 0), (width - 7, 0), (0, width - 7)] {
                square(x, y, 7, 7., 0x101010);
                square(x + 1, y + 1, 5, 3., 0xffffff);
                square(x + 2, y + 2, 3, 3., 0x101010);
            }
        },
    );
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .size(side + px(40.))
        .rounded(px(16.))
        .bg(rgb(0xffffff))
        .child(modules.size(side))
        .child(
            div()
                .absolute()
                .p(px(5.))
                .rounded(px(11.))
                .bg(rgb(0xffffff))
                .child(
                    svg()
                        .data(include_bytes!("vk.svg"))
                        .size(px(30.))
                        .text_color(rgb(0x0077ff)),
                ),
        )
}

impl Login {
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
        let button = |label: &'static str| {
            div()
                .flex()
                .w_full()
                .h(px(36.))
                .justify_center()
                .items_center()
                .rounded(px(5.))
                .bg(surface)
                .border_1()
                .border_color(rgba(if dark { 0xffffff14 } else { 0x00000020 }))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(if dark { 0xffffff1a } else { 0xffffffff })))
                .child(animated(label))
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
            .child(
                div()
                    .w(px(368.))
                    .px(px(30.))
                    .py(px(if self.show_help { 14. } else { 30. }))
                    .flex()
                    .flex_col()
                    .items_center()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgba(0x00000015))
                    .bg(surface)
                    .child(qr_tile(self.code.clone()))
                    .child(
                        div()
                            .mt(px(20.))
                            .text_size(px(22.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(animated(text.title)),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .text_color(secondary)
                            .child(animated(text.scan)),
                    )
                    .child(
                        link(if self.show_help {
                            text.hide_hint
                        } else {
                            text.show_hint
                        })
                        .id("instructions")
                        .mt(px(6.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_help = !this.show_help;
                            cx.notify();
                        })),
                    )
                    .when(self.show_help, |s| {
                        s.child(
                            div()
                                .mt(px(10.))
                                .text_center()
                                .text_color(secondary)
                                .child(animated(text.hint)),
                        )
                    })
                    .child(
                        button(text.other)
                            .id("other")
                            .mt(px(24.))
                            .on_click(|_, _, cx| cx.open_url("https://vk.com/")),
                    )
                    .child(
                        button(text.signup)
                            .id("signup")
                            .mt(px(10.))
                            .on_click(|_, _, cx| cx.open_url("https://vk.com/join")),
                    ),
            )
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
        if frame.is_some() {
            window.request_animation_frame();
        } else {
            self.scramble = None;
        }
        let maximized = window.is_maximized();
        let mut root = div().size_full();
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
        cx.bind_keys([gpui::KeyBinding::new("ctrl-q", Quit, None)]);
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
                    Login {
                        language: Language::load(),
                        scramble: None,
                        theme_changed: None,
                        colors: system_colors(cx),
                        code: Rc::new(
                            QrCode::with_error_correction_level(
                                b"MusicXPlus: VK ID demo (no sign-in)",
                                EcLevel::H,
                            )
                            .unwrap(),
                        ),
                        show_help: false,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
