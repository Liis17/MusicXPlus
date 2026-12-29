use gpui::{Bounds, HighlightStyle, StyledText, canvas, div, fill, point, prelude::*, size};
use std::time::Instant;

// Five rows of three pixels per glyph.
const RUNES: [u16; 16] = [
    0b010_000_101_101_111,
    0b100_100_111_000_010,
    0b111_001_001_001_001,
    0b010_010_000_010_010,
    0b101_000_010_000_101,
    0b100_100_101_101_101,
    0b001_001_111_001_001,
    0b010_000_111_000_010,
    0b000_001_010_100_000,
    0b111_100_100_000_001,
    0b101_101_101_101_101,
    0b010_101_000_101_010,
    0b111_001_111_100_111,
    0b001_000_111_000_100,
    0b100_100_111_001_001,
    0b010_101_000_010_010,
];

pub struct Scramble {
    start: Instant,
    seed: u64,
}

impl Scramble {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            seed: fastrand::u64(..),
        }
    }

    pub fn frame(&self) -> Option<Frame> {
        let ms = self.start.elapsed().as_millis();
        (ms < 400).then_some(Frame {
            ms: ms as u64,
            seed: self.seed,
        })
    }
}

#[derive(Clone, Copy)]
pub struct Frame {
    ms: u64,
    seed: u64,
}

impl Frame {
    fn glyphs(self, label: &str) -> Vec<(std::ops::Range<usize>, u16)> {
        let mut rng = fastrand::Rng::with_seed(self.seed ^ label.len() as u64);
        label
            .char_indices()
            .filter(|(_, c)| c.is_alphabetic())
            .filter_map(|(i, c)| {
                let reveal = rng.u64(110..=400);
                let tick = rng.u64(32..=72);
                let index =
                    (rng.u64(0..RUNES.len() as u64) + 7 * (self.ms / tick)) as usize % RUNES.len();
                (self.ms < reveal).then_some((i..i + c.len_utf8(), RUNES[index]))
            })
            .collect()
    }
}

pub fn label(text: &'static str, frame: Option<Frame>) -> gpui::AnyElement {
    let Some(frame) = frame else {
        return text.into_any_element();
    };
    let glyphs = frame.glyphs(text);
    // Shape the actual translation, replacing only the paint of unrevealed letters.
    let shaped = StyledText::new(text).with_highlights(glyphs.iter().map(|(range, _)| {
        (
            range.clone(),
            HighlightStyle {
                fade_out: Some(1.),
                ..Default::default()
            },
        )
    }));
    let layout = shaped.layout().clone();
    div()
        .child(shaped)
        .child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let color = window.text_style().color;
                    let line = layout.line_height();
                    let dy = line * 0.1;
                    for (range, mask) in glyphs {
                        let Some(origin) = layout.position_for_index(range.start) else {
                            continue;
                        };
                        let Some(end) = layout.position_for_index(range.end) else {
                            continue;
                        };
                        let width = if end.y == origin.y {
                            end.x - origin.x
                        } else {
                            line * 0.35
                        };
                        let dx = (width / 3.5).min(dy);
                        let start = origin + point((width - dx * 3.) / 2., line * 0.25);
                        for bit in 0..15 {
                            if mask & (1 << (14 - bit)) != 0 {
                                let pos =
                                    start + point(dx * (bit % 3) as f32, dy * (bit / 3) as f32);
                                window.paint_quad(fill(Bounds::new(pos, size(dx, dy)), color));
                            }
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_letters_change_and_reveal_at_different_times() {
        let text = "Вход ВКонтакте / Sign in with VK!";
        let at = |ms| Frame { ms, seed: 42 }.glyphs(text);
        let start = at(0);
        assert_eq!(
            start.len(),
            text.chars().filter(|c| c.is_alphabetic()).count()
        );
        assert!(
            start
                .iter()
                .all(|(r, _)| text[r.clone()].chars().all(char::is_alphabetic))
        );
        assert_ne!(start, at(90));
        let halfway = at(240);
        assert!(!halfway.is_empty() && halfway.len() < start.len());
        assert!(at(400).is_empty());
    }

    #[test]
    fn switching_again_restarts_the_deadline() {
        let mut transition = Scramble::new();
        transition.start -= std::time::Duration::from_millis(400);
        assert!(transition.frame().is_none());
        transition = Scramble::new();
        assert!(transition.frame().is_some());
    }
}
