//! Desktop library, profile header and wardrobe. All sizes are display-independent.
use super::contour_icons::{self as contour, Icon};
use super::desktop_input::{Bar, PROFILES};
use super::desktop_menu::{Command, LibraryOrder, Menu};
use super::phone_mod_actions::Command as ModAction;
use super::shell::{CORNER, Desktop, GAP, HEADER, RAIL, STRIP, bar_height};
use super::widgets::{
    Canvas, HitRect, Tone, account_short, clip_list, draw_button,
    draw_icon_chevron_x, draw_icon_search, draw_icon_settings, draw_icon_skins, draw_north_star_badge, draw_skin_3d,
    palette, tabler, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{Account, ImportKind, Profile, ProfileState, Setup, i18n::{tr, trf}};
use crate::ui_theme::{self, Face, Ui, color};

/// The round buttons and the search field in the top bar.
const TOP_BUTTON: f32 = 48.0;
/// A profile's row in the left panel.
const ROW: f32 = 64.0;
// 38dp resting rail + 18dp of reveal: a glimpse, not a second mini-editor.
const PEEK: f32 = 18.0;

/// A read-only preview when no account texture is available. Start with the
/// renderer's own silhouette. The visor and chest light distinguish front from
/// back when dragging. These texels are never a slot, a picked PNG or an upload.
pub(super) fn preview_mannequin() -> &'static [u8; 64 * 64 * 4] {
    static MODEL: std::sync::OnceLock<[u8; 64 * 64 * 4]> = std::sync::OnceLock::new();
    MODEL.get_or_init(|| {
        let mut pixels = *super::widgets::blank_skin();
        for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let (u, v) = (i % 64, i / 64);
            let leg = ((16..32).contains(&v) && u < 16) || (v >= 48 && u < 32);
            let sleeve = ((16..32).contains(&v) && u >= 40) || (v >= 48 && u >= 32);
            let row = v % 16;
            let rgb = match (u, v) {
                (10 | 13, 11..=12) => [220, 219, 255],
                (9..=14, 10..=13) => [35, 36, 53],
                (_, 0..=7) => [183, 181, 206],
                (_, 8..=15) => [147, 145, 178],
                (23..=24, 21..=25) | (21..=26, 23) => [223, 217, 255],
                _ if leg && row == 15 => [173, 171, 196],
                _ if leg && row >= 13 => [57, 58, 77],
                _ if leg => [82, 83, 109],
                _ if sleeve && row >= 14 => [163, 160, 189],
                _ if sleeve && row == 10 => [190, 175, 250],
                _ if row == 15 => [70, 69, 96],
                _ => [121, 107, 189],
            };
            pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        pixels
    })
}

pub fn density(width: u32, height: u32, display: f32) -> f32 {
    display
        .min(width as f32 / super::shell::SMALLEST.0)
        .min(height as f32 / super::shell::SMALLEST.1)
        .max(1.0)
}

pub(super) fn direct_navigation(desktop: bool, from: super::Route, to: super::Route) -> bool {
    use super::Route::{Home, Mods};
    desktop && matches!((from, to), (Home, Mods) | (Mods, Home))
}

pub(super) fn peek_extra(page_width: f32) -> f32 {
    (page_width - 336.0).clamp(0.0, PEEK)
}

// The crop uses the actual width available when opened, including a narrow
// window's width clamp. Where opening is impossible, keep the minimum pane.
fn wardrobe_ghost_layout(layout: Desktop, opened: Desktop, leading_x: f32) -> Desktop {
    let mut ghost = layout;
    ghost.left += leading_x - layout.right_x();
    ghost.right = opened.right.max(super::shell::PANEL.0);
    ghost
}

/// How much larger a phone's launcher draws for the font size set on the phone, as far as its
/// pages still fit: they are laid out for a short side of 360 dp and up.
pub fn text_scale(font: f32, short_side: f32) -> f32 {
    font.min(short_side / 360.0).max(1.0)
}

#[derive(Default)]
pub(super) struct LibraryView {
    // Library header, wardrobe header, session Play and collapsed wardrobe peek.
    pub reveal: [std::cell::Cell<Option<(bool, f32, std::time::Instant)>>; 4],
    pub collapsed: bool,
    /// A click-driven width transition starts at the last actually drawn geometry.
    pub width_slide: std::cell::Cell<Option<(Desktop, std::time::Instant)>>,
    pub maximized: bool,
    pub maximized_list: bool,
    pub studio_return: Option<(f32, bool, Option<super::ProfileContent>, String)>,
    // A slot anchor, not an ordinal: resizing still shows that skin's group.
    pub studio_skin_anchor: usize,
    pub studio_skin_rows: std::cell::Cell<usize>,
    pub preparation_scroll: std::cell::Cell<f32>,
    pub preparation_limit: std::cell::Cell<f32>,
    pub preparation_started: std::cell::Cell<Option<std::time::Instant>>,
    pub hidden: bool,
    pub widths: [Option<f32>; 2],
    pub layout: std::cell::Cell<Option<Desktop>>,
    /// The panel edge being dragged, and where the pointer is (dp).
    pub drag: Option<(usize, f32)>,
    /// The scroll bars drawn last, and the one being dragged.
    pub bars: [std::cell::Cell<Option<Bar>>; 3],
    pub thumb: Option<usize>,
    /// Add content, in the right panel.
    pub add: Option<super::phone_add::AddSheet>,
    /// The control the keyboard is on, and its number among those with the same id.
    pub focus: Option<(ButtonId, usize)>,
    /// The next click comes from the keyboard.
    pub keyed: bool,
    /// Where the search field was drawn last (dp): its left edge and width.
    pub search_at: std::cell::Cell<(f32, f32)>,
    /// Steps larger or smaller than Windows' own size.
    pub zoom: i8,
    /// This version's announcement has been read or closed.
    pub news_read: bool,
    pub menu_bounds: std::cell::Cell<Option<(f32, f32, f32, f32)>>,
    pub menu_anchor: (f32, f32),
    pub filter: usize,
    pub order: LibraryOrder,
    pub recent: Vec<String>,
    pub search_open: bool,
    pub search_focused: bool,
    pub query: String,
    pub menu: Option<Menu>,
    /// The profile dialog, put aside while its cover is chosen.
    pub form: Option<Menu>,
    pub profile_overview: bool,
    pub model_focused: bool,
    /// How far the profile panel's rows are scrolled (dp), and where they are and how far they go.
    pub scroll: std::cell::Cell<f32>,
    pub bounds: std::cell::Cell<Option<(f32, f32, f32, f32, f32)>>,
}

impl LibraryView {
    /// The profile's place among the recently played ones; those never played come last.
    pub(super) fn recent_rank(&self, id: &str) -> usize {
        self.recent.iter().position(|recent| recent == id).unwrap_or(usize::MAX)
    }
}

/// Where and how big the phone's library list is (see [`MobileLauncher::draw_library_list`]).
#[derive(Clone, Copy)]
pub(super) struct LibraryList {
    pub x: f32,
    pub w: f32,
    /// The first line: the filter pills, or the first row when `filters` is off.
    pub top: f32,
    /// The rows stop here.
    pub bottom: f32,
    /// A narrow rail: covers only.
    pub compact: bool,
    pub filters: bool,
    pub row_h: f32,
}

pub(super) fn icon(p: &mut Ui, id: ButtonId, cx: f32, cy: f32, size: f32, ink: u32) {
    if p.fine.get() {
        return super::fine::button(p, id, cx, cy, size, ink);
    }
    let paths: &[&str] = match id {
        ButtonId::Desktop(Command::ExpandWardrobe) => &["M4 20 L10 14 M4 14 V20 H10 M20 4 L14 10 M14 4 H20 V10"],
        ButtonId::Desktop(Command::StepProfile(false)) => &["M7 5 V19 M19 5 L9 12 L19 19 Z"],
        ButtonId::Desktop(Command::StepProfile(true)) => &["M17 5 V19 M5 5 L15 12 L5 19 Z"],
        // Match the Android Skins rail's opposing-arrows Switch glyph.
        ButtonId::Desktop(Command::SwitchSkinProfiles) => &["M4 8 H20 M16 4 L20 8 L16 12 M20 16 H4 M8 12 L4 16 L8 20"],
        ButtonId::Desktop(Command::Dismiss) => &["M6 6 L18 18 M18 6 L6 18"],
        ButtonId::Desktop(Command::Profile) => &["M8 8 A4 4 0 1 0 16 8 A4 4 0 1 0 8 8 M4 21 V19 C4 16 7 14 12 14 C17 14 20 16 20 19 V21"],
        ButtonId::OpenAccountSwitcher => &["M5 8 A3 3 0 1 0 11 8 A3 3 0 1 0 5 8 M2 20 V18 C2 15 4 14 8 14 C12 14 14 15 14 18 V20 M14 5 C18 6 18 10 14 11 M17 14 C20 15 22 16 22 20"],
        ButtonId::OpenHealthModal => &["M2 12 H7 L10 4 L14 20 L17 12 H22"],
        ButtonId::Desktop(Command::SignOut) | ButtonId::RemoveAccount(_) => &["M10 4 H4 V20 H10 M10 12 H21 M17 8 L21 12 L17 16"],
        ButtonId::Desktop(Command::Discord) => &["M4 5 H20 V17 H10 L5 21 V17 H4 Z M8 11 H9 M15 11 H16"],
        ButtonId::Desktop(Command::NewProfile) => &["M5 12 H19 M12 5 V19"],
        ButtonId::PhoneModAction(ModAction::SetEnabled(true)) => &["M8 12 L11 15 L16 10 M12 3 A9 9 0 1 0 12 21 A9 9 0 1 0 12 3"],
        ButtonId::PhoneModAction(ModAction::SetEnabled(false)) => &["M8 12 H16 M12 3 A9 9 0 1 0 12 21 A9 9 0 1 0 12 3"],
        ButtonId::PhoneModAction(ModAction::Details) => &["M12 11 V16 M12 8 H12.01 M12 3 A9 9 0 1 0 12 21 A9 9 0 1 0 12 3"],
        ButtonId::Desktop(Command::EditProfile) => return super::widgets::draw_icon_pencil(p, cx, cy, size, ink),
        ButtonId::Desktop(Command::ShareProfile) => return super::phone_detail::draw_share(p, cx, cy, size, ink),
        ButtonId::DeleteTabProfile | ButtonId::AskRemoveInstalledPack | ButtonId::PhoneModAction(ModAction::AskRemove) => &["M4 7 H20 M9 7 V4 H15 V7 M6 7 L7 20 H17 L18 7 M10 10 V17 M14 10 V17"],
        ButtonId::ToggleProfileSearch => return draw_icon_search(p, cx, cy, size, ink, false),
        ButtonId::CycleSkin(false) => &["M15 5 L8 12 L15 19"],
        ButtonId::CycleSkin(true) => &["M9 5 L16 12 L9 19"],
        ButtonId::CloseWardrobe | ButtonId::CancelAddAccount => &["M6 6 L18 18 M18 6 L6 18"],
        ButtonId::ToggleLibrary => &["M3 4 H21 V20 H3 Z M9 4 V20 M16 9 L13 12 L16 15"],
        ButtonId::ToggleWardrobe => &["M3 4 H21 V20 H3 Z M15 4 V20 M8 9 L11 12 L8 15"],
        ButtonId::CancelOffline | ButtonId::CancelEly | ButtonId::CancelSignIn | ButtonId::SettingsBack | ButtonId::DesktopHistory(false) => &["M15 5 L8 12 L15 19"],
        ButtonId::Desktop(Command::CloseStudio) | ButtonId::CloseInstallModal =>
            &["M4 20 L10 14 M5 14 H10 V19 M20 4 L14 10 M14 5 V10 H19"],
        ButtonId::DesktopHistory(true) => &["M9 5 L16 12 L9 19"],
        ButtonId::GoHome => return super::widgets::draw_icon_home(p, cx, cy, size, ink),
        ButtonId::OpenLog => &["M3 4 H21 V20 H3 Z", "M6 9 L9 12 L6 15 M12 15 H17"],
        ButtonId::OpenMods => &["M4 4 V20 M10 4 V20 M15 4 L21 20"],
        ButtonId::LibrarySort | ButtonId::SortContents => {
            &["M3 5 H14 M3 10 H11 M3 15 H8 M17 5 V20 M13 16 L17 20 L21 16"]
        }
        ButtonId::PinProfile(_) => {
            &["M14 3 L21 10 L17 11 L14 16 L13 19 L5 11 L8 10 L13 7 Z M9 15 L3 21"]
        }
        ButtonId::OpenNewProfile | ButtonId::Discover(_) | ButtonId::OpenInstalledImport => &["M5 12 H19 M12 5 V19"],
        ButtonId::Desktop(Command::News) | ButtonId::OpenUpdates => &["M5 10 A7 7 0 0 1 19 10 V14 L21 17 H3 L5 14 Z M10 21 H14"],
        ButtonId::ImportFile(ImportKind::Mod) => &["M12 3 L20 7.5 V16.5 L12 21 L4 16.5 V7.5 Z M4 7.5 L12 12 L20 7.5 M12 12 V21"],
        ButtonId::ImportFile(ImportKind::ResourcePack) => &["M4 4 H20 V20 H4 Z M4 15 L9 10 L19 20 M14 15 L16.5 12.5 L20 16 M15 8 H15.01"],
        ButtonId::ImportFile(ImportKind::ShaderPack) => &["M12 8 A4 4 0 1 0 12 16 A4 4 0 1 0 12 8 M12 2 V4 M12 20 V22 M2 12 H4 M20 12 H22 M5 5 L6.4 6.4 M17.6 17.6 L19 19 M19 5 L17.6 6.4 M6.4 17.6 L5 19"],
        ButtonId::Desktop(Command::Website) | ButtonId::ImportFile(ImportKind::World) => &["M12 2 A10 10 0 1 0 12 22 A10 10 0 1 0 12 2 M2 12 H22 M12 2 C6 8 6 16 12 22 C18 16 18 8 12 2"],
        ButtonId::OpenSourceCode | ButtonId::ReleaseNotes => &["M14 4 H20 V10 M20 4 L10 14 M10 5 H4 V20 H19 V14"],
        ButtonId::OpenSettings => return draw_icon_settings(p, cx, cy, size, ink),
        ButtonId::OpenSkins => return draw_icon_skins(p, cx, cy, size, ink),
        ButtonId::SearchLibrary | ButtonId::SearchInstalled | ButtonId::OpenPhoneInstalledFromToolbar => return draw_icon_search(p, cx, cy, size, ink, false),
        _ => {
            for dx in [-0.36, 0.0, 0.36] {
                p.rounded(cx + dx * size - 1.5, cy - 1.5, 3.0, 3.0, 1.5, ink);
            }
            return;
        }
    };
    tabler(p, cx, cy, size, paths, ink);
}

/// A header button the mock draws as a 38 dp pale circle inside its target (`d`, 44 dp).
pub(super) fn circle_tool(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    d: f32,
) {
    let hit = HitRect {
        id,
        x,
        y,
        w: d,
        h: d,
    };
    if let Some(p) = ui.paint() {
        let c = (d - 6.0).min(38.0);
        let fill = if hit.contains(p.cursor) { 28 } else { 16 };
        p.rounded(x + (d - c) * 0.5, y + (d - c) * 0.5, c, c, c * 0.5, color::hex(0xffffff, fill));
        icon(p, id, x + d * 0.5, y + d * 0.5, 18.0, color::hex(0xe4e4e7, 255));
    }
    hits.push(hit);
}

/// The phone's round back button: a `#00000055` disc with a white chevron, `d` wide (44 dp).
/// `id` is what a tap does; the chevron is always the back one.
pub(super) fn back_circle(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    d: f32,
) {
    if let Some(p) = ui.paint() {
        p.rounded(x, y, d, d, d * 0.5, color::hex(0x000000, 85));
        icon(p, ButtonId::SettingsBack, x + d * 0.5, y + d * 0.5, 20.0, color::hex(0xffffff, 255));
    }
    hits.push(HitRect { id, x, y, w: d, h: d });
}

pub(super) fn tool(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    d: f32,
) {
    let hit = HitRect {
        id,
        x,
        y,
        w: d,
        h: d,
    };
    if let Some(p) = ui.paint() {
        if matches!(id, ButtonId::CancelAddAccount | ButtonId::CancelOffline | ButtonId::CancelEly | ButtonId::CancelSignIn | ButtonId::OpenSettings) {
            p.rounded(x, y, d, d, d * 0.5, color::hex(0x121212, 184));
        }
        let bare_phone_overflow = cfg!(target_os = "android") && id == ButtonId::ProfileOptions;
        if !bare_phone_overflow && (hit.contains(p.cursor) || id == ButtonId::OpenNewProfile) {
            p.rounded(x, y, d, d, d * 0.5, palette::surface_hover());
        }
        // OpenPhoneInstalledFromToolbar is only used by the Android portrait Detail toolbar.
        let size = match id {
            ButtonId::OpenPhoneInstalledFromToolbar => 26.0,
            ButtonId::Desktop(Command::SwitchSkinProfiles) => 23.0,
            _ if !p.fine.get() => 18.0,
            ButtonId::DesktopHistory(_) | ButtonId::Desktop(Command::ProfileOptions) => 24.0,
            _ => 16.0,
        };
        let ink = if p.fine.get() && !hit.contains(p.cursor) { palette::value() } else { palette::body() };
        icon(p, id, x + d * 0.5, y + d * 0.5, size, ink);
    }
    hits.push(hit);
}

/// The text of a field and, `Some` while it has the focus (true: something is typed), its caret.
/// A long text shows its end, where the caret is.
#[allow(clippy::too_many_arguments)]
pub(super) fn field_text(p: &mut Ui, x: f32, y: f32, w: f32, h: f32, size: f32, text: &str, ink: u32, focus: Option<bool>) {
    let mut shown = text;
    if focus == Some(true) {
        while !shown.is_empty() && p.measure(Face::Regular, size, shown) > w {
            shown = &shown[shown.chars().next().unwrap().len_utf8()..];
        }
    }
    let shown = truncate_to_fit(p, Face::Regular, size, shown, w);
    p.text_line(Face::Regular, size, h, x, y, ink, &shown);
    if let Some(typed) = focus {
        let caret = if typed { p.measure(Face::Regular, size, &shown) + 1.0 } else { 0.0 };
        p.rounded(x + caret, y + (h - size - 4.0) * 0.5, 1.0, size + 4.0, 0.0, palette::text());
    }
}

/// What a cover shows under the mouse where it can be changed.
pub(super) fn choose_cover(p: &mut Ui, x: f32, y: f32, size: f32) {
    p.rounded(x, y, size, size, ui_theme::standard_cover_radius(size).min(ui_theme::PC_COVER_RADIUS), color::hex(0x000000, 160));
    let (cx, cy) = (x + size * 0.5, y + size * 0.5);
    super::widgets::draw_icon_pencil(p, cx, cy - 12.0, if size < 120.0 { 24.0 } else { 48.0 }, palette::text());
    let label = truncate_to_fit(p, Face::Medium, 14.0, tr("Choose cover"), size - 16.0);
    let tw = p.measure(Face::Medium, 14.0, &label);
    p.text_line(Face::Medium, 14.0, 20.0, cx - tw * 0.5, cy + size * 0.1 + 6.0, palette::text(), &label);
}

/// Filter chips in one row, the chosen ones white. They share the room where it is short.
pub(super) fn chips(ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, mut x: f32, y: f32, w: f32, items: &[(ButtonId, &str, bool)]) {
    const H: f32 = 32.0;
    let wide: Vec<f32> = items.iter().map(|(_, label, _)| ui.ro().measure(Face::Medium, 14.0, label) + 26.0).collect();
    let fit = ((w - 8.0 * (items.len() - 1) as f32) / wide.iter().sum::<f32>()).min(1.0);
    for (&(id, label, active), width) in items.iter().zip(wide) {
        let chip = HitRect { id, x, y, w: (width * fit).floor(), h: H };
        if let Some(p) = ui.paint() {
            let bg = if active { 255 } else if chip.contains(p.cursor) { 51 } else { 26 };
            p.rounded(x, y, chip.w, H, H * 0.5, color::hex(0xffffff, bg));
            let label = truncate_to_fit(p, Face::Medium, 14.0, label, chip.w - 10.0);
            let tw = p.measure(Face::Medium, 14.0, &label);
            let ink = if active { color::hex(0x121212, 255) } else { palette::text() };
            p.text_line(Face::Medium, 14.0, H, x + (chip.w - tw) * 0.5, y, ink, &label);
        }
        x += chip.w + 8.0;
        hits.push(chip);
    }
}

// The Now Preparing page is artwork-led. A viewport-relative square cover and one
// shared content column keep the layout stable across different window sizes.
const PREP_INSET: f32 = 48.0; // open art surface; leave room for the restore icon
const PREP_GAP: f32 = 34.0;
const PREP_ROW: f32 = 72.0;
const PREP_MOD_ROW: f32 = 64.0;

#[derive(Debug)]
struct PreparationLayout {
    art: f32,
    width: f32,
    steps_w: f32,
    mods_w: f32,
    steps_h: f32,
    mods_h: f32,
    cards_at: f32,
    content: f32,
    split: bool,
}

fn preparation_layout(w: f32, h: f32, mod_count: usize, failed: bool) -> PreparationLayout {
    let art = (h - 158.0).clamp(160.0, 590.0).min(w);
    let width = w.min(1024.0);
    let split = width >= 800.0;
    let steps_w = if split { (width - 16.0) * 0.56 } else { width };
    let mods_w = if split { width - 16.0 - steps_w } else { width };
    let steps_h = 56.0 + 4.0 * PREP_ROW + 16.0;
    let mods_h = 68.0 + PREP_MOD_ROW * mod_count.max(1) as f32;
    let (steps_h, mods_h) = if split {
        let tall = steps_h.max(mods_h);
        (tall, tall)
    } else { (steps_h, mods_h) };
    let cards_at = PREP_INSET + art + PREP_GAP + if failed { 32.0 } else { 0.0 };
    let cards_h = if split { steps_h } else { steps_h + 16.0 + mods_h };
    // On tall windows the final reading area can scroll above the footer, leaving
    // a little of the artwork visible. Nothing separates artwork and cards apart
    // from PREP_GAP; longer or stacked details use their actual content height.
    let content = cards_at + (cards_h + 24.0).max(if split { h - 136.0 } else { 0.0 });
    PreparationLayout { art, width, steps_w, mods_w, steps_h, mods_h, cards_at, content, split }
}

impl MobileLauncher {
    pub(super) fn draw_desktop_preparation(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, page: &super::Page<'_>) {
        use crate::launcher_backend::Stage;
        use super::phone_first_download::{stage_label, step_row};
        let (x, y, w, h) = (page.x, page.y, page.w, page.h);
        let selected = self.play_when_ready.as_ref().map(|(id, _)| id.clone())
            .unwrap_or_else(|| self.backend.selected_profile());
        let mods = self.backend.mods(&selected);
        let failed = matches!(page.setup, Setup::Failed { .. });
        let g = preparation_layout(w, h, mods.len(), failed);
        let limit = (g.content - h).max(0.0);
        self.library.preparation_limit.set(limit);
        let scroll = self.library.preparation_scroll.get().clamp(0.0, limit);
        let top = y - scroll;
        let stage = match page.setup {
            Setup::Running(p) => p.stage,
            Setup::Failed { stage, .. } => *stage,
            _ => Stage::Check,
        };
        let left = x - super::shell::INSET;
        let page_w = w + 2.0 * super::shell::INSET;
        let over = ui.ro().cursor.0 >= left && ui.ro().cursor.0 < left + page_w
            && ui.ro().cursor.1 >= y && ui.ro().cursor.1 < y + h;
        // The surface is seamless, including the small fixed space at the top.
        // No black header, duplicated status/title, or second Back button.
        if let Some(p) = ui.paint() {
            fade(p, left, y, page_w, h, CORNER,
                palette::mix(self.cover_tint(&selected), palette::page(), 0.38), palette::page(), false);
        }
        let first = (super::motion::mark(ui), hits.len());
        if let Some(p) = ui.paint() {
            self.draw_cover(p, &selected, x + (w - g.art) * 0.5, top + PREP_INSET, g.art);
            let by = top + g.cards_at;
            let bx = x + (w - g.width) * 0.5;
            let (mx, my) = if g.split { (bx + g.steps_w + 16.0, by) } else { (bx, by + g.steps_h + 16.0) };
            let card_ink = color::hex(0xffffff, 16);
            p.rounded(bx, by, g.steps_w, g.steps_h, 12.0, card_ink);
            p.border(bx, by, g.steps_w, g.steps_h, 12.0, color::hex(0xffffff, 18));
            p.text_line(Face::SemiBold, 22.0, 52.0, bx + 20.0, by + 4.0, palette::text(), tr("Preparing"));
            let stage_note = format!("{} / 4", super::widgets::stage_index(stage) + 1);
            let label_w = p.measure(Face::Regular, 13.0, &stage_note);
            p.text_line(Face::Regular, 13.0, 52.0, bx + g.steps_w - label_w - 20.0, by + 4.0, palette::muted(), &stage_note);
            for (i, s) in [Stage::Check, Stage::Download, Stage::Verify, Stage::Prepare].into_iter().enumerate() {
                let row = by + 56.0 + PREP_ROW * i as f32;
                if i > 0 {
                    p.rounded(bx + 20.0, row, g.steps_w - 40.0, 1.0, 0.0, color::hex(0xffffff, 15));
                }
                if let Setup::Running(progress) = page.setup {
                    if row < y + h && row + PREP_ROW > y {
                        step_row(p, i, progress, bx + 20.0, row + 5.0, g.steps_w - 40.0);
                        if s == stage && progress.total > 0 {
                            let px = bx + 58.0;
                            let pw = g.steps_w - 78.0;
                            p.rounded(px, row + 58.0, pw, 4.0, 2.0, color::hex(0xffffff, 49));
                            let fraction = super::widgets::stage_fraction(progress);
                            if fraction > 0.0 {
                                p.rounded(px, row + 58.0, pw * fraction, 4.0, 2.0, palette::text());
                            }
                        }
                    }
                } else {
                    let ink = if s == stage { palette::text() } else { palette::muted() };
                    p.text_line(Face::Medium, 15.0, PREP_ROW, bx + 20.0, row, ink, stage_label(s));
                }
            }
            p.rounded(mx, my, g.mods_w, g.mods_h, 12.0, card_ink);
            p.border(mx, my, g.mods_w, g.mods_h, 12.0, color::hex(0xffffff, 18));
            p.text_line(Face::SemiBold, 22.0, 52.0, mx + 20.0, my + 4.0, palette::text(), tr("Installed"));
            if mods.is_empty() {
                p.text_line(Face::Regular, 15.0, 48.0, mx + 20.0, my + 56.0, palette::muted(), tr("No mods installed"));
            }
            for (i, m) in mods.iter().enumerate() {
                let ry = my + 56.0 + i as f32 * PREP_MOD_ROW;
                if ry < y + h && ry + PREP_MOD_ROW > y {
                    if i > 0 {
                        p.rounded(mx + 20.0, ry, g.mods_w - 40.0, 1.0, 0.0, color::hex(0xffffff, 15));
                    }
                    let title = truncate_to_fit(p, Face::Medium, 15.0, &m.info.name, g.mods_w - 40.0);
                    p.text_line(Face::Medium, 15.0, 26.0, mx + 20.0, ry + 6.0, palette::text(), &title);
                    let version = truncate_to_fit(p, Face::Regular, 13.0, &m.info.version, g.mods_w - 40.0);
                    p.text_line(Face::Regular, 13.0, 18.0, mx + 20.0, ry + 32.0, palette::muted(), &version);
                }
            }
            if let Setup::Failed { error, .. } = page.setup {
                let error = truncate_to_fit(p, Face::Regular, 14.0, error, g.width - 32.0);
                p.text_line(Face::Regular, 14.0, 32.0, bx + 16.0, top + PREP_INSET + g.art + 16.0, page.col_danger, &error);
            }
        }
        clip_list(ui, hits, Some(first.0), first.1, left, y + PREP_INSET, page_w, (h - PREP_INSET).max(0.0));
        self.scroll_bar(ui, hits, super::desktop_input::PAGE, over, Bar {
            right: left + page_w, top: y + PREP_INSET, viewport: h - PREP_INSET,
            content: g.content - PREP_INSET, scroll,
        });
        // Icon-only restore closes the page without cancelling the transfer.
        tool(ui, hits, ButtonId::CloseInstallModal, x + w - 36.0, y + 12.0, 36.0);
    }

    // Resume from the current position if the pointer crosses the panel edge mid-slide.
    fn control_reveal(&self, side: usize, hovered: bool) -> f32 {
        let state = &self.library.reveal[side];
        let Some((previous, from, since)) = state.get() else {
            if hovered {
                let now = std::time::Instant::now();
                state.set(Some((true, 0.0, now)));
                return self.motion.ease(now, 0.0, 0.18);
            }
            return 0.0;
        };
        let target = if previous { 1.0 } else { 0.0 };
        let value = from + (target - from) * self.motion.ease(since, 0.0, 0.18);
        if hovered != previous {
            let now = std::time::Instant::now();
            state.set(Some((hovered, value, now)));
            let end = if hovered { 1.0 } else { 0.0 };
            return value + (end - value) * self.motion.ease(now, 0.0, 0.18);
        }
        value
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_desktop(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        layout: Desktop,
        account: &Option<Account>,
        profiles: &[Profile],
        setup: &Setup,
        turn: f32,
    ) {
        if self.desktop_full_page(setup) {
            self.library.bounds.set(None);
            self.panel_model.set(None);
            self.cape_strip_bounds.set(None);
            if let Some(p) = ui.paint() {
                p.rounded(GAP, HEADER, p.w - GAP * 2.0, layout.height, CORNER, palette::page());
            }
            self.top_bar(ui, hits, account, setup, turn);
            return;
        }
        let live = self.library.layout.get().is_some();
        if let Some(p) = ui.paint() {
            for (x, w) in [
                (layout.left, layout.library),
                (layout.left + layout.library + GAP, layout.detail),
            ] {
                if w > 0.0 { p.rounded(x, HEADER, w, layout.height, CORNER, palette::page()); }
            }
            let edge = self.library.drag.map(|(edge, _)| edge);
            if live && let Some(edge) = edge.or_else(|| layout.divider(p.cursor)) {
                let x = if edge == 0 { layout.left + layout.library } else { layout.right_x() - GAP };
                p.rounded(x + 3.5, HEADER + 8.0, 1.0, layout.height - 16.0, 0.0, color::hex(0x353535, 255));
            }
        }
        self.cape_strip_bounds.set(None); // A visible preview repopulates this on this layout pass.
        self.top_bar(ui, hits, account, setup, turn);
        self.profile_panel(ui, hits, layout.library_controls(), profiles);
        if layout.right > 0.0 && self.library.add.is_some() {
            self.draw_add_panel(ui, hits, profiles, (layout.right_x(), HEADER, layout.right, layout.height));
        } else if layout.right > 0.0 {
            self.wardrobe(ui, hits, layout, account);
        } else if layout.reopen {
            // The resting rail is still visible behind a modal. A live peek overlays the page last.
            let edge = HitRect { id: ButtonId::ToggleWardrobe, x: layout.right_x(), y: HEADER, w: STRIP, h: layout.height };
            if let Some(p) = ui.paint() {
                p.rounded(edge.x, edge.y, edge.w + CORNER, edge.h, CORNER, palette::page());
                icon(p, ButtonId::DesktopHistory(false), edge.x + STRIP * 0.5, edge.y + edge.h * 0.5, 18.0, palette::value());
            }
            hits.push(edge);
        }
        if !layout.reopen || self.library.add.is_some() { self.library.reveal[3].set(None); }
    }

    /// Measure the live reveal before laying out the content underneath it; leave enough
    /// room for a narrow profile's action row instead of laying over and clipping its text.
    pub(super) fn wardrobe_peek_width(&self, ui: &Canvas<'_, '_>, hits: &[HitRect], layout: Desktop) -> f32 {
        let Some(&edge) = hits.iter().find(|h| h.id == ButtonId::ToggleWardrobe && h.x == layout.right_x() && h.y == HEADER) else {
            self.library.reveal[3].set(None);
            return 0.0;
        };
        let extra = if self.library.maximized { PEEK } else { peek_extra(layout.page().2) };
        let full = HitRect { x: edge.x - extra, w: edge.w + extra, ..edge };
        let focus = self.focused(hits, ui.ro()).is_some_and(|h| h.id == edge.id && h.x == edge.x && h.y == HEADER);
        let was_open = self.library.reveal[3].get().is_some_and(|state| state.0);
        let hovered = (if was_open { full } else { edge }).contains(ui.ro().cursor);
        extra * self.control_reveal(3, hovered || focus)
    }

    /// A hover previews the closed wardrobe. It never opens or persists either pane.
    pub(super) fn wardrobe_peek(&self, ui: &mut Canvas<'_, '_>, hits: &mut [HitRect], layout: Desktop, account: &Option<Account>, extra: f32) {
        let Some(index) = hits.iter().position(|h| h.id == ButtonId::ToggleWardrobe && h.x == layout.right_x() && h.y == HEADER) else {
            self.library.reveal[3].set(None);
            return;
        };
        let edge = hits[index];
        let hit = HitRect { x: edge.x - extra, w: edge.w + extra, ..edge };
        let t = extra / PEEK;
        let hovered = hit.contains(ui.ro().cursor);
        let focus = self.focused(hits, ui.ro()).is_some_and(|h| h.id == edge.id && h.x == edge.x && h.y == HEADER);
        // The ghost is read-only. Only the revealed width intercepts clicks, which still
        // explicitly open the pane. Rows keep their remaining visible hit area and Tab order.
        if t > 0.0 {
            for (i, control) in hits.iter_mut().enumerate() {
                if i != index && control.y >= hit.y && control.y + control.h <= hit.y + hit.h + 0.01 && control.x + control.w > hit.x {
                    control.w = control.w.min((hit.x - control.x).max(0.0));
                }
            }
        }
        hits[index] = hit;
        if t > 0.0 && matches!(&*ui, Canvas::Draw(_)) {
            // Paint the real open card translated to the leading edge of the reveal.
            // Clip its LEFT slice (not a re-centred view of the mannequin). Opening
            // exposes exactly the same panel padding/art geometry in place.
            let opened = Desktop::new(ui.ro().w, layout.height + HEADER, self.on_home(),
                self.library.collapsed, false, self.library.widths);
            let ghost = wardrobe_ghost_layout(layout, opened, hit.x);
            let start = super::motion::mark(ui);
            let model = self.panel_model.get();
            let strip = self.cape_strip_bounds.get();
            let scroll = self.cape_scroll.get();
            let header = self.library.reveal[1].get();
            self.wardrobe(ui, &mut Vec::new(), ghost, account);
            self.panel_model.set(model);
            self.cape_strip_bounds.set(strip);
            self.cape_scroll.set(scroll);
            self.library.reveal[1].set(header);
            if let Some(p) = ui.paint() {
                let scale = p.density / p.batch.scale;
                p.batch.clip_since(start, hit.x * scale, hit.y * scale, (hit.x + hit.w) * scale, (hit.y + hit.h) * scale);
                p.rounded(hit.x, hit.y, hit.w + CORNER, hit.h, CORNER, color::with_alpha(palette::page(), 1.0 - 0.36 * t));
            }
        }
        if let Some(p) = ui.paint() {
            let mid = hit.y + hit.h * 0.5;
            if t > 0.0 {
                p.rounded(hit.x + STRIP * 0.5 - 13.0, mid - 13.0, 26.0, 26.0, 13.0, palette::raised());
            }
            icon(p, ButtonId::DesktopHistory(false), hit.x + STRIP * 0.5, mid, 18.0,
                if hovered || focus { palette::text() } else { palette::value() });
        }
    }

    /// Meridian, back and forward; Home and the search in the middle; news and the account.
    fn top_bar(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        account: &Option<Account>,
        setup: &Setup,
        turn: f32,
    ) {
        let w = ui.ro().w;
        let y = (HEADER - TOP_BUTTON) * 0.5;
        if let Some(p) = ui.paint() {
            // The mark stands alone; keep the top bar's other space available to the controls.
            draw_north_star_badge(p, GAP + 6.0, y + 6.0, 36.0);
        }
        hits.push(HitRect { id: ButtonId::Desktop(Command::Detail), x: GAP, y, w: TOP_BUTTON, h: TOP_BUTTON });
        // Head only, never a name or chevron.
        let ax = w - GAP - TOP_BUTTON;
        self.draw_account_button(ui, hits, ax, y, TOP_BUTTON, TOP_BUTTON, account, turn);
        let browsing = self.page_shown() == super::Route::Mods && self.browsing;
        #[cfg(windows)]
        let restart = !browsing && self.desktop_update.ready()
            && !matches!(setup, Setup::Running(_) | Setup::Failed { .. });
        #[cfg(not(windows))]
        let restart = { let _ = setup; false };
        let limit = if restart {
            draw_button(ui, hits, ButtonId::OpenUpdates, ax - 156.0, 12.0, 148.0, 40.0, Tone::Primary, tr("Restart to update"));
            ax - 164.0
        } else {
            tool(ui, hits, ButtonId::Desktop(Command::Website), ax - 48.0, 12.0, 40.0);
            tool(ui, hits, ButtonId::Desktop(Command::News), ax - 88.0, 12.0, 40.0);
            ax - 96.0
        };
        let mut left = GAP + TOP_BUTTON + GAP;
        if w >= 700.0 {
            for (forward, enabled) in [
                (false, self.history_pos > 0 || self.install_modal_open && matches!(setup, Setup::Running(_) | Setup::Failed { .. })),
                (true, self.history_pos < self.history.len()),
            ] {
                let id = ButtonId::DesktopHistory(forward);
                if enabled {
                    tool(ui, hits, id, left, 16.0, 32.0);
                } else if let Some(p) = ui.paint() {
                    icon(p, id, left + 16.0, 32.0, 24.0, color::hex(0x363636, 255));
                }
                left += 36.0;
            }
            left += 8.0;
        }
        // Home and the search stay together in the middle of the window while they fit there.
        let room = limit - left - TOP_BUTTON - GAP;
        let field = browsing || (w >= 840.0 && room >= 280.0);
        let sw = if field { room.clamp(120.0, 474.0) } else { TOP_BUTTON };
        let group = TOP_BUTTON + GAP + sw;
        let hx = if field { ((w - group) * 0.5).min(limit - group).max(left) } else { left };
        let home = HitRect { id: ButtonId::GoHome, x: hx, y, w: TOP_BUTTON, h: TOP_BUTTON };
        if let Some(p) = ui.paint() {
            let bg = if home.contains(p.cursor) { palette::pill() } else { palette::raised() };
            p.rounded(hx, y, home.w, home.h, home.h * 0.5, bg);
            let here = self.on_home();
            let (glyph, ink) = if here { (Icon::HomeActive, palette::text()) } else { (Icon::Home, palette::value()) };
            contour::draw(p, glyph, hx + home.w * 0.5, 31.0, 24.0, ink);
        }
        hits.push(home);
        let sx = hx + TOP_BUTTON + GAP;
        if browsing {
            self.browse_input(ui, hits, sx, y, sw);
            return;
        }
        let search = HitRect { id: ButtonId::SearchLibrary, x: sx, y, w: sw, h: TOP_BUTTON };
        if let Some(p) = ui.paint() {
            let bg = if search.contains(p.cursor) { palette::pill() } else { palette::raised() };
            p.rounded(sx, y, sw, search.h, search.h * 0.5, bg);
            draw_icon_search(p, sx + 24.0, 31.0, 24.0, palette::value(), false);
            if field {
                let hint = truncate_to_fit(p, Face::Regular, 16.0, tr("What do you want to play?"), sw - 66.0);
                p.text_line(Face::Regular, 16.0, search.h, sx + 49.0, y, palette::value(), &hint);
            }
        }
        hits.push(search);
    }

    /// The profiles: title, filters, search and sort, the rows and, below them, the pages that
    /// have no other button. A closed panel is a rail of covers.
    fn profile_panel(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, layout: Desktop, profiles: &[Profile]) {
        let (x, w, h) = (layout.left, layout.library, layout.height);
        let bottom = HEADER + h;
        let rail = w == RAIL;
        let (px, py) = ui.ro().cursor;
        let over = (x..x + w).contains(&px) && (HEADER..bottom).contains(&py);
        // Reference 24: the panel box collapses; the separate diagonal arrows maximize.
        let new = ButtonId::Desktop(Command::Create);
        let label = tr("Create");
        let title = tr("Profiles");
        let pill = 16.0 + 16.0 + 8.0 + ui.ro().measure(Face::SemiBold, 14.0, label) + 16.0;
        // Reference capture 24: a plus at 280px; capture 25: a labeled pill at 382px.
        let wide = w >= 320.0 && w - 84.0 - ui.ro().measure(Face::SemiBold, 16.0, title) >= pill;
        let (cw, ch) = if wide { (pill, 36.0) } else { (35.0, 35.0) };
        let create = if rail {
            HitRect { id: new, x: x + (w - cw) * 0.5, y: HEADER + 64.0, w: cw, h: ch }
        } else {
            HitRect { id: new, x: x + w - 52.0 - cw, y: HEADER + 34.0 - ch * 0.5, w: cw, h: ch }
        };
        let toggle = if rail {
            HitRect { id: ButtonId::ToggleLibrary, x: x + 14.0, y: HEADER + 14.0, w: w - 28.0, h: 44.0 }
        } else {
            HitRect { id: ButtonId::ToggleLibrary, x: x + 8.0, y: HEADER + 18.0, w: 32.0, h: 32.0 }
        };
        let maximize = HitRect { id: ButtonId::Desktop(Command::MaximizeLibrary), x: x + w - 48.0, y: HEADER + 18.0, w: 32.0, h: 32.0 };
        // Reference 27 shows the title at the leading inset without the
        // collapse glyph; 28 reveals it even when hovering a library row.
        // Keep its fixed hit target for Tab. Any pointer inside the target
        // is also inside the panel, so it can never click a hidden glyph.
        let collapse_visible = over || self.library.focus.is_some_and(|(id, _)| id == toggle.id);
        if let Some(p) = ui.paint() {
            let ink = if toggle.contains(p.cursor) { palette::text() } else { palette::value() };
            if rail {
                icon(p, ButtonId::OpenMods, x + w * 0.5, HEADER + 36.0, 24.0, ink);
                if toggle.contains(p.cursor) {
                    bar_name(p, &(tr("Expand library").to_owned(), x + w * 0.5, HEADER + 36.0));
                }
            } else {
                let title_pad = if collapse_visible { 44.0 } else { 20.0 };
                let title = truncate_to_fit(p, Face::SemiBold, 16.0, title, create.x - x - title_pad - 8.0);
                p.text_line(Face::SemiBold, 16.0, 40.0, x + title_pad, HEADER + 14.0, palette::text(), &title);
                if collapse_visible {
                    if toggle.contains(p.cursor) {
                        p.rounded(toggle.x, toggle.y, toggle.w, toggle.h, 16.0, palette::raised());
                    }
                    icon(p, toggle.id, toggle.x + 16.0, HEADER + 34.0, 16.0, ink);
                }
                let max_ink = if maximize.contains(p.cursor) { palette::text() } else { palette::value() };
                let path = if self.library.maximized {
                    "M4 20 L10 14 M5 14 H10 V19 M20 4 L14 10 M14 5 V10 H19"
                } else {
                    "M4 20 L10 14 M4 14 V20 H10 M20 4 L14 10 M14 4 H20 V10"
                };
                tabler(p, maximize.x + 16.0, HEADER + 34.0, 16.0, &[path], max_ink);
                if maximize.contains(p.cursor) {
                    let label = if self.library.maximized { "Restore library" } else { "Maximize library" };
                    bar_name(p, &(tr(label).to_owned(), maximize.x + 16.0, HEADER + 34.0));
                }
                if toggle.contains(p.cursor) {
                    bar_name(p, &(tr("Collapse library").to_owned(), toggle.x + 16.0, HEADER + 34.0));
                }
            }
            let open = matches!(self.library.menu, Some(Menu::Create));
            let focused = self.library.focus.is_some_and(|(id, _)| id == create.id);
            let (highlight, bright, tip) = profile_create_feedback(wide, create.contains(p.cursor), focused, open);
            let bg = if highlight { palette::pill() } else { palette::raised() };
            p.rounded(create.x, create.y, cw, ch, ch * 0.5, bg);
            let cx = create.x + if wide { 24.0 } else { cw * 0.5 };
            let cy = create.y + ch * 0.5;
            let glyph = ButtonId::Desktop(if open { Command::Dismiss } else { Command::NewProfile });
            icon(p, glyph, cx, cy, 16.0, if bright { palette::text() } else { palette::value() });
            if wide {
                p.text_line(Face::SemiBold, 14.0, ch, create.x + 40.0, create.y, palette::text(), label);
            } else if tip {
                bar_name(p, &(label.to_owned(), cx, cy));
            }
        }
        hits.push(toggle);
        if !rail { hits.push(maximize); }
        hits.push(create);

        // Whose launcher it is, at the bottom.
        let version = !rail && h >= 560.0;
        let foot = bottom - if version { 36.0 } else { 8.0 };
        if version && let Some(p) = ui.paint() {
            let text = format!("Meridian {}  ·  Built on Horizon", crate::launcher_backend::VERSION);
            let text = truncate_to_fit(p, Face::Regular, 11.0, &text, w - 40.0);
            p.text_line(Face::Regular, 11.0, 22.0, x + 16.0, bottom - 30.0, palette::muted(), &text);
        }

        // A low window keeps the rows instead of the filters.
        let filters = !rail && (h >= 425.0 || self.library.maximized && h >= 240.0);
        if filters {
            self.profile_filters(ui, hits, x + 16.0, HEADER + 67.0, w - 32.0);
            let mode = if self.library.maximized { 40.0 } else { 0.0 };
            self.profile_sort(ui, hits, x + 16.0, HEADER + 109.0, w - 32.0 - mode);
            if self.library.maximized {
                let hit = HitRect { id: ButtonId::ToggleProfilesGrid, x: x + w - 48.0, y: HEADER + 109.0, w: 32.0, h: 32.0 };
                if let Some(p) = ui.paint() {
                    let glyph = if self.library.maximized_list { Icon::Grid } else { Icon::ModList };
                    contour::draw(p, glyph, hit.x + 16.0, hit.y + 16.0, 18.0,
                        if hit.contains(p.cursor) { palette::text() } else { palette::value() });
                    if hit.contains(p.cursor) || self.library.focus.is_some_and(|(id, _)| id == hit.id) {
                        let label = if self.library.maximized_list { tr("Grid view") } else { tr("List view") };
                        bar_name(p, &(label.to_owned(), hit.x + 16.0, hit.y + 16.0));
                    }
                }
                hits.push(hit);
            }
        }
        let top = HEADER + if filters { 149.0 } else if rail { 115.0 } else { 64.0 };
        self.profile_rows(ui, hits, profiles, (x, top, w, (foot - top).max(0.0)), filters, over);
    }

    /// Pinned, Modded and Vanilla. The chosen one stands alone behind a cross that clears it.
    fn profile_filters(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32, w: f32) {
        let labels = [tr("Pinned"), tr("Modded"), tr("Vanilla")];
        let clear = ButtonId::FilterProfiles(0);
        let Some(chosen) = self.library.filter.checked_sub(1).and_then(|i| labels.get(i)) else {
            chips(ui, hits, x, y, w, &[1, 2, 3].map(|i| (ButtonId::FilterProfiles(i), labels[i - 1], false)));
            return;
        };
        let cross = HitRect { id: clear, x, y, w: 32.0, h: 32.0 };
        if let Some(p) = ui.paint() {
            let bg = if cross.contains(p.cursor) { 51 } else { 26 };
            p.rounded(x, y, 32.0, 32.0, 16.0, color::hex(0xffffff, bg));
            icon(p, ButtonId::Desktop(Command::Dismiss), x + 16.0, y + 16.0, 16.0, palette::text());
        }
        hits.push(cross);
        chips(ui, hits, x + 40.0, y, w - 40.0, &[(clear, chosen, true)]);
    }

    /// The search in the profiles on the left, their order on the right.
    fn profile_sort(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32, w: f32) {
        const H: f32 = 32.0;
        let order = self.library.order.label();
        let sort_w = (ui.ro().measure(Face::Regular, 14.0, order) + 34.0).min(w * 0.6);
        let sort = HitRect { id: ButtonId::LibrarySort, x: x + w - sort_w, y, w: sort_w, h: H };
        if let Some(p) = ui.paint() {
            let ink = if sort.contains(p.cursor) { palette::text() } else { palette::value() };
            let label = truncate_to_fit(p, Face::Regular, 14.0, order, sort_w - 26.0);
            let tw = p.measure(Face::Regular, 14.0, &label);
            p.text_line(Face::Regular, 14.0, H, x + w - 26.0 - tw, y, ink, &label);
            icon(p, sort.id, x + w - 9.0, y + H * 0.5, 16.0, ink);
        }
        hits.push(sort);
        if !self.library.search_open {
            tool(ui, hits, ButtonId::ToggleProfileSearch, x - 1.0, y - 1.0, H);
            return;
        }
        let field = HitRect { id: ButtonId::FocusProfileSearch, x: x + H, y, w: sort.x - x - H - 8.0, h: H };
        if let Some(p) = ui.paint() {
            p.rounded(x, y, H + field.w, H, 4.0, palette::pill());
            icon(p, ButtonId::ToggleProfileSearch, x + 15.0, y + 15.0, 16.0, palette::value());
            let query = &self.library.query;
            let (text, ink) = if query.is_empty() { (tr("Find a profile"), palette::value()) } else { (query.as_str(), palette::text()) };
            field_text(p, field.x, y, field.w - 8.0, H, 14.0, text, ink, self.library.search_focused.then_some(!query.is_empty()));
        }
        hits.push(HitRect { id: ButtonId::ToggleProfileSearch, x, y, w: H, h: H });
        hits.push(field);
    }

    /// One row per profile, its cover on the left; on the rail the covers alone.
    fn profile_rows(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        profiles: &[Profile],
        (x, top, w, viewport): (f32, f32, f32, f32),
        filters: bool,
        over: bool,
    ) {
        let rail = w == RAIL;
        let selected = self.backend.selected_profile();
        let items = self.library_items(profiles, filters);
        if self.library.maximized && !self.library.maximized_list && !items.is_empty() {
            let width = w - 32.0;
            let grid = super::phone_profiles::Grid::desktop(width);
            let content = grid.content_height(items.len());
            let limit = (content - viewport).max(0.0);
            let scroll = self.library.scroll.get().clamp(0.0, limit);
            self.library.bounds.set(Some((x, top, w, viewport, limit)));
            self.draw_profile_grid_cards(ui, hits, &items, grid, (x + 16.0, top, width, viewport), &selected, scroll);
            self.scroll_bar(ui, hits, PROFILES, over, Bar { right: x + w, top, viewport, content, scroll });
            return;
        }
        let content = items.len() as f32 * ROW + 8.0;
        let limit = (content - viewport).max(0.0);
        let shift = self.library.scroll.get().min(limit);
        self.library.bounds.set(Some((x, top, w, viewport, limit)));
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        if items.is_empty() && !rail && let Some(p) = ui.paint() {
            let empty = if self.library.filter == 1 && self.library.query.is_empty() {
                tr("No pinned profiles")
            } else {
                tr("No matching profiles")
            };
            let empty = truncate_to_fit(p, Face::Regular, 14.0, empty, w - 40.0);
            p.text_line(Face::Regular, 14.0, 44.0, x + 20.0, top, palette::muted(), &empty);
        }
        for (n, (i, profile)) in items.into_iter().enumerate() {
            let y = top + n as f32 * ROW - shift;
            if y + ROW <= top || y >= top + viewport {
                continue;
            }
            let row = HitRect { id: ButtonId::SelectProfile(i), x: x + if rail { 4.0 } else { 8.0 }, y, w: w - if rail { 8.0 } else { 16.0 }, h: ROW };
            let mut art = HitRect { id: ButtonId::PlayProfile(i), x: x + if rail { 12.0 } else { 16.0 }, y: y + 8.0, w: 48.0, h: 48.0 };
            let pin = HitRect { id: ButtonId::PinProfile(i), x: x + w - 52.0, y: y + 14.0, w: 36.0, h: 36.0 };
            let active = profile.id == selected;
            let pinned = self.pinned(&profile.id);
            // Nothing outside the list lights up under a row that is cut off.
            let hover = over && row.contains(ui.ro().cursor) && (top..top + viewport).contains(&ui.ro().cursor.1);
            let play = if hover && !rail { self.cover_action(i, &profile.id) } else { None };
            if let Some(p) = ui.paint() {
                if active || hover {
                    p.rounded(row.x, y, row.w, ROW, 4.0, if active { palette::pill() } else { palette::raised() });
                }
                self.draw_cover(p, &profile.id, art.x, art.y, art.w);
                if let Some(play) = play {
                    let (cx, cy, white) = (art.x + 24.0, art.y + 24.0, color::hex(0xffffff, 255));
                    p.rounded(art.x, art.y, art.w, art.h, ui_theme::standard_cover_radius(art.w), color::hex(0x000000, 128));
                    if play == ButtonId::StopGame {
                        contour::draw(p, Icon::Stop, cx, cy, 24.0, white);
                    } else {
                        super::widgets::draw_icon_play(p, cx, cy, 24.0, white);
                    }
                }
                if !rail {
                    let tx = art.x + 60.0;
                    let room = x + w - 20.0 - tx - if hover { 36.0 } else { 0.0 };
                    let name = truncate_to_fit(p, Face::Medium, 16.0, &profile.name, room);
                    // The colour marks what the bar below shows: the running game's profile, else the open one.
                    let lit = self.playing.as_ref().map_or(active, |id| *id == profile.id);
                    p.text_line(Face::Medium, 16.0, 24.0, tx, y + 9.0, if lit { palette::accent() } else { palette::text() }, &name);
                    let mut sx = tx;
                    if pinned {
                        super::widgets::draw_phone_pin(p, tx + 7.0, y + 43.0, 14.0, palette::accent());
                        sx += 18.0;
                    }
                    let kind = if self.backend.profile_kind(&profile.id).is_vanilla() {
                        tr("Vanilla").to_owned()
                    } else {
                        super::widgets::count_label(profile.mods, tr("mod"), tr("mods"))
                    };
                    let sub = truncate_to_fit(p, Face::Regular, 14.0, &format!("{} · {kind}", profile.game), room - (sx - tx));
                    p.text_line(Face::Regular, 14.0, 20.0, sx, y + 33.0, palette::muted(), &sub);
                    if hover {
                        let ink = if pinned { palette::accent() } else if pin.contains(p.cursor) { palette::text() } else { palette::value() };
                        icon(p, pin.id, pin.x + 18.0, y + ROW * 0.5, 16.0, ink);
                    }
                }
            }
            // The last rectangle under the mouse takes the click.
            hits.push(row);
            if let Some(play) = play {
                art.id = play;
                hits.push(art);
            }
            if hover && !rail {
                hits.push(pin);
            }
        }
        clip_list(ui, hits, first_vertex, first_hit, x, top, w, viewport);
        self.scroll_bar(ui, hits, PROFILES, over, Bar { right: x + w, top, viewport, content, scroll: shift });
    }

    /// The profiles that pass the filter and the search, in the chosen order, pinned ones first.
    fn library_items<'p>(&self, profiles: &'p [Profile], filters: bool) -> Vec<(usize, &'p Profile)> {
        let query = self.library.query.to_lowercase();
        let mut items: Vec<_> = profiles
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                !filters || ((query.is_empty() || p.name.to_lowercase().contains(&query))
                    && match self.library.filter {
                        1 => self.pinned(&p.id),
                        2 => !self.backend.profile_kind(&p.id).is_vanilla(),
                        3 => self.backend.profile_kind(&p.id).is_vanilla(),
                        _ => true,
                    })
            })
            .collect();
        // Stable sort preserves the backend's order for ties. Prioritize pins in every mode.
        match self.library.order {
            LibraryOrder::Name => items.sort_by_cached_key(|(_, p)| p.name.to_lowercase()),
            LibraryOrder::ModCount => items.sort_by_key(|(_, p)| std::cmp::Reverse(p.mods)),
            LibraryOrder::Recents => items.sort_by_key(|(_, p)| self.library.recent_rank(&p.id)),
        }
        items.sort_by_key(|(_, p)| !self.pinned(&p.id));
        items
    }

    /// The phone's library list: filter pills, the sort row and one row per profile.
    pub(super) fn draw_library_list(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        profiles: &[Profile],
        list: LibraryList,
    ) {
        let LibraryList {
            x,
            w,
            bottom,
            compact,
            filters,
            row_h,
            ..
        } = list;
        let views = !self.library.search_open
            && self.android_profiles_views(ui.ro().w, ui.ro().h) && w >= 180.0;
        let touch_library = views && filters && ui.ro().w < 600.0;
        let grid = views.then(|| super::phone_profiles::Grid::new(w));
        let show_grid = grid.is_some() && self.phone_profiles_mode.grid;
        self.phone_profiles_mode.measured.set(grid);
        let row_h = if views { super::phone_profiles::LIST_ROW } else { row_h };
        // Preserve the compact viewport, and leave dedicated Search results alone.
        let library_rhythm = views && filters && bottom - list.top >= 180.0;
        let mut top = list.top - if library_rhythm { 3.0 } else { 0.0 };
        if filters {
            // On a short keyboard-lifted phone, keep the field and first result in view.
            if !self.library.search_open || bottom - top >= 140.0 {
                let labels = ["All", "Pinned", "Modded", "Vanilla"];
                // A pill is as wide as its label: 32 dp pills in 44 dp targets, 8 dp apart.
                let wide = labels.map(|s| ui.ro().measure(Face::Medium, 13.0, tr(s)) + 32.0);
                let k = ((w - 3.0 * 8.0) / wide.iter().sum::<f32>()).min(1.0);
                let widths = wide.map(|v| (v * k).floor());
                let (hit_h, pill_h, sz) = (44.0, 32.0, 13.0);
                let mut fx = x;
                for (i, label) in labels.iter().enumerate() {
                    let fw = widths[i];
                    let hit = HitRect {
                        id: ButtonId::FilterProfiles(i),
                        x: fx,
                        y: top,
                        w: fw,
                        h: hit_h,
                    };
                    let active = self.library.filter == i;
                    if let Some(p) = ui.paint() {
                        let py = hit.y + (hit_h - pill_h) * 0.5;
                        p.rounded(
                            fx,
                            py,
                            fw,
                            pill_h,
                            pill_h * 0.5,
                            if active {
                                palette::accent()
                            } else if hit.contains(p.cursor) {
                                color::hex(0x333333, 255)
                            } else {
                                palette::pill()
                            },
                        );
                        let face = if active { Face::SemiBold } else { Face::Medium };
                        let title = truncate_to_fit(p, face, sz, tr(label), fw - 4.0);
                        let tw = p.measure(face, sz, &title);
                        p.text_line(
                            face,
                            sz,
                            pill_h,
                            fx + (fw - tw) * 0.5,
                            py,
                            if active {
                                color::hex(0x121212, 255)
                            } else {
                                palette::text()
                            },
                            &title,
                        );
                    }
                    hits.push(hit);
                    fx += fw + 8.0;
                }
                top += 44.0;
            }
            if self.library.search_open {
                let query = &self.library.query;
                super::widgets::draw_input_pill(
                    ui, hits, ButtonId::FocusProfileSearch, x, top + 2.0, w,
                    42.0, "", query, self.library.search_focused,
                );
                if query.is_empty() && let Some(p) = ui.paint() {
                    let hint = truncate_to_fit(p, Face::Regular, 13.0, tr("Find a profile"), w - 32.0);
                    p.text_line(Face::Regular, 13.0, 42.0, x + 18.0, top + 2.0, palette::muted(), &hint);
                }
            } else if views {
                // The rule and first cover move only a little. Lower the sort ink
                // within its target rather than shifting the whole row down by 11dp.
                if library_rhythm { top += 4.0; }
                if top + 44.0 <= bottom {
                    self.draw_phone_profile_sort(ui, hits, x, top, w, self.library.order.label(), library_rhythm);
                }
            } else {
                let text = self.library.order.label();
                let tw = ui.ro().measure(Face::Medium, 13.0, text);
                let sort = HitRect {
                    id: ButtonId::LibrarySort,
                    x,
                    y: top,
                    w: (tw + 44.0).min(w),
                    h: 44.0,
                };
                if let Some(p) = ui.paint() {
                    let label = truncate_to_fit(p, Face::Medium, 13.0, text, sort.w - 36.0);
                    let tw = p.measure(Face::Medium, 13.0, &label);
                    let ink = color::hex(0xbcbac5, 255);
                    p.text_line(Face::Medium, 13.0, sort.h, x, top, ink, &label);
                    // The reference uses descending lines and a down arrow after the label.
                    tabler(
                        p, x + tw + 14.0, top + sort.h * 0.5, 16.0,
                        &["M3 6 H14 M3 11 H11 M3 16 H8 M18 5 V20 M14 16 L18 20 L22 16"],
                        ink,
                    );
                }
                hits.push(sort);
            }
            top += if library_rhythm { 45.75 } else { 44.0 };
        }
        let selected = self.backend.selected_profile();
        let query = &self.library.query;
        let items = self.library_items(profiles, filters);
        if show_grid && let Some(grid) = grid {
            let top = top + 6.0;
            let viewport = (bottom - top).max(0.0);
            // Reuse the existing empty state (including search/filter wording).
            if !items.is_empty() {
                self.draw_phone_profile_grid(ui, hits, &items, grid, (x, top, w, viewport), &selected);
                return;
            }
        }
        let viewport = (bottom - top).max(0.0);
        // The page's `feed_scroll` moves the rows, clipped to the viewport.
        let limit = (items.len() as f32 * row_h - viewport).max(0.0);
        self.feed_limit.set(limit);
        let shift = self.feed_scroll.get().min(limit);
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        if items.is_empty()
            && let Some(p) = ui.paint()
        {
            let empty = if self.library.filter == 1 && query.is_empty() {
                tr("No pinned profiles")
            } else {
                tr("No matching profiles")
            };
            let fit = truncate_to_fit(p, Face::Medium, 12.0, empty, w);
            p.text_line(
                Face::Medium,
                12.0,
                44.0,
                x,
                top,
                palette::muted(),
                &fit,
            );
        }
        for (j, (i, profile)) in items.into_iter().enumerate() {
            let y = top + j as f32 * row_h - shift;
            if y + row_h <= top || y >= bottom {
                continue;
            }
            let row = HitRect {
                id: ButtonId::SelectProfile(i),
                x,
                y,
                w,
                h: row_h,
            };
            let active = profile.id == selected;
            let pinned = self.pinned(&profile.id);
            if let Some(p) = ui.paint() {
                let hover = row.contains(p.cursor);
                let sub = if self.backend.profile_kind(&profile.id).is_vanilla() {
                    format!("{} · Vanilla", profile.game)
                } else {
                    format!(
                        "{} · {}",
                        profile.game,
                        super::widgets::count_label(profile.mods, "mod", "mods")
                    )
                };
                // A touch cursor can outlive the press; portrait profile rows do not hover.
                if (!touch_library && hover)
                    || (touch_library && self.phone_profiles_mode.press_flash
                        .is_some_and(|(index, _)| index == i))
                {
                    let press = if touch_library { color::hex(0x000000, 150) }
                        else { color::hex(0xffffff, 13) };
                    p.rounded(x, y, w, row_h, 8.0, press);
                }
                let (art, gap, name_size, name_h, name_top, meta_size, meta_h) = if compact {
                    (43.0, 10.0, 15.0, 19.0, 20.0, 12.0, 16.0)
                } else {
                    let art = if views { super::phone_profiles::LIST_ART } else { 57.0 };
                    if library_rhythm {
                        (art, 12.0, 16.0, 22.0, 20.9, 13.0, 17.0)
                    } else {
                        (art, 14.0, 17.0, 22.0, 22.0, 13.0, 17.0)
                    }
                };
                let cy = y + row_h * 0.5;
                self.draw_cover(p, &profile.id, x, cy - art * 0.5, art);
                let tx = x + art + gap;
                let room = (x + w - 34.0 - tx).max(0.0);
                let name_face = if library_rhythm { Face::Regular } else { Face::SemiBold };
                let fit = truncate_to_fit(p, name_face, name_size, &profile.name, room);
                p.text_line(
                    name_face,
                    name_size,
                    name_h,
                    tx,
                    cy - name_top,
                    if active {
                        palette::accent()
                    } else {
                        palette::text()
                    },
                    &fit,
                );
                let mut sx = tx;
                let meta_top = cy + if library_rhythm { 3.5 } else { 4.0 };
                if pinned {
                    // Decorative metadata, not a second hit target or a desktop pin button.
                    super::widgets::draw_phone_pin(
                        p,
                        tx + 7.5,
                        meta_top + meta_h * 0.5,
                        15.0,
                        palette::accent(),
                    );
                    sx += 19.0;
                }
                let sub = truncate_to_fit(p, Face::Regular, meta_size, &sub, (room - (sx - tx)).max(0.0));
                p.text_line(
                    Face::Regular,
                    meta_size,
                    meta_h,
                    sx,
                    meta_top,
                    palette::muted(),
                    &sub,
                );
                if active {
                    tabler(
                        p, x + w - 10.0, cy, 20.0,
                        &["M4 12 L9 17 L20 6"], palette::accent(),
                    );
                }
            }
            hits.push(row);
        }
        clip_list(ui, hits, first_vertex, first_hit, x, top, w, viewport);
    }

    /// Whether this profile's game is running.
    pub(super) fn runs(&self, id: &str) -> bool {
        self.running_since.is_some() && self.playing.as_deref() == Some(id)
    }

    /// What the button over a profile's cover does: Play; while a game runs Stop on its own profile and
    /// nothing on the others.
    pub(super) fn cover_action(&self, i: usize, id: &str) -> Option<ButtonId> {
        if self.running_since.is_none() {
            return Some(ButtonId::PlayProfile(i));
        }
        (self.runs(id) && !self.stop_sent).then_some(ButtonId::StopGame)
    }

    /// The profile after or before the active one, in the left panel's order.
    pub(super) fn neighbour(&self, profiles: &[Profile], next: bool) -> Option<usize> {
        let items = self.library_items(profiles, false);
        let active = self.backend.selected_profile();
        let (at, n) = (items.iter().position(|(_, p)| p.id == active)?, items.len());
        (n > 1).then(|| items[(at + if next { 1 } else { n - 1 }) % n].0)
    }

    /// Stop, where Play is while no game runs: with its name, or round with only the square.
    pub(super) fn stop_button(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w, h): (f32, f32, f32, f32)) {
        let stop = HitRect { id: ButtonId::StopGame, x, y, w, h };
        if let Some(p) = ui.paint() {
            let (round, ink) = (w == h, palette::bg_outer());
            let fill = match (self.stop_sent, round) {
                (true, _) => palette::muted(),
                (_, true) if stop.contains(p.cursor) => palette::accent_star(),
                (_, true) => palette::accent(),
                _ => palette::text(),
            };
            p.rounded(x, y, w, h, h * 0.5, fill);
            if round {
                contour::draw(p, Icon::Stop, x + w * 0.5, y + h * 0.5, 24.0, ink);
            } else {
                let label = if self.stop_sent { tr("Saving…") } else { tr("Stop") };
                let at = super::widgets::pc_label(p, &stop, 24.0, label, ink);
                contour::draw(p, Icon::Stop, at, y + h * 0.5, 16.0, ink);
            }
        }
        if !self.stop_sent {
            hits.push(stop);
        }
    }

    /// The words under Play: what it waits for, what went wrong or how the profile stands.
    pub(super) fn bar_status(&self, setup: &Setup, profile: Option<&Profile>) -> String {
        if let Some(note) = self.play_waits_for().or(self.status_note.as_deref()) {
            return note.to_owned();
        }
        let setup = self.backend.launch_setup(setup);
        let state = profile.map(|p| super::widgets::effective_profile_state(p, setup));
        if let (Setup::Failed { error, .. }, _) | (_, Some(ProfileState::Failed(error))) = (setup, &state) {
            return tr(error).to_owned();
        }
        match self.launch_control(setup, profile) {
            Some(ButtonId::InstallSelected) => tr("Not installed").to_owned(),
            Some(_) => match profile.and_then(|p| self.backend.profile_playtime_seconds(&p.id)) {
                Some(seconds) => trf("Playtime: {time}", &[("time", &clock(seconds))]),
                None => tr("Ready").to_owned(),
            },
            None => String::new(),
        }
    }

    /// The bar at the bottom: on the left the active or running profile, in the middle the game's
    /// controls over what it is doing, on the right what belongs to no profile. Returns the button
    /// under the mouse for [`bar_name`].
    pub(super) fn draw_session_bar(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        layout: Desktop,
        profiles: &[Profile],
        setup: &Setup,
        account: &Option<Account>,
    ) -> Option<(String, f32, f32)> {
        let mut named = None;
        let h = bar_height(ui.ro().h);
        let y = ui.ro().h - h;
        let mid = y + h * 0.5;
        let x = 2.0 * GAP;
        let w = ui.ro().w - 2.0 * x;
        // A scratch or DPI-scaled viewport may measure a fractional logical width.
        // The stop/play, track and arrows share its exact center, not a rounded dp.
        let cx = ui.ro().w * 0.5;
        let (upper, lower) = if h < 80.0 { (y + 25.0, y + 54.0) } else { (y + 32.0, y + 64.0) };
        let selected = self.playing.clone().or_else(|| self.play_when_ready.as_ref().map(|(id, _)| id.clone())).unwrap_or_else(|| self.backend.selected_profile());
        let profile = profiles.iter().position(|q| q.id == selected);
        let live = self.running_since;
        let progress = if let Setup::Running(p) = setup { Some(p) } else { None };
        let line = transport_track_width(w);
        let shown = profile.map(|i| &profiles[i]);
        // Only "Play" and "Stop" are short.
        let play = self.launch_control(setup, shown).is_some()
            || !self.play_with_last_appearance && self.play_waits_for().is_some();
        let short = live.is_some() || progress.is_some() || play;
        let button = if short { 114.0 } else { 156.0 };
        // The profile.
        let room = w * 0.5 - line * 0.5 - 88.0;
        let held = self.held_by_game.is_some_and(|at| at.elapsed().as_secs() < 4);
        let version = self.backend.profile_game(&selected);
        let sub = if live.is_some() && held {
            tr("Stop the game first.").to_owned()
        } else if live.is_some() {
            format!("{} · Minecraft {version}", tr("Now playing"))
        } else if let Some(prog) = progress {
            super::phone_first_download::status(prog, self.backend.setup_download()).to_owned()
        } else {
            format!("Minecraft {version} · {}", account.as_ref().map_or(tr("Player"), account_short))
        };
        let name = profile.map_or(tr("Vanilla"), |i| profiles[i].name.as_str());
        let art = h - 32.0 + if h < 80.0 { 9.0 } else { 0.0 };
        let tx = x + art + 14.0;
        let text_room = (room - (tx - x)).max(0.0);
        let sub = whole_parts(ui.ro(), Face::Regular, 12.0, sub, text_room);
        if let Some(p) = ui.paint() {
            self.draw_cover(p, &selected, x, mid - art * 0.5, art);
            let name = truncate_to_fit(p, Face::Medium, 14.0, name, text_room);
            let sub = truncate_to_fit(p, Face::Regular, 12.0, &sub, text_room);
            p.text_line(Face::Medium, 14.0, 20.0, tx, mid - 18.0, palette::text(), &name);
            p.text_line(Face::Regular, 12.0, 18.0, tx, mid + 3.0, palette::muted(), &sub);
        }
        let text = ui.ro().measure(Face::Medium, 14.0, name).max(ui.ro().measure(Face::Regular, 12.0, &sub));
        let id = if progress.is_some() || matches!(setup, Setup::Failed { .. }) { Some(ButtonId::ViewInstallScreen) } else { profile.map(ButtonId::SelectProfile) };
        hits.extend(id.map(|id| HitRect { id, x, y, w: room.min(tx - x + text), h }));

        // Play or Stop.
        let at = (cx - button * 0.5, upper - 18.0, button, 36.0);
        let mut arrow_button = button;
        if live.is_some() {
            self.stop_button(ui, hits, at);
        } else if progress.is_some() {
            let stop = HitRect { id: ButtonId::Desktop(Command::StopDownload), x: cx - 18.0, y: upper - 18.0, w: 36.0, h: 36.0 };
            let details = HitRect { id: ButtonId::ViewInstallScreen, x: cx - line * 0.5, y: lower - 9.0, w: line + 42.0, h: 20.0 };
            if let Some(p) = ui.paint() {
                p.rounded(stop.x, stop.y, stop.w, stop.h, 18.0,
                    if stop.contains(p.cursor) { palette::accent_star() } else { palette::accent() });
                contour::draw(p, Icon::Stop, cx, upper, 16.0, palette::bg_outer());
                if stop.contains(p.cursor) || self.library.focus.is_some_and(|(id, _)| id == stop.id) {
                    named = Some((tr("Cancel Install").to_owned(), cx, upper));
                }
                if details.contains(p.cursor) { named = Some((tr("Show details").to_owned(), cx, lower)); }
            }
            hits.extend([stop, details]);
        } else if matches!(setup, Setup::Failed { .. }) && self.install_modal_open {
            draw_button(ui, hits, ButtonId::RetrySetup, at.0, at.1, at.2, at.3, Tone::Danger, tr("Retry Install"));
        } else {
            // Use the existing action resolver, including account, preparation and failure states.
            // Morph only an enabled, ordinary Play. Prompts, retry and progress keep their words.
            let eligible = play && account.is_some() && !self.play_with_last_appearance
                && self.play_waits_for().is_none() && self.launch_control(setup, shown).is_some();
            let before = hits.len();

            if eligible {
                self.draw_play_action(&mut Canvas::Hit(ui.ro()), hits, at.0, at.1, at.2, at.3, account, setup, profiles, false);
            }
            if eligible && hits.len() == before + 1
                && matches!(hits[before].id, ButtonId::PlaySelected | ButtonId::InstallSelected)
            {
                let full = hits[before];
                let start = HitRect { x: cx - 16.0, y: upper - 16.0, w: 32.0, h: 32.0, ..full };
                let focus = self.library.focus.is_some_and(|(id, _)| id == full.id)
                    && self.focused(hits, ui.ro()).is_some_and(|hit| hit.x == full.x && hit.y == full.y);
                let was_open = self.library.reveal[2].get().is_some_and(|state| state.0);
                let hover = (if was_open { full } else { start }).contains(ui.ro().cursor);
                let t = self.control_reveal(2, focus || hover);
                let width = start.w + (full.w - start.w) * t;
                arrow_button = width;
                let height = start.h + (full.h - start.h) * t;
                let hit = HitRect { x: cx - width * 0.5, y: upper - height * 0.5, w: width, h: height, ..full };
                hits[before] = hit; // No invisible clickable wings while collapsed.
                if let Some(p) = ui.paint() {
                    let label = truncate_to_fit(p, Face::SemiBold, 14.0, tr("Play"), full.w - 48.0);
                    let tw = p.measure(Face::SemiBold, 14.0, &label);
                    let ink = palette::bg_outer();
                    let icon_x = cx - (tw + 8.0) * 0.5 * t;
                    p.rounded(hit.x, hit.y, hit.w, hit.h, hit.h * 0.5,
                        if hover || focus { palette::accent_star() } else { palette::accent() });
                    super::widgets::draw_icon_play(p, icon_x, upper, 16.0, ink);
                    if t > 0.0 {
                        let first = p.batch.vertices.len();
                        p.text_line(Face::SemiBold, 14.0, hit.h, icon_x + 16.0, hit.y, color::with_alpha(ink, t), &label);
                        let k = p.density / p.batch.scale;
                        p.batch.clip_since(first, (hit.x + 5.0) * k, hit.y * k, (hit.x + hit.w - 5.0) * k, (hit.y + hit.h) * k);
                    }
                }
            } else {
                self.library.reveal[2].set(None);
                hits.truncate(before);
                self.draw_play_action(ui, hits, at.0, at.1, at.2, at.3, account, setup, profiles, false);
            }
        }
        // Fixed outer transport anchors for Stop and idle. Ordinary Play's wings may expand;
        // never remove an arrow or create an enabled invisible target.
        let can_cycle = live.is_none() && progress.is_none() && !matches!(setup, Setup::Failed { .. });
        for (next, side) in [(false, -1.0), (true, 1.0)] {
            let id = ButtonId::Desktop(Command::StepProfile(next));
            let d = cx + side * transport_arrow_offset(if progress.is_some() { 36.0 } else { arrow_button });
            if let Some(i) = can_cycle.then(|| self.neighbour(profiles, next)).flatten() {
                named = named.or(bar_icon(ui, hits, id, d, upper, &profiles[i].name, false));
            } else if let Some(p) = ui.paint() {
                icon(p, id, d, upper, 16.0, color::hex(0x535353, 255));
            }
        }

        // All states use the same empty or measured track, never a seek control.
        let elapsed = if progress.is_some() {
            let at = self.library.preparation_started.get().unwrap_or_else(std::time::Instant::now);
            self.library.preparation_started.set(Some(at));
            at.elapsed().as_secs()
        } else {
            self.library.preparation_started.set(None);
            0
        };
        let (left_label, right_label, amount) = if let Some(start) = live {
            (tr("LIVE").to_owned(), clock(start.elapsed().as_secs()), 0.0)
        } else if let Some(p) = progress {
            let eta = if self.backend.setup_download().is_some_and(|s| s != crate::launcher_backend::SetupDownload::Downloading) {
                None
            } else { transfer_eta(p) };
            (clock(elapsed), eta.map_or("--".to_owned(), |secs| format!("~{}", if secs < 3600 { format!("{}:{:02}", secs / 60, secs % 60) } else { clock(secs) })),
                super::widgets::stage_fraction(p))
        } else {
            let label = if matches!(self.launch_control(setup, shown), Some(ButtonId::PlaySelected))
                && self.status_note.is_none() && self.play_waits_for().is_none() { tr("Ready").to_owned() }
                else { self.bar_status(setup, shown) };
            let time = self.backend.profile_playtime_seconds(&selected).map(clock)
                .unwrap_or_else(|| if matches!(self.launch_control(setup, shown), Some(ButtonId::InstallSelected)) {
                    clock(0)
                } else { "--:--".to_owned() });
            (label, time, 0.0)
        };
        if let Some(p) = ui.paint() {
            let lx = cx - (line * 0.5).round();
            let left_label = truncate_to_fit(p, Face::Regular, 11.0, &left_label, 78.0);
            let left_w = p.measure(Face::Regular, 11.0, &left_label);
            p.text_line(Face::Regular, 11.0, 20.0, lx - left_w - 8.0, lower - 10.0, palette::value(), &left_label);
            p.rounded(lx, lower - 2.0, line, 4.0, 2.0, color::hex(0x4d4d4d, 255));
            if amount > 0.0 {
                p.rounded(lx, lower - 2.0, line * amount, 4.0, 2.0, color::hex(0xffffff, 255));
            }
            p.text_line(Face::Regular, 11.0, 20.0, lx + line + 8.0, lower - 10.0, palette::value(), &right_label);
        }

        // The pages that belong to no profile, and the panel on the right.
        let pages = [
            (ButtonId::OpenSettings, tr("Settings"), self.page_shown() == super::Route::Settings),
            (ButtonId::ToggleWardrobe, tr("Your skin"), !layout.reopen),
            (ButtonId::OpenLog, tr("Game log"), self.log_open),
        ];
        for (n, (id, name, open)) in pages.into_iter().enumerate() {
            let cx = x + w - 8.0 - 32.0 * n as f32;
            if id == ButtonId::ToggleWardrobe && self.desktop_full_page(setup) {
                if let Some(p) = ui.paint() {
                    icon(p, id, cx, mid, 16.0, color::hex(0x535353, 255));
                }
            } else {
                named = named.or(bar_icon(ui, hits, id, cx, mid, name, open));
            }
        }
        named
    }

    pub(super) fn draw_wardrobe_dialog(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, y: f32, w: f32, h: f32, account: &Option<Account>,
    ) {
        let microsoft = matches!(account, Some(Account::Microsoft { .. }));
        let height = (h - 28.0).min(if microsoft { 632.0 } else { 530.0 });
        let top = y + (h - height) * 0.5;
        let left = x + 24.0;
        let width = w - 48.0;
        let bottom = top + height - 24.0;
        let stage = top + 64.0;
        // Reserve room for the selector, cape strip and footer rather than letting
        // a large stage squeeze the actionable rows at the smallest window.
        let stage_h = (height - if microsoft { 390.0 } else { 276.0 }).clamp(64.0, 288.0);
        let name_y = stage + stage_h + 16.0;
        let slots = account.as_ref().map(|a| self.backend.skin_slots(a)).unwrap_or_default();
        let slot = slots[self.skin_slot].as_ref();
        let skin = self.skin_pick.as_ref().map(|p| p.skin.clone())
            .or_else(|| slot.map(|s| s.skin.clone()))
            .or_else(|| account.as_ref().and_then(|a| self.backend.player_skin(a)).map(|s| s.0));
        let capes = if microsoft { self.backend.capes() } else { super::CapeState::Idle };
        let cx = x + w * 0.5;
        let cy = stage + stage_h * 0.5;
        self.panel_model.set(Some((left + 36.0, stage, width - 72.0, stage_h)));
        self.library.menu_bounds.set(Some((x, top, w, height)));
        // As wide as their words, which then all have one size.
        let wide = |ui: &Canvas<'_, '_>, label: &str, least: f32| (ui.ro().measure(Face::SemiBold, 14.0, label) + 34.0).clamp(least, width * 0.55).round();
        let file_label = tr("Choose Skin File");
        let (reset_w, upload_w, done_w) = (wide(ui, tr("Reset view"), 112.0), wide(ui, file_label, 140.0), wide(ui, tr("Done"), 80.0));
        let close_allowed = !self.skin_uploading && !self.skin_retry;
        if let Some(p) = ui.paint() {
            super::desktop_menu::popover(p, x, top, w, height, color::hex(super::desktop_menu::DIALOG, 255));
            p.text_line(Face::SemiBold, 24.0, 40.0, left, top + 18.0, palette::text(), tr("Wardrobe"));
            preview_stage(p, left, stage, width, stage_h);
            let cape = match &capes {
                super::CapeState::Ready(all) => all.iter().find(|c| c.active).and_then(|c| self.backend.cape_art(&c.id)),
                _ => None,
            };
            let pixels = skin.as_deref().unwrap_or_else(|| preview_mannequin());
            draw_skin_3d(p, cx, cy, (stage_h / 40.0).min(width / 26.0), pixels, self.skin_slim, self.skin_yaw, self.skin_pitch, cape.as_ref());
            let name = if skin.is_none() {
                tr("Preview").to_owned()
            } else {
                self.preview_name(account, slots.iter().flatten().count() > 1)
            };
            let name = truncate_to_fit(p, Face::SemiBold, 16.0, &name, width - reset_w - 12.0);
            p.text_line(Face::SemiBold, 16.0, 32.0, left, name_y, palette::text(), &name);
        }
        if close_allowed {
            tool(ui, hits, ButtonId::CloseWardrobe, x + w - 52.0, top + 18.0, 40.0);
        }
        if close_allowed && self.desktop_skin_picker.is_none() && slots.iter().flatten().count() > 1 {
            for right in [false, true] {
                tool(ui, hits, ButtonId::CycleSkin(right), if right { left + width - 36.0 } else { left }, cy - 18.0, 36.0);
            }
        }
        draw_button(ui, hits, ButtonId::ResetSkinView, left + width - reset_w, name_y, reset_w, 32.0, Tone::Secondary, tr("Reset view"));
        if matches!(account, Some(Account::Ely { .. })) {
            draw_button(ui, hits, ButtonId::OpenElySkins, left, name_y + 47.0, width, 40.0, Tone::Secondary, tr("Manage on Ely.by"));
        } else {
            super::widgets::draw_segmented(ui, hits, left, name_y + 44.0, width, 44.0,
                &[(Some(ButtonId::SkinArms(false)), tr("Classic")), (Some(ButtonId::SkinArms(true)), tr("Slim"))],
                usize::from(self.skin_slim), true);
            if microsoft {
                self.draw_cape_control(ui, hits, left, name_y + 104.0, width, 36.0, 58.0, &capes);
            }
            // A preview arrow never equips. The contextual action is only for an unworn
            // saved skin or a failed local write, never a normal Save-to-account button.
            let footer_y = bottom - 40.0;
            let equip = if self.skin_retry { Some(tr("Retry Save")) }
                else if slot.is_some_and(|s| !s.worn) { Some(tr("Use skin")) } else { None };
            let file_w = if equip.is_some() { upload_w.min(width - done_w - 116.0) } else { upload_w };
            if let Some(label) = equip.filter(|_| !self.skin_uploading && self.desktop_skin_picker.is_none()) {
                let action_w = (width - done_w - file_w - 16.0).min(wide(ui, label, 98.0));
                draw_button(ui, hits, ButtonId::UseSkin, left, footer_y, action_w, 40.0, Tone::Secondary, label);
            }
            if let Some(p) = ui.paint() {
                let (status, ink) = if let Some(error) = &self.skin_error { (error.as_str(), palette::body()) }
                    else if self.skin_uploading { (tr("Saving…"), palette::muted()) }
                    else if slot.is_some_and(|s| s.worn) { (tr("Saved for Play."), palette::muted()) }
                    else { ("", palette::muted()) };
                let text = truncate_to_fit(p, Face::Regular, 12.0, status, width);
                p.text_line(Face::Regular, 12.0, 20.0, left, footer_y - 24.0, ink, &text);
            }
            if !self.skin_uploading && self.desktop_skin_picker.is_none() {
                draw_button(ui, hits, ButtonId::PickSkin, left + width - done_w - 8.0 - file_w, footer_y, file_w, 40.0, Tone::Secondary, file_label);
            }
        }
        if close_allowed {
            draw_button(ui, hits, ButtonId::CloseWardrobe, left + width - done_w, bottom - 40.0, done_w, 40.0, Tone::Primary, tr("Done"));
        } else {
            draw_button(ui, &mut Vec::new(), ButtonId::CloseWardrobe, left + width - done_w, bottom - 40.0, done_w, 40.0, Tone::Ghost, tr("Done"));
        }
    }

    fn wardrobe(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        layout: Desktop,
        account: &Option<Account>,
    ) {
        let (x, w, h) = (layout.right_x(), layout.right, layout.height);
        let ix = x + 16.0;
        let iw = w - 32.0;
        let microsoft = matches!(account, Some(Account::Microsoft { .. }));
        let capes = if microsoft {
            self.backend.capes()
        } else {
            super::CapeState::Idle
        };
        let strip = matches!(&capes,super::CapeState::Ready(items) if !items.is_empty());
        let cape_h = if strip {
            110.0
        } else if microsoft {
            48.0
        } else {
            0.0
        };
        let feed = self.on_home();
        let sy = HEADER + 63.0;
        let arm_controls = self.page_shown() == super::Route::Skins && !self.library.profile_overview
            && matches!(account, Some(Account::Microsoft { .. } | Account::Offline { .. }));
        let details_h = if arm_controls { 96.0 } else { 76.0 };
        // Keep 16dp gutters and row breathing room at the expense of stage height
        // on compact windows, not of the actual controls at the bottom.
        const MIN_STAGE: f32 = 132.0;
        const MIN_NEWS: f32 = 72.0;
        const NEWS_CHROME: f32 = 56.0; // 44dp heading plus 12dp bottom gutter.
        let above_stage = sy - HEADER + 16.0 + details_h + cape_h;
        let art_budget = h - above_stage - 16.0;
        let show_news = !feed || self.library.news_read;
        let news_budget = h - above_stage - NEWS_CHROME - MIN_NEWS;
        // A short but usable stage and the whole announcement beat a large stage
        // that leaves only a sliver of news. Never duplicate the unread Home hero.
        let art_budget = if show_news && news_budget >= MIN_STAGE {
            art_budget.min(news_budget.floor()) // A rounded stage must not steal half a dp from the minimum card.
        } else {
            art_budget
        };
        let art_h = (ui.ro().h * 0.28).clamp(210.0, (iw * 1.18).max(210.0))
            .min(art_budget.max(MIN_STAGE)).round();
        let name_y = sy + art_h + 16.0;
        let news_y = name_y + details_h + cape_h;
        // The announcement shows whole or not at all; the bell has it too.
        let news_h = if show_news { (HEADER + h - news_y - NEWS_CHROME).min(164.0) } else { 0.0 };
        // The room for the name beside it. A language with long words for it gets the short label.
        let wide = |label: &str| ui.ro().measure(Face::SemiBold, 14.0, label) + 48.0;
        let edit_label = if wide(tr("Edit skin")) > iw * 0.55 { tr("Edit") } else { tr("Edit skin") };
        let edit_w = wide(edit_label).min(iw * 0.55).round();
        let slots = account.as_ref().map(|a| self.backend.skin_slots(a)).unwrap_or_default();
        let can_cycle = slots.iter().flatten().count() > 1;
        let skin = self.skin_pick.as_ref().filter(|_| arm_controls).map(|pick| (pick.skin.clone(), self.skin_slim))
            .or_else(|| slots[self.skin_slot].as_ref().map(|slot| (slot.skin.clone(), slot.slim)))
            .or_else(|| account.as_ref().and_then(|a| self.backend.player_skin(a)));
        let model_slim = if arm_controls && self.skin_slim_edited { self.skin_slim } else { skin.as_ref().is_some_and(|s| s.1) };
        if self.library.layout.get().is_some() {
            self.panel_model.set(Some((ix + 34.0, sy, iw - 68.0, art_h)));
        }
        let (px, py) = ui.ro().cursor;
        let reveal = self.control_reveal(1, (x..x + w).contains(&px) && (HEADER..HEADER + h).contains(&py));
        if let Some(p) = ui.paint() {
            p.rounded(x, HEADER, w, h, CORNER, palette::page());
            p.text_line(
                Face::SemiBold,
                16.0,
                54.0,
                ix + 1.0 + 24.0 * reveal,
                HEADER + 4.0,
                palette::text(),
                &truncate_to_fit(p, Face::SemiBold, 16.0, tr("Your skin"), iw - 76.0),
            );
            let cx = ix + iw * 0.5;
            let cy = sy + art_h * 0.5;
            preview_stage(p, ix, sy, iw, art_h);
            let cape = match &capes {
                super::CapeState::Ready(all) => all
                    .iter()
                    .find(|c| c.active)
                    .and_then(|c| self.backend.cape_art(&c.id)),
                _ => None,
            };
            let pixels: &[u8] = skin.as_ref().map(|(pixels, _)| pixels.as_ref()).unwrap_or_else(|| preview_mannequin());
            draw_skin_3d(
                p,
                cx,
                cy,
                (art_h / 39.0).min(iw / 27.0),
                pixels,
                model_slim,
                self.skin_yaw,
                self.skin_pitch,
                cape.as_ref(),
            );
            let display = if skin.is_none() {
                tr("Preview").to_owned()
            } else {
                self.preview_name(account, can_cycle)
            };
            let room = iw - edit_w - 8.0;
            let size = p.fit(Face::SemiBold, 24.0, &display, room).max(16.0);
            let name = truncate_to_fit(p, Face::SemiBold, size, &display, room);
            p.text_line(Face::SemiBold, size, 32.0, ix, name_y, palette::text(), &name);
            if !arm_controls {
                let kind = if model_slim { tr("Slim") } else { tr("Classic") };
                p.text_line(Face::Regular, 14.0, 20.0, ix, name_y + 33.0, palette::muted(), kind);
            }
            if news_h >= MIN_NEWS {
                p.rounded(ix, news_y, iw, 1.0, 0.0, palette::border());
                p.text_line(
                    Face::SemiBold,
                    16.0,
                    44.0,
                    ix,
                    news_y,
                    palette::text(),
                    tr("Announcements"),
                );
            }
        }
        let mark = super::motion::mark(ui);
        tool(ui, hits, ButtonId::ToggleWardrobe, ix - 12.0, HEADER + 11.0, 40.0);
        super::motion::shape(ui, mark, ((reveal - 0.65) / 0.35).clamp(0.0, 1.0), 0.0, 0.0, 1.0, 0.0, 0.0);
        // Keep the diagonal full-page expand affordance discoverable without hover.
        tool(ui, hits, ButtonId::Desktop(Command::ExpandWardrobe), ix + iw - 34.0, HEADER + 13.0, 36.0);
        for right in [false, true] {
            if !can_cycle { break; }
            let hit = HitRect {
                id: ButtonId::CycleSkin(right),
                x: if right { ix + iw - 34.0 } else { ix },
                y: sy + (art_h - 44.0) * 0.5,
                w: 34.0,
                h: 44.0,
            };
            if let Some(p) = ui.paint() {
                draw_icon_chevron_x(
                    p,
                    hit.x + 17.0,
                    hit.y + 22.0,
                    16.0,
                    if hit.contains(p.cursor) {
                        palette::text()
                    } else {
                        palette::value()
                    },
                    !right,
                );
            }
            hits.push(hit);
        }
        let edit = HitRect {
            id: ButtonId::EditSkin,
            x: ix + iw - edit_w,
            y: name_y,
            w: edit_w,
            h: 32.0,
        };
        if let Some(p) = ui.paint() {
            let line = if edit.contains(p.cursor) { palette::text() } else { color::hex(0x7f7f7f, 255) };
            p.border(edit.x, edit.y, edit.w, edit.h, 16.0, line);
            super::widgets::draw_icon_pencil(p, edit.x + 20.0, edit.y + 16.0, 16.0, palette::text());
            let label = truncate_to_fit(p, Face::SemiBold, 14.0, edit_label, edit_w - 46.0);
            p.text_line(Face::SemiBold, 14.0, edit.h, edit.x + 34.0, edit.y, palette::text(), &label);
        }
        hits.push(edit);
        if arm_controls {
            super::widgets::draw_segmented(ui, hits, ix, name_y + 44.0, iw, 32.0,
                &[(Some(ButtonId::SkinArms(false)), tr("Classic")), (Some(ButtonId::SkinArms(true)), tr("Slim"))],
                usize::from(model_slim), true);
        }
        if microsoft {
            self.draw_cape_control(
                ui,
                hits,
                ix,
                name_y + details_h,
                iw,
                32.0,
                if strip { 54.0 } else { 0.0 },
                &capes,
            );
        }
        if news_h >= MIN_NEWS {
            self.desktop_news(ui, hits, ix, news_y + 44.0, iw, news_h);
        }
    }
}

/// Shared PC wardrobe stage. Lift the neutral backdrop behind dark skins; the texture itself
/// is never tinted. Keep the roster images, drag rotation and Reset view independent of lighting.
fn preview_stage(p: &mut Ui, x: f32, y: f32, w: f32, h: f32) {
    fade(p, x, y, w, h, CORNER, color::hex(0x48474f, 255), color::hex(0x27272d, 255), false);
    let floor = w.min(h) * 0.36;
    p.rounded(x + (w - floor) * 0.5, y + h * 0.90, floor, 5.0, 2.5, color::hex(0x000000, 62));
}

/// Blend two packed colours channel by channel, `t` of the way from `a` to `b`.
pub(super) fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    let mix = |shift: u32| {
        let lo = ((a >> shift) & 255) as f32;
        let hi = ((b >> shift) & 255) as f32;
        ((lo + (hi - lo) * t).round() as u32) << shift
    };
    mix(0) | mix(8) | mix(16) | mix(24)
}

/// Shade the vertices drawn since `start` by how far along `from..from + len` each lies.
fn shade(p: &mut Ui, start: usize, from: f32, len: f32, horizontal: bool, at: impl Fn(f32) -> u32) {
    let k = p.batch.scale / p.density;
    for v in &mut p.batch.vertices[start..] {
        let t = if horizontal {
            (v.pos[0] * k - from) / len
        } else {
            (v.pos[1] * k - from) / len
        }
        .clamp(0.0, 1.0);
        v.color = at(t);
    }
}

/// Shade the existing rounded geometry per vertex, including the antialiased corners.
pub(super) fn fade(
    p: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    a: u32,
    b: u32,
    horizontal: bool,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let start = p.batch.vertices.len();
    p.rounded(x, y, w, h, r, 0xffffffff);
    let (from, len) = if horizontal { (x, w) } else { (y, h) };
    shade(p, start, from, len, horizontal, |t| lerp_color(a, b, t));
}

/// A profile's hero: a vertical gradient from `tint` lightened 12% to darkened 40% at 58%, and on
/// to a seam colour (the dark 53% over `page`) at the bottom. Its
/// top corners take `radius`; the bottom is square. Returns the seam: the fade below the hero
/// starts from it and ends in `page`. The first `cut` of it are above the page's edge: the
/// rounded corners start below them.
#[allow(clippy::too_many_arguments)]
pub(super) fn hero_gradient(p: &mut Ui, x: f32, y: f32, w: f32, h: f32, tint: u32, radius: f32, page: u32, cut: f32) -> u32 {
    let light = palette::mix(color::hex(0xffffff, 255), tint, 0.12);
    let dark = palette::mix(color::hex(0x000000, 255), tint, 0.40);
    let seam = palette::mix(dark, page, 0.53);
    let start = p.batch.vertices.len();
    p.rounded(x, y + cut, w, h - cut, radius, 0xffffffff);
    if radius > 0.0 {
        // The rounded shape's bottom corners are square again.
        p.rounded(x, y + h - radius, w, radius, 0.0, 0xffffffff);
    }
    shade(p, start, y, h, false, |t| {
        if t < 0.58 {
            lerp_color(light, dark, t / 0.58)
        } else {
            lerp_color(dark, seam, (t - 0.58) / 0.42)
        }
    });
    seam
}

/// Keep the illustrated background on the existing Home route only.
#[allow(clippy::too_many_arguments)]
pub(super) fn landscape(p: &mut Ui, x: f32, y: f32, w: f32, h: f32, tint: u32, radius: f32, page: u32, cut: f32) -> u32 {
    let seam = hero_gradient(p, x, y, w, h, tint, radius, page, cut);
    let ink = color::hex(0x100e20, 85);
    for i in 0..40 {
        let u = ((i * 73 + 29) % 101) as f32 / 101.0;
        let v = ((i * 37 + 13) % 97) as f32 / 97.0;
        p.rounded(
            x + w * (0.32 + u * 0.65),
            y + h * (0.04 + 0.64 * v),
            1.8,
            1.8,
            0.0,
            color::hex(0xffffff, 54),
        );
    }
    for i in 0..96 {
        let t = i as f32 / 96.0;
        let step = w * 0.42 / 96.0;
        let tx = x + w * 0.58 + i as f32 * step;
        let rise = h * (0.36 * t * t + 0.07 * (t * 18.0).sin().abs() * t + 0.08 * t);
        p.rounded(tx, y + h - rise, step, rise, 0.0, ink);
        if i % 3 == 0 {
            let size = h * (0.04 + ((i * 23) % 19) as f32 * 0.007) * t;
            for j in 0..4 {
                let tw = (j + 1) as f32 * step * 0.38;
                p.rounded(
                    tx - tw * 0.5,
                    y + h - rise - size + size * 0.24 * j as f32,
                    tw,
                    size * 0.29,
                    0.0,
                    ink,
                );
            }
        }
    }
    // The silhouette's base melts into the seam, so the hero's bottom edge is one colour.
    fade(
        p,
        x,
        y + h * 0.7,
        w,
        h * 0.3,
        0.0,
        color::with_alpha(seam, 0.0),
        seam,
        false,
    );
    seam
}

/// Spotify's 32dp resting Play sits 48dp center-to-center from its neighbours.
/// Follow the same animated width, retaining 16dp between adjacent hit boxes.
pub(super) fn transport_arrow_offset(play_width: f32) -> f32 { play_width * 0.5 + 32.0 }

/// A small button in the bottom bar, coloured while its page is open. Under the mouse it returns its
/// name and middle.
fn bar_icon(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, id: ButtonId, cx: f32, cy: f32, name: &str, open: bool,
) -> Option<(String, f32, f32)> {
    let hit = HitRect { id, x: cx - 16.0, y: cy - 16.0, w: 32.0, h: 32.0 };
    let hover = hit.contains(ui.ro().cursor);
    if let Some(p) = ui.paint() {
        icon(p, id, cx, cy, 16.0, if open { palette::accent() } else if hover { palette::text() } else { palette::value() });
    }
    hits.push(hit);
    hover.then(|| (name.to_owned(), cx, cy))
}

/// The compact Create affordance has the same visible feedback as its neighbours. Keep the
/// wide labeled pill's name and the open menu free of redundant or misleading tooltips.
pub(super) fn profile_create_feedback(wide: bool, hovered: bool, focused: bool, open: bool) -> (bool, bool, bool) {
    let active = hovered || focused;
    (active, wide || active, !wide && active && !open)
}

/// The name of the bar's button under the mouse, over the page that is drawn after the bar.
pub(super) fn bar_name(p: &mut Ui, (name, cx, cy): &(String, f32, f32)) {
    let name = truncate_to_fit(p, Face::Regular, 14.0, name, 240.0);
    let w = p.measure(Face::Regular, 14.0, &name) + 16.0;
    let (x, y) = ((cx - w * 0.5).clamp(8.0, p.w - w - 8.0).round(), cy - 52.0);
    p.shadow(x, y + 4.0, w, 28.0, 4.0, 12.0, 128);
    p.rounded(x, y, w, 28.0, 4.0, color::hex(super::desktop_menu::DIALOG, 255));
    p.text_line(Face::Regular, 14.0, 28.0, x + 8.0, y, palette::text(), &name);
}

/// A line of facts without the last ones that don't fit whole.
pub(super) fn whole_parts(p: &Ui, face: Face, size: f32, mut line: String, room: f32) -> String {
    while p.measure(face, size, &line) > room && let Some(cut) = line.rfind(" ·") {
        line.truncate(line[..cut].trim_end().len());
    }
    line
}

/// Hours only when there are any.
fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h:02}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

fn transport_track_width(window_room: f32) -> f32 {
    (window_room * 0.32).min(605.0).round()
}

fn transfer_eta(progress: &crate::launcher_backend::Progress) -> Option<u64> {
    use crate::launcher_backend::Stage;
    if progress.stage != Stage::Download || progress.total == 0 || progress.done >= progress.total || progress.bytes_per_second == 0 || progress.note.is_some() {
        return None;
    }
    Some((progress.total - progress.done).div_ceil(progress.bytes_per_second))
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    #[test]
    fn track_and_duration_use_one_geometry_and_real_data() {
        assert_eq!(transport_track_width(768.0), 246.0);
        assert_eq!(transport_track_width(1408.0), 451.0);
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(62), "01:02");
        assert_eq!(clock(3662), "01:01:02");
        let mut progress = crate::launcher_backend::Progress {
            stage: crate::launcher_backend::Stage::Download, done: 38, total: 100,
            bytes_per_second: 1, note: None,
        };
        assert_eq!(transfer_eta(&progress), Some(62));
        progress.bytes_per_second = 0;
        assert_eq!(transfer_eta(&progress), None);
        progress.bytes_per_second = 1;
        progress.stage = crate::launcher_backend::Stage::Verify;
        assert_eq!(transfer_eta(&progress), None);
        progress.stage = crate::launcher_backend::Stage::Download;
        progress.note = Some("Retrying".to_owned());
        assert_eq!(transfer_eta(&progress), None);
    }
}


#[cfg(test)]
mod preparing_geometry_tests {
    use super::*;

    #[test]
    fn preparing_cover_and_cards_follow_the_artwork_without_a_viewport_gap() {
        // Native fixture window 1440×900, 24dp page insets and 88dp footer.
        let g = preparation_layout(1376.0, 748.0, 3, false);
        assert_eq!(g.art, 590.0);
        assert_eq!(g.cards_at - (PREP_INSET + g.art), PREP_GAP);
        assert_eq!(g.width, 1024.0);
        assert!(g.split);
        assert!((g.steps_w + g.mods_w + 16.0 - g.width).abs() < 0.01);
        assert_eq!(g.steps_h, g.mods_h);
        let scrolled_y = g.cards_at - (g.content - 748.0);
        assert!((PREP_INSET..=160.0).contains(&scrolled_y));
    }

    #[test]
    fn compact_preparing_stacks_and_scrolls_every_row_including_failures() {
        let g = preparation_layout(736.0, 448.0, 3, false);
        assert!(!g.split);
        assert!(g.art <= g.width && g.art >= 280.0);
        assert_eq!(g.steps_w, g.width);
        assert_eq!(g.mods_w, g.width);
        assert!(g.content >= g.cards_at + g.steps_h + 16.0 + g.mods_h + 24.0);
        assert_eq!(g.cards_at - PREP_INSET - g.art, PREP_GAP);
        let failed = preparation_layout(736.0, 448.0, 12, true);
        assert_eq!(failed.cards_at, g.cards_at + 32.0);
        assert!(failed.mods_h >= 68.0 + 12.0 * PREP_MOD_ROW);
    }
}


#[cfg(test)]
mod wardrobe_peek_geometry_tests {
    use super::*;

    #[test]
    fn hover_reveals_open_panes_leading_edge_at_the_actual_open_width() {
        for width in [800.0, 1200.0, 1440.0, 1920.0] {
            let widths = [Some(382.0), Some(420.0)];
            let closed = Desktop::new(width, 720.0, false, false, true, widths);
            let opened = Desktop::new(width, 720.0, false, false, false, widths);
            let leading = closed.right_x() - PEEK;
            let ghost = wardrobe_ghost_layout(closed, opened, leading);
            assert_eq!(ghost.right_x(), leading);
            assert_eq!(ghost.right, opened.right.max(super::super::shell::PANEL.0));
            // Do not mutate the centre/sidebar geometry or register live pane input.
            assert_eq!((ghost.library, ghost.detail), (closed.library, closed.detail));
        }
    }
}
