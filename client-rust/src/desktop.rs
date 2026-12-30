use crate::{
    Language, Login,
    i18n::Strings,
    library::{self, Library, Track, TrackSource},
    player::Action,
    scramble,
};
#[cfg(windows)]
use crate::{autostart::Autostart, tray};
use gpui::{
    Bounds, Context, Div, FontWeight, Pixels, Rgba, WindowBounds, div, prelude::*, px, rgb, rgba,
    size,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

pub static HIDE_ON_CLOSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[path = "catalog.rs"]
mod catalog;
#[path = "collection_grid.rs"]
mod collection_grid;
#[path = "dialog.rs"]
pub(crate) mod dialog;
#[path = "player_ui.rs"]
mod player_ui;
#[path = "restriction.rs"]
mod restriction;
use dialog::Confirm;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Music,
    ForYou,
    Queue,
    Profile,
    Settings,
    Search,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Tracks,
    Playlists,
    Albums,
    Artists,
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    compact: bool,
    disable_animations: bool,
    quit_on_close: bool,
    window_size: (f32, f32),
    maximized: bool,
    volume: f64,
    unmuted: f64,
    normalize: bool,
    #[cfg(windows)]
    tray_icon: tray::IconStyle,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            compact: false,
            disable_animations: false,
            quit_on_close: false,
            window_size: (1280., 720.),
            maximized: false,
            volume: 0.75,
            unmuted: 0.75,
            normalize: false,
            #[cfg(windows)]
            tray_icon: Default::default(),
        }
    }
}
#[derive(Default)]
pub(crate) struct Transition {
    pub(crate) value: f32,
    pub(crate) target: f32,
    start: Option<(Instant, f32)>,
}

impl Transition {
    pub(crate) fn begin(&mut self, from: f32, target: f32, animated: bool) {
        self.value = if animated { from } else { target };
        self.target = target;
        self.start = (self.value != target).then(|| (Instant::now(), from));
    }

    pub(crate) fn advance(&mut self, now: Instant, duration: f32) -> bool {
        let Some((start, from)) = self.start else {
            return false;
        };
        let t = now.duration_since(start).as_secs_f32() / duration;
        if t >= 1. {
            self.value = self.target;
            self.start = None;
            return false;
        }
        self.value = self.target + (from - self.target) * (1. - t).powi(3);
        true
    }
}

#[derive(Default)]
struct Navigation {
    page: Page,
    tab: Tab,
    group: Option<(String, String)>,
    before_group: Option<(crate::search::Search, crate::scroll::Scroll)>,
    search: crate::search::Search,
    page_entry: Transition,
    tab_entry: Transition,
    // The open drop-down list in the settings.
    menu: Option<&'static str>,
    scroll: crate::scroll::Scroll,
}
impl Navigation {
    fn end_drag(&mut self) {
        self.search.selecting = false;
        self.scroll.end_drag();
    }

    fn search_changed(&mut self) {
        self.menu = None;
        // Results from VK stay in place until the next request.
        if self.page != Page::Search {
            self.scroll = Default::default();
        }
    }
}
#[derive(Default)]
pub struct Desktop {
    pub covers: crate::covers::Covers,
    pub player: crate::player::Player,
    sliders: player_ui::Sliders,
    track_slide: player_ui::TrackSlide,
    nav: Navigation,
    catalog: catalog::Catalog,
    restriction: Option<restriction::Dialog>,
    confirm: Option<Confirm>,
    before_queue: Option<Navigation>,
    collapse: Transition,
    account_menu: bool,
    prefs: Preferences,
    pending_save: Option<gpui::Task<()>>,
    account: u64,
    save_error: bool,
    pub session_save_error: bool,
    pub renewal: Option<Result<(), library::Error>>,
    #[cfg(windows)]
    autostart: Autostart,
}

fn path(file: &str) -> Option<PathBuf> {
    Some(crate::paths::data()?.join(file))
}
fn read<T: serde::de::DeserializeOwned + Default>(file: &str) -> T {
    path(file)
        .and_then(|p| fs::read(p).ok())
        .and_then(|v| serde_json::from_slice(&v).ok())
        .unwrap_or_default()
}
fn write(file: &str, value: &impl Serialize) -> std::io::Result<()> {
    let file = path(file).ok_or(std::io::ErrorKind::NotFound)?;
    fs::create_dir_all(file.parent().unwrap())?;
    fs::write(file, serde_json::to_vec(value)?)
}
impl Login {
    pub(super) fn switch_language(&mut self, _cx: &mut gpui::App) {
        self.language = self.language.other();
        #[cfg(windows)]
        crate::tray::MENU_LANGUAGE.set(self.language);
        #[cfg(target_os = "macos")]
        crate::macos::menus(self.language, _cx);
        self.desktop.save_error = self.language.save().is_err();
        self.scramble = self.desktop.animations().then(scramble::Scramble::new);
    }

    pub(super) fn remember_window(&mut self, bounds: WindowBounds, cx: &mut Context<Self>) {
        let (bounds, maximized) = match bounds {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) => (bounds, true),
            WindowBounds::Fullscreen(_) => return,
        };
        let size = (bounds.size.width / px(1.), bounds.size.height / px(1.));
        let prefs = &mut self.desktop.prefs;
        if (prefs.window_size, prefs.maximized) != (size, maximized) {
            prefs.window_size = size;
            prefs.maximized = maximized;
            self.save_later(cx);
        }
    }

    pub(super) fn remember_volume(&mut self, cx: &mut Context<Self>) {
        self.desktop.prefs.volume = self.desktop.player.volume;
        self.desktop.prefs.unmuted = self.desktop.player.unmuted;
        self.save_later(cx);
    }

    // Resizing and slider drags change preferences on every mouse move.
    fn save_later(&mut self, cx: &mut Context<Self>) {
        self.desktop.pending_save = Some(cx.spawn(async move |view, cx| {
            smol::Timer::after(Duration::from_millis(500)).await;
            let _ = view.update(cx, |this, cx| {
                this.desktop.flush_prefs();
                cx.notify();
            });
        }));
    }
}

impl Desktop {
    pub fn load() -> Self {
        let prefs: Preferences = read("settings.json");
        HIDE_ON_CLOSE.store(!prefs.quit_on_close, std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        prefs.tray_icon.apply();
        Self {
            prefs,
            #[cfg(windows)]
            autostart: Autostart::load(),
            ..Self::default()
        }
    }
    pub fn window_bounds(&self, cx: &gpui::App) -> WindowBounds {
        let (width, height) = self.prefs.window_size;
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        if self.prefs.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }
    pub fn flush_prefs(&mut self) {
        if self.pending_save.take().is_some() {
            self.save_prefs();
        }
    }
    fn save_prefs(&mut self) {
        self.save_error = write("settings.json", &self.prefs).is_err();
    }
    pub fn animations(&self) -> bool {
        !self.prefs.disable_animations
    }
    #[cfg(any(windows, test))]
    pub fn normalization(&self) -> bool {
        self.prefs.normalize
    }
    pub fn reset(&mut self) {
        self.player = Default::default();
        self.player.volume = self.prefs.volume;
        self.player.unmuted = self.prefs.unmuted;
        self.sliders = Default::default();
        self.track_slide = Default::default();
        self.nav = Navigation::default();
        self.catalog = Default::default();
        self.restriction = None;
        self.confirm = None;
        self.before_queue = None;
        self.collapse = Transition::default();
        self.account_menu = false;
        self.account = 0;
    }
    pub fn open(&mut self, user: u64) {
        if self.account != user {
            self.reset();
            self.account = user;
        }
    }
    fn navigate(&mut self, page: Page) {
        self.account_menu = false;
        let animate = self.nav.page != page && self.animations();
        let next = Navigation {
            page,
            ..Default::default()
        };
        if page == Page::Queue {
            if self.nav.page == Page::Queue {
                return;
            }
            self.nav.end_drag();
            self.nav.search.active = false;
            self.nav.menu = None;
            self.before_queue = Some(std::mem::replace(&mut self.nav, next));
        } else if let Some(saved) = self.before_queue.take().filter(|n| n.page == page) {
            self.nav = saved;
        } else {
            self.catalog.close_selection(&self.player.queue);
            self.nav = next;
        }
        self.nav.page_entry.begin(1., 0., animate);
        self.reveal_queue_track();
    }

    fn toggle_queue(&mut self) {
        let page = self.before_queue.as_ref().map_or(Page::Queue, |n| n.page);
        self.navigate(page);
    }

    pub fn reveal_queue_track(&self) {
        if self.nav.page == Page::Queue
            && let Some(row) = self
                .queue_rows()
                .iter()
                .position(|row| row.count == self.player.queue.cursor + 1)
        {
            self.nav
                .scroll
                .handle
                .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
        }
    }

    pub fn editing_search(&self) -> bool {
        self.nav.search.active
    }

    fn select_tab(&mut self, tab: Tab) {
        self.close_group();
        let animate = self.animations();
        let nav = &mut self.nav;
        if tab != nav.tab {
            let direction = if tab as usize > nav.tab as usize {
                1.
            } else {
                -1.
            };
            nav.tab_entry.begin(direction, 0., animate);
        }
        nav.tab = tab;
        nav.scroll = Default::default();
        nav.group = None;
        nav.search.active = false;
    }

    fn close_group(&mut self) {
        if let Some((search, scroll)) = self.nav.before_group.take() {
            self.nav.search = search;
            self.nav.scroll = scroll;
        }
        self.nav.group = None;
        self.catalog.close_selection(&self.player.queue);
    }

    fn toggle_sidebar(&mut self) {
        // Reverse from the last painted width, even on repeated clicks.
        self.collapse.begin(
            self.collapse.value,
            1. - self.collapse.target,
            self.animations(),
        );
    }

    pub fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Login>) {
        if self.account_menu && event.keystroke.key == "escape" {
            self.account_menu = false;
            cx.notify();
            return;
        }
        if self.nav.page == Page::Queue
            && event.keystroke.key == "escape"
            && !self.nav.search.active
            && self.nav.search.text.is_empty()
        {
            self.toggle_queue();
            cx.notify();
            return;
        }
        let n = &mut self.nav;
        let k = &event.keystroke;
        let old = n.search.text.clone();
        if k.key == "escape" {
            if n.menu.is_some() {
                n.menu = None;
            } else if n.search.active || !n.search.text.is_empty() {
                n.search = Default::default();
            } else if n.group.is_some() {
                self.close_group();
                cx.notify();
                return;
            }
        } else if k.modifiers.secondary(cx) && k.key == "f" {
            n.search.select_all();
        } else if n.search.active {
            n.search.key(event, cx);
        } else {
            return;
        }
        if n.search.text != old {
            n.search_changed();
        }
        cx.notify();
    }

    pub fn animate(&mut self, window: &gpui::Window) {
        let now = Instant::now();
        let mut moving = self.nav.scroll.advance();
        moving |= self.collapse.advance(now, 0.21);
        moving |= self.nav.page_entry.advance(now, 0.18);
        moving |= self.nav.tab_entry.advance(now, 0.16);
        let backwards = self.player.origin == crate::player::PlayFrom::Previous;
        let animated = self.animations();
        self.track_slide
            .follow(self.player.queue.current(), backwards, animated);
        moving |= self.track_slide.advance(now);
        if moving {
            window.request_animation_frame();
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "macos_icons.rs"]
mod macos_icons;
#[cfg(target_os = "macos")]
use macos_icons::icon;

#[cfg(windows)]
fn icon(glyph: &'static str, size: f32) -> Div {
    div()
        .font_family("Segoe Fluent Icons")
        .text_size(px(size))
        .line_height(px(size + 2.))
        .child(glyph)
}
#[derive(Clone, Copy)]
pub struct Theme {
    accent: Rgba,
    muted: Rgba,
    card: Rgba,
    hover: Rgba,
    edge: Rgba,
    ink: Rgba,
    frame: Option<scramble::Frame>,
    width: f32,
    stage: bool,
    narrow: bool,
    small: bool,
    dark: bool,
}
impl Theme {
    pub fn new(dark: bool, accent: Rgba, frame: Option<scramble::Frame>, width: Pixels) -> Self {
        Self {
            accent,
            frame,
            width: width / px(1.),
            stage: false,
            dark,
            narrow: width < px(860.),
            small: width < px(660.),
            ink: rgb(if dark { 0xffffff } else { 0x191919 }),
            muted: rgb(if dark { 0xc7c7c7 } else { 0x565656 }),
            card: rgba(if dark { 0xffffff0e } else { 0xffffffb0 }),
            edge: rgba(if dark { 0xffffff14 } else { 0x00000013 }),
            hover: rgba(if dark { 0xffffff14 } else { 0x0000000c }),
        }
    }
    fn label(self, s: &'static str) -> gpui::AnyElement {
        scramble::label(s, self.frame)
    }
    fn button(self, caption: &'static str) -> Div {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(32.))
            .px(px(14.))
            .rounded(px(4.))
            .border_1()
            .border_color(self.edge)
            .bg(self.card)
            .hover(move |s| s.bg(self.hover))
            .cursor_pointer()
            .child(self.label(caption))
    }
    fn marker(self) -> Div {
        div()
            .absolute()
            .left_0()
            .w(px(3.))
            .h(px(16.))
            .rounded_full()
            .bg(self.accent)
    }
}
fn avatar(lib: &Library, t: Theme, size: f32) -> gpui::AnyElement {
    if let Some(img) = lib.avatar.as_ref() {
        return gpui::img(img.clone())
            .size(px(size))
            .rounded_full()
            .into_any_element();
    }
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(t.accent.opacity(0.12))
        .text_color(t.accent)
        .child(icon("\u{e77b}", size * 0.45))
        .into_any_element()
}

impl Desktop {
    fn sidebar_width(&self, t: Theme) -> f32 {
        if t.narrow {
            64.
        } else {
            64. + 184. * (1. - self.collapse.value)
        }
    }

    pub fn render(
        &self,
        lib: &Library,
        t: Theme,
        lang: Language,
        message: &'static str,
        detail: Option<String>,
        cx: &mut Context<Login>,
    ) -> Div {
        let s = lang.strings();
        let sidebar = self.sidebar_width(t);
        let expanded = (sidebar - 64.) / 184.;
        let label_opacity = ((expanded - 0.35) / 0.65).max(0.);
        let entry = self.nav.page_entry.value;
        let nav = |page: Page, label: &'static str, glyph: &'static str, color: u32| {
            let selected = self.nav.page == page;
            div()
                .id(("nav", page as usize))
                .flex()
                .relative()
                .items_center()
                .h(px(40.))
                .rounded(px(5.))
                .when(selected, |d| d.bg(t.hover).child(t.marker()))
                .hover(move |d| d.bg(t.hover))
                .cursor_pointer()
                .child(
                    div()
                        .w(px(44.))
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .child(icon(glyph, 18.).text_color(rgb(color))),
                )
                .when(label_opacity > 0., |d| {
                    d.child(
                        div()
                            .truncate()
                            .opacity(label_opacity)
                            .child(t.label(label)),
                    )
                })
                .on_click(cx.listener(move |a, _, _, cx| a.show_page(page, cx)))
        };
        let side = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(sidebar))
            .px(px(10.))
            .pt(px(8.))
            .pb(px(14.))
            .gap(px(4.))
            .child(nav(
                Page::Music,
                s.music,
                "\u{e8d6}",
                if t.dark { 0x68ccff } else { 0x0078d4 },
            ))
            .child(nav(
                Page::ForYou,
                s.for_you,
                "\u{e734}",
                if t.dark { 0xf2bd76 } else { 0xb06a12 },
            ));
        let title = match self.nav.page {
            Page::Music => s.music,
            Page::ForYou => s.for_you,
            Page::Queue => s.queue,
            Page::Profile => s.profile,
            Page::Settings => s.app,
            Page::Search => s.search_page,
        };
        let queue = self.nav.page == Page::Queue;
        let music = !matches!(self.nav.page, Page::Profile | Page::Settings);
        let inset = px(if t.small { 12. } else { 32. });
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .mb(px(18.))
            .when(music, |d| d.pr(inset))
            .when(queue, |d| {
                d.child(
                    div()
                        .id("back-from-queue")
                        .size(px(32.))
                        .flex_shrink_0()
                        .rounded(px(5.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .cursor_pointer()
                        .hover(move |d| d.bg(t.hover))
                        .child(icon("\u{e72b}", 16.))
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.desktop.toggle_queue();
                            cx.notify();
                        })),
                )
            })
            .child(
                div()
                    .flex_1()
                    .text_size(px(if t.small { 22. } else { 28. }))
                    .line_height(px(38.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.label(title)),
            )
            .when(queue && !self.player.queue.order.is_empty(), |d| {
                let on = self.player.queue.shuffled;
                d.when(!t.small, |d| {
                    let q = &self.player.queue;
                    d.child(
                        div()
                            .id("reveal-current")
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_color(t.muted)
                            .hover(move |d| d.text_color(t.accent))
                            .cursor_pointer()
                            .child(icon("\u{e995}", 15.))
                            .child(format!("{} / {}", q.cursor + 1, q.order.len()))
                            .on_click(cx.listener(|a, _, _, cx| {
                                a.desktop.reveal_queue_track();
                                cx.notify();
                            })),
                    )
                })
                .child(
                    t.button(s.shuffle)
                        .id("shuffle-queue")
                        .gap(px(8.))
                        .child(icon("\u{e8b1}", 15.))
                        .when(on, |b| b.bg(t.accent.opacity(0.16)).text_color(t.accent))
                        .on_click(
                            cx.listener(move |a, _, _, cx| a.control(Action::Shuffle(!on), cx)),
                        ),
                )
            })
            .when(
                self.nav.page == Page::Music
                    && self.nav.tab == Tab::Tracks
                    && lib.page_error.is_some(),
                |d| {
                    d.when(!t.narrow, |d| {
                        let message = if lib.page_error.is_some_and(library::Error::rejects_session)
                        {
                            s.music_denied
                        } else {
                            s.page_error
                        };
                        d.child(div().text_color(t.muted).child(t.label(message)))
                    })
                    .child(t.button(s.retry).id("retry-page").on_click(cx.listener(
                        |a, _, _, cx| {
                            if matches!(&a.state, crate::State::SignedIn(lib) if lib.next.is_some())
                            {
                                a.load_pages(cx);
                            } else {
                                a.prepare(crate::library::Refresh::Full, cx);
                            }
                        },
                    )))
                },
            );
        let content = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .top(px(12. * entry))
            .opacity(1. - entry)
            .pt(px(14.))
            .pl(inset)
            .when(!music, |d| d.pr(inset))
            .pb(px(if music { 8. } else { 16. }))
            .child(header)
            .when(self.session_save_error, |d| {
                let retry = t
                    .button(s.retry)
                    .id("retry-session-save")
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.save_session();
                        cx.notify();
                    }));
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .mb(px(12.))
                        .when(music, |d| d.pr(inset))
                        .child(
                            div()
                                .flex_1()
                                .text_color(t.accent)
                                .child(t.label(s.session_save_error)),
                        )
                        .child(retry),
                )
            })
            .when(self.save_error, |d| {
                d.child(div().text_color(t.accent).child(t.label(s.storage_error)))
            })
            .child(if music {
                self.music(lib, t, lang, message, detail, cx)
                    .into_any_element()
            } else {
                self.settings(lib, t, lang, cx).into_any_element()
            });
        self.surface(t, cx)
            .pt(px(crate::DESKTOP_TITLE_HEIGHT))
            .child(
                div().flex().flex_1().min_h_0().child(side).child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .rounded_tl(px(10.))
                        .bg(rgba(if t.dark { 0xffffff06 } else { 0xffffff55 }))
                        .child(content),
                ),
            )
            .child(self.mini_player(lib, t, s, cx))
    }

    fn surface(&self, t: Theme, cx: &mut Context<Login>) -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(crate::UI_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(t.ink)
            .on_mouse_move(cx.listener(|a, event: &gpui::MouseMoveEvent, _, cx| {
                if a.desktop.sliders.dragging() {
                    a.drag_slider(event.position.x, event.pressed_button.is_none(), cx);
                    return;
                }
                let nav = &mut a.desktop.nav;
                if event.pressed_button != Some(gpui::MouseButton::Left) {
                    nav.end_drag();
                } else if nav.search.selecting {
                    nav.search.pointer(event.position.x, true);
                    cx.notify();
                } else if nav.scroll.drag(event.position.y) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|a, e: &gpui::MouseUpEvent, _, cx| {
                    a.desktop.nav.end_drag();
                    a.drag_slider(e.position.x, true, cx);
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|a, e: &gpui::MouseUpEvent, _, cx| {
                    a.desktop.nav.end_drag();
                    a.drag_slider(e.position.x, true, cx);
                }),
            )
    }

    pub fn toggle_fullscreen(&mut self, window: &gpui::Window, cx: &mut Context<Login>) {
        self.nav.end_drag();
        self.nav.search.active = false;
        self.nav.menu = None;
        self.account_menu = false;
        self.sliders = Default::default();
        window.toggle_fullscreen();
        cx.notify();
    }

    pub fn title_menu(&self, t: Theme, cx: &mut Context<Login>) -> Div {
        let slot = div().w(px(64.)).flex().items_center().justify_center();
        if t.narrow {
            #[cfg(windows)]
            let slot = slot
                .h_full()
                .window_control_area(gpui::WindowControlArea::Drag);
            #[cfg(target_os = "macos")]
            let slot = crate::macos::drag_area(slot);
            return slot.child(icon("\u{e8d6}", 20.).text_color(t.accent));
        }
        slot.child(
            div()
                .id("collapse")
                .cursor_pointer()
                .flex()
                .justify_center()
                .items_center()
                .w(px(44.))
                .h(px(36.))
                .rounded(px(5.))
                .hover(move |d| d.bg(t.hover))
                .child(icon("\u{e700}", 16.))
                .on_click(cx.listener(|a, _, _, cx| {
                    a.desktop.toggle_sidebar();
                    cx.notify();
                })),
        )
    }

    pub fn title_account(
        &self,
        lib: &Library,
        t: Theme,
        s: &Strings,
        cx: &mut Context<Login>,
    ) -> gpui::AnyElement {
        let item = |id, label, glyph, selected| {
            div()
                .id(id)
                .flex()
                .relative()
                .items_center()
                .gap(px(12.))
                .h(px(36.))
                .px(px(14.))
                .rounded(px(4.))
                .cursor_pointer()
                .when(selected, |d| d.bg(t.hover).child(t.marker()))
                .hover(move |d| d.bg(t.hover))
                .child(icon(glyph, 16.))
                .child(t.label(label))
        };
        let page = |id, label, glyph, page| {
            item(id, label, glyph, self.nav.page == page)
                .on_click(cx.listener(move |a, _, _, cx| a.show_page(page, cx)))
        };
        div()
            .relative()
            .w(px(crate::ACCOUNT_WIDTH))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("account")
                    .p(px(3.))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |d| d.bg(t.hover))
                    .child(avatar(lib, t, 28.))
                    // While open, on_mouse_down_out closes the menu. A click handler would reopen it.
                    .when(!self.account_menu, |d| {
                        d.on_click(cx.listener(|a, _, _, cx| {
                            a.desktop.account_menu = true;
                            cx.notify();
                        }))
                    }),
            )
            .when(self.account_menu, |d| {
                d.child(gpui::deferred(
                    div()
                        .id("account-menu")
                        .occlude()
                        .absolute()
                        .top(px(crate::DESKTOP_TITLE_HEIGHT))
                        .right_0()
                        .w(px(212.))
                        .rounded(px(8.))
                        .p(px(4.))
                        .shadow_md()
                        .bg(rgb(if t.dark { 0x303030 } else { 0xfafafa }))
                        .on_mouse_down_out(cx.listener(|a, _, _, cx| {
                            a.desktop.account_menu = false;
                            cx.notify();
                        }))
                        .child(page(
                            "account-profile",
                            s.profile,
                            "\u{e77b}",
                            Page::Profile,
                        ))
                        .child(page(
                            "account-settings",
                            s.settings,
                            "\u{e713}",
                            Page::Settings,
                        ))
                        .child(div().h(px(1.)).mx(px(-4.)).my(px(4.)).bg(t.edge))
                        .child(
                            item("account-logout", s.logout_account, "\u{f3b1}", false)
                                .on_click(cx.listener(|a, _, _, cx| a.ask(Confirm::Logout, cx))),
                        )
                        .child(
                            item("account-quit", s.close_app, "\u{e7e8}", false)
                                .on_click(cx.listener(|a, _, _, cx| a.ask(Confirm::Quit, cx))),
                        ),
                ))
            })
            .into_any_element()
    }

    pub fn title_search(&self, t: Theme, s: &Strings, cx: &mut Context<Login>) -> gpui::AnyElement {
        let active = self.nav.search.active;
        let hint = match self.nav.page {
            Page::Music => s.search,
            Page::ForYou => s.search_similar,
            Page::Queue => s.search_queue,
            Page::Profile => s.search_profile,
            Page::Settings => s.search_settings,
            Page::Search => s.search_vk,
        };
        div()
            .id("search")
            .flex()
            .items_center()
            .h(px(32.))
            .w_full()
            .px(px(12.))
            .gap(px(10.))
            .rounded_full()
            .bg(t.card)
            .border_1()
            .border_color(if active { t.accent } else { t.edge })
            .cursor_text()
            .when(active, |d| {
                d.on_mouse_down_out(cx.listener(|a, _, _, cx| {
                    a.desktop.nav.search.active = false;
                    cx.notify();
                }))
            })
            .child(icon("\u{e721}", 14.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .h(px(20.))
                    .overflow_hidden()
                    .when(self.nav.search.text.is_empty(), |d| {
                        d.child(
                            div()
                                .truncate()
                                .when(active, |hint| hint.pl(px(4.)))
                                .text_color(t.muted)
                                .child(t.label(hint)),
                        )
                    })
                    .child(self.nav.search.editor(t.accent)),
            )
            .when(self.nav.search.text.is_empty() && !active, |d| {
                d.child(div().text_size(px(12.)).text_color(t.muted).child(
                    if cfg!(target_os = "macos") {
                        "⌘F"
                    } else {
                        "Ctrl+F"
                    },
                ))
            })
            .when(!self.nav.search.text.is_empty(), |d| {
                d.child(
                    icon("\u{e711}", 12.)
                        .id("clear")
                        .cursor_pointer()
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.desktop.nav.search = Default::default();
                            a.desktop.nav.search_changed();
                            a.desktop.nav.search.active = true;
                            cx.notify();
                        })),
                )
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|a, event: &gpui::MouseDownEvent, _, cx| {
                    let search = &mut a.desktop.nav.search;
                    search.active = true;
                    search.selecting = event.click_count < 2;
                    if search.selecting {
                        search.pointer(event.position.x, event.modifiers.shift);
                    } else {
                        search.select_all();
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}

impl Desktop {
    fn settings(&self, lib: &Library, t: Theme, lang: Language, cx: &mut Context<Login>) -> Div {
        let s = lang.strings();
        let query = self.nav.search.text.trim().to_lowercase();
        let found = |texts: &[&str]| texts.iter().any(|v| v.to_lowercase().contains(&query));
        // Keep the matching rows. A match in the section name keeps all of them.
        let section = |name: &'static str, rows: Vec<(bool, Div)>| {
            let all = found(&[name]);
            let rows: Vec<_> = rows
                .into_iter()
                .filter_map(|(hit, row)| (all || hit).then_some(row))
                .collect();
            let title = (!rows.is_empty()).then(|| {
                div()
                    .mt(px(16.))
                    .mb(px(4.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.label(name))
            });
            title.into_iter().chain(rows).collect::<Vec<_>>()
        };
        let row = |glyph, title, description: Option<&'static str>| {
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .p(px(16.))
                .min_h(px(68.))
                .bg(t.card)
                .border_1()
                .border_color(t.edge)
                .rounded(px(5.))
                .when(!t.small, |d| d.child(icon(glyph, 20.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().child(t.label(title)))
                        .when_some(description, |d, h| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(t.muted)
                                    .child(t.label(h)),
                            )
                        }),
                )
        };
        let toggle = |id: &'static str, on: bool, change: fn(&mut Preferences)| {
            div()
                .id(id)
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(12.))
                .when(!t.small, |d| {
                    d.child(div().child(t.label(if on { s.on } else { s.off })))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .w(px(40.))
                        .h(px(20.))
                        .border_1()
                        .rounded_full()
                        .px(px(3.))
                        .border_color(if on { t.accent } else { t.muted })
                        .when(on, |d| d.justify_end().bg(t.accent))
                        .child(div().size(px(12.)).rounded_full().bg(if on {
                            rgb(if t.dark { 0x111111 } else { 0xffffff })
                        } else {
                            t.muted
                        })),
                )
                .on_click(cx.listener(move |a, _, _, cx| {
                    let d = &mut a.desktop;
                    change(&mut d.prefs);
                    HIDE_ON_CLOSE
                        .store(!d.prefs.quit_on_close, std::sync::atomic::Ordering::Relaxed);
                    d.save_prefs();
                    #[cfg(windows)]
                    a.apply_normalization(cx);
                    cx.notify();
                }))
        };
        let weak = cx.weak_entity();
        let body = |stack: Div, cx: &mut Context<Login>| {
            let handle = self.nav.scroll.handle.0.borrow().base_handle.clone();
            let list = div()
                .id("settings-body")
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(scroll_row(0, &weak, self.animations()).child(stack));
            // Keep the scrollbar in the page padding, so the cards line up with the header.
            self.scroll_area(list, t, cx).mr(px(-14.))
        };
        let stack = div().flex().flex_col().gap(px(4.));
        let nothing = || {
            div()
                .mt(px(16.))
                .text_color(t.muted)
                .child(t.label(s.no_results))
        };
        let refresh = || {
            t.button(s.refresh)
                .id("update")
                .on_click(cx.listener(|a, _, _, cx| a.prepare(crate::library::Refresh::Full, cx)))
        };
        let logout = || {
            t.button(s.logout)
                .id("logout")
                .on_click(cx.listener(|a, _, _, cx| a.ask(Confirm::Logout, cx)))
        };
        if self.nav.page == Page::Profile {
            let account = section(
                s.account,
                vec![
                    (
                        found(&[s.tracks, s.refresh]),
                        row("\u{e8d6}", s.tracks, None)
                            .when_some(lib.total, |d, n| d.child(n.to_string()))
                            .child(refresh()),
                    ),
                    (
                        found(&[s.local, s.logout]),
                        row("\u{e8ac}", s.account, Some(s.local)).child(logout()),
                    ),
                ],
            );
            return body(
                stack
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(18.))
                            .py(px(12.))
                            .child(avatar(lib, t, 76.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(20.))
                                            .line_height(px(30.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(lib.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_color(t.muted)
                                            .child(format!("VK ID  {}", lib.user_id)),
                                    ),
                            ),
                    )
                    .when(account.is_empty(), |d| d.child(nothing()))
                    .children(account),
                cx,
            );
        }
        const LANGUAGES: [Language; 2] = [Language::Russian, Language::English];
        let language_name = |lang| {
            if lang == Language::Russian {
                "Русский"
            } else {
                "English"
            }
        };
        // A WinUI combo box opens with the selected item over the button.
        let combo = |id: &'static str,
                     options: Vec<&'static str>,
                     selected: usize,
                     pick: fn(&mut Login, usize, &mut Context<Login>)| {
            let close = move |a: &mut Login, cx: &mut Context<Login>| {
                a.desktop.nav.menu = None;
                cx.notify();
            };
            div()
                .relative()
                .flex_shrink_0()
                .child(
                    t.button(options[selected])
                        .id(id)
                        .w(px(130.))
                        .justify_between()
                        .child(icon("\u{e70d}", 10.))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            a.desktop.nav.menu = Some(id);
                            cx.notify();
                        })),
                )
                .when(self.nav.menu == Some(id), |d| {
                    d.child(gpui::deferred(
                        div()
                            .absolute()
                            .top(px(-6. - 36. * selected as f32))
                            .right(px(-5.))
                            .w(px(140.))
                            .rounded(px(8.))
                            .p(px(4.))
                            .border_1()
                            .border_color(t.edge)
                            .shadow_md()
                            .bg(rgb(if t.dark { 0x303030 } else { 0xfafafa }))
                            .id("options")
                            .occlude()
                            .on_mouse_down_out(cx.listener(move |a, _, _, cx| close(a, cx)))
                            .children(options.into_iter().enumerate().map(|(i, option)| {
                                div()
                                    .id(i)
                                    .flex()
                                    .relative()
                                    .items_center()
                                    .h(px(36.))
                                    .rounded(px(4.))
                                    .pl(px(14.))
                                    .cursor_pointer()
                                    .when(i == selected, |d| d.bg(t.hover).child(t.marker()))
                                    .hover(move |d| d.bg(t.hover))
                                    .child(t.label(option))
                                    .on_click(cx.listener(move |a, _, _, cx| {
                                        close(a, cx);
                                        if i != selected {
                                            pick(a, i, cx);
                                        }
                                    }))
                            })),
                    ))
                })
        };
        let line = || div().flex().items_center().gap(px(16.));
        let account = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(16.))
            .bg(t.card)
            .border_1()
            .border_color(t.edge)
            .rounded(px(5.))
            .child(
                line()
                    .child(avatar(lib, t, 56.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(16.))
                                    .line_height(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(lib.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(t.muted)
                                    .child(format!("{} {}", s.signed_in_as, lib.user_id)),
                            ),
                    )
                    .child(logout()),
            )
            .child(
                line()
                    .child(div().flex_1().min_w_0().child(t.label(s.tracks)))
                    .when_some(lib.total, |d, n| d.child(n.to_string()))
                    .child(refresh()),
            )
            .child(
                line()
                    .child(div().flex_1().min_w_0().child(t.label(s.renewal)))
                    .child(match self.renewal {
                        None => "…".to_owned(),
                        Some(Ok(())) => s.on.to_owned(),
                        // The code tells why VK did not allow the renewal.
                        Some(Err(error)) => match error {
                            library::Error::InvalidToken => format!("{} (VK 5)", s.off),
                            library::Error::ExpiredToken => format!("{} (VK 1117)", s.off),
                            library::Error::Vk(code) => format!("{} (VK {code})", s.off),
                            library::Error::Http(code) => format!("{} (HTTP {code})", s.off),
                            _ => s.off.to_owned(),
                        },
                    }),
            );
        let id = lib.user_id.to_string();
        let mut rows = section(
            s.account,
            vec![(
                found(&[
                    &lib.name,
                    &id,
                    s.signed_in_as,
                    s.logout,
                    s.tracks,
                    s.refresh,
                    s.renewal,
                ]),
                account,
            )],
        );
        rows.extend(section(
            s.appearance,
            vec![
                (
                    found(&[
                        s.language,
                        language_name(Language::Russian),
                        language_name(Language::English),
                    ]),
                    row("\u{e774}", s.language, None).child(combo(
                        "lang",
                        LANGUAGES.map(language_name).to_vec(),
                        LANGUAGES.iter().position(|l| *l == lang).unwrap_or(0),
                        |a, _, cx| {
                            // The text matched rows in the previous language.
                            a.desktop.nav.search = Default::default();
                            a.switch_language(cx);
                        },
                    )),
                ),
                (
                    found(&[s.compact, s.compact_hint]),
                    row("\u{e8fd}", s.compact, Some(s.compact_hint)).child(toggle(
                        "compact",
                        self.prefs.compact,
                        |p| p.compact = !p.compact,
                    )),
                ),
                (
                    found(&[s.animations, s.animations_hint]),
                    row("\u{e790}", s.animations, Some(s.animations_hint)).child(toggle(
                        "animations",
                        self.animations(),
                        |p| p.disable_animations = !p.disable_animations,
                    )),
                ),
            ],
        ));
        #[cfg(windows)]
        rows.extend(section(
            s.playback,
            vec![(
                found(&[s.normalize, s.normalize_hint]),
                row("\u{e767}", s.normalize, Some(s.normalize_hint)).child(toggle(
                    "normalize",
                    self.normalization(),
                    |p| p.normalize = !p.normalize,
                )),
            )],
        ));
        #[cfg(windows)]
        let icons = [s.icon_color, s.icon_white, s.icon_black];
        #[cfg(windows)]
        let starts = [s.start_off, s.start_window, s.start_tray];
        rows.extend(section(
            s.application,
            vec![
                (
                    found(&[s.hide_on_close, s.hide_on_close_hint]),
                    row("\u{e921}", s.hide_on_close, Some(s.hide_on_close_hint)).child(toggle(
                        "tray",
                        !self.prefs.quit_on_close,
                        |p| p.quit_on_close = !p.quit_on_close,
                    )),
                ),
                #[cfg(windows)]
                (
                    found(&[s.tray_icon, s.tray_icon_hint]) || found(&icons),
                    row("\u{e790}", s.tray_icon, Some(s.tray_icon_hint)).child(combo(
                        "tray-icon",
                        icons.to_vec(),
                        self.prefs.tray_icon as usize,
                        |a, i, _| {
                            let d = &mut a.desktop;
                            d.prefs.tray_icon = tray::IconStyle::ALL[i];
                            d.prefs.tray_icon.apply();
                            d.save_prefs();
                        },
                    )),
                ),
                #[cfg(windows)]
                (
                    found(&[s.autostart, s.autostart_hint]) || found(&starts),
                    row("\u{e7e8}", s.autostart, Some(s.autostart_hint)).child(combo(
                        "autostart",
                        starts.to_vec(),
                        self.autostart as usize,
                        |a, i, _| {
                            let d = &mut a.desktop;
                            let mode = Autostart::ALL[i];
                            d.save_error = mode.save().is_err();
                            if !d.save_error {
                                d.autostart = mode;
                            }
                        },
                    )),
                ),
            ],
        ));
        body(
            stack
                .when(rows.is_empty(), |d| d.child(nothing()))
                .children(rows)
                .when(query.is_empty(), |d| {
                    d.child(
                        div()
                            .mt(px(16.))
                            .text_color(t.muted)
                            .child(concat!("MusicX+  ", env!("CARGO_PKG_VERSION"))),
                    )
                }),
            cx,
        )
    }
}

fn group(track: &Track, tab: Tab) -> Option<(String, String)> {
    match tab {
        Tab::Tracks | Tab::Playlists => None,
        Tab::Artists => Some((track.artist.to_lowercase(), track.artist.clone())),
        Tab::Albums => {
            let a = track.album.as_ref()?;
            let title = a.title.as_ref().filter(|s| !s.trim().is_empty())?;
            let id = match (a.owner_id, a.id) {
                (Some(owner), Some(id)) => format!("{owner}/{id}"),
                _ => format!("{} / {title}", track.artist),
            };
            Some((id, title.clone()))
        }
    }
}
struct Row {
    index: usize,
    // Tracks in a collection, or the position in the queue.
    count: usize,
}

fn matches(track: &Track, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    [
        Some(&track.title),
        Some(&track.artist),
        track.album.as_ref().and_then(|a| a.title.as_ref()),
    ]
    .into_iter()
    .flatten()
    .any(|v| v.to_lowercase().contains(query))
}

impl Desktop {
    // Only these pages list the tracks being filtered. On the others the text describes
    // settings, queue entries or a request to VK, and must not limit what gets played.
    fn list_filter(&self) -> String {
        if matches!(self.nav.page, Page::Music | Page::ForYou) {
            self.nav.search.text.trim().to_lowercase()
        } else {
            String::new()
        }
    }

    fn queue_rows(&self) -> Vec<Row> {
        let query = self.nav.search.text.trim().to_lowercase();
        let q = &self.player.queue;
        q.order
            .iter()
            .enumerate()
            .filter(|(_, index)| matches(&q.tracks[**index], &query))
            .map(|(position, &index)| Row {
                index,
                count: position + 1,
            })
            .collect()
    }

    fn rows(&self, tracks: &[Track]) -> Vec<Row> {
        self.collect_rows(tracks, true)
    }

    fn collect_rows(&self, tracks: &[Track], group_results: bool) -> Vec<Row> {
        let n = &self.nav;
        let query = self.list_filter();
        let mut rows = Vec::new();
        let mut groups = BTreeMap::new();
        let local_group =
            !self.remote_tracks() && n.tab != Tab::Tracks && (group_results || n.group.is_some());
        for (index, track) in tracks.iter().enumerate() {
            if !matches(track, &query) {
                continue;
            }
            if local_group {
                let Some((id, _)) = group(track, n.tab) else {
                    continue;
                };
                if let Some((selected, _)) = &n.group {
                    if *selected != id {
                        continue;
                    }
                } else {
                    let row = groups.entry(id).or_insert(Row { index, count: 0 });
                    if tracks[row.index].artwork().is_none() && track.artwork().is_some() {
                        row.index = index;
                    }
                    row.count += 1;
                    continue;
                }
            }
            rows.push(Row { index, count: 1 });
        }
        rows.extend(groups.into_values());
        if local_group && n.tab == Tab::Albums && n.group.is_none() {
            rows.sort_unstable_by_key(|r| r.index);
        }
        rows
    }
}

fn scroll_row(i: usize, weak: &gpui::WeakEntity<Login>, smooth: bool) -> gpui::Stateful<Div> {
    let scroll_view = weak.clone();
    div().id(("row", i)).when(smooth, |d| {
        d.on_scroll(move |event, _, cx| {
            let _ = scroll_view.update(cx, |app, cx| {
                if app.desktop.nav.scroll.wheel(event.delta) {
                    cx.stop_propagation();
                    cx.notify();
                }
            });
        })
    })
}

fn cover_at(name: &str, artist: bool, side: f32) -> Div {
    let scale = side / 38.;
    let colors = [
        (0xf5a44c, 0xc14e65),
        (0x46c0c5, 0x23529e),
        (0x887cfb, 0x51248c),
        (0xe877ab, 0x893a80),
        (0x65bf94, 0x115456),
        (0x689fd9, 0x5143a1),
    ];
    let hash = name
        .bytes()
        .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
    let (a, b) = colors[hash % colors.len()];
    div()
        .size(px(side))
        .flex_shrink_0()
        .rounded(px(if artist {
            side * 0.5
        } else {
            (5. * scale).min(8.)
        }))
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::linear_gradient(
            145.,
            gpui::linear_color_stop(rgb(a), 0.),
            gpui::linear_color_stop(rgb(b), 1.),
        ))
        .text_color(rgb(0xffffff))
        .when(artist, |d| {
            d.text_size(px(side * 0.35))
                .line_height(px(side * 0.45))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name.chars().take(1).collect::<String>())
        })
        .when(!artist, |d| {
            d.child(
                div()
                    .size(px(26. * scale))
                    .rounded_full()
                    .bg(rgba(0x151523bc))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(18. * scale))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0xffffff33))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .size(px(9. * scale))
                                    .rounded_full()
                                    .bg(rgb(a))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(div().size(px(3. * scale)).rounded_full().bg(rgb(b))),
                            ),
                    ),
            )
        })
}

impl Desktop {
    fn music(
        &self,
        lib: &Library,
        t: Theme,
        lang: Language,
        message: &'static str,
        detail: Option<String>,
        cx: &mut Context<Login>,
    ) -> Div {
        let s = lang.strings();
        let n = &self.nav;
        let tab = n.tab;
        let entry = n.tab_entry.value;
        let tabs = div()
            .flex()
            .items_center()
            .gap(px(if t.small { 12. } else { 26. }))
            .mb(px(14.))
            .children(
                [
                    (Tab::Tracks, s.all_tracks),
                    (Tab::Playlists, s.playlists),
                    (Tab::Albums, s.albums),
                    (Tab::Artists, s.artists),
                ]
                .map(|(kind, label)| {
                    div()
                        .id(("tab", kind as usize))
                        .relative()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .h(px(36.))
                        .cursor_pointer()
                        .text_color(t.muted)
                        .hover(move |d| d.text_color(t.ink))
                        .when(tab == kind, |d| {
                            d.font_weight(FontWeight::SEMIBOLD).text_color(t.ink).child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .w(px(20. - 12. * entry.abs()))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(t.accent),
                            )
                        })
                        .child(t.label(label))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            a.desktop.select_tab(kind);
                            if kind == Tab::Playlists {
                                a.fetch_playlists(cx);
                            }
                            cx.notify();
                        }))
                }),
            );
        let queue = n.page == Page::Queue;
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when(n.page == Page::Music, |d| d.child(tabs));
        let mut pane = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .left(px(14. * entry))
            .opacity(1. - entry.abs())
            .when_some(n.group.as_ref(), |d, (_, title)| {
                d.child(
                    div()
                        .id("back")
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .cursor_pointer()
                        .mb(px(12.))
                        .text_color(t.accent)
                        .child(icon("\u{e72b}", 16.))
                        .child(div().truncate().child(title.clone()))
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.desktop.close_group();
                            cx.notify();
                        })),
                )
            });
        let center = |caption| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .text_center()
                .text_color(t.muted)
                .child(icon("\u{e8d6}", 30.).text_color(t.accent))
                .child(t.label(caption))
        };
        let grid = tab != Tab::Tracks && n.group.is_none();
        let playlists = tab == Tab::Playlists && grid;
        if matches!(n.page, Page::ForYou | Page::Search) {
            if self.catalog.based_on.is_empty() {
                return body.child(pane.child(center(s.select_track)));
            }
            pane = pane.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .mb(px(18.))
                    .pr(px(16.))
                    .text_color(t.muted)
                    .child(t.label(if n.page == Page::Search {
                        s.results_for
                    } else {
                        s.similar_to
                    }))
                    .child(
                        div()
                            .truncate()
                            .text_color(t.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.catalog.based_on.clone()),
                    ),
            );
        }
        if playlists || !queue && self.catalog.source != TrackSource::Library {
            let (empty, loading, error) = if playlists {
                let list = &self.catalog.playlists;
                (list.items.is_empty(), list.loading(), list.error)
            } else {
                let list = &self.catalog.selection;
                (list.items.is_empty(), list.loading(), list.error)
            };
            if loading && empty {
                return body.child(pane.child(center(s.loading_list)));
            }
            if empty && tab == Tab::Albums && error.is_none() {
                pane = pane.child(
                    div()
                        .text_color(t.muted)
                        .mb(px(12.))
                        .child(t.label(s.album_fallback)),
                );
            }
            if let Some(error) = error {
                let info = if error.rejects_session() {
                    s.music_denied
                } else {
                    s.list_error
                };
                let retry = t
                    .button(s.retry)
                    .id("retry-collection")
                    .on_click(cx.listener(move |a, _, _, cx| {
                        if playlists {
                            a.fetch_playlists(cx)
                        } else {
                            a.fetch_selection(cx)
                        }
                    }));
                if empty && tab != Tab::Albums {
                    return body.child(pane.child(center(info).child(retry)));
                }
                pane = pane.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .mb(px(8.))
                        .child(t.label(if empty { s.album_fallback } else { info }))
                        .child(retry),
                );
            }
        }
        if playlists {
            let query = n.search.text.trim().to_lowercase();
            let rows: Vec<_> = self
                .catalog
                .playlists
                .items
                .iter()
                .enumerate()
                .filter(|(_, playlist)| {
                    query.is_empty() || playlist.title.to_lowercase().contains(&query)
                })
                .map(|(index, _)| Row { index, count: 1 })
                .collect();
            return body.child(pane.child(if rows.is_empty() {
                center(if query.is_empty() {
                    s.no_playlists
                } else {
                    s.no_results
                })
            } else {
                self.grid(lib, t, lang, rows, cx)
            }));
        }
        let Some((tracks, source)) = self.current_list(lib) else {
            return body.child(
                pane.child(
                    center(message)
                        .when_some(detail, |d, v| d.child(v))
                        .when_some(lib.total, |d, n| d.child(format!("{}   {n}", s.tracks))),
                ),
            );
        };
        let rows = if queue {
            self.queue_rows()
        } else {
            self.rows(tracks)
        };
        let count = rows.len();
        body.child(if rows.is_empty() {
            pane.child(center(if queue && self.player.queue.order.is_empty() {
                s.empty_queue
            } else if n.page == Page::Search {
                s.no_results
            } else if tracks.is_empty() && source != TrackSource::Library {
                s.no_tracks
            } else if tracks.is_empty() {
                s.empty
            } else if !n.search.text.is_empty() {
                s.no_results
            } else if tab == Tab::Albums {
                s.no_albums
            } else {
                s.no_results
            }))
        } else if grid {
            pane.child(self.grid(lib, t, lang, rows, cx))
        } else {
            let tracks = tracks.clone();
            let compact = self.prefs.compact;
            let weak = cx.weak_entity();
            let smooth = self.animations();
            let covers = self.covers.clone();
            let client = lib.client.clone();
            let selected = self
                .player
                .queue
                .order
                .get(self.player.queue.cursor)
                .copied();
            let current = self.player.queue.current().and_then(Track::key);
            let same_list = self.player.queue.source == source;
            let playing = self.player.playing();
            let list_id = (n.page as usize) * 10 + (tab as usize) * 2;
            let list = gpui::uniform_list(("tracks", list_id), count, move |range, _, cx| {
                range
                    .map(|i| {
                        let row = &rows[i];
                        let track = &tracks[row.index];
                        let blocked = track.restricted;
                        let active = !blocked
                            && same_list
                            && selected == Some(row.index)
                            && (queue || current == track.key());
                        let album = track
                            .album
                            .as_ref()
                            .and_then(|a| a.title.as_deref())
                            .unwrap_or_default();
                        let mut line = scroll_row(i, &weak, smooth)
                            .flex()
                            .items_center()
                            .w_full()
                            .h(px(if compact { 42. } else { 58. }))
                            .px(px(if t.small { 8. } else { 16. }))
                            .gap(px(if t.small { 8. } else { 14. }))
                            .rounded(px(5.))
                            .when(i % 2 == 0, |d| d.bg(t.card.opacity(0.4)))
                            .when(active, |d| d.bg(t.accent.opacity(0.12)))
                            .when(queue && !t.small, |d| {
                                d.child(
                                    div()
                                        .w(px(38.))
                                        .text_center()
                                        .text_size(px(13.))
                                        .text_color(if active { t.accent } else { t.muted })
                                        .child(row.count.to_string()),
                                )
                            })
                            .when(blocked, |d| d.opacity(if t.dark { 0.52 } else { 0.56 }))
                            .when(!blocked, |d| {
                                d.cursor_pointer().hover(move |d| d.bg(t.hover))
                            });
                        let art = track
                            .artwork()
                            .and_then(|url| covers.get(url, &client, &weak, cx));
                        if let Some(image) = art {
                            line = line.child(
                                gpui::img(image)
                                    .grayscale(blocked)
                                    .size(px(if compact { 30. } else { 38. }))
                                    .flex_shrink_0()
                                    .rounded(px(5.)),
                            );
                        } else if blocked {
                            line = line.child(
                                div()
                                    .size(px(if compact { 30. } else { 38. }))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .bg(t.hover)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(t.muted)
                                    .child(icon("\u{e8d6}", 17.)),
                            );
                        } else {
                            line = line.child(cover_at(
                                track.cover_name(),
                                false,
                                if compact { 30. } else { 38. },
                            ));
                        }

                        line = line.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .when(active, |d| d.text_color(t.accent))
                                        .child(track.title.clone()),
                                )
                                .when(!compact || t.small, |d| {
                                    d.child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .text_color(t.muted)
                                            .child(track.artist.clone()),
                                    )
                                }),
                        );
                        if compact && !t.small {
                            line = line.child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_color(t.muted)
                                    .child(track.artist.clone()),
                            );
                        }
                        let view = weak.clone();
                        let duration = track
                            .duration
                            .map(|d| format!("{}:{:02}", d / 60, d % 60))
                            .unwrap_or_default();
                        let index = row.index;
                        line.when(!t.small, |d| {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(t.muted)
                                    .child(album.to_owned()),
                            )
                        })
                        .child(
                            div()
                                .w(px(16.))
                                .flex_shrink_0()
                                .when(blocked, |d| d.child(icon("\u{e72e}", 14.)))
                                .when(active && cfg!(windows), |d| {
                                    d.child(
                                        icon(if playing { "\u{e995}" } else { "\u{e769}" }, 14.)
                                            .text_color(t.accent),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w(px(42.))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(t.muted)
                                .text_size(px(13.))
                                .child(duration),
                        )
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |app, cx| app.choose_track(index, cx));
                        })
                    })
                    .collect()
            });
            pane.child(self.scroll_list(list, t, cx))
        })
    }
    fn scroll_list(&self, list: gpui::UniformList, t: Theme, cx: &mut Context<Login>) -> Div {
        self.scroll_area(list.track_scroll(&self.nav.scroll.handle), t, cx)
    }
    fn scroll_area(
        &self,
        list: impl gpui::Styled + IntoElement,
        t: Theme,
        cx: &mut Context<Login>,
    ) -> Div {
        let scroll = &self.nav.scroll;
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(list.flex_1().min_w_0().h_full())
            .child(scroll.bar(t.muted).on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|a, event: &gpui::MouseDownEvent, _, cx| {
                    a.desktop.nav.scroll.begin_drag(event.position.y);
                    cx.notify();
                }),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_returns_to_the_previous_tab_search_and_scroll_without_changing_playback() {
        let mut d = Desktop::default();
        d.select_tab(Tab::Albums);
        d.nav.search.text = "альбом".into();
        d.nav.search.active = true;
        let list = d.nav.scroll.handle.0.clone();
        d.toggle_queue();
        assert!(d.nav.page == Page::Queue && d.nav.search.text.is_empty());
        d.player.queue.shuffle(true);
        d.toggle_queue();
        assert!(d.nav.page == Page::Music && d.nav.tab == Tab::Albums);
        assert_eq!(d.nav.search.text, "альбом");
        assert!(!d.nav.search.active && d.player.queue.shuffled);
        assert!(std::rc::Rc::ptr_eq(&d.nav.scroll.handle.0, &list));
        d.toggle_queue();
        d.navigate(Page::Settings);
        d.toggle_queue();
        d.toggle_queue();
        assert!(d.nav.page == Page::Settings);
    }

    #[test]
    fn queue_search_keeps_positions_and_other_pages_never_limit_playback() {
        let tracks: Vec<Track> = serde_json::from_str(
            r#"[{"artist":"A","title":"One"},{"artist":"B","title":"Two"},{"artist":"B","title":"Six"}]"#,
        )
        .unwrap();
        let mut d = Desktop::default();
        d.player.queue.start(
            std::sync::Arc::new(tracks.clone()),
            TrackSource::Library,
            vec![2, 0, 1],
            Some(2),
            false,
        );
        d.toggle_queue();
        d.nav.search.text = " b ".into();
        let rows: Vec<_> = d.queue_rows().iter().map(|r| (r.index, r.count)).collect();
        assert_eq!(rows, [(2, 1), (1, 3)]);
        for page in [Page::Queue, Page::Settings, Page::Profile, Page::Search] {
            d.navigate(page);
            d.nav.search.text = "b one".into();
            assert_eq!(d.collect_rows(&tracks, false).len(), 3);
        }
        d.navigate(Page::Music);
        d.nav.search.text = "b".into();
        assert_eq!(d.collect_rows(&tracks, false).len(), 2);
    }

    #[test]
    fn volume_survives_reset_and_old_settings_keep_the_defaults() {
        let prefs = r#"{"compact":true,"volume":0.0,"unmuted":0.3}"#;
        let mut d = Desktop {
            prefs: serde_json::from_str(prefs).unwrap(),
            ..Default::default()
        };
        d.open(1);
        assert_eq!((d.player.volume, d.player.unmuted), (0., 0.3));
        d.reset();
        assert_eq!((d.player.volume, d.player.unmuted), (0., 0.3));
        assert!(d.prefs.compact && !d.prefs.maximized && !d.normalization());
        assert_eq!(d.prefs.window_size, (1280., 720.));
    }

    #[test]
    fn sidebar_reverses_from_visible_width_across_page_changes() {
        use std::time::Duration;
        let mut d = Desktop::default();
        d.toggle_sidebar();
        let start = d.collapse.start.unwrap().0;
        assert!(d.collapse.advance(start + Duration::from_millis(65), 0.21));
        let visible = d.collapse.value;
        assert!(visible > 0. && visible < 1.);
        d.navigate(Page::Profile);
        d.toggle_sidebar();
        assert_eq!(d.collapse.value, visible);
        assert!(
            !d.collapse
                .advance(Instant::now() + Duration::from_secs(1), 0.21)
        );
        assert_eq!(d.collapse.value, 0.);
    }

    #[test]
    fn disabled_animations_apply_navigation_immediately() {
        let mut d = Desktop::default();
        d.prefs.disable_animations = true;
        d.navigate(Page::Settings);
        assert!(d.nav.page == Page::Settings && d.nav.page_entry.value == 0.);
        d.navigate(Page::Music);
        d.select_tab(Tab::Albums);
        assert!(d.nav.tab == Tab::Albums && d.nav.tab_entry.value == 0.);
        d.toggle_sidebar();
        assert_eq!(d.collapse.value, 1.);
        d.toggle_sidebar();
        assert_eq!(d.collapse.value, 0.);
    }

    #[test]
    fn tabs_search_the_same_tracks() {
        let tracks: Vec<Track> = serde_json::from_str(
            r#"[
            {"id":1,"owner_id":5,"title":"One","artist":"Группа","album":{"title":"First"}},
            {"id":2,"owner_id":5,"title":"Two","artist":"Группа"},
            {"id":1,"owner_id":6,"title":"Three","artist":"Someone","album":{"title":"First"}}
        ]"#,
        )
        .unwrap();
        let mut d = Desktop::default();
        d.nav.tab = Tab::Artists;
        assert_eq!(d.rows(&tracks).len(), 2);
        d.nav.search.text = "ГРУП".to_owned();
        assert_eq!(d.rows(&tracks).len(), 1);
        assert_eq!(d.collect_rows(&tracks, false).len(), 2);
        d.nav.search.text.clear();
        d.nav.group = group(&tracks[0], Tab::Artists);
        assert_eq!(d.rows(&tracks).len(), 2);
        d.nav.group = None;
        d.nav.tab = Tab::Albums;
        assert_eq!(d.rows(&tracks).len(), 2);
        d.nav.search.text = "ГРУП".to_owned();
        assert_eq!(d.rows(&tracks).len(), 1);
        d.navigate(Page::Music);
        d.nav.search.text = "Three".to_owned();
        let rows = d.rows(&tracks);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].index, 2);
    }
}
