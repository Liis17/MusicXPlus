use gpui::{
    Bounds, Pixels, Rgba, ScrollDelta, ScrollHandle, UniformListScrollHandle, canvas, div, fill,
    point, prelude::*, px, size,
};
use std::time::Instant;

#[derive(Default)]
pub struct Scroll {
    pub handle: UniformListScrollHandle,
    motion: Option<Motion>,
    grab: Option<Pixels>,
}

struct Motion {
    start: Pixels,
    target: Pixels,
    began: Instant,
}

impl Motion {
    fn position(&self, progress: f32) -> Pixels {
        self.target + (self.start - self.target) * (1. - progress).powi(3)
    }
}

struct Thumb {
    top: Pixels,
    height: Pixels,
    travel: Pixels,
    limit: Pixels,
}

impl Thumb {
    fn new(height: Pixels, limit: Pixels, offset: Pixels) -> Option<Self> {
        if limit <= px(0.) || height <= px(1.) {
            return None;
        }
        let min = px(32.).min(height * 0.5);
        let thumb = (height * (height / (height + limit))).max(min);
        let travel = height - thumb;
        let top = travel * (-offset / limit).clamp(0., 1.);
        Some(Self {
            top,
            height: thumb,
            travel,
            limit,
        })
    }

    fn for_list(handle: &ScrollHandle) -> Option<Self> {
        Self::new(
            handle.bounds().size.height,
            handle.max_offset().y,
            handle.offset().y,
        )
    }

    fn offset(&self, y: Pixels, grab: Pixels) -> Pixels {
        -self.limit * ((y - grab) / self.travel).clamp(0., 1.)
    }
}

impl Scroll {
    pub fn bar(&self, color: Rgba) -> gpui::Div {
        let handle = self.handle.0.borrow().base_handle.clone();
        div().w(px(14.)).h_full().flex_shrink_0().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    if let Some(thumb) = Thumb::for_list(&handle) {
                        let rect = Bounds::new(
                            bounds.origin + point(px(4.), thumb.top),
                            size(px(6.), thumb.height),
                        );
                        window.paint_quad(fill(rect, color.opacity(0.65)).corner_radii(px(3.)));
                    }
                },
            )
            .size_full(),
        )
    }

    pub fn begin_drag(&mut self, y: Pixels) {
        let handle = self.handle.0.borrow().base_handle.clone();
        let Some(thumb) = Thumb::for_list(&handle) else {
            return;
        };
        let relative = y - handle.bounds().top() - thumb.top;
        self.motion = None;
        if (px(0.)..=thumb.height).contains(&relative) {
            self.grab = Some(relative);
        } else {
            self.grab = Some(thumb.height * 0.5);
            self.drag(y);
        }
    }

    pub fn drag(&self, y: Pixels) -> bool {
        let Some(grab) = self.grab else {
            return false;
        };
        let state = self.handle.0.borrow();
        let handle = &state.base_handle;
        let Some(thumb) = Thumb::for_list(handle) else {
            return false;
        };
        handle.set_offset(point(px(0.), thumb.offset(y - handle.bounds().top(), grab)));
        true
    }

    pub fn end_drag(&mut self) {
        self.grab = None;
    }

    pub fn wheel(&mut self, delta: ScrollDelta) -> bool {
        // Precision touchpads already send animated pixel deltas.
        if delta.precise() {
            self.motion = None;
            return false;
        }
        let dy = delta.pixel_delta(px(20.)).y;
        let handle = self.handle.0.borrow().base_handle.clone();
        let limit = handle.max_offset().y;
        if dy == px(0.) || limit <= px(0.) {
            return false;
        }
        self.retarget(handle.offset().y, dy, limit);
        true
    }

    fn retarget(&mut self, start: Pixels, dy: Pixels, limit: Pixels) {
        let base = self
            .motion
            .as_ref()
            .filter(|m| (m.target > start) == (dy > px(0.)))
            .map_or(start, |m| m.target);
        let target = (base + dy).clamp(-limit, px(0.));
        self.motion = (start != target).then(|| Motion {
            start,
            target,
            began: Instant::now(),
        });
    }

    pub fn advance(&mut self) -> bool {
        let Some(motion) = &self.motion else {
            return false;
        };
        let t = (motion.began.elapsed().as_secs_f32() / 0.16).min(1.);
        let state = self.handle.0.borrow();
        let handle = &state.base_handle;
        handle.set_offset(point(
            px(0.),
            motion
                .position(t)
                .clamp(-handle.max_offset().y.max(px(0.)), px(0.)),
        ));
        if t == 1. {
            self.motion = None;
        }
        self.motion.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_tracks_the_grab_point_and_clamps_at_both_ends() {
        assert!(Thumb::new(px(500.), px(0.), px(0.)).is_none());
        for limit in [px(80.), px(100000.)] {
            let thumb = Thumb::new(px(500.), limit, -limit * 0.5).unwrap();
            let grab = px(10.);
            assert!(thumb.height >= px(32.));
            assert_eq!(thumb.offset(thumb.top + grab, grab), -limit * 0.5);
            assert_eq!(thumb.offset(px(-50.), grab), px(0.));
            assert_eq!(thumb.offset(px(550.), grab), -limit);
        }
    }

    #[test]
    fn wheel_accumulates_and_reverses_from_visible_offset() {
        let mut scroll = Scroll::default();
        scroll.retarget(px(0.), px(-60.), px(110.));
        let first = scroll.motion.as_ref().unwrap();
        assert_eq!(first.position(0.), px(0.));
        assert_eq!(first.position(1.), px(-60.));
        let middle = first.position(0.5);
        assert!(middle < px(0.) && middle > px(-60.));
        scroll.retarget(middle, px(-60.), px(110.));
        assert_eq!(scroll.motion.as_ref().unwrap().target, px(-110.));
        scroll.retarget(middle, px(20.), px(110.));
        assert_eq!(scroll.motion.as_ref().unwrap().target, middle + px(20.));
        assert!(!scroll.wheel(ScrollDelta::Pixels(point(px(0.), px(1.)))));
        assert!(scroll.motion.is_none());
    }
}
