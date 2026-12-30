//! Safe-area layout, motion, and input ownership for Android's informational sheets.
//! The caller owns each sheet's content, actions and navigation.

use std::{cell::Cell, time::Instant};

pub(super) const TAP: f32 = 48.0;
const TOP_ROOM: f32 = 8.0;
const TOOLBAR: f32 = 72.0;
const GRIP: f32 = 24.0;
const SHOW: f32 = 0.26;
const HIDE: f32 = 0.20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Health,
    Language,
    ModDetails,
    GameLog,
}

impl Kind {
    // Language tracks rows; the log tracks pixels backwards from its newest line.
    fn owns_scroll(self) -> bool {
        matches!(self, Self::Language | Self::GameLog)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

impl Rect {
    pub(super) fn bottom(self) -> f32 {
        self.y + self.h
    }

    fn contains(self, (x, y): (f32, f32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.bottom()).contains(&y)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub(super) window: (f32, f32),
    pub(super) header: Rect,
    pub(super) body: Rect,
    pub(super) footer: Rect,
}

impl Layout {
    pub(super) fn new(
        (w, h): (f32, f32),
        (left, top, right, bottom): (f32, f32, f32, f32),
        body: f32,
        min_body: f32,
        footer: f32,
    ) -> Option<Self> {
        let inset = if w < 340.0 { 12.0 } else { 16.0 };
        let x = left + inset;
        let inner_w = w - right - inset - x;
        let bottom = h - bottom;
        let available = bottom - top - TOP_ROOM;
        if w >= h || inner_w < 152.0 || available < TOOLBAR + min_body + footer {
            return None;
        }
        let panel_h = (TOOLBAR + body + footer).min(available);
        let panel_y = bottom - panel_h;
        let header = Rect {
            x,
            y: panel_y + GRIP,
            w: inner_w,
            h: TAP,
        };
        let footer = Rect {
            x,
            y: bottom - footer,
            w: inner_w,
            h: footer,
        };
        let body = Rect {
            x,
            y: header.bottom(),
            w: inner_w,
            h: footer.y - header.bottom(),
        };
        Some(Self {
            window: (w, h),
            header,
            body,
            footer,
        })
    }

    /// This is already the visible Android viewport. Do not subtract the IME again.
    /// Give the log a stable working height even when a filter matches only one line.
    pub(super) fn game_log(
        window: (f32, f32),
        insets: (f32, f32, f32, f32),
        search: bool,
    ) -> Option<Self> {
        let mut g = Self::new(window, insets, window.1 * 0.67, 18.0, 12.0)?;
        let (_, _, copy, input) = g.log_controls();
        // Reserve the same minimum in both states so opening the filter alone
        // cannot switch from a sheet to a centered dialog.
        if input.bottom() + 8.0 + 8.0 + 18.0 > g.footer.y {
            return None;
        }
        g.body.y = if search { input.bottom() } else { copy.bottom() } + 8.0;
        g.body.h = g.footer.y - g.body.y;
        Some(g)
    }

    /// Only the log lines belong to the scrolling body. The toolbar stays fixed,
    /// and wraps its two actions on very narrow phones instead of shrinking taps.
    pub(super) fn log_controls(self) -> (Rect, Rect, Rect, Rect) {
        let h = self.header;
        let right = h.x + h.w;
        let wrap = h.w < TAP * 5.0 + 8.0;
        let levels = Rect {
            x: h.x,
            y: h.bottom() + 8.0,
            w: if wrap { h.w } else { h.w - TAP * 2.0 - 8.0 },
            h: TAP,
        };
        let copy = Rect {
            x: right - TAP,
            y: if wrap { levels.bottom() } else { levels.y },
            w: TAP,
            h: TAP,
        };
        let search = Rect { x: copy.x - TAP, ..copy };
        let input = Rect { y: copy.bottom() + 8.0, ..h };
        (levels, search, copy, input)
    }

    pub(super) fn top(self) -> f32 {
        self.header.y - GRIP
    }

    fn grip(self) -> Rect {
        Rect {
            x: 0.0,
            y: self.top(),
            w: self.window.0,
            h: GRIP,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub(super) kind: Kind,
    pub(super) layout: Layout,
    pub(super) shown: f32,
    pub(super) opening: bool,
}

impl Frame {
    pub(super) fn actionable(self) -> bool {
        self.opening && self.shown >= 1.0
    }

    pub(super) fn travel(self) -> f32 {
        (1.0 - self.shown) * (self.layout.window.1 - self.layout.top())
    }

    pub(super) fn outside(self, at: (f32, f32)) -> bool {
        at.1 < self.layout.top() + self.travel()
    }
}

#[derive(Clone, Copy)]
struct Transition {
    kind: Kind,
    opening: bool,
    from: f32,
    since: Instant,
}

impl Transition {
    fn sample(self, now: Instant, animate: bool) -> f32 {
        let to = if self.opening { 1.0 } else { 0.0 };
        if !animate {
            return to;
        }
        let seconds = if self.opening { SHOW } else { HIDE };
        let t = (now.saturating_duration_since(self.since).as_secs_f32() / seconds).clamp(0.0, 1.0);
        let eased = if self.opening {
            1.0 - (1.0 - t).powi(3)
        } else {
            t.powi(2)
        };
        self.from + (to - self.from) * eased
    }
}

enum Drag {
    Grip {
        vertical: Option<bool>,
        distance: f32,
    },
    Body {
        vertical: Option<bool>,
    },
}

#[derive(Default)]
pub(super) struct State {
    transition: Cell<Option<Transition>>,
    frame: Cell<Option<Frame>>,
    offset: Cell<f32>,
    drag: Option<Drag>,
}

impl State {
    pub(super) fn frame(&self) -> Option<Frame> {
        self.frame.get()
    }

    pub(super) fn reset(&self) {
        self.transition.set(None);
        self.frame.set(None);
        self.offset.set(0.0);
    }

    pub(super) fn layout(
        &self,
        requested: Option<Kind>,
        allowed: bool,
        now: Instant,
        animate: bool,
        geometry: impl FnOnce(Kind) -> Option<Layout>,
    ) -> Option<Frame> {
        let previous = self.transition.get();
        let Some(kind) = requested.or(previous.map(|t| t.kind)).filter(|_| allowed) else {
            self.reset();
            return None;
        };
        let Some(layout) = geometry(kind) else {
            self.reset();
            return None;
        };
        let opening = requested.is_some();
        let changed = previous.is_none_or(|t| t.kind != kind || t.opening != opening);
        let transition = if changed {
            if opening && previous.is_none_or(|t| t.kind != kind) {
                self.offset.set(0.0);
            }
            let from = previous
                .filter(|t| t.kind == kind)
                .map_or(0.0, |t| t.sample(now, animate));
            Transition {
                kind,
                opening,
                from,
                since: now,
            }
        } else {
            previous.unwrap()
        };
        let shown = transition.sample(now, animate);
        if !opening && shown <= 0.0 {
            self.reset();
            return None;
        }
        let frame = Frame {
            kind,
            opening,
            layout,
            shown,
        };
        self.transition.set(Some(transition));
        self.frame.set(Some(frame));
        Some(frame)
    }

    pub(super) fn animating(&self, now: Instant, enabled: bool) -> bool {
        enabled
            && self
                .transition
                .get()
                .is_some_and(|t| t.sample(now, true) != if t.opening { 1.0 } else { 0.0 })
    }

    pub(super) fn offset(&self, limit: f32) -> f32 {
        let offset = self.offset.get().clamp(0.0, limit.max(0.0));
        self.offset.set(offset);
        offset
    }

    pub(super) fn wheel(&self, at: (f32, f32), dy: f32, limit: f32) -> bool {
        let Some(frame) = self
            .frame()
            .filter(|f| f.actionable() && f.layout.body.contains(at))
        else {
            return false;
        };
        if !frame.kind.owns_scroll() {
            self.offset
                .set((self.offset.get() - dy).clamp(0.0, limit.max(0.0)));
        }
        frame.kind.owns_scroll()
    }

    pub(super) fn drag_from(&mut self, at: (f32, f32)) {
        self.drag = self.frame().filter(|f| f.actionable()).and_then(|f| {
            if f.layout.grip().contains(at) {
                Some(Drag::Grip {
                    vertical: None,
                    distance: 0.0,
                })
            } else if f.layout.body.contains(at) {
                Some(Drag::Body { vertical: None })
            } else {
                None
            }
        });
    }

    /// Whether the grip dismisses; whether the content owner should scroll its own rows.
    pub(super) fn drag(&mut self, dx: f32, dy: f32, limit: f32) -> (bool, bool) {
        let Some(frame) = self.frame().filter(|f| f.actionable()) else {
            return (false, false);
        };
        if dx == 0.0 && dy == 0.0 {
            return (false, false);
        }
        match &mut self.drag {
            Some(Drag::Grip { vertical, distance }) => {
                if *vertical.get_or_insert(dy.abs() > dx.abs()) {
                    *distance = (*distance + dy).max(0.0);
                    if *distance >= TAP {
                        self.drag = None;
                        return (true, false);
                    }
                }
            }
            Some(Drag::Body { vertical }) => {
                if *vertical.get_or_insert(dy.abs() > dx.abs()) {
                    if frame.kind.owns_scroll() {
                        return (false, true);
                    }
                    self.offset
                        .set((self.offset.get() - dy).clamp(0.0, limit.max(0.0)));
                }
            }
            _ => {}
        }
        (false, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sized(w: f32, h: f32) -> Option<Layout> {
        Layout::new((w, h), (5.0, 24.0, 8.0, 28.0), 230.0, 46.0, 64.0)
    }

    #[test]
    fn bottom_pinning_reserves_safe_area_and_compact_body_space() {
        for (w, h) in [
            (411.0, 914.0),
            (320.0, 465.0),
            (260.0, 280.0),
            (800.0, 1200.0),
        ] {
            let g = sized(w, h).unwrap();
            assert!(g.top() >= 24.0 + TOP_ROOM);
            assert_eq!(g.footer.bottom(), h - 28.0);
            assert_eq!(g.header.h, TAP);
            assert_eq!(g.body.y, g.header.bottom());
            assert_eq!(g.body.bottom(), g.footer.y);
            assert!(g.body.h >= 46.0 && g.body.h <= 230.0);
            assert!(g.body.x >= 17.0 && g.body.x + g.body.w <= w - 20.0);
        }
        assert!(sized(800.0, 411.0).is_none());
    }

    #[test]
    fn game_log_pins_done_and_keeps_find_above_the_ime() {
        let safe = (0.0, 24.0, 0.0, 28.0);
        let full = Layout::game_log((416.0, 924.0), safe, false).unwrap();
        let search = Layout::game_log((416.0, 924.0), safe, true).unwrap();
        assert_eq!(full.top(), search.top());
        assert_eq!(full.footer.bottom(), 896.0);
        assert_eq!(full.header.bottom(), search.header.bottom());
        // Unresized A32 QA viewport: the observed keyboard starts at 542.
        assert!(search.body.y + 8.0 + 18.0 <= 542.0);
        assert!(search.body.h < full.body.h);
        let lifted = Layout::game_log((416.0, 542.0), (0.0, 24.0, 0.0, 0.0), true).unwrap();
        assert_eq!(lifted.footer.bottom(), 542.0, "never charge an IME inset twice");
        assert!(lifted.body.h > 200.0);
        assert!(Layout::game_log((914.0, 411.0), safe, true).is_none());
        assert!(Layout::game_log((210.0, 230.0), safe, true).is_none());
    }

    #[test]
    fn game_log_toolbar_wraps_and_only_lines_delegate_scroll() {
        for width in [240.0, 260.0, 320.0, 411.0, 840.0] {
            let mut st = State::default();
            let g = Layout::game_log((width, 920.0), (3.0, 24.0, 6.0, 22.0), true).unwrap();
            let (levels, search, copy, field) = g.log_controls();
            assert!(levels.w >= 3.0 * TAP && levels.h == TAP);
            assert!(levels.x + levels.w <= search.x || levels.bottom() <= search.y);
            assert!(search.x + TAP <= copy.x && copy.x + TAP <= width - 6.0);
            assert!(copy.bottom() <= field.y && field.bottom() <= g.body.y);
            st.layout(Some(Kind::GameLog), true, Instant::now(), false, |_| Some(g));
            for r in [g.header, levels, search, copy, field, g.footer] {
                let at = (r.x + 2.0, r.y + 2.0);
                st.drag_from(at);
                assert_eq!(st.drag(0.0, 70.0, 120.0), (false, false));
                assert!(!st.wheel(at, 60.0, 120.0));
            }
            let lines = (g.body.x + 8.0, g.body.y + 20.0);
            st.drag_from(lines);
            assert_eq!(st.drag(0.0, 70.0, 120.0), (false, true));
            assert!(st.wheel(lines, 60.0, 120.0));
            assert_eq!(st.offset(120.0), 0.0, "only the log owns the tail offset");
            st.drag_from((g.header.x, g.top() + 12.0));
            assert_eq!(st.drag(0.0, TAP, 120.0), (true, false));
        }
    }

    #[test]
    fn mod_details_scrolls_inside_without_moving_its_header() {
        let mut st = State::default();
        let now = Instant::now();
        let g = sized(411.0, 914.0).unwrap();
        let frame = st.layout(Some(Kind::ModDetails), true, now, false, |_| Some(g)).unwrap();
        let at = (g.body.x + 1.0, g.body.y + 1.0);
        assert!(frame.actionable());
        assert!(!st.wheel(at, -50.0, 80.0));
        assert_eq!(st.offset(80.0), 50.0);
        st.drag_from(at);
        assert_eq!(st.drag(0.0, -75.0, 80.0), (false, false));
        assert_eq!(st.offset(80.0), 80.0);
        assert_eq!(st.frame().unwrap().layout.header.y, g.header.y);
        st.drag_from((g.header.x, g.top() + 8.0));
        assert_eq!(st.drag(0.0, 50.0, 80.0), (true, false));
    }

    #[test]
    fn opening_and_closing_keep_the_sheet_anchored_without_a_click_through() {
        let st = State::default();
        let now = Instant::now();
        let layout = |_: Kind| sized(411.0, 914.0);
        let first = st
            .layout(Some(Kind::Health), true, now, true, layout)
            .unwrap();
        assert!(!first.actionable());
        assert_eq!(first.layout.top() + first.travel(), first.layout.window.1);
        let middle = now + Duration::from_millis(60);
        let opening = st
            .layout(Some(Kind::Health), true, middle, true, layout)
            .unwrap();
        assert!(st.animating(middle, true) && !opening.actionable());
        let closing = st.layout(None, true, middle, true, layout).unwrap();
        assert_eq!(closing.travel(), opening.travel(), "reverse without a jump");
        assert!(!closing.actionable() && closing.outside((32.0, 80.0)));
        assert!(
            st.layout(
                None,
                true,
                middle + Duration::from_millis(250),
                true,
                layout
            )
            .is_none()
        );
        let still = st
            .layout(Some(Kind::Health), true, middle, false, layout)
            .unwrap();
        assert!(still.actionable());
        assert!(!st.animating(middle, false));
        assert!(st.layout(None, true, middle, false, layout).is_none());
    }

    #[test]
    fn only_vertical_grip_dismisses_and_only_body_scrolls() {
        let mut st = State::default();
        let frame = st
            .layout(Some(Kind::Health), true, Instant::now(), false, |_| {
                sized(320.0, 465.0)
            })
            .unwrap();
        let g = frame.layout;
        let grip = (g.body.x, g.top() + 12.0);
        let body = (g.body.x + 1.0, g.body.y + 12.0);
        st.drag_from((5.0, 5.0));
        assert_eq!(st.drag(0.0, 100.0, 60.0), (false, false));
        st.drag_from(grip);
        assert_eq!(st.drag(19.0, 8.0, 60.0), (false, false));
        assert_eq!(st.drag(0.0, 100.0, 60.0), (false, false));
        st.drag_from(grip);
        assert_eq!(st.drag(0.0, 47.0, 60.0), (false, false));
        assert_eq!(st.drag(0.0, 1.0, 60.0), (true, false));
        st.drag_from(body);
        st.drag(0.0, -999.0, 60.0);
        assert_eq!(st.offset(60.0), 60.0);
        st.drag(0.0, 999.0, 60.0);
        assert_eq!(st.offset(60.0), 0.0);
        st.wheel(grip, -15.0, 60.0);
        assert_eq!(st.offset(60.0), 0.0);
        st.wheel(body, -15.0, 60.0);
        assert_eq!(st.offset(60.0), 15.0);
        st.layout(Some(Kind::Language), true, Instant::now(), false, |_| {
            Some(g)
        });
        assert_eq!(st.offset(60.0), 0.0);
        st.drag_from(body);
        assert_eq!(st.drag(0.0, -42.0, 60.0), (false, true));
        assert!(st.wheel(body, -80.0, 60.0));
        st.layout(None, false, Instant::now(), false, |_| Some(g));
        assert!(st.frame().is_none());
    }
}
