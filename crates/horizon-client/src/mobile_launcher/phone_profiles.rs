//! The Android portrait Profiles view switch and the artwork grid.
//! Both views consume the same already-filtered, already-sorted backend indices.

use std::cell::Cell;

use super::contour_icons::{self as contour, Icon};
use super::widgets::{Canvas, HitRect, clip_list, palette, tabler, truncate_to_fit};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{Profile, i18n::tr};
use crate::ui_theme::{Face, color};

pub(super) const LIST_ROW: f32 = 80.375;
pub(super) const LIST_ART: f32 = 64.0;
const TILE_GAP_X: f32 = 16.0;
const TILE_GAP_Y: f32 = 36.0;
const THREE_MIN_ART: f32 = 96.0;
const TITLE_GAP: f32 = 8.0;
const TITLE_H: f32 = 24.0;
const META_H: f32 = 20.0;
const TILE_LABELS: f32 = TITLE_GAP + TITLE_H + META_H;

#[derive(Clone, Copy, Debug)]
pub(super) struct Grid {
    pub(super) columns: usize,
    pub(super) art: f32,
}

impl Grid {
    /// Fit another cover on desktop rather than stretching a phone's three columns.
    pub(super) fn desktop(width: f32) -> Self {
        let columns = ((width + TILE_GAP_X) / (152.0 + TILE_GAP_X)).floor().max(1.0) as usize;
        Self { columns, art: (width - TILE_GAP_X * (columns - 1) as f32) / columns as f32 }
    }

    pub(super) fn new(width: f32) -> Self {
        let columns = if width >= THREE_MIN_ART * 3.0 + TILE_GAP_X * 2.0 { 3 } else { 2 };
        let art = (width - TILE_GAP_X * (columns - 1) as f32).max(0.0) / columns as f32;
        Self { columns, art }
    }

    pub(super) fn card_height(self) -> f32 {
        self.art + TILE_LABELS
    }

    pub(super) fn stride(self) -> f32 {
        self.card_height() + TILE_GAP_Y
    }

    pub(super) fn content_height(self, count: usize) -> f32 {
        ((count.div_ceil(self.columns) as f32) * self.stride() - TILE_GAP_Y).max(0.0)
    }

    pub(super) fn tile(self, index: usize, x: f32, top: f32, scroll: f32) -> (f32, f32) {
        (
            x + (index % self.columns) as f32 * (self.art + TILE_GAP_X),
            top + (index / self.columns) as f32 * self.stride() - scroll,
        )
    }

    pub(super) fn viewport_rows(self, scroll: f32, viewport: f32, count: usize) -> std::ops::Range<usize> {
        let stride = self.stride();
        let first = (scroll / stride).floor() as usize * self.columns;
        let last = ((scroll + viewport) / stride).ceil() as usize * self.columns;
        first.min(count)..last.min(count)
    }

    /// Keep the first visible item's order slot in or near the first visible row when toggled.
    fn transfer(self, scroll: f32, show_grid_now: bool) -> f32 {
        let (before_columns, before_stride, after_columns, after_stride) =
            if show_grid_now { (self.columns, self.stride(), 1, LIST_ROW) }
            else { (1, LIST_ROW, self.columns, self.stride()) };
        let slot = (scroll.max(0.0) / before_stride).floor() as usize * before_columns;
        (slot / after_columns) as f32 * after_stride
    }
}

#[derive(Default)]
pub(super) struct ViewMode {
    pub(super) grid: bool,
    pub(super) press_flash: Option<(usize, std::time::Instant)>,
    pub(super) measured: Cell<Option<Grid>>,
    /// Filter and actual visible scroll to restore only after a Profiles tile visit.
    pub(super) detail_return: Option<(usize, f32)>,
}

impl ViewMode {
    pub(super) fn toggle(&mut self, scroll: f32) -> Option<f32> {
        let grid = self.measured.get()?;
        let shifted = grid.transfer(scroll, self.grid);
        self.grid = !self.grid;
        Some(shifted)
    }
}

impl MobileLauncher {
    pub(super) fn phone_library_context(&self, w: f32, h: f32) -> bool {
        self.profiles_page() && !self.phone_profiles_mode.grid && !self.library.search_open
            && self.phone_profile_search.is_none() && !self.profile_popup_open
            && w < 600.0 && self.android_profiles_views(w, h)
    }

    #[cfg(any(test, target_os = "android"))]
    fn android_phone_library_row_at(&self, ui: &crate::ui_theme::Ui) -> Option<(usize, String)> {
        if !self.phone_library_context(ui.w, ui.h) || self.library.menu.is_some() {
            return None;
        }
        let hits = self.layout(&mut Canvas::Hit(ui));
        let ButtonId::SelectProfile(index) = hits.iter().rev()
            .find(|hit| hit.contains(ui.cursor))?.id else { return None };
        let profile = self.backend.profiles().into_iter().nth(index)?;
        Some((index, profile.id))
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn start_android_profile_row_flash(&mut self, ui: &crate::ui_theme::Ui, now: std::time::Instant) -> Option<String> {
        self.stop_android_profile_row_flash();
        let (index, id) = self.android_phone_library_row_at(ui)?;
        self.phone_profiles_mode.press_flash = Some((index, now + std::time::Duration::from_millis(85)));
        Some(id)
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn hold_android_profile_row(&mut self, ui: &crate::ui_theme::Ui, owner: &str) -> bool {
        if !self.android_phone_library_row_at(ui).is_some_and(|(_, id)| id == owner) {
            return false;
        }
        self.stop_android_profile_row_flash();
        self.open_phone_library_profile_options(owner.to_owned());
        true
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn stop_android_profile_row_flash(&mut self) -> bool {
        self.phone_profiles_mode.press_flash.take().is_some()
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn android_profile_row_flash_deadline(&self) -> Option<std::time::Instant> {
        self.phone_profiles_mode.press_flash.map(|(_, deadline)| deadline)
    }

    pub(super) fn android_profiles_views(&self, width: f32, height: f32) -> bool {
        #[cfg(test)]
        let enabled = self.test_android_profiles_views;
        #[cfg(not(test))]
        let enabled = cfg!(target_os = "android");
        enabled && !self.desktop && height > width
    }

    pub(super) fn draw_phone_profile_sort(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        top: f32,
        w: f32,
        current_label: &str,
        library_rhythm: bool,
    ) {
        const TAP: f32 = 44.0;
        let label_w = ui.ro().measure(Face::SemiBold, 13.5, current_label);
        let sort = HitRect {
            id: ButtonId::LibrarySort, x, y: top,
            w: (label_w + 41.0).max(TAP).min(w - TAP - 8.0), h: TAP,
        };
        // The small visual glyph reaches the chrome's right safe edge, with a full
        // 44dp target extending into the side gutter rather than stealing artwork width.
        let ui_width = ui.ro().w;
        let right = (x + w + 16.0).min(ui_width - self.safe.right);
        let mode = HitRect {
            id: ButtonId::ToggleProfilesGrid, x: right - TAP, y: top, w: TAP, h: TAP,
        };
        if let Some(p) = ui.paint() {
            if library_rhythm {
                // Library divider spans the safe viewport; the art keeps its inset.
                let left = self.safe.left;
                p.rounded(left, top, ui_width - self.safe.right - left, 2.0, 0.0, color::hex(0x000000, 88));
            } else {
                p.rounded(x, top, w, 1.0, 0.0, color::hex(0xffffff, 15));
            }
            let ink = palette::text();
            let ink_top = top + if library_rhythm { 8.0 } else { 0.0 };
            let cy = ink_top + TAP * 0.5;
            // Leading vertical sort arrows, with the current order directly next to them.
            if !contour::draw(p, Icon::Sort, x + 16.0, cy, 20.0, ink) {
                tabler(p, x + 16.0, cy, 20.0, super::widgets::PHONE_SORT_GLYPH, ink);
            }
            let label = truncate_to_fit(p, Face::SemiBold, 13.5, current_label, sort.w - 34.0);
            p.text_line(Face::SemiBold, 13.5, TAP, x + 32.0, ink_top, ink, &label);
            let glyph: &[&str] = if self.phone_profiles_mode.grid {
                &["M4 5 H6 V7 H4 Z M10 6 H20 M4 11 H6 V13 H4 Z M10 12 H20 M4 17 H6 V19 H4 Z M10 18 H20"]
            } else {
                &["M4 4 H10 V10 H4 Z M14 4 H20 V10 H14 Z M4 14 H10 V20 H4 Z M14 14 H20 V20 H14 Z"]
            };
            let icon = if self.phone_profiles_mode.grid { Icon::ModList } else { Icon::Grid };
            if !contour::draw(p, icon, mode.x + TAP * 0.5 - 2.0, cy, 18.0, ink) {
                tabler(p, mode.x + TAP * 0.5 - 2.0, cy, 18.0, glyph, ink);
            }
        }
        if sort.w >= TAP {
            hits.push(sort);
        }
        if w >= TAP {
            hits.push(mode);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_phone_profile_grid(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        items: &[(usize, &Profile)],
        grid: Grid,
        (x, top, w, viewport): (f32, f32, f32, f32),
        selected: &str,
    ) {
        let limit = (grid.content_height(items.len()) - viewport).max(0.0);
        self.feed_limit.set(limit);
        let scroll = self.feed_scroll.get().clamp(0.0, limit);
        self.draw_profile_grid_cards(ui, hits, items, grid, (x, top, w, viewport), selected, scroll);
    }

    /// The phone and maximized desktop library share covers, selected marks and metadata;
    /// each surface owns its own scroll offset and keyboard/hit viewport.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_profile_grid_cards(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, items: &[(usize, &Profile)],
        grid: Grid, (x, top, w, viewport): (f32, f32, f32, f32), selected: &str, scroll: f32,
    ) {
        if viewport <= 0.0 {
            return;
        }
        let first_vertex = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();
        for index in grid.viewport_rows(scroll, viewport, items.len()) {
            let (i, profile) = items[index];
            let (tx, ty) = grid.tile(index, x, top, scroll);
            if ty + grid.card_height() <= top || ty >= top + viewport {
                continue;
            }
            let active = profile.id == selected;
            let pinned = self.pinned(&profile.id);
            if let Some(p) = ui.paint() {
                self.draw_cover(p, &profile.id, tx, ty, grid.art);
                if active {
                    let (cx, cy) = (tx + grid.art - 17.0, ty + 17.0);
                    p.rounded(cx - 11.0, cy - 11.0, 22.0, 22.0, 11.0, color::hex(0x161616, 230));
                    super::widgets::draw_icon_check(p, cx, cy, 13.0, palette::accent());
                }
                let title_top = ty + grid.art + TITLE_GAP;
                let title = truncate_to_fit(p, Face::SemiBold, 15.5, &profile.name, grid.art);
                p.text_line(Face::SemiBold, 15.5, TITLE_H, tx, title_top,
                            if active { palette::accent() } else { palette::text() }, &title);
                let meta_top = title_top + TITLE_H;
                let sub = if self.backend.profile_kind(&profile.id).is_vanilla() {
                    format!("{} · {}", profile.game, tr("Vanilla"))
                } else {
                    format!("{} · {}", profile.game, super::widgets::count_label(profile.mods, "mod", "mods"))
                };
                let pin_space = if pinned { 17.0 } else { 0.0 };
                if pinned {
                    super::widgets::draw_phone_pin(p, tx + 7.0, meta_top + META_H * 0.5, 14.0, palette::accent());
                }
                let sub = truncate_to_fit(p, Face::Regular, 12.5, &sub, grid.art - pin_space);
                p.text_line(Face::Regular, 12.5, META_H, tx + pin_space, meta_top, palette::muted(), &sub);
            }
            hits.push(HitRect { id: ButtonId::SelectProfile(i), x: tx, y: ty, w: grid.art, h: grid.card_height() });
        }
        clip_list(ui, hits, first_vertex, first_hit, x, top, w, viewport);
    }
}
