use gpui::{
    App, Bounds, ClipboardItem, KeyDownEvent, Pixels, Rgba, ShapedLine, TextAlign, TextRun, canvas,
    fill, point, prelude::*, px, size,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

#[derive(Default)]
pub struct Search {
    pub text: String,
    pub active: bool,
    pub selecting: bool,
    // UTF-8 byte offsets, as used by GPUI's shaped text.
    anchor: usize,
    caret: usize,
    layout: Rc<RefCell<Option<Layout>>>,
}

struct Layout {
    line: ShapedLine,
    left: Pixels,
    offset: Pixels,
}

impl Search {
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn move_to(&mut self, index: usize, extend: bool) {
        self.caret = index;
        if !extend {
            self.anchor = index;
        }
    }

    pub fn select_all(&mut self) {
        self.active = true;
        self.anchor = 0;
        self.caret = self.text.len();
    }

    fn replace(&mut self, input: &str) {
        let selected = self.selection();
        let remaining = self.text.chars().count() - self.text[selected.clone()].chars().count();
        let insert: String = input
            .chars()
            .filter(|c| !c.is_control())
            .take(128 - remaining)
            .collect();
        let end = selected.start + insert.len();
        self.text.replace_range(selected, &insert);
        self.move_to(end, false);
    }

    fn adjacent(&self, right: bool) -> usize {
        if right {
            self.text.ceil_char_boundary(self.caret + 1)
        } else {
            self.text.floor_char_boundary(self.caret.saturating_sub(1))
        }
    }

    pub fn key(&mut self, event: &KeyDownEvent, cx: &mut App) {
        let k = &event.keystroke;
        let selection = self.selection();
        if k.modifiers.secondary(cx) {
            match k.key.as_str() {
                "a" => self.select_all(),
                "c" | "x" if !selection.is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.text[selection].to_owned(),
                    ));
                    if k.key == "x" {
                        self.replace("");
                    }
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        self.replace(&text);
                    }
                }
                _ => {}
            }
            return;
        }
        if k.modifiers.alt || k.modifiers.control {
            return;
        }
        let shift = k.modifiers.shift;
        match k.key.as_str() {
            "left" | "right" => {
                let right = k.key == "right";
                let index = if shift || selection.is_empty() {
                    self.adjacent(right)
                } else if right {
                    selection.end
                } else {
                    selection.start
                };
                self.move_to(index, shift);
            }
            "home" => self.move_to(0, shift),
            "end" => self.move_to(self.text.len(), shift),
            "backspace" | "delete" => {
                if selection.is_empty() {
                    self.anchor = self.adjacent(k.key == "delete");
                }
                self.replace("");
            }
            "enter" => self.active = false,
            "space" => self.replace(" "),
            _ => {
                if let Some(text) = k
                    .key_char
                    .as_deref()
                    .filter(|s| s.chars().any(|c| !c.is_control()))
                {
                    self.replace(text);
                }
            }
        }
    }

    pub fn pointer(&mut self, x: Pixels, extend: bool) {
        let index = self.layout.borrow().as_ref().map_or(0, |layout| {
            layout
                .line
                .closest_index_for_x(x - layout.left + layout.offset)
        });
        self.move_to(self.text.floor_char_boundary(index), extend);
    }

    pub fn editor(&self, accent: Rgba) -> impl IntoElement {
        let text = self.text.clone();
        let selection = self.selection();
        let caret = self.caret;
        let active = self.active;
        let layout = self.layout.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let style = window.text_style();
                let run = TextRun {
                    len: text.len(),
                    font: style.font(),
                    color: style.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .shape_line(text.into(), px(14.), &[run], None);
                let x = line.x_for_index(caret);
                let width = (bounds.size.width - px(2.)).max(px(0.));
                let mut last = layout.borrow_mut();
                let old = last.as_ref().map_or(px(0.), |l| l.offset);
                let offset = old
                    .min(x)
                    .max(x - width)
                    .min((line.width - width).max(px(0.)));
                let origin = bounds.origin - point(offset, px(0.));
                let focused = active && window.is_window_active();
                if focused && !selection.is_empty() {
                    let a = line.x_for_index(selection.start);
                    let b = line.x_for_index(selection.end);
                    window.paint_quad(fill(
                        Bounds::new(origin + point(a, px(0.)), size(b - a, bounds.size.height)),
                        accent.opacity(0.35),
                    ));
                }
                let _ = line.paint(
                    origin,
                    bounds.size.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                if focused {
                    window.paint_quad(fill(
                        Bounds::new(
                            origin + point(x, px(1.)),
                            size(px(2.), bounds.size.height - px(2.)),
                        ),
                        accent,
                    ));
                }
                *last = Some(Layout {
                    line,
                    left: bounds.left(),
                    offset,
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_unicode_and_replace_backwards_selection() {
        let mut field = Search::default();
        field.replace("Чай 🎧");
        field.move_to(field.adjacent(false), true);
        assert_eq!(&field.text[field.selection()], "🎧");
        field.replace("и кофе");
        assert_eq!(field.text, "Чай и кофе");
        field.move_to("Чай".len(), false);
        field.replace("ник");
        assert_eq!(field.text, "Чайник и кофе");
        field.select_all();
        field.replace("песня");
        assert_eq!(field.text, "песня");
        assert_eq!(field.adjacent(true), field.text.len());
    }
}
