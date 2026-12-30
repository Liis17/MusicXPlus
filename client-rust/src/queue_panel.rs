use super::*;
use crate::{covers::Covers, player::PlayFrom};
use reqwest::blocking::Client;

// The gap that separates the panel from the open page.
const GAP: f32 = 8.;

fn queue_scroll(desktop: &mut Desktop) -> &mut crate::scroll::Scroll {
    &mut desktop.queue_scroll
}

#[derive(Clone)]
struct Rows {
    covers: Covers,
    client: Client,
    view: gpui::WeakEntity<Login>,
    compact: bool,
    theme: Theme,
}

impl Rows {
    fn row(
        &self,
        line: gpui::Stateful<Div>,
        track: &Track,
        position: usize,
        active: bool,
        cx: &mut gpui::App,
    ) -> gpui::Stateful<Div> {
        let t = self.theme;
        let blocked = track.restricted;
        let side = if self.compact { 30. } else { 40. };
        let art = track
            .artwork()
            .and_then(|url| self.covers.get(url, &self.client, &self.view, cx));
        let view = self.view.clone();
        line.flex()
            .items_center()
            .w_full()
            .h(px(if self.compact { 42. } else { 54. }))
            .px(px(8.))
            .gap(px(12.))
            .rounded(px(5.))
            .when(blocked, |d| d.opacity(if t.dark { 0.52 } else { 0.56 }))
            .when(!blocked, |d| {
                d.cursor_pointer().hover(move |d| d.bg(t.hover))
            })
            .child(match art {
                Some(image) => gpui::img(image)
                    .grayscale(blocked)
                    .size(px(side))
                    .flex_shrink_0()
                    .rounded(px(5.))
                    .into_any_element(),
                None => cover_at(track.cover_name(), false, side).into_any_element(),
            })
            .child(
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
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(t.muted)
                            .child(track.artist.clone()),
                    ),
            )
            .children(track.duration.map(|d| {
                div()
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .text_color(t.muted)
                    .child(format!("{}:{:02}", d / 60, d % 60))
            }))
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |app, cx| app.choose_queued(position, cx));
            })
    }
}

impl Login {
    fn choose_queued(&mut self, position: usize, cx: &mut Context<Self>) {
        let q = &mut self.desktop.player.queue;
        let Some(&index) = q.order.get(position) else {
            return;
        };
        let track = &q.tracks[index];
        if track.restricted {
            let (track, source) = (track.clone(), q.source.clone());
            self.show_restriction(track, source, index, cx);
        } else if position == q.cursor {
            self.control(Action::Toggle, cx);
        } else if q.select(position) {
            self.play_current(PlayFrom::Click, cx);
        }
    }
}

impl Desktop {
    pub(super) fn queue_open(&self) -> bool {
        self.queue.target > 0.
    }

    pub(super) fn show_queue(&mut self, open: bool) {
        self.queue_scroll.end_drag();
        let target = if open { 1. } else { 0. };
        // Reverse from the last painted width, even on repeated clicks.
        self.queue
            .begin(self.queue.value, target, self.animations());
    }

    // In a small window the queue takes the place of the page.
    pub(super) fn uncover_page(&mut self) {
        if self.small_window && self.queue_open() {
            self.show_queue(false);
        }
    }

    pub fn rewind_queue(&mut self) {
        self.queue_scroll = Default::default();
    }

    pub(super) fn queue_width(&self, t: Theme) -> f32 {
        (t.width * 0.28).clamp(280., 360.) * self.queue.value
    }

    // None keeps the panel in place of the page.
    pub(super) fn queue_panel(
        &self,
        lib: &Library,
        t: Theme,
        s: &Strings,
        width: Option<f32>,
        cx: &mut Context<Login>,
    ) -> Div {
        let q = &self.player.queue;
        let rows = Rows {
            covers: self.covers.clone(),
            client: lib.client.clone(),
            view: cx.weak_entity(),
            compact: self.prefs.compact,
            theme: t,
        };
        let section = |label| {
            div()
                .px(px(8.))
                .mb(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t.label(label))
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(8.))
            .pr(px(14.))
            .mb(px(14.))
            .child(
                div()
                    .text_size(px(18.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.label(s.queue)),
            )
            .child(
                div()
                    .id("close-queue")
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .text_color(t.muted)
                    .hover(move |d| d.bg(t.hover).text_color(t.ink))
                    .child(icon("\u{e711}", 12.))
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.desktop.show_queue(false);
                        cx.notify();
                    })),
            );
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px(14.))
            .pl(px(10.))
            .pb(px(8.))
            .child(header);
        if let Some(track) = q.current() {
            let line = div().id("queue-current");
            body = body.child(section(s.now_playing)).child(
                div()
                    .pr(px(14.))
                    .child(rows.row(line, track, q.cursor, true, cx)),
            );
        } else {
            body = body.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .pr(px(10.))
                    .text_center()
                    .text_color(t.muted)
                    .child(t.label(s.empty_queue)),
            );
        }
        if q.has_next() {
            let first = q.cursor + 1;
            let upcoming = q.order[first..].to_vec();
            let tracks = q.tracks.clone();
            let smooth = self.animations();
            let list = gpui::uniform_list("queue-tracks", upcoming.len(), move |range, _, cx| {
                range
                    .map(|i| {
                        let line = scroll_row(i, &rows.view, smooth, queue_scroll);
                        rows.row(line, &tracks[upcoming[i]], first + i, false, cx)
                    })
                    .collect()
            })
            .track_scroll(&self.queue_scroll.handle);
            body = body
                .child(section(s.up_next).mt(px(18.)))
                .child(scroll_area(&self.queue_scroll, queue_scroll, list, t, cx));
        }
        let panel = div().h_full().rounded_tl(px(10.)).bg(rgba(if t.dark {
            0xffffff06
        } else {
            0xffffff55
        }));
        match width {
            // Keep the full layout while the edge of the window reveals it.
            Some(width) => div()
                .flex_shrink_0()
                .h_full()
                .w(px(width))
                .overflow_hidden()
                .child(
                    panel
                        .ml(px(GAP))
                        .w(px(width / self.queue.value - GAP))
                        .child(body),
                ),
            None => panel.flex_1().min_w_0().child(body),
        }
    }
}
