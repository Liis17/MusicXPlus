use super::*;

#[path = "full_player.rs"]
mod full_player;
use crate::{
    State,
    audio_bands::BANDS,
    player::{Failure, Phase, PlayFrom},
};
use gpui::{
    Bounds, HitboxBehavior, MouseButton, MouseDownEvent, ObjectFit, Point, RenderImage, canvas,
    fill, point, size,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

fn playback_error(t: Theme, s: &Strings, failure: Failure) -> gpui::AnyElement {
    use library::Error;
    let (label, code) = match failure {
        Failure::NoSource => return t.label(s.no_source),
        Failure::Request(Error::Timeout) => return t.label(s.track_timeout),
        Failure::Request(Error::Http(n)) => (s.track_load_error, format!("HTTP {n}")),
        Failure::Request(Error::Vk(n)) => (s.track_load_error, format!("VK {n}")),
        Failure::Request(Error::InvalidToken | Error::ExpiredToken) => {
            return t.label(s.music_denied);
        }
        Failure::Request(_) => return t.label(s.track_load_error),
        #[cfg(target_os = "macos")]
        Failure::NoEngine => return t.label(s.no_engine),
        #[cfg(windows)]
        Failure::Windows(0) => return t.label(s.device_error),
        #[cfg(windows)]
        Failure::Windows(hr) => {
            let label = if hr as u32 == 0xc00d36c4 {
                s.track_format_error
            } else {
                s.device_error
            };
            (label, format!("0x{hr:08X}"))
        }
    };
    div()
        .flex()
        .gap(px(6.))
        .child(code)
        .child(t.label(label))
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Slider {
    Position,
    Volume,
    Band(usize),
}

#[derive(Default)]
pub(super) struct Sliders {
    position: Rc<Cell<Bounds<Pixels>>>,
    volume: Rc<Cell<Bounds<Pixels>>>,
    bands: [Rc<Cell<Bounds<Pixels>>>; BANDS],
    drag: Option<(Slider, f64)>,
}

// The mini player's change from one track to the next.
#[derive(Default)]
pub(super) struct TrackSlide {
    shown: Option<Track>,
    // The previous track and the offset it had when the change began.
    old: Option<(Option<Track>, f32)>,
    entry: Transition,
}

impl TrackSlide {
    pub(super) fn follow(&mut self, track: Option<&Track>, backwards: bool, animated: bool) {
        // Refreshed links or restrictions still describe the same track.
        let id = |t: &Track| (t.key(), t.title.clone(), t.artist.clone());
        if self.shown.as_ref().map(id) == track.map(id) {
            return;
        }
        let old = std::mem::replace(&mut self.shown, track.cloned());
        // The next track enters from the right, the previous one from the left.
        self.old = animated.then_some((old, self.entry.value));
        self.entry
            .begin(if backwards { -1. } else { 1. }, 0., animated);
    }

    pub(super) fn advance(&mut self, now: Instant) -> bool {
        let moving = self.entry.advance(now, 0.36);
        if !moving {
            self.old = None;
        }
        moving
    }

    fn moving(&self) -> bool {
        self.entry.start.is_some()
    }

    // Offsets are fractions of the travel distance: 0 is at rest, 1 is off to the right.
    fn offset(&self) -> f32 {
        self.entry.value
    }

    fn leaving(&self) -> Option<(&Option<Track>, f32)> {
        let (track, from) = self.old.as_ref()?;
        let start = self.entry.start?.1;
        let left = self.entry.value / start;
        Some((track, from * left - start * (1. - left)))
    }
}

impl Sliders {
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn dragged(&self, kind: Slider) -> bool {
        matches!(self.drag, Some((active, _)) if active == kind)
    }

    pub(super) fn rect(&self, kind: Slider) -> &Rc<Cell<Bounds<Pixels>>> {
        match kind {
            Slider::Position => &self.position,
            Slider::Volume => &self.volume,
            Slider::Band(band) => &self.bands[band],
        }
    }

    fn render(
        &self,
        kind: Slider,
        value: f64,
        loaded: f64,
        enabled: bool,
        t: Theme,
        cx: &Context<Login>,
    ) -> Div {
        let area = self.rect(kind).clone();
        let dragged = self.dragged(kind);
        let value = value.clamp(0., 1.) as f32;
        div()
            .flex_1()
            .min_w_0()
            .h(px(if t.stage { 26. } else { 20. }))
            .when(enabled, |d| {
                // A hover style makes gpui repaint when the pointer enters or leaves.
                d.cursor_pointer().hover(|d| d).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                        app.start_slider(kind, e.position, cx);
                    }),
                )
            })
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        let active = t.stage || dragged || hitbox.is_hovered(window);
                        let width = (bounds.size.width - px(14.)).max(px(1.));
                        let origin =
                            bounds.origin + point(px(7.), bounds.size.height / 2. - px(2.));
                        let track = Bounds::new(origin, size(width, px(4.)));
                        area.set(track);
                        window.paint_quad(
                            fill(track, t.muted.opacity(if t.stage { 0.45 } else { 0.3 }))
                                .corner_radii(px(2.)),
                        );
                        if loaded > 0. {
                            let part = Bounds::new(origin, size(width * loaded as f32, px(4.)));
                            window
                                .paint_quad(fill(part, t.muted.opacity(0.35)).corner_radii(px(2.)));
                        }
                        if enabled {
                            let amount = width * value;
                            let played = Bounds::new(origin, size(amount, px(4.)));
                            let color = if active { t.accent } else { t.ink };
                            window.paint_quad(fill(played, color).corner_radii(px(2.)));
                            if !active {
                                return;
                            }
                            knob(origin + point(amount, px(2.)), t, window);
                        }
                    },
                )
                .size_full(),
            )
    }
}

pub(super) fn knob(center: Point<Pixels>, t: Theme, window: &mut gpui::Window) {
    for (r, color) in [
        (7., t.edge),
        (6., rgb(if t.dark { 0x454545 } else { 0xffffff })),
        (4.5, t.accent),
    ] {
        let circle = Bounds::new(center - point(px(r), px(r)), size(px(r * 2.), px(r * 2.)));
        window.paint_quad(fill(circle, color).corner_radii(px(r)));
    }
}

impl Login {
    pub(super) fn start_slider(&mut self, kind: Slider, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.desktop.sliders.drag = Some((kind, 0.));
        self.drag_slider(at, false, cx);
    }

    pub(super) fn drag_slider(&mut self, at: Point<Pixels>, finish: bool, cx: &mut Context<Self>) {
        let sliders = &mut self.desktop.sliders;
        let Some((kind, _)) = sliders.drag else {
            return;
        };
        let area = sliders.rect(kind).get();
        let value = match kind {
            Slider::Band(_) => 1. - (at.y - area.origin.y) / area.size.height.max(px(1.)),
            _ => (at.x - area.origin.x) / area.size.width.max(px(1.)),
        }
        .clamp(0., 1.) as f64;
        sliders.drag = (!finish).then_some((kind, value));
        match kind {
            Slider::Volume => self.control(Action::Volume(value), cx),
            Slider::Band(band) => self.set_band(band, value, cx),
            Slider::Position if finish => {
                self.control(Action::Seek(value * self.desktop.player.duration), cx)
            }
            Slider::Position => cx.notify(),
        }
    }

    #[cfg(windows)]
    pub fn play_first(&mut self, cx: &mut Context<Self>) {
        self.start_list(None, cx);
    }

    pub(super) fn choose_track(&mut self, index: usize, cx: &mut Context<Self>) {
        let State::SignedIn(lib) = &self.state else {
            return;
        };
        let Some((tracks, source)) = self.desktop.current_list(lib) else {
            return;
        };
        let Some(track) = tracks.get(index) else {
            return;
        };
        if track.restricted {
            self.show_restriction(track.clone(), source, index, cx);
            return;
        }
        let q = &self.desktop.player.queue;
        let key = track.origin();
        // Likes insert and remove library rows, so their positions and IDs can differ from the queue.
        let by_key = source == TrackSource::Library && key.is_some();
        let selected = q.source == source
            && (by_key || q.order.get(q.cursor) == Some(&index))
            && key == q.current().and_then(Track::origin);
        if selected {
            self.control(Action::Toggle, cx);
        } else {
            self.start_list(Some(index), cx);
        }
    }

    fn start_list(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let State::SignedIn(lib) = &self.state else {
            return;
        };
        let Some((tracks, source)) = self.desktop.current_list(lib) else {
            return;
        };
        let n = &self.desktop.nav;
        let all = (n.group.is_none() || source != TrackSource::Library)
            && self.desktop.list_filter().is_empty();
        let indices: Vec<_> = if all {
            (0..tracks.len()).collect()
        } else {
            self.desktop
                .collect_rows(tracks, false)
                .into_iter()
                .map(|row| row.index)
                .collect()
        };
        if !self
            .desktop
            .player
            .queue
            .start(tracks.clone(), source, indices, index, all)
        {
            return;
        }
        self.desktop.catalog.playing = None;
        self.play_current(
            if index.is_some() {
                PlayFrom::Click
            } else {
                PlayFrom::Next
            },
            cx,
        );
    }
}

fn timestamp(seconds: f64) -> String {
    let seconds = seconds as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub(super) fn button(
    id: &'static str,
    glyph: &'static str,
    t: Theme,
    enabled: bool,
    active: bool,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(if t.stage {
            46.
        } else if t.small {
            32.
        } else {
            36.
        }))
        .rounded(px(5.))
        .when(t.stage && active, |d| d.bg(t.accent.opacity(0.12)))
        .when(!t.stage, |d| d.text_color(t.muted))
        .when(active, |d| d.text_color(t.accent))
        .when(enabled, |d| {
            d.cursor_pointer().hover(move |d| {
                if t.stage {
                    d.bg(t.hover)
                } else if active {
                    d.text_color(t.accent.opacity(0.8))
                } else {
                    d.text_color(t.ink)
                }
            })
        })
        .when(!enabled, |d| d.opacity(0.38))
        .child(icon(glyph, if t.stage { 21. } else { 17. }))
}

impl Desktop {
    pub(crate) fn cancel_seek(&mut self) {
        if matches!(self.sliders.drag, Some((Slider::Position, _))) {
            self.sliders.drag = None;
        }
    }

    fn timeline(&self, t: Theme, cx: &Context<Login>) -> Div {
        let p = &self.player;
        let can_seek = matches!(p.phase, Phase::Playing | Phase::Paused) && p.duration > 0.;
        let progress = match self.sliders.drag {
            Some((Slider::Position, fraction)) => fraction,
            _ if can_seek => (p.position / p.duration).clamp(0., 1.),
            _ => 0.,
        };
        let time = |seconds| {
            div()
                .w(px(42.))
                .flex_shrink_0()
                .text_center()
                .text_size(px(12.))
                .text_color(t.muted)
                .child(timestamp(seconds))
        };
        div()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .child(time(progress * p.duration))
            .child(self.sliders.render(
                Slider::Position,
                progress,
                self.player.loaded,
                can_seek,
                t,
                cx,
            ))
            .child(time(p.duration))
    }

    fn volume(&self, t: Theme, cx: &Context<Login>) -> Div {
        let p = &self.player;
        let muted = p.volume == 0.;
        div()
            .flex()
            .items_center()
            // The buttons next to it keep their size in a narrow window.
            .min_w(px(90.))
            .w(px(if t.stage {
                186.
            } else if t.small {
                96.
            } else if t.narrow {
                129.
            } else {
                148.
            }))
            .child(
                button(
                    "mute",
                    if muted { "\u{e74f}" } else { "\u{e767}" },
                    t,
                    true,
                    false,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    let v = if muted {
                        app.desktop.player.unmuted
                    } else {
                        0.
                    };
                    app.control(Action::Volume(v), cx);
                })),
            )
            .child(
                self.sliders
                    .render(Slider::Volume, p.volume, 0., true, t, cx),
            )
    }

    fn track_detail(&self, track: &Track, t: Theme, s: &Strings) -> gpui::AnyElement {
        if let Some(error) = self.like_error(track, s) {
            return div().truncate().child(error).into_any_element();
        }
        match self.player.phase {
            Phase::Loading => t.label(s.loading_track),
            Phase::Playing if self.player.buffering => t.label(s.loading_track),
            Phase::Unavailable(failure) => playback_error(t, s, failure),
            Phase::DeviceError => t.label(s.device_error),
            _ => div()
                .truncate()
                .child(track.artist.clone())
                .into_any_element(),
        }
    }

    fn transport(&self, t: Theme, lib: &Library, cx: &Context<Login>) -> Div {
        let p = &self.player;
        let q = &p.queue;
        let current = q.current();
        let available = current.is_some()
            || self
                .current_list(lib)
                .is_some_and(|(list, _)| list.iter().any(|track| !track.restricted));
        let can_play = cfg!(windows) && available;
        let shuffled = q.shuffled;
        let face = if t.stage { t.accent } else { t.ink };
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .gap(px(if t.stage {
                16.
            } else if t.small {
                2.
            } else {
                8.
            }))
            .child(
                button("shuffle", "\u{e8b1}", t, available, shuffled).when(available, |b| {
                    b.on_click(
                        cx.listener(move |a, _, _, cx| a.control(Action::Shuffle(!shuffled), cx)),
                    )
                }),
            )
            .child(
                button("previous", "\u{e892}", t, current.is_some(), false)
                    .on_click(cx.listener(|a, _, _, cx| a.control(Action::Previous, cx))),
            )
            .child(
                div()
                    .id("play-pause")
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .size(px(if t.stage {
                        64.
                    } else if t.small {
                        36.
                    } else {
                        38.
                    }))
                    .bg(face)
                    .text_color(rgb(if t.dark { 0x101010 } else { 0xffffff }))
                    .when(can_play, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(face.opacity(0.88)))
                            .on_click(cx.listener(|a, _, _, cx| a.control(Action::Toggle, cx)))
                    })
                    .when(!can_play, |d| d.opacity(0.4))
                    .child(match (t.stage, p.playing()) {
                        (true, true) => icon("\u{e769}", 27.),
                        (true, false) => icon("\u{e768}", 27.),
                        (false, true) => icon("\u{f8ae}", 16.),
                        (false, false) => icon("\u{f5b0}", 16.),
                    }),
            )
            .child(
                button("next", "\u{e893}", t, q.has_next(), false)
                    .on_click(cx.listener(|a, _, _, cx| a.control(Action::Next, cx))),
            )
            .child(if t.stage || t.narrow {
                self.queue_button(t, cx).into_any_element()
            } else {
                // Balance shuffle, so the play button stays in the middle.
                div().size(px(36.)).into_any_element()
            })
    }

    fn queue_button(&self, t: Theme, cx: &Context<Login>) -> gpui::Stateful<Div> {
        let open = self.queue_open() && !t.stage;
        button("queue", "\u{e8fd}", t, true, open).on_click(cx.listener(|a, _, window, cx| {
            if window.is_fullscreen() {
                a.desktop.toggle_fullscreen(window, cx);
                a.desktop.show_queue(true);
            } else {
                a.desktop.show_queue(!a.desktop.queue_open());
            }
            cx.notify();
        }))
    }

    // gpui clips children to a plain rectangle. Size each cover to its visible part
    // instead, so the corners stay round while it slides through the slot.
    fn mini_artwork(
        &self,
        track: Option<&Track>,
        offset: f32,
        side: f32,
        lib: &Library,
        t: Theme,
        cx: &mut Context<Login>,
    ) -> Div {
        let width = px(side * (1. - offset.abs()));
        let hidden = px(side * offset.min(0.));
        let art = if let Some(track) = track {
            if let Some(image) = self.mini_cover(track, lib, cx) {
                div().h(px(side)).child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let slot = Bounds::new(
                                bounds.origin + point(hidden, px(0.)),
                                size(px(side), px(side)),
                            );
                            let whole = ObjectFit::Contain.get_bounds(slot, image.size(0));
                            let _ =
                                window.paint_image(bounds, whole, px(5.).into(), image, 0, false);
                        },
                    )
                    .size_full(),
                )
            } else {
                cover_at(track.cover_name(), false, side).overflow_hidden()
            }
        } else {
            div()
                .flex()
                .h(px(side))
                .rounded(px(5.))
                .items_center()
                .justify_center()
                .overflow_hidden()
                .bg(t.card)
                .text_color(t.muted)
                .child(icon("\u{e8d6}", 21.))
        };
        art.absolute()
            .top_0()
            .left(px(side * offset.max(0.)))
            .w(width)
    }

    fn mini_cover(
        &self,
        track: &Track,
        lib: &Library,
        cx: &mut Context<Login>,
    ) -> Option<Arc<RenderImage>> {
        let view = cx.weak_entity();
        self.covers.get(track.artwork()?, &lib.client, &view, cx)
    }

    // Both tracks share one clipped slot: the old one leaves while the new one arrives.
    fn mini_track(&self, lib: &Library, t: Theme, s: &Strings, cx: &mut Context<Login>) -> Div {
        let q = &self.player.queue;
        let slide = &self.track_slide;
        let side = if t.small { 44. } else { 56. };
        // Have the neighbours ready, so a cover does not pop in after the transition.
        for position in [Some(q.cursor + 1), q.cursor.checked_sub(1)] {
            let track = position
                .and_then(|i| q.order.get(i))
                .and_then(|&i| q.tracks.get(i));
            if let Some(track) = track {
                self.mini_cover(track, lib, cx);
            }
        }
        let text = |track: Option<&Track>, leaving: bool| {
            let Some(track) = track else {
                return div()
                    .truncate()
                    .text_color(t.muted)
                    .child(t.label(s.select_track));
            };
            // The next track always starts in Loading. Do not flash that label mid-slide.
            let loading = self.player.phase == Phase::Loading;
            let detail = if leaving || (loading && slide.moving()) {
                track.artist.clone().into_any_element()
            } else {
                self.track_detail(track, t, s)
            };
            div()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(track.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(detail),
                )
        };
        // Fade the old lines out before the new ones appear, so they never overlap.
        let line = |offset: f32| {
            div()
                .absolute()
                .top_0()
                .left(px(offset * 32.))
                .size_full()
                .flex()
                .items_center()
                .opacity((1. - 2. * offset.abs()).max(0.))
        };
        let mut art = div().relative().size(px(side)).flex_shrink_0();
        let mut lines = div()
            .relative()
            .h(px(side))
            .min_w_0()
            .overflow_hidden()
            // The lines are placed over an invisible copy, so the slot is as wide as the text.
            .child(text(q.current(), false).invisible());
        if let Some((track, offset)) = slide.leaving() {
            let track = track.as_ref();
            art = art.child(self.mini_artwork(track, offset, side, lib, t, cx));
            lines = lines.child(text(track, true).invisible());
            lines = lines.child(line(offset).child(text(track, true).flex_1().min_w_0()));
        }
        let current = q.current();
        let offset = slide.offset();
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(if t.small { 10. } else { 14. }))
            .child(art.child(self.mini_artwork(current, offset, side, lib, t, cx)))
            .child(lines.child(line(offset).child(text(current, false).flex_1().min_w_0())))
            .children(self.like_button(lib, t, cx))
    }

    pub(super) fn mini_player(
        &self,
        lib: &Library,
        t: Theme,
        s: &Strings,
        cx: &mut Context<Login>,
    ) -> Div {
        let timeline = self.timeline(t, cx);
        let transport = self.transport(t, lib, cx);
        let equalizer = self.equalizer_button(t, cx);
        let volume = self.volume(t, cx);
        let expand = button("enter-fullscreen", "\u{e740}", t, true, false)
            .on_click(cx.listener(|a, _, w, cx| a.desktop.toggle_fullscreen(w, cx)));
        let side = gpui::relative(if t.narrow { 0.27 } else { 0.28 });
        let info = self
            .mini_track(lib, t, s, cx)
            .id("open-player")
            .when(self.player.queue.current().is_some(), |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(|a, _, w, cx| a.desktop.toggle_fullscreen(w, cx)))
            })
            .when(!t.small, |d| d.w(side).flex_shrink_0())
            .when(t.small, |d| d.flex_1());
        let bar = div()
            .flex()
            .flex_shrink_0()
            .bg(rgba(if t.dark { 0x00000059 } else { 0xffffff8c }))
            .px(px(if t.narrow { 12. } else { 16. }))
            .py(px(10.))
            .gap(px(12.));
        if t.small {
            bar.flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(info)
                        .child(transport),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(timeline)
                        .children(equalizer)
                        .child(volume)
                        .child(expand),
                )
        } else {
            bar.items_center()
                .child(info)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(2.))
                        .child(transport)
                        .child(div().flex().w_full().max_w(px(680.)).child(timeline)),
                )
                .child(
                    div()
                        .w(side)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .children(equalizer)
                        .when(!t.narrow, |d| d.child(self.queue_button(t, cx)))
                        .child(volume)
                        .child(expand),
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn track(id: i64) -> Track {
        serde_json::from_value(serde_json::json!({
            "id": id, "owner_id": 1, "title": format!("T{id}"), "artist": "A"
        }))
        .unwrap()
    }

    #[test]
    fn track_slide_follows_direction_and_ignores_metadata_updates() {
        let mut slide = TrackSlide::default();
        let mut first = track(1);
        slide.follow(Some(&first), false, true);
        assert_eq!(slide.offset(), 1.);
        assert!(!slide.advance(Instant::now() + Duration::from_secs(1)));
        assert!(slide.leaving().is_none() && slide.offset() == 0.);

        first.restricted = true;
        slide.follow(Some(&first), false, true);
        assert!(!slide.moving());

        slide.follow(Some(&track(2)), true, true);
        assert_eq!(slide.offset(), -1.);
        let (old, offset) = slide.leaving().unwrap();
        assert!(old.as_ref().unwrap().id == Some(1) && offset == 0.);
    }

    #[test]
    fn interrupted_track_slide_continues_from_the_visible_position() {
        let mut slide = TrackSlide::default();
        slide.follow(Some(&track(1)), false, true);
        let start = slide.entry.start.unwrap().0;
        assert!(slide.advance(start + Duration::from_millis(80)));
        let visible = slide.offset();
        assert!(visible > 0. && visible < 1.);
        slide.follow(Some(&track(2)), false, true);
        assert_eq!(slide.leaving().unwrap().1, visible);
        assert!(!slide.advance(Instant::now() + Duration::from_secs(1)));
        assert!(slide.leaving().is_none());
    }

    #[test]
    fn disabled_animations_replace_the_track_immediately() {
        let mut slide = TrackSlide::default();
        slide.follow(Some(&track(1)), false, false);
        assert!(!slide.moving() && slide.offset() == 0. && slide.leaving().is_none());
    }
}
