use crate::{
    Language, Login,
    i18n::Strings,
    library::{Library, Track},
    scramble, tray,
};
use gpui::{Context, Div, FontWeight, Pixels, Rgba, div, prelude::*, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Music,
    Favorites,
    Profile,
    Settings,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Tracks,
    Artists,
    Albums,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    compact: bool,
    hide_profile: bool,
    disable_animations: bool,
    quit_on_close: bool,
}
#[derive(Default)]
struct Navigation {
    page: Page,
    tab: Tab,
    group: Option<(String, String)>,
    search: String,
    typing: bool,
    collapsed: bool,
    language_menu: bool,
    scroll: crate::scroll::Scroll,
}
type TrackKey = (i64, i64);
#[derive(Default)]
pub struct Desktop {
    pub covers: crate::covers::Covers,
    nav: Navigation,
    prefs: Preferences,
    favorites: BTreeSet<TrackKey>,
    account: u64,
    save_error: bool,
}

fn path(file: &str) -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("MusicXPlus")
            .join(file),
    )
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
    pub(super) fn switch_language(&mut self) {
        self.language = self.language.other();
        self.desktop.save_error = self.language.save().is_err();
        self.scramble = self.desktop.animations().then(scramble::Scramble::new);
    }
}

impl Desktop {
    pub fn load() -> Self {
        let prefs: Preferences = read("settings.json");
        tray::CLOSE_TO_TRAY.store(!prefs.quit_on_close, std::sync::atomic::Ordering::Relaxed);
        Self {
            prefs,
            ..Self::default()
        }
    }
    pub fn animations(&self) -> bool {
        !self.prefs.disable_animations
    }
    pub fn reset(&mut self) {
        self.nav = Navigation::default();
        self.favorites.clear();
        self.account = 0;
    }
    pub fn open(&mut self, user: u64) {
        if self.account != user {
            self.reset();
            self.account = user;
            self.favorites = read(&self.star_file());
        }
    }
    fn star_file(&self) -> String {
        format!("favorites-{}.json", self.account)
    }
    fn star(&mut self, key: TrackKey) {
        if !self.favorites.remove(&key) {
            self.favorites.insert(key);
        }
        self.save_error = write(&self.star_file(), &self.favorites).is_err();
    }
    fn navigate(&mut self, page: Page) {
        self.nav = Navigation {
            page,
            collapsed: self.nav.collapsed,
            ..Default::default()
        };
    }
    pub fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Login>) {
        let n = &mut self.nav;
        let k = &event.keystroke;
        let old_len = n.search.len();
        let grouped = n.group.is_some();
        if k.key == "escape" {
            if n.language_menu {
                n.language_menu = false;
            } else if n.typing || !n.search.is_empty() {
                n.search.clear();
                n.typing = false;
            } else {
                n.group = None;
            }
        } else if k.modifiers.control
            && k.key == "f"
            && matches!(n.page, Page::Music | Page::Favorites)
        {
            n.typing = true;
        } else if !n.typing {
            return;
        } else if k.key == "backspace" {
            n.search.pop();
        } else if k.key == "enter" {
            n.typing = false;
        } else if k.modifiers.control && k.key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                n.search.extend(
                    text.chars()
                        .filter(|c| !c.is_control())
                        .take(128usize.saturating_sub(n.search.chars().count())),
                );
            }
        } else if !k.modifiers.control && !k.modifiers.alt && n.search.chars().count() < 128 {
            if k.key == "space" {
                n.search.push(' ');
            } else if let Some(s) = &k.key_char {
                n.search.extend(s.chars().filter(|c| !c.is_control()));
            }
        }
        if n.search.len() != old_len || grouped != n.group.is_some() {
            n.scroll = Default::default();
        }
        cx.notify();
    }

    pub fn animate_scroll(&mut self, window: &gpui::Window) {
        if self.nav.scroll.advance() {
            window.request_animation_frame();
        }
    }
}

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
    narrow: bool,
    small: bool,
    dark: bool,
}
impl Theme {
    pub fn new(dark: bool, accent: Rgba, frame: Option<scramble::Frame>, width: Pixels) -> Self {
        Self {
            accent,
            frame,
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
fn avatar(lib: &Library, t: Theme, size: f32, hide: bool) -> gpui::AnyElement {
    if let Some(img) = lib.avatar.as_ref().filter(|_| !hide) {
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
        let mini = t.narrow || self.nav.collapsed;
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
                        .flex()
                        .justify_center()
                        .child(icon(glyph, 18.).text_color(rgb(color))),
                )
                .when(!mini, |d| d.child(t.label(label)))
                .on_click(cx.listener(move |a, _, _, cx| {
                    a.desktop.navigate(page);
                    cx.notify();
                }))
        };
        let side = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(if mini { 64. } else { 248. }))
            .px(px(10.))
            .pb(px(14.))
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(46.))
                    .mb(px(12.))
                    .when(!t.narrow, |d| {
                        d.child(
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
                                    a.desktop.nav.collapsed = !a.desktop.nav.collapsed;
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!mini, |d| {
                        d.child(
                            div()
                                .text_size(px(19.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("MusicX+"),
                        )
                    })
                    .when(t.narrow, |d| {
                        d.w_full()
                            .justify_center()
                            .child(icon("\u{e8d6}", 22.).text_color(t.accent))
                    }),
            )
            .child(
                div()
                    .id("account")
                    .flex()
                    .items_center()
                    .relative()
                    .h(px(60.))
                    .mb(px(18.))
                    .rounded(px(6.))
                    .when(self.nav.page == Page::Profile, |d| {
                        d.bg(t.hover).child(t.marker())
                    })
                    .hover(move |d| d.bg(t.hover))
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_shrink_0()
                            .mx(px(if mini { 6. } else { 10. }))
                            .child(avatar(
                                lib,
                                t,
                                if mini { 32. } else { 40. },
                                self.prefs.hide_profile,
                            )),
                    )
                    .when(!mini, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pr(px(6.))
                                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(
                                    if self.prefs.hide_profile {
                                        t.label(s.profile)
                                    } else {
                                        lib.name.clone().into_any_element()
                                    },
                                ))
                                .child(
                                    div()
                                        .text_color(t.muted)
                                        .text_size(px(12.))
                                        .child(t.label(s.account)),
                                ),
                        )
                    })
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.desktop.navigate(Page::Profile);
                        cx.notify();
                    })),
            )
            .child(nav(
                Page::Music,
                s.music,
                "\u{e8d6}",
                if t.dark { 0x68ccff } else { 0x0078d4 },
            ))
            .child(nav(
                Page::Favorites,
                s.favorites,
                "\u{eb52}",
                if t.dark { 0xff83a4 } else { 0xd13465 },
            ))
            .child(div().flex_1())
            .child(nav(
                Page::Settings,
                s.settings,
                "\u{e713}",
                if t.dark { 0xc6d1df } else { 0x52647a },
            ));
        let title = match self.nav.page {
            Page::Music => s.music,
            Page::Favorites => s.favorites,
            Page::Profile => s.profile,
            Page::Settings => s.app,
        };
        let music = matches!(self.nav.page, Page::Music | Page::Favorites);
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .mb(px(18.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(if t.small { 22. } else { 28. }))
                    .line_height(px(38.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.label(title)),
            )
            .when(music, |d| {
                d.child(t.button(s.refresh).id("refresh").gap(px(8.)).on_click(
                    cx.listener(|a, _, _, cx| a.prepare(crate::library::Refresh::Full, cx)),
                ))
            });
        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .pt(px(14.))
            .px(px(if t.small { 12. } else { 32. }))
            .pb(px(16.))
            .rounded_tl(px(10.))
            .bg(rgba(if t.dark { 0xffffff06 } else { 0xffffff55 }))
            .child(header)
            .when(self.save_error, |d| {
                d.child(div().text_color(t.accent).child(t.label(s.storage_error)))
            })
            .child(if music {
                self.music(lib, t, s, message, detail, cx)
                    .into_any_element()
            } else {
                self.settings(lib, t, lang, cx).into_any_element()
            });
        div()
            .size_full()
            .pt(px(crate::DESKTOP_TITLE_HEIGHT))
            .flex()
            .font_family("Segoe UI")
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(t.ink)
            .child(side)
            .child(content)
    }

    pub fn title_search(
        &self,
        t: Theme,
        s: &Strings,
        cx: &mut Context<Login>,
    ) -> Option<gpui::AnyElement> {
        if !matches!(self.nav.page, Page::Music | Page::Favorites) {
            return None;
        }
        Some(self.search(t, s, cx).into_any_element())
    }

    fn search(&self, t: Theme, s: &Strings, cx: &mut Context<Login>) -> gpui::Stateful<Div> {
        let active = self.nav.typing;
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
                    a.desktop.nav.typing = false;
                    cx.notify();
                }))
            })
            .child(icon("\u{e721}", 14.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(self.nav.search.is_empty(), |d| {
                        d.text_color(t.muted).child(t.label(s.search))
                    })
                    .when(!self.nav.search.is_empty(), |d| {
                        d.child(self.nav.search.clone())
                    }),
            )
            .when(self.nav.search.is_empty() && !active, |d| {
                d.child(div().text_size(px(12.)).text_color(t.muted).child("Ctrl+F"))
            })
            .when(!self.nav.search.is_empty(), |d| {
                d.child(
                    icon("\u{e711}", 12.)
                        .id("clear")
                        .cursor_pointer()
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.desktop.nav.scroll = Default::default();
                            a.desktop.nav.search.clear();
                            cx.notify();
                        })),
                )
            })
            .on_click(cx.listener(|a, _, _, cx| {
                a.desktop.nav.typing = true;
                cx.notify();
            }))
    }
}

impl Desktop {
    fn settings(
        &self,
        lib: &Library,
        t: Theme,
        lang: Language,
        cx: &mut Context<Login>,
    ) -> gpui::Stateful<Div> {
        let s = lang.strings();
        let section = |name| {
            div()
                .mt(px(16.))
                .mb(px(4.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t.label(name))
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
                    tray::CLOSE_TO_TRAY
                        .store(!d.prefs.quit_on_close, std::sync::atomic::Ordering::Relaxed);
                    d.save_error = write("settings.json", &d.prefs).is_err();
                    cx.notify();
                }))
        };
        let container = div()
            .id("settings-body")
            .flex_1()
            .overflow_y_scroll()
            .child(div().h(px(1.)));
        let stack = div().flex().flex_col().gap(px(4.));
        if self.nav.page == Page::Profile {
            return container.child(
                stack
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(18.))
                            .py(px(12.))
                            .child(avatar(lib, t, 76., false))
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
                    .child(section(s.account))
                    .child(
                        row("\u{e8d6}", s.tracks, None)
                            .when_some(lib.total, |d, n| d.child(n.to_string()))
                            .child(t.button(s.refresh).id("update").on_click(cx.listener(
                                |a, _, _, cx| a.prepare(crate::library::Refresh::Full, cx),
                            ))),
                    )
                    .child(
                        row("\u{e8ac}", s.account, Some(s.local)).child(
                            t.button(s.logout)
                                .id("logout")
                                .on_click(cx.listener(|a, _, _, cx| a.logout(cx))),
                        ),
                    )
                    .child(section(s.privacy))
                    .child(row("\u{e77b}", s.hide, Some(s.sidebar)).child(toggle(
                        "hide",
                        self.prefs.hide_profile,
                        |p| p.hide_profile = !p.hide_profile,
                    ))),
            );
        }
        let language_name = |lang| {
            if lang == Language::Russian {
                "Русский"
            } else {
                "English"
            }
        };
        let menu = div()
            .relative()
            .child(
                t.button(language_name(lang))
                    .id("lang")
                    .w(px(130.))
                    .gap(px(12.))
                    .child(icon("\u{e70d}", 10.))
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.desktop.nav.language_menu = !a.desktop.nav.language_menu;
                        cx.notify();
                    })),
            )
            .when(self.nav.language_menu, |d| {
                d.child(gpui::deferred(
                    div()
                        .absolute()
                        .top(px(35.))
                        .right_0()
                        .w(px(140.))
                        .rounded(px(8.))
                        .p(px(4.))
                        .shadow_md()
                        .bg(rgb(if t.dark { 0x303030 } else { 0xfafafa }))
                        .id("languages")
                        .on_mouse_down_out(cx.listener(|a, _, _, cx| {
                            a.desktop.nav.language_menu = false;
                            cx.notify();
                        }))
                        .children([Language::Russian, Language::English].map(|option| {
                            div()
                                .id(option.code())
                                .flex()
                                .relative()
                                .items_center()
                                .h(px(36.))
                                .rounded(px(4.))
                                .pl(px(14.))
                                .cursor_pointer()
                                .when(option == lang, |d| d.bg(t.hover).child(t.marker()))
                                .hover(move |d| d.bg(t.hover))
                                .child(language_name(option))
                                .on_click(cx.listener(move |a, _, _, cx| {
                                    a.desktop.nav.language_menu = false;
                                    if a.language != option {
                                        a.switch_language();
                                    }
                                    cx.notify();
                                }))
                        })),
                ))
            });
        container.child(
            stack
                .child(section(s.appearance))
                .child(row("\u{e774}", s.language, None).child(menu))
                .child(
                    row("\u{e8fd}", s.compact, Some(s.compact_hint)).child(toggle(
                        "compact",
                        self.prefs.compact,
                        |p| p.compact = !p.compact,
                    )),
                )
                .child(
                    row("\u{e790}", s.animations, Some(s.animations_hint)).child(toggle(
                        "animations",
                        self.animations(),
                        |p| p.disable_animations = !p.disable_animations,
                    )),
                )
                .child(section(s.behavior))
                .child(row("\u{e921}", s.tray, Some(s.tray_hint)).child(toggle(
                    "tray",
                    !self.prefs.quit_on_close,
                    |p| p.quit_on_close = !p.quit_on_close,
                )))
                .child(
                    div()
                        .mt(px(16.))
                        .text_color(t.muted)
                        .child(concat!("MusicX+  ", env!("CARGO_PKG_VERSION"))),
                ),
        )
    }
}

fn key(track: &Track) -> Option<TrackKey> {
    Some((track.owner_id?, track.id?))
}
fn group(track: &Track, tab: Tab) -> Option<(String, String)> {
    match tab {
        Tab::Tracks => None,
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
    count: usize,
}
impl Desktop {
    fn rows(&self, tracks: &[Track]) -> Vec<Row> {
        let n = &self.nav;
        let query = n.search.trim().to_lowercase();
        let mut rows = Vec::new();
        let mut groups = BTreeMap::new();
        for (index, track) in tracks.iter().enumerate() {
            if n.page == Page::Favorites && !key(track).is_some_and(|k| self.favorites.contains(&k))
            {
                continue;
            }
            if !query.is_empty()
                && ![
                    Some(&track.title),
                    Some(&track.artist),
                    track.album.as_ref().and_then(|a| a.title.as_ref()),
                ]
                .into_iter()
                .flatten()
                .any(|v| v.to_lowercase().contains(&query))
            {
                continue;
            }
            if n.tab != Tab::Tracks {
                let Some((id, _)) = group(track, n.tab) else {
                    continue;
                };
                if let Some((selected, _)) = &n.group {
                    if *selected != id {
                        continue;
                    }
                } else {
                    groups.entry(id).or_insert(Row { index, count: 0 }).count += 1;
                    continue;
                }
            }
            rows.push(Row { index, count: 1 });
        }
        rows.extend(groups.into_values());
        rows
    }
}

fn cover(name: &str, artist: bool) -> Div {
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
        .size(px(38.))
        .flex_shrink_0()
        .rounded(px(if artist { 19. } else { 5. }))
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
            d.font_weight(FontWeight::SEMIBOLD)
                .child(name.chars().take(1).collect::<String>())
        })
        .when(!artist, |d| {
            d.child(
                div()
                    .size(px(26.))
                    .rounded_full()
                    .bg(rgba(0x151523bc))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(0xffffff33))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .size(px(9.))
                                    .rounded_full()
                                    .bg(rgb(a))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(div().size(px(3.)).rounded_full().bg(rgb(b))),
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
        s: &Strings,
        message: &'static str,
        detail: Option<String>,
        cx: &mut Context<Login>,
    ) -> Div {
        let n = &self.nav;
        let tab = n.tab;
        let tabs = div()
            .flex()
            .items_center()
            .gap(px(if t.small { 12. } else { 26. }))
            .mb(px(14.))
            .children(
                [
                    (Tab::Tracks, s.all_tracks),
                    (Tab::Artists, s.artists),
                    (Tab::Albums, s.albums),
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
                                    .w(px(20.))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(t.accent),
                            )
                        })
                        .child(t.label(label))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            let nav = &mut a.desktop.nav;
                            nav.scroll = Default::default();
                            nav.tab = kind;
                            nav.group = None;
                            nav.typing = false;
                            cx.notify();
                        }))
                }),
            );
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tabs)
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
                            a.desktop.nav.scroll = Default::default();
                            a.desktop.nav.group = None;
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
        let Ok(tracks) = &lib.tracks else {
            return body.child(
                center(message)
                    .when_some(detail, |d, v| d.child(v))
                    .when_some(lib.total, |d, n| d.child(format!("{}   {n}", s.tracks))),
            );
        };
        let rows = self.rows(tracks);
        let count = rows.len();
        let body = if rows.is_empty() {
            body.child(center(if tracks.is_empty() {
                s.empty
            } else if !n.search.is_empty() {
                s.no_results
            } else if tab == Tab::Albums {
                s.no_albums
            } else if n.page == Page::Favorites {
                s.no_favorites
            } else {
                s.no_results
            }))
        } else {
            let tracks = tracks.clone();
            let stars = self.favorites.clone();
            let grouped = tab != Tab::Tracks && n.group.is_none();
            let compact = self.prefs.compact;
            let weak = cx.weak_entity();
            let smooth = self.animations();
            let covers = self.covers.clone();
            let client = lib.client.clone();
            let list_id = (n.page as usize) * 10 + (tab as usize) * 2 + usize::from(grouped);
            body.child(
                gpui::uniform_list(("tracks", list_id), count, move |range, _, cx| {
                    range
                        .map(|i| {
                            let row = &rows[i];
                            let track = &tracks[row.index];
                            let album = track
                                .album
                                .as_ref()
                                .and_then(|a| a.title.as_deref())
                                .unwrap_or_default();
                            let scroll_view = weak.clone();
                            let mut line = div()
                                .id(("row", i))
                                .when(smooth, |d| {
                                    d.on_scroll(move |event, _, cx| {
                                        let _ = scroll_view.update(cx, |app, cx| {
                                            if app.desktop.nav.scroll.wheel(event.delta) {
                                                cx.stop_propagation();
                                                cx.notify();
                                            }
                                        });
                                    })
                                })
                                .flex()
                                .items_center()
                                .w_full()
                                .h(px(if compact { 42. } else { 58. }))
                                .px(px(if t.small { 8. } else { 16. }))
                                .gap(px(if t.small { 8. } else { 14. }))
                                .rounded(px(5.))
                                .when(i % 2 == 0, |d| d.bg(t.card))
                                .hover(move |d| d.bg(t.hover));
                            let title = if grouped {
                                group(track, tab).unwrap().1
                            } else {
                                track.title.clone()
                            };
                            let artist_group = grouped && tab == Tab::Artists;
                            if !compact && artist_group {
                                line = line.child(cover(&title, true));
                            } else if !artist_group {
                                let art = track
                                    .artwork()
                                    .and_then(|url| covers.get(url, &client, &weak, cx));
                                if let Some(image) = art {
                                    line = line.child(
                                        gpui::img(image)
                                            .size(px(if compact { 30. } else { 38. }))
                                            .flex_shrink_0()
                                            .rounded(px(5.)),
                                    );
                                } else {
                                    let name = if album.is_empty() {
                                        &track.artist
                                    } else {
                                        album
                                    };
                                    line = line.child(
                                        cover(name, false).when(compact, |d| d.size(px(30.))),
                                    );
                                }
                            }
                            let artist = !grouped || tab == Tab::Albums;
                            line = line.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .when(artist && (!compact || t.small), |d| {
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
                            if compact && artist && !t.small {
                                line = line.child(
                                    div()
                                        .flex_1()
                                        .truncate()
                                        .text_color(t.muted)
                                        .child(track.artist.clone()),
                                );
                            }
                            let view = weak.clone();
                            if grouped {
                                let target = group(track, tab);
                                line.cursor_pointer()
                                    .child(div().text_color(t.muted).child(row.count.to_string()))
                                    .child(icon("\u{e76c}", 12.))
                                    .on_click(move |_, _, cx| {
                                        let _ = view.update(cx, |a, cx| {
                                            a.desktop.nav.group = target.clone();
                                            a.desktop.nav.scroll = Default::default();
                                            a.desktop.nav.search.clear();
                                            a.desktop.nav.typing = false;
                                            cx.notify();
                                        });
                                    })
                            } else {
                                let duration = track
                                    .duration
                                    .map(|d| format!("{}:{:02}", d / 60, d % 60))
                                    .unwrap_or_default();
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
                                .child(div().text_color(t.muted).text_size(px(13.)).child(duration))
                                .when_some(key(track), |d, k| {
                                    let liked = stars.contains(&k);
                                    d.child(
                                        div()
                                            .id(("heart", i))
                                            .size(px(32.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .text_color(if liked { t.accent } else { t.muted })
                                            .hover(move |d| d.text_color(t.accent))
                                            .child(icon(
                                                if liked { "\u{eb52}" } else { "\u{eb51}" },
                                                16.,
                                            ))
                                            .on_click(move |_, _, cx| {
                                                let _ = view.update(cx, |a, cx| {
                                                    a.desktop.star(k);
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                })
                            }
                        })
                        .collect()
                })
                .track_scroll(&n.scroll.handle)
                .w_full()
                .flex_1()
                .min_h_0(),
            )
        };
        body.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mt(px(10.))
                .text_size(px(12.))
                .text_color(t.muted)
                .child(t.label(s.loaded))
                .child(match lib.total {
                    Some(total) => format!("{} / {total}", tracks.len()),
                    None => tracks.len().to_string(),
                })
                .when(lib.next.is_some() && lib.page_error.is_none(), |d| {
                    d.child(div().text_color(t.accent).child(t.label(s.loading)))
                })
                .when(
                    !t.small
                        && lib.page_error.is_none()
                        && lib.next.is_none()
                        && lib.total.is_some_and(|n| n > tracks.len() as u64),
                    |d| d.child(t.label(s.count_diff)),
                )
                .when(lib.page_error.is_some(), |d| {
                    d.when(!t.small, |d| d.child(t.label(s.page_error))).child(
                        t.button(s.retry)
                            .id("retry-page")
                            .on_click(cx.listener(|a, _, _, cx| {
                            if matches!(&a.state,crate::State::SignedIn(lib) if lib.next.is_some())
                            {
                                a.load_pages(cx);
                            } else {
                                a.prepare(crate::library::Refresh::Full, cx);
                            }
                        })),
                    )
                })
                .when(n.page == Page::Favorites && !t.small, |d| {
                    d.child(t.label(s.local))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tabs_search_and_favorites_use_the_same_tracks() {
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
        d.nav.group = group(&tracks[0], Tab::Artists);
        assert_eq!(d.rows(&tracks).len(), 2);
        d.nav.group = None;
        d.nav.tab = Tab::Albums;
        assert_eq!(d.rows(&tracks).len(), 2);
        d.nav.search = "ГРУП".to_owned();
        assert_eq!(d.rows(&tracks).len(), 1);
        d.navigate(Page::Favorites);
        d.favorites.insert((6, 1));
        let rows = d.rows(&tracks);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].index, 2);
    }
}
