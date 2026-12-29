use gpui::{Pixels, ScrollDelta, UniformListScrollHandle, point, px};
use std::time::Instant;

#[derive(Default)]
pub struct Scroll {
    pub handle: UniformListScrollHandle,
    motion: Option<Motion>,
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

impl Scroll {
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
