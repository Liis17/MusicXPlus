use super::*;
use std::mem;

fn layout(width: f32, gap: f32) -> (usize, f32) {
    let columns = (((width + gap) / (148. + gap)) as usize).max(1);
    (columns, ((width + gap) / columns as f32 - gap).floor())
}

impl Login {
    fn open_collection(
        &mut self,
        group: (String, String),
        source: TrackSource,
        cx: &mut Context<Self>,
    ) {
        let n = &mut self.desktop.nav;
        n.search.active = false;
        n.end_drag();
        n.before_group = Some((mem::take(&mut n.search), mem::take(&mut n.scroll)));
        n.group = Some(group);
        self.desktop
            .catalog
            .close_selection(&self.desktop.player.queue);
        if source != TrackSource::Library {
            self.desktop.catalog.source = source;
            self.fetch_selection(cx);
        }
        cx.notify();
    }
}

impl Desktop {
    pub(super) fn grid(
        &self,
        lib: &Library,
        t: Theme,
        lang: Language,
        rows: Vec<Row>,
        cx: &mut Context<Login>,
    ) -> Div {
        let tab = self.nav.tab;
        let artist = tab == Tab::Artists;
        let gap = if t.small { 12. } else { 20. };
        let inset = if t.small { 12. } else { 32. };
        let (columns, side) = layout(t.width - self.sidebar_width(t) - inset * 2. - 14., gap);
        let tracks = lib.tracks.clone().unwrap_or_default();
        let playlists = self.catalog.playlists.items.clone();
        let weak = cx.weak_entity();
        let smooth = self.animations();
        let covers = self.covers.clone();
        let client = lib.client.clone();
        let list = gpui::uniform_list(
            ("covers", tab as usize),
            rows.len().div_ceil(columns),
            move |range, _, cx| {
                range
                    .map(|line| {
                        let start = line * columns;
                        let end = (start + columns).min(rows.len());
                        scroll_row(line, &weak, smooth)
                            .flex()
                            .gap(px(gap))
                            .h(px(side + 74.))
                            .children(rows[start..end].iter().map(|row| {
                                let (group, caption, photo, source) = if tab == Tab::Playlists {
                                    let p = &playlists[row.index];
                                    (
                                        (
                                            format!("{}/{}", p.key.owner_id, p.key.id),
                                            p.title.clone(),
                                        ),
                                        p.count.map(|n| lang.track_count(n)).unwrap_or_default(),
                                        p.photo.as_deref(),
                                        TrackSource::Playlist(p.key.clone()),
                                    )
                                } else {
                                    let track = &tracks[row.index];
                                    let caption = if artist {
                                        lang.track_count(row.count)
                                    } else {
                                        track.artist.clone()
                                    };
                                    let source = if artist {
                                        TrackSource::Library
                                    } else {
                                        track
                                            .album
                                            .as_ref()
                                            .and_then(library::Album::playlist_id)
                                            .map(TrackSource::Playlist)
                                            .unwrap_or_default()
                                    };
                                    (group(track, tab).unwrap(), caption, track.artwork(), source)
                                };
                                let art = photo.and_then(|url| covers.get(url, &client, &weak, cx));
                                let radius = px(if artist { side * 0.5 } else { 8. });
                                let image = if let Some(image) = art {
                                    gpui::img(image)
                                        .size(px(side))
                                        .rounded(radius)
                                        .into_any_element()
                                } else {
                                    cover_at(&group.1, artist, side).into_any_element()
                                };
                                let view = weak.clone();
                                div()
                                    .id(("collection", row.index))
                                    .w(px(side))
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .when(artist, |d| d.text_center())
                                    .hover(move |d| d.text_color(t.accent))
                                    .child(
                                        div().relative().size(px(side)).child(image).child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .rounded(radius)
                                                .hover(|d| d.bg(rgba(0xffffff19))),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .mt(px(8.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(group.1.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .text_color(t.muted)
                                            .truncate()
                                            .child(caption),
                                    )
                                    .on_click(move |_, _, cx| {
                                        let _ = view.update(cx, |app, cx| {
                                            app.open_collection(group.clone(), source.clone(), cx)
                                        });
                                    })
                            }))
                    })
                    .collect()
            },
        );
        self.scroll_list(list, t, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_fits_narrow_windows_and_hd_with_both_sidebar_sizes() {
        for (width, gap) in [(318., 12.), (954., 20.), (1138., 20.)] {
            let (columns, side) = layout(width, gap);
            assert!(columns >= 2 && (148. ..=200.).contains(&side));
            assert!(columns as f32 * (side + gap) - gap <= width);
        }
    }
}
