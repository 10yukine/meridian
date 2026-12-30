//! Android's profile-scoped, Add content sheet. Packs and Shaders search only on submit.
//! Android Mods uses the registry in both layouts; file flows stay separate.

use super::contour_icons::{self as contour, Icon};
use super::phone_add_search::{SearchKey, SearchReply, SearchStart, SearchView};
use super::phone_pack_install::{Owner as PackOwner, Rows as PackRows, Status as PackStatus, Ticket as PackTicket};
use super::widgets::{
    Canvas, HitRect, clip_list, draw_icon_search, draw_input_pill, palette,
    truncate_to_fit,
};
use super::phone_page_header::HEIGHT as PAGE_HEADER_HEIGHT;
use super::{ButtonId, MobileLauncher, ProfileContent, Route};
use crate::launcher_backend::{ModSearch, Profile, VANILLA, i18n::{tr, trf}};
use crate::ui_theme::{Face, color};
use horizon_client_render::pack_browser::{Hit, ProjectType};
use std::{cell::{Cell, RefCell}, time::{Duration, Instant}};

#[path = "desktop_add.rs"]
mod desktop_add;

const TAP: f32 = 44.0;
const ROW: f32 = 52.0;
const GAP: f32 = 8.0;
const PAGE_FIELD: f32 = 50.0;
const PAGE_HEADER_TOP: f32 = 8.0;
const PAGE_ENTRY: Duration = Duration::from_millis(190);
const PAGE_IME_GAP: f32 = 16.0;
const PAGE_CHIP_GAP: f32 = 10.0;
const PAGE_CHIP_H: f32 = 32.0;
const ADD_TAB_FONT: f32 = 14.0;
const PAGE_CHIP_TAP_H: f32 = 50.0;
const PACK_STATUS_SIZE: f32 = 12.0;
const PACK_STATUS_MIN_SIZE: f32 = 11.0;
const PACK_STATUS_PADDING: f32 = 10.0;

/// Status is not a button. Grow its trailing lane to fit the label without
/// taking the title/author's first 96dp (45% of the lane on smaller phones).
fn pack_passive_status_width(text_lane: f32, label_width: f32, control_width: f32) -> f32 {
    let text_lane = text_lane.max(0.0);
    let title_min = (text_lane * 0.45).min(96.0);
    (label_width + PACK_STATUS_PADDING).ceil().max(control_width).min(text_lane - title_min)
}

#[cfg(test)]
#[test]
fn pack_passive_status_uses_measured_width_without_crowding_title() {
    // 416dp page: 16dp sides, 52dp cover, 12dp cover gap.
    let normal = 416.0 - 32.0 - 52.0 - 12.0;
    assert_eq!(pack_passive_status_width(normal, 72.0, 78.0), 82.0);
    assert_eq!(pack_passive_status_width(normal, 115.0, 78.0), 125.0);
    assert_eq!(pack_passive_status_width(normal, 24.0, 78.0), 78.0);
    assert_eq!(normal - pack_passive_status_width(normal, 300.0, 78.0), 96.0);

    // 280dp page: a typical long translation fits; a longer one yields to the title.
    let narrow = 280.0 * 0.92 - 52.0 - 12.0;
    assert_eq!(pack_passive_status_width(narrow, 94.0, 78.0), 104.0);
    let status = pack_passive_status_width(narrow, 245.0, 78.0);
    assert!(status <= narrow - narrow * 0.45);

    // Even where the old action column is suppressed, a passive label can fit.
    let small = 220.0 * 0.92 - 52.0 - 12.0;
    assert!(pack_passive_status_width(small, 65.0, 0.0) >= 65.0 + PACK_STATUS_PADDING);
    assert_eq!(pack_passive_status_width(-2.0, 72.0, 0.0), 0.0);
}

fn add_browse_chip_widths(label_widths: [f32; 3], available: f32) -> [f32; 3] {
    let ideal = label_widths.map(|width| (width + 36.0).max(52.0));
    let ideal_sum: f32 = ideal.iter().sum();
    let minimum = TAP * ideal.len() as f32;
    let room = available - PAGE_CHIP_GAP * (ideal.len() - 1) as f32;
    let fit = ((room - minimum) / (ideal_sum - minimum)).clamp(0.0, 1.0);
    ideal.map(|width| TAP + (width - TAP) * fit)
}

#[cfg(test)]
#[test]
fn add_browse_chips_keep_padding_and_fall_back_to_full_size_hits() {
    let roomy = add_browse_chip_widths([35.0, 55.0, 31.0], 384.0);
    assert_eq!(roomy, [71.0, 91.0, 67.0]);
    let translated = add_browse_chip_widths([110.0, 105.0, 95.0], 280.0);
    assert!(translated.iter().all(|&width| width >= TAP));
    assert!((translated.iter().sum::<f32>() + 2.0 * PAGE_CHIP_GAP - 280.0).abs() < 0.01);
    assert_eq!(add_browse_chip_widths([75.0; 3], 152.0), [44.0; 3]);
}
#[derive(Debug)]
struct AddBrowseTabs {
    slots: [[f32; 3]; 3],
    height: f32,
    label_pad: f32,
}

fn add_browse_tabs(ink: [f32; 3], width: f32, height_budget: f32) -> AddBrowseTabs {
    let single_row = |widths: [f32; 3], gap: f32, label_pad: f32| {
        let mut x = 0.0;
        let slots = widths.map(|w| {
            let slot = [x, 0.0, w];
            x += w + gap;
            slot
        });
        AddBrowseTabs { slots, height: PAGE_CHIP_TAP_H, label_pad }
    };
    let preferred = add_browse_chip_widths(ink, width);
    if preferred.into_iter().zip(ink).all(|(w, label)| w >= label + 28.0) {
        return single_row(preferred, PAGE_CHIP_GAP, 14.0);
    }
    for (gap, pad) in [(PAGE_CHIP_GAP, 8.0), (4.0, 8.0), (4.0, 4.0)] {
        let widths = ink.map(|label| (label + 2.0 * pad).ceil().max(TAP));
        if widths.iter().sum::<f32>() + 2.0 * gap <= width {
            return single_row(widths, gap, pad);
        }
    }

    let mut x = 0.0;
    let mut y = 0.0;
    let slots = ink.map(|label| {
        let w = (label + 16.0).ceil().clamp(TAP, width);
        if x > 0.0 && x + w > width {
            x = 0.0;
            y += PAGE_CHIP_TAP_H + GAP;
        }
        let slot = [x, y, w];
        x += w + 4.0;
        slot
    });
    let height = y + PAGE_CHIP_TAP_H;
    if height <= height_budget {
        return AddBrowseTabs { slots, height, label_pad: 8.0 };
    }
    // A short page cannot spend its results or text field on another tab row.
    // Keep all controls visible at the original hit height and only ellipsize.
    let need = ink.map(|label| label + 8.0);
    let gap = 4.0;
    single_row(super::pill_width::fit_label_row(preferred, need, width - 2.0 * gap, TAP), gap, 4.0)
}

#[cfg(test)]
#[test]
fn add_browse_tabs_preserve_roomy_geometry_and_wrap_or_fit_before_truncating() {
    let layout = add_browse_tabs([35.0, 55.0, 31.0], 384.0, 300.0);
    assert_eq!(layout.slots, [[0.0, 0.0, 71.0], [81.0, 0.0, 91.0], [182.0, 0.0, 67.0]]);
    assert_eq!((layout.height, layout.label_pad, ADD_TAB_FONT), (50.0, 14.0, 14.0));
    let layout = add_browse_tabs([110.0, 105.0, 95.0], 288.0, 200.0);
    assert_eq!(layout.height, 108.0);
    for ([x, y, w], measured) in layout.slots.into_iter().zip([110.0, 105.0, 95.0]) {
        assert!(x + w <= 288.0 && w >= measured + 2.0 * layout.label_pad);
        assert!(y + PAGE_CHIP_TAP_H <= layout.height);
    }
    let short = add_browse_tabs([30.0, 230.0, 120.0], 288.0, 55.0);
    assert_eq!(short.height, 50.0);
    let mut edge = 0.0;
    for [x, y, w] in short.slots {
        assert!(x >= edge && x + w <= 288.0 && y == 0.0 && w >= TAP);
        edge = x + w;
    }
    let compact = add_browse_tabs([42.0, 56.0, 45.0], 152.0, 52.0);
    assert_eq!(compact.height, 50.0);
    assert!(compact.slots.iter().all(|[x, y, w]| *x + *w <= 152.0 && *y == 0.0 && *w >= TAP));
}

const MAX_QUERY: usize = 64;
type Bounds = (f32, f32, f32, f32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AddCommand {
    Open(ProfileContent),
    FromMiniPlayer,
    Close,
    PageBack,
    Select(ProfileContent),
    Focus,
    Clear,
    Submit,
    AddMod(usize),
    InstallPack(PackTicket),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddOrigin {
    Dock(Route, super::ModsPresentation),
    Album,
    Search,
    Home,
    /// The PC's right panel.
    Panel,
}

#[derive(Clone, Copy)]
enum PageEntry {
    Pending,
    Playing(Instant),
    Settled,
}

pub(super) struct AddSheet {
    origin: AddOrigin,
    pub(super) session: u64,
    pub(super) profile_id: String,
    vanilla: bool,
    pub(super) kind: ProfileContent,
    pub(super) query: String,
    pub(super) focused: bool,
    find: bool,
    portrait_page: Cell<bool>,
    page_entry: Cell<PageEntry>,
    tab_entry: Cell<PageEntry>,
    browse_scroll: f32,
    find_scroll: f32,
    pub(super) scroll: f32,
    pub(super) search: SearchView,
    mod_error: Option<String>,
    pack_owner: Option<PackOwner>,
    pack_rows: RefCell<PackRows>,
    featured_pack: Option<Hit>,
    pack_error: Option<&'static str>,
    dragging: bool,
    bounds: Cell<Option<Bounds>>,
    results: Cell<Option<Bounds>>,
    max_scroll: Cell<f32>,
    /// Last unfocused safe height. NativeActivity may overlay the IME without resizing.
    resting_height: Cell<f32>,
    #[cfg(any(test, target_os = "android"))]
    ime_occlusion_px: u32,
    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    ime_measured: bool,
}

/// Browse and Find share a placeholder rather than the persistent label of legacy forms.
fn page_field_parts<'a>(w: f32, hint: &'a str, query: &'a str) -> (Option<f32>, f32, &'a str) {
    let icon = (w >= 88.0).then_some(26.0);
    (icon, if icon.is_some() { 44.0 } else { 12.0 }, if query.is_empty() { hint } else { query })
}

fn draw_page_search_field(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w, h): Bounds,
    hint: &str, query: &str, focused: bool, browse: bool,
) {
    let hit = HitRect { id: ButtonId::DetailAdd(AddCommand::Focus), x, y, w, h };
    if let Some(p) = ui.paint() {
        let fill = if hit.contains(p.cursor) && !focused {
            color::hex(0x333333, 255)
        } else {
            color::hex(0x202020, 255)
        };
        p.rounded(x, y, w, h, h * 0.5, fill);
        p.border(x, y, w, h, h * 0.5,
            if focused { palette::accent_star() } else { color::hex(0x3d3d3d, 255) });
        let (icon, inset, text) = page_field_parts(w, hint, query);
        let start = x + inset;
        let size = 16.0;
        if let Some(center) = icon {
            draw_icon_search(p, x + center, y + h * 0.5, 18.0, palette::text(), false);
        }
        let hint_visible = query.is_empty();
        let lead = if focused && hint_visible { 3.0 } else { 0.0 };
        let room = (w - inset - lead - 12.0).max(0.0);
        let caret_width = if focused && !hint_visible { 3.0 } else { 0.0 };
        let text_room = (room - caret_width).max(0.0);
        let text = if focused && !hint_visible {
            // Retain the end of the draft, without slicing in the middle of a UTF-8 character.
            let mut tail = text;
            while p.measure(Face::Regular, size, tail) > text_room {
                let Some(first) = tail.chars().next() else { break };
                tail = &tail[first.len_utf8()..];
            }
            tail.to_owned()
        } else if p.measure(Face::Regular, size, "…") <= text_room {
            truncate_to_fit(p, Face::Regular, size, text, text_room)
        } else {
            String::new()
        };
        let ink = if hint_visible && !browse { palette::muted() } else { palette::text() };
        p.text_line(Face::Regular, size, h, start + lead, y, ink, &text);
        if focused {
            let advance = if hint_visible { 0.0 } else { p.measure(Face::Regular, size, &text) };
            p.rounded(start + advance, y + (h - 18.0) * 0.5, 1.0, 18.0, 0.5, palette::accent_star());
        }
    }
    hits.push(hit);
}

#[cfg(test)]
#[test]
fn page_search_placeholder_and_query_share_the_leading_anchor() {
    for (hint, query, expected) in [
        ("Search", "", "Search"), ("Search", "Fixture", "Fixture"),
        ("Search", "群島", "群島"), ("What would you like to add?", "", "What would you like to add?"),
    ] {
        assert_eq!(page_field_parts(384.0, hint, query), (Some(26.0), 44.0, expected));
    }
    assert_eq!(page_field_parts(44.0, "Search", "query"), (None, 12.0, "query"));
    for w in 44..=580 {
        let w = w as f32;
        let (icon, inset, _) = page_field_parts(w, "Search", "");
        assert!(w - inset - 12.0 >= 20.0);
        if let Some(center) = icon {
            assert!(center - 9.0 > 0.0 && center + 9.0 < inset);
        }
    }
}

fn page_search_gap(occluding: bool, safe_bottom: f32) -> f32 {
    if occluding { PAGE_IME_GAP } else { (PAGE_IME_GAP - safe_bottom).max(8.0) }
}

fn contains((x, y, w, h): Bounds, at: (f32, f32)) -> bool {
    (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1)
}

impl AddSheet {
    #[cfg(test)]
    pub(super) fn featured_pack_id(&self) -> Option<&str> {
        self.featured_pack.as_ref().map(|hit| hit.id.as_str())
    }

    fn new(session: u64, profile_id: String, kind: ProfileContent, origin: AddOrigin) -> Self {
        let vanilla = profile_id == VANILLA;
        Self {
            origin,
            session,
            profile_id,
            vanilla,
            kind,
            query: String::new(),
            focused: false,
            find: false,
            portrait_page: Cell::new(false),
            page_entry: Cell::new(PageEntry::Pending),
            tab_entry: Cell::new(PageEntry::Settled),
            browse_scroll: 0.0,
            find_scroll: 0.0,
            scroll: 0.0,
            search: SearchView::Preview,
            mod_error: None,
            pack_owner: None,
            pack_rows: RefCell::new(PackRows::default()),
            featured_pack: None,
            pack_error: None,
            dragging: false,
            bounds: Cell::new(None),
            results: Cell::new(None),
            max_scroll: Cell::new(0.0),
            resting_height: Cell::new(0.0),
            #[cfg(any(test, target_os = "android"))]
            ime_occlusion_px: 0,
            #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
            ime_measured: false,
        }
    }

    fn entry_eligible(&self) -> bool {
        self.portrait_page.get() && !self.find && !self.focused
    }

    fn animating_entry(entry: PageEntry, now: Instant) -> bool {
        match entry {
            PageEntry::Pending => true,
            PageEntry::Playing(start) => now.saturating_duration_since(start) < PAGE_ENTRY,
            PageEntry::Settled => false,
        }
    }

    pub(super) fn entry_animating(&self, now: Instant, animate: bool) -> bool {
        animate && self.entry_eligible() && (Self::animating_entry(self.page_entry.get(), now)
            || Self::animating_entry(self.tab_entry.get(), now))
    }

    fn entry_alpha(&self, now: Instant, animate: bool) -> f32 {
        self.transition_alpha(&self.page_entry, now, animate)
    }

    fn transition_alpha(&self, state: &Cell<PageEntry>, now: Instant, animate: bool) -> f32 {
        // Find/IME owns its own geometry. Switching directly to Find must not
        // animate the editor or replay an old animation when it backs to Browse.
        if !self.entry_eligible() || !animate {
            state.set(PageEntry::Settled);
            return 1.0;
        }
        let start = match state.get() {
            PageEntry::Pending => {
                state.set(PageEntry::Playing(now));
                now
            }
            PageEntry::Playing(start) => start,
            PageEntry::Settled => return 1.0,
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= PAGE_ENTRY {
            state.set(PageEntry::Settled);
            return 1.0;
        }
        let t = elapsed.as_secs_f32() / PAGE_ENTRY.as_secs_f32();
        0.30 + 0.70 * t * t * (3.0 - 2.0 * t)
    }

    /// Whether this edit delivered an explicit Enter. Nothing starts on text entry alone.
    pub(super) fn type_text(&mut self, text: &str) -> bool {
        if !self.focused {
            return false;
        }
        for ch in text.chars() {
            if ch == '\r' || ch == '\n' {
                self.focused = false;
                return true;
            }
            if !ch.is_control() && self.query.chars().count() < MAX_QUERY {
                self.query.push(ch);
                self.reset_search();
            }
        }
        false
    }

    fn reset_search(&mut self) {
        self.pack_rows.get_mut().clear();
        self.pack_error = None;
        self.search = SearchView::Preview;
        self.scroll = 0.0;
    }

    pub(super) fn backspace(&mut self) {
        if self.focused && self.query.pop().is_some() {
            self.reset_search();
        }
    }


    pub(super) fn tapped_outside(&self, at: (f32, f32)) -> bool {
        self.bounds.get().is_none_or(|bounds| !contains(bounds, at))
    }

    pub(super) fn drag_from(&mut self, at: (f32, f32)) {
        self.dragging = self.results.get().is_some_and(|bounds| contains(bounds, at));
    }

    pub(super) fn scroll(&mut self, delta: f32) {
        if self.dragging {
            self.scroll = (self.scroll.min(self.max_scroll.get()) - delta)
                .clamp(0.0, self.max_scroll.get());
        }
    }
}

fn search_project(kind: ProfileContent) -> Option<ProjectType> {
    super::pack_kind::PackKind::from_content(kind).map(super::pack_kind::PackKind::project)
}

impl MobileLauncher {
    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn android_add_sheet_ticket(&self) -> Option<u64> {
        self.detail_add.as_ref().map(|sheet| sheet.session)
    }

    #[cfg(any(test, target_os = "android"))]
    #[doc(hidden)]
    pub fn set_android_add_ime_occlusion(&mut self, pixels: u32) -> bool {
        self.detail_add.as_mut().is_some_and(|sheet| {
            std::mem::replace(&mut sheet.ime_occlusion_px, pixels) != pixels
        })
    }

    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    #[doc(hidden)]
    pub fn set_offline_qa_add_ime_measured(&mut self, measured: bool) -> bool {
        self.detail_add.as_mut().is_some_and(|sheet| {
            std::mem::replace(&mut sheet.ime_measured, measured) != measured
        })
    }

    fn android_add_pages_enabled(&self) -> bool {
        #[cfg(test)]
        let enabled = self.test_android_add_pages;
        #[cfg(not(test))]
        let enabled = cfg!(target_os = "android");
        enabled && !self.desktop
    }

    pub(super) fn android_add_portrait_page(&self, width: f32, height: f32) -> bool {
        self.android_add_pages_enabled() && width < height
    }

    pub(super) fn home_add_replaces_underlay(&self, width: f32, height: f32) -> bool {
        self.android_add_portrait_page(width, height)
            && self.detail_add.as_ref().is_some_and(|sheet| {
                matches!(sheet.origin, AddOrigin::Dock(Route::Home, _) | AddOrigin::Home)
            })
    }

    pub(super) fn android_add_sheet_enabled(&self) -> bool {
        #[cfg(test)]
        if self.test_android_add_sheet {
            return !self.desktop;
        }

        cfg!(target_os = "android") && !self.desktop
    }

    pub(super) fn detail_add_action(&self, kind: ProfileContent) -> ButtonId {
        if kind == ProfileContent::Imported {
            ButtonId::OpenInstalledImport
        } else if self.android_add_sheet_enabled() && self.route == Route::Home && self.profile_detail {
            ButtonId::DetailAdd(AddCommand::Open(kind))
        } else {
            ButtonId::Discover(kind)
        }
    }

    fn add_sheet_profile<'a>(&self, id: &str, profiles: &'a [Profile], origin: AddOrigin) -> Option<&'a Profile> {
        let same_origin = match origin {
            AddOrigin::Dock(route, mods) => self.route == route && (route != Route::Mods || self.mods_presentation() == mods),
            AddOrigin::Album => self.route == Route::Home && self.profile_detail,
            AddOrigin::Search => self.phone_browsing(),
            AddOrigin::Home => self.route == Route::Home && !self.profile_detail,
            AddOrigin::Panel => true,
        };
        if self.desktop != (origin == AddOrigin::Panel) || !(self.desktop || self.android_add_sheet_enabled()) || !same_origin || self.backend.selected_profile() != id {
            return None;
        }
        profiles.iter().find(|profile| profile.id == id)
    }

    fn open_profile_add(&mut self, kind: ProfileContent, origin: AddOrigin) {
        let id = self.backend.selected_profile();
        if self.detail_add.is_none()
            && kind != ProfileContent::Imported
            && self.add_sheet_profile(&id, &self.backend.profiles(), origin).is_some()
        {
            // Retain the underlying page and query but release its keyboard focus.
            match origin {
                AddOrigin::Album => self.installed_search_focused = false,
                AddOrigin::Search => self.mod_search_focused = false,
                AddOrigin::Dock(..) => {
                    self.release_android_profile_search_ime();
                    self.settings_filter_focused = false;
                    self.game_args_focused = false;
                }
                AddOrigin::Home | AddOrigin::Panel => {}
            }
            let session = self.add_pack_search.advance();
            let vanilla = self.backend.profile_kind(&id).is_vanilla();
            let pack_owner = self.phone_pack_owner(&id);
            let mut sheet = AddSheet::new(session, id, kind, origin);
            sheet.vanilla = vanilla;
            sheet.pack_owner = pack_owner;
            self.detail_add = Some(sheet);
        }
    }

    pub(super) fn open_phone_discovery_catalogue(&mut self, kind: ProfileContent) -> bool {
        if !self.android_add_sheet_enabled() || kind == ProfileContent::Imported {
            return false;
        }
        let origin = if self.phone_browsing() {
            AddOrigin::Search
        } else if self.route == Route::Home && !self.profile_detail {
            AddOrigin::Home
        } else {
            return false;
        };
        self.open_profile_add(kind, origin);
        true
    }

    /// Open the already-known Home/Search row, without sending a new catalogue query.
    pub(super) fn open_phone_discovery_pack(&mut self, kind: ProfileContent, index: usize) -> bool {
        if !self.android_add_sheet_enabled() { return false; }
        if search_project(kind).is_none() { return false; }
        let origin = if self.phone_browsing() {
            AddOrigin::Search
        } else if self.route == Route::Home && !self.profile_detail {
            AddOrigin::Home
        } else {
            return false;
        };
        if self.detail_add.is_some() || self.running_since.is_some() { return true; }
        if let Some(hit) = self.catalogue_hit(kind, index).map(|(_, hit)| hit.clone())
        {
            self.open_profile_add(kind, origin);
            if let Some(sheet) = &mut self.detail_add { sheet.featured_pack = Some(hit); }
        }
        true // A missing/stale row must not fall through to the old implicit search.
    }

    pub(super) fn back_detail_add(&mut self) -> bool {
        let Some(sheet) = &mut self.detail_add else { return false };
        if sheet.portrait_page.get() && sheet.find {
            if sheet.focused {
                sheet.focused = false;
            } else {
                sheet.find = false;
                sheet.pack_rows.get_mut().clear();
                sheet.find_scroll = sheet.scroll;
                sheet.scroll = sheet.browse_scroll;
            }
        } else {
            self.detail_add = None;
        }
        true
    }

    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    #[doc(hidden)]
    pub fn android_add_find_ime_ticket(&self) -> Option<u64> {
        self.detail_add.as_ref()
            .filter(|sheet| sheet.portrait_page.get() && sheet.find && sheet.focused)
            .map(|_| self.add_find_ime_generation)
    }

    #[cfg(any(test, target_os = "android"))]
    #[doc(hidden)]
    pub fn release_android_detail_add_ime(&mut self) -> bool {
        self.detail_add.as_mut().is_some_and(|sheet| {
            sheet.portrait_page.get() && sheet.find && std::mem::take(&mut sheet.focused)
        })
    }

    /// The keyboard went away over the open sheet: its field goes back to its place, and a tap
    /// beside it doesn't bring the keyboard back.
    #[cfg(any(test, target_os = "android"))]
    #[doc(hidden)]
    pub fn android_add_keyboard_closed(&mut self) -> bool {
        self.detail_add.as_mut().is_some_and(|sheet| std::mem::take(&mut sheet.focused))
    }

    pub(super) fn handle_detail_add(&mut self, command: AddCommand) -> Option<super::Action> {
        // Unlike global/profile search actions, none of these touches the installed search,
        // sort, selection or scroll. Only an explicit exit can hand off to existing routing.
        if command == AddCommand::FromMiniPlayer {
            let origin = if self.route == Route::Home && self.profile_detail {
                AddOrigin::Album
            } else if self.phone_browsing() {
                AddOrigin::Search
            } else {
                AddOrigin::Dock(self.route, self.mods_presentation())
            };
            self.open_profile_add(ProfileContent::Packs, origin);
            return None;
        }
        if let AddCommand::Open(kind) = command {
            self.open_profile_add(kind, AddOrigin::Album);
            return None;
        }
        if command == AddCommand::Close {
            self.detail_add = None;
            return None;
        }
        if command == AddCommand::PageBack {
            if let Some(sheet) = &mut self.detail_add {
                sheet.focused = false;
            }
            self.back_detail_add();
            return None;
        }
        let sheet = self.detail_add.as_ref()?;
        if self.add_sheet_profile(&sheet.profile_id, &self.backend.profiles(), sheet.origin).is_none() {
            return None;
        }
        if command == AddCommand::Submit {
            self.submit_detail_add_search();
            return None;
        }
        if let AddCommand::InstallPack(ticket) = command {
            let Some(hit) = sheet.pack_rows.borrow().hit(sheet.session, ticket).cloned() else { return None; };
            let (owner, profile, kind) = (sheet.pack_owner.clone(), sheet.profile_id.clone(), sheet.kind);
            let result = self.start_phone_pack_download(owner, &profile, kind, hit);
            if let Some(open) = &mut self.detail_add { open.pack_error = result.err(); }
            return None;
        }
        if let AddCommand::AddMod(index) = command {
            if !(self.desktop || self.android_add_sheet_enabled()) || sheet.vanilla || sheet.kind != ProfileContent::Mods {
                return None;
            }
            let pid = sheet.profile_id.clone();
            if self.backend.profile_kind(&pid).is_vanilla() { return None; }
            if let ModSearch::Done(entries) = self.backend.mod_search()
                && let Some(item) = entries.get(index)
                && !self.backend.mods(&pid).iter().any(|m| m.info.id == item.id)
            {
                let result = if cfg!(all(target_os = "android", feature = "offline-qa")) {
                    Err(tr("Offline QA: external actions are disabled.").into())
                } else {
                    self.backend.add_mod(&pid, &item.id)
                };
                if result.is_ok() {
                    self.last_added_mod = Some((pid, item.id.clone()));
                }
                if let Some(open) = &mut self.detail_add { open.mod_error = result.err(); }
            }
            return None;
        }
        // Imported belongs to the profile's dedicated down button, not Add Browse.
        if command == AddCommand::Select(ProfileContent::Imported) {
            return None;
        }
        let sheet = self.detail_add.as_mut()?;
        match command {
            AddCommand::Select(kind) if sheet.kind != kind => {
                if sheet.entry_eligible() {
                    sheet.page_entry.set(PageEntry::Settled);
                    sheet.tab_entry.set(PageEntry::Pending);
                }
                sheet.kind = kind;
                sheet.featured_pack = None;
                sheet.find_scroll = 0.0;
                sheet.query.clear();
                sheet.reset_search();
            }
            AddCommand::Focus => {
                if sheet.portrait_page.get() && !sheet.find {
                    sheet.page_entry.set(PageEntry::Settled);
                    sheet.tab_entry.set(PageEntry::Settled);
                    sheet.find = true;
                    sheet.pack_rows.get_mut().clear();
                    sheet.browse_scroll = sheet.scroll;
                    sheet.scroll = sheet.find_scroll;
                }
                if sheet.portrait_page.get() && !sheet.focused {
                    self.add_find_ime_generation = self.add_find_ime_generation.wrapping_add(1);
                }
                sheet.focused = true;
            }
            AddCommand::Clear => {
                if sheet.portrait_page.get() && sheet.find && !sheet.focused {
                    self.add_find_ime_generation = self.add_find_ime_generation.wrapping_add(1);
                }
                sheet.query.clear();
                sheet.focused = true;
                sheet.reset_search();
            }
            _ => {}
        }
        None
    }

    // The caller already verified the exact active profile; do not borrow or
    // replace the browser that owns installed files and may be downloading.
    fn submit_detail_add_search(&mut self) {
        let Some(sheet) = &mut self.detail_add else { return };
        let query = sheet.query.trim();
        if query.is_empty() {
            return;
        }
        if sheet.kind == ProfileContent::Mods && !sheet.vanilla {
            sheet.focused = false;
            sheet.scroll = 0.0;
            sheet.mod_error = None;
            if cfg!(all(target_os = "android", feature = "offline-qa")) {
                sheet.mod_error = Some(tr("Live search is disabled in Offline QA").into());
            } else {
                // The sheet filters by its own field. A backend search would narrow the
                // catalogue every other list reads; an empty one still retries a failed load.
                self.backend.search_mods("");
            }
            return;
        }
        let Some(project) = search_project(sheet.kind) else { return };
        sheet.focused = false;
        if matches!(sheet.search, SearchView::Loading(_) | SearchView::Results(_)) {
            return;
        }
        sheet.scroll = 0.0;
        sheet.pack_rows.get_mut().clear();
        let game = self.backend.profile_game(&sheet.profile_id);
        sheet.search = match self.add_pack_search.start(sheet.session, &sheet.profile_id, project, query, &game) {
            SearchStart::Started(key) => SearchView::Loading(key),
            SearchStart::Busy => SearchView::Waiting,
            SearchStart::Offline => SearchView::Offline,
        };
    }

    pub(super) fn poll_detail_add_search(&mut self) -> bool {
        let Some((key, reply)) = self.add_pack_search.poll() else { return false };
        self.receive_detail_add_search(key, reply);
        // Even a discarded receipt frees the worker slot for the next explicit Search.
        true
    }

    pub(super) fn receive_detail_add_search(&mut self, key: SearchKey, reply: SearchReply) {
        let Some(sheet) = &self.detail_add else { return };
        let Some(project) = search_project(sheet.kind) else { return };
        if !matches!(&sheet.search, SearchView::Loading(wanted) if *wanted == key)
            || !key.matches(sheet.session, &sheet.profile_id, project, &sheet.query)
        {
            return;
        }
        let valid = self.add_sheet_profile(&sheet.profile_id, &self.backend.profiles(), sheet.origin).is_some();
        let sheet = self.detail_add.as_mut().unwrap();
        sheet.pack_rows.get_mut().clear();
        sheet.search = if !valid {
            SearchView::Preview
        } else {
            match reply {
                // Keep provider order and fuzzy matches, not the preview's literal filter.
                SearchReply::Hits(mut hits) => {
                    hits.truncate(horizon_client_render::pack_browser::LIMIT);
                    SearchView::Results(hits)
                }
                SearchReply::Failed => SearchView::Failed,
            }
        };
        sheet.scroll = 0.0;
    }

    fn registry_matches(name: &str, description: &str, normalized: &str) -> bool {
        normalized.is_empty() || name.to_lowercase().contains(normalized)
            || description.to_lowercase().contains(normalized)
    }

    pub(super) fn add_catalogue_preview<'a>(
        &'a self, kind: ProfileContent, query: &str, mods: &'a ModSearch,
    ) -> (bool, Vec<(&'a str, &'a str)>) {
        let query = query.trim().to_lowercase();
        let matches = |name: &str, description: &str| {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || description.to_lowercase().contains(&query)
        };
        if kind == ProfileContent::Mods {
            return match mods {
                ModSearch::Done(items) => (true, items.iter()
                    .filter(|item| Self::registry_matches(&item.name, &item.description, &query))
                    .map(|item| (item.name.as_str(), item.version.as_str()))
                    .collect()),
                _ => (false, Vec::new()),
            };
        }
        let (available, rows) = self.pack_catalogue_preview(kind, &query);
        (available, rows.into_iter().map(|item| (item.title.as_str(), item.author.as_str())).collect())
    }

    fn pack_catalogue_preview(&self, kind: ProfileContent, query: &str) -> (bool, Vec<&Hit>) {
        let Some(project) = search_project(kind) else { return (false, Vec::new()); };
        let browser = self.profile_pack_browser.as_ref()
            .filter(|b| b.project_type == project && !b.hits.is_empty())
            .or_else(|| self.discovery.iter().find(|b| b.project_type == project));
        let Some(browser) = browser.filter(|b| !b.hits.is_empty()) else {
            return (false, Vec::new());
        };
        let rows = browser.hits.iter().filter(|item| query.is_empty()
            || item.title.to_lowercase().contains(query) || item.author.to_lowercase().contains(query)).collect();
        (true, rows)
    }

    pub(super) fn draw_detail_add_sheet(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        profiles: &[Profile],
        (left, top, width, height): Bounds,
    ) {
        let Some(sheet) = &self.detail_add else { return };
        let profile = self.add_sheet_profile(&sheet.profile_id, profiles, sheet.origin);
        let vanilla = sheet.vanilla;
        let vanilla_mods = vanilla && sheet.kind == ProfileContent::Mods;
        let have_owner = profile.is_some();
        let registry = if have_owner && !vanilla_mods && sheet.kind == ProfileContent::Mods {
            self.backend.mod_search()
        } else {
            ModSearch::Idle
        };
        let searchable = have_owner && search_project(sheet.kind).is_some();
        // Host passes the stable shell extent when the IME overlays or resizes it.
        // Choose the presentation before subtracting the IME loss.
        let android_surface = self.android_add_pages_enabled();
        let page = self.android_add_portrait_page(width, height);
        sheet.portrait_page.set(page);
        // The page's header stands where Settings' does.
        let (top, height) = if page {
            let raised = self.portrait_static_top();
            (raised, height + top - raised)
        } else { (top, height) };
        let find = page && sheet.find;
        let registry_mods = have_owner && !vanilla_mods && sheet.kind == ProfileContent::Mods;
        let registry_rows: Vec<_> = if registry_mods {
            if let ModSearch::Done(entries) = &registry {
                let query = if find || !page { sheet.query.trim().to_lowercase() } else { String::new() };
                entries.iter().enumerate().filter(|(_, item)|
                    Self::registry_matches(&item.name, &item.description, &query)).collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let installed = if registry_mods { self.backend.mods(&sheet.profile_id) } else { Vec::new() };
        let (pack_available, pack_hits): (bool, Vec<&Hit>) = if !searchable {
            (false, Vec::new())
        } else if !find && (page || sheet.query.trim().is_empty()) && let Some(hit) = &sheet.featured_pack {
            (true, vec![hit])
        } else {
            match (&sheet.search, page, find) {
                (_, true, true) if sheet.query.trim().is_empty() => (false, Vec::new()),
                (_, true, false) => self.pack_catalogue_preview(sheet.kind, ""),
                (SearchView::Results(hits), _, _) => (false, hits.iter().collect()),
                (SearchView::Preview, _, _) => self.pack_catalogue_preview(sheet.kind, &sheet.query.trim().to_lowercase()),
                _ => (false, Vec::new()),
            }
        };
        sheet.pack_rows.borrow_mut().bind(&pack_hits);
        let (preview_available, rows) = if searchable {
            (pack_available, pack_hits.iter().map(|hit| (hit.title.as_str(), hit.author.as_str())).collect())
        } else {
            match (&sheet.search, page, find) {
                (_, true, true) if sheet.query.trim().is_empty() => (false, Vec::new()),
                (_, true, false) if have_owner && !vanilla_mods => {
                    self.add_catalogue_preview(sheet.kind, "", &registry)
                }
                (SearchView::Preview, _, _) if have_owner && !vanilla_mods => {
                    self.add_catalogue_preview(sheet.kind, &sheet.query, &registry)
                }
                _ => (false, Vec::new()),
            }
        };
        let pack_owner = sheet.pack_owner.as_ref().filter(|owner| {
            self.phone_pack_owner(&sheet.profile_id).as_ref() == Some(*owner)
        });

        // Only this overlay loses bottom space. The shell was laid out and painted
        // at its original viewport: no header, cover, card or dock reflow.
        #[cfg(any(test, target_os = "android"))]
        let (height, ime_occluding) = if sheet.ime_occlusion_px > 0 {
            let depth = sheet.ime_occlusion_px as f32 / ui.ro().density;
            // The sheet edges meet the actual occupied keyboard edge; the safe
            // bottom has already been reserved by the normal viewport.
            ((height - (depth - self.safe.bottom).max(0.0)).max(0.0), true)
        } else {
            (height, false)
        };
        #[cfg(not(any(test, target_os = "android")))]
        let ime_occluding = false;
        // Keep a close control and the focused field in view even if the IME leaves
        // a short viewport. Only the results area scrolls; the footer cannot be covered.
        let side = width >= 560.0 && width > height;
        let w = if page { width } else { width.min(if side { 688.0 } else { 540.0 }) };
        let available = (height - if page { 0.0 } else if side { 16.0 } else { 8.0 }).max(0.0);
        if !ime_occluding && ((!page && !sheet.focused) || (page && !sheet.focused && !find)) {
            sheet.resting_height.set(height);
        }
        // A small/no resize is not evidence that the bottom is visible. While editing,
        // the overlay can cover it entirely on a plain NativeActivity. Keep the query in
        // the upper portion until a real layout reduction gives us usable bounds.
        #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
        let ime_measured = sheet.ime_measured;
        #[cfg(not(any(test, all(target_os = "android", feature = "offline-qa"))))]
        let ime_measured = false;
        let overlay_ime =
            sheet.focused && !ime_measured && !ime_occluding
                && height + 64.0 >= sheet.resting_height.get();
        let available = if overlay_ime && !page {
            available.min((height * 0.50).max(132.0))
        } else {
            available
        };
        let compact = side || available < 245.0;
        let pad = (w * if page { 0.0418 } else { 0.04 }).clamp(8.0, 16.0);
        let iw = w - 2.0 * pad;
        let inline_title = (iw * 0.36).min(224.0);
        // A narrow keyboard viewport can get the landscape inset fallback.
        // Reserve both full touch targets, and stack the field if the inline row cannot fit.
        let inline = !page && compact && (!(searchable || registry_mods) || iw - inline_title - TAP - 2.0 * GAP >= 2.0 * TAP);
        let top_pad = if page || compact { PAGE_HEADER_TOP } else { 24.0 };
        // Browse chips/rows already match the reference; keep their existing anchor.
        // In Find, anchor the clip and keyboard guard to the actual shorter toolbar.
        let head = if page && find {
            PAGE_HEADER_HEIGHT
        } else if page && have_owner {
            45.5
        } else {
            top_pad + TAP + if page || inline || !have_owner { 0.0 } else { TAP + GAP }
        };
        // Leave space for feedback while the IME is shrinking the visible area:
        // a result row or empty message is more useful than the secondary routes.
        let compact_edit = sheet.focused && available < 245.0;
        let add_tabs = [
            (ProfileContent::Packs, tr("Packs")),
            (ProfileContent::Shaders, tr("Shaders")),
            (ProfileContent::Mods, tr("Mods")),
        ];
        let tab_gap = if page { PAGE_CHIP_GAP } else { 0.0 };
        let tab_hit_h = if page { PAGE_CHIP_TAP_H } else { TAP };
        let tabs = have_owner && !find && !compact_edit
            && iw >= TAP * add_tabs.len() as f32 + tab_gap * (add_tabs.len() - 1) as f32
            && available >= head + tab_hit_h + 16.0;
        let page_visible_height = if page && overlay_ime {
            (height * 0.50).max(head + PAGE_FIELD + PAGE_IME_GAP).min(available)
        } else {
            available
        };
        let field_gap = page_search_gap(ime_occluding, self.safe.bottom);
        let page_tabs = (page && tabs).then(|| {
            let ink = add_tabs.map(|(_, label)| ui.ro().measure(Face::SemiBold, ADD_TAB_FONT, label));
            // Keep the bottom field, divider, and at least one status line clear.
            let budget = page_visible_height - PAGE_FIELD - field_gap - head - 2.0 * GAP - 24.0;
            add_browse_tabs(ink, iw, budget)
        });
        let tabs_h = if tabs { page_tabs.as_ref().map_or(tab_hit_h, |layout| layout.height) + GAP } else { 0.0 };
        let min_body = 48.0;
        let content_h = if rows.is_empty() { min_body } else { (rows.len() as f32 * ROW + 24.0).min(236.0) };
        let h = if page { available } else { (head + tabs_h + content_h + GAP).min(available) };
        let x = left + (width - w) * 0.5;
        let y = top + if page { 0.0 } else if overlay_ime {
            (height - h).min(8.0).max(0.0)
        } else if side {
            (height - h) * 0.5
        } else {
            height - h
        };
        let ix = x + pad;
        let head_y = y + top_pad;
        let ux = ix + iw;
        let title_w = if inline && have_owner { inline_title } else { iw - TAP };
        sheet.bounds.set(None);
        sheet.results.set(None);
        sheet.max_scroll.set(0.0);
        if iw < TAP || available < if page { PAGE_HEADER_HEIGHT } else { top_pad + TAP } {
            return;
        }
        sheet.bounds.set(Some((x, y, w, h)));
        // Unknown overlay keeps the input reachable until an actual inset, shrink or
        // trustworthy visibility sample arrives. Detected overlap is applied once above.
        let visible_bottom = y + if page { page_visible_height } else { h };
        let field_y = (visible_bottom - PAGE_FIELD - field_gap).max(y + head);
        let page_field_fits = field_y + PAGE_FIELD <= visible_bottom;
        let (uw, uh) = (ui.ro().w, ui.ro().h);
        // At rest the field goes nearly as low as the tabs of the other pages.
        let field_y = if page && !find && !sheet.focused && !ime_occluding {
            let edge = super::phone_dock::android_dock_edge(uh, visible_bottom, self.android_dock_bottom);
            field_y.max(edge - 16.0 - PAGE_FIELD)
        } else { field_y };
        let header = super::settings::phone_settings_header(x, y, w, PAGE_HEADER_HEIGHT);
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            if page {
                p.rounded(0.0, 0.0, uw, uh, 0.0, palette::page());
            } else {
                p.rounded(0.0, 0.0, uw, uh, 0.0, color::hex(0x000000, 154));
                p.rounded(x, y, w, h, 22.0, palette::surface());
            }
            if !page && !inline && !overlay_ime {
                p.rounded(x + w * 0.5 - 18.0, y + 11.0, 36.0, 4.0, 2.0,
                    color::hex(0xffffff, 67));
            }
        }
        let entry_mark = super::motion::mark(ui);
        let (page_alpha, tab_alpha) = if matches!(&*ui, Canvas::Draw(_)) {
            let now = Instant::now();
            let animate = self.motion.on.get();
            (sheet.entry_alpha(now, animate), sheet.transition_alpha(&sheet.tab_entry, now, animate))
        } else { (1.0, 1.0) };
        if let Some(p) = ui.paint() {
            let title = profile.map_or_else(|| tr("Add content").to_owned(), |profile| {
                trf("Add to {profile}", &[("profile", &profile.name)])
            });
            if page {
                header.paint(p, uw, if find { tr("Find content") } else { &title });
            } else {
                let size = if inline { 18.0 } else { 21.0 };
                let title = truncate_to_fit(p, Face::SemiBold, size, &title, title_w);
                p.text_line(Face::SemiBold, size, TAP, ix, head_y, palette::text(), &title);
                draw_icon_search(p, ux - TAP * 0.5, head_y + TAP * 0.5, 22.0, palette::text(), true);
            }
        }
        hits.push(if page {
            header.back(ButtonId::DetailAdd(AddCommand::PageBack))
        } else {
            HitRect { id: ButtonId::DetailAdd(AddCommand::Close), x: ux - TAP, y: head_y, w: TAP, h: TAP }
        });

        if have_owner {
            let (fx, fy, fw) = if page {
                (ix, field_y, iw)
            } else if inline {
                let start = ix + title_w + GAP;
                (start, head_y, ux - TAP - GAP - start)
            } else {
                (ix, head_y + TAP + GAP, iw)
            };
            let field_h = if page { PAGE_FIELD } else { TAP };
            let submit = (searchable || registry_mods) && (!page || find);
            let field_room = fw - if submit { TAP } else { 0.0 };
            let clear = (!page || find) && !sheet.query.is_empty() && field_room >= TAP * 2.0 + 16.0;
            let entry_w = field_room - if clear { TAP } else { 0.0 };
            if entry_w >= TAP && if page { page_field_fits } else { fy + TAP <= y + h } {
                let label = if page {
                    tr(if find { "Search" } else { "What would you like to add?" })
                } else if sheet.query.is_empty() && !sheet.focused {
                    tr(match sheet.kind {
                        ProfileContent::Packs => "Find packs",
                        ProfileContent::Shaders => "Find shaders",
                        _ => "Find mods",
                    })
                } else { "" };
                if page {
                    draw_page_search_field(ui, hits, (fx, fy, entry_w, field_h), label,
                        if find { &sheet.query } else { "" }, find && sheet.focused, !find);
                } else {
                    draw_input_pill(ui, hits, ButtonId::DetailAdd(AddCommand::Focus),
                        fx, fy, entry_w, field_h, label, &sheet.query, sheet.focused);
                }
                if clear {
                    if let Some(p) = ui.paint() {
                        draw_icon_search(p, fx + field_room - TAP * 0.5, fy + field_h * 0.5, 18.0, palette::body(), true);
                    }
                    hits.push(HitRect { id: ButtonId::DetailAdd(AddCommand::Clear),
                        x: fx + entry_w, y: fy, w: TAP, h: field_h });
                }
                if submit {
                    let sx = fx + field_room;
                    if let Some(p) = ui.paint() {
                        let ready = !sheet.query.trim().is_empty()
                            && !matches!(sheet.search, SearchView::Loading(_));
                        let fill = if ready { palette::accent() } else { palette::pill() };
                        let ink = if ready { color::hex(0x121212, 255) } else { palette::muted() };
                        p.rounded(sx + 3.0, fy + (field_h - TAP) * 0.5 + 3.0, TAP - 6.0, TAP - 6.0, (TAP - 6.0) * 0.5, fill);
                        draw_icon_search(p, sx + TAP * 0.5, fy + field_h * 0.5, 23.0, ink, false);
                    }
                    hits.push(HitRect { id: ButtonId::DetailAdd(AddCommand::Submit),
                        x: sx, y: fy, w: TAP, h: field_h });
                }
            }
            if tabs {
                let legacy_width = iw / add_tabs.len() as f32;
                for (i, (kind, name)) in add_tabs.into_iter().enumerate() {
                    let [dx, dy, tw] = page_tabs.as_ref().map_or(
                        [i as f32 * legacy_width, 0.0, legacy_width],
                        |layout| layout.slots[i],
                    );
                    let tx = ix + dx;
                    let ty = y + head + GAP + dy + if page { 1.8 } else { 0.0 };
                    if let Some(p) = ui.paint() {
                        let active = kind == sheet.kind;
                        let label_room = (tw - page_tabs.as_ref().map_or(GAP, |layout| layout.label_pad * 2.0)).max(1.0);
                        let size = ADD_TAB_FONT;
                        let name = truncate_to_fit(p, Face::SemiBold, size, name, label_room);
                        let text_w = p.measure(Face::SemiBold, size, &name);
                        let label_x = tx + (tw - text_w) * 0.5;
                        if page {
                            p.rounded(tx, ty + (tab_hit_h - PAGE_CHIP_H) * 0.5, tw,
                                PAGE_CHIP_H, PAGE_CHIP_H * 0.5,
                                if active { palette::accent() } else { palette::pill() });
                        }
                        p.text_line(Face::SemiBold, size, tab_hit_h, label_x, ty,
                            if active && page { color::hex(0x121212, 255) } else if active { palette::text() } else { palette::body() }, &name);
                        if active && !page {
                            p.rounded(label_x - 3.0, ty + TAP - 3.0, text_w + 6.0, 3.0, 1.5, palette::accent());
                        }
                    }
                    hits.push(HitRect { id: ButtonId::DetailAdd(AddCommand::Select(kind)),
                        x: tx, y: ty, w: tw, h: tab_hit_h });
                }
            }
        }

        let tab_mark = super::motion::mark(ui);
        let finish_motion = |ui: &mut Canvas<'_, '_>| {
            super::motion::shape(ui, tab_mark, tab_alpha, 0.0, (1.0 - tab_alpha) * 6.0, 1.0, x, y);
            super::motion::shape(ui, entry_mark, page_alpha, 0.0, (1.0 - page_alpha) * 8.0, 1.0, x, y);
        };
        let body_top = y + head + tabs_h + if page && !find { 0.0 } else { GAP };
        let body_bottom = if page { field_y - GAP } else { y + h - GAP };
        if body_bottom < body_top + 24.0 {
            finish_motion(ui);
            return;
        }
        if rows.is_empty() {
            let no_mods = registry_mods
                .then(|| self.backend.search_game_without_mods())
                .flatten()
                .map(|game| trf("No mods for {game} yet.", &[("game", &game)]));
            let status = if registry_mods && sheet.mod_error.is_some() {
                sheet.mod_error.as_deref().unwrap()
            } else if registry_mods && matches!(registry, ModSearch::Searching) {
                tr("Searching the catalogue.")
            } else if registry_mods && matches!(registry, ModSearch::Failed(_)) {
                tr("Catalogue search failed. Tap Search to retry.")
            } else if let Some(text) = &no_mods {
                text
            } else if find && have_owner && sheet.query.trim().is_empty() {
                tr("Find content for this profile")
            } else if page && !find && have_owner && !vanilla_mods {
                tr("Nothing to add here yet")
            } else if !have_owner {
                tr("This profile is no longer open.")
            } else if vanilla_mods {
                tr("Vanilla plays without mods")
            } else {
                match sheet.search {
                    SearchView::Loading(_) => tr("Searching the catalogue…"),
                    SearchView::Waiting if self.add_pack_search.busy() => tr("Previous search is finishing"),
                    SearchView::Waiting => tr("Tap Search to look up this query"),
                    SearchView::Results(_) => tr("No catalogue results"),
                    SearchView::Failed => tr("Catalogue search failed. Tap Search to retry."),
                    SearchView::Offline => tr("Live search is disabled in Offline QA"),
                    SearchView::Preview if !preview_available || sheet.query.trim().is_empty() => {
                        tr("No catalogue preview available")
                    }
                    SearchView::Preview => tr("Tap Search to look up this query"),
                }
            };
            if let Some(p) = ui.paint() {
                let title = truncate_to_fit(p, Face::Medium, 14.0, status, iw);
                if find {
                    let size = p.fit(Face::SemiBold, 22.0, status, iw);
                    let prompt = truncate_to_fit(p, Face::SemiBold, size, status, iw);
                    let tx = x + (w - p.measure(Face::SemiBold, size, &prompt)) * 0.5;
                    let ty = (body_top + (body_bottom - body_top) * 0.42 - 16.0).max(body_top);
                    p.text_line(Face::SemiBold, size, 32.0, tx, ty, palette::text(), &prompt);
                } else {
                    p.text_line(Face::Medium, 14.0, 24.0, ix, body_top, palette::body(), &title);
                }
            }
            finish_motion(ui);
            return;
        }

        let row_heading = sheet.mod_error.is_some() || sheet.pack_error.is_some() || (!registry_mods && (!page || find));
        // On Browse, the rows begin immediately under the chips.
        let list_y = body_top + if row_heading { 24.0 } else { 0.0 };
        let list_h = (body_bottom - list_y).max(0.0);
        if list_h < 14.0 {
            finish_motion(ui);
            return;
        }
        let row_h = if page { 64.75 } else { ROW };
        let max_scroll = (rows.len() as f32 * row_h - list_h).max(0.0);
        sheet.results.set(Some((ix, list_y, iw, list_h)));
        sheet.max_scroll.set(max_scroll);
        let offset = sheet.scroll.clamp(0.0, max_scroll);
        let pack_control_w = if iw >= 196.0 { 78.0 } else { 0.0 };
        let pack_statuses: Vec<_> = pack_hits.iter().map(|hit|
            self.phone_pack_status(pack_owner, sheet.kind, &hit.id)).collect();
        let first_hit = hits.len();
        let start = if let Some(p) = ui.paint() {
            if row_heading {
                let (label, ink) = if let Some(error) = sheet.mod_error.as_deref().or(sheet.pack_error) {
                    (error, palette::body())
                } else if matches!(sheet.search, SearchView::Results(_)) {
                    (tr("Search results"), palette::body())
                } else {
                    (tr("Catalogue preview"), palette::body())
                };
                let label = truncate_to_fit(p, Face::SemiBold, 12.0, label, iw);
                p.text_line(Face::SemiBold, 12.0, 22.0, ix, body_top, ink, &label);
            }
            let start = p.batch.vertices.len();
            for (i, (title, meta)) in rows.iter().enumerate() {
                let ry = list_y + i as f32 * row_h - offset;
                if ry + row_h <= list_y || ry >= body_bottom {
                    continue;
                }
                let art = if page { 48.0 } else { 38.0 };
                let art_y = ry + (row_h - art) * 0.5;
                let thumb = if let Some(kind) = search_project(sheet.kind) {
                    pack_hits.get(i).map(|hit| self.discovery_art.hit_art(kind, hit))
                } else {
                    registry_rows.get(i).map(|(_, item)| self.registry_art(&item.id))
                }.unwrap_or(super::pack_catalog::Thumb::Missing);
                let radius = if page { crate::ui_theme::standard_cover_radius(art) }
                    else { crate::ui_theme::discover_art_radius(art) };
                super::pack_catalog::draw_catalogue_tile(p, (ix, art_y, art), title,
                    thumb, !page, radius, if page { radius } else { art * 0.15 });
                let tx = ix + art + 12.0;
                let text_lane = iw - art - 12.0;
                // Packs, shaders and mods share one plus, and one tick once they are in.
                let added = match (registry_rows.get(i), pack_statuses.get(i)) {
                    (Some((_, item)), _) => Some(installed.iter().any(|m| m.info.id == item.id)),
                    (_, Some(PackStatus::Install)) => Some(false),
                    (_, Some(PackStatus::Installed)) => Some(true),
                    _ => None,
                };
                let pack_status = pack_statuses.get(i).filter(|_| added.is_none()).map(|status| {
                    let label = tr(match status {
                        PackStatus::Install => "Install", PackStatus::Installing => "Installing...",
                        PackStatus::Installed => "Installed", PackStatus::Retry => "Retry",
                        PackStatus::Busy => "Busy", PackStatus::Unavailable => "Unavailable",
                    });
                    let actionable = matches!(status, PackStatus::Install | PackStatus::Retry);
                    let width = if android_surface && !actionable {
                        pack_passive_status_width(text_lane,
                            p.measure(Face::SemiBold, PACK_STATUS_SIZE, label), pack_control_w)
                    } else {
                        pack_control_w
                    };
                    (label, actionable, width)
                });
                let trailing = if added.is_some() { 48.0 }
                    else { pack_status.map_or(0.0, |(_, _, width)| width) };
                let room = text_lane - trailing;
                let title_size = if page { 16.0 } else { 15.0 };
                let meta_size = if page { 13.0 } else { 12.0 };
                let title = truncate_to_fit(p, Face::Regular, title_size, title, room);
                let meta = truncate_to_fit(p, Face::Regular, meta_size, meta, room);
                p.text_line(Face::Regular, title_size, 24.0, tx, ry + if page { 10.7 } else { 8.0 }, palette::text(), &title);
                p.text_line(Face::Regular, meta_size, 18.0, tx, ry + if page { 37.2 } else { 33.0 },
                    if page { palette::muted() } else { palette::body() }, &meta);
                if let Some((label, actionable, width)) = pack_status && width > 0.0 {
                    let cx = ix + iw - width;
                    let cy = ry + (row_h - TAP) * 0.5;
                    let ink = if actionable { palette::text() } else { palette::muted() };
                    if actionable { p.rounded(cx, cy + 6.0, width, 32.0, 16.0, palette::pill()); }
                    let label_room = width - PACK_STATUS_PADDING;
                    let size = if android_surface && !actionable && label_room > 12.0 {
                        p.fit(Face::SemiBold, PACK_STATUS_SIZE, label, label_room)
                            .clamp(PACK_STATUS_MIN_SIZE, PACK_STATUS_SIZE)
                    } else {
                        PACK_STATUS_SIZE
                    };
                    let text = truncate_to_fit(p, Face::SemiBold, size, label, label_room);
                    let tx = cx + (width - p.measure(Face::SemiBold, size, &text)) * 0.5;
                    p.text_line(Face::SemiBold, size, TAP, tx, cy, ink, &text);
                }
                if let Some(added) = added {
                    let ink = if added { color::hex(0x1ed760, 255) } else { palette::body() };
                    let path: &[&str] = if added {
                        &["M5 12 L10 17 L20 7"]
                    } else {
                        &["M22 12 A10 10 0 1 1 2 12 A10 10 0 1 1 22 12 M12 7 V17 M7 12 H17"]
                    };
                    let glyph = if added { Icon::Check } else { Icon::AddRing };
                    let (cx, size) = if page { (ix + iw - 12.5, 26.0) } else { (ix + iw - 22.0, 24.0) };
                    if !contour::draw(p, glyph, cx, ry + row_h * 0.5, size, ink) {
                        super::widgets::tabler(p, cx, ry + row_h * 0.5, size, path, ink);
                    }
                }
            }
            Some(start)
        } else { None };
        for (i, (index, item)) in registry_rows.into_iter().take(rows.len()).enumerate() {
            let ry = list_y + i as f32 * row_h - offset;
            if ry + row_h <= list_y || ry >= body_bottom || installed.iter().any(|m| m.info.id == item.id) {
                continue;
            }
            hits.push(HitRect { id: ButtonId::DetailAdd(AddCommand::AddMod(index)),
                x: ix + iw - TAP, y: ry + (row_h - TAP) * 0.5, w: TAP, h: TAP });
        }
        if pack_control_w > 0.0 {
            for (i, status) in pack_statuses.into_iter().enumerate() {
                let ry = list_y + i as f32 * row_h - offset;
                if ry + row_h <= list_y || ry >= body_bottom || !matches!(status, PackStatus::Install | PackStatus::Retry) {
                    continue;
                }
                if let Some(ticket) = sheet.pack_rows.borrow().ticket(sheet.session, i) {
                    let w = if matches!(status, PackStatus::Install) { TAP } else { pack_control_w };
                    hits.push(HitRect { id: ButtonId::DetailAdd(AddCommand::InstallPack(ticket)),
                        x: ix + iw - w, y: ry + (row_h - TAP) * 0.5, w, h: TAP });
                }
            }
        }
        clip_list(ui, hits, start, first_hit, ix, list_y, iw, list_h);
        finish_motion(ui);
    }
}


#[cfg(test)]
mod entry_tests {
    use super::*;

    #[test]
    fn add_page_entry_starts_on_paint_and_finishes_without_rearming() {
        let t0 = Instant::now();
        let mut page = AddSheet::new(1, "test".into(), ProfileContent::Packs, AddOrigin::Album);
        assert!(!page.entry_animating(t0, true));
        page.portrait_page.set(true);
        assert!(page.entry_animating(t0, true));
        assert_eq!(page.entry_alpha(t0, true), 0.30);
        assert!((page.entry_alpha(t0 + Duration::from_millis(95), true) - 0.65).abs() < 0.001);
        assert!(!page.entry_animating(t0 + PAGE_ENTRY, true));
        assert_eq!(page.entry_alpha(t0 + PAGE_ENTRY, true), 1.0);
        page.find = true;
        assert_eq!(page.entry_alpha(t0 + PAGE_ENTRY, true), 1.0);
        page.find = false;
        assert_eq!(page.entry_alpha(t0 + PAGE_ENTRY, true), 1.0);
    }

    #[test]
    fn category_transition_is_independent_and_ignores_reduced_motion() {
        let t0 = Instant::now();
        let page = AddSheet::new(1, "test".into(), ProfileContent::Packs, AddOrigin::Album);
        page.portrait_page.set(true);
        assert_eq!(page.entry_alpha(t0, false), 1.0);

        page.tab_entry.set(PageEntry::Pending);
        assert!(page.entry_animating(t0, true));
        assert_eq!(page.entry_alpha(t0, true), 1.0);
        assert_eq!(page.transition_alpha(&page.tab_entry, t0, true), 0.30);
        assert!(page.transition_alpha(&page.tab_entry, t0 + Duration::from_millis(95), true) > 0.30);
        assert_eq!(page.transition_alpha(&page.tab_entry, t0 + PAGE_ENTRY, true), 1.0);

        page.tab_entry.set(PageEntry::Pending);
        assert!(!page.entry_animating(t0, false));
        assert_eq!(page.transition_alpha(&page.tab_entry, t0, false), 1.0);
        assert_eq!(page.transition_alpha(&page.tab_entry, t0, true), 1.0);
    }
}
