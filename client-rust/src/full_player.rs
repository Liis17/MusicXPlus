use super::*;
use gpui::{RenderImage, linear_color_stop, linear_gradient};
use std::sync::{Arc, LazyLock};

// The sleeve covers the label. Generate the exposed grooves once, independently of the artwork.
static VINYL: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let pixels = image::RgbaImage::from_fn(640, 640, |x, y| {
        let x = x as f32 - 319.5;
        let y = y as f32 - 319.5;
        let radius = x.hypot(y);
        let shine = (0.90 * x - 0.436 * y).abs() / radius;
        let groove = if radius > 309. {
            0.
        } else {
            (radius * 1.84).sin()
        };
        let rim = if (316. ..318.).contains(&radius) {
            31.
        } else {
            0.
        };
        let level = (17. + 5. * groove + 62. * shine.powi(24) + rim) as u8;
        image::Rgba([level + 5, level + 2, level, 255])
    });
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
});

// Sample the two halves of the cached BGRA cover. Keep the text side close to the
// system surface even for bright white or pure black artwork.
fn backdrop(image: Option<&RenderImage>, t: Theme) -> [Rgba; 2] {
    let pixels = image.and_then(|art| art.as_bytes(0)).unwrap_or_default();
    let (top, bottom) = pixels.split_at(pixels.len() / 8 * 4);
    let tint = |pixels: &[u8], intensity: f32| {
        let mut sums = [0.; 3];
        let mut weight = 0.;
        for &[b, g, r, a] in pixels
            .as_chunks::<4>()
            .0
            .iter()
            .step_by((pixels.len() / 1024).max(1))
        {
            let w = (r.max(g).max(b) - r.min(g).min(b)) as f32 * a as f32;
            weight += w;
            for (sum, channel) in sums.iter_mut().zip([r, g, b]) {
                *sum += channel as f32 * w;
            }
        }
        let base = if t.dark { 0.072 } else { 0.972 };
        let [r, g, b] = if weight == 0. {
            [t.accent.r, t.accent.g, t.accent.b]
        } else {
            sums.map(|sum| sum / (255. * weight))
        };
        let brightness = 0.21 * r + 0.72 * g + 0.07 * b;
        let limit = if t.dark { 0.25 } else { 0.24 };
        let blend = intensity.min(limit / (brightness - base).abs().max(0.01));
        let [r, g, b] = [r, g, b].map(|v| base + (v - base) * blend);
        Rgba { r, g, b, a: 1. }
    };
    [tint(top, 0.64), tint(bottom, 0.14)]
}

impl Desktop {
    pub(crate) fn full_player(
        &self,
        lib: &Library,
        mut t: Theme,
        s: &Strings,
        height: f32,
        cx: &mut Context<Login>,
    ) -> Div {
        t.stage = true;
        let q = &self.player.queue;
        let current = q.current();
        let weak = cx.weak_entity();
        let image = self
            .player
            .large_artwork()
            .and_then(|url| self.covers.large(url, &lib.client, &weak, cx))
            .or_else(|| {
                current?
                    .artwork()
                    .and_then(|url| self.covers.get(url, &lib.client, &weak, cx))
            });
        let [start, end] = backdrop(image.as_deref(), t);
        let stacked = t.width < 900. || height > t.width;
        let padding = (t.width * 0.04).clamp(18., 72.);
        let width = (t.width - 2. * padding).min(if stacked { 560. } else { 1590. });
        let side = if stacked {
            (width * 0.68).min(height - 420.).max(120.)
        } else {
            (width * 0.365).min(height * 0.62).min(600.)
        };
        let wide = side * 1.24;
        let gap = if stacked { 22. } else { width * 0.065 };
        let title_size = if stacked {
            28.
        } else {
            (width * 0.038).clamp(32., 56.)
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(56.))
            .flex_shrink_0()
            .child(
                div()
                    .id("leave-fullscreen")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .h(px(42.))
                    .px(px(12.))
                    .rounded(px(7.))
                    .hover(move |d| d.bg(t.hover))
                    .child(icon("\u{e70d}", 18.))
                    .child(t.label(s.now_playing))
                    .on_click(cx.listener(|a, _, w, cx| a.desktop.toggle_fullscreen(w, cx))),
            )
            .child(
                button("restore-window", "\u{e73f}", t, true, false)
                    .on_click(cx.listener(|a, _, w, cx| a.desktop.toggle_fullscreen(w, cx))),
            );
        let sleeve = div()
            .relative()
            .w(px(wide))
            .h(px(side))
            .flex_shrink_0()
            .child(
                gpui::img(VINYL.clone())
                    .absolute()
                    .right_0()
                    .top(px(side * 0.02))
                    .size(px(side * 0.96))
                    .rounded_full(),
            )
            .child(
                div()
                    .relative()
                    .size(px(side))
                    .rounded(px(12.))
                    .shadow_xl()
                    .overflow_hidden()
                    .child(if let Some(cover) = image {
                        gpui::img(cover)
                            .size_full()
                            .rounded(px(12.))
                            .into_any_element()
                    } else {
                        cover_at(current.map_or("MusicX+", Track::cover_name), false, side)
                            .into_any_element()
                    }),
            );
        let album = current
            .and_then(|song| song.album.as_ref()?.title.as_deref())
            .filter(|title| !title.is_empty());
        let info = div()
            .flex()
            .flex_col()
            .min_w_0()
            .w(px(if stacked {
                width
            } else {
                (width - wide - gap).min(635.)
            }))
            .when(stacked, |d| d.text_center())
            .when_some(album.filter(|_| !stacked || height >= 730.), |d, album| {
                d.child(
                    div()
                        .mb(px(12.))
                        .truncate()
                        .text_color(t.muted)
                        .text_size(px(16.))
                        .line_height(px(22.))
                        .child(album.to_owned()),
                )
            })
            .child(
                div()
                    .text_size(px(title_size))
                    .line_height(px(title_size * 1.19))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(
                        current
                            .map(|song| song.title.clone())
                            .unwrap_or_else(|| "MusicX+".into()),
                    ),
            )
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(if stacked { 18. } else { 22. }))
                    .line_height(px(30.))
                    .text_color(t.muted)
                    .child(if let Some(song) = current {
                        self.track_detail(song, t, s)
                    } else {
                        t.label(s.select_track)
                    }),
            )
            .child(
                div()
                    .flex()
                    .mt(px(if stacked { 16. } else { 40. }))
                    .child(self.timeline(t, cx)),
            )
            .child(div().mt(px(16.)).child(self.transport(t, lib, cx)));
        let next = q.order.get(q.cursor + 1).and_then(|i| q.tracks.get(*i));
        let footer = div()
            .flex()
            .items_center()
            .h(px(70.))
            .gap(px(22.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when_some(next.filter(|_| !t.small), |d, track| {
                        d.child(
                            div()
                                .id("play-next")
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .cursor_pointer()
                                .hover(move |d| d.text_color(t.accent))
                                .when_some(
                                    track.artwork().and_then(|url| {
                                        self.covers.get(url, &lib.client, &weak, cx)
                                    }),
                                    |d, art| {
                                        d.child(
                                            gpui::img(art)
                                                .size(px(44.))
                                                .rounded(px(5.))
                                                .flex_shrink_0(),
                                        )
                                    },
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .child(div().text_color(t.muted).child(t.label(s.up_next)))
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(format!(
                                                    "{} · {}",
                                                    track.title, track.artist
                                                )),
                                        ),
                                )
                                .on_click(cx.listener(|a, _, _, cx| a.control(Action::Next, cx))),
                        )
                    }),
            )
            .when(current.is_some(), |d| {
                d.child(div().text_color(t.muted).child(format!(
                    "{} / {}",
                    q.cursor + 1,
                    q.order.len()
                )))
            })
            .children(self.like_button(lib, t, cx))
            .child(self.volume(t, cx));
        self.surface(t, cx)
            .bg(linear_gradient(
                115.,
                linear_color_stop(start, 0.),
                linear_color_stop(end, 0.86),
            ))
            .px(px(padding))
            .py(px((height * 0.023).min(32.)))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(gap))
                    .when(stacked, |d| d.flex_col())
                    .child(sleeve)
                    .child(info),
            )
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_samples_bgra_and_keeps_bright_or_dark_sleeves_legible() {
        let pixels = image::RgbaImage::from_fn(8, 8, |_, y| {
            if y < 4 {
                image::Rgba([0, 255, 255, 255])
            } else {
                image::Rgba([255, 0, 0, 255])
            }
        });
        let image = RenderImage::new([image::Frame::new(pixels)]);
        for dark in [true, false] {
            let t = Theme::new(dark, rgb(0xff0000), None, px(1280.));
            let [a, b] = backdrop(Some(&image), t);
            assert!(a.r > a.b && b.b > b.r);
            assert!(if dark { a.r < 0.4 } else { b.r > 0.7 });
            let [fallback, _] = backdrop(None, t);
            assert!(fallback.r > fallback.g && fallback.a == 1.);
        }
    }
}
