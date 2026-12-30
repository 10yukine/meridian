//! Profile library, launch actions, discovery, game log and profile dialogs.

use super::contour_icons::{self as contour, Icon};
use super::widgets::{
    Canvas, HitRect, QUESTION_W, Tone, draw_button, draw_icon_check, draw_icon_copy, draw_icon_search,
    draw_input_box, draw_plate, draw_question, draw_segmented, effective_profile_state, log_levels, palette,
    profile_stats_line, stage_fraction, truncate_to_fit, wrap_lines,
};
use super::{ButtonId, MobileLauncher, ProfileContent, Route};
use crate::launcher_backend::{
    Profile, ProfileState, Setup, VANILLA,
    i18n::{tr, trf},
};
use crate::ui_theme::{self, Face, color};
use std::{cell::Cell, time::Instant};

const HOME_FILTER_FONT: f32 = 13.0;
const HOME_FILTER_TAP: f32 = 44.0;

fn home_filter_widths(room: f32, labels: [f32; 4]) -> Option<(f32, [f32; 4])> {
    let minimum = HOME_FILTER_TAP * labels.len() as f32;
    if room < minimum {
        return None;
    }
    let gap = if room >= 280.0 { 8.0 } else { 4.0_f32.min((room - minimum) / 3.0) };
    let space = (room - 3.0 * gap - minimum).max(0.0);
    let weights = [0.04, 0.26, 0.28, 0.42];
    let preferred = std::array::from_fn(|i| {
        (HOME_FILTER_TAP + space * weights[i]).min((labels[i] + 30.0).max(HOME_FILTER_TAP))
    });
    let needed = labels.map(|m| m + 6.0);
    if preferred.iter().zip(needed).all(|(&w, m)| w >= m) {
        return Some((gap, preferred));
    }

    // Keep the single header strip alongside the avatar. Reclaim unused label
    // padding, then gutters, before ever truncating at the fixed text size.
    let minimum_for_ink = needed.map(|w| w.ceil().max(HOME_FILTER_TAP)).iter().sum::<f32>();
    let gap = gap.min(((room - minimum_for_ink) / 3.0).max(0.0));
    let width = super::pill_width::fit_label_row(preferred, needed, room - 3.0 * gap, HOME_FILTER_TAP);
    Some((gap, width))
}

#[cfg(test)]
#[test]
fn home_filter_widths_keep_roomy_design_and_rebalance_a_narrow_header() {
    let labels = [17.0, 34.0, 50.0, 30.0];
    let (gap, roomy) = home_filter_widths(334.0, labels).unwrap();
    assert_eq!((gap, roomy), (8.0, [47.0, 64.0, 80.0, 60.0]));
    for (room, measured) in [(243.0, [17.0, 34.0, 63.0, 30.0]), (224.0, [30.0, 43.0, 66.0, 53.0])] {
        let (gap, widths) = home_filter_widths(room, measured).unwrap();
        assert!(widths.into_iter().zip(measured).all(|(w, ink)| w >= HOME_FILTER_TAP && w >= ink + 6.0));
        assert!(widths.iter().sum::<f32>() + 3.0 * gap <= room);
    }
    let (gap, translated) = home_filter_widths(190.0, [30.0, 95.0, 89.0, 79.0]).unwrap();
    assert_eq!(gap, 0.0);
    assert!(translated.iter().all(|w| *w >= HOME_FILTER_TAP));
    assert!(translated.iter().sum::<f32>() <= 190.0);
    assert_eq!(HOME_FILTER_FONT, 13.0);
}

const DETAIL_CHIP_ROW: f32 = 44.0;
const DETAIL_CHIP_SORT_INSET: f32 = 22.0;

fn detail_chip_positions(row_w: f32, labels: [f32; 5]) -> ([[f32; 4]; 5], u32) {
    const GAP: f32 = 4.0;
    let min_width = |measured: f32, pad: f32| (measured + pad * 2.0).ceil().max(44.0);
    let total = |pad| labels.iter().map(|&m| min_width(m, pad)).sum::<f32>() + 4.0 * GAP;
    let pad = if total(14.0) <= row_w { 14.0 } else if total(10.0) <= row_w { 10.0 } else { 8.0 };
    let mut left = 0.0;
    let mut row = 0;
    let positions = labels.map(|m| {
        let width = min_width(m, pad).min(row_w);
        if left > 0.0 && left + width > row_w {
            left = 0.0;
            row += 1;
        }
        let pos = [left, row as f32 * DETAIL_CHIP_ROW, width, pad];
        left += width + GAP;
        pos
    });
    (positions, row + 1)
}

#[cfg(test)]
#[test]
fn detail_chips_use_measured_labels_and_wrap_without_overlapping() {
    let (normal, rows) = detail_chip_positions(358.0, [17.0, 34.0, 47.0, 33.0, 45.0]);
    assert_eq!(rows, 1);
    assert_eq!(normal.map(|g| g[2]), [45.0, 62.0, 75.0, 61.0, 73.0]);
    let (compact, rows) = detail_chip_positions(288.0, [17.0, 34.0, 47.0, 33.0, 45.0]);
    assert_eq!(rows, 1);
    assert!(compact[0][3] < normal[0][3]);
    for width in [236.0, 288.0, 352.0, 400.0] {
        let labels = [26.0, 94.7, 81.8, 280.5, 69.0 + DETAIL_CHIP_SORT_INSET];
        let (items, rows) = detail_chip_positions(width, labels);
        assert!(rows > 1);
        for (i, [x, top, w, pad]) in items.into_iter().enumerate() {
            assert!(w >= 44.0 && x + w <= width);
            assert!(w >= labels[i] + 2.0 * pad || w == width);
            if i > 0 {
                let [before_x, before_top, before_w, _] = items[i - 1];
                assert!(top >= before_top + DETAIL_CHIP_ROW || x >= before_x + before_w + 4.0);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PhoneHomeIdentity {
    pub(super) avatar: (f32, f32, f32),
    pub(super) filters: (f32, f32, f32, f32),
}

pub(super) fn phone_home_identity(x: f32, y: f32, w: f32, h: f32) -> PhoneHomeIdentity {
    // Optical frame and filter row share the Home gutter. Keep the original
    // 44dp avatar target, and leave the chips outside its trailing edge.
    let side = 32.0;
    let filter_start = 44.5;
    PhoneHomeIdentity {
        avatar: (x + 0.5, y + ((h - side) * 0.5).round() + 2.25, side),
        filters: (x + filter_start, y + 2.0, (w - filter_start).max(0.0), h),
    }
}

#[cfg(test)]
#[test]
fn phone_home_avatar_and_filters_keep_separate_touch_lanes() {
    for w in [288.0, 352.0, 379.0, 480.0] {
        let a = phone_home_identity(16.0, 22.0, w, 44.0);
        assert_eq!(a.avatar, (16.5, 30.25, 32.0));
        let (x, y, row_w, row_h) = a.filters;
        assert!(x >= 16.0 + 44.0);
        assert_eq!((x + row_w, y, row_h), (16.0 + w, 24.0, 44.0));
    }
}

const DETAIL_TOOL: f32 = 44.0;
const DETAIL_PLAY: f32 = 51.0;
const DETAIL_HERO_SIDE_INSET: f32 = 19.0;
const PHONE_DETAIL_HERO_SIDE_INSET: f32 = 14.25;

// Detail's cover and text can be aligned without changing the action row or
// scroll range. Scale the correction out on compact screens and smoothly
// remove the resting vertical offsets as the in-album search is revealed.
#[derive(Clone, Copy)]
struct PhoneHeroOptics {
    art_scale: f32,
    art_drop: f32,
    text_drop: f32,
    control_drop: f32,
}

impl PhoneHeroOptics {
    fn new(enabled: bool, spare_ratio: f32, reveal_fraction: f32) -> Self {
        let regular = if enabled { spare_ratio } else { 0.0 };
        let resting = regular * (1.0 - reveal_fraction.clamp(0.0, 1.0));
        Self {
            art_scale: 1.0 - DETAIL_COVER_TRIM * regular,
            art_drop: 6.5 * resting,
            text_drop: 4.75 * resting,
            control_drop: 2.0 * regular,
        }
    }
}

#[cfg(test)]
#[test]
fn phone_hero_optics_use_same_device_anchors_without_moving_compact_or_revealed_rows() {
    for (enabled, proportion, reveal) in [(false, 1.0, 0.0), (true, 0.0, 0.0), (true, 1.0, 1.0)] {
        let optics = PhoneHeroOptics::new(enabled, proportion, reveal);
        assert_eq!((optics.art_drop, optics.text_drop), (0.0, 0.0));
    }
    let a14 = PhoneHeroOptics::new(true, 1.0, 0.0);
    let native_px_per_dp = 1080.0 / 384.0;
    let ws = 384.0;
    let portrait_cover = ws * 0.65 * a14.art_scale;
    assert!((portrait_cover * native_px_per_dp - 697.0).abs() < 3.0);
    assert!((a14.art_drop * native_px_per_dp - 19.0).abs() < 1.0);
    assert!((a14.control_drop * native_px_per_dp - 6.0).abs() < 1.0);
    let control_center = (PHONE_DETAIL_HERO_SIDE_INSET + DETAIL_TOOL * 0.5) * native_px_per_dp;
    assert!((control_center - 102.0).abs() < 1.0);
    assert!((1080.0 - control_center - 978.0).abs() < 1.0);
    let medium = PhoneHeroOptics::new(true, 1.0, 0.5);
    assert_eq!(medium.art_drop, 0.5 * a14.art_drop);
}
const DETAIL_HERO_REST_LIFT: f32 = 3.0;
const DETAIL_HERO_TOOL_GAP: f32 = 7.0;
const DETAIL_COVER_TRIM: f32 = 0.01;
const DETAIL_TITLE_SIZE: f32 = 24.0;

const PORTRAIT_RECENTS_NEWS_GAP: f32 = 22.0;
const PORTRAIT_NEWS_HEADING: f32 = 41.0;
const PORTRAIT_NEWS_META: f32 = 56.0;

fn portrait_news_photo_h(width: f32) -> f32 {
    width * 9.0 / 16.0
}

// The Recents slot still owns its label baselines, hit box and vertical space.
// Give the cover a little more air without pushing a previously whole tile offscreen.
fn recent_cover_and_gap(slot: f32, width: f32, android_phone: bool) -> (f32, f32) {
    let gap = 12.0;
    if !android_phone || slot <= 94.0 {
        return (slot, gap);
    }
    let trim = (slot - 94.0).min(2.5);
    let whole = ((width + gap) / (slot + gap)).floor();
    let spare = (width + gap - whole * (slot + gap)).max(0.0);
    let extra = (spare / (whole - 1.0).max(1.0)).min(trim);
    (slot - trim, gap + extra)
}

#[cfg(test)]
#[test]
fn recent_covers_leave_room_without_shrinking_taps_or_hiding_tiles() {
    // 416dp portrait: 16dp margins, 108dp taps and a 17dp visible cover gap.
    let (cover, gap) = recent_cover_and_gap(108.0, 384.0, true);
    assert_eq!((cover, 108.0 + gap - cover), (105.5, 17.0));
    // Preserve compact, non-Android and exactly four-across layouts.
    assert_eq!(recent_cover_and_gap(94.0, 296.0, true), (94.0, 12.0));
    assert_eq!(recent_cover_and_gap(108.0, 384.0, false), (108.0, 12.0));
    assert_eq!(recent_cover_and_gap(108.0, 468.0, true).1, 12.0);
}

// Reserve the tabs, empty copy and complete stacked Discover target below the toolbar.
const DETAIL_CONTENT_RESERVE: f32 = 145.0;
const DETAIL_RHYTHM_EXTRA: f32 = 42.0;

#[derive(Clone, Copy, Default)]
struct PortraitDetailRhythm {
    title: f32,
    author: f32,
    meta: f32,
    tools: f32,
}

impl PortraitDetailRhythm {
    fn from_spare_height(spare: f32) -> Self {
        // Scale all four gaps together rather than switching layouts at a screen height.
        let scale = (spare / DETAIL_RHYTHM_EXTRA).clamp(0.0, 1.0);
        Self { title: 12.0 * scale, author: 22.0 * scale, meta: 32.0 * scale, tools: DETAIL_RHYTHM_EXTRA * scale }
    }
}

#[derive(Clone, Copy)]
struct PortraitDetailTools {
    import: f32,
    share: f32,
    search: f32,
    play: Option<f32>,
    trailing_y: f32,
}

impl PortraitDetailTools {
    fn layout(w: f32, play: bool) -> Self {
        let leading = 3.0 * DETAIL_TOOL;
        let trailing = DETAIL_TOOL + if play { DETAIL_PLAY } else { 0.0 };
        let wrap = w < leading + trailing + DETAIL_TOOL;
        // The spacer between clusters absorbs extra width. If the controls no longer
        // fit on one row, wrap the trailing group rather than shrinking any touch target.
        let gap = if wrap {
            ((w - leading.max(trailing)) / 2.0).clamp(0.0, 6.0)
        } else {
            ((w - leading - trailing) / 4.0).clamp(0.0, 6.0)
        }.floor();
        let right = if play { w - DETAIL_PLAY - gap } else { w };
        Self {
            import: DETAIL_TOOL + gap,
            share: 2.0 * (DETAIL_TOOL + gap),
            search: right - DETAIL_TOOL,
            play: play.then_some(w - DETAIL_PLAY),
            trailing_y: if wrap { 55.0 } else { 0.0 },
        }
    }
}

/// Android's album takes its colour from the profile art, not the decorative landscape
/// painter used by the older hero. A single full-bleed gradient meets the page before tabs.
/// The backdrop's colour at the top.
pub(super) fn phone_album_ink(tint: u32) -> u32 { palette::mix(tint, palette::page(), 0.76) }

pub(super) fn phone_album_backdrop(p: &mut ui_theme::Ui, width: f32, top: f32, bottom: f32, tint: u32) {
    super::desktop::fade(p, 0.0, top, width, bottom - top, 0.0, phone_album_ink(tint), palette::page(), false);
}

// Visual indicator and label share a center, independent of the touch box.
fn phone_tab_visuals(width: f32, label: f32, badge: Option<f32>, stacked: bool)
    -> (f32, f32, f32, f32)
{
    let badge = badge.unwrap_or(0.0);
    let gap = if badge > 0.0 { 5.0 } else { 0.0 };
    let group = if stacked { label.max(badge) } else { label + gap + badge };
    let label_x = if stacked { (width - label) * 0.5 } else { (width - group) * 0.5 };
    let badge_x = if stacked { (width - badge) * 0.5 } else { label_x + label + gap };
    let line_w = (group + 6.0).max(18.0).min(width);
    (label_x, badge_x, (width - line_w) * 0.5, line_w)
}

// The editing copy lives near the top until Back releases focus, even if Android
// cannot supply an IME sample. Compute paint and touch from the same visible box.
pub(super) fn focused_installed_search_bounds(top: f32, bottom: f32) -> Option<(f32, f32)> {
    const TAP: f32 = 48.0;
    let y = (top + 54.0).min(bottom - TAP - 8.0);
    (y >= top + 4.0).then_some((y, TAP))
}

#[cfg(test)]
#[test]
fn focused_installed_search_stays_within_the_visible_safe_bounds() {
    for bottom in [518.0, 296.0, 80.0] {
        let (y, height) = focused_installed_search_bounds(20.0, bottom).unwrap();
        assert!(y >= 24.0 && height == 48.0 && y + height <= bottom - 8.0);
    }
    assert_eq!(focused_installed_search_bounds(20.0, 79.0), None);
}

pub(super) fn monogram_with_radius(p: &mut ui_theme::Ui, x: f32, y: f32, d: f32, radius: f32, name: &str) {
    let hash = name
        .bytes()
        .fold(0usize, |s, b| s.wrapping_mul(31).wrapping_add(b as usize));
    let rgb = [0x734068, 0x3c466d, 0x6e492c, 0x266258, 0x634682, 0x345879][hash % 6];
    p.rounded(x, y, d, d, radius, color::hex(rgb, 255));
    let initials = name
        .split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let size = p.fit(Face::SemiBold, d * 0.40, &initials, d - 6.0);
    let tw = p.measure(Face::SemiBold, size, &initials);
    p.text_line(
        Face::SemiBold,
        size,
        d,
        x + (d - tw) * 0.5,
        y,
        palette::text(),
        &initials,
    );
}

/// The player is global: its detail can cover Search, Skins or nested Settings.
/// Preserve the source rather than treating it as a normal Profiles row.
pub(super) struct PlayerOrigin {
    profile_search: Option<super::profile_search::Search>,
    route: Route,
    content: ProfileContent,
    query: String,
    scroll: f32,
    pages: [usize; 2],
    browsing: bool,
    legacy_mods: bool,
}

/// Bounds are frame-local and clipped to the feed. Only the offset survives a redraw.
#[derive(Default)]
pub(super) struct PhoneShelf {
    pub(super) bounds: Cell<Option<[f32; 5]>>,
    pub(super) offset: Cell<f32>,
}

impl PhoneShelf {
    fn place(&self, [left, top, right, bottom]: [f32; 4], content_w: f32) -> f32 {
        let limit = (content_w - (right - left)).max(0.0);
        self.offset.set(self.offset.get().min(limit));
        self.bounds.set(
            (limit > 0.0 && bottom > top).then_some([left, top, right, bottom, limit]),
        );
        self.offset.get()
    }

    pub(super) fn contains(&self, (x, y): (f32, f32)) -> bool {
        self.bounds.get().is_some_and(|[left, top, right, bottom, _]| {
            x >= left && x < right && y >= top && y < bottom
        })
    }

    pub(super) fn pan(&self, dx: f32) -> bool {
        let Some([_, _, _, _, limit]) = self.bounds.get() else {
            return false;
        };
        self.offset.set((self.offset.get() - dx).clamp(0.0, limit));
        true
    }
}

fn remote_empty_label(pending: bool, failed: bool, empty: &'static str, unavailable: &'static str) -> &'static str {
    if pending { "Loading…" } else if failed { unavailable } else { empty }
}

#[cfg(test)]
#[test]
fn home_remote_empty_label_does_not_call_pending_or_failed_fetch_empty() {
    let empty = "No announcements available.";
    let failed = "Could not load announcements.";
    assert_eq!(remote_empty_label(true, false, empty, failed), "Loading…");
    assert_eq!(remote_empty_label(true, true, empty, failed), "Loading…");
    assert_eq!(remote_empty_label(false, true, empty, failed), failed);
    assert_eq!(remote_empty_label(false, false, empty, failed), empty);
}

pub(super) fn release_announcement_title() -> String {
    format!("Meridian {}", crate::launcher_backend::VERSION)
}

pub(super) fn release_announcement_metadata() -> String {
    format!("GitHub · {}", tr("Release notes"))
}

pub(super) fn release_notes_url() -> String {
    // Both the existing announcement and its local Updates entry lead to this fixed publisher.
    format!("{}/releases/latest", super::SOURCE_CODE)
}

/// GitHub source mark sampled from the local mobile mock's 24-unit silhouette.
pub(super) fn news_github_mark(p: &mut ui_theme::Ui, x: f32, y: f32, size: f32, ink: u32) {
    // The mark from the launcher atlas; the drawing below is the fallback.
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::GitHub, x + size * 0.5, y + size * 0.5, size, ink) { return; }
    const ROWS: [u64; 48] = [
        0x000000000000, 0x00001ff00000, 0x0001ffff0000, 0x0007ffffc000,
        0x001ffffff000, 0x003ffffffc00, 0x00fffffffe00, 0x01ffffffff00,
        0x03ffffffff80, 0x07ffffffffc0, 0x07ffffffffe0, 0x0fe1ffff8ff0,
        0x1fe0781e07f0, 0x1fe0000007f8, 0x3fe0000007f8, 0x3fe0000007fc,
        0x3fe0000007fc, 0x7fe0000007fc, 0x7fc0000007fe, 0x7f80000003fe,
        0xff80000003fe, 0xff80000001fe, 0xff80000001fe, 0xff80000001fe,
        0xff80000001ff, 0xff80000001fe, 0xff80000001fe, 0xff80000003fe,
        0xffc0000003fe, 0xffc0000003fe, 0x7fe0000007fe, 0x7ff000000ffc,
        0x7ff800001ffc, 0x3ffc00007ffc, 0x3fffc007fc78, 0x1fffe00ff9f8,
        0x1fffc007f1f0, 0x0fffc007e3f0, 0x0fffc001c3e0, 0x07ffc00007c0,
        0x03ffc0000f80, 0x01ffc003ff00, 0x00ffc003fe00, 0x003fc003fc00,
        0x001fc003f800, 0x0007c003e000, 0x000180038000, 0x000000000000,
    ];
    let step = size / ROWS.len() as f32;
    for (iy, mask) in ROWS.into_iter().enumerate() {
        let mut run = mask;
        while run != 0 {
            let start = run.trailing_zeros();
            let span = (run >> start).trailing_ones();
            p.rounded(x + start as f32 * step, y + iy as f32 * step, span as f32 * step, step, 0.0, ink);
            run &= !(((1_u64 << span) - 1) << start);
        }
    }
}

impl MobileLauncher {
    pub(super) fn open_player_detail(&mut self) {
        if self.desktop || self.route == Route::AccountSwitcher {
            return;
        }
        if self.route == Route::Home && self.profile_detail {
            self.feed_scroll.set(0.0);
            return;
        }
        self.player_origin = Some(PlayerOrigin {
            profile_search: self.phone_profile_search.take().map(|mut search| {
                search.focused = false;
                search
            }),
            route: self.route,
            content: self.profile_content,
            query: self.mod_search_query.clone(),
            scroll: self.feed_scroll.get(),
            pages: [self.mods_list_page, self.mod_registry_page],
            browsing: self.browsing,
            legacy_mods: self.legacy_mods,
        });
        self.route = Route::Home;
        self.profile_detail = true;
        self.detail_from_list = false;
        self.feed_scroll.set(0.0);
        self.handle_button(ButtonId::SelectProfileContent(ProfileContent::Packs));
        self.phone_detail_all.selected = self.android_add_sheet_enabled();
    }

    pub(super) fn mobile_detail_back(&self) -> ButtonId {
        if self.player_origin.is_some() {
            ButtonId::BackFromPlayer
        } else if self.detail_from_list {
            ButtonId::OpenMods
        } else {
            ButtonId::GoHome
        }
    }

    pub(super) fn restore_player_origin(&mut self) {
        let Some(origin) = self.player_origin.take() else {
            return;
        };
        self.route = origin.route;
        self.profile_detail = false;
        self.browsing = origin.browsing;
        self.legacy_mods = origin.legacy_mods;
        if self.profile_content != origin.content {
            self.handle_button(ButtonId::SelectProfileContent(origin.content));
        }
        self.phone_profile_search = origin.profile_search;
        self.mod_search_query = origin.query;
        self.feed_scroll.set(origin.scroll);
        [self.mods_list_page, self.mod_registry_page] = origin.pages;
    }

    pub(super) fn filtered_game_log<'a>(&self, lines: &'a [String]) -> Vec<(&'a String, u8)> {
        let query = self.log_query.trim().to_lowercase();
        lines
            .iter()
            .zip(log_levels(lines))
            .filter(|(line, level)| {
                *level >= self.log_level
                    && (query.is_empty() || line.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// One filter row serves both the mobile header and desktop Home.
    pub(super) fn feed_filters(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        use super::ProfileContent::{Mods, Packs, Shaders};
        let labels = [
            (tr("All"), None),
            (tr("Packs"), Some(Packs)),
            (tr("Shaders"), Some(Shaders)),
            (tr("Mods"), Some(Mods)),
        ];
        let font = HOME_FILTER_FONT;
        let measured = labels.map(|(label, _)| {
            ui.ro().measure(Face::SemiBold, font, label).max(ui.ro().measure(Face::Medium, font, label))
        });
        let Some((gap, widths)) = home_filter_widths(w, measured) else { return };
        let mut at = x;
        for ((label, filter), width) in labels.into_iter().zip(widths) {
            let active = self.feed_filter == filter;
            let hit = HitRect {
                id: ButtonId::FeedFilter(filter),
                x: at,
                y,
                w: width,
                h,
            };
            if let Some(p) = ui.paint() {
                // Desktop's active pill is white; the phone's stays the accent.
                let bg = if active && self.desktop {
                    color::hex(0xffffff, 255)
                } else if active {
                    palette::accent()
                } else if hit.contains(p.cursor) {
                    color::hex(0x333333, 255)
                } else {
                    palette::pill()
                };
                let ink = if active && self.desktop {
                    color::hex(0x121212, 255)
                } else if active {
                    palette::bg_outer()
                } else {
                    palette::text()
                };
                let face = if active { Face::SemiBold } else { Face::Medium };
                p.rounded(at, y + (h - 32.0) * 0.5, width, 32.0, 16.0, bg);
                let title = truncate_to_fit(p, face, font, label, width - 6.0);
                let tw = p.measure(face, font, &title);
                p.text_line(face, font, h, at + (width - tw) * 0.5, y, ink, &title);
            }
            hits.push(hit);
            at += width + gap;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_home(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        paint_bottom: Option<f32>,
        setup: &Setup,
        profiles: &[Profile],
        col_success: u32,
        col_danger: u32,
    ) {
        let selected = self.backend.selected_profile();
        let mut cy = y;
        let end = y + avail_h;
        let paint_end = paint_bottom.map_or(end, |bottom| bottom.max(end));
        let detail = self.desktop && !self.desktop_feed;
        if detail {
            cy += self.draw_home_card(
                ui,
                hits,
                x,
                y,
                w,
                avail_h,
                setup,
                profiles,
                col_success,
                col_danger,
            );
        }
        if let Some((text, ink)) = self
            .mods_error
            .as_ref()
            .map(|s| (s, col_danger))
            .or_else(|| {
                self.file_status.as_ref().map(|result| match result {
                    Ok(msg) => (msg, col_success),
                    Err(err) => (err, col_danger),
                })
            })
            .or_else(|| {
                self.status_note
                    .as_ref()
                    // An upright phone shows it above the profile card, on every page.
                    .filter(|_| !self.desktop && !(self.android_add_sheet_enabled() && ui.ro().h > ui.ro().w))
                    .map(|s| (s, palette::accent_star()))
            })
        {
            cy += super::mods::draw_wrapped_status(
                ui,
                x,
                cy,
                w,
                text,
                ink,
                if end - cy < 210.0 { 1 } else { 2 },
            );
        }
        if detail {
            self.installed_content(ui, hits, x, cy, w, end, None, &selected);
            self.installed_sort_menu(ui, hits, x, cy, w, end);
            return;
        }

        if self.profile_detail {
            self.mobile_profile(ui, hits, x, cy, w, end, &selected, profiles, setup, cy == y);
            return;
        }
        if self.desktop {
            self.mod_lists.set(None);
        }
        let viewport = (end - cy).max(0.0);
        if viewport < 4.0 {
            return;
        }
        let (prev, since) =
            super::motion::changed(&self.feed_motion, (self.desktop_feed, self.feed_filter));
        let start = ui.paint().map(|p| p.batch.vertices.len());
        let hit_start = hits.len();
        let top = cy;
        let safe_w = ui.ro().w - self.safe.left - self.safe.right;
        let safe_h = ui.ro().h - self.safe.top - self.safe.bottom;
        let inline = !self.desktop
            && super::shell::launch_width(safe_w, safe_h, true) == 0.0
            && !(safe_w < 580.0 && safe_h >= 460.0);
        let landscape = ui.ro().w > ui.ro().h;
        let art = if self.desktop {
            156.0
        } else if landscape {
            (ui.ro().w * 0.148).clamp(122.0, 162.0)
        } else {
            (ui.ro().w * 0.395).clamp(144.0, 166.0)
        };
        let recent_art = if landscape {
            (ui.ro().w * 0.095).clamp(80.0, 108.0)
        } else {
            (ui.ro().w * 0.26).clamp(94.0, 108.0)
        };
        let portrait_news = ui.ro().w < ui.ro().h && self.android_add_sheet_enabled();
        let portrait_phone = portrait_news && safe_w < 580.0 && safe_h >= 460.0;
        let preferred_news_w = if portrait_news {
            (ui.ro().w * 0.85).min(348.0).min(w)
        } else if self.desktop {
            (ui.ro().w * 0.84).min(w).min(420.0)
        } else if landscape {
            (ui.ro().w * 0.42).clamp(240.0, 330.0).min(w)
        } else {
            (ui.ro().w * 0.84).min(332.0).min(w)
        };
        let github_news = self.github_announcement_display().is_some();
        let dual_news = !self.desktop && github_news && self.live_announcement_display().is_some();
        let news_rail = super::phone_news_pages::Rail::new(w, preferred_news_w);
        let news_w = if dual_news { news_rail.card } else { preferred_news_w };
        let visible = ((w + 12.0) / (art + 12.0)).floor().max(1.0) as usize;
        let card_h = if portrait_news {
            portrait_news_photo_h(news_w) + PORTRAIT_NEWS_META
        } else if self.desktop {
            184.0
        } else {
            news_w * 9.0 / 16.0 + 54.0
        };
        let all = self.feed_filter.is_none();
        let grouped = self.feed_filter.filter(|kind| {
            portrait_phone && !super::home_genres::groups(*kind).1.is_empty()
        });
        let horizontal = !self.desktop && (all || grouped.is_some());
        let discover_cap = if grouped.is_some() { usize::MAX } else if self.desktop && all { visible.min(6) } else { 6 };
        let mods_cap = if self.desktop && all { visible }
            else if grouped.is_some() || portrait_news && !all { usize::MAX }
            else { 18 };
        let source = self.backend.mod_search();
        let mut shelves = Vec::new();
        for (kind, label, slot) in [
            (ProfileContent::Packs, "Discover packs", 1),
            (ProfileContent::Shaders, "Discover shaders", 2),
            (ProfileContent::Mods, "Discover mods", 3),
        ] {
            if self.feed_filter.is_some_and(|filter| filter != kind) {
                continue;
            }
            let items: Vec<_> = match kind {
                ProfileContent::Packs | ProfileContent::Shaders => self.catalogue_browser(kind)
                    .into_iter().flat_map(|browser| browser.hits.iter().take(discover_cap))
                    .enumerate().map(|(i, item)| (i, item.id.as_str(), item.title.as_str(), item.description.as_str()))
                    .collect(),
                ProfileContent::Mods => match &source {
                    crate::launcher_backend::ModSearch::Done(mods) => mods.iter().take(mods_cap)
                        .enumerate().map(|(i, item)| (i, item.id.as_str(), item.name.as_str(), item.description.as_str()))
                        .collect(),
                    _ => Vec::new(),
                },
                _ => unreachable!(),
            };
            if grouped == Some(kind) && !items.is_empty() {
                let (start, _) = super::home_genres::groups(kind);
                for (n, (title, entries)) in super::home_genres::partition(kind, items).into_iter().enumerate() {
                    if !entries.is_empty() {
                        shelves.push((tr(title), kind, start + n, entries));
                    }
                }
            } else {
                shelves.push((tr(label), kind, slot, items.into_iter().map(|(i, _, name, _)| (i, name)).collect()));
            }
        }
        let from_device = match grouped {
            Some(ProfileContent::Packs) => Some((crate::launcher_backend::ImportKind::ResourcePack, tr("Import Resource Pack"))),
            Some(ProfileContent::Shaders) => Some((crate::launcher_backend::ImportKind::ShaderPack, tr("Import Shader Pack"))),
            _ => None,
        }.filter(|(kind, _)| !self.blocked_named_vanilla_import(*kind, &self.import_profile(*kind)));
        let art = if grouped.is_some() { super::home_genres::category_tile_width(w) } else { art };
        let row_h = art + if self.desktop { 36.0 } else { 61.0 };
        let head_h = if self.desktop { 44.0 } else { 46.0 };
        // Whether a kind's list is still on its way, or failed.
        let shelf_state = |kind| match kind {
            ProfileContent::Packs | ProfileContent::Shaders => self.discovery
                .get(usize::from(kind == ProfileContent::Shaders))
                .map_or((true, false), |browser| (browser.busy, browser.status.is_some())),
            ProfileContent::Mods => (
                matches!(&source, crate::launcher_backend::ModSearch::Idle | crate::launcher_backend::ModSearch::Searching),
                matches!(&source, crate::launcher_backend::ModSearch::Failed(_)),
            ),
            _ => (false, false),
        };
        // A loading shelf keeps its place with blank tiles, so the page doesn't jump when it fills.
        let blank = |kind, count: usize| horizontal && count == 0 && shelf_state(kind).0;
        // On a phone upright, shelves run to the screen's edges.
        let (bleed_x, bleed_w) = if portrait_phone { (0.0, ui.ro().w) } else { (x, w) };
        let shelf_height = |count: usize| {
            head_h + if count == 0 { 42.0 }
                else if horizontal { row_h }
                else { row_h * count.div_ceil(visible) as f32 }
        };
        let quick_cols = if w < 660.0 { 2 } else { 4 };
        let recents_h = if !all {
            0.0
        } else if self.desktop {
            12.0 + 64.0 * profiles.len().min(4).div_ceil(quick_cols) as f32
        } else {
            // Separate the sections, not the heading from its hero or the
            // hero from its source. This space is part of the scroll extent.
            let gap = if portrait_phone && !profiles.is_empty() {
                PORTRAIT_RECENTS_NEWS_GAP
            } else {
                6.0
            };
            head_h + recent_art + 42.0 + gap
        };
        let news_head_h = if portrait_news { PORTRAIT_NEWS_HEADING } else { head_h };
        let news_h = if self.desktop {
            card_h + if w < 600.0 { 86.0 } else { 90.0 }
        } else if all {
            news_head_h + card_h + 20.0
        } else {
            0.0
        };
        let inline_h = if inline {
            52.0 + if all { 0.0 } else { 44.0 }
        } else {
            0.0
        };
        let total = recents_h
            + news_h
            + inline_h
            + shelves.iter().map(|(_, kind, _, items)| {
                shelf_height(items.len().max(usize::from(blank(*kind, items.len()))))
            }).sum::<f32>()
            + if from_device.is_some() { head_h + 54.0 } else { 0.0 };
        let limit = (total - viewport).max(0.0);
        self.feed_limit.set(limit);
        cy -= self.feed_scroll.get().min(limit);
        let heading = |ui: &mut Canvas<'_, '_>,
                       hits: &mut Vec<HitRect>,
                       text: &str,
                       link: &str,
                       id: ButtonId,
                       at: f32| {
            let target = HitRect {
                id,
                x: x + w - 90.0,
                y: at,
                w: 90.0,
                h: 44.0,
            };
            if let Some(p) = ui.paint() {
                let recents = portrait_phone && id == ButtonId::OpenMods;
                let size: f32 = if portrait_phone { 20.0 } else if self.desktop || w < 320.0 { 22.0 } else { 24.0 };
                let line_h = if recents { 38.0 } else { 40.0 };
                let title_room = if link.is_empty() { w } else { w - 94.0 };
                let size = if grouped.is_some() {
                    let width = p.measure(Face::SemiBold, size, text);
                    (size * title_room / width.max(1.0)).clamp(17.0, size)
                } else { size };
                let title = truncate_to_fit(p, Face::SemiBold, size, text, title_room);
                p.text_line(Face::SemiBold, size, line_h, x, at, palette::text(), &title);
                if link.is_empty() { return; }
                let inset = if self.desktop { 20.0 } else { 0.0 };
                let link = truncate_to_fit(p, Face::SemiBold, 13.0, link, 90.0 - inset);
                let lw = p.measure(Face::SemiBold, 13.0, &link);
                p.text_line(
                    Face::SemiBold,
                    13.0,
                    line_h,
                    x + w - inset - lw,
                    at,
                    palette::muted(),
                    &link,
                );
                if self.desktop {
                    super::widgets::draw_icon_chevron_x(
                        p, x + w - 7.0, at + 20.0, 10.0, palette::muted(), false,
                    );
                }
            }
            if !link.is_empty() { hits.push(target); }
        };
        if inline {
            self.feed_filters(ui, hits, x, cy, w, 44.0);
            cy += 52.0;
        }
        // The active profile, then the others as they were last played.
        let mut ordered: Vec<_> = profiles.iter().enumerate().collect();
        ordered.sort_by_key(|(_, p)| (p.id != selected, self.library.recent_rank(&p.id)));
        let ordered = ordered.into_iter();
        if self.desktop {
            let inset = if w < 600.0 { 16.0 } else { 20.0 };
            self.news_card(ui, hits, x, cy + inset, w, card_h);
            cy += card_h + inset + 18.0;
            self.feed_filters(ui, hits, x, cy, w, 44.0);
            cy += 52.0;
            if all {
                let cell_w = (w + 10.0) / quick_cols as f32 - 10.0;
                for (slot, (i, profile)) in ordered.take(4).enumerate() {
                    let tx = x + (slot % quick_cols) as f32 * (cell_w + 10.0);
                    let ty = cy + (slot / quick_cols) as f32 * 64.0;
                    let hit = HitRect {
                        id: ButtonId::SelectProfile(i),
                        x: tx,
                        y: ty,
                        w: cell_w,
                        h: 54.0,
                    };
                    if let Some(p) = ui.paint() {
                        let bg = if hit.contains(p.cursor) {
                            palette::pill()
                        } else {
                            palette::row_active()
                        };
                        p.rounded(tx, ty, cell_w, 54.0, 6.0, bg);
                        self.draw_cover(p, &profile.id, tx, ty, 54.0);
                        let title =
                            truncate_to_fit(p, Face::SemiBold, 13.5, &profile.name, cell_w - 72.0);
                        let stats = if self.backend.profile_kind(&profile.id).is_vanilla() {
                            tr("Vanilla").to_owned()
                        } else {
                            super::widgets::count_label(profile.mods, tr("mod"), tr("mods"))
                        };
                        let stats = truncate_to_fit(p, Face::Regular, 12.0, &stats, cell_w - 72.0);
                        p.text_line(
                            Face::SemiBold,
                            13.5,
                            22.0,
                            tx + 64.0,
                            ty + 6.0,
                            if profile.id == selected {
                                palette::accent()
                            } else {
                                palette::text()
                            },
                            &title,
                        );
                        p.text_line(
                            Face::Regular,
                            12.0,
                            19.0,
                            tx + 64.0,
                            ty + 28.0,
                            palette::muted(),
                            &stats,
                        );
                    }
                    hits.push(hit);
                }
                cy += recents_h;
            }
        } else if all {
            heading(
                ui,
                hits,
                tr("Recents"),
                if inline {
                    tr("Game log")
                } else {
                    tr("Show all")
                },
                if inline {
                    ButtonId::OpenLog
                } else {
                    ButtonId::OpenMods
                },
                cy,
            );
            let ty = cy + head_h;
            let (cover, gap) = recent_cover_and_gap(recent_art, w, portrait_phone);
            let pitch = recent_art + gap;
            let offset = self.phone_shelves[0].place(
                [x, ty.max(top), x + w, (ty + recent_art + 42.0).min(end)],
                profiles.len() as f32 * pitch - gap,
            );
            for (slot, (i, profile)) in ordered.enumerate() {
                let tx = x + slot as f32 * pitch - offset;
                if tx + recent_art <= bleed_x || tx >= bleed_x + bleed_w || ty + recent_art + 42.0 <= top || ty >= paint_end {
                    continue;
                }
                if let Some(p) = ui.paint() {
                    self.draw_cover(p, &profile.id, tx, ty, cover);
                    let title = truncate_to_fit(p, Face::SemiBold, 13.0, &profile.name, recent_art);
                    p.text_line(
                        Face::SemiBold,
                        13.0,
                        20.0,
                        tx,
                        ty + recent_art + 4.0,
                        palette::text(),
                        &title,
                    );
                    let count = if self.backend.profile_kind(&profile.id).is_vanilla() {
                        tr("Vanilla").to_owned()
                    } else {
                        super::widgets::count_label(profile.mods, tr("mod"), tr("mods"))
                    };
                    let count = truncate_to_fit(p, Face::Regular, 12.0, &count, recent_art);
                    p.text_line(Face::Regular, 12.0, 18.0, tx, ty + recent_art + 22.0, palette::muted(), &count);
                }
                hits.push(HitRect {
                    id: ButtonId::SelectProfile(i),
                    x: tx,
                    y: ty,
                    w: recent_art,
                    h: recent_art + 42.0,
                });
            }
            cy += recents_h;
            if let Some(p) = ui.paint() {
                p.text_line(
                    Face::SemiBold,
                    if portrait_phone { 20.0 } else { 22.0 },
                    40.0,
                    x,
                    cy,
                    palette::text(),
                    tr("Announcements"),
                );
            }
            let news_y = cy + news_head_h;
            let sources = [true, false]; // GitHub and Discord, respectively.
            let page_count = if dual_news { sources.len() } else { 1 };
            if dual_news {
                let visible_y = news_y.max(top);
                let visible_h = ((news_y + card_h).min(end) - visible_y).max(0.0);
                if visible_h > 0.0 {
                    self.phone_news.place((x, visible_y, news_rail.width, visible_h), news_rail);
                }
            }
            let frame = self.phone_news.frame(page_count, Instant::now(), self.motion.on.get());
            if dual_news {
                let first_vertex = ui.paint().map(|p| p.batch.vertices.len());
                let position = frame.position.unwrap_or(frame.page as f32);
                for (page, offset) in news_rail.cards(position, page_count) {
                    let first_hit = hits.len();
                    self.news_card_variant(ui, hits,
                        x + offset, news_y, news_w, card_h, sources[page]);
                    // Adjacent previews and moving cards are never action targets.
                    if frame.position.is_some() || page != frame.page {
                        hits.truncate(first_hit);
                    }
                }
                super::widgets::clip_list_paint(ui, first_vertex, bleed_x, news_y, news_rail.width.max(bleed_w), card_h);
            } else {
                self.news_card_variant(ui, hits, x, news_y, news_w, card_h, github_news);
            }
            cy += news_h;
        } else if inline {
            heading(
                ui,
                hits,
                tr("Discover"),
                tr("Game log"),
                ButtonId::OpenLog,
                cy,
            );
            cy += 44.0;
        }
        // Keep Home discovery art nearly square in portrait at every tile size.
        let compact_corners = !self.desktop && !landscape;
        for (label, kind, slot, items) in shelves {
            let (link, target) = (
                if self.desktop { tr("Browse") }
                else if portrait_news && !all && grouped.is_none() { "" }
                else { tr("Show all") },
                ButtonId::Discover(kind),
            );
            heading(ui, hits, label, link, target, cy);
            let offset = if horizontal {
                let ty = cy + head_h;
                self.phone_shelves[slot].place(
                    [x, ty.max(top), x + w, (ty + art + 45.0).min(end)],
                    items.len() as f32 * (art + 12.0) - 12.0,
                )
            } else {
                0.0
            };
            let cols = if horizontal { items.len().max(1) } else { visible };
            let height = art + if self.desktop { 24.0 } else { 45.0 };
            for (position, &(i, name)) in items.iter().enumerate() {
                let tx = x + (position % cols) as f32 * (art + 12.0) - offset;
                let ty = cy + head_h + (position / cols) as f32 * row_h;
                if tx + art <= bleed_x || tx >= bleed_x + bleed_w || ty + height <= top || ty >= paint_end {
                    continue;
                }
                if let Some(p) = ui.paint() {
                    let project = self.catalogue_hit(kind, i);
                    let icon = self.catalogue_result_art(ButtonId::FindProject(kind, i), &source);
                    let tile_radius = ui_theme::discover_art_radius(art);
                    super::pack_catalog::draw_catalogue_tile(p, (tx, ty, art), name, icon,
                        compact_corners, if compact_corners { tile_radius } else { 8.0 },
                        if compact_corners { tile_radius } else { art * 0.15 });
                    let size = if self.desktop { 12.0 } else { 13.5 };
                    let title = truncate_to_fit(p, Face::SemiBold, size, name, art);
                    p.text_line(Face::SemiBold, size, 24.0, tx, ty + art, palette::text(), &title);
                    if !self.desktop {
                        // The mod registry publishes a version but no author.
                        let meta = match (&source, kind) {
                            (crate::launcher_backend::ModSearch::Done(mods), ProfileContent::Mods) => {
                                mods.get(i).map(|m| m.version.as_str())
                            }
                            _ => project.map(|(_, item)| item.author.as_str()),
                        };
                        if let Some(meta) = meta {
                            let meta = truncate_to_fit(p, Face::Regular, 12.0, meta, art);
                            p.text_line(
                                Face::Regular,
                                12.0,
                                18.0,
                                tx,
                                ty + art + 24.0,
                                palette::muted(),
                                &meta,
                            );
                        }
                    }
                }
                hits.push(HitRect {
                    id: self.home_discovery_target(kind, i),
                    x: tx,
                    y: ty,
                    w: art,
                    h: height,
                });
            }
            if blank(kind, items.len()) {
                if let Some(p) = ui.paint() {
                    let radius = if compact_corners { ui_theme::discover_art_radius(art) } else { 8.0 };
                    let tiles = (0..).map(|i| x + i as f32 * (art + 12.0));
                    for tx in tiles.take_while(|tx| *tx < bleed_x + bleed_w) {
                        let ty = cy + head_h;
                        p.rounded(tx, ty, art, art, radius, palette::surface());
                        p.rounded(tx, ty + art + 8.0, art * 0.7, 10.0, 5.0, palette::surface());
                        p.rounded(tx, ty + art + 29.0, art * 0.4, 8.0, 4.0, palette::surface());
                    }
                }
            } else if items.is_empty()
                && let Some(p) = ui.paint()
            {
                let (pending, failed) = shelf_state(kind);
                let label = remote_empty_label(pending, failed,
                    "No featured projects available.", "Could not load featured projects.");
                let no_mods = (kind == ProfileContent::Mods && !pending && !failed)
                    .then(|| self.backend.search_game_without_mods())
                    .flatten()
                    .map(|game| trf("No mods for {game} yet.", &[("game", &game)]));
                let text = no_mods.as_deref().unwrap_or_else(|| tr(label));
                let text = truncate_to_fit(p, Face::Regular, 13.0, text, w);
                p.text_line(
                    Face::Regular,
                    13.0,
                    25.0,
                    x,
                    cy + head_h,
                    palette::muted(),
                    &text,
                );
            }
            cy += shelf_height(items.len().max(usize::from(blank(kind, items.len()))));
        }
        if let Some((kind, label)) = from_device {
            heading(ui, hits, tr("From your device"), "", ButtonId::ImportFile(kind), cy);
            super::widgets::draw_button(
                ui, hits, ButtonId::ImportFile(kind), x, cy + head_h, w.min(220.0), 44.0,
                super::widgets::Tone::Secondary, label,
            );
        }
        if let Some(mark) = start
            && prev != (self.desktop_feed, self.feed_filter)
        {
            let k = self.motion.ease(since, 0.0, 0.18);
            super::motion::shape(ui, mark, 0.4 + 0.6 * k, 0.0, 5.0 * (1.0 - k), 1.0, x, top);
        }
        let clip_mark = if paint_end > end {
            // Feed pixels may continue below the dock; rectangles and the scroll
            // extent still use the original viewport so hidden cards aren't actionable.
            super::widgets::clip_list_paint(ui, start, bleed_x, top, bleed_w, paint_end - top);
            None
        } else {
            start
        };
        super::widgets::clip_list(ui, hits, clip_mark, hit_start, bleed_x, top, bleed_w, viewport);
    }

    fn mobile_profile(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        end: f32,
        id: &str,
        profiles: &[Profile],
        setup: &Setup,
        unobstructed: bool,
    ) {
        let Some(profile) = profiles.iter().find(|p| p.id == id) else {
            return;
        };
        // Leave a scrollable landing space above the floating landscape dock.
        let dock_gap = if ui.ro().w > ui.ro().h { 10.0 } else { 0.0 };
        let h = (end - y - dock_gap).max(0.0);
        let portrait = h > 360.0 && ui.ro().w < ui.ro().h;
        let d = 44.0;
        let portrait_toolbar = portrait && self.android_add_sheet_enabled();
        let static_android_hero = portrait_toolbar && ui.ro().w < 600.0
            && !self.installed_search_focused && self.phone_installed.is_none();
        // Android can reserve more top space for edge swipes than its cutout or actual
        // visible bar needs. Only this stationary, tap-oriented hero opts into the latter.
        let static_top = if static_android_hero {
            self.portrait_static_top()
        } else {
            self.safe.top
        };
        let hero_y = if portrait { static_top + 10.0 } else { y + 6.0 };
        // Vacant portrait header: share its safe first row with the centered cover.
        // A status row still owns its space and the compact layout stays unchanged.
        let share_header = portrait && unobstructed && y >= hero_y;
        let leading_rail = if share_header { x.min(self.safe.left + 6.0) } else { x };
        let trailing_rail = (ui.ro().w - leading_rail - d).min(ui.ro().w - self.safe.right - d);
        let y = if share_header { hero_y } else { y };
        let h = (end - y - dock_gap).max(0.0);
        let first = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();
        let transfer = if portrait_toolbar && self.phone_first_download_active()
            && self.first_download.as_ref().is_some_and(|job| job.owner == id)
        { self.backend.setup_download() } else { None };
        let play = portrait && (portrait_toolbar || w >= 290.0)
            && (transfer.is_some() || self.launch_control(setup, Some(profile)).is_some());
        let tools = portrait_toolbar.then(|| PortraitDetailTools::layout(w, play));
        let trailing_y = tools.map_or(0.0, |tools| tools.trailing_y);
        let hero_inset = if share_header { 92.0 } else { 102.0 };
        // On shorter phones make room for tabs, empty copy and the full stacked
        // Discover hit instead of leaving its visible portion as a cramped target.
        // A very short window can still scroll the album instead of hiding the cover.
        let content_space = if portrait_toolbar {
            (h - hero_inset - 64.0 - trailing_y - DETAIL_CONTENT_RESERVE).max(96.0)
        } else {
            f32::INFINITY
        };
        let base_art = if portrait {
            // Reserve a real gutter in coordinates, rather than two extra inset columns.
            // The back target remains disjoint even as the album scrolls behind its row.
            let gutter = DETAIL_HERO_TOOL_GAP;
            let clear_back = 2.0 * (x + w * 0.5 - leading_rail - d - gutter);
            let clear_tools = if portrait_toolbar {
                clear_back.min(2.0 * (trailing_rail - (x + w * 0.5) - gutter))
            } else {
                clear_back
            };
            (ui.ro().w * 0.65)
                .min(h * 0.40)
                .min(w)
                .min(clear_tools.max(0.0))
                .min(content_space)
                .min(300.0)
        } else {
            46.0
        };
        // Size and position the square independently of the lower rhythm. Keep the
        // compact layout when there is no spare height and pin Back/More during reveal.
        let spare = if portrait_toolbar { content_space - base_art } else { 0.0 };
        let proportion = (spare / DETAIL_RHYTHM_EXTRA).clamp(0.0, 1.0);
        // Preserve the layout height and action row independently of the artwork.
        let layout_art = base_art * (1.0 - 0.02 * proportion);
        let reveal_fraction = if portrait_toolbar { self.phone_installed_reveal_fraction(id) } else { 0.0 };
        let optics = PhoneHeroOptics::new(static_android_hero && share_header, proportion, reveal_fraction);
        let art = if static_android_hero && share_header {
            base_art * optics.art_scale
        } else {
            layout_art * (1.0 - DETAIL_COVER_TRIM * proportion)
        };
        let cover_offset = 4.0 * proportion;
        let nominal_back_y = hero_y - 5.0 * proportion;
        let back_y = if static_android_hero && share_header {
            // Back and More share a row just below the reserved status band.
            (nominal_back_y - 1.0 + optics.control_drop).max(static_top)
        } else {
            nominal_back_y
        };
        // Spend only height left after the full content target. Reserve an open search too.
        let search = if self.installed_search.is_some() { 44.0 } else { 0.0 };
        let rhythm = PortraitDetailRhythm::from_spare_height(spare - search);
        // Below the round Back/More targets: a dedicated entry row, not an IME over the album.
        let revealed = portrait_toolbar && self.phone_installed_revealed(id);
        let entry_space = super::phone_search_motion::TRAVEL * reveal_fraction;
        let hero = if portrait { layout_art + cover_offset + hero_inset + rhythm.tools + entry_space } else { 58.0 };
        let prefix = hero + if portrait { 64.0 + trailing_y } else { 49.0 };
        let view_h = (h - prefix).max(if portrait { 300.0 } else { 154.0 })
            .max(if self.detail_all_active(ui, w) { 51.0 + self.detail_all_height(id) } else { 0.0 });
        let limit = (prefix + view_h - h).max(0.0);
        self.feed_limit.set(limit);
        let top = y - self.feed_scroll.get().min(limit);
        let ax = if portrait { x + (w - art) * 0.5 } else { x + 56.0 };
        // Preserve the installed-search geometry once its pull is open.
        let rest_lift = if static_android_hero && share_header {
            DETAIL_HERO_REST_LIFT * proportion
                * (1.0 - (entry_space / super::phone_search_motion::TRAVEL).clamp(0.0, 1.0))
        } else {
            0.0
        };
        let hero_art_y = top + cover_offset + entry_space
            + if share_header { 0.0 } else if portrait { 10.0 } else { 6.0 }
            - rest_lift;
        let ay = hero_art_y + proportion + optics.art_drop;
        // Both 44dp discs breathe at the outer edge when there is real clearance.
        // On a narrow or asymmetric safe area reduce the extra inset, not the targets
        // or cover; the cover's visual gutter stays intact as the page scrolls.
        let tool_inset = if portrait_toolbar && share_header {
            let preferred = if static_android_hero {
                PHONE_DETAIL_HERO_SIDE_INSET
            } else {
                DETAIL_HERO_SIDE_INSET
            };
            (self.safe.left + preferred - leading_rail)
                .min(ax - leading_rail - d - DETAIL_HERO_TOOL_GAP)
                .min(trailing_rail - ax - art - DETAIL_HERO_TOOL_GAP)
                .max(0.0)
        } else {
            0.0
        };
        let back_x = leading_rail + tool_inset;
        // Mirror the complete 44dp control, not just its icon, inside the safe rails.
        let options_x = trailing_rail - tool_inset;
        let tint = self.cover_tint(id);
        // Portrait: full bleed, from the screen's top (under the status bar) to its sides,
        // square. Landscape keeps its inset card.
        let (hx, hw, hy) = if portrait {
            (0.0, ui.ro().w, top - y)
        } else {
            (x - 5.0, w + 10.0, top)
        };
        if let Some(p) = ui.paint() {
            if portrait_toolbar {
                phone_album_backdrop(p, hw, hy, top + hero + 28.0, tint);
            } else {
                let page = palette::page();
                let radius = if portrait { 0.0 } else { 11.0 };
                let seam = super::desktop::landscape(p, hx, hy, hw, top + hero - hy, tint, radius, page);
                super::desktop::fade(p, hx, top + hero, hw, 190.0, 0.0, seam, page, false);
            }
            if portrait {
                self.draw_album_cover(p, id, ax, ay, art);
            } else {
                self.draw_cover(p, id, ax, ay, art);
            }
            let tx = if portrait { x } else { ax + art + 12.0 };
            let title_size = if portrait_toolbar { DETAIL_TITLE_SIZE } else if portrait { 28.0 } else { 23.0 };
            let name = truncate_to_fit(p, Face::SemiBold, title_size, &profile.name, x + w - tx - 4.0);
            if portrait_toolbar {
                let cover_bottom = hero_art_y + layout_art + optics.text_drop;
                // A smaller existing SemiBold in the same box, nudged down to keep
                // its optical baseline. No substitute font or tracking of user names.
                p.text_line(Face::SemiBold, title_size, 30.0, tx, cover_bottom + 18.0 + rhythm.title, palette::text(), &name);
                let by = cover_bottom + 47.0 + rhythm.author;
                let game_y = if let Some(account) = self.backend.account() {
                    let name = super::widgets::account_short(&account);
                    let head = self.backend.cached_player_head(&account);
                    super::widgets::draw_avatar(p, tx, by + 2.0, 20.0, head.as_ref(), name);
                    let fit = truncate_to_fit(p, Face::SemiBold, 14.0, name, w - 32.0);
                    p.text_line(Face::SemiBold, 14.0, 24.0, tx + 27.0, by, palette::text(), &fit);
                    cover_bottom + 72.0 + rhythm.meta
                } else {
                    by
                };
                let version = format!("Minecraft {}", self.backend.profile_game(id));
                let playtime = match self.backend.profile_playtime_seconds(id) {
                    None => tr("No playtime recorded").to_owned(),
                    Some(s) => {
                        let time = format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                        trf("Playtime: {time}", &[("time", &time)])
                    }
                };
                let info = format!("{version} · {playtime}");
                let info = if p.measure(Face::Regular, 13.0, &info) <= w - 6.0 {
                    info
                } else {
                    truncate_to_fit(p, Face::Regular, 13.0, &playtime, w - 6.0)
                };
                p.text_line(Face::Regular, 13.0, 20.0, tx, game_y, palette::body(), &info);
            } else if portrait {
                p.text_line(
                    Face::SemiBold,
                    12.0,
                    18.0,
                    tx,
                    ay + art + 14.0,
                    palette::body(),
                    tr("Minecraft profile"),
                );
                p.text_line(
                    Face::SemiBold,
                    title_size,
                    29.0,
                    tx,
                    ay + art + 32.0,
                    palette::text(),
                    &name,
                );
                let stats = format!("Minecraft {} · {}", profile.game, profile_stats_line(profile));
                let stats = truncate_to_fit(p, Face::Regular, 12.0, &stats, w - 14.0);
                p.text_line(
                    Face::Regular,
                    12.0,
                    24.0,
                    tx,
                    ay + art + 62.0,
                    palette::body(),
                    &stats,
                );
            } else {
                p.text_line(Face::SemiBold, title_size, hero, tx, top, palette::text(), &name);
            }
        }
        if self.editable_profile_cover(id) {
            hits.push(HitRect {
                id: ButtonId::EditIcon,
                x: ax,
                y: ay,
                w: art,
                h: art,
            });
        }
        let by = top + hero + if portrait { 10.0 } else { 2.0 };
        if let Some(tools) = tools {
            let cy = by + DETAIL_TOOL * 0.5;
            let add = self.detail_add_action(self.profile_content);
            let imported = self.profile_content == ProfileContent::Imported;
            // The Android down shortcut opens owner-scoped management; other layouts retain
            // their existing Imported tab. No picker starts until explicit Import files.
            let import = id != VANILLA && id == self.backend.selected_profile() && !imported;
            let add_target = HitRect { id: add, x, y: by, w: DETAIL_TOOL, h: DETAIL_TOOL };
            let import_target = HitRect {
                id: if self.can_show_phone_imported(ui.ro().w, ui.ro().h) {
                    ButtonId::PhoneImported(super::phone_imported::Command::Open)
                } else {
                    ButtonId::SelectProfileContent(ProfileContent::Imported)
                },
                x: x + tools.import, y: by, w: DETAIL_TOOL, h: DETAIL_TOOL,
            };
            let share_target = HitRect {
                id: ButtonId::PhoneDetail(super::phone_detail::Command::ToolbarShare),
                x: x + tools.share, y: by, w: DETAIL_TOOL, h: DETAIL_TOOL,
            };
            if let Some(p) = ui.paint() {
                for hit in [Some(add_target), import.then_some(import_target), Some(share_target)].into_iter().flatten() {
                    if hit.contains(p.cursor) {
                        p.rounded(hit.x, hit.y, hit.w, hit.h, DETAIL_TOOL * 0.5, palette::surface_hover());
                    }
                }
                super::widgets::draw_icon_plus_ring(p, x + DETAIL_TOOL * 0.5, cy, super::widgets::PHONE_ADD_RING_DP, palette::text());
                let import_ink = if id == VANILLA {
                    color::with_alpha(palette::body(), 0.46)
                } else if imported {
                    palette::accent()
                } else {
                    palette::body()
                };
                if !contour::draw(p, Icon::DownloadRing, x + tools.import + DETAIL_TOOL * 0.5, cy, 28.0, import_ink) {
                    super::widgets::tabler(
                        p, x + tools.import + DETAIL_TOOL * 0.5, cy, 28.0,
                        &["M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0 -20",
                          "M12 7v10 M8.5 13.5l3.5 3.5 3.5-3.5"],
                        import_ink,
                    );
                }
                super::phone_detail::draw_share(p, share_target.x + DETAIL_TOOL * 0.5, cy, 24.0, palette::body());
            }
            hits.push(add_target);
            if import {
                hits.push(import_target);
            }
            hits.push(share_target);
            let ty = by + tools.trailing_y;
            let chips_fit = self.detail_chip_layout(ui) && w >= 236.0;
            let search_x = if chips_fit { tools.search } else { (tools.search - DETAIL_TOOL).max(0.0) };
            super::desktop::tool(ui, hits, ButtonId::OpenPhoneInstalledFromToolbar, x + search_x, ty, DETAIL_TOOL);
            if !chips_fit {
                super::desktop::tool(ui, hits, ButtonId::SortContents, x + tools.search, ty, DETAIL_TOOL);
            }
            if let Some(play_x) = tools.play {
                if let Some(transfer) = transfer {
                    self.draw_profile_prep_transfer(ui,hits,x+play_x,ty-3.5,DETAIL_PLAY,transfer);
                } else {
                    self.draw_play_action(ui, hits, x + play_x, ty - 3.5, DETAIL_PLAY, DETAIL_PLAY,
                        &self.backend.account(), setup, profiles, true);
                }
            }
        } else {
            let right = if play {
                self.draw_play_action(ui, hits, x + w - 51.0, by - 3.5, 51.0, 51.0, &self.backend.account(), setup, profiles, false);
                x + w - 57.0
            } else {
                x + w
            };
            let add_w = (right - x - 140.0).clamp(88.0, 120.0);
            let imported = self.profile_content == super::ProfileContent::Imported;
            draw_button(
                ui,
                hits,
                self.detail_add_action(self.profile_content),
                x,
                by,
                add_w,
                44.0,
                Tone::Chip,
                if imported { tr("Import") } else { tr("+ Add content") },
            );
            // The expanded landscape player already owns the active profile's ellipsis.
            // Keep exactly one route to its menu, including after the player is collapsed.
            let has_player_panel = !self.mobile_panel_hidden
                && super::shell::launch_width(
                    ui.ro().w - self.safe.left - self.safe.right,
                    ui.ro().h - self.safe.top - self.safe.bottom,
                    true,
                ) > 0.0;
            if !has_player_panel {
                super::desktop::tool(
                    ui,
                    hits,
                    ButtonId::ProfileOptions,
                    x + add_w + 4.0,
                    by,
                    44.0,
                );
            }
            super::desktop::tool(ui, hits, ButtonId::SearchInstalled, right - 88.0, by, 44.0);
            super::desktop::tool(ui, hits, ButtonId::SortContents, right - 44.0, by, 44.0);
        }
        self.installed_content(
            ui, hits, x, top + prefix, w, top + prefix + view_h, Some((y, y + h)), id,
        );
        if portrait {
            // The hero reaches the screen's top and sides; taps stay in the list.
            super::widgets::clip_list(ui, hits, None, first_hit, x - 5.0, y, w + 10.0, h);
            let (sw, bottom) = (ui.ro().w, y + h);
            super::widgets::clip_list(ui, &mut Vec::new(), first, 0, 0.0, 0.0, sw, bottom);
        } else {
            super::widgets::clip_list(ui, hits, first, first_hit, x - 5.0, y, w + 10.0, h);
        }
        self.installed_sort_menu(ui, hits, x, (by + trailing_y + DETAIL_TOOL).max(y), w, y + h);
        // Back returns to the originating page. In the portrait header both controls
        // sit on the same quiet scrim for contrast over bright covers.
        if let Some(p) = ui.paint() {
            let control_scrim = color::hex(0x000000, 85);
            p.rounded(back_x, back_y, d, d, d * 0.5, control_scrim);
            super::widgets::draw_icon_back_arrow(p, back_x + d * 0.5, back_y + d * 0.5, palette::text());
            if portrait_toolbar {
                p.rounded(options_x, back_y, d, d, d * 0.5, control_scrim);
                if !contour::draw(p, Icon::MoreV, options_x + d * 0.5, back_y + d * 0.5, 25.0, palette::text()) {
                    for offset in [-5.5, 0.0, 5.5] {
                        p.rounded(options_x + d * 0.5 - 1.5, back_y + d * 0.5 + offset - 1.5,
                            3.0, 3.0, 1.5, palette::text());
                    }
                }
            }
        }
        hits.push(HitRect { id: self.mobile_detail_back(), x: back_x, y: back_y, w: d, h: d });
        if portrait_toolbar {
            hits.push(HitRect { id: ButtonId::ProfileOptions, x: options_x, y: back_y, w: d, h: d });
            let bar_y = top + 52.0;
            // The same header boundary controls clipping and scroll-driven dismissal.
            let available_scroll = y + 52.0 - (back_y + d + 4.0);
            if revealed && unobstructed && available_scroll >= 0.0 && y + 96.0 <= y + h {
                self.phone_installed_reveal.cover_scroll_limit.set(Some(available_scroll));
            }
            // Arm only from the middle of the album art, away from chrome, toolbar and chips.
            if !revealed && unobstructed && self.feed_scroll.get() <= 1.0 {
                let left = ax + art * 0.20;
                let origin_y = (ay + art * 0.16).max(back_y + d + 8.0);
                let end_y = (ay + art * 0.82).min(y + h);
                if end_y > origin_y {
                    self.phone_installed_reveal.bounds.set(Some((left, origin_y, art * 0.60, end_y - origin_y)));
                }
            }
            // The entry can become visible during a pull, but never owns input during
            // the drag or before the committed open position is almost settled.
            let dragging = self.phone_installed_entry_dragging(id);
            let alpha = ((entry_space - 56.0) / 44.0).clamp(0.0, 1.0);
            let in_bounds = bar_y >= back_y + d + 4.0 && bar_y + 44.0 <= y + h;
            if (revealed || dragging) && alpha > 0.0 && in_bounds {
                if let Some(p) = ui.paint() {
                    p.rounded(x, bar_y + 3.0, w, 38.0, 5.0, color::with_alpha(palette::card_solid(), 0.80 * alpha));
                    let ink = color::with_alpha(palette::muted(), alpha);
                    draw_icon_search(p, x + 19.0, bar_y + 22.0, 16.0, ink, false);
                    let title = truncate_to_fit(p, Face::Medium, 14.0, tr("Find in profile"), w - 52.0);
                    p.text_line(Face::Medium, 14.0, 44.0, x + 38.0, bar_y, ink, &title);
                }
                if revealed && !dragging && (entry_space - super::phone_search_motion::TRAVEL).abs() <= 4.0 {
                    hits.push(HitRect { id: ButtonId::OpenPhoneInstalled, x, y: bar_y, w, h: 44.0 });
                }
            }
        }
    }

    pub(super) fn draw_installed_import(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>) {
        use crate::launcher_backend::ImportKind;
        let (uw, uh) = (ui.ro().w, ui.ro().h);
        let w = (uw - self.safe.left - self.safe.right - 24.0).clamp(120.0, 440.0);
        let available = (uh - self.safe.top - self.safe.bottom - 16.0).max(120.0);
        let options = [
            (ImportKind::World, tr("Import World")),
            (ImportKind::Mod, tr("Import Mod")),
            (ImportKind::ResourcePack, tr("Import Resource Pack")),
            (ImportKind::ShaderPack, tr("Import Shader Pack")),
            (ImportKind::TouchLayout, tr("Import Touch Layout")),
        ];
        let options: Vec<_> = options.into_iter()
            .filter(|(kind, _)| !(self.desktop && *kind == ImportKind::TouchLayout))
            .filter(|(kind, _)| !self.blocked_named_vanilla_import(*kind, &self.import_profile(*kind)))
            .collect();
        let rows = options.len().max(1);
        let pitch = ((available - 70.0) / rows as f32).clamp(26.0, 48.0);
        let h = 70.0 + rows as f32 * pitch;
        let x = self.safe.left + (uw - self.safe.left - self.safe.right - w) * 0.5;
        let y = self.safe.top + ((uh - self.safe.top - self.safe.bottom - h) * 0.5).max(4.0);
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, uw, uh, 0.0, color::with_alpha(palette::bg_outer(), 0.62));
        }
        draw_plate(ui, x, y, w, h, palette::border());
        hits.push(HitRect { id: ButtonId::CloseInstalledImport, x: 0.0, y: 0.0, w: uw, h: uh });
        if let Some(p) = ui.paint() {
            let title = truncate_to_fit(p, Face::SemiBold, 18.0, tr("Import from device"), w - 68.0);
            p.text_line(Face::SemiBold, 18.0, 48.0, x + 16.0, y, palette::text(), &title);
        }
        draw_button(ui, hits, ButtonId::CloseInstalledImport, x + w - 48.0, y + 6.0,
            38.0, 38.0, Tone::Ghost, "×");
        for (i, (kind, label)) in options.into_iter().enumerate() {
            draw_button(ui, hits, ButtonId::ImportFile(kind), x + 12.0, y + 51.0 + i as f32 * pitch,
                w - 24.0, pitch - 3.0, Tone::Secondary, label);
        }
    }

    fn installed_sort_menu(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        anchor_y: f32,
        w: f32,
        end: f32,
    ) {
        use super::InstalledOrder;
        let bottom_sheet = self.detail_chip_layout(ui);
        if !bottom_sheet {
            self.installed_sort_motion.clear();
            if !self.installed_sort_open { return; }
        }
        let all = self.detail_all_active(ui, w);
        let mods = all || self.profile_content == super::ProfileContent::Mods;
        let imported = !all && self.profile_content == super::ProfileContent::Imported;
        if bottom_sheet {
            use InstalledOrder::*;
            let on = |order| self.installed_order == order;
            let mut rows = vec![
                (ButtonId::SetInstalledOrder(Profile), tr("Profile order"), on(Profile)),
                (ButtonId::SetInstalledOrder(Name), tr("Name"), on(Name)),
            ];
            if imported {
                rows.push((ButtonId::SetInstalledOrder(Size), tr("Size"), on(Size)));
            } else if mods {
                rows.push((ButtonId::SetInstalledOrder(Enabled), tr("Enabled first"), on(Enabled)));
                rows.push((ButtonId::ToggleInstalledEnabled, tr("Enabled only"), self.installed_enabled_only));
            }
            self.draw_sort_sheet(ui, hits, &rows);
            return;
        }
        let menu_h = if mods { 176.0 } else if imported { 134.0 } else { 92.0 };
        let menu_w = w.min(212.0);
        let left = x + w - menu_w;
        let top = anchor_y.min(end - menu_h).max(self.safe.top + 8.0);
        hits.push(HitRect {
            id: ButtonId::CloseInstalledSort, x, y: top, w, h: (end - top).max(menu_h),
        });
        if let Some(p) = ui.paint() {
            p.rounded(left, top, menu_w, menu_h, 12.0, palette::surface());
            p.border(left, top, menu_w, menu_h, 12.0, palette::border());
        }
        for (i, (order, label)) in [
            (InstalledOrder::Profile, tr("Profile order")),
            (InstalledOrder::Name, tr("Name")),
            if imported {
                (InstalledOrder::Size, tr("Size"))
            } else {
                (InstalledOrder::Enabled, tr("Enabled first"))
            },
        ].into_iter().take(if mods || imported { 3 } else { 2 }).enumerate() {
            draw_button(
                ui, hits, ButtonId::SetInstalledOrder(order), left + 4.0,
                top + 4.0 + 42.0 * i as f32, menu_w - 8.0, 42.0,
                if self.installed_order == order { Tone::Secondary } else { Tone::Ghost }, label,
            );
        }
        if mods {
            draw_button(
                ui, hits, ButtonId::ToggleInstalledEnabled, left + 4.0, top + 130.0,
                menu_w - 8.0, 42.0,
                if self.installed_enabled_only { Tone::Secondary } else { Tone::Ghost },
                tr("Enabled only"),
            );
        }
    }

    /// "Sort by" from the bottom: a profile's contents and the Profiles list.
    pub(super) fn draw_sort_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, rows: &[(ButtonId, &str, bool)],
    ) {
        const HEAD: f32 = 57.0;
        let Some(frame) = self.installed_sort_motion.frame(
            self.installed_sort_open.then_some(()), Instant::now(), self.motion.on.get(),
        ) else { return; };
        let (screen_w, screen_h) = (ui.ro().w, ui.ro().h);
        let bottom = screen_h - self.safe.bottom;
        let pitch = ((bottom - self.safe.top - HEAD) / rows.len() as f32).clamp(44.0, 60.0);
        let rest_top = (bottom - HEAD - rows.len() as f32 * pitch).max(self.safe.top);
        let travel = screen_h - rest_top;
        let top = rest_top + frame.slide(travel);
        let left = self.safe.left;
        let width = screen_w - left - self.safe.right;
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, screen_w, screen_h, 0.0, color::hex(0x000000, (135.0 * frame.scrim).round() as u8));
            p.rounded(left, top, width, travel + 20.0, 20.0, color::hex(0x202020, 255));
            p.rounded(left + (width - 36.0) * 0.5, top + 10.0, 36.0, 4.0, 2.0, color::hex(0x636363, 255));
            let title = truncate_to_fit(p, Face::SemiBold, 16.0, tr("Sort by"), width - 32.0);
            let title_w = p.measure(Face::SemiBold, 16.0, &title);
            p.text_line(Face::SemiBold, 16.0, 24.0, left + (width - title_w) * 0.5, top + 28.0, palette::text(), &title);
            p.rounded(left, top + 53.5, width, 1.0, 0.0, color::hex(0x404040, 255));
        }
        for (i, &(id, label, on)) in rows.iter().enumerate() {
            let y = top + HEAD + i as f32 * pitch;
            if let Some(p) = ui.paint() {
                let label = truncate_to_fit(p, Face::Regular, 16.0, label, width - 72.0);
                p.text_line(Face::Regular, 16.0, pitch, left + 16.0, y, palette::text(), &label);
                if on { draw_icon_check(p, left + width - 28.0, y + pitch * 0.5, 27.0, palette::accent()); }
            }
            let row = HitRect { id, x: left, y, w: width, h: pitch };
            if frame.actionable() && y + pitch <= bottom + 0.5 { hits.push(row); }
        }
    }

    pub(super) fn detail_chip_layout(&self, ui: &Canvas<'_, '_>) -> bool {
        !self.desktop && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail && ui.ro().w < ui.ro().h
            && ui.ro().w - self.safe.left - self.safe.right >= 244.0
    }

    fn detail_content_chips(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        (x, y, w): (f32, f32, f32), selected: &str,
    ) -> f32 {
        let paint_h = 34.0;
        let font = 13.0;
        let cover = self.cover_tint(selected);
        use super::ProfileContent::{Mods, Packs, Shaders};
        let chips = [
            (tr("All"), ButtonId::DetailAllContent),
            (tr("Packs"), ButtonId::SelectProfileContent(Packs)),
            (tr("Shaders"), ButtonId::SelectProfileContent(Shaders)),
            (tr("Mods"), ButtonId::SelectProfileContent(Mods)),
            (tr("Sort"), ButtonId::SortContents),
        ];
        let measures = std::array::from_fn(|index| {
            let (label, id) = &chips[index];
            ui.ro().measure(Face::SemiBold, font, label)
                + if *id == ButtonId::SortContents { DETAIL_CHIP_SORT_INSET } else { 0.0 }
        });
        let (layout, rows) = detail_chip_positions(w, measures);
        for ((label, id), [offset, top, width, pad]) in chips.into_iter().zip(layout) {
            let tx = x + offset;
            let ty = y + top;
            let active = if self.phone_detail_all.selected {
                id == ButtonId::DetailAllContent
            } else {
                id == ButtonId::SelectProfileContent(self.profile_content)
            };
            if let Some(p) = ui.paint() {
                let fill = if active { palette::mix(cover, color::hex(0xffffff, 255), 0.15) } else { palette::pill() };
                let ink = if active { color::hex(0x141414, 255) } else { palette::text() };
                let inset = if id == ButtonId::SortContents { DETAIL_CHIP_SORT_INSET } else { 0.0 };
                p.rounded(tx, ty + 5.0, width, paint_h, paint_h * 0.5, fill);
                // Only a single label wider than the whole row needs truncation.
                let fit = truncate_to_fit(p, Face::SemiBold, font, label, width - inset - pad * 2.0);
                let tw = p.measure(Face::SemiBold, font, &fit);
                let left = tx + (width - tw - inset) * 0.5;
                if inset > 0.0 && !contour::draw(p, Icon::Sort, left + 9.0, ty + 22.0, 22.0, ink) {
                    super::widgets::tabler(p, left + 9.0, ty + 22.0, 22.0,
                        super::widgets::PHONE_SORT_GLYPH, ink);
                }
                p.text_line(Face::SemiBold, font, paint_h, left + inset, ty + 5.0, ink, &fit);
            }
            hits.push(HitRect { id, x: tx, y: ty, w: width, h: DETAIL_CHIP_ROW });
        }
        7.0 + DETAIL_CHIP_ROW * rows as f32
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_installed_search_field(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, y: f32, w: f32, height: f32, input: &str,
    ) {
        let field = HitRect {
            id: ButtonId::FocusInstalledSearch,
            x,
            y,
            w,
            h: height,
        };
        if let Some(p) = ui.paint() {
            let portrait = self.phone_installed.is_some();
            let inset = if portrait { 4.0 } else { 0.0 };
            let radius = if portrait { 4.0 } else { 8.0 };
            let field_fill = if portrait { palette::pill() } else { palette::surface_hover() };
            p.rounded(x, field.y + inset, w, field.h - 2.0 * inset, radius, field_fill);
            if self.installed_search_focused && !portrait {
                p.border(x, field.y + inset, w, field.h - 2.0 * inset, radius, palette::accent());
            }
            if !portrait {
                draw_icon_search(p, x + 17.0, field.y + field.h * 0.5, 15.0, palette::muted(), false);
            }
            let lead = if portrait { 10.0 } else { 33.0 };
            let face = if portrait && input.is_empty() { Face::SemiBold } else { Face::Regular };
            let label = if input.is_empty() {
                tr(if self.phone_installed.is_some() { "Find in profile" } else { "Search installed content" })
            } else { input };
            let fit = truncate_to_fit(p, face, 14.0, label, w - lead - 14.0);
            p.text_line(
                face, 14.0, field.h, x + lead, field.y,
                if input.is_empty() { palette::muted() } else { palette::text() }, &fit,
            );
            if self.installed_search_focused {
                let caret = if input.is_empty() { 0.0 } else { p.measure(Face::Regular, 14.0, &fit) };
                p.rounded(x + lead + caret, field.y + (field.h - 18.0) * 0.5, 1.0, 18.0, 0.0, palette::text());
            }
        }
        hits.push(field);
    }

    fn installed_content(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        mut y: f32,
        w: f32,
        end: f32,
        visible: Option<(f32, f32)>,
        selected: &str,
    ) {
        use super::{ProfileContent::*, widgets::*};
        self.mod_lists.set(None);
        self.mod_pages.set([1, 1]);
        let vanilla = self.backend.profile_kind(selected).is_vanilla();
        let mods = if vanilla {
            Vec::new()
        } else {
            self.backend.mods(selected)
        };
        let imported = mods.iter().filter(|m| m.local && !m.builtin).count();
        let mut tx = x;
        // Keep the label underline compact without shortening the tap area too far.
        let mut tab_h = if !self.desktop && ui.ro().w > ui.ro().h { 48.0 } else { 51.0 };
        let kind = self.profile_content;
        let cells = [
            ("Packs", Packs, self.pack_count(selected, Packs)),
            ("Shaders", Shaders, self.pack_count(selected, Shaders)),
            ("Mods", Mods, Some(mods.len())),
            ("Imported", Imported, Some(imported)),
        ];
        let chips = self.detail_chip_layout(ui) && w >= 236.0;
        if chips {
            tab_h = self.detail_content_chips(ui, hits, (x, y, w), selected);
        } else {
        for (label, k, count) in cells {
            let label = tr(label);
            let active = kind == k;
            let font = if w >= 600.0 {
                14.0
            } else if w < 325.0 {
                11.5
            } else {
                13.0
            };
            let badge = count.is_some() && (w >= 446.0 || self.desktop && w >= 388.0);
            let bw = if badge { 26.0 } else { 0.0 };
            let gap = if self.desktop {
                if w >= 600.0 { 24.0 } else { 14.0 }
            } else {
                8.0
            };
            let tw = ui.ro().measure(Face::SemiBold, font, label);
            let max_width = (w - gap * 3.0) * 0.25;
            let phone_stacked = !self.desktop && max_width < 68.0;
            let mobile_text = if self.desktop {
                None
            } else {
                count.map(|n| if n > 99 { "99+".to_owned() } else { n.to_string() })
            };
            let badge_w = mobile_text.as_deref().map(|text| {
                ui.ro().measure(Face::SemiBold, 10.0, text) + 10.0
            });
            let preferred = if self.desktop {
                tw + bw + 4.0
            } else {
                let reserve = if phone_stacked { 0.0 } else { badge_w.map_or(0.0, |b| b + 5.0) };
                (tw + reserve + 4.0).max(48.0)
            };
            let width = preferred.min(max_width);
            let tab = HitRect {
                id: ButtonId::SelectProfileContent(k),
                x: tx,
                y,
                w: width,
                h: tab_h,
            };
            if let Some(p) = ui.paint() {
                let ink = if active || tab.contains(p.cursor) {
                    palette::text()
                } else {
                    palette::muted()
                };
                let cy = y + tab_h * 0.5;
                // A missing count changes neither the group baseline nor tab order.
                let reserve = if self.desktop {
                    bw
                } else if phone_stacked {
                    0.0
                } else {
                    badge_w.map_or(0.0, |b| b + 5.0)
                };
                let fit = truncate_to_fit(p, Face::SemiBold, font, label, (width - reserve).max(1.0));
                let (ly, lh) = if phone_stacked { (y + 1.0, 22.0) } else { (y, tab_h) };
                let mobile_geometry = (!self.desktop).then(|| {
                    let label_w = p.measure(Face::SemiBold, font, &fit);
                    phone_tab_visuals(width, label_w, badge_w.filter(|b| *b <= width), phone_stacked)
                });
                let lx = tx + mobile_geometry.map_or(0.0, |g| g.0);
                p.text_line(Face::SemiBold, font, lh, lx, ly, ink, &fit);
                if let (Some(text), Some(badge_w), Some((_, badge_x, _, _))) =
                    (mobile_text.as_deref(), badge_w, mobile_geometry)
                    && badge_w <= width
                {
                    let bx = tx + badge_x;
                    let by = if phone_stacked { y + 24.0 } else { cy - 8.0 };
                    let fill = if active {
                        color::with_alpha(palette::accent(), 0.18)
                    } else {
                        color::hex(0xffffff, 18)
                    };
                    p.rounded(bx, by, badge_w, 16.0, 8.0, fill);
                    p.text_line(
                        Face::SemiBold, 10.0, 16.0, bx + 5.0, by,
                        if active { palette::accent() } else { ink }, text,
                    );
                }
                if let Some(n) = count
                    && self.desktop && badge
                {
                    let fit = truncate_to_fit(p, Face::SemiBold, font, label, width - bw);
                    let text = if n > 99 {
                        String::from("99+")
                    } else {
                        n.to_string()
                    };
                    let bx = tx + p.measure(Face::SemiBold, font, &fit) + 6.0;
                    let nw = p.measure(Face::SemiBold, 11.0, &text);
                    p.rounded(
                        bx,
                        cy - 9.0,
                        nw + 12.0,
                        18.0,
                        6.0,
                        if active {
                            color::with_alpha(palette::accent(), 0.18)
                        } else {
                            color::hex(0xffffff, 18)
                        },
                    );
                    p.text_line(
                        Face::SemiBold,
                        11.0,
                        18.0,
                        bx + 6.0,
                        cy - 9.0,
                        if active { palette::accent() } else { ink },
                        &text,
                    );
                }
                if active {
                    let (line_x, line_w) = mobile_geometry.map_or((0.0, width), |g| (g.2, g.3));
                    p.rounded(tx + line_x, y + tab_h - 3.0, line_w, 3.0, 1.5, palette::accent());
                }
            }
            hits.push(tab);
            tx += width + gap;
        }
        }
        y += tab_h;
        if !chips && let Some(p) = ui.paint() {
            p.rounded(x, y, w, 1.0, 0.0, palette::border());
        }
        if end - y < 48.0 {
            return;
        }
        // The scroll extent is deliberately taller than the visible body on
        // compact phones. Center empty states against the actual viewport.
        let empty_bounds = |start: f32| {
            let (visible_top, visible_bottom) = visible.unwrap_or((start, end));
            (x, start.max(visible_top), w, end.min(visible_bottom))
        };
        if self.detail_all_active(ui, w) {
            self.draw_detail_all(ui, hits, (x, y, w, end), empty_bounds(y), selected);
            return;
        }
        let query = self.installed_search.as_deref().unwrap_or("").trim().to_lowercase();
        if let Some(input) = self.installed_search.as_deref()
            && end - y >= 86.0
        {
            if self.android_installed_search_ime_ticket().is_none() {
                self.draw_installed_search_field(ui, hits, x, y + 4.0, w, 36.0, input);
            }
            y += 44.0;
        }
        let mut entries = mods
            .iter()
            .enumerate()
            .filter(|(_, m)| kind == Mods || (kind == Imported && m.local && !m.builtin))
            .filter(|(_, m)| query.is_empty() || m.info.name.to_lowercase().contains(&query))
            .filter(|(_, m)| kind != Mods || !self.installed_enabled_only || m.enabled)
            .collect::<Vec<_>>();
        match self.installed_order {
            super::InstalledOrder::Profile => {}
            super::InstalledOrder::Name => entries.sort_by_cached_key(|(_, m)| m.info.name.to_lowercase()),
            super::InstalledOrder::Enabled => entries.sort_by_key(|(_, m)| !m.enabled),
            super::InstalledOrder::Size => entries.sort_by_key(|(_, m)| std::cmp::Reverse(m.info.size)),
        }
        let files = matches!(kind, Packs | Shaders);
        let phone_file_rows = files && self.detail_chip_layout(ui) && !self.desktop;
        let mut matching_files = Vec::new();
        if files {
            matching_files.extend(self.profile_pack_files.iter().filter(|file| {
                if phone_file_rows {
                    self.installed_pack_matches(selected, kind, file, &query)
                } else {
                    query.is_empty() || file.to_lowercase().contains(&query)
                }
            }));
            if self.installed_order == super::InstalledOrder::Name {
                if phone_file_rows {
                    matching_files.sort_by_cached_key(|file| self.installed_pack_name_key(selected, kind, file));
                } else {
                    matching_files.sort_by_cached_key(|file| file.to_lowercase());
                }
            }
        }
        let n = if files { matching_files.len() } else { entries.len() };
        if n == 0 && chips {
            let title = if !query.is_empty() || kind == Mods && self.installed_enabled_only {
                tr("No matching installed content")
            } else if kind == Mods && (vanilla || self.backend.profile_is_named_vanilla(selected)) {
                tr("Vanilla runs without mods")
            } else {
                let (title, action) = match kind {
                    Mods => (tr("No mods in this profile yet"), tr("Discover mods")),
                    Imported => (tr("No imported mods yet"), tr("Import files")),
                    Packs => (tr("No resource packs yet"), tr("Discover packs")),
                    Shaders => (tr("No shader packs yet"), tr("Discover shaders")),
                };
                super::phone_detail_all::draw_empty_state(
                    ui, hits, empty_bounds(y), title, Some((self.detail_add_action(kind), action)),
                );
                return;
            };
            super::phone_detail_all::draw_empty_state(ui, hits, empty_bounds(y), title, None);
            return;
        }
        if n == 0 && (!query.is_empty() || kind == Mods && self.installed_enabled_only) {
            if let Some(p) = ui.paint() {
                let title = truncate_to_fit(
                    p, Face::SemiBold, 15.0, tr("No matching installed content"), w - 16.0,
                );
                p.text_line(Face::SemiBold, 15.0, 40.0, x + 8.0, y, palette::body(), &title);
            }
            return;
        }
        if n == 0 && kind == Packs && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail && ui.ro().w < ui.ro().h
        {
            // Keep the discovery action visually attached to its explanation.
            let copy_y = y + 8.0;
            let action_y = copy_y + 34.0;
            let empty = tr("No resource packs yet");
            let discover = tr("Discover packs");
            let button_w = (ui.ro().measure(Face::Medium, 14.0, discover) + 32.0)
                .max(124.0).min(w - 16.0);
            if let Some(p) = ui.paint() {
                let title = truncate_to_fit(p, Face::SemiBold, 15.0, empty, w - 16.0);
                p.text_line(Face::SemiBold, 15.0, 30.0, x + 8.0, copy_y, palette::body(), &title);
            }
            if action_y + DETAIL_TOOL <= end && button_w >= DETAIL_TOOL {
                draw_button(ui, hits, self.detail_add_action(Packs), x + 8.0, action_y,
                    button_w, DETAIL_TOOL, Tone::Secondary, discover);
            }
            return;
        }
        if n == 0 {
            let (title, action) = match kind {
                Mods if vanilla => (tr("Vanilla runs without mods"), tr("New profile")),
                Mods => (tr("No mods in this profile yet"), tr("Discover mods")),
                Imported => (tr("No imported mods yet"), tr("Import files")),
                Packs => (tr("No resource packs yet"), tr("Discover packs")),
                Shaders => (tr("No shader packs yet"), tr("Discover shaders")),
            };
            let by = y + ((end - y) * 0.32).clamp(2.0, (end - y - 40.0).max(2.0));
            if let Some(p) = ui.paint() {
                let reserve = if kind == Mods && self.backend.profile_is_named_vanilla(selected) { 16.0 } else { 164.0 };
                let fit = truncate_to_fit(p, Face::SemiBold, 15.0, title, w - reserve);
                p.text_line(
                    Face::SemiBold,
                    15.0,
                    40.0,
                    x + 8.0,
                    by,
                    palette::body(),
                    &fit,
                );
            }
            if kind == Mods && self.backend.profile_is_named_vanilla(selected) {
                return; // No external-mod action on a named Vanilla instance.
            }
            draw_button(
                ui,
                hits,
                if kind == Mods && selected == VANILLA {
                    self.new_profile_entry()
                } else {
                    self.detail_add_action(kind)
                },
                x + w - 146.0,
                by,
                146.0,
                38.0,
                Tone::Secondary,
                action,
            );
            return;
        }
        let phone_mod_rows = self.portrait_mod_rows(ui.ro().w, ui.ro().h);
        let small = phone_file_rows || phone_mod_rows || (!self.desktop && w < 480.0);
        let narrow = w < 600.0;
        let toggle = x + w - if small { 88.0 } else if narrow { 92.0 } else { 112.0 };
        let version = if small { toggle } else { x + w - if narrow { 164.0 } else { 236.0 } };
        let index = if small { 0.0 } else if narrow { 28.0 } else { 48.0 };
        if end - y >= 104.0 && !small {
            let th = 46.0;
            if let Some(p) = ui.paint() {
                for (at, title) in [
                    (x + 13.0, "#"),
                    (x + index, "Name"),
                    (version, "Version"),
                    (toggle - 5.0, "Enabled"),
                ] {
                    if files && at >= version {
                        continue;
                    }
                    let fit = truncate_to_fit(
                        p,
                        Face::Regular,
                        12.0,
                        tr(title),
                        if at == version {
                            toggle - version - 8.0
                        } else {
                            86.0
                        },
                    );
                    p.text_line(Face::Regular, 12.0, th, at, y, palette::muted(), &fit);
                }
                p.rounded(x, y + th - 1.0, w, 1.0, 0.0, palette::border());
            }
            y += th + 5.0;
        }
        let rh = if phone_mod_rows || phone_file_rows {
            super::phone_mod_actions::ROW.min(end - y)
        } else if end - y >= 64.0 {
            if narrow { 56.0 } else { 62.0 }
        } else {
            52.0_f32.min(end - y - 2.0)
        };
        let (per, pages, limit) = super::mods::pages(n, y, end, rh);
        self.mod_pages.set([pages, 1]);
        self.mod_lists
            .set(Some(super::shell::Lists::new(x, y, w, end - y)));
        let page = self.mods_list_page.min(pages - 1);
        let start = page * per;
        for k in start..(start + per).min(n) {
            let top = y + (k - start) as f32 * rh;
            let cy = top + rh * 0.5;
            if top + rh > end {
                break;
            }
            if !small && let Some(p) = ui.paint() {
                let idx = (k + 1).to_string();
                p.text_line(
                    Face::Regular,
                    12.0,
                    rh,
                    x + 12.0,
                    top,
                    palette::muted(),
                    &idx,
                );
            }
            if files {
                if phone_file_rows {
                    self.draw_installed_pack_row(ui, hits, (x, top, w, rh), selected, kind, matching_files[k]);
                    continue;
                }
                if let Some(p) = ui.paint() {
                    let file = matching_files[k];
                    draw_icon_box(p, x + index + 15.0, cy, 24.0, palette::accent());
                    let name = truncate_to_fit(p, Face::Medium, 14.0, file, w - index - 54.0);
                    p.text_line(
                        Face::Medium,
                        14.0,
                        rh,
                        x + index + 42.0,
                        top,
                        palette::text(),
                        &name,
                    );
                }
                continue;
            }
            let (i, pm) = entries[k];
            if phone_mod_rows {
                self.draw_phone_profile_mod_row(ui, hits, x, top, w, rh, selected, pm);
                continue;
            }
            let hit = HitRect {
                id: ButtonId::OpenProfileModDetails(i),
                x: x + index,
                y: top,
                w: toggle - x - index - 5.0,
                h: rh,
            };
            if let Some(p) = ui.paint() {
                if hit.contains(p.cursor) {
                    p.rounded(x, top, w, rh, 6.0, palette::surface_hover());
                }
                let sz = (rh - 12.0).min(if self.desktop && narrow { 34.0 } else { 40.0 });
                super::pack_catalog::draw_catalogue_tile(p, (hit.x, cy - sz * 0.5, sz),
                    &pm.info.name, self.profile_mod_art(pm), false,
                    ui_theme::standard_cover_radius(sz), sz * 0.15);
                let nx = hit.x + sz + if self.desktop && narrow { 8.0 } else { 12.0 };
                let nw = version - nx - 10.0;
                let name = truncate_to_fit(p, Face::SemiBold, 14.0, &pm.info.name, nw);
                let tag = if pm.builtin {
                    tr("Built in").to_owned()
                } else if pm.local {
                    tr("Local").to_owned()
                } else {
                    format_size(pm.info.size)
                };
                let tag = truncate_to_fit(p, Face::Regular, 12.0, &tag, nw);
                let ver = truncate_to_fit(
                    p,
                    Face::Regular,
                    12.5,
                    &pm.info.version,
                    (toggle - version - 8.0).max(0.0),
                );
                p.text_line(
                    Face::SemiBold,
                    14.0,
                    21.0,
                    nx,
                    cy - 20.0,
                    palette::text(),
                    &name,
                );
                p.text_line(
                    Face::Regular,
                    12.0,
                    18.0,
                    nx,
                    cy + 1.0,
                    palette::muted(),
                    &tag,
                );
                if !small {
                    p.text_line(Face::Regular, 12.5, rh, version, top, palette::body(), &ver);
                }
                p.rounded(
                    toggle,
                    cy - 10.0,
                    36.0,
                    20.0,
                    10.0,
                    if pm.enabled {
                        palette::accent()
                    } else {
                        color::hex(0x606067, 255)
                    },
                );
                p.rounded(
                    toggle + if pm.enabled { 18.0 } else { 2.0 },
                    cy - 8.0,
                    16.0,
                    16.0,
                    8.0,
                    palette::card_solid(),
                );
            }
            hits.push(hit);
            hits.push(HitRect {
                id: ButtonId::ToggleProfileMod(i),
                x: toggle - 4.0,
                y: cy - 19.0,
                w: 44.0,
                h: 38.0,
            });
            super::desktop::tool(
                ui,
                hits,
                ButtonId::OpenProfileModDetails(i),
                x + w - 42.0,
                cy - 20.0,
                40.0,
            );
        }
        super::mods::draw_page_dots(
            ui,
            hits,
            Some(ButtonId::ProfileModsPrev),
            ButtonId::ProfileModsNext,
            x,
            limit,
            end,
            w,
            page,
            self.dots_at(0, page),
            pages,
        );
    }

    fn home_discovery_target(&self, kind: ProfileContent, index: usize) -> ButtonId {
        if self.android_add_sheet_enabled() && kind == ProfileContent::Mods {
            ButtonId::OpenRegistryModDetails(index)
        } else {
            ButtonId::FindProject(kind, index)
        }
    }

    /// Android Home cards read the existing registry snapshot. Avoid the shared
    /// Discover/search transition and the generic button's form-save side effects.
    pub(super) fn handle_android_home_mod_details(&mut self, id: ButtonId) -> bool {
        if !self.android_add_sheet_enabled() || self.route != Route::Home || self.profile_detail {
            return false;
        }
        use crate::launcher_backend::ModSearch;
        match id {
            ButtonId::FindProject(ProfileContent::Mods, index) | ButtonId::OpenRegistryModDetails(index) => {
                if self.detail_add.is_none() && self.running_since.is_none() && self.mod_details.is_none()
                    && let ModSearch::Done(entries) = self.backend.mod_search()
                {
                    self.mod_details = entries.get(index).cloned();
                }
                true // A stale/missing target must not enter the legacy catalogue.
            }
            ButtonId::CloseModDetails if self.mod_details.is_some() => {
                self.mod_details = None;
                true
            }
            _ => false,
        }
    }

    pub(super) fn live_announcement_display(&self) -> Option<(
        &str, &str, &str, Option<&crate::launcher_backend::profile_art::Art>,
    )> {
        #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
        if !self.desktop {
            return self.live_announcements.current().map(|story|
                (story.title.as_str(), story.badge.as_str(), story.url.as_str(), story.art.as_ref()));
        }
        None
    }

    pub(super) fn github_announcement_display(&self) -> Option<(
        &str, &str, &str, Option<&crate::launcher_backend::profile_art::Art>,
    )> {
        #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
        if !self.desktop {
            return self.live_announcements.release().map(|release| {
                (release.title.as_str(), release.tag.as_str(), release.url.as_str(),
                    super::live_announcements::release_art(release.id))
            });
        }
        None
    }

    fn announcement_display_for(&self, github: bool) -> Option<(
        &str, &str, &str, Option<&crate::launcher_backend::profile_art::Art>,
    )> {
        if github { self.github_announcement_display() } else { self.live_announcement_display() }
    }

    pub(super) fn live_announcement_busy(&self) -> bool {
        #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
        { self.route == Route::Home && !self.announcement_menu_open && self.live_announcements.busy() }
        #[cfg(not(all(target_os = "android", not(feature = "offline-qa"))))]
        { false }
    }

    pub(super) fn news_card(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        self.news_card_variant(ui, hits, x, y, w, h, false);
    }

    fn news_card_variant(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        github: bool,
    ) {
        let live = self.announcement_display_for(github);
        let portrait_news = ui.ro().w < ui.ro().h && self.android_add_sheet_enabled();
        #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
        if !self.desktop && live.is_none() {
            // The local APK version is not a public release. Keep the same slot
            // height, but put no logo, release title, or link on the empty state.
            if let Some(p) = ui.paint() {
                let (pending, failed) = self.live_announcements.empty_status();
                let photo = if portrait_news { portrait_news_photo_h(w) } else { h - 52.0 };
                p.rounded(x, y, w, photo, 10.0, palette::card_solid());
                if pending {
                    // The card's own shape, plain, until its story is here.
                    let avatar = if portrait_news { 44.0 } else { 36.0 };
                    let (tx, ty) = (x + avatar + 12.0, y + photo + 8.0);
                    p.rounded(x, ty, avatar, avatar, avatar * 0.5, palette::surface());
                    p.rounded(tx, ty + avatar * 0.5 - 14.0, (w - avatar - 12.0) * 0.6, 10.0, 5.0, palette::surface());
                    p.rounded(tx, ty + avatar * 0.5 + 6.0, (w - avatar - 12.0) * 0.3, 8.0, 4.0, palette::surface());
                    return;
                }
                let label = remote_empty_label(false, failed,
                    "No announcements available.", "Could not load announcements.");
                let label = truncate_to_fit(p, Face::Regular, 13.0, tr(label), (w - 24.0).max(1.0));
                p.text_line(Face::Regular, 13.0, 22.0, x + 12.0, y + photo + 10.0, palette::muted(), &label);
            }
            return;
        }
        let news = HitRect {
            id: if self.desktop {
                ButtonId::ReleaseNotes
            } else if github {
                ButtonId::OpenReleaseAnnouncementMenu
            } else {
                ButtonId::OpenAnnouncementMenu
            },
            x,
            y,
            w,
            h,
        };
        if let Some(p) = ui.paint() {
            let title = format!("Meridian {} {}", crate::launcher_backend::VERSION, tr("is out now"));
            let hovered = news.contains(p.cursor);
            let action = tr("What’s new");
            if !self.desktop {
                let photo = if portrait_news { portrait_news_photo_h(w) } else { h - 52.0 };
                let photo_bottom = y + photo;
                if !live.and_then(|story| story.3).is_some_and(|art|
                    p.announcement_photo(art, github, (x,y,w,photo), 10.0))
                {
                    p.launcher_photo_rounded(x, y, w, photo, 10.0);
                }
                let badge = live.map_or_else(|| format!("v{}", crate::launcher_backend::VERSION),
                    |(_, badge, _, _)| if badge.is_empty() { "Klaud".to_owned() } else { badge.to_owned() });
                let badge_w = p.measure(Face::SemiBold, 11.0, &badge) + 16.0;
                p.rounded(x + 10.0, y + 10.0, badge_w, 20.0, 10.0, color::hex(0x121214, 230));
                p.text_line(
                    Face::SemiBold,
                    11.0,
                    20.0,
                    x + 18.0,
                    y + 10.0,
                    color::hex(0xffffff, 255),
                    &badge,
                );
                let title = live.map_or_else(release_announcement_title, |story| story.0.to_owned());
                // Source avatar beside the metadata, like the HTML news row. It
                // is decorative; the release card remains a single action.
                let avatar = if portrait_news { 44.0 } else { 36.0 };
                let mark = if portrait_news { 24.0 } else { 20.0 };
                let avatar_y = photo_bottom + 8.0;
                let inset = (avatar - mark) * 0.5;
                p.rounded(x, avatar_y, avatar, avatar, avatar * 0.5, color::hex(0x26262b, 255));
                if live.is_some() && !github {
                    // The Android live feed only accepts Discord-sourced stories.
                    super::auth::draw_meridian_discord(
                        p, x + avatar * 0.5, avatar_y + avatar * 0.5, mark, palette::text(),
                    );
                } else {
                    news_github_mark(p, x + inset, avatar_y + inset, mark, palette::text());
                }
                let tx = x + avatar + if portrait_news { 9.0 } else { 10.0 };
                let room = w - (tx - x) - if portrait_news { 33.0 } else { 40.0 };
                let (title_px, title_h, title_y) = if portrait_news {
                    (14.0, 19.0, avatar_y + 1.0)
                } else {
                    (16.0, 25.0, photo_bottom + 3.0)
                };
                let fit = truncate_to_fit(p, Face::SemiBold, title_px, &title, room);
                p.text_line(Face::SemiBold, title_px, title_h, tx, title_y, palette::text(), &fit);

                let metadata = if github {
                    release_announcement_metadata()
                } else {
                    live.map_or_else(release_announcement_metadata, |story|
                        if story.1.is_empty() { "Klaud".to_owned() } else { format!("Klaud · {}", story.1) })
                };
                let metadata = truncate_to_fit(p, Face::Regular, 13.0, &metadata, room);
                let meta_y = if portrait_news { avatar_y + 20.0 } else { photo_bottom + 28.0 };
                let (meta_h, meta_ink) = if portrait_news { (18.0, palette::value()) } else { (20.0, palette::body()) };
                p.text_line(Face::Regular, 13.0, meta_h, tx, meta_y, meta_ink, &metadata);

                // One card action, no nested or competing hit target for the overflow glyph.
                let (inset, pitch, radius, ink) = if portrait_news {
                    (13.0, 8.0, 1.5, palette::value())
                } else {
                    (24.0, 5.0, 1.4, palette::body())
                };
                let more_x = x + w - inset;
                let more_y = avatar_y + avatar * 0.5;
                if !contour::draw(p, Icon::MoreV, more_x, more_y, if portrait_news { 28.0 } else { 20.0 }, ink) {
                    for dy in [-pitch, 0.0, pitch] {
                        p.rounded(more_x - radius, more_y + dy - radius, 2.0 * radius, 2.0 * radius, radius, ink);
                    }
                }
            } else if w >= 568.0 {
                p.rounded(x, y, w, h, 12.0, color::hex(0x111113, 255));
                p.border(x, y, w, h, 12.0, palette::border());
                let photo = (w * 0.4).min(270.0);
                p.launcher_photo(x + 16.0, y + 16.0, photo, h - 32.0);
                let tx = x + photo + 36.0;
                let room = w - photo - 52.0;
                let fit = truncate_to_fit(p, Face::SemiBold, 26.0, &title, room);
                p.text_line(
                    Face::Medium,
                    13.0,
                    22.0,
                    tx,
                    y + 20.0,
                    palette::body(),
                    tr("Announcements"),
                );
                p.text_line(
                    Face::SemiBold,
                    26.0,
                    32.0,
                    tx,
                    y + 49.0,
                    palette::text(),
                    &fit,
                );
                let sub = truncate_to_fit(
                    p,
                    Face::Regular,
                    13.5,
                    tr("Launcher redesign, performance presets & runtime health"),
                    room,
                );
                p.text_line(
                    Face::Regular,
                    13.5,
                    22.0,
                    tx,
                    y + 84.0,
                    palette::body(),
                    &sub,
                );
                let label = truncate_to_fit(p, Face::SemiBold, 13.0, action, room - 36.0);
                let width = p.measure(Face::SemiBold, 13.0, &label) + 36.0;
                p.rounded(
                    tx,
                    y + h - 54.0,
                    width,
                    36.0,
                    18.0,
                    if hovered {
                        palette::accent_star()
                    } else {
                        palette::accent()
                    },
                );
                p.text_line(
                    Face::SemiBold,
                    13.0,
                    36.0,
                    tx + 18.0,
                    y + h - 54.0,
                    palette::bg_outer(),
                    &label,
                );
            } else {
                p.launcher_photo(x, y, w, h);
                super::desktop::fade(
                    p,
                    x,
                    y,
                    w,
                    h,
                    8.0,
                    color::hex(0x0c201b, 252),
                    color::hex(0x0c201b, if hovered { 88 } else { 134 }),
                    true,
                );
                let size = if w < 230.0 { 16.0 } else { 20.0 };
                let title = truncate_to_fit(p, Face::SemiBold, size, &title, w - 30.0);
                let ty = y + (h - 48.0) * 0.5;
                p.text_line(
                    Face::SemiBold,
                    size,
                    25.0,
                    x + 15.0,
                    ty,
                    palette::text(),
                    &title,
                );
                let link = truncate_to_fit(p, Face::SemiBold, 13.0, action, w - 30.0);
                p.text_line(
                    Face::SemiBold,
                    13.0,
                    22.0,
                    x + 15.0,
                    ty + 26.0,
                    palette::accent_star(),
                    &link,
                );
            }
        }
        hits.push(news);
    }

    pub(super) fn draw_phone_announcement_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, safe_top: f32, w: f32, safe_bottom: f32,
        frame: super::phone_sheet_motion::Frame<()>,
    ) {
        let (view_w, view_h) = (ui.ro().w, ui.ro().h);
        let enough = w >= 152.0 && safe_bottom - safe_top >= 212.0;
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, view_w, view_h, 0.0, color::hex(0x000000, (154.0 * frame.scrim).round() as u8));
        }
        if !enough { return; }
        let top = safe_bottom - 212.0;
        let panel_h = view_h - top;
        let y = top + frame.slide(panel_h);
        self.announcement_sheet_bounds.set(frame.opening.then_some((x, y, w, panel_h)));
        if let Some(p) = ui.paint() {
            let plate = color::hex(0x202020, 255);
            p.rounded(x, y, w, panel_h, 16.0, plate);
            p.rounded(x, y + 16.0, w, panel_h - 16.0, 0.0, plate);
            p.rounded(x + (w - 38.0) * 0.5, y + 11.0, 38.0, 4.0, 2.0, color::hex(0x626262, 255));
            let github = self.announcement_release_selected;
            let live = self.announcement_display_for(github);
            if !live.and_then(|story| story.3).is_some_and(|art|
                p.announcement_photo(art, github, (x + 14.0, y + 35.0, 52.0, 52.0), 4.0))
            {
                p.launcher_photo_rounded(x + 14.0, y + 35.0, 52.0, 52.0, 4.0);
            }
            let title = live.map_or_else(release_announcement_title, |s| s.0.to_owned());
            let meta = if github {
                release_announcement_metadata()
            } else {
                live.map_or_else(release_announcement_metadata, |s|
                    if s.1.is_empty() { "Klaud".to_owned() } else { format!("Klaud · {}", s.1) })
            };
            let title = truncate_to_fit(p, Face::Regular, 17.0, &title, w - 95.0);
            let meta = truncate_to_fit(p, Face::Regular, 13.0, &meta, w - 95.0);
            p.text_line(Face::Regular, 17.0, 24.0, x + 80.0, y + 37.0, palette::text(), &title);
            p.text_line(Face::Regular, 13.0, 21.0, x + 80.0, y + 61.0, palette::muted(), &meta);
            p.rounded(x, y + 100.0, w, 1.0, 0.0, color::hex(0x424242, 255));
        }
        let (open, label) = if self.announcement_release_selected && self.github_announcement_display().is_some() {
            (ButtonId::OpenReleaseAnnouncement, tr("View release notes"))
        } else if !self.announcement_release_selected && self.live_announcement_display().is_some() {
            (ButtonId::OpenLiveAnnouncement, tr("Open link"))
        } else { (ButtonId::ReleaseNotes, tr("View release notes")) };
        let actions: [(ButtonId, &str, &[&str]); 2] = [
            (open, label, &["M14 4 H20 V10 M20 4 L10 14 M10 5 H4 V20 H19 V14"]),
            (ButtonId::PhoneUpdates(super::phone_updates::Command::Open), tr("Your Updates"), &["M4 5 H20 V17 H15 L13 20 H11 L9 17 H4 Z M4 12 H9 L10 14 H14 L15 12 H20"]),
        ];
        for (i, (id, label, icon)) in actions.into_iter().enumerate() {
            let row = HitRect { id, x: x + 8.0, y: y + 101.0 + i as f32 * 52.0, w: w - 16.0, h: 52.0 };
            if let Some(p) = ui.paint() {
                if frame.actionable() && row.contains(p.cursor) {
                    p.rounded(row.x, row.y, row.w, row.h, 6.0, palette::surface_hover());
                }
                let glyph = if id == open { Icon::External } else { Icon::Updates };
                if !contour::draw(p, glyph, x + 25.0, row.y + 26.0, 23.0, palette::muted()) {
                    super::widgets::tabler(p, x + 25.0, row.y + 26.0, 23.0, icon, palette::muted());
                }
                let label = truncate_to_fit(p, Face::Regular, 16.0, label, w - 64.0);
                p.text_line(Face::Regular, 16.0, 52.0, x + 52.0, row.y, palette::text(), &label);
            }
            if frame.actionable() { hits.push(row); }
        }
    }

    pub(super) fn draw_announcement_menu(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, top: f32, w: f32, h: f32,
    ) {
        let ht = 178.0_f32.min(h);
        let y = top + h - ht;
        if let Some(p) = ui.paint() {
            p.rounded(x, y, w, ht, 18.0, palette::card_solid());
            p.rounded(x + (w - 32.0) * 0.5, y + 8.0, 32.0, 3.0, 1.5, palette::muted());
            let title = self.announcement_display_for(self.announcement_release_selected)
                .map_or_else(release_announcement_title, |s| s.0.to_owned());
            let title = truncate_to_fit(p, Face::SemiBold, 18.0, &title, w - 32.0);
            p.text_line(Face::SemiBold, 18.0, 42.0, x + 16.0, y + 16.0, palette::text(), &title);
        }
        let (open, label) = if self.announcement_release_selected && self.github_announcement_display().is_some() {
            (ButtonId::OpenReleaseAnnouncement, tr("View release notes"))
        } else if !self.announcement_release_selected && self.live_announcement_display().is_some() {
            (ButtonId::OpenLiveAnnouncement, tr("Open link"))
        } else { (ButtonId::ReleaseNotes, tr("Release notes")) };
        draw_button(ui, hits, open, x + 16.0, y + ht - 104.0, w - 32.0,
            48.0, Tone::Secondary, label);
        draw_button(ui, hits, ButtonId::CloseAnnouncementMenu, x + 16.0, y + ht - 52.0, w - 32.0,
            48.0, Tone::Ghost, tr("Done"));
    }

    pub(super) fn scroll_game_log(&mut self, dy: f32) {
        let limit = self.log_scroll_max.get();
        self.log_scroll = (self.log_scroll.min(limit) + dy).clamp(0.0, limit);
    }

    pub(super) fn draw_phone_game_log(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        g: super::phone_settings_sheet::Layout,
        danger: u32,
    ) {
        let lines = self.backend.game_log(&self.backend.selected_profile());
        let shown = self.filtered_game_log(&lines);
        let (levels, search, copy, field) = g.log_controls();
        if let Some(p) = ui.paint() {
            let count = format!("{}/{}", shown.len(), lines.len());
            let count = truncate_to_fit(p, Face::Mono, 12.0, &count, g.header.w - 84.0);
            p.text_line(Face::Mono, 12.0, 20.0, g.header.x, g.header.y + 26.0, palette::muted(), &count);
        }
        // Keep a compact track without shrinking the three touch targets.
        let first = hits.len();
        draw_segmented(
            ui, hits, levels.x, levels.y + 5.0, levels.w, levels.h - 10.0,
            &[
                (Some(ButtonId::LogLevel(0)), tr("All")),
                (Some(ButtonId::LogLevel(1)), tr("Warn")),
                (Some(ButtonId::LogLevel(2)), tr("Error")),
            ],
            self.log_level.min(2) as usize, false,
        );
        for hit in &mut hits[first..] {
            hit.y = levels.y;
            hit.h = levels.h;
        }
        self.draw_log_search_icon(ui, hits, search.x, search.y, search.w, search.h);
        self.draw_log_copy_icon(ui, hits, copy.x, copy.y, copy.w, copy.h, !shown.is_empty());
        if self.log_search_open {
            let label = truncate_to_fit(ui.ro(), Face::Medium, ui_theme::small(), tr("Find"), field.w * 0.4);
            draw_input_box(
                ui, hits, ButtonId::FocusLogSearch, field.x, field.y, field.w, field.h,
                &label, &self.log_query, false, self.log_search_focused,
            );
        }
        let b = g.body;
        self.draw_log_lines(ui, (b.x, b.y + 8.0, b.w, b.h - 8.0), &shown, lines.is_empty(), danger, true);
    }

    pub(super) fn draw_log_dialog(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        danger: u32,
    ) {
        let profile = self.backend.selected_profile();
        let height = (h - 16.0).min(640.0);
        let top = y + (h - height) * 0.5;
        let footer = if height >= 146.0 { 48.0 } else { 36.0 };
        let body = height - footer;
        if self.log_search_open && body < 140.0 {
            self.draw_short_log_search(ui, hits, x, top, w, body, &profile);
        } else {
            self.draw_game_log(ui, hits, x, top, w, body, &profile, danger);
        }
        draw_button(
            ui,
            hits,
            ButtonId::CloseLog,
            x + w - 96.0,
            top + body + 4.0,
            96.0,
            footer - 4.0,
            Tone::Secondary,
            tr("Close"),
        );
    }

    /// The profile's game log as the game last wrote it: its last lines that fit, from the level
    /// chosen up, and Copy, inside a recessed plate card.
    #[allow(clippy::too_many_arguments)]
    fn draw_game_log(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        profile: &str,
        col_danger: u32,
    ) {
        let pad = 10.0;
        let head_h = 26.0;
        if h < pad * 2.0 + head_h + 36.0 {
            return;
        }
        if let Some(p) = ui.paint() {
            p.rounded(x, y, w, h, 14.0, palette::card());
            p.border(x, y, w, h, 14.0, palette::border_subtle());
        }
        let ix = x + pad;
        let iy = y + pad;
        let iw = (w - pad * 2.0).max(40.0);
        let ih = (h - pad * 2.0).max(0.0);

        let lines = self.backend.game_log(profile);
        let shown = self.filtered_game_log(&lines);
        let title = tr("Game log");
        let count_text = format!("{}/{}", shown.len(), lines.len());
        let title_w = ui.ro().measure(Face::SemiBold, ui_theme::small(), title);
        let count_w = ui.ro().measure(Face::Mono, ui_theme::small(), &count_text);
        if let Some(p) = ui.paint() {
            p.text_line(
                Face::SemiBold,
                ui_theme::small(),
                head_h,
                ix,
                iy,
                palette::text(),
                title,
            );
            p.text_line(
                Face::Mono,
                ui_theme::small(),
                head_h,
                ix + title_w + 8.0,
                iy,
                palette::muted(),
                &count_text,
            );
        }
        let copy_w = 32.0;
        let copy_gap = 6.0;
        let wrap = iw < title_w + count_w + 242.0;
        let left_used = if wrap { 0.0 } else { title_w + count_w + 18.0 };
        let row_offset = if wrap { head_h + 4.0 } else { 0.0 };
        let iy = iy + row_offset;
        let ih = ih - row_offset;
        let search_w = 32.0;
        let search_gap = 6.0;
        let seg_avail = (iw - left_used - copy_w - copy_gap - search_w - search_gap).max(84.0);
        let seg_w = 204.0_f32.min(seg_avail);
        let seg_x = ix + iw - seg_w;
        let copy_x = seg_x - copy_w - copy_gap;
        self.draw_log_search_icon(
            ui,
            hits,
            copy_x - search_w - search_gap,
            iy,
            search_w,
            head_h,
        );
        draw_segmented(
            ui,
            hits,
            seg_x,
            iy,
            seg_w,
            26.0,
            &[
                (Some(ButtonId::LogLevel(0)), tr("All")),
                (Some(ButtonId::LogLevel(1)), tr("Warn")),
                (Some(ButtonId::LogLevel(2)), tr("Error")),
            ],
            self.log_level.min(2) as usize,
            self.desktop,
        );
        self.draw_log_copy_icon(ui, hits, copy_x, iy, copy_w, head_h, !shown.is_empty());
        if let Some(p) = ui.paint() {
            p.rounded(
                ix,
                iy + head_h + 7.0,
                iw,
                1.0,
                0.0,
                palette::border_subtle(),
            );
        }
        let mut box_y = iy + head_h + 14.0;
        if self.log_search_open && iy + ih - box_y >= 32.0 {
            draw_input_box(
                ui,
                hits,
                ButtonId::FocusLogSearch,
                ix,
                box_y,
                iw,
                32.0,
                tr("Filter log…"),
                &self.log_query,
                false,
                self.log_search_focused,
            );
            box_y += 38.0;
        }
        let box_h = (iy + ih - box_y).max(0.0);
        self.draw_log_lines(ui, (ix, box_y, iw, box_h), &shown, lines.is_empty(), col_danger, false);
    }

    fn draw_log_lines(
        &self,
        ui: &mut Canvas<'_, '_>,
        (ix, box_y, iw, box_h): (f32, f32, f32, f32),
        shown: &[(&String, u8)],
        no_logs: bool,
        col_danger: u32,
        sheet: bool,
    ) {
        let col_warn = color::hex(crate::menu_style::get().settings.warn, 255);
        if box_h < 18.0 {
            self.log_scroll_max.set(0.0);
            return;
        }
        let (size, line_h) = if sheet { (12.0, 18.0) } else { (11.0, 16.0) };
        // Keep wrapped lines intact, including long paths without spaces.
        let wrapped: Vec<(String, u8)> = shown
            .iter()
            .flat_map(|(line, level)| {
                wrap_log(ui.ro(), line, (iw - 12.0).max(20.0), size)
                    .into_iter()
                    .map(|part| (part, *level))
                    .collect::<Vec<_>>()
            })
            .collect();
        let total_h = wrapped.len() as f32 * line_h;
        let max_back = (total_h - box_h).max(0.0);
        self.log_scroll_max.set(max_back);
        let offset = self.log_scroll.min(max_back);
        let scrollbar = self
            .desktop
            .then(|| log_scrollbar_thumb(box_y, box_h, total_h, offset))
            .flatten();
        let line_w = if scrollbar.is_some() {
            (iw - 8.0).max(0.0)
        } else {
            iw
        };
        let Some(p) = ui.paint() else {
            return;
        };
        if shown.is_empty() {
            if no_logs && !sheet {
                return;
            }
            let empty = if no_logs {
                tr("The game's log shows here once you play.")
            } else if self.log_query.trim().is_empty() {
                tr("Nothing at this level.")
            } else {
                tr("No matching log entries.")
            };
            let fit_empty = truncate_to_fit(p, Face::Regular, ui_theme::small(), empty, iw);
            let ew = p.measure(Face::Regular, ui_theme::small(), &fit_empty);
            let ex = ix + ((iw - ew) * 0.5).max(0.0).round();
            // A keyboard can cover the lower half without resizing the QA viewport.
            let ey = if sheet && self.log_search_open {
                box_y
            } else {
                box_y + ((box_h - 18.0) * 0.5).max(0.0).round()
            };
            p.text_line(
                Face::Regular,
                ui_theme::small(),
                18.0,
                ex,
                ey,
                palette::muted(),
                &fit_empty,
            );
            return;
        }
        let first_vertex = p.batch.vertices.len();
        let origin_y = box_y + (box_h - wrapped.len() as f32 * line_h).min(0.0) + offset;
        for (i, (line, level)) in wrapped.iter().enumerate() {
            let ly = origin_y + i as f32 * line_h;
            if ly + line_h <= box_y || ly >= box_y + box_h {
                continue;
            }
            let ink = match level {
                2 => col_danger,
                1 => col_warn,
                _ => palette::body(),
            };
            if *level > 0 {
                p.rounded(
                    ix,
                    ly,
                    line_w,
                    line_h,
                    4.0,
                    color::with_alpha(ink, if *level == 2 { 0.07 } else { 0.05 }),
                );
                p.rounded(ix, ly + 1.0, 2.0, line_h - 2.0, 1.0, ink);
            }
            let text_x = if *level > 0 { ix + 8.0 } else { ix + 4.0 };
            p.text_line(Face::Mono, size, line_h, text_x, ly, ink, line);
        }
        let g = |v: f32| (v * p.density).round() / p.batch.scale;
        p.batch
            .clip_since(first_vertex, g(ix), g(box_y), g(ix + iw), g(box_y + box_h));
        if let Some((thumb_y, thumb_h)) = scrollbar {
            let track_x = ix + iw - 4.0;
            p.rounded(
                track_x,
                box_y,
                4.0,
                box_h,
                2.0,
                color::with_alpha(palette::border_subtle(), 0.55),
            );
            p.rounded(
                track_x,
                thumb_y,
                4.0,
                thumb_h,
                2.0,
                color::with_alpha(palette::accent(), 0.42),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_log_copy_icon(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        copy_x: f32, iy: f32, copy_w: f32, head_h: f32, enabled: bool,
    ) {
        let icon = if head_h >= 48.0 { 20.0 } else { 16.0 };
        if enabled {
            draw_button(
                ui,
                hits,
                ButtonId::CopyLog,
                copy_x,
                iy,
                copy_w,
                head_h,
                if self.log_copied {
                    Tone::Banner
                } else {
                    Tone::Ghost
                },
                "",
            );
        }
        if let Some(p) = ui.paint() {
            let (cx, cy) = (copy_x + copy_w * 0.5, iy + head_h * 0.5);
            if self.log_copied && enabled {
                draw_icon_check(p, cx, cy, icon - 1.0, palette::accent_star());
            } else {
                let ink = if !enabled {
                    palette::muted()
                } else {
                    palette::body()
                };
                draw_icon_copy(p, cx, cy, icon, ink);
            }
        }
    }

    fn draw_log_search_icon(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        draw_button(
            ui,
            hits,
            ButtonId::ToggleLogSearch,
            x,
            y,
            w,
            h,
            if self.log_search_open {
                Tone::Banner
            } else {
                Tone::Ghost
            },
            "",
        );
        if let Some(p) = ui.paint() {
            draw_icon_search(
                p,
                x + w * 0.5,
                y + h * 0.5,
                if h >= 48.0 { 20.0 } else { 16.0 },
                palette::body(),
                self.log_search_open,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_short_log_search(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        profile: &str,
    ) {
        self.log_scroll_max.set(0.0);
        let pad = if h >= 54.0 { 7.0 } else { 0.0 };
        let row_h = (h - pad * 2.0).clamp(0.0, 36.0);
        if row_h <= 0.0 {
            return;
        }
        let has_count = h >= 71.0;
        let plate_h = row_h + pad * 2.0 + if has_count { 20.0 } else { 0.0 };
        draw_plate(ui, x, y, w, plate_h, palette::border_subtle());
        let (ix, iy, iw) = (x + pad, y + pad, w - pad * 2.0);
        let close_w = 38.0;
        draw_input_box(
            ui,
            hits,
            ButtonId::FocusLogSearch,
            ix,
            iy,
            iw - close_w - 6.0,
            row_h,
            tr("Filter log…"),
            &self.log_query,
            false,
            self.log_search_focused,
        );
        self.draw_log_search_icon(ui, hits, ix + iw - close_w, iy, close_w, row_h);
        if has_count {
            let lines = self.backend.game_log(profile);
            let count = self.filtered_game_log(&lines).len();
            let summary = format!("{}  {count}/{}", tr("Game log"), lines.len());
            if let Some(p) = ui.paint() {
                p.text_line(
                    Face::Mono,
                    ui_theme::small(),
                    20.0,
                    ix + 6.0,
                    iy + row_h,
                    palette::muted(),
                    &summary,
                );
            }
        }
    }

    /// Upward profile dropdown anchored directly above the bottom Profile Bar, matching its width,
    /// highlighting the selected profile row, and showing a slim right-edge scrollbar when long.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_profile_popup(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        ui_w: f32,
        top_h: f32,
        dock_y: f32,
        bar_x: f32,
        bar_w: f32,
        // A PC: the list drops down from `top_h` (Home's picker) instead of rising to `dock_y`.
        drop_down: bool,
        setup: &Setup,
        profiles: &[Profile],
        col_success: u32,
        col_danger: u32,
    ) {
        let compact_v = dock_y < 380.0;
        let selected_id = self.backend.selected_profile();

        let popup_x = bar_x;
        let popup_w = bar_w;
        let pad_x: f32 = 10.0;
        let pad_y: f32 = 10.0;
        let hdr_h: f32 = 26.0;
        let hdr_gap: f32 = 8.0;
        let header_total = hdr_h + hdr_gap;
        let row_h: f32 = if compact_v { 32.0 } else { 36.0 };
        let row_gap: f32 = 2.0;
        self.profile_step.set(row_h + row_gap);

        let min_popup_h = pad_y * 2.0 + header_total + row_h;
        let max_h_cap: f32 = if compact_v { 272.0 } else { 340.0 };
        let max_popup_h = (dock_y - top_h - 12.0)
            .clamp(min_popup_h, max_h_cap)
            .min((dock_y - 6.0).max(min_popup_h));
        let avail_for_rows = (max_popup_h - pad_y * 2.0 - header_total).max(row_h);
        let visible_cap = ((avail_for_rows + row_gap) / (row_h + row_gap))
            .floor()
            .max(1.0) as usize;
        let overflows = profiles.len() > visible_cap;
        let visible = profiles.len().min(visible_cap).max(1);
        let max_scroll = profiles.len().saturating_sub(visible);
        self.scroll_max.set(max_scroll);
        let scroll = self.profile_scroll.min(max_scroll);

        let rows_h = visible as f32 * row_h + visible.saturating_sub(1) as f32 * row_gap;
        let popup_h = (pad_y * 2.0 + header_total + rows_h).min(max_popup_h);
        let popup_y = if drop_down {
            top_h + 6.0
        } else {
            (dock_y - 4.0 - popup_h).max(top_h + 4.0)
        };

        // 4 non-overlapping dismiss bands around the dropdown (the dim scrim is drawn by layout
        // so it fades without scaling with the dropdown card).
        let scrim_top = if drop_down { 0.0 } else { top_h };
        if popup_y > scrim_top {
            hits.push(HitRect {
                id: ButtonId::CloseProfilePopup,
                x: 0.0,
                y: scrim_top,
                w: ui_w,
                h: popup_y - scrim_top,
            });
        }
        let bottom_band_h = dock_y - (popup_y + popup_h);
        if bottom_band_h > 0.0 {
            hits.push(HitRect {
                id: ButtonId::CloseProfilePopup,
                x: 0.0,
                y: popup_y + popup_h,
                w: ui_w,
                h: bottom_band_h,
            });
        }
        if popup_x > 0.0 {
            hits.push(HitRect {
                id: ButtonId::CloseProfilePopup,
                x: 0.0,
                y: popup_y,
                w: popup_x,
                h: popup_h,
            });
        }
        let right_band_w = ui_w - (popup_x + popup_w);
        if right_band_w > 0.0 {
            hits.push(HitRect {
                id: ButtonId::CloseProfilePopup,
                x: popup_x + popup_w,
                y: popup_y,
                w: right_band_w,
                h: popup_h,
            });
        }

        // Solid opaque dropdown container so dimmed cards underneath never bleed through.
        if let Some(p) = ui.paint() {
            p.rounded(
                popup_x,
                popup_y,
                popup_w,
                popup_h,
                16.0,
                palette::card_solid(),
            );
            p.border(popup_x, popup_y, popup_w, popup_h, 16.0, palette::border());
        }

        let hdr_x = popup_x + pad_x;
        let hdr_w = (popup_w - pad_x * 2.0).max(80.0);
        let hdr_y = popup_y + pad_y;
        let new_label = tr("+ New Profile");
        let new_w = (ui.ro().measure(Face::Medium, ui_theme::small(), new_label) + 20.0)
            .clamp(96.0, (hdr_w * 0.55).max(96.0));
        if let Some(p) = ui.paint() {
            let title = truncate_to_fit(
                p,
                Face::SemiBold,
                12.5,
                tr("Profiles"),
                hdr_w - new_w - 12.0,
            );
            p.text_line(
                Face::SemiBold,
                12.5,
                hdr_h,
                hdr_x + 4.0,
                hdr_y,
                palette::muted(),
                &title,
            );
        }
        draw_button(
            ui,
            hits,
            self.new_profile_entry(),
            hdr_x + hdr_w - new_w,
            hdr_y,
            new_w,
            hdr_h,
            Tone::Secondary,
            new_label,
        );

        let sb_gutter: f32 = if overflows { 16.0 } else { 0.0 };
        let ix = popup_x + pad_x;
        let iw = (popup_w - pad_x * 2.0 - sb_gutter).max(80.0);

        let rows_top = hdr_y + header_total;
        let first_vertex = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();
        let fraction = if scroll < max_scroll {
            self.profile_fraction
        } else {
            0.0
        };
        let mut ly = rows_top - fraction * (row_h + row_gap);
        for (idx, profile) in profiles
            .iter()
            .enumerate()
            .skip(scroll)
            .take(visible + usize::from(fraction > 0.0))
        {
            let is_selected = profile.id == selected_id;
            let state = effective_profile_state(profile, setup);
            let row_hit = HitRect {
                id: ButtonId::SelectProfile(idx),
                x: ix,
                y: ly,
                w: iw,
                h: row_h,
            };
            if let Some(p) = ui.paint() {
                let hovered = row_hit.contains(p.cursor);
                if is_selected {
                    p.rounded(
                        ix,
                        ly,
                        iw,
                        row_h,
                        10.0,
                        color::with_alpha(palette::accent(), 0.16),
                    );
                    p.border(
                        ix,
                        ly,
                        iw,
                        row_h,
                        10.0,
                        color::with_alpha(palette::accent_star(), 0.65),
                    );
                } else if hovered {
                    p.rounded(ix, ly, iw, row_h, 10.0, palette::surface_hover());
                }

                let right_meta = match &state {
                    ProfileState::Installing(prog) => {
                        let pct = (stage_fraction(prog) * 100.0).round() as u32;
                        trf("Installing {pct}%", &[("pct", &pct.to_string())])
                    }
                    ProfileState::Failed(_) => tr("Failed").to_owned(),
                    ProfileState::Available => tr("Needs install").to_owned(),
                    ProfileState::Installed => profile_stats_line(profile),
                };
                let meta_col = match &state {
                    ProfileState::Failed(_) => col_danger,
                    ProfileState::Installing(_) | ProfileState::Available => palette::accent_star(),
                    ProfileState::Installed if is_selected => col_success,
                    ProfileState::Installed => palette::muted(),
                };

                self.draw_cover(p, &profile.id, ix + 8.0, ly + 4.0, row_h - 8.0);
                let tx = ix + row_h + 9.0;
                let max_row_w = (ix + iw - 10.0 - tx).max(0.0);
                let name_face = if is_selected {
                    Face::SemiBold
                } else {
                    Face::Medium
                };
                let name_col = if is_selected || hovered {
                    palette::text()
                } else {
                    palette::body()
                };
                // Prefer a legible profile name over two colliding or unreadable fragments.
                let meta_room = (max_row_w - 76.0).min(max_row_w * 0.56);
                let fit_meta = if meta_room >= 48.0 {
                    truncate_to_fit(p, Face::Regular, ui_theme::small(), &right_meta, meta_room)
                } else {
                    String::new()
                };
                let mw = p.measure(Face::Regular, ui_theme::small(), &fit_meta);
                let name_room = if mw > 0.0 {
                    max_row_w - mw - 12.0
                } else {
                    max_row_w
                };
                let fit_name = truncate_to_fit(p, name_face, 13.5, &profile.name, name_room);

                p.text_line(name_face, 13.5, row_h, tx, ly, name_col, &fit_name);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    row_h,
                    ix + iw - 10.0 - mw,
                    ly,
                    meta_col,
                    &fit_meta,
                );

                if let ProfileState::Installing(prog) = &state {
                    let frac = stage_fraction(prog);
                    let bar_y = ly + row_h - 3.0;
                    p.rounded(tx, bar_y, max_row_w, 2.5, 1.2, palette::bg_outer());
                    if frac > 0.0 {
                        p.rounded(
                            tx,
                            bar_y,
                            (max_row_w * frac).max(8.0).min(max_row_w),
                            2.5,
                            1.2,
                            palette::accent(),
                        );
                    }
                }
            }
            hits.push(row_hit);
            ly += row_h + row_gap;
        }

        super::widgets::clip_list(ui, hits, first_vertex, first_hit, ix, rows_top, iw, rows_h);

        // Right-edge slim scrollbar track + rounded thumb + tappable up/down regions when long.
        if overflows {
            let gutter_x = popup_x + popup_w - sb_gutter;
            let track_y = rows_top;
            let track_h = rows_h.max(24.0);
            let half_h = (track_h * 0.5).floor();
            let up_hit = HitRect {
                id: ButtonId::ProfileScrollUp,
                x: gutter_x,
                y: track_y,
                w: sb_gutter - 2.0,
                h: half_h,
            };
            let down_hit = HitRect {
                id: ButtonId::ProfileScrollDown,
                x: gutter_x,
                y: track_y + half_h,
                w: sb_gutter - 2.0,
                h: track_h - half_h,
            };
            if let Some(p) = ui.paint() {
                let bar_w: f32 = 4.0;
                let bar_x = gutter_x + ((sb_gutter - 2.0 - bar_w) * 0.5).round();
                p.rounded(
                    bar_x,
                    track_y + 2.0,
                    bar_w,
                    (track_h - 4.0).max(16.0),
                    2.0,
                    color::with_alpha(palette::border(), 0.48),
                );
                let usable_h = (track_h - 4.0).max(16.0);
                let thumb_h =
                    (visible as f32 / profiles.len() as f32 * usable_h).clamp(20.0, usable_h);
                let frac = if max_scroll == 0 {
                    0.0
                } else {
                    (scroll as f32 + fraction) / max_scroll as f32
                };
                let thumb_y = track_y + 2.0 + (frac * (usable_h - thumb_h)).round();
                let hovered = up_hit.contains(p.cursor) || down_hit.contains(p.cursor);
                p.rounded(
                    bar_x,
                    thumb_y,
                    bar_w,
                    thumb_h,
                    2.0,
                    if hovered {
                        palette::accent_star()
                    } else {
                        color::with_alpha(palette::muted(), 0.88)
                    },
                );
            }
            if scroll > 0 {
                hits.push(up_hit);
            }
            if scroll < max_scroll {
                hits.push(down_hit);
            }
        }
    }

    /// A message for the player over the page, its lower edge at `bottom`. It stays until it is tapped.
    /// The message bar goes by itself once there was time to read it, but not over a host's note.
    pub(super) fn expire_phone_note(&mut self, now: Instant) -> bool {
        let shown = self.phone_note.get_mut();
        if shown.as_ref().is_some_and(|(text, _)| Some(text) != self.status_note.as_ref()) {
            *shown = None;
        }
        let read = shown.as_ref().is_some_and(|(text, since)| {
            let secs = 3.0 + text.chars().count() as f32 / 15.0;
            Some(text) != self.kept_note.as_ref()
                && now.saturating_duration_since(*since).as_secs_f32() > secs
        });
        if read { (self.status_note, *shown) = (None, None); }
        read
    }

    pub(super) fn draw_phone_note(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, bottom: f32, w: f32, text: &str,
    ) {
        let mut lines = wrap_lines(ui.ro(), Face::Regular, 14.0, text, w - 60.0);
        lines.truncate(4);
        let h = (lines.len() as f32 * 20.0 + 28.0).max(48.0);
        let bar = HitRect { id: ButtonId::DismissNote, x, y: bottom - h, w, h };
        let start = super::motion::mark(ui);
        if let Some(p) = ui.paint() {
            let ink = color::hex(0x121212, 255);
            p.rounded(x, bar.y, w, h, 6.0, color::hex(0xffffff, 255));
            for (i, line) in lines.iter().enumerate() {
                p.text_line(Face::Regular, 14.0, 20.0, x + 16.0, bar.y + 14.0 + i as f32 * 20.0, ink, line);
            }
            super::widgets::draw_icon_search(p, x + w - 22.0, bar.y + h * 0.5, 18.0, ink, true);
        }
        let mut shown = self.phone_note.borrow_mut();
        if shown.as_ref().is_none_or(|(before, _)| before != text) {
            *shown = Some((text.to_owned(), std::time::Instant::now()));
        }
        let up = shown.as_ref().map_or(1.0, |(_, since)| self.motion.ease(*since, 0.0, 0.2));
        super::motion::shape(ui, start, up, 0.0, 12.0 * (1.0 - up), 1.0, 0.0, 0.0);
        hits.push(bar);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_remove_confirm(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        name: &str,
        worlds: usize,
    ) {
        let body = match worlds {
            0 => tr("Everything in it is deleted for good.").to_owned(),
            1 => tr("Its mods and 1 saved world are deleted for good. Vanilla worlds stay.").to_owned(),
            _ => trf(
                "Its mods and {count} saved worlds are deleted for good. Vanilla worlds stay.",
                &[("count", &worlds.to_string())],
            ),
        };
        let delete = if worlds == 0 { tr("Delete Profile") } else { tr("Delete Profile & Worlds") };
        // The name gives way, never the question around it.
        let frame = ui.ro().measure(Face::SemiBold, 20.0, &trf("Delete \"{name}\"?", &[("name", "")]));
        let name = truncate_to_fit(ui.ro(), Face::SemiBold, 20.0, name, w.min(QUESTION_W) - 48.0 - frame);
        draw_question(ui, hits, (x, y, w, avail_h), &trf("Delete \"{name}\"?", &[("name", &name)]), &body,
            (ButtonId::ConfirmRemoveProfile, Tone::Delete, delete), (ButtonId::CancelRemoveProfile, tr("Keep Profile")));
    }
}

/// Wrap by character so even long unbroken log paths remain readable.
fn wrap_log(ui: &crate::ui_theme::Ui<'_>, text: &str, width: f32, size: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0.0;
    for c in text.chars() {
        let mut buf = [0; 4];
        let w = ui.measure(Face::Mono, size, c.encode_utf8(&mut buf));
        if !line.is_empty() && used + w > width {
            lines.push(std::mem::take(&mut line));
            used = 0.0;
        }
        line.push(c);
        used += w;
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// Geometry `(thumb_y, thumb_h)` for a bottom-anchored scrollbar (`offset == 0` is the bottom,
/// `offset == content_h - track_h` is the top). Returns `None` when the content fits or the
/// track is too short.
pub(super) fn log_scrollbar_thumb(
    track_y: f32,
    track_h: f32,
    content_h: f32,
    offset: f32,
) -> Option<(f32, f32)> {
    let max_back = content_h - track_h;
    if max_back <= 0.5 || track_h < 24.0 || content_h <= 0.0 {
        return None;
    }
    let thumb_h = ((track_h / content_h) * track_h).clamp(20.0, track_h);
    let frac = (1.0 - (offset / max_back).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let thumb_y = track_y + (track_h - thumb_h) * frac;
    Some((thumb_y, thumb_h))
}
