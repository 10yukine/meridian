//! Android portrait account drawer motion and safe geometry. No route or backend ownership.

use std::{cell::{Cell, RefCell}, time::Instant};
use super::Account;

const ENTER: f32 = 0.24;
const EXIT: f32 = 0.18;

/// New Android additions stop at five. Older shelves remain fully accessible.
pub(super) const MAX_ACCOUNTS: usize = 5;
pub(super) const IDENTITY: f32 = 70.0;
pub(super) const SHELF: f32 = 72.0;

#[derive(Clone, Copy)]
enum Phase {
    Closed,
    Open,
    Closing,
}

pub(super) struct State {
    phase: Phase,
    since: Instant,
    from: f32,
    pub(super) expanded: bool,
    presented: RefCell<Option<(Option<usize>, Vec<Account>)>>,
    shelf_top: Cell<Option<f32>>,
    shelf_page: Cell<usize>,
    shelf_pages: Cell<usize>,
    // Horizontal drags turn only the shelf; vertical drags scroll only the utilities.
    swipe: Option<(bool, f32)>,
    drawer_offset: Cell<f32>,
    drawer_view: Cell<Option<[f32; 3]>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            phase: Phase::Closed,
            since: Instant::now(),
            from: 0.0,
            expanded: true,
            presented: RefCell::new(None),
            shelf_top: Cell::new(None),
            shelf_page: Cell::new(0),
            shelf_pages: Cell::new(1),
            swipe: None,
            drawer_offset: Cell::new(0.0),
            drawer_view: Cell::new(None),
        }
    }
}

impl State {
    fn progress(&self, now: Instant, motion: bool, opening: bool) -> f32 {
        let to = if opening { 1.0 } else { 0.0 };
        if !motion {
            return to;
        }
        let elapsed = now.saturating_duration_since(self.since).as_secs_f32();
        let t = (elapsed / if opening { ENTER } else { EXIT }).clamp(0.0, 1.0);
        let eased = if opening { 1.0 - (1.0 - t).powi(3) } else { t * t };
        self.from + (to - self.from) * eased
    }

    pub(super) fn frame(&self, now: Instant, motion: bool) -> Option<f32> {
        match self.phase {
            Phase::Closed => None,
            Phase::Open => Some(self.progress(now, motion, true)),
            Phase::Closing => {
                let t = self.progress(now, motion, false);
                (t > 0.0).then_some(t)
            }
        }
    }

    pub(super) fn animating(&self, now: Instant, motion: bool) -> bool {
        motion && self.frame(now, motion).is_some_and(|t| t < 1.0)
            || (motion && matches!(self.phase, Phase::Closing)
                && now.saturating_duration_since(self.since).as_secs_f32() < EXIT && self.from > 0.0)
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(self.phase, Phase::Open)
    }

    pub(super) fn open(&mut self, now: Instant, motion: bool) {
        let old = self.frame(now, motion);
        if old.is_none() {
            self.clear();
        }
        self.from = old.unwrap_or(0.0);
        self.phase = Phase::Open;
        self.since = now;
        self.swipe = None;
    }

    pub(super) fn close(&mut self, now: Instant, motion: bool) {
        if self.is_open() {
            self.from = self.progress(now, motion, true);
            self.phase = Phase::Closing;
            self.since = now;
            self.swipe = None;
        }
    }

    pub(super) fn clear(&mut self) {
        self.phase = Phase::Closed;
        self.expanded = true;
        self.presented.get_mut().take();
        self.reset_layout();
    }

    pub(super) fn toggle_shelf(&mut self) {
        self.expanded = !self.expanded;
        self.reset_layout();
    }

    fn reset_layout(&mut self) {
        self.swipe = None;
        self.shelf_top.set(None);
        self.shelf_page.set(0);
        self.shelf_pages.set(1);
        self.drawer_offset.set(0.0);
        self.drawer_view.set(None);
    }

    // A hit-only pass must not silently rebind a painted avatar to another account.
    // Account contains only the provider and display name, never credentials.
    pub(super) fn present(&self, active: Option<usize>, accounts: &[Account], painting: bool) {
        if self.presented.borrow().is_none() || painting && !self.matches(active, accounts) {
            self.presented.replace(Some((active, accounts.to_vec())));
        }
    }

    pub(super) fn matches(&self, active: Option<usize>, accounts: &[Account]) -> bool {
        self.presented.borrow().as_ref().is_some_and(|(idx, shown)| {
            *idx == active && shown.as_slice() == accounts
        })
    }

    /// Returns (first logical slot, slots on a full page, show Next). Reserve Next only
    /// for legacy overflow or exceptionally narrow windows, never instead of an account.
    pub(super) fn layout_shelf(&self, top: f32, width: f32, slots: usize) -> (usize, usize, bool) {
        let columns = ((width / 44.0).floor() as usize).clamp(2, MAX_ACCOUNTS - 1);
        let more = slots > columns;
        let capacity = if more { columns - 1 } else { slots.max(1) };
        let pages = slots.div_ceil(capacity).max(1);
        let page = self.shelf_page.get().min(pages - 1);
        self.shelf_top.set(more.then_some(top));
        self.shelf_page.set(page);
        self.shelf_pages.set(pages);
        (page * capacity, capacity, more)
    }

    pub(super) fn in_shelf(&self, y: f32) -> bool {
        self.is_open() && self.shelf_top.get().is_some_and(|top| (top..top + SHELF).contains(&y))
    }

    pub(super) fn turn(&self, next: bool) {
        let pages = self.shelf_pages.get();
        let page = self.shelf_page.get();
        self.shelf_page.set(if next { (page + 1) % pages } else { (page + pages - 1) % pages });
    }

    pub(super) fn layout_utilities(&self, top: f32, bottom: f32, total: f32) -> f32 {
        let limit = (top + total - bottom).max(0.0);
        self.drawer_view.set((limit > 0.0 && bottom > top).then_some([top, bottom, limit]));
        let offset = self.drawer_offset.get().clamp(0.0, limit);
        self.drawer_offset.set(offset);
        offset
    }

    pub(super) fn in_utilities(&self, y: f32) -> bool {
        self.is_open() && self.drawer_view.get().is_some_and(|[top, bottom, _]| (top..bottom).contains(&y))
    }

    pub(super) fn scroll_utilities(&self, dy: f32) {
        if let Some([_, _, limit]) = self.drawer_view.get() {
            self.drawer_offset.set((self.drawer_offset.get() - dy).clamp(0.0, limit));
        }
    }

    pub(super) fn drag_from(&mut self, shelf: bool, utilities: bool) {
        self.swipe = (self.is_open() && (shelf || utilities)).then_some((shelf, 0.0));
    }

    pub(super) fn drag(&mut self, dx: f32, dy: f32, threshold: f32) {
        let Some((shelf, moved)) = self.swipe else { return; };
        if dx == 0.0 && dy == 0.0 { return; }
        if moved == 0.0 && shelf != (dx.abs() >= dy.abs()) {
            self.swipe = None;
        } else if !shelf {
            self.scroll_utilities(dy);
            self.swipe = Some((false, 1.0));
        } else if (moved + dx).abs() >= threshold {
            self.turn(moved + dx < 0.0);
            self.swipe = None; // At most one advance per gesture.
        } else {
            self.swipe = Some((true, moved + dx));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub(super) x: f32,
    pub(super) w: f32,
    pub(super) content_x: f32,
    pub(super) content_y: f32,
    pub(super) content_w: f32,
    pub(super) content_h: f32,
}

impl Geometry {
    pub(super) fn new(
        (width, height): (f32, f32),
        (left, top, right, bottom): (f32, f32, f32, f32),
        progress: f32,
    ) -> Self {
        // A full-height phone drawer with one accessible strip of the pushed page still visible.
        let (width, height) = (width.max(0.0), height.max(0.0));
        let left = left.clamp(0.0, width);
        let right = right.clamp(0.0, width);
        let w = (width * 0.90)
            .min(368.0 + left)
            .min((width - right - 44.0).max(0.0));
        let x = -w * (1.0 - progress.clamp(0.0, 1.0));
        // The Android phone's inset already clears the system status area.
        // Don't add a second header gap above the identity card.
        let top_gap = if height > width && width < 600.0 { 0.0 } else { 12.0 };
        let content_y = (top.max(0.0) + top_gap).min(height);
        Self {
            x,
            w,
            content_x: x + left + 12.0,
            content_y,
            content_w: (w - left - 24.0).max(0.0),
            content_h: (height - content_y - bottom.max(0.0) - 12.0).max(0.0),
        }
    }

    pub(super) fn revealed(self) -> f32 {
        self.x + self.w
    }

    pub(super) fn contains(self, (x, y): (f32, f32), height: f32) -> bool {
        x >= 0.0 && x < self.revealed() && y >= 0.0 && y < height
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn portrait_drawer_reserves_a_reachable_scrim_strip_and_respects_safe_insets() {
        for (w, h, left, top, right, bottom, expected) in [
            (320.0, 640.0, 0.0, 24.0, 0.0, 26.0, 276.0),
            (384.0, 856.0, 0.0, 24.0, 0.0, 26.0, 340.0),
            (411.0, 914.0, 0.0, 28.0, 0.0, 28.0, 367.0),
            (411.0, 914.0, 12.0, 28.0, 6.0, 28.0, 361.0),
            (600.0, 900.0, 0.0, 24.0, 0.0, 26.0, 368.0),
            (856.0, 384.0, 32.0, 8.0, 32.0, 24.0, 400.0),
        ] {
            let g = Geometry::new((w, h), (left, top, right, bottom), 1.0);
            assert!((g.w - expected).abs() < 0.01);
            assert!(w - right - g.revealed() >= 44.0);
            assert_eq!(g.content_x, left + 12.0);
            assert_eq!(g.content_y, top + if h > w && w < 600.0 { 0.0 } else { 12.0 });
            assert!(g.content_x + g.content_w <= w - right);
            assert!(g.content_y + g.content_h <= h - bottom);
            assert!(g.contains((g.w - 0.1, h - 0.1), h));
            assert!(!g.contains((g.w, h - 0.1), h));
        }
    }

    #[test]
    fn hit_geometry_tracks_the_visible_panel_even_mid_slide() {
        for p in [0.0, 0.15, 0.5, 0.85, 1.0] {
            let g = Geometry::new((411.0, 914.0), (0.0, 24.0, 0.0, 28.0), p);
            let right = p * g.w;
            assert!((g.revealed() - right).abs() < 0.001);
            assert!(!g.contains((right + 1.0, 465.0), 914.0));
            assert_eq!(g.contains((0.0, 465.0), 914.0), p > 0.0);
        }
    }

    #[test]
    fn open_then_close_does_not_jump_or_release_clicks_until_finished() {
        let start = Instant::now();
        let mid = start + Duration::from_millis(48);
        let mut s = State::default();
        s.open(start, true);
        assert_eq!(s.frame(start, true), Some(0.0));
        assert!(s.animating(start, true));
        let before = s.frame(mid, true).unwrap();
        s.close(mid, true);
        assert!(!s.is_open());
        assert_eq!(s.frame(mid, true), Some(before));
        assert!(s.animating(mid, true));
        assert!(s.frame(mid + Duration::from_millis(100), true).is_some());
        assert_eq!(s.frame(mid + Duration::from_millis(200), true), None);
        assert!(!s.animating(mid + Duration::from_millis(200), true));
    }

    #[test]
    fn inline_shelf_overflow_accepts_only_one_horizontal_turn_per_drag() {
        let now = Instant::now();
        let mut s = State::default();
        s.open(now, false);
        assert_eq!(s.frame(now, false), Some(1.0));
        assert_eq!(s.layout_shelf(80.0, 252.0, 4), (0, 4, false));
        assert!(!s.in_shelf(90.0));
        assert_eq!(s.layout_shelf(80.0, 252.0, 11), (0, 3, true));
        assert!(s.in_shelf(90.0) && s.in_shelf(151.9) && !s.in_shelf(152.0));
        s.drag_from(false, false);
        s.drag(-85.0, 0.0, 48.0);
        s.drag_from(true, false);
        s.drag(0.0, 50.0, 48.0);
        s.drag(-85.0, 0.0, 48.0);
        assert_eq!(s.shelf_page.get(), 0);
        s.drag_from(true, false);
        s.drag(-47.0, 0.0, 48.0);
        assert_eq!(s.shelf_page.get(), 0);
        s.drag(-2.0, 0.0, 48.0);
        s.drag(90.0, 0.0, 48.0);
        assert_eq!(s.layout_shelf(80.0, 252.0, 11), (3, 3, true));
        s.turn(false);
        s.turn(false);
        assert_eq!(s.layout_shelf(80.0, 252.0, 11), (9, 3, true));
        s.toggle_shelf();
        assert!(!s.expanded && !s.in_shelf(90.0));
        s.close(now, false);
        assert_eq!(s.frame(now, false), None);
        s.open(now, false);
        assert!(s.expanded);
        assert_eq!(s.layout_shelf(80.0, 165.0, 4), (0, 2, true));
    }
}
