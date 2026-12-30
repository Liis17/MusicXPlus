use super::*;
use crate::{State, library::RestrictionMessage};

pub(super) struct Dialog {
    title: String,
    artist: String,
    message: Option<RestrictionMessage>,
    // Closing the dialog cancels delivery of its result, including after logout.
    loading: Option<gpui::Task<()>>,
}

impl Login {
    pub(crate) fn sync_restrictions(&mut self, page: &[Track], cx: &mut Context<Self>) {
        if let State::SignedIn(lib) = &mut self.state
            && let Ok(tracks) = &mut lib.tracks
            && library::sync_restrictions(tracks, page)
        {
            Self::save_library(lib, cx);
        }
        let catalog = &mut self.desktop.catalog;
        library::sync_restrictions(&mut catalog.selection.items, page);
        if let Some((_, playing)) = &mut catalog.playing {
            library::sync_restrictions(&mut playing.items, page);
        }
        library::sync_restrictions(&mut self.desktop.player.queue.tracks, page);
    }

    pub(crate) fn show_restriction(
        &mut self,
        track: Track,
        source: TrackSource,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let State::SignedIn(lib) = &self.state else {
            return;
        };
        let lang = self.language.code();
        let key = track.key();
        let client = lib.client.clone();
        let popup = track.popup;
        // The SQLite snapshot contains the flag, never a track code or access key.
        let refresh = (popup.is_none() && key.is_some() && source == TrackSource::Library)
            .then(|| lib.page_request(lang, source, index.saturating_sub(library::PAGE_SIZE / 2)));
        let loading = self.session.current().cloned().map(|session| {
            cx.spawn(async move |view, cx| {
                let (fresh, message) = smol::unblock(move || {
                    let fresh = refresh.and_then(|fetch| {
                        library::matching_track(&fetch(&session).ok()?, key).cloned()
                    });
                    let message = popup
                        .as_deref()
                        .or_else(|| fresh.as_ref()?.popup.as_deref())
                        .and_then(|request| {
                            library::restriction_popup(&client, &session, lang, request).ok()
                        });
                    (fresh, message)
                })
                .await;
                let _ = view.update(cx, |this, cx| {
                    // A cached restriction may have been lifted. Restore the row
                    // without starting audio from what was a disabled control.
                    if let Some(track) = fresh.filter(|t| !t.restricted && !t.sources.is_empty()) {
                        this.sync_restrictions(&[track], cx);
                        this.desktop.dismiss_restriction(cx);
                        return;
                    }
                    if let Some(dialog) = &mut this.desktop.restriction {
                        dialog.message = message;
                        dialog.loading = None;
                        cx.notify();
                    }
                });
            })
        });
        self.desktop.nav.end_drag();
        self.desktop.nav.search.active = false;
        self.desktop.restriction = Some(Dialog {
            title: track.title,
            artist: track.artist,
            message: None,
            loading,
        });
        cx.notify();
    }
}

impl Desktop {
    pub fn restriction_open(&self) -> bool {
        self.restriction.is_some()
    }

    pub fn dismiss_restriction(&mut self, cx: &mut Context<Login>) {
        self.restriction = None;
        cx.notify();
    }

    pub fn restriction_dialog(
        &self,
        t: Theme,
        s: &Strings,
        cx: &Context<Login>,
    ) -> Option<gpui::Stateful<Div>> {
        let dialog = self.restriction.as_ref()?;
        let (heading, body) = match &dialog.message {
            Some(m) if m.text.is_empty() => (s.track_unavailable, m.title.as_str()),
            Some(m) if m.title.is_empty() => (s.track_unavailable, m.text.as_str()),
            Some(m) => (m.title.as_str(), m.text.as_str()),
            None if dialog.loading.is_some() => (s.track_unavailable, s.loading_list),
            None => (s.track_unavailable, s.track_restricted),
        };
        let button = div()
            .id("dismiss-restriction")
            .w_full()
            .h(px(32.))
            .rounded(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(t.accent)
            .text_color(rgb(if t.dark { 0x101010 } else { 0xffffff }))
            .hover(move |d| d.bg(t.accent.opacity(0.88)))
            .child(t.label(s.dismiss))
            .on_click(cx.listener(|a, _, _, cx| a.desktop.dismiss_restriction(cx)));
        let card = div()
            .id("restriction-card")
            .w(px(424_f32.min(t.width - 32.)))
            .rounded(px(8.))
            .shadow_xl()
            .overflow_hidden()
            .border_1()
            .border_color(t.edge)
            .bg(rgb(if t.dark { 0x2b2b2b } else { 0xffffff }))
            .text_color(t.ink)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading.to_owned()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .size(px(42.))
                                    .rounded(px(6.))
                                    .bg(t.accent.opacity(0.10))
                                    .text_color(t.accent)
                                    .child(icon("\u{e72e}", 20.)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(dialog.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(t.muted)
                                            .child(dialog.artist.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("restriction-message")
                            .min_h(px(40.))
                            .max_h(px(190.))
                            .overflow_y_scroll()
                            .child(body.to_owned()),
                    ),
            )
            .child(
                div()
                    .p(px(24.))
                    .border_t_1()
                    .border_color(t.edge)
                    .bg(rgb(if t.dark { 0x202020 } else { 0xf3f3f3 }))
                    .child(button),
            );
        Some(
            div()
                .id("restriction-modal")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000060))
                .on_click(cx.listener(|a, _, _, cx| a.desktop.dismiss_restriction(cx)))
                .child(card),
        )
    }
}
