use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const AXIS_SLOP: f32 = 7.0;
const SLIDE: Duration = Duration::from_millis(190);
const CARD_GAP: f32 = 12.0;

/// Geometry shared by painting, direct dragging and picking the release snap.
#[derive(Clone, Copy)]
pub(super) struct Rail {
    pub(super) width: f32,
    pub(super) card: f32,
}

impl Rail {
    pub(super) fn new(width: f32, preferred_card: f32) -> Self {
        let slack = 36.0_f32.min(width * 0.2);
        let card = preferred_card.min((width - slack).max(0.0));
        Self {
            width: width.min(card + 60.0),
            card,
        }
    }

    fn inset(self) -> f32 {
        (self.width - self.card) * 0.5
    }

    fn travel(self, position: f32) -> f32 {
        // Page zero starts flush with the heading. Later cards snap centered.
        position * (self.card + CARD_GAP) - self.inset() * position.clamp(0.0, 1.0)
    }

    fn drag(self, from: f32, dx: f32, anchor: usize, count: usize) -> f32 {
        let pitch = self.card + CARD_GAP;
        let first_pitch = pitch - self.inset();
        let min = anchor.saturating_sub(1) as f32;
        let max = anchor.saturating_add(1).min(count.saturating_sub(1)) as f32;
        let travel = (self.travel(from) - dx).clamp(self.travel(min), self.travel(max));
        if travel <= first_pitch {
            travel / first_pitch
        } else {
            1.0 + (travel - first_pitch) / pitch
        }
    }

    pub(super) fn cards(self, position: f32, count: usize) -> impl Iterator<Item = (usize, f32)> {
        let pitch = self.card + CARD_GAP;
        let travel = self.travel(position);
        let first = (position.floor() as usize).saturating_sub(1);
        let end = (position.ceil() as usize).saturating_add(2).min(count);
        (first..end).filter_map(move |index| {
            let x = index as f32 * pitch - travel;
            (x < self.width && x + self.card > 0.0).then_some((index, x))
        })
    }

    fn winner(self, position: f32, count: usize, anchor: usize) -> usize {
        let mut best = (anchor, 0.0_f32);
        for (index, x) in self.cards(position, count) {
            let visible = (x + self.card).min(self.width) - x.max(0.0);
            // An exact half-way release stays on the committed page when
            // possible. Subpixel raster rounding must not break the tie.
            if visible > best.1 + 0.001 || ((visible - best.1).abs() <= 0.001 && index == anchor) {
                best = (index, visible);
            }
        }
        best.0
    }
}

#[derive(Clone, Copy)]
enum Gesture {
    Pending(f32, f32),
    Horizontal { origin: f32, dx: f32 },
    Vertical,
}

pub(super) enum Pan {
    Outside,
    Vertical(f32),
    Consume,
}

#[derive(Clone, Copy)]
struct Slide {
    from: f32,
    at: Instant,
}

impl Slide {
    fn position(self, page: usize, now: Instant) -> f32 {
        let t =
            (now.saturating_duration_since(self.at).as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
        let t = 1.0 - (1.0 - t).powi(3);
        self.from + (page as f32 - self.from) * t
    }
}

pub(super) struct Frame {
    pub(super) page: usize,
    /// Direct drag or settling in page units; None means fully snapped.
    pub(super) position: Option<f32>,
}

#[derive(Default)]
pub(super) struct Carousel {
    pub(super) bounds: Cell<Option<(f32, f32, f32, f32)>>,
    rail: Cell<Option<Rail>>,
    page: Cell<usize>,
    count: Cell<usize>,
    slide: Cell<Option<Slide>>,
    gesture: Cell<Option<Gesture>>,
}

impl Carousel {
    pub(super) fn place(&self, bounds: (f32, f32, f32, f32), rail: Rail) {
        self.rail.set(Some(rail));
        self.bounds.set(Some(bounds));
    }

    pub(super) fn begin(&self, (x, y): (f32, f32)) -> bool {
        let inside = self
            .bounds
            .get()
            .is_some_and(|(bx, by, w, h)| x >= bx && x < bx + w && y >= by && y < by + h);
        self.gesture
            .set(inside.then_some(Gesture::Pending(0.0, 0.0)));
        inside
    }

    pub(super) fn cancel(&self) -> bool {
        matches!(self.gesture.take(), Some(Gesture::Horizontal { .. }))
    }

    pub(super) fn pan(&self, dx: f32, dy: f32, now: Instant) -> Pan {
        if self.bounds.get().is_none() {
            self.cancel();
            return Pan::Outside;
        }
        let (origin, dx) = match self.gesture.get() {
            None => return Pan::Outside,
            Some(Gesture::Vertical) => return Pan::Vertical(dy),
            Some(Gesture::Horizontal { origin, dx: prior }) => (origin, prior + dx),
            Some(Gesture::Pending(x, y)) => {
                let (x, y) = (x + dx, y + dy);
                if x.abs().max(y.abs()) < AXIS_SLOP {
                    self.gesture.set(Some(Gesture::Pending(x, y)));
                    return Pan::Consume;
                }
                if y.abs() >= x.abs() {
                    self.gesture.set(Some(Gesture::Vertical));
                    return Pan::Vertical(y);
                }
                let page = self.page.get();
                let position = self
                    .slide
                    .take()
                    .map_or(page as f32, |s| s.position(page, now));
                (position, x)
            }
        };
        self.gesture.set(Some(Gesture::Horizontal { origin, dx }));
        Pan::Consume
    }

    pub(super) fn finish(&self, dx: f32, dy: f32, now: Instant, animate: bool) -> bool {
        // Include actual finger motion between the final move event and lift.
        if self.gesture.get().is_some() {
            self.pan(dx, dy, now);
        }
        let Some(Gesture::Horizontal { origin, dx }) = self.gesture.take() else {
            return false;
        };
        let Some(rail) = self.rail.get() else {
            return false;
        };
        let anchor = self.page.get();
        let count = self.count.get();
        let from = rail.drag(origin, dx, anchor, count);
        let page = rail.winner(from, count, anchor);
        self.page.set(page);
        self.slide.set(
            (animate && (from - page as f32).abs() > f32::EPSILON)
                .then_some(Slide { from, at: now }),
        );
        true
    }

    pub(super) fn frame(&self, count: usize, now: Instant, animate: bool) -> Frame {
        let previous_count = self.count.replace(count);
        if count < 2 || previous_count != count {
            self.page.set(0);
            self.slide.set(None);
            self.cancel();
            return Frame {
                page: 0,
                position: None,
            };
        }
        let page = self.page.get();
        let slide = self
            .slide
            .get()
            .filter(|s| animate && now.saturating_duration_since(s.at) < SLIDE);
        self.slide.set(slide);
        let position = match (self.gesture.get(), self.rail.get()) {
            (Some(Gesture::Horizontal { origin, dx }), Some(rail)) => {
                Some(rail.drag(origin, dx, page, count))
            }
            _ => slide.map(|s| s.position(page, now)),
        };
        Frame { page, position }
    }

    pub(super) fn animating(&self, now: Instant) -> bool {
        self.bounds.get().is_some()
            && self
                .slide
                .get()
                .is_some_and(|s| now.saturating_duration_since(s.at) < SLIDE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carousel(rail: Rail, count: usize) -> Carousel {
        let carousel = Carousel::default();
        carousel.frame(count, Instant::now(), false);
        carousel.place((10.0, 40.0, rail.width, 210.0), rail);
        carousel
    }

    #[test]
    fn peeks_at_first_middle_and_last_snap_across_widths() {
        for width in [288.0_f32, 328.0, 380.0, 440.0, 768.0] {
            let rail = Rail::new(width, ((width + 34.0) * 0.85).min(348.0));
            for (position, expected) in [
                (0.0, vec![0, 1]),
                (1.0, vec![0, 1, 2]),
                (2.0, vec![1, 2, 3]),
                (3.0, vec![2, 3]),
            ] {
                let cards = rail.cards(position, 4).collect::<Vec<_>>();
                assert_eq!(cards.iter().map(|p| p.0).collect::<Vec<_>>(), expected);
                let active = cards.iter().find(|p| p.0 == position as usize).unwrap().1;
                assert!(active >= 0.0 && active + rail.card <= rail.width);
                if position == 0.0 {
                    assert_eq!(active, 0.0);
                }
                for (_, x) in cards.iter().filter(|p| p.0 != position as usize) {
                    let visible = (x + rail.card).min(rail.width) - x.max(0.0);
                    assert!(visible >= 5.99 && visible <= 48.0, "{width}: {visible}");
                }
            }
        }
    }

    #[test]
    fn directly_tracks_finger_then_settles_to_largest_visible_card() {
        let now = Instant::now();
        let rail = Rail::new(380.0, 348.0);
        let c = carousel(rail, 2);
        c.begin((30.0, 60.0));
        c.pan(-110.0, 0.0, now);
        let drag = c.frame(2, now, true);
        assert_eq!(drag.page, 0);
        assert!((rail.travel(drag.position.unwrap()) - 110.0).abs() < 0.01);
        assert!(c.finish(0.0, 0.0, now, true));
        assert_eq!(c.frame(2, now, true).page, 0);
        assert_eq!(c.frame(2, now + SLIDE, true).position, None);

        c.begin((30.0, 60.0));
        c.pan(-110.0, 0.0, now + SLIDE);
        assert!(c.finish(-105.0, 0.0, now + SLIDE, true));
        let settling = c.frame(2, now + SLIDE, true);
        assert_eq!(settling.page, 1);
        assert!((rail.travel(settling.position.unwrap()) - 215.0).abs() < 0.01);
        assert_eq!(c.frame(2, now + SLIDE * 2, true).position, None);
    }

    #[test]
    fn equal_widths_keep_committed_card_without_flick_override() {
        let now = Instant::now();
        let rail = Rail::new(380.0, 348.0);
        let c = carousel(rail, 2);
        // Equal visible widths once rail edges clip both neighbors.
        let equality = (rail.card + CARD_GAP - rail.width + rail.card) / 2.0;
        c.begin((30.0, 60.0));
        c.pan(-equality, 0.0, now);
        c.finish(0.0, 0.0, now, false);
        assert_eq!(c.frame(2, now, false).page, 0);
        c.begin((30.0, 60.0));
        c.pan(-(equality + 2.0), 0.0, now);
        c.finish(0.0, 0.0, now, false);
        let frame = c.frame(2, now, false);
        assert_eq!(frame.page, 1);
        assert_eq!(frame.position, None);
    }

    #[test]
    fn vertical_drag_preserves_buffered_motion_and_never_turns() {
        let now = Instant::now();
        let c = carousel(Rail::new(380.0, 348.0), 2);
        assert!(c.begin((50.0, 50.0)));
        assert!(matches!(c.pan(-1.0, 2.0, now), Pan::Consume));
        assert!(matches!(c.pan(0.0, 6.0, now), Pan::Vertical(y) if y == 8.0));
        assert!(matches!(c.pan(-250.0, 3.0, now), Pan::Vertical(y) if y == 3.0));
        assert!(!c.finish(0.0, 0.0, now, true));
        assert_eq!(c.frame(2, now, true).page, 0);
    }

    #[test]
    fn cancel_and_revoke_snap_back_without_selecting_a_neighbor() {
        let now = Instant::now();
        let c = carousel(Rail::new(380.0, 348.0), 2);
        c.begin((50.0, 50.0));
        c.pan(-245.0, 0.0, now);
        assert!(c.cancel());
        assert_eq!(c.frame(2, now, true).position, None);
        assert_eq!(c.frame(2, now, true).page, 0);

        c.begin((50.0, 50.0));
        c.pan(-245.0, 0.0, now);
        c.bounds.set(None);
        assert!(!c.finish(-10.0, 0.0, now, true));
        assert_eq!(c.frame(2, now, true).page, 0);
        assert!(!c.animating(now));
    }

    #[test]
    fn interruption_continues_from_painted_position_and_cannot_skip() {
        let now = Instant::now();
        let rail = Rail::new(380.0, 348.0);
        let c = carousel(rail, 4);
        c.begin((50.0, 50.0));
        c.pan(-230.0, 0.0, now);
        c.finish(0.0, 0.0, now, true);
        let middle = now + SLIDE / 4;
        let previous = c.frame(4, middle, true).position.unwrap();
        c.begin((50.0, 50.0));
        c.pan(10.0, 0.0, middle);
        let current = c.frame(4, middle, true).position.unwrap();
        assert!((rail.travel(previous) - rail.travel(current) - 10.0).abs() < 0.01);
        c.pan(-900.0, 0.0, middle);
        c.finish(0.0, 0.0, middle, false);
        assert_eq!(c.frame(4, middle, false).page, 2);
        assert_eq!(c.frame(1, middle, false).page, 0);
    }
}
