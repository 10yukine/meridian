//! Layout in logical pixels. The desktop window scales this grid before drawing.
pub(crate) const HEADER: f32 = 64.0;
pub(crate) const GAP: f32 = 8.0;

#[derive(Clone, Copy)]
pub(crate) struct Desktop {
    pub left: f32,
    pub library: f32,
    pub detail: f32,
    pub right: f32,
    pub reopen: bool,
    pub height: f32,
}

impl Desktop {
    pub fn new(w: f32, h: f32, _home: bool) -> Self {
        let width = w;
        let left = GAP;
        let wardrobe = width >= 867.0 && h >= 400.0;
        let library = if width < 780.0 {
            52.0
        } else if wardrobe {
            (width - 32.0 - 420.0 - 215.0).clamp(200.0, 260.0)
        } else {
            (width - 24.0 - 420.0).clamp(200.0, 260.0)
        };
        let right = if wardrobe {
            (width - 32.0 - library - 420.0).clamp(215.0, 280.0)
        } else {
            0.0
        };
        let detail = width - library - right - if right > 0.0 { 4.0 * GAP } else { 3.0 * GAP };
        Self {
            left,
            library,
            detail,
            right,
            reopen: false,
            height: (h - HEADER - GAP).max(0.0),
        }
    }

    pub fn panels(&mut self, collapsed: bool, hidden: bool) {
        if collapsed && self.library >= 100.0 {
            self.detail += self.library - 72.0;
            self.library = 72.0;
        }
        self.reopen = hidden && self.right > 0.0;
        if self.reopen {
            self.detail += self.right - 38.0;
            self.right = 0.0;
        }
    }

    pub fn resize(&mut self, requested: [Option<f32>; 2]) {
        let total = self.library + self.detail + self.right;
        if self.library >= 100.0 || self.right > 0.0 {
            let min_right = if self.right > 0.0 { 215.0 } else { 0.0 };
            if self.library >= 100.0 && let Some(left) = requested[0] {
                self.library = left
                    .round()
                    .clamp(200.0, (total - min_right - 420.0).clamp(200.0, 400.0));
            }
            if self.right > 0.0 {
                self.right = requested[1]
                    .unwrap_or(self.right)
                    .round()
                    .clamp(215.0, (total - self.library - 420.0).clamp(215.0, 420.0));
            }
            self.detail = total - self.library - self.right;
        }
    }

    pub fn divider(self, (x, y): (f32, f32)) -> Option<usize> {
        if y < HEADER || y >= HEADER + self.height {
            return None;
        }
        let left = self.left + self.library;
        if self.library >= 100.0 && (left..left + GAP).contains(&x) {
            Some(0)
        } else if self.right > 0.0 && (self.right_x() - GAP..self.right_x()).contains(&x) {
            Some(1)
        } else {
            None
        }
    }

    pub fn page(self) -> (f32, f32, f32, f32) {
        let inset = if self.detail < 600.0 { 16.0 } else { 28.0 };
        (
            self.left + self.library + GAP + inset,
            HEADER,
            self.detail - inset * 2.0,
            self.height - 10.0,
        )
    }

    pub fn right_x(self) -> f32 {
        self.left + self.library + self.detail + 2.0 * GAP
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

    #[test]
    fn dragging_dividers_preserves_the_center_and_total_width() {
        for w in [860.0, 1024.0, 1366.0, 2560.0] {
            let mut d = Desktop::new(w, 720.0, true);
            let end = d.right_x() + d.right;
            d.resize([Some(400.0), Some(420.0)]);
            assert!(d.page().2 >= 388.0);
            assert_eq!(end, d.right_x() + d.right);
            assert_eq!(d.divider((d.left + d.library + 4.0, 100.0)), Some(0));
            if w < 867.0 {
                assert_eq!(d.right, 0.0);
            }
        }
    }

    #[test]
    fn collapsing_panels_returns_space_to_the_page() {
        for w in [1024.0, 1920.0, 3440.0] {
            let open = Desktop::new(w, 720.0, true);
            assert_eq!(open.right_x() + open.right, w - GAP);
            let mut d = open;
            d.panels(true, true);
            d.resize([Some(320.0), Some(360.0)]);
            assert_eq!(d.library, 72.0);
            assert!(d.reopen && d.right == 0.0 && d.detail > open.detail);
            assert_eq!(d.right_x() + 38.0, w - GAP);
            assert_eq!(d.divider((d.left + 74.0, 100.0)), None);
        }
    }

    #[test]
    fn desktop_panels_fit_at_each_breakpoint() {
        for w in [
            640.0, 779.0, 780.0, 819.0, 999.0, 1000.0, 1024.0, 1140.0, 1280.0, 1600.0, 3440.0,
        ] {
            for home in [false, true] {
                let d = Desktop::new(w, 576.0, home);
                let (x, y, width, height) = d.page();
                assert!(width >= 388.0 && d.detail - width <= 68.0);
                assert_eq!(d.left, GAP);
                assert!(x > d.left + d.library && y == HEADER && y + height < 576.0);
                if d.right > 0.0 {
                    assert!(x + width < d.right_x() && d.right_x() + d.right <= w - GAP);
                }
                assert_eq!(d.right > 0.0, w >= 867.0);
            }
        }
        assert_eq!(Desktop::new(1024.0, 390.0, true).right, 0.0);
    }

    #[test]
    fn preview_panel_bounds() {
        for (w, center) in [(1024.0, 452.0), (1366.0, 794.0), (1440.0, 868.0)] {
            let mut d = Desktop::new(w, 506.0, false);
            d.resize([None, None]);
            assert_eq!((d.library, d.detail, d.right), (260.0, center, 280.0));
        }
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
