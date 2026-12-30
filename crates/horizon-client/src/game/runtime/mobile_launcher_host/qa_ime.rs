//! App-local keyboard geometry for isolated Android QA. No platform dependencies here.
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

const STEP: Duration = Duration::from_millis(50);
const HIDDEN_SETTLE: Duration = Duration::from_millis(150);
const FRESH: Duration = Duration::from_millis(300);

/// A stock Android View rectangle, in screen pixels, not a renderer dp coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QaViewFrame {
    pub top: i32,
    pub size: [i32; 2],
}

/// Produced only on the Java UI thread for the app's own NativeActivity.
#[derive(Clone, Copy, Debug)]
pub struct QaImeWindow {
    /// Needed only for a visible IME with a positive bottom inset.
    pub window_vertical: Option<[i32; 2]>,
    pub decor: QaViewFrame,
    pub content: Option<QaViewFrame>,
    pub visible: bool,
    pub bottom_inset: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Reading {
    pub visible: bool,
    pub overlap: u32,
}

impl QaImeWindow {
    fn measure(self, surface: [u32; 2]) -> Option<Reading> {
        if surface.contains(&0) {
            return None;
        }
        let matching_top = |frame: QaViewFrame| {
            (frame.size.map(|dimension| u32::try_from(dimension).ok()) == surface.map(Some))
                .then_some(i64::from(frame.top))
        };
        let top = match (matching_top(self.decor), self.content.and_then(matching_top)) {
            (Some(a), Some(b)) if a != b => return None,
            (Some(y), _) | (_, Some(y)) => y,
            _ => return None, // a resize may already be in flight
        };
        let inset = i64::from(self.bottom_inset);
        if inset < 0 {
            return None;
        }
        let surface_height = i64::from(surface[1]);
        let overlap = if self.visible && inset > 0 {
            let [window_top, window_bottom] = self.window_vertical?.map(i64::from);
            if inset > window_bottom - window_top {
                return None;
            }
            let ime_top = window_bottom - inset;
            (top + surface_height - ime_top).clamp(0, surface_height) as u32
        } else {
            0 // hidden or floating; do not move the sheet
        };
        Some(Reading { visible: self.visible, overlap })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub sheet: u64,
    pub surface: [u32; 2],
}

fn same_ime_surface(old: Target, new: Target) -> bool {
    old.sheet == new.sheet && matches!(old.sheet % 8, 3 | 4 | 5)
        && !old.surface.contains(&0) && !new.surface.contains(&0)
        && old.surface[0] == new.surface[0]
        && (old.surface[0] < old.surface[1]) == (new.surface[0] < new.surface[1])
}

type Response = (Instant, Option<QaImeWindow>);
pub(super) type Reply = SyncSender<Response>;

#[derive(Default)]
pub(super) struct Probe {
    target: Option<Target>,
    epoch: u64,
    pending: Option<(u64, Receiver<Response>)>,
    next: Option<Instant>,
    latest: Option<(Instant, Reading)>,
    saw_visible: bool,
    hidden_since: Option<Instant>,
}

impl Probe {
    /// Do not cancel the in-flight callback; recognize and discard its old epoch on receipt.
    pub fn invalidate(&mut self) {
        self.invalidate_geometry(false);
    }

    /// A height-only resize on the same focused installed search, Add Find or Detail Name can come from the IME.
    /// Drop any old geometry and restart the hidden timer without forgetting it was open.
    pub fn resized(&mut self, surface: [u32; 2]) {
        let retain = self.target.is_some_and(|target| same_ime_surface(target, Target { surface, ..target }));
        self.invalidate_geometry(retain);
    }

    fn invalidate_geometry(&mut self, retain_visible: bool) {
        self.epoch = self.epoch.wrapping_add(1);
        self.latest = None;
        self.next = None;
        self.saw_visible &= retain_visible;
        self.hidden_since = None;
    }

    pub fn current(&self, now: Instant) -> Option<Reading> {
        self.latest
            .filter(|(when, _)| now.saturating_duration_since(*when) <= FRESH)
            .map(|(_, value)| value)
    }

    /// Settled dismissal on this probe target only; initial hidden replies and brief
    /// keyboard switches must not cancel focus. Use callback timestamps (not repeated
    /// render polls of the same sample), and never interpret missing data as hidden.
    pub fn settled_dismissal(&mut self, now: Instant) -> bool {
        let fresh = self.latest.filter(|(when, _)| now.saturating_duration_since(*when) <= FRESH);
        match fresh {
            Some((_, Reading { visible: true, .. })) => {
                self.saw_visible = true;
                self.hidden_since = None;
            }
            Some((when, Reading { visible: false, .. })) if self.saw_visible => {
                let first = *self.hidden_since.get_or_insert(when);
                if when.saturating_duration_since(first) >= HIDDEN_SETTLE {
                    self.saw_visible = false;
                    self.hidden_since = None;
                    return true;
                }
            }
            _ => self.hidden_since = None,
        }
        false
    }

    /// Visible does not mean it covers the renderer (floating and already-resized keyboards).
    pub fn owns_back(&self, now: Instant) -> bool {
        self.current(now).is_some_and(|value| value.visible)
    }

    pub fn next_check(&self) -> Option<Instant> {
        self.target.and(self.next)
    }

    pub fn poll(&mut self, target: Option<Target>, now: Instant, post: impl FnOnce(Reply)) {
        if self.target != target {
            let retain = self.target.zip(target).is_some_and(|(old, new)| same_ime_surface(old, new));
            self.target = target;
            self.invalidate_geometry(retain);
        }
        if let Some((epoch, rx)) = &self.pending {
            match rx.try_recv() {
                Ok((when, raw)) => {
                    if *epoch == self.epoch {
                        self.latest = target
                            .and_then(|current| raw?.measure(current.surface))
                            .map(|value| (when, value));
                    }
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if target.is_some() && self.next.is_none_or(|due| now >= due) {
            self.next = Some(now + STEP);
            if self.pending.is_none() {
                let (tx, rx) = mpsc::sync_channel(1);
                self.pending = Some((self.epoch, rx));
                post(tx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: [u32; 2] = [1080, 2320];
    const SHRUNK: [u32; 2] = [1080, 1320];
    fn raw(visible: bool, inset: i32) -> QaImeWindow {
        QaImeWindow {
            window_vertical: (visible && inset > 0).then_some([0, 2400]),
            decor: QaViewFrame { top: 80, size: [1080, 2320] },
            content: Some(QaViewFrame { top: 80, size: [1080, 1320] }),
            visible,
            bottom_inset: inset,
        }
    }

    #[test]
    fn overlapping_and_already_resized_surfaces_share_absolute_coordinates() {
        // Same keyboard top at y1400. Only the still-full renderer overlaps.
        assert_eq!(raw(true, 1000).measure(FULL), Some(Reading { visible: true, overlap: 1000 }));
        assert_eq!(raw(true, 1000).measure(SHRUNK), Some(Reading { visible: true, overlap: 0 }));
        let mut cutout = raw(true, 1000);
        cutout.decor.size[1] = 2296; // surface itself ends 24px above the full window
        assert_eq!(cutout.measure([1080, 2296]).unwrap().overlap, 976);
        cutout.window_vertical = Some([200, 2600]);
        cutout.decor.top += 200;
        assert_eq!(cutout.measure([1080, 2296]).unwrap().overlap, 976);
    }

    #[test]
    fn floating_and_hidden_are_different_even_with_no_overlap() {
        assert_eq!(raw(true, 0).measure(FULL), Some(Reading { visible: true, overlap: 0 }));
        assert_eq!(raw(false, 1000).measure(FULL), Some(Reading { visible: false, overlap: 0 }));
    }

    #[test]
    fn inconsistent_window_does_not_claim_to_know_the_ime() {
        assert_eq!(raw(true, 1000).measure([2320, 1080]), None);
        assert_eq!(raw(true, 1000).measure([0, 2320]), None);
        assert_eq!(raw(true, -1).measure(FULL), None);
        assert_eq!(raw(true, 2401).measure(FULL), None);
        let mut ambiguous = raw(true, 1000);
        ambiguous.content = Some(QaViewFrame { top: 81, size: [1080, 2320] });
        assert_eq!(ambiguous.measure(FULL), None);
    }

    #[test]
    fn missing_and_old_samples_fall_back_without_spawning_more_callbacks() {
        let t = Instant::now();
        let a = Some(Target { sheet: 1, surface: FULL });
        let mut probe = Probe::default();
        assert_eq!(probe.current(t), None);
        let mut sender = None;
        probe.poll(a, t, |tx| sender = Some(tx));
        assert_eq!(probe.next_check(), Some(t + STEP));
        let late = t + FRESH + STEP;
        probe.poll(a, late, |_| panic!("one callback still in flight"));
        assert_eq!(probe.current(late), None);
        sender.take().unwrap().send((t, Some(raw(true, 1000)))).unwrap();
        probe.poll(a, late, |_| panic!("not yet time for a new attempt"));
        assert_eq!(probe.current(late), None, "queued old sample is no proof");
        assert!(!probe.owns_back(late));
    }

    #[test]
    fn stale_orientation_and_previous_sheet_cannot_publish() {
        let t = Instant::now();
        let a = Some(Target { sheet: 1, surface: FULL });
        let b = Some(Target { sheet: 1, surface: SHRUNK });
        let c = Some(Target { sheet: 2, surface: SHRUNK });
        let mut probe = Probe::default();
        let mut sender = None;
        probe.poll(a, t, |tx| sender = Some(tx));
        let t = t + STEP;
        sender.take().unwrap().send((t, Some(raw(true, 1000)))).unwrap();
        probe.poll(b, t, |tx| sender = Some(tx));
        assert_eq!(probe.current(t), None, "reject old orientation/size");
        sender.take().unwrap().send((t, Some(raw(true, 1000)))).unwrap();
        probe.poll(c, t, |tx| sender = Some(tx));
        assert_eq!(probe.current(t), None, "reject old sheet");
        sender.take().unwrap().send((t, Some(raw(true, 1000)))).unwrap();
        probe.invalidate(); // lifecycle change even with the same sheet and dimensions
        probe.poll(c, t, |_| {});
        assert_eq!(probe.current(t), None, "reject callback from a previous surface");
        probe.poll(None, t, |_| panic!("nothing to poll after close"));
        assert_eq!(probe.next_check(), None);
    }

    #[test]
    fn visible_keyboard_owns_the_first_back_hidden_restores_and_releases_it() {
        let t = Instant::now();
        let a = Some(Target { sheet: 1, surface: FULL });
        let mut probe = Probe::default();
        let mut sender = None;
        probe.poll(a, t, |tx| sender = Some(tx));
        sender.take().unwrap().send((t, Some(raw(true, 0)))).unwrap();
        let t = t + STEP;
        probe.poll(a, t, |tx| sender = Some(tx));
        assert!(probe.owns_back(t));
        assert_eq!(probe.current(t).unwrap().overlap, 0);
        sender.take().unwrap().send((t, Some(raw(true, 1000)))).unwrap();
        let t = t + STEP;
        probe.poll(a, t, |tx| sender = Some(tx));
        assert_eq!(probe.current(t).unwrap().overlap, 1000);
        sender.take().unwrap().send((t, Some(raw(false, 0)))).unwrap();
        let t = t + STEP;
        probe.poll(a, t, |_| {});
        assert_eq!(probe.current(t), Some(Reading { visible: false, overlap: 0 }));
        assert!(!probe.owns_back(t));
    }

    #[test]
    fn settled_dismissal_needs_fresh_target_local_visible_then_hidden_samples() {
        let t = Instant::now();
        let mut p = Probe::default();
        let visible = Reading { visible: true, overlap: 0 }; // floating is still open
        let hidden = Reading { visible: false, overlap: 0 };
        p.latest = Some((t, hidden));
        assert!(!p.settled_dismissal(t + HIDDEN_SETTLE));
        p.latest = Some((t, visible));
        assert!(!p.settled_dismissal(t));
        p.latest = Some((t + STEP, hidden));
        assert!(!p.settled_dismissal(t + STEP));
        assert!(!p.settled_dismissal(t + HIDDEN_SETTLE + STEP)); // same sample
        p.latest = Some((t + STEP + STEP, visible)); // IME switched briefly
        assert!(!p.settled_dismissal(t + STEP + STEP));
        let now = t + STEP * 3;
        p.latest = Some((now, hidden));
        assert!(!p.settled_dismissal(now));
        assert!(!p.settled_dismissal(now + FRESH + STEP)); // expired evidence
        let now = now + FRESH + STEP;
        p.latest = Some((now, hidden));
        assert!(!p.settled_dismissal(now));
        p.latest = Some((now + HIDDEN_SETTLE, hidden));
        assert!(p.settled_dismissal(now + HIDDEN_SETTLE));
        assert!(!p.settled_dismissal(now + HIDDEN_SETTLE)); // once
        p.latest = Some((now, visible));
        assert!(!p.settled_dismissal(now));
        p.invalidate(); // hidden result belongs to a replacement target/orientation
        p.latest = Some((now + HIDDEN_SETTLE, hidden));
        assert!(!p.settled_dismissal(now + HIDDEN_SETTLE));
    }

    #[test]
    fn resize_preserves_only_visible_history_for_the_same_installed_search() {
        exercise_same_search_resize(3);
    }

    #[test]
    fn resize_preserves_add_find_history_but_not_legacy_add_history() {
        exercise_same_search_resize(4);
        assert!(!same_ime_surface(Target { sheet: 0, surface: FULL },
            Target { sheet: 0, surface: SHRUNK }));
    }

    #[test]
    fn detail_name_preserves_height_only_history_but_rejects_old_focus_replies() {
        exercise_same_search_resize(5);
        exercise_stale_hidden_reply(5);
    }

    #[test]
    fn old_add_find_hidden_reply_cannot_cancel_reopened_focus() {
        exercise_stale_hidden_reply(4);
    }

    fn exercise_stale_hidden_reply(sheet: u64) {
        let t = Instant::now();
        let first = Some(Target { sheet, surface: FULL });
        let second = Some(Target { sheet: sheet + 8, surface: FULL });
        let mut p = Probe::default();
        let mut reply = None;
        p.poll(first, t, |tx| reply = Some(tx));
        reply.take().unwrap().send((t, Some(raw(true, 1000)))).unwrap();
        p.poll(first, t, |_| {});
        assert!(!p.settled_dismissal(t));
        p.poll(first, t + STEP, |tx| reply = Some(tx));
        let old = reply.take().unwrap();
        p.poll(second, t + STEP, |_| panic!("old callback still in flight"));
        old.send((t + STEP, Some(raw(false, 0)))).unwrap();
        p.poll(second, t + STEP * 2, |tx| reply = Some(tx));
        assert!(p.current(t + STEP * 2).is_none());
        assert!(!p.saw_visible);
        // Even two fresh hidden samples are insufficient without new visible evidence.
        let now = t + STEP * 2;
        reply.take().unwrap().send((now, Some(raw(false, 0)))).unwrap();
        p.poll(second, now, |_| {});
        assert!(!p.settled_dismissal(now));
        let later = now + HIDDEN_SETTLE;
        p.poll(second, later, |tx| reply = Some(tx));
        reply.take().unwrap().send((later, Some(raw(false, 0)))).unwrap();
        p.poll(second, later, |_| {});
        assert!(!p.settled_dismissal(later));
    }

    fn exercise_same_search_resize(sheet: u64) {
        let t = Instant::now();
        let a = Some(Target { sheet, surface: FULL });
        let b = Some(Target { sheet, surface: SHRUNK });
        let mut p = Probe::default();
        let mut reply = None;
        p.poll(a, t, |tx| reply = Some(tx));
        reply.take().unwrap().send((t, Some(raw(true, 1000)))).unwrap();
        p.poll(a, t, |_| {});
        assert!(!p.settled_dismissal(t));
        p.resized(SHRUNK); // host's Resized event
        p.poll(b, t + STEP, |tx| reply = Some(tx));
        assert!(p.saw_visible && p.current(t + STEP).is_none());
        // System Back returns the renderer to full height; stale smaller callback is rejected.
        p.resized(FULL);
        reply.take().unwrap().send((t + STEP, Some(raw(false, 0)))).unwrap();
        p.poll(a, t + STEP * 2, |tx| reply = Some(tx));
        assert!(p.current(t + STEP * 2).is_none());
        let first = t + STEP * 2;
        reply.take().unwrap().send((first, Some(raw(false, 0)))).unwrap();
        p.poll(a, first, |_| {});
        assert!(!p.settled_dismissal(first));
        let last = first + HIDDEN_SETTLE;
        p.poll(a, last, |tx| reply = Some(tx));
        reply.take().unwrap().send((last, Some(raw(false, 0)))).unwrap();
        p.poll(a, last, |_| {});
        assert!(p.settled_dismissal(last));

        p.saw_visible = true;
        p.resized([FULL[1], FULL[0]]);
        assert!(!p.saw_visible);
        p.saw_visible = true;
        p.poll(Some(Target { sheet: 7, surface: FULL }), last, |_| {});
        assert!(!p.saw_visible);
    }
}
