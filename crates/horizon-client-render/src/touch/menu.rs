//! Meridian: what a finger does in an inventory. The game replays the events as mouse input, so a
//! tap clicks, a drag carries a stack, a long press right-clicks (take half, place one) and, on the
//! creative item grid, a vertical drag scrolls. No game state or window in here: data in, events out.
use std::time::{Duration, Instant};

/// A finger held this long without moving right-clicks.
const LONG_PRESS: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuButton {
    Left,
    Right,
}

/// One mouse event for the game to replay, in the surface's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuEvent {
    Move([f64; 2]),
    Press(MenuButton),
    Release(MenuButton),
    /// Scroll by the finger's own vertical movement.
    Wheel(f64),
}

#[derive(Clone, Copy, Debug, Default)]
enum State {
    #[default]
    Idle,
    /// Down, not yet a tap, drag, scroll or long press.
    Pending {
        id: u64,
        start: [f64; 2],
        since: Instant,
        slop: f64,
        may_scroll: bool,
        long_press: bool,
    },
    /// Dragging with the left button held.
    Pressed {
        id: u64,
    },
    Scrolling {
        id: u64,
        last_y: f64,
    },
    /// Already acted (a long press): its moves and lift do nothing.
    Spent {
        id: u64,
    },
}

/// The one finger an inventory follows at a time.
#[derive(Default)]
pub struct MenuFinger {
    state: State,
}

impl MenuFinger {
    /// A finger lands at `at`. `slop` is how far it may move and still be a tap or a long press;
    /// `may_scroll` says it landed on the creative item grid with nothing carried. The caller moves
    /// the cursor to `at` first. A second finger is ignored.
    pub fn down(
        &mut self,
        id: u64,
        at: [f64; 2],
        now: Instant,
        slop: f64,
        may_scroll: bool,
    ) -> Vec<MenuEvent> {
        if matches!(self.state, State::Idle) {
            self.state = State::Pending {
                id,
                start: at,
                since: now,
                slop,
                may_scroll,
                long_press: true,
            };
        }
        Vec::new()
    }

    /// Like [`Self::down`] for menus and lists outside inventories: never fires a long-press
    /// right-click, only tap, drag, or vertical scroll.
    pub fn down_plain(
        &mut self,
        id: u64,
        at: [f64; 2],
        slop: f64,
        may_scroll: bool,
    ) -> Vec<MenuEvent> {
        if matches!(self.state, State::Idle) {
            self.state = State::Pending {
                id,
                start: at,
                since: Instant::now(),
                slop,
                may_scroll,
                long_press: false,
            };
        }
        Vec::new()
    }

    pub fn moved(&mut self, id: u64, at: [f64; 2], _now: Instant) -> Vec<MenuEvent> {
        match self.state {
            State::Pending {
                id: own,
                start,
                slop,
                may_scroll,
                ..
            } if own == id && (at[0] - start[0]).hypot(at[1] - start[1]) > slop => {
                if may_scroll && (at[1] - start[1]).abs() > (at[0] - start[0]).abs() {
                    self.state = State::Scrolling { id, last_y: at[1] };
                    vec![MenuEvent::Wheel(at[1] - start[1])]
                } else {
                    self.state = State::Pressed { id };
                    vec![
                        MenuEvent::Move(start),
                        MenuEvent::Press(MenuButton::Left),
                        MenuEvent::Move(at),
                    ]
                }
            }
            State::Pressed { id: own } if own == id => vec![MenuEvent::Move(at)],
            State::Scrolling { id: own, last_y } if own == id => {
                self.state = State::Scrolling { id, last_y: at[1] };
                vec![MenuEvent::Wheel(at[1] - last_y)]
            }
            _ => Vec::new(),
        }
    }

    pub fn up(&mut self, id: u64, at: [f64; 2], _now: Instant) -> Vec<MenuEvent> {
        let events = match self.state {
            State::Pending { id: own, .. } if own == id => {
                vec![
                    MenuEvent::Press(MenuButton::Left),
                    MenuEvent::Release(MenuButton::Left),
                ]
            }
            State::Pressed { id: own } if own == id => {
                vec![MenuEvent::Move(at), MenuEvent::Release(MenuButton::Left)]
            }
            State::Scrolling { id: own, .. } | State::Spent { id: own } if own == id => Vec::new(),
            _ => return Vec::new(),
        };
        self.state = State::Idle;
        events
    }

    /// Cancels `id` without clicking if still pending; releases Left if a drag had started.
    pub fn cancel(&mut self, id: u64) -> Vec<MenuEvent> {
        let events = match self.state {
            State::Pressed { id: own } if own == id => vec![MenuEvent::Release(MenuButton::Left)],
            State::Pending { id: own, .. }
            | State::Scrolling { id: own, .. }
            | State::Spent { id: own }
                if own == id =>
            {
                Vec::new()
            }
            _ => return Vec::new(),
        };
        self.state = State::Idle;
        events
    }

    /// Fires the long press once the finger has held still long enough.
    pub fn tick(&mut self, now: Instant) -> Vec<MenuEvent> {
        match self.state {
            State::Pending {
                id,
                since,
                long_press: true,
                ..
            } if now.duration_since(since) >= LONG_PRESS => {
                self.state = State::Spent { id };
                vec![
                    MenuEvent::Press(MenuButton::Right),
                    MenuEvent::Release(MenuButton::Right),
                ]
            }
            _ => Vec::new(),
        }
    }

    /// Whether this finger belongs to the menu gesture, so the game keeps its events.
    pub fn owns(&self, id: u64) -> bool {
        match self.state {
            State::Idle => false,
            State::Pending { id: own, .. }
            | State::Pressed { id: own }
            | State::Scrolling { id: own, .. }
            | State::Spent { id: own } => own == id,
        }
    }

    /// Some finger has the menu: another one landing is ignored.
    pub fn busy(&self) -> bool {
        !matches!(self.state, State::Idle)
    }

    /// A long press may still fire: the game keeps ticking.
    pub fn pending(&self) -> bool {
        matches!(
            self.state,
            State::Pending {
                long_press: true,
                ..
            }
        )
    }

    /// Drops the finger without any event (the screen closed).
    pub fn reset(&mut self) {
        self.state = State::Idle;
    }
}

/// Whether `gui` (GUI pixels) lands on the right-edge scrollbar column of any registered
/// scroll area (with a slightly wider touch target so intentional scrollbar drags still grab
/// the thumb instead of scrolling in reverse).
pub fn on_scrollbar(areas: &[crate::gamepad::ScrollArea], gui: (f32, f32)) -> bool {
    areas.iter().any(|area| {
        let [x, y, w, h] = area.rect;
        let right = x + w;
        let bar_left = (right - 10.0).max(x);
        gui.0 >= bar_left && gui.0 <= right + 4.0 && gui.1 >= y && gui.1 < y + h
    })
}

/// Adds `delta` GUI pixels to `carry` and drains whole steps of `step_px` (positive or negative).
pub fn take_scroll_steps(carry: &mut f64, delta: f64, step_px: f64) -> i32 {
    if step_px <= 0.0 {
        return 0;
    }
    *carry += delta;
    let steps = (*carry / step_px).trunc() as i32;
    if steps != 0 {
        *carry -= f64::from(steps) * step_px;
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::MenuButton::*;
    use super::MenuEvent::*;
    use super::*;

    const SLOP: f64 = 20.0;

    fn ms(base: Instant, n: u64) -> Instant {
        base + Duration::from_millis(n)
    }

    #[test]
    fn a_tap_clicks_left() {
        let (t, mut f) = (Instant::now(), MenuFinger::default());
        assert!(f.down(1, [50.0, 60.0], t, SLOP, false).is_empty());
        assert!(f.pending() && f.owns(1) && !f.owns(2));
        assert!(f.moved(1, [55.0, 62.0], ms(t, 50)).is_empty());
        assert_eq!(
            f.up(1, [55.0, 62.0], ms(t, 80)),
            [Press(Left), Release(Left)]
        );
        assert!(!f.owns(1) && !f.pending());
    }

    #[test]
    fn a_long_press_right_clicks_once_and_spends_the_finger() {
        let (t, mut f) = (Instant::now(), MenuFinger::default());
        f.down(1, [0.0; 2], t, SLOP, false);
        assert!(f.tick(ms(t, 399)).is_empty() && f.pending());
        assert_eq!(f.tick(ms(t, 400)), [Press(Right), Release(Right)]);
        assert!(!f.pending() && f.owns(1));
        assert!(f.tick(ms(t, 900)).is_empty());
        assert!(f.moved(1, [300.0, 0.0], ms(t, 950)).is_empty());
        assert!(f.up(1, [300.0, 0.0], ms(t, 1000)).is_empty());
        assert!(!f.owns(1));
    }

    #[test]
    fn a_drag_presses_where_it_started_and_releases_where_it_lifts() {
        let (t, mut f) = (Instant::now(), MenuFinger::default());
        f.down(1, [10.0, 10.0], t, SLOP, false);
        assert_eq!(
            f.moved(1, [40.0, 10.0], ms(t, 30)),
            [Move([10.0, 10.0]), Press(Left), Move([40.0, 10.0])]
        );
        assert!(!f.pending());
        assert_eq!(f.moved(1, [90.0, 20.0], ms(t, 60)), [Move([90.0, 20.0])]);
        assert!(f.tick(ms(t, 2000)).is_empty());
        assert_eq!(
            f.up(1, [100.0, 30.0], ms(t, 90)),
            [Move([100.0, 30.0]), Release(Left)]
        );
    }

    #[test]
    fn a_vertical_drag_on_the_grid_scrolls_with_the_fingers_sign() {
        let (t, mut f) = (Instant::now(), MenuFinger::default());
        f.down(1, [10.0, 100.0], t, SLOP, true);
        assert_eq!(f.moved(1, [12.0, 70.0], ms(t, 30)), [Wheel(-30.0)]);
        assert_eq!(f.moved(1, [12.0, 50.0], ms(t, 60)), [Wheel(-20.0)]);
        assert_eq!(f.moved(1, [12.0, 60.0], ms(t, 90)), [Wheel(10.0)]);
        assert!(f.up(1, [12.0, 60.0], ms(t, 120)).is_empty());
        // A sideways drag on the grid is still a drag, and without the grid so is a vertical one.
        f.down(2, [10.0, 100.0], t, SLOP, true);
        assert_eq!(f.moved(2, [60.0, 100.0], ms(t, 30))[1], Press(Left));
        f.up(2, [60.0, 100.0], ms(t, 40));
        f.down(3, [10.0, 100.0], t, SLOP, false);
        assert_eq!(f.moved(3, [10.0, 40.0], ms(t, 30))[1], Press(Left));
    }

    #[test]
    fn other_fingers_never_press_or_release() {
        let (t, mut f) = (Instant::now(), MenuFinger::default());
        assert!(f.up(9, [0.0; 2], t).is_empty());
        f.down(1, [0.0; 2], t, SLOP, false);
        assert!(f.down(2, [5.0, 5.0], t, SLOP, false).is_empty());
        assert!(f.moved(2, [99.0, 99.0], ms(t, 10)).is_empty());
        assert!(f.up(2, [99.0, 99.0], ms(t, 20)).is_empty());
        assert!(f.owns(1) && !f.owns(2));
        f.moved(1, [50.0, 0.0], ms(t, 30));
        assert!(f.up(2, [99.0, 99.0], ms(t, 40)).is_empty());
        assert_eq!(f.up(1, [50.0, 0.0], ms(t, 50))[1], Release(Left));
        f.reset();
        assert!(!f.owns(1));
    }

    #[test]
    fn down_plain_taps_scrolls_and_never_long_presses() {
        let mut f = MenuFinger::default();
        assert!(f.down_plain(1, [20.0, 20.0], SLOP, true).is_empty());
        assert!(!f.pending(), "plain menus do not schedule long-press ticks");
        assert!(f.tick(Instant::now() + Duration::from_secs(2)).is_empty());
        assert_eq!(
            f.up(1, [20.0, 20.0], Instant::now()),
            [Press(Left), Release(Left)]
        );

        // Vertical drag past slop scrolls cleanly.
        assert!(f.down_plain(2, [50.0, 100.0], SLOP, true).is_empty());
        assert_eq!(f.moved(2, [50.0, 60.0], Instant::now()), [Wheel(-40.0)]);
        assert!(f.up(2, [50.0, 60.0], Instant::now()).is_empty());

        // Horizontal drag (e.g. a slider) presses and drags Left instead of scrolling.
        assert!(f.down_plain(3, [50.0, 100.0], SLOP, true).is_empty());
        assert_eq!(
            f.moved(3, [90.0, 100.0], Instant::now()),
            [Move([50.0, 100.0]), Press(Left), Move([90.0, 100.0])]
        );
        assert_eq!(
            f.up(3, [100.0, 100.0], Instant::now()),
            [Move([100.0, 100.0]), Release(Left)]
        );
    }

    #[test]
    fn cancel_never_clicks_and_releases_active_drag() {
        let mut f = MenuFinger::default();
        f.down_plain(1, [10.0, 10.0], SLOP, true);
        assert!(f.cancel(1).is_empty());
        assert!(!f.busy());

        f.down_plain(2, [10.0, 10.0], SLOP, false);
        f.moved(2, [50.0, 10.0], Instant::now());
        assert_eq!(f.cancel(2), [Release(Left)]);
        assert!(!f.busy());

        f.down_plain(3, [10.0, 100.0], SLOP, true);
        f.moved(3, [10.0, 50.0], Instant::now());
        assert!(f.cancel(3).is_empty());
        assert!(!f.busy());
    }

    #[test]
    fn on_scrollbar_only_matches_right_edge_strip() {
        let areas = [crate::gamepad::ScrollArea {
            rect: [40.0, 32.0, 260.0, 180.0],
            amount: 0.0,
            up: false,
            down: true,
        }];
        assert!(!on_scrollbar(&areas, (160.0, 100.0)));
        assert!(on_scrollbar(&areas, (295.0, 100.0)));
        assert!(on_scrollbar(&areas, (300.0, 100.0)));
        assert!(!on_scrollbar(&areas, (295.0, 250.0)));
    }

    #[test]
    fn take_scroll_steps_accumulates_fractional_deltas_symmetrically() {
        let mut carry = 0.0;
        assert_eq!(take_scroll_steps(&mut carry, -4.5, 9.0), 0);
        assert_eq!(take_scroll_steps(&mut carry, -4.5, 9.0), -1);
        assert_eq!(take_scroll_steps(&mut carry, 5.0, 9.0), 0);
        assert_eq!(take_scroll_steps(&mut carry, 14.0, 9.0), 2);
    }
}
