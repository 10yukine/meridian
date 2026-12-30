//! Lifecycle for Android bottom sheets that retain their owner while they close.
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProfileSheet {
    Options,
    Share,
    Name,
    Mod,
    RemoveMod,
}

const ENTER: Duration = Duration::from_millis(260);
const EXIT: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug)]
pub(super) struct Frame<K> {
    pub(super) kind: K,
    pub(super) shown: f32,
    pub(super) scrim: f32,
    pub(super) opening: bool,
}

impl<K> Frame<K> {
    pub(super) fn actionable(&self) -> bool {
        self.opening && self.shown >= 1.0
    }

    pub(super) fn slide(&self, height: f32) -> f32 {
        (1.0 - self.shown) * height.max(0.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Transition<K> {
    kind: K,
    since: Instant,
    from: f32,
    dim_from: f32,
    opening: bool,
}

impl<K: Copy> Transition<K> {
    fn sample(self, now: Instant) -> Frame<K> {
        let duration = if self.opening { ENTER } else { EXIT };
        let t = (now.saturating_duration_since(self.since).as_secs_f32() / duration.as_secs_f32())
            .clamp(0.0, 1.0);
        let settle = |from: f32| {
            if self.opening {
                1.0 - (1.0 - from) * (1.0 - t).powi(3)
            } else {
                from * (1.0 - t.powi(2))
            }
        };
        Frame {
            kind: self.kind,
            shown: settle(self.from),
            scrim: settle(self.dim_from),
            opening: self.opening,
        }
    }
}

#[derive(Debug)]
pub(super) struct State<K: Copy>(Cell<Option<Transition<K>>>);

impl<K: Copy> Default for State<K> {
    fn default() -> Self {
        Self(Cell::new(None))
    }
}

impl<K: Copy + PartialEq> State<K> {
    pub(super) fn clear(&self) {
        self.0.set(None);
    }

    pub(super) fn animating(&self, now: Instant, animate: bool) -> bool {
        animate
            && self.0.get().is_some_and(|t| {
                let f = t.sample(now);
                if f.opening {
                    f.shown < 1.0
                } else {
                    f.shown > 0.0 || f.scrim > 0.0
                }
            })
    }

    pub(super) fn closing(&self, now: Instant, animate: bool) -> bool {
        animate
            && self.0.get().is_some_and(|t| {
                !t.opening && {
                    let f = t.sample(now);
                    f.shown > 0.0 || f.scrim > 0.0
                }
            })
    }

    pub(super) fn frame(
        &self,
        requested: Option<K>,
        now: Instant,
        animate: bool,
    ) -> Option<Frame<K>> {
        let prior = self.0.get();
        let opening = requested.is_some();
        let Some(kind) = requested.or_else(|| prior.map(|t| t.kind)) else {
            return None;
        };
        if !animate {
            self.0.set(opening.then_some(Transition {
                kind,
                since: now,
                from: 1.0,
                dim_from: 1.0,
                opening,
            }));
            return opening.then_some(Frame {
                kind,
                shown: 1.0,
                scrim: 1.0,
                opening,
            });
        }
        let motion = match prior {
            Some(t) if t.kind == kind && t.opening == opening => t,
            t => Transition {
                kind,
                since: now,
                opening,
                from: t
                    .filter(|t| t.kind == kind)
                    .map_or(0.0, |t| t.sample(now).shown),
                dim_from: t.map_or(0.0, |t| t.sample(now).scrim),
            },
        };
        let frame = motion.sample(now);
        if !opening && frame.shown <= 0.0 && frame.scrim <= 0.0 {
            self.clear();
            return None;
        }
        self.0.set(Some(motion));
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enter_exit_shield_actions_and_reach_their_ends() {
        let t = Instant::now();
        let s = State::default();
        let f = s.frame(Some(1), t, true).unwrap();
        assert_eq!(f.slide(100.0), 100.0);
        assert!(s.animating(t, true));
        assert!(!f.actionable());
        let f = s.frame(Some(1), t + ENTER, true).unwrap();
        assert!(f.actionable());
        assert_eq!(f.slide(100.0), 0.0);
        let t = t + ENTER;
        assert!(!s.frame(None, t, true).unwrap().actionable());
        assert!(s.frame(None, t + EXIT / 2, true).unwrap().slide(100.0) > 0.0);
        assert!(s.frame(None, t + EXIT, true).is_none());
        assert!(!s.animating(t + EXIT, true));
    }
    #[test]
    fn back_mid_entry_and_reopen_reverse_without_jumping() {
        let t = Instant::now();
        let s = State::default();
        s.frame(Some(1), t, true);
        let t = t + ENTER / 2;
        let a = s.frame(Some(1), t, true).unwrap();
        let b = s.frame(None, t, true).unwrap();
        assert_eq!(a.shown, b.shown);
        let t = t + EXIT / 2;
        let a = s.frame(None, t, true).unwrap();
        let b = s.frame(Some(1), t, true).unwrap();
        assert_eq!(a.shown, b.shown);
    }
    #[test]
    fn reduced_motion_has_no_exit_or_latent_replay() {
        let t = Instant::now();
        let s = State::default();
        assert!(s.frame(Some(1), t, false).unwrap().actionable());
        assert!(s.frame(Some(1), t, true).unwrap().actionable());
        assert!(s.frame(None, t, false).is_none());
    }
    #[test]
    fn replacing_kind_starts_only_the_new_panel() {
        let t = Instant::now();
        let s = State::default();
        s.frame(Some(1), t, true);
        let f = s.frame(Some(2), t + ENTER, true).unwrap();
        assert_eq!(f.kind, 2);
        assert_eq!(f.shown, 0.0);
        assert_eq!(f.scrim, 1.0, "nested sheets must not flash the background");
    }
}
