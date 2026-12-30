//! Layout in logical pixels. The desktop window scales this grid before drawing.
pub(crate) const HEADER: f32 = 64.0;
pub(crate) const GAP: f32 = 8.0;

/// The corners of a panel.
pub(crate) const CORNER: f32 = 8.0;
/// The smallest window: the rail, the narrowest page and the right panel side by side.
pub(crate) const SMALLEST: (f32, f32) = (800.0, 600.0);
/// The collapsed profile panel.
pub(crate) const RAIL: f32 = 72.0;
/// What a closed right panel leaves, to open it again.
pub(crate) const STRIP: f32 = 38.0;
/// The bar at the bottom: a low window has a lower one.
pub(crate) fn bar_height(window: f32) -> f32 {
    if window < 600.0 { 70.0 } else { 88.0 }
}
/// How narrow and how wide an open side panel gets.
pub(crate) const PANEL: (f32, f32) = (280.0, 420.0);
/// The page is never narrower: the side panels give way.
pub(crate) const PAGE: f32 = 416.0;
/// The space at a page's sides; Home has more.
pub(crate) const INSET: f32 = 24.0;
pub(crate) const HOME_INSET: f32 = 40.0;

#[derive(Clone, Copy)]
pub(crate) struct Desktop {
    pub left: f32,
    pub library: f32,
    pub detail: f32,
    pub right: f32,
    pub reopen: bool,
    pub height: f32,
    inset: f32,
}

impl Desktop {
    /// `widths`: what the player dragged each side panel to. It is only borrowed from when the
    /// window has no room, so a panel comes back to it by itself.
    pub fn new(w: f32, h: f32, home: bool, collapsed: bool, hidden: bool, widths: [Option<f32>; 2]) -> Self {
        // What the two side panels share.
        let room = w - 4.0 * GAP - PAGE;
        let wanted = |width: Option<f32>| width.unwrap_or(PANEL.0).round().clamp(PANEL.0, PANEL.1);
        let open = !hidden && room >= RAIL + PANEL.0;
        let least = if open { PANEL.0 } else { STRIP };
        let library = if collapsed || room < PANEL.0 + least {
            RAIL
        } else {
            wanted(widths[0]).min(room - least)
        };
        let right = if open { wanted(widths[1]).min(room - library) } else { 0.0 };
        Self {
            left: GAP,
            library,
            // Closed, the strip runs on to the window's edge.
            detail: w - 4.0 * GAP - library - if open { right } else { STRIP - GAP },
            right,
            reopen: !open,
            height: (h - HEADER).max(0.0),
            inset: if home { HOME_INSET } else { INSET },
        }
    }

    /// Move both dividers on the same frame. An actual window resize, change
    /// in right-rail mode or maximized layout does not borrow old geometry.
    pub(super) fn slide_library(self, from: Self, shown: f32) -> Option<Self> {
        if from.reopen != self.reopen || from.height != self.height
            || (from.right_end() - self.right_end()).abs() > 0.01
            || from.detail <= 0.0 || self.detail <= 0.0
        {
            return None;
        }
        let t = shown.clamp(0.0, 1.0);
        if t == 1.0 { return Some(self); }
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Some(Self {
            library: mix(from.library, self.library),
            detail: mix(from.detail, self.detail),
            right: mix(from.right, self.right),
            ..self
        })
    }

    /// A partly revealed panel uses the compact controls until there is room
    /// for the complete expanded header, filters and profile rows.
    pub(super) fn library_controls(mut self) -> Self {
        if self.library < PANEL.0 {
            self.library = RAIL;
        }
        self
    }

    /// Whether both side panels can be open at once.
    pub fn fits_both(self) -> bool {
        self.right_end() >= 3.0 * GAP + PAGE + 2.0 * PANEL.0
    }

    /// Where an open right panel ends.
    fn right_end(self) -> f32 {
        self.right_x() + if self.reopen { STRIP - GAP } else { self.right }
    }

    /// The width a side panel gets when its edge is dragged to `x`: None closes it.
    pub fn dragged(self, edge: usize, x: f32) -> Option<f32> {
        let width = if edge == 0 {
            x - self.left - GAP * 0.5
        } else {
            self.right_end() - x - GAP * 0.5
        };
        // Halfway between closed and the narrowest open panel it snaps.
        let closed = if edge == 0 { RAIL } else { STRIP };
        (width >= (closed + PANEL.0) * 0.5).then(|| width.clamp(PANEL.0, PANEL.1))
    }

    pub fn divider(self, (x, y): (f32, f32)) -> Option<usize> {
        if y < HEADER || y >= HEADER + self.height {
            return None;
        }
        let left = self.left + self.library;
        if self.detail > 0.0 && (left..left + GAP).contains(&x) {
            Some(0)
        } else if (self.right_x() - GAP..self.right_x()).contains(&x) {
            Some(1)
        } else {
            None
        }
    }

    pub fn page(self) -> (f32, f32, f32, f32) {
        (
            self.left + self.library + GAP + self.inset,
            HEADER,
            self.detail - self.inset * 2.0,
            self.height,
        )
    }

    pub fn right_x(self) -> f32 {
        self.left + self.library + self.detail + 2.0 * GAP
    }

    /// Expand across the centre, keeping the other pane and both stored widths untouched.
    pub fn maximize_library(mut self) -> Self {
        self.library += self.detail;
        self.detail = 0.0;
        self
    }
}

pub(crate) fn launch_width(w: f32, h: f32, _home: bool) -> f32 {
    if w < 640.0 || h < 276.0 || w <= h {
        return 0.0;
    }
    ((w - 26.0) / 2.85).clamp(240.0, 380.0)
}

/// The installed list and catalogue share a divider for drawing and swipe targeting.
#[derive(Clone, Copy)]
pub(crate) struct Lists {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub stacked: bool,
}

impl Lists {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        let stacked = w < 500.0 && h >= 216.0;
        let (width, height) = if stacked {
            (w, ((h - 16.0) * 0.5).floor())
        } else {
            (((w - 16.0) * 0.5).floor(), h)
        };
        Self {
            x,
            y,
            width,
            height,
            stacked,
        }
    }

    pub fn catalogue(self) -> (f32, f32) {
        if self.stacked {
            (self.x, self.y + self.height + 16.0)
        } else {
            (self.x + self.width + 16.0, self.y)
        }
    }

    pub fn list_at(self, at: (f32, f32)) -> Option<usize> {
        let (x, y) = self.catalogue();
        if at.0 < self.x || at.1 < self.y || at.0 > x + self.width || at.1 > y + self.height {
            return None;
        }
        Some(usize::from(if self.stacked {
            at.1 >= y - 8.0
        } else {
            at.0 >= x - 8.0
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_slide_reflows_page_and_preserves_safe_dividers_even_when_reversed() {
        for w in [800.0, 990.0, 1280.0, 1920.0] {
            let closed = Desktop::new(w, 760.0, true, true, false, [Some(420.0), Some(420.0)]);
            let open = Desktop::new(w, 760.0, true, false, false, [Some(420.0), Some(420.0)]);
            for j in 0..=20 {
                let t = j as f32 / 20.0;
                let frame = open.slide_library(closed, t).unwrap();
                assert!((RAIL..=open.library).contains(&frame.library));
                assert!((frame.right_end() - open.right_end()).abs() < 0.01);
                assert!(frame.detail >= PAGE - 0.01);
                assert_eq!(frame.divider((frame.left + frame.library + GAP * 0.5, HEADER + 20.0)), Some(0));
                assert!((frame.page().0 - frame.left - frame.library - GAP - HOME_INSET).abs() < 0.01);
                let controls = frame.library_controls();
                assert!(controls.library <= frame.library);
                assert!(controls.library == RAIL || controls.library >= PANEL.0);
                let reverse = closed.slide_library(frame, 0.0).unwrap();
                assert_eq!((reverse.library, reverse.detail, reverse.right),
                    (frame.library, frame.detail, frame.right));
            }
            let resized = Desktop::new(w + 20.0, 760.0, true, false, false, [None, None]);
            assert!(resized.slide_library(closed, 0.5).is_none());
        }
    }

    #[test]
    fn library_and_catalogue_keep_their_own_swipe_targets() {
        for (w, h) in [
            (296.0, 416.0),
            (358.0, 507.0),
            (426.0, 124.0),
            (606.0, 190.0),
            (982.0, 660.0),
        ] {
            let l = Lists::new(16.0, 90.0, w, h);
            let (x, y) = l.catalogue();
            assert!(l.width >= 200.0 && l.height >= 100.0);
            assert!(x + l.width <= 16.0 + w && y + l.height <= 90.0 + h);
            assert_eq!(l.list_at((17.0, 91.0)), Some(0));
            assert_eq!(l.list_at((x + 1.0, y + 1.0)), Some(1));
            assert_eq!(l.list_at((x, 89.0)), None);
        }
    }

    fn both(w: f32, widths: [Option<f32>; 2]) -> Desktop {
        Desktop::new(w, 720.0, true, false, false, widths)
    }

    #[test]
    fn maximized_library_replaces_centre_not_wardrobe_or_saved_width() {
        for (w, hidden) in [(800.0, true), (1440.0, false), (1920.0, true)] {
            let normal = Desktop::new(w, 720.0, false, false, hidden, [Some(382.0), Some(284.0)]);
            let full = normal.maximize_library();
            assert_eq!(full.library, normal.library + normal.detail);
            assert_eq!((full.detail, full.right, full.right_x()), (0.0, normal.right, normal.right_x()));
            assert_eq!(full.divider((normal.library + normal.left + 3.0, HEADER + 24.0)), None);
        }
    }

    #[test]
    fn the_page_keeps_its_width_and_the_panels_give_way() {
        // Window, profile panel, page, right panel.
        for (w, library, page, right) in [
            (800.0, RAIL, PAGE, 280.0),
            (1000.0, RAIL, 616.0, 280.0),
            (1008.0, 280.0, PAGE, 280.0),
            (1280.0, 280.0, 688.0, 280.0),
            (1366.0, 280.0, 774.0, 280.0),
            (1920.0, 280.0, 1328.0, 280.0),
        ] {
            let d = both(w, [None, None]);
            assert_eq!((d.library, d.detail, d.right), (library, page, right), "{w}");
            assert_eq!(d.fits_both(), w >= 1008.0);
            assert_eq!(Desktop::new(w, 720.0, true, false, true, [None, None]).fits_both(), w >= 1008.0);
        }
        for w in (800..3440).step_by(7).map(|w| w as f32) {
            for (collapsed, hidden) in [(false, false), (true, false), (false, true), (true, true)] {
                for widths in [[None, None], [Some(420.0), Some(420.0)], [Some(90.0), Some(9000.0)]] {
                    let d = Desktop::new(w, 720.0, false, collapsed, hidden, widths);
                    assert!(d.detail >= PAGE, "{w}");
                    assert_eq!(d.right_x() + if hidden { STRIP - GAP } else { d.right }, w - GAP);
                    assert_eq!(d.reopen, hidden);
                    assert!(d.library == RAIL || !collapsed && (PANEL.0..=PANEL.1).contains(&d.library));
                    let (x, y, width, height) = d.page();
                    assert!(x > d.left + d.library && x + width < d.right_x());
                    // Down to the panel's edge.
                    assert_eq!((y, y + height), (HEADER, 720.0));
                }
            }
        }
    }

    #[test]
    fn a_dragged_width_comes_back_when_there_is_room() {
        let mine = [Some(400.0), Some(350.0)];
        assert_eq!((both(1440.0, mine).library, both(1440.0, mine).right), (400.0, 350.0));
        assert_eq!(both(1008.0, mine).library, 280.0);
        assert_eq!(both(900.0, mine).library, RAIL);
        // The profile panel gives way before the right one closes.
        assert_eq!(Desktop::new(800.0, 600.0, true, false, true, mine).library, 314.0);
    }

    #[test]
    fn an_edge_can_be_dragged_and_closes_past_its_minimum() {
        let d = both(1440.0, [None, None]);
        assert_eq!(d.divider((d.left + d.library + 4.0, 100.0)), Some(0));
        assert_eq!(d.divider((d.right_x() - 4.0, 100.0)), Some(1));
        assert_eq!(d.divider((d.left + d.library + 4.0, 20.0)), None);
        assert_eq!(d.dragged(0, 8.0 + 330.0 + 4.0), Some(330.0));
        assert_eq!(d.dragged(1, 1432.0 - 330.0 - 4.0), Some(330.0));
        assert_eq!(d.dragged(0, 220.0), Some(280.0), "stays at its minimum first");
        assert_eq!((d.dragged(0, 120.0), d.dragged(1, 1380.0)), (None, None));
        // The rail and the strip open the same way.
        let closed = Desktop::new(1440.0, 720.0, true, true, true, [None, None]);
        assert_eq!(closed.divider((closed.left + RAIL + 4.0, 100.0)), Some(0));
        assert_eq!(closed.divider((closed.right_x() - 4.0, 100.0)), Some(1));
        assert_eq!(closed.dragged(1, 1432.0 - 300.0 - 4.0), Some(300.0));
    }

    #[test]
    fn launch_width_keeps_its_smallest_pane() {
        assert_eq!(launch_width(708.0, 341.0, false), 240.0);
    }

    #[test]
    fn launch_panel_reserves_space_for_the_library() {
        for (w, h) in [
            (724.0, 354.0),
            (734.0, 320.0),
            (812.0, 362.0),
            (1024.0, 748.0),
            (1366.0, 980.0),
        ] {
            let right = launch_width(w, h, true);
            assert!(right >= 224.0 && w - right >= 396.0);
            assert_eq!(right, launch_width(w, h, false));
        }
        assert_eq!(launch_width(390.0, 740.0, true), 0.0);
        assert_eq!(launch_width(844.0, 230.0, true), 0.0);
    }
}
