use crate::{ACCOUNT_WIDTH, DESKTOP_TITLE_HEIGHT, Language, Quit, desktop::HIDE_ON_CLOSE};
use gpui::{App, Div, KeyBinding, Menu, MenuItem, MouseButton, Window, div, prelude::*, px};
use std::sync::atomic::Ordering;

gpui::actions!(musicx, [Show, Hide, Close, Minimize]);

pub fn show(cx: &mut App) {
    cx.activate(true);
    if let Some(handle) = cx.windows().first() {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    }
}

fn close(cx: &App) {
    if HIDE_ON_CLOSE.load(Ordering::Relaxed) {
        cx.hide();
    } else {
        cx.quit();
    }
}

pub fn install(window: &Window, language: Language, cx: &mut App) {
    cx.on_action(|_: &Show, cx| show(cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &Close, cx| close(cx));
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-w", Close, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    menus(language, cx);
    // Keep the single window and its login/queue alive for a Dock reopen.
    window.on_window_should_close(cx, |_, cx| {
        close(cx);
        false
    });
}

pub fn menus(language: Language, cx: &App) {
    let s = language.strings();
    cx.set_menus([
        Menu::new("MusicX+").items([
            MenuItem::action(s.hide_app, Hide),
            MenuItem::Separator,
            MenuItem::action(s.quit_app, Quit),
        ]),
        Menu::new(s.window_menu).items([
            MenuItem::action(s.minimize, Minimize),
            MenuItem::action(s.close_window, Close),
            MenuItem::Separator,
            MenuItem::action(s.show_window, Show),
        ]),
    ]);
    cx.set_dock_menu(vec![MenuItem::action(s.show_window, Show)]);
}

pub fn drag_area(area: Div) -> Div {
    area.h_full()
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
}

pub fn titlebar(
    window: &Window,
    _dark: bool,
    menu: Option<Div>,
    search: Option<gpui::AnyElement>,
    account: Option<gpui::AnyElement>,
) -> Div {
    // Reserve the left edge for the native close, minimize and zoom buttons.
    let buttons = px(86.);
    let bar = div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(DESKTOP_TITLE_HEIGHT))
        .flex()
        .items_center()
        .child(drag_area(div()).w(buttons));
    let Some(search) = search else {
        return bar.child(drag_area(div()).flex_1());
    };
    let width = window.viewport_size().width;
    let leading = buttons + px(64.);
    let field = px(360.).min(width - leading - px(ACCOUNT_WIDTH + 12.));
    let left = ((width - field) * 0.5).max(leading);
    bar.children(menu)
        .child(drag_area(div()).w(left - leading))
        .child(div().w(field).child(search))
        .child(
            drag_area(div())
                .flex_1()
                .flex()
                .items_center()
                .justify_end()
                .when(width - left - field >= px(ACCOUNT_WIDTH + 70.), |d| {
                    d.child(
                        div()
                            .pr(px(8.))
                            .text_size(px(12.))
                            .opacity(0.4)
                            .child(env!("CARGO_PKG_VERSION")),
                    )
                }),
        )
        .children(account)
}
