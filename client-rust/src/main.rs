#![windows_subsystem = "windows"]

use gpui::{
    App, Bounds, Context, FontWeight, TitlebarOptions, Window, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, canvas, div, fill, point, prelude::*,
    px, rgb, rgba, size, svg,
};
use qrcode::{Color, EcLevel, QrCode};
use std::rc::Rc;

struct Login {
    code: Rc<QrCode>,
    show_help: bool,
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

impl Render for Login {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let accent = rgb(if dark { 0x82ccff } else { 0x005fb8 });
        let secondary = rgb(if dark { 0xc7c7c7 } else { 0x565656 });
        let surface = rgba(if dark { 0xffffff0e } else { 0xffffffb0 });
        let link = |label: &'static str| {
            div()
                .cursor_pointer()
                .text_color(accent)
                .hover(|s| s.underline())
                .child(label)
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
                .child(label)
        };

        div()
            .size_full()
            .bg(rgba(if dark { 0x20202099 } else { 0xf3f3f399 }))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .font_family("Segoe UI")
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(rgb(if dark { 0xffffff } else { 0x191919 }))
            .child(
                div()
                    .w(px(368.))
                    .p(px(30.))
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
                            .child("Вход ВКонтакте"),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .text_color(secondary)
                            .child("Наведите камеру телефона на QR-код"),
                    )
                    .child(
                        link(if self.show_help {
                            "Скрыть подсказку"
                        } else {
                            "Как войти по QR-коду"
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
                                .child("Это демонстрационный код. Вход в аккаунт пока недоступен."),
                        )
                    })
                    .child(
                        button("Войти другим способом")
                            .id("other")
                            .mt(px(24.))
                            .on_click(|_, _, cx| cx.open_url("https://vk.com/")),
                    )
                    .child(
                        button("Создать аккаунт")
                            .id("signup")
                            .mt(px(10.))
                            .on_click(|_, _, cx| cx.open_url("https://vk.com/join")),
                    ),
            )
            .child(
                link("Помощь")
                    .id("help")
                    .mt(px(20.))
                    .on_click(|_, _, cx| cx.open_url("https://vk.com/support")),
            )
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("MusicXPlus".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(420.), px(630.))),
                window_background: WindowBackgroundAppearance::Blurred,
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| Login {
                    code: Rc::new(
                        QrCode::with_error_correction_level(
                            b"MusicXPlus: VK ID demo (no sign-in)",
                            EcLevel::H,
                        )
                        .unwrap(),
                    ),
                    show_help: false,
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
