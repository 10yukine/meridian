use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const RETURN_TIME: Duration = Duration::from_millis(160);
const DISMISS_TIME: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Frame {
    pub(super) x: f32,
    pub(super) top: f32,
    pub(super) width: f32,
    pub(super) grip_height: f32,
    pub(super) travel: f32,
}

impl Frame {
    fn contains(self, (x, y): (f32, f32)) -> bool {
        (self.x..self.x + self.width).contains(&x)
            && (self.top..self.top + self.grip_height).contains(&y)
    }
}

#[derive(Default)]
enum Gesture {
    #[default]
    Rest,
    Dragging {
        generation: u64,
        vertical: Option<bool>,
        displacement: f32,
        back_pending: bool,
    },
    Settling {
        generation: u64,
        since: Instant,
        from: f32,
        to: f32,
        dismiss: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Unchanged,
    Restored,
    Dismissed,
}

/// The Android pointer dispatcher owns the touch. This state only owns motion that
/// starts in the measured grip; it cannot emit clicks, writes, or background scrolls.
#[derive(Default)]
pub(super) struct Grip {
    frame: Cell<Option<Frame>>,
    generation: Cell<u64>,
    gesture: Gesture,
}

impl Grip {
    pub(super) fn layout(&self, frame: Option<Frame>) {
        if self.frame.replace(frame) != frame {
            self.generation.set(self.generation.get().wrapping_add(1));
        }
    }

    pub(super) fn locked(&self) -> bool {
        !matches!(self.gesture, Gesture::Rest)
    }

    pub(super) fn start(&mut self, at: (f32, f32)) {
        if matches!(self.gesture, Gesture::Rest)
            && self.frame.get().is_some_and(|frame| frame.contains(at))
        {
            self.gesture = Gesture::Dragging {
                generation: self.generation.get(),
                vertical: None,
                displacement: 0.0,
                back_pending: false,
            };
        }
    }

    pub(super) fn track(&mut self, dx: f32, dy: f32) {
        let Gesture::Dragging {
            generation,
            vertical,
            displacement,
            back_pending,
        } = &mut self.gesture
        else {
            return;
        };
        if *back_pending || *generation != self.generation.get() || dx == 0.0 && dy == 0.0 {
            return;
        }
        // The same vertical-major lock as Meridian's other sheet grips. Preserve
        // the signed delta, so reversing past the start doesn't leave motion debt.
        if *vertical.get_or_insert(dy.abs() > dx.abs()) {
            *displacement += dy;
        }
    }

    pub(super) fn position(&self, now: Instant) -> f32 {
        let Some(frame) = self.frame.get() else {
            return 0.0;
        };
        let generation = self.generation.get();
        match self.gesture {
            Gesture::Dragging {
                generation: g,
                displacement,
                ..
            } if g == generation => displacement.clamp(0.0, frame.travel),
            Gesture::Settling {
                generation: g,
                since,
                from,
                to,
                dismiss,
            } if g == generation => {
                let t = (now.saturating_duration_since(since).as_secs_f32()
                    / settle_time(dismiss).as_secs_f32())
                .clamp(0.0, 1.0);
                let ease = if dismiss {
                    t * t * (3.0 - 2.0 * t)
                } else {
                    1.0 - (1.0 - t).powi(3)
                };
                from + (to - from) * ease
            }
            _ => 0.0,
        }
    }

    /// Hardware Back may arrive while a finger is down. Honor it after the
    /// native capture finishes, so the same touch cannot scroll behind the sheet.
    pub(super) fn defer_back(&mut self) -> bool {
        let Gesture::Dragging { back_pending, .. } = &mut self.gesture else {
            return false;
        };
        *back_pending = true;
        true
    }

    /// Returns true only when we can dismiss now, after the tracked touch ends.
    pub(super) fn finish(
        &mut self,
        released: bool,
        animate: bool,
        threshold: f32,
        now: Instant,
    ) -> bool {
        let Gesture::Dragging {
            generation,
            displacement,
            back_pending,
            ..
        } = self.gesture
        else {
            return false;
        };
        let from = self.position(now);
        self.gesture = Gesture::Rest;
        if back_pending {
            return true;
        }
        if !released || generation != self.generation.get() || from <= 0.0 {
            return false;
        }
        let Some(frame) = self.frame.get() else {
            return false;
        };
        let dismiss = displacement >= threshold;
        let to = if dismiss { frame.travel } else { 0.0 };
        if !animate || from == to {
            return dismiss;
        }
        self.gesture = Gesture::Settling {
            generation,
            since: now,
            from,
            to,
            dismiss,
        };
        false
    }

    pub(super) fn settling(&self) -> bool {
        matches!(self.gesture, Gesture::Settling { .. })
    }

    pub(super) fn poll(&mut self, now: Instant, animate: bool) -> Outcome {
        let Gesture::Settling {
            generation,
            since,
            dismiss,
            ..
        } = self.gesture
        else {
            return Outcome::Unchanged;
        };
        let still_same = generation == self.generation.get();
        if animate && still_same && now.saturating_duration_since(since) < settle_time(dismiss) {
            return Outcome::Unchanged;
        }
        self.gesture = Gesture::Rest;
        if dismiss && still_same {
            Outcome::Dismissed
        } else {
            Outcome::Restored
        }
    }
}

fn settle_time(dismiss: bool) -> Duration {
    if dismiss { DISMISS_TIME } else { RETURN_TIME }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame {
        x: 10.0,
        top: 638.0,
        width: 400.0,
        grip_height: 24.0,
        travel: 286.0,
    };
    const HANDLE: (f32, f32) = (208.0, 648.0);
    const THRESHOLD: f32 = 48.0;

    fn active() -> Grip {
        let grip = Grip::default();
        grip.layout(Some(FRAME));
        grip
    }

    #[test]
    fn short_and_threshold_moves_resolve_only_on_release_even_without_animation() {
        let now = Instant::now();
        for (amount, closes) in [(47.9, false), (48.0, true), (52.0, true), (360.0, true)] {
            let mut grip = active();
            grip.start(HANDLE);
            grip.track(0.0, amount);
            assert!(grip.locked());
            assert_eq!(grip.position(now), amount.min(FRAME.travel));
            assert_eq!(grip.poll(now, false), Outcome::Unchanged);
            assert_eq!(grip.finish(true, false, THRESHOLD, now), closes);
            assert!(!grip.locked());
            assert_eq!(grip.position(now), 0.0);
        }
    }

    #[test]
    fn motion_follows_net_drag_and_axis_is_frozen() {
        let now = Instant::now();
        let mut grip = active();
        grip.start(HANDLE);
        grip.track(0.0, 63.0);
        assert_eq!(grip.position(now), 63.0);
        grip.track(0.0, -80.0);
        assert_eq!(grip.position(now), 0.0);
        grip.track(20.0, 27.0);
        assert_eq!(grip.position(now), 10.0);
        assert!(!grip.finish(true, false, THRESHOLD, now));
        grip.start(HANDLE);
        grip.track(22.0, 10.0);
        grip.track(0.0, 100.0);
        assert_eq!(grip.position(now), 0.0);
        assert!(!grip.finish(true, true, THRESHOLD, now));
    }

    #[test]
    fn only_the_top_of_the_measured_panel_can_arm() {
        let now = Instant::now();
        let mut grip = active();
        for at in [
            (9.9, 648.0),
            (410.0, 648.0),
            (208.0, 637.9),
            (208.0, 662.0),
            (208.0, 718.0),
        ] {
            grip.start(at);
            grip.track(0.0, 100.0);
            assert!(!grip.locked() && !grip.finish(true, true, THRESHOLD, now));
        }
        grip.layout(None); // Still entering, or a layout in which no grip is available.
        grip.start(HANDLE);
        assert!(!grip.locked());
        grip.layout(Some(Frame {
            grip_height: 23.0,
            ..FRAME
        }));
        grip.start((208.0, 661.0)); // Compact first row.
        assert!(!grip.locked());
    }

    #[test]
    fn cancellation_or_geometry_change_cannot_commit_a_swipe() {
        let now = Instant::now();
        let mut grip = active();
        grip.start(HANDLE);
        grip.track(0.0, 130.0);
        assert!(!grip.finish(false, true, THRESHOLD, now));
        assert_eq!(grip.position(now), 0.0);
        grip.start(HANDLE);
        grip.track(0.0, 130.0);
        grip.layout(Some(Frame {
            top: 500.0,
            ..FRAME
        }));
        grip.layout(Some(FRAME)); // A return to the original shape doesn't revive the touch.
        grip.track(0.0, 50.0);
        assert!(!grip.finish(true, true, THRESHOLD, now));
        assert!(!grip.locked());
    }

    #[test]
    fn hardware_back_waits_for_the_current_touch_to_end() {
        let now = Instant::now();
        for released in [false, true] {
            let mut grip = active();
            assert!(!grip.defer_back());
            grip.start(HANDLE);
            grip.track(0.0, 19.0);
            assert!(grip.defer_back() && grip.locked());
            grip.track(0.0, 200.0);
            assert_eq!(grip.position(now), 19.0);
            assert!(grip.finish(released, true, THRESHOLD, now));
            assert!(!grip.locked());
        }
    }

    #[test]
    fn release_interpolates_from_finger_without_exposing_input_before_settle() {
        let now = Instant::now();
        for (delta, dismiss) in [(24.0, false), (64.0, true)] {
            let mut grip = active();
            grip.start(HANDLE);
            grip.track(0.0, delta);
            assert!(!grip.finish(true, true, THRESHOLD, now));
            assert!(grip.settling() && grip.locked());
            assert_eq!(grip.position(now), delta);
            let middle = now + settle_time(dismiss) / 2;
            let offset = grip.position(middle);
            if dismiss {
                assert!(offset > delta && offset < FRAME.travel);
            } else {
                assert!(offset > 0.0 && offset < delta);
            }
            assert_eq!(grip.poll(middle, true), Outcome::Unchanged);
            let done = now + settle_time(dismiss);
            assert_eq!(
                grip.position(done),
                if dismiss { FRAME.travel } else { 0.0 }
            );
            assert_eq!(
                grip.poll(done, true),
                if dismiss {
                    Outcome::Dismissed
                } else {
                    Outcome::Restored
                }
            );
            assert!(!grip.locked() && grip.position(done) == 0.0);
        }
    }

    #[test]
    fn geometry_change_while_settling_returns_to_the_new_rest_state() {
        let now = Instant::now();
        let mut grip = active();
        grip.start(HANDLE);
        grip.track(0.0, 64.0);
        assert!(!grip.finish(true, true, THRESHOLD, now));
        grip.layout(None);
        assert_eq!(grip.poll(now, true), Outcome::Restored);
        assert!(!grip.locked() && grip.position(now) == 0.0);
    }
}
