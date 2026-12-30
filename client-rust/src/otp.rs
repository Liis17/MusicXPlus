use crate::{Login, State, desktop::Transition};
use gpui::{Context, Div, Rgba, div, prelude::*, px, rgb, rgba};
use std::time::Instant;

const CELL: f32 = 44.;
const GAP: f32 = 8.;

#[derive(Default)]
pub struct Code {
    digits: [Option<char>; 6],
    cursor: usize,
    // What the last frame showed. Nothing moves until the first one.
    shown: Option<[Option<char>; 6]>,
    outline: Transition,
    caret: Transition,
    entries: [Transition; 6],
}

impl Code {
    // Keeps the animation state so the caret travels back to the first cell.
    pub fn clear(&mut self) {
        self.digits = Default::default();
        self.cursor = 0;
    }

    pub fn animate(&mut self, now: Instant, animated: bool) -> bool {
        let active = self.active();
        let moves = animated && self.shown.is_some();
        let left = active as f32 * (CELL + GAP);
        // The caret is centered in an empty cell and follows an entered digit.
        let caret = left
            + if self.digits[active].is_some() {
                32.
            } else {
                21.
            };
        for (motion, target) in [(&mut self.outline, left), (&mut self.caret, caret)] {
            if motion.target != target {
                motion.begin(motion.value, target, moves);
            }
        }
        let shown = self.shown.replace(self.digits).unwrap_or_default();
        let mut moving = self.outline.advance(now, 0.16);
        moving |= self.caret.advance(now, 0.16);
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if self.digits[index].is_some() && self.digits[index] != shown[index] {
                entry.begin(0., 1., animated);
            }
            moving |= entry.advance(now, 0.14);
        }
        moving
    }

    pub fn complete(&self) -> bool {
        self.digits.iter().all(Option::is_some)
    }

    pub fn value(&self) -> Option<String> {
        self.digits.iter().copied().collect()
    }

    fn active(&self) -> usize {
        self.cursor.min(self.digits.len() - 1)
    }

    pub fn edit(&mut self, key: &str, typed: Option<&str>) -> bool {
        let active = self.active();
        match key {
            "left" => self.cursor = active.saturating_sub(1),
            "right" => self.cursor = (active + 1).min(self.digits.len() - 1),
            "backspace" | "delete" => {
                self.cursor = if key == "backspace" && self.digits[active].is_none() {
                    active.saturating_sub(1)
                } else {
                    active
                };
                self.digits[self.cursor] = None;
            }
            _ => {
                let Some(digit) = typed
                    .and_then(|s| s.chars().next())
                    .filter(char::is_ascii_digit)
                else {
                    return false;
                };
                // At the end, ignore extra digits until a cell is explicitly selected.
                let Some(slot) = self.digits.get_mut(self.cursor) else {
                    return false;
                };
                *slot = Some(digit);
                self.cursor += 1;
                if self.cursor == self.digits.len()
                    && let Some(empty) = self.digits.iter().position(Option::is_none)
                {
                    self.cursor = empty;
                }
            }
        }
        true
    }

    pub fn fields(
        &self,
        focused: bool,
        submitting: bool,
        error: bool,
        dark: bool,
        accent: Rgba,
        cx: &mut Context<Login>,
    ) -> Div {
        let outline = rgba(if dark { 0xffffff55 } else { 0x00000047 });
        let highlight = if error {
            rgb(if dark { 0xff99a4 } else { 0xc42b1c })
        } else {
            accent
        };
        let cells =
            self.digits
                .iter()
                .zip(&self.entries)
                .enumerate()
                .map(|(index, (digit, entry))| {
                    let active = focused && !submitting && index == self.active();
                    div()
                        .id(("otp", index))
                        .w(px(CELL))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(outline)
                        .bg(rgba(if dark { 0xffffff12 } else { 0xffffffdf }))
                        .text_size(px(24.))
                        .line_height(px(32.))
                        .when_some(*digit, |cell, digit| {
                            cell.child(
                                div()
                                    .relative()
                                    .top(px(8. * (1. - entry.value)))
                                    .opacity(entry.value)
                                    .child(digit.to_string()),
                            )
                        })
                        .when(!submitting, |cell| {
                            cell.cursor_text()
                                .when(!active, |cell| cell.hover(move |s| s.border_color(accent)))
                                .on_click(cx.listener(move |login, _, window, cx| {
                                    if let State::Otp {
                                        code,
                                        submitting: false,
                                        ..
                                    } = &mut login.state
                                    {
                                        code.cursor = index;
                                        window.focus(&login.focus, cx);
                                        cx.notify();
                                    }
                                }))
                        })
                });
        div()
            .relative()
            .mt(px(20.))
            .flex()
            .gap(px(GAP))
            .h(px(56.))
            .when(submitting, |row| row.opacity(0.6))
            .children(cells)
            // One outline and caret for the whole row, so they can move between cells.
            .when(focused && !submitting, |row| {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(self.outline.value))
                        .w(px(CELL))
                        .h_full()
                        .rounded(px(6.))
                        .border_2()
                        .border_color(highlight)
                        .bg(highlight.opacity(0.10)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(15.))
                        .left(px(self.caret.value))
                        .h(px(26.))
                        .w(px(2.))
                        .rounded_full()
                        .bg(highlight),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_next_cell_and_stops_after_six_digits() {
        let mut code = Code::default();
        assert!(!code.edit("a", Some("a")));
        for (index, key) in ["0", "1", "2", "3", "4", "5"].into_iter().enumerate() {
            assert_eq!(code.active(), index);
            assert!(code.value().is_none());
            code.edit(key, Some(key));
        }
        assert_eq!(code.active(), 5);
        assert!(!code.edit("6", Some("6")));
        assert_eq!(code.value().as_deref(), Some("012345"));
        code.edit("backspace", None);
        assert_eq!(code.active(), 5);
        assert!(!code.complete());
        code.edit("backspace", None);
        assert_eq!(code.active(), 4);
    }

    #[test]
    fn selected_digit_can_be_corrected_without_moving_other_digits() {
        let mut code = Code::default();
        for _ in 0..6 {
            code.edit("1", Some("1"));
        }
        code.cursor = 2;
        code.edit("9", Some("9"));
        assert_eq!(code.value().as_deref(), Some("119111"));
        code.edit("left", None);
        code.edit("delete", None);
        assert_eq!(code.active(), 2);
        assert!(code.value().is_none());
        code.edit("right", None);
        code.edit("8", Some("8"));
        assert!(!code.complete());
        code.cursor = 2;
        code.edit("7", Some("7"));
        assert_eq!(code.value().as_deref(), Some("117811"));
    }

    #[test]
    fn caret_and_digits_animate_from_what_is_on_screen() {
        use std::time::Duration;
        let mut code = Code::default();
        let start = Instant::now();
        assert!(!code.animate(start, true));
        assert_eq!((code.outline.value, code.caret.value), (0., 21.));

        code.edit("1", Some("1"));
        assert!(code.animate(Instant::now(), true));
        assert!(code.entries[0].value < 1.);
        // A second digit typed midway must not send the outline back to a cell edge.
        assert!(code.animate(Instant::now() + Duration::from_millis(60), true));
        let midway = code.outline.value;
        assert!(midway > 0. && midway < 52.);
        code.edit("2", Some("2"));
        assert!(code.animate(Instant::now(), true));
        assert!(code.outline.value >= midway && code.outline.value < 104.);
        assert!(!code.animate(Instant::now() + Duration::from_secs(1), true));
        assert_eq!((code.outline.value, code.caret.value), (104., 125.));
        assert_eq!(code.entries[1].value, 1.);

        code.clear();
        assert!(code.animate(Instant::now(), true));
        assert!(code.outline.value > 0.);
    }

    #[test]
    fn disabled_animations_move_the_caret_immediately() {
        let mut code = Code::default();
        code.animate(Instant::now(), false);
        code.edit("1", Some("1"));
        assert!(!code.animate(Instant::now(), false));
        assert_eq!((code.outline.value, code.caret.value), (52., 73.));
        assert_eq!(code.entries[0].value, 1.);
    }
}
