//! The launcher's motion: a change starts a short eased move over what was already drawn
//! (fade, move, scale of the batch's vertices). Hit areas stay where things end up. Settings'
//! Animations switch turns it off, and then everything changes at once.

use super::{Route, widgets::Canvas};
use crate::ui_theme::Ui;
use std::cell::Cell;
use std::ops::Range;
use std::time::{Duration, Instant};

/// A moment far enough back that a motion from it has ended: nothing moves at startup.
pub(super) fn long_ago() -> Instant {
    let now = Instant::now();
    now.checked_sub(Duration::from_secs(60)).unwrap_or(now)
}

/// When `value` last changed, and what it was before: `cell` keeps the value, the one before
/// it and the moment it changed.
pub(super) fn changed<T: Copy + PartialEq>(cell: &Cell<(T, T, Instant)>, value: T) -> (T, Instant) {
    let (now, before, since) = cell.get();
    if now == value {
        return (before, since);
    }
    let since = Instant::now();
    cell.set((value, now, since));
    (now, since)
}

/// A displayed Android portrait page, not the route enum shared by several screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PortraitPage {
    Other(Route),
    Home,
    Profiles,
    Search,
    ProfileDetail,
    Add,
}

pub(super) const PORTRAIT_PAGE_SECS: f32 = 0.25;

/// Tracks the Home/Search pair without starting its legacy vertex translation.
/// The GPU compositor owns its own history of accepted Android frames.
#[cfg(any(test, target_os = "android"))]
pub(super) fn portrait_snapshot_pair(
    state: &Cell<Option<(PortraitPage, PortraitPage, Instant)>>,
    page: PortraitPage,
    now: Instant,
) -> bool {
    use PortraitPage::{Home, Search};
    let Some((last, previous, _)) = state.get() else { return false; };
    let from = if last == page { previous } else { last };
    if !matches!((from, page), (Home, Search) | (Search, Home)) { return false; }
    if last != page { state.set(Some((page, last, now))); }
    true
}

/// Observe only actual paint passes. Hit layout can run while input is being
/// dispatched; it must not consume a transition before its first painted frame.
pub(super) fn portrait_page_progress(
    motion: &Motion,
    state: &Cell<Option<(PortraitPage, PortraitPage, Instant)>>,
    page: PortraitPage,
    painting: bool,
    now: Instant,
) -> Option<f32> {
    if !painting { return None; }
    let Some((last, before, since)) = state.get() else {
        state.set(Some((page, page, now)));
        return None;
    };
    let (from, start) = if last == page {
        (before, since)
    } else {
        state.set(Some((page, last, now)));
        (last, now)
    };
    if from == page || page == PortraitPage::Add
        || matches!((from, page), (PortraitPage::Other(_), PortraitPage::Other(_)))
    {
        return None;
    }
    let progress = motion.ease_at(start, now, 0.0, PORTRAIT_PAGE_SECS);
    // Allow a faint first frame rather than showing an empty viewport.
    Some(0.16 + 0.84 * progress)
}

/// Home's artwork-heavy first draw can be discarded by the atlas replay or
/// spend the entire transition before reporting a presented frame. Keep only
/// this destination provisional until the renderer accepts its first frame.
#[cfg(any(test, target_os = "android"))]
#[derive(Default)]
pub(super) struct HomePresentation(Cell<Option<Instant>>);

#[cfg(any(test, target_os = "android"))]
impl HomePresentation {
    pub(super) fn waiting(&self, now: Instant) -> bool {
        // Do not request refreshes indefinitely into a failed or lost surface.
        self.0.get().is_some_and(|start| now.saturating_duration_since(start) < Duration::from_secs(1))
    }

    pub(super) fn prepare(
        &self,
        motion: &Motion,
        state: &Cell<Option<(PortraitPage, PortraitPage, Instant)>>,
        page: Option<PortraitPage>,
        paint: bool,
        now: Instant,
    ) {
        if !paint { return; }
        if page != Some(PortraitPage::Home) || !motion.on.get() {
            self.0.set(None);
            return;
        }
        let Some((active, previous, _)) = state.get() else { return };
        if active != PortraitPage::Home {
            self.0.set(Some(now));
        } else if self.waiting(now) {
            // The second atlas pass must still paint the first animation frame.
            state.set(Some((active, previous, now)));
        } else {
            self.0.set(None);
        }
    }

    pub(super) fn presented(
        &self,
        motion: &Motion,
        state: &Cell<Option<(PortraitPage, PortraitPage, Instant)>>,
        now: Instant,
    ) {
        if self.0.take().is_some() && motion.on.get()
            && let Some((PortraitPage::Home, previous, _)) = state.get()
        {
            state.set(Some((PortraitPage::Home, previous, now)));
            // Arm the host's next frame now, even if preparing or presenting
            // the first frame took longer than a complete transition.
            motion.ease_at(now, now, 0.0, PORTRAIT_PAGE_SECS);
        }
    }
}

/// The launcher's motion state, kept across frames.
pub(super) struct Motion {
    /// Settings' Animations switch.
    pub on: Cell<bool>,
    /// Until when something moves: the host draws every frame until then.
    until: Cell<Option<Instant>>,
}

impl Motion {
    pub(super) fn new(on: bool) -> Self {
        Self {
            on: Cell::new(on),
            until: Cell::new(None),
        }
    }

    /// How far a motion begun at `since`, starting `delay` seconds later and lasting `secs`, has
    /// gone, eased out (0 to 1). While it runs, the launcher keeps drawing; with animations off it
    /// is 1 at once.
    pub(super) fn ease(&self, since: Instant, delay: f32, secs: f32) -> f32 {
        self.ease_at(since, Instant::now(), delay, secs)
    }

    fn ease_at(&self, since: Instant, now: Instant, delay: f32, secs: f32) -> f32 {
        if !self.on.get() {
            self.until.set(None);
            return 1.0;
        }
        let t = (now.saturating_duration_since(since).as_secs_f32() - delay) / secs;
        if t < 1.0 {
            let end = since + Duration::from_secs_f32(delay + secs);
            self.until
                .set(Some(self.until.get().map_or(end, |until| until.max(end))));
        }
        let t = t.clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    /// Whether something still moves.
    pub(super) fn running(&self) -> bool {
        self.on.get() && self.until.get().is_some_and(|until| Instant::now() < until)
    }
}

/// Where the batch's vertices end now: what is drawn after this belongs to one piece.
pub(super) fn mark(ui: &mut Canvas<'_, '_>) -> usize {
    ui.paint().map_or(0, |p| p.batch.vertices.len())
}

/// Scales what was drawn since `start` by `scale` about `(cx, cy)`, moves it by `(dx, dy)` (dp)
/// and multiplies its alpha by `alpha`.
#[allow(clippy::too_many_arguments)]
pub(super) fn shape(
    ui: &mut Canvas<'_, '_>,
    start: usize,
    alpha: f32,
    dx: f32,
    dy: f32,
    scale: f32,
    cx: f32,
    cy: f32,
) {
    if let Some(p) = ui.paint() {
        let end = p.batch.vertices.len();
        shape_range(p, start..end, alpha, dx, dy, scale, cx, cy, 0.0);
    }
}

/// [`shape`] for a range of the batch's vertices, also turning them `angle` radians clockwise
/// about `(cx, cy)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn shape_range(
    p: &mut Ui,
    range: Range<usize>,
    alpha: f32,
    dx: f32,
    dy: f32,
    scale: f32,
    cx: f32,
    cy: f32,
    angle: f32,
) {
    if alpha >= 1.0 && dx == 0.0 && dy == 0.0 && scale == 1.0 && angle == 0.0 {
        return;
    }
    // dp to the batch's GUI pixels.
    let k = p.density / p.batch.scale;
    let (cx, cy, dx, dy) = (cx * k, cy * k, dx * k, dy * k);
    let (sin, cos) = angle.sin_cos();
    let alpha = alpha.clamp(0.0, 1.0);
    for v in &mut p.batch.vertices[range] {
        let (rx, ry) = ((v.pos[0] - cx) * scale, (v.pos[1] - cy) * scale);
        v.pos = [cx + rx * cos - ry * sin + dx, cy + rx * sin + ry * cos + dy];
        if alpha < 1.0 {
            let a = ((v.color >> 24) as f32 * alpha).round() as u32;
            v.color = (v.color & 0x00ff_ffff) | (a << 24);
        }
    }
}

/// A finger on the page. What it rests on is drawn a little smaller and dimmer until it lifts.
#[derive(Clone, Copy)]
pub(super) struct Press {
    at: (f32, f32),
    down: Instant,
    up: Option<Instant>,
    id: Option<super::ButtonId>,
}

impl super::MobileLauncher {
    /// A finger went down at `at` (dp).
    pub fn press(&self, at: (f32, f32)) {
        self.pressed.set(Some(Press { at, down: Instant::now(), up: None, id: None }));
    }

    /// The finger lifted. Without a tap (it scrolls, or was held) nothing springs back.
    pub fn release(&self, tapped: bool) {
        self.pressed.set(self.pressed.get().filter(|_| tapped)
            .map(|press| Press { up: Some(Instant::now()), ..press }));
    }

    pub(super) fn draw_press(&self, p: &mut Ui, hits: &[super::widgets::HitRect]) {
        let Some(mut press) = self.pressed.get() else { return };
        // The same topmost target a tap takes. Once let go, only that one springs back, not what
        // the tap opened under the finger. A page-sized target (a scrim, the skin) isn't a button.
        let hit = hits.iter().rev().find(|hit| hit.contains(press.at))
            .filter(|hit| press.id.is_none_or(|id| id == hit.id) && hit.h < p.h * 0.5);
        let k = match press.up {
            // A moment's wait keeps a scroll that starts on a card from flashing it.
            None => self.motion.ease(press.down, 0.05, 0.1),
            Some(up) => 1.0 - self.motion.ease(up, 0.0, 0.16),
        };
        let Some(hit) = hit.filter(|_| press.up.is_none() || k > 0.0) else {
            if press.up.is_some() { self.pressed.set(None); }
            return;
        };
        press.id = Some(hit.id);
        self.pressed.set(Some(press));
        let shrink = if self.motion.on.get() { (6.0 / hit.w.max(hit.h)).min(0.06) * k } else { 0.0 };
        let g = p.density / p.batch.scale;
        let inside = |v: &crate::hud::HudVertex| {
            v.pos[0] >= (hit.x - 1.0) * g && v.pos[0] <= (hit.x + hit.w + 1.0) * g
                && v.pos[1] >= (hit.y - 1.0) * g && v.pos[1] <= (hit.y + hit.h + 1.0) * g
        };
        for quad in 0..p.batch.vertices.len() / 6 {
            let quad = quad * 6..quad * 6 + 6;
            if p.batch.vertices[quad.clone()].iter().all(inside) {
                shape_range(p, quad, 1.0 - 0.3 * k, 0.0, 0.0, 1.0 - shrink,
                    hit.x + hit.w * 0.5, hit.y + hit.h * 0.5, 0.0);
            }
        }
    }
}

#[cfg(test)]
mod portrait_motion_tests {
    use super::{PortraitPage::*, *};

    #[test]
    fn snapshot_motion_exclusively_owns_home_search_and_keeps_legacy_routes() {
        let t = Instant::now();
        let state = Cell::new(Some((Home, Home, t)));
        assert!(!portrait_snapshot_pair(&state, Home, t));
        assert!(!portrait_snapshot_pair(&state, Profiles, t));
        assert_eq!(state.get().unwrap().0, Home);
        let later = t + Duration::from_millis(20);
        assert!(portrait_snapshot_pair(&state, Search, later));
        assert_eq!(state.get(), Some((Search, Home, later)));
        assert!(portrait_snapshot_pair(&state, Search, later));
        assert!(!portrait_snapshot_pair(&state, Add, later));
        assert!(portrait_snapshot_pair(&state, Home, later));
        assert_eq!(state.get(), Some((Home, Search, later)));
    }

    #[test]
    fn hit_pass_and_idle_gap_leave_full_time_for_first_painted_transition() {
        let t = Instant::now();
        let state = Cell::new(None);
        let motion = Motion::new(true);
        let sample = |page, paint, ms| portrait_page_progress(
            &motion, &state, page, paint, t + Duration::from_millis(ms),
        );

        assert_eq!(sample(Home, true, 0), None);
        assert_eq!(sample(Search, false, 10), None);
        assert_eq!(sample(Search, false, 310), None);
        assert_eq!(state.get().unwrap().0, Home);
        assert_eq!(sample(Search, true, 900), Some(0.16));
        let mid = sample(Search, true, 950).unwrap();
        assert!(mid > 0.16 && mid < 1.0);
        assert_eq!(sample(Search, true, 1200), Some(1.0));

        assert_eq!(sample(Profiles, true, 1210), Some(0.16));
        assert!(sample(Profiles, true, 1240).unwrap() > 0.16);
        assert_eq!(sample(Search, true, 1250), Some(0.16));
        assert_eq!(sample(Home, true, 1260), Some(0.16));
    }

    #[test]
    fn slow_or_replayed_home_frame_does_not_spend_visible_animation() {
        let t = Instant::now();
        let state = Cell::new(None);
        let motion = Motion::new(true);
        let home = HomePresentation::default();
        let at = |ms| t + Duration::from_millis(ms);
        assert_eq!(portrait_page_progress(&motion, &state, Search, true, t), None);
        home.prepare(&motion, &state, Some(Home), false, at(100));
        assert!(!home.waiting(at(100)));
        home.prepare(&motion, &state, Some(Home), true, at(400));
        assert_eq!(portrait_page_progress(&motion, &state, Home, true, at(400)), Some(0.16));

        // First attempt was thrown away by an atlas replay: no frame was shown.
        assert!(home.waiting(at(780)));
        home.prepare(&motion, &state, Some(Home), true, at(780));
        assert_eq!(portrait_page_progress(&motion, &state, Home, true, at(780)), Some(0.16));
        home.presented(&motion, &state, at(920));
        assert!(!home.waiting(at(920)));
        let frame = portrait_page_progress(&motion, &state, Home, true, at(960)).unwrap();
        assert!(frame > 0.16 && frame < 1.0);
        assert_eq!(portrait_page_progress(&motion, &state, Home, true, at(1200)), Some(1.0));
    }

    #[test]
    fn home_presentation_wait_is_bounded_and_does_not_change_other_routes() {
        let t = Instant::now();
        let state = Cell::new(Some((Search, Home, t)));
        let motion = Motion::new(true);
        let home = HomePresentation::default();
        home.prepare(&motion, &state, Some(Home), true, t);
        assert!(home.waiting(t));
        assert!(!home.waiting(t + Duration::from_secs(1)));
        home.prepare(&motion, &state, Some(Profiles), true, t);
        assert!(!home.waiting(t));
        motion.on.set(false);
        home.prepare(&motion, &state, Some(Home), true, t);
        assert!(!home.waiting(t));
        assert_eq!(portrait_page_progress(&motion, &state, Home, true, t), Some(1.0));
    }

    #[test]
    fn switching_unmanaged_screens_preserves_the_legacy_transition() {
        let t = Instant::now();
        let state = Cell::new(None);
        let motion = Motion::new(true);
        let sample = |page| portrait_page_progress(&motion, &state, page, true, t);
        assert_eq!(sample(Search), None);
        assert_eq!(sample(Other(Route::Skins)), Some(0.16));
        assert_eq!(sample(Other(Route::Settings)), None);
        assert_eq!(state.get().unwrap().0, Other(Route::Settings));
        assert_eq!(sample(Search), Some(0.16));
    }

    #[test]
    fn add_return_uses_destination_motion_and_respects_reduced_motion() {
        let t = Instant::now();
        let state = Cell::new(None);
        let motion = Motion::new(true);
        assert_eq!(portrait_page_progress(&motion, &state, ProfileDetail, true, t), None);
        assert_eq!(portrait_page_progress(&motion, &state, Add, true, t), None);
        assert_eq!(portrait_page_progress(&motion, &state, ProfileDetail, false, t), None);
        assert_eq!(state.get().unwrap().0, Add);
        assert_eq!(portrait_page_progress(&motion, &state, ProfileDetail, true, t), Some(0.16));
        motion.on.set(false);
        assert_eq!(portrait_page_progress(&motion, &state, Search, true, t), Some(1.0));
    }
}
