use crate::{Login, State};
use gpui::{Context, Div, Rgba, div, prelude::*, px, rgb, rgba};

#[derive(Default)]
pub struct Code {
    digits: [Option<char>; 6],
    cursor: usize,
}

impl Code {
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
        div()
            .mt(px(20.))
            .flex()
            .w_full()
            .justify_center()
            .gap(px(8.))
            .h(px(56.))
            .when(submitting, |row| row.opacity(0.6))
            .children(
                self.digits
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(index, digit)| {
                        let active = focused && !submitting && index == self.active();
                        div()
                            .id(("otp", index))
                            .relative()
                            .w(px(44.))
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
                            .when_some(digit, |cell, digit| cell.child(digit.to_string()))
                            .when(active, |cell| {
                                cell.border_2()
                                    .border_color(highlight)
                                    .bg(highlight.opacity(0.10))
                                    .child(
                                        div()
                                            .absolute()
                                            .h(px(26.))
                                            .w(px(2.))
                                            .rounded_full()
                                            .bg(highlight)
                                            .when(digit.is_some(), |caret| caret.right(px(8.))),
                                    )
                            })
                            .when(!submitting, |cell| {
                                cell.cursor_text()
                                    .when(!active, |cell| {
                                        cell.hover(move |s| s.border_color(accent))
                                    })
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
                    }),
            )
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
}
