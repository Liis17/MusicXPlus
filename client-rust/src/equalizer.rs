use super::*;
use crate::audio_bands::*;
#[cfg(windows)]
use crate::player::Phase;
use gpui::{
    Bounds, HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, canvas, fill, point,
};
use player_ui::{Slider, knob};

const GAP: f32 = 8.;
const HEIGHT: f32 = 246.;

fn label(frequency: f64) -> String {
    if frequency < 1000. {
        format!("{frequency}")
    } else {
        format!("{}k", frequency / 1000.)
    }
}

// Half-decibel steps, so the middle is easy to hit.
fn decibels(fraction: f64) -> f64 {
    ((fraction * 2. - 1.) * MAX_GAIN * 2.).round() / 2.
}

impl Login {
    pub(super) fn set_band(&mut self, band: usize, fraction: f64, cx: &mut Context<Self>) {
        let gain = decibels(fraction);
        if self.desktop.prefs.equalizer[band] != gain {
            self.desktop.prefs.equalizer[band] = gain;
            self.equalizer_changed(cx);
        }
    }

    // The sound follows at once, the settings file waits until the sliders rest.
    fn equalizer_changed(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        self.desktop.apply_equalizer();
        self.save_later(cx);
        cx.notify();
    }
}

impl Desktop {
    #[cfg(windows)]
    pub fn apply_equalizer(&mut self) {
        self.player.equalize(&self.prefs.equalizer);
    }

    pub(super) fn equalizer_open(&self) -> bool {
        self.equalizer.target > 0.
    }

    pub(super) fn show_equalizer(&mut self, open: bool) {
        let target = if open { 1. } else { 0. };
        // Reverse from the last painted height, even on repeated clicks.
        self.equalizer
            .begin(self.equalizer.value, target, self.animations());
    }

    pub(super) fn equalizer_button(
        &self,
        t: Theme,
        cx: &Context<Login>,
    ) -> Option<gpui::Stateful<Div>> {
        // There is no sound to change on macOS yet.
        cfg!(windows).then(|| {
            player_ui::button("equalizer", "\u{e9e9}", t, true, self.equalizer_open()).on_click(
                cx.listener(|a, _, _, cx| {
                    a.desktop.show_equalizer(!a.desktop.equalizer_open());
                    cx.notify();
                }),
            )
        })
    }

    fn band(&self, band: usize, t: Theme, cx: &Context<Login>) -> Div {
        let gain = self.prefs.equalizer[band].clamp(-MAX_GAIN, MAX_GAIN);
        let area = self.sliders.rect(Slider::Band(band)).clone();
        let dragged = self.sliders.dragged(Slider::Band(band));
        let slider = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let active = dragged || hitbox.is_hovered(window);
                let height = (bounds.size.height - px(14.)).max(px(1.));
                let origin = bounds.origin + point(bounds.size.width / 2. - px(2.), px(7.));
                let track = Bounds::new(origin, size(px(4.), height));
                area.set(track);
                window.paint_quad(fill(track, t.muted.opacity(0.3)).corner_radii(px(2.)));
                // Fill from the middle: up for a boost, down for a cut.
                let middle = height / 2.;
                let y = middle * (1. - (gain / MAX_GAIN) as f32);
                let changed = Bounds::new(
                    origin + point(px(0.), y.min(middle)),
                    size(px(4.), (y - middle).abs()),
                );
                let color = if active { t.accent } else { t.ink };
                window.paint_quad(fill(changed, color).corner_radii(px(2.)));
                knob(origin + point(px(2.), y), t, window);
            },
        );
        let caption = |text: String| {
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(t.muted)
                .child(text)
        };
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .child(caption(if gain == 0. {
                "0".into()
            } else {
                format!("{gain:+}")
            }))
            .child(
                div()
                    .w_full()
                    .h(px(136.))
                    .my(px(4.))
                    .cursor_pointer()
                    // A hover style makes gpui repaint when the pointer enters or leaves.
                    .hover(|d| d)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |a, e: &MouseDownEvent, _, cx| {
                            a.start_slider(Slider::Band(band), e.position, cx);
                        }),
                    )
                    .child(slider.size_full()),
            )
            .child(caption(label(FREQUENCIES[band])))
    }

    // Slides out from behind the mini player.
    pub(super) fn equalizer_panel(
        &self,
        t: Theme,
        s: &Strings,
        cx: &Context<Login>,
    ) -> Option<Div> {
        if self.equalizer.value == 0. {
            return None;
        }
        let flat = self.prefs.equalizer.iter().all(|gain| *gain == 0.);
        #[cfg(windows)]
        let p = &self.player;
        #[cfg(windows)]
        let stream = matches!(p.phase, Phase::Playing | Phase::Paused) && !p.plays_file();
        #[cfg(not(windows))]
        let stream = false;
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(32.))
            .mb(px(10.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.label(s.equalizer)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .when(stream, |d| d.child(t.label(s.equalizer_stream))),
            )
            .child(
                t.button(s.equalizer_reset)
                    .id("equalizer-reset")
                    .when(flat, |d| d.opacity(0.38))
                    .when(!flat, |d| {
                        d.on_click(cx.listener(|a, _, _, cx| {
                            a.desktop.prefs.equalizer = Default::default();
                            a.equalizer_changed(cx);
                        }))
                    }),
            );
        let panel = div()
            .id("equalizer-panel")
            .occlude()
            // The panel hides the window below from the pointer, so it follows the drag itself.
            .on_mouse_move(cx.listener(|a, e: &MouseMoveEvent, _, cx| a.pointer_moved(e, cx)))
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(HEIGHT))
            .p(px(16.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.edge)
            .bg(rgb(if t.dark { 0x303030 } else { 0xfafafa }))
            .child(header)
            .child(
                div()
                    .flex()
                    .children((0..BANDS).map(|band| self.band(band, t, cx))),
            );
        Some(
            div()
                .absolute()
                .bottom_0()
                .right(px(GAP))
                .w(px((t.width - 2. * GAP).min(520.)))
                .h(px((HEIGHT + GAP) * self.equalizer.value))
                .overflow_hidden()
                .child(panel),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_positions_snap_to_half_decibels() {
        assert_eq!(decibels(0.), -12.);
        assert_eq!(decibels(1.), 12.);
        assert_eq!(decibels(0.505), 0.);
        assert_eq!(decibels(0.7), 5.);
        assert_eq!((label(32.), label(16000.)), ("32".into(), "16k".into()));
    }

    #[test]
    fn equalizer_is_kept_in_the_settings_and_survives_reset() {
        let mut d = Desktop::default();
        d.prefs.equalizer[2] = -4.5;
        let saved = serde_json::to_string(&d.prefs).unwrap();
        d.prefs = serde_json::from_str(&saved).unwrap();
        d.reset();
        assert_eq!(d.prefs.equalizer[2], -4.5);
        d.prefs = serde_json::from_str(r#"{"volume":0.5}"#).unwrap();
        assert_eq!(d.prefs.equalizer, [0.; BANDS]);
    }
}
