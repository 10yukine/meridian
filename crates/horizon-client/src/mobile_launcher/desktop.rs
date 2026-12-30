//! Desktop library, profile header and wardrobe. All sizes are display-independent.
use super::desktop_menu::{Command, LibraryOrder, Menu};
use super::shell::{Desktop, GAP, HEADER};
use super::widgets::{
    Canvas, HitRect, Tone, account_short, clip_list, draw_button, draw_icon_check,
    draw_icon_chevron_x, draw_icon_search, draw_icon_settings, draw_icon_skins, draw_north_star_badge, draw_skin_3d,
    draw_turntable_glow, palette, tabler, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{Account, Profile, Setup, VANILLA, i18n::tr};
use crate::ui_theme::{Face, Ui, color};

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
        .min(width as f32 / 1024.0)
        .min(height as f32 / 576.0)
        .max(1.0)
}

/// How much larger a phone's launcher draws for the font size set on the phone, as far as its
/// pages still fit: they are laid out for a short side of 360 dp and up.
pub fn text_scale(font: f32, short_side: f32) -> f32 {
    font.min(short_side / 360.0).max(1.0)
}

#[derive(Default)]
pub(super) struct LibraryView {
    pub reveal: [std::cell::Cell<Option<(bool, f32, std::time::Instant)>>; 2],
    pub collapsed: bool,
    pub hidden: bool,
    pub widths: [Option<f32>; 2],
    pub layout: std::cell::Cell<Option<Desktop>>,
    pub drag: Option<usize>,
    pub menu_bounds: std::cell::Cell<Option<(f32, f32, f32, f32)>>,
    pub menu_anchor: (f32, f32),
    pub filter: usize,
    pub order: LibraryOrder,
    pub recent: Vec<String>,
    pub search_open: bool,
    pub search_focused: bool,
    pub query: String,
    pub menu: Option<Menu>,
    pub profile_overview: bool,
    pub model_focused: bool,
    pub offset: usize,
    pub bounds: std::cell::Cell<Option<(f32, f32, f32, f32, usize)>>,
}

impl LibraryView {
    /// The profile's place among the recently played ones; those never played come last.
    pub(super) fn recent_rank(&self, id: &str) -> usize {
        self.recent.iter().position(|recent| recent == id).unwrap_or(usize::MAX)
    }
}

/// Where and how big one library list is (see [`MobileLauncher::draw_library_list`]).
#[derive(Clone, Copy)]
pub(super) struct LibraryList {
    /// The phone's Profiles page, not the desktop sidebar.
    pub phone: bool,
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
    let paths: &[&str] = match id {
        ButtonId::Desktop(Command::ExpandWardrobe) => &["M4 10 V4 H10 M14 4 H20 V10 M20 14 V20 H14 M10 20 H4 V14"],
        ButtonId::Desktop(Command::Dismiss) => &["M6 6 L18 18 M18 6 L6 18"],
        ButtonId::Desktop(Command::Profile) => &["M8 8 A4 4 0 1 0 16 8 A4 4 0 1 0 8 8 M4 21 V19 Q4 15 12 15 Q20 15 20 19 V21"],
        ButtonId::OpenAccountSwitcher => &["M5 8 A3 3 0 1 0 11 8 A3 3 0 1 0 5 8 M2 20 V18 Q2 14 8 14 Q14 14 14 18 V20 M14 5 Q20 8 14 11 M17 14 Q22 15 22 20"],
        ButtonId::OpenHealthModal => &["M2 12 H7 L10 4 L14 20 L17 12 H22"],
        ButtonId::Desktop(Command::SignOut) | ButtonId::RemoveAccount(_) => &["M10 4 H4 V20 H10 M10 12 H21 M17 8 L21 12 L17 16"],
        ButtonId::Desktop(Command::Discord) => &["M4 5 H20 V17 H10 L5 21 V17 H4 Z M8 11 H9 M15 11 H16"],
        ButtonId::Desktop(Command::NewProfile) => &["M5 12 H19 M12 5 V19"],
        ButtonId::Desktop(Command::EditProfile) => return super::widgets::draw_icon_pencil(p, cx, cy, size, ink),
        ButtonId::DeleteTabProfile => &["M4 7 H20 M9 7 V4 H15 V7 M6 7 L7 20 H17 L18 7 M10 10 V17 M14 10 V17"],
        ButtonId::ToggleProfileSearch => return draw_icon_search(p, cx, cy, size, ink, false),
        ButtonId::CycleSkin(false) => &["M15 5 L8 12 L15 19"],
        ButtonId::CycleSkin(true) => &["M9 5 L16 12 L9 19"],
        ButtonId::CloseWardrobe | ButtonId::CancelAddAccount => &["M6 6 L18 18 M18 6 L6 18"],
        ButtonId::ToggleLibrary => &["M3 4 H21 V20 H3 Z M9 4 V20 M16 9 L13 12 L16 15"],
        ButtonId::ToggleWardrobe => &["M3 4 H21 V20 H3 Z M15 4 V20 M8 9 L11 12 L8 15"],
        ButtonId::CancelOffline | ButtonId::CancelEly | ButtonId::CancelSignIn | ButtonId::SettingsBack | ButtonId::DesktopHistory(false) => &["M15 5 L8 12 L15 19"],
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
        ButtonId::Desktop(Command::Website) => &["M12 2 A10 10 0 1 0 12 22 A10 10 0 1 0 12 2 M2 12 H22 M12 2 C6 8 6 16 12 22 C18 16 18 8 12 2"],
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
        let size = if id == ButtonId::OpenPhoneInstalledFromToolbar { 26.0 } else { 18.0 };
        icon(p, id, x + d * 0.5, y + d * 0.5, size, palette::body());
    }
    hits.push(hit);
}

impl MobileLauncher {
    // Resume from the current position if the pointer crosses the panel edge mid-slide.
    fn header_reveal(&self, side: usize, hovered: bool) -> f32 {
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

    pub(super) fn draw_desktop(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        layout: Desktop,
        account: &Option<Account>,
        profiles: &[Profile],
        setup: &Setup,
        turn: f32,
        _success: u32,
        _danger: u32,
    ) {
        let (x, w, h) = (layout.left, layout.library, layout.height);
        if let Some(p) = ui.paint()
            && let Some(edge) = layout.divider(p.cursor)
        {
            let dx = if edge == 0 {
                x + w
            } else {
                layout.right_x() - GAP
            };
            p.rounded(
                dx + 3.0,
                HEADER + 10.0,
                2.0,
                h - 20.0,
                1.0,
                palette::muted(),
            );
        }
        let end = ui.ro().w - x;
        let bottom = HEADER + h;
        let compact = w < 100.0;
        let (px, py) = ui.ro().cursor;
        let over = (x..x + w).contains(&px) && (HEADER..bottom).contains(&py);
        let reveal = self.header_reveal(0, !compact && over);
        let left = x + w + GAP;
        let base = color::hex(0x141416, 255);
        if let Some(p) = ui.paint() {
            p.rounded(x, HEADER, w, h, 11.0, base);
            p.rounded(left, HEADER, layout.detail, h, 11.0, base);
            draw_north_star_badge(p, x + if compact { (w - 36.0) * 0.5 } else { 13.0 }, 17.0, 36.0);
            if !compact {
                p.text_line(
                    Face::SemiBold,
                    22.0,
                    HEADER,
                    x + 49.0,
                    0.0,
                    palette::text(),
                    "Meridian",
                );
            }
        }
        hits.push(HitRect {
            id: ButtonId::Desktop(Command::Detail),
            x,
            y: 8.0,
            w: 144.0,
            h: 54.0,
        });
        // Head only: a 36 dp circle, never a name or chevron.
        let aw = 36.0;
        let ax = end - aw - 8.0;
        self.draw_account_button(ui, hits, ax, 14.0, aw, aw, account, turn);
        #[cfg(windows)]
        let restart = self.desktop_update.ready()
            && !matches!(setup, Setup::Running(_) | Setup::Failed { .. });
        #[cfg(not(windows))]
        let restart = false;
        let limit = if restart {
            draw_button(
                ui,
                hits,
                ButtonId::OpenUpdates,
                ax - 158.0,
                16.0,
                148.0,
                38.0,
                Tone::Primary,
                tr("Restart to update"),
            );
            ax - 166.0
        } else {
            tool(ui, hits, ButtonId::Desktop(Command::Website), ax - 44.0, 12.0, 40.0);
            tool(ui, hits, ButtonId::Desktop(Command::News), ax - 86.0, 12.0, 40.0);
            ax - 94.0
        };
        let mut left = 157.0;
        if limit - left >= 320.0 && self.route != super::Route::AccountSwitcher {
            for (forward, enabled) in [
                (false, self.history_pos > 0),
                (true, self.history_pos < self.history.len()),
            ] {
                let id = ButtonId::DesktopHistory(forward);
                if let Some(p) = ui.paint() {
                    p.rounded(left, 16.0, 32.0, 32.0, 16.0, palette::surface());
                }
                if enabled {
                    tool(ui, hits, id, left, 16.0, 32.0);
                } else if let Some(p) = ui.paint() {
                    icon(p, id, left + 16.0, 32.0, 18.0, color::hex(0xffffff, 75));
                }
                left += 36.0;
            }
            left += 8.0;
        }
        let sw = 480.0_f32.min(limit - left - 50.0);
        if sw >= 42.0 {
            let sx =
                ((ui.ro().w - sw + 50.0) * 0.5).clamp(left + 50.0, (limit - sw).max(left + 50.0));
            if let Some(p) = ui.paint() {
                p.rounded(
                    sx - 50.0,
                    11.0,
                    42.0,
                    42.0,
                    21.0,
                    if self.desktop_feed && self.route == super::Route::Home {
                        palette::surface_hover()
                    } else {
                        palette::surface()
                    },
                );
            }
            tool(ui, hits, ButtonId::GoHome, sx - 50.0, 11.0, 42.0);
            if self.route == super::Route::Mods && self.browsing {
                self.browse_input(ui, hits, sx, 11.0, sw);
            } else {
                let search = HitRect {
                    id: ButtonId::SearchLibrary,
                    x: sx,
                    y: 11.0,
                    w: sw,
                    h: 42.0,
                };
                if let Some(p) = ui.paint() {
                    p.rounded(
                        sx,
                        11.0,
                        sw,
                        42.0,
                        21.0,
                        if search.contains(p.cursor) {
                            palette::surface_hover()
                        } else {
                            color::hex(0x202023, 255)
                        },
                    );
                    draw_icon_search(p, sx + 23.0, 32.0, 18.0, palette::body(), false);
                    if sw > 85.0 {
                        let hint = truncate_to_fit(
                            p,
                            Face::Regular, 15.0,
                            tr("What do you want to play?"),
                            sw - 54.0,
                        );
                        p.text_line(
                            Face::Regular, 15.0,
                            42.0,
                            sx + 46.0,
                            11.0,
                            palette::body(),
                            &hint,
                        );
                    }
                }
                hits.push(search);
            }
        }
        let footer = if compact || layout.right == 0.0 {
            132.0
        } else {
            126.0
        };
        let small = h < 425.0;
        for (id, label, ry) in [
            (ButtonId::OpenMods, tr("Profiles"), HEADER + 14.0),
            (ButtonId::OpenLog, tr("Game log"), bottom - footer + 3.0),
            (
                ButtonId::OpenSettings,
                tr("Settings"),
                bottom - footer + 43.0,
            ),
            (ButtonId::OpenSkins, tr("Skins"), bottom - 44.0),
        ] {
            if id == ButtonId::OpenSkins && layout.right > 0.0 {
                continue;
            }
            let add = id == ButtonId::OpenMods && !compact;
            let create = if w >= 250.0 { 86.0 } else { 32.0 };
            let row = HitRect {
                id: if id == ButtonId::OpenMods { ButtonId::ToggleLibrary } else { id },
                x: x + if add { 48.0 } else { 6.0 },
                y: ry,
                w: w - if add { create + 62.0 } else { 12.0 },
                h: 40.0,
            };
            if let Some(p) = ui.paint() {
                if !add && row.contains(p.cursor) {
                    p.rounded(row.x, ry, row.w, row.h, 7.0, palette::surface_hover());
                }
                let cx = if compact { x + w * 0.5 } else { x + 32.0 };
                if !add {
                    icon(p, id, cx, ry + 20.0, 20.0, palette::body());
                }
                if !compact {
                    let shift = if add { 36.0 - 44.0 * reveal } else { 0.0 };
                    let sz = if add { 16.0 } else { 14.0 };
                    let label = truncate_to_fit(p, Face::SemiBold, sz, label, row.w - if add { 6.0 } else { 50.0 });
                    p.text_line(
                        Face::SemiBold,
                        sz,
                        40.0,
                        x + 52.0 - shift,
                        ry,
                        palette::text(),
                        &label,
                    );
                }
            }
            hits.push(row);
            if add {
                let mark = super::motion::mark(ui);
                tool(ui, hits, ButtonId::ToggleLibrary, x + 8.0, ry, 40.0);
                super::motion::shape(ui, mark, ((reveal - 0.65) / 0.35).clamp(0.0, 1.0), 0.0, 0.0, 1.0, 0.0, 0.0);
                let button = HitRect {
                    id: ButtonId::Desktop(Command::NewProfile),
                    x: x + w - create - 14.0,
                    y: ry + 2.0,
                    w: create,
                    h: 32.0,
                };
                if let Some(p) = ui.paint() {
                    let bg = if button.contains(p.cursor) { palette::surface_hover() } else { color::hex(0x232328, 255) };
                    p.rounded(button.x, button.y, create, 32.0, 16.0, bg);
                    icon(p, button.id, button.x + 16.0, button.y + 16.0, 16.0, palette::text());
                    if create > 32.0 {
                        let label = truncate_to_fit(p, Face::SemiBold, 13.0, tr("Create"), create - 34.0);
                        p.text_line(Face::SemiBold, 13.0, 32.0, button.x + 28.0, button.y, palette::text(), &label);
                    }
                }
                hits.push(button);
            }
        }
        if let Some(p) = ui.paint() {
            p.rounded(
                x + 14.0,
                bottom - footer - 4.0,
                w - 28.0,
                1.0,
                0.0,
                palette::border(),
            );
            if layout.right > 0.0 && !compact {
                let v = format!(
                    "Meridian {}  ·  Built on Horizon",
                    crate::launcher_backend::VERSION
                );
                let label = truncate_to_fit(p, Face::Regular, 10.0, &v, w - 26.0);
                p.text_line(
                    Face::Regular,
                    10.0,
                    34.0,
                    x + 15.0,
                    bottom - 40.0,
                    palette::muted(),
                    &label,
                );
            }
        }
        let list = LibraryList {
            phone: false,
            x,
            w,
            top: HEADER + 58.0,
            bottom: bottom - footer - 6.0,
            compact,
            filters: !compact && !small,
            row_h: if h >= 590.0 { 66.0 } else { 55.0 },
        };
        self.draw_library_list(ui, hits, profiles, list);
        if layout.right > 0.0 {
            self.wardrobe(ui, hits, layout, account);
        } else if layout.reopen {
            let edge = HitRect { id: ButtonId::ToggleWardrobe, x: layout.right_x(), y: HEADER, w: 38.0, h };
            if let Some(p) = ui.paint() {
                let bg = if edge.contains(p.cursor) { palette::surface_hover() } else { base };
                p.rounded(edge.x, HEADER, edge.w, h, 11.0, bg);
                icon(p, ButtonId::DesktopHistory(false), edge.x + 19.0, HEADER + h * 0.5, 20.0, palette::body());
            }
            hits.push(edge);
        }
    }

    /// The library list: filter pills, the sort row and one row per profile. The desktop sidebar
    /// and the phone Profiles page both draw it; `phone` picks the sizes that differ.
    pub(super) fn draw_library_list(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        profiles: &[Profile],
        list: LibraryList,
    ) {
        let LibraryList {
            phone,
            x,
            w,
            bottom,
            compact,
            filters,
            row_h,
            ..
        } = list;
        let views = phone && !self.library.search_open
            && self.android_profiles_views(ui.ro().w, ui.ro().h) && w >= 180.0;
        let touch_library = views && filters && ui.ro().w < 600.0;
        let grid = views.then(|| super::phone_profiles::Grid::new(w));
        let show_grid = grid.is_some() && self.phone_profiles_mode.grid;
        if phone {
            self.phone_profiles_mode.measured.set(grid);
        }
        let row_h = if views { super::phone_profiles::LIST_ROW } else { row_h };
        // Preserve the compact viewport, and leave dedicated Search results alone.
        let library_rhythm = views && filters && bottom - list.top >= 180.0;
        let mut top = list.top - if library_rhythm { 3.0 } else { 0.0 };
        if filters {
            // On a short keyboard-lifted phone, keep the field and first result in view.
            if !phone || !self.library.search_open || bottom - top >= 140.0 {
                let labels = ["All", "Pinned", "Modded", "Vanilla"];
                // Phone: a pill is as wide as its label; desktop: a fixed share of the column.
                let widths: [f32; 4] = if phone {
                    let wide = labels.map(|s| ui.ro().measure(Face::Medium, 13.0, tr(s)) + 32.0);
                    let k = ((w - 3.0 * 8.0) / wide.iter().sum::<f32>()).min(1.0);
                    wide.map(|v| (v * k).floor())
                } else {
                    [0.15, 0.26, 0.31, 0.28].map(|share| ((w - 32.0) * share).floor())
                };
                // Phone: 32 dp pills in 44 dp targets from the content edge, 8 dp apart.
                let (start, gap, inset, hit_h, pill_h, sz) = if phone {
                    (x, 8.0, 0.0, 44.0, 32.0, 13.0)
                } else {
                    (x + 10.0, 4.0, 5.0, 28.0, 28.0, if w < 230.0 { 10.0 } else { 11.0 })
                };
                let mut fx = start;
                for (i, label) in labels.iter().enumerate() {
                    let fw = widths[i];
                    let hit = HitRect {
                        id: ButtonId::FilterProfiles(i),
                        x: fx,
                        y: top + inset,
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
                            if active && phone {
                                palette::accent()
                            } else if active {
                                color::hex(0xffffff, 255)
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
                    fx += fw + gap;
                }
                top += if phone { 44.0 } else { 42.0 };
            }
            if self.library.search_open {
                let edge = if phone { 0.0 } else { 10.0 };
                let width = w - if phone { 0.0 } else { 62.0 };
                let query = &self.library.query;
                super::widgets::draw_input_pill(
                    ui, hits, ButtonId::FocusProfileSearch, x + edge, top + 2.0, width,
                    if phone { 42.0 } else { 36.0 }, "", query, self.library.search_focused,
                );
                if query.is_empty() && let Some(p) = ui.paint() {
                    let hint = truncate_to_fit(p, Face::Regular, 13.0, tr("Find a profile"), width - 32.0);
                    p.text_line(Face::Regular, 13.0, if phone { 42.0 } else { 36.0 },
                        x + edge + 18.0, top + 2.0, palette::muted(), &hint);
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
                let sort = if phone {
                    let tw = ui.ro().measure(Face::Medium, 13.0, text);
                    HitRect {
                        id: ButtonId::LibrarySort,
                        x,
                        y: top,
                        w: (tw + 44.0).min(w),
                        h: 44.0,
                    }
                } else {
                    HitRect {
                        id: ButtonId::LibrarySort,
                        x: x + 12.0,
                        y: top,
                        w: w - 60.0,
                        h: 40.0,
                    }
                };
                if let Some(p) = ui.paint() {
                    let label = truncate_to_fit(p, Face::Medium, 13.0, text, sort.w - 36.0);
                    let tw = p.measure(Face::Medium, 13.0, &label);
                    let (lx, ix, ink) = if phone {
                        (x, x + tw + 14.0, color::hex(0xbcbac5, 255))
                    } else {
                        (x + 20.0, x + tw + 35.0, palette::body())
                    };
                    p.text_line(Face::Medium, 13.0, sort.h, lx, top, ink, &label);
                    if phone {
                        // The reference uses descending lines and a down arrow after the label.
                        tabler(
                            p, ix, top + sort.h * 0.5, 16.0,
                            &["M3 6 H14 M3 11 H11 M3 16 H8 M18 5 V20 M14 16 L18 20 L22 16"],
                            ink,
                        );
                    } else {
                        icon(p, sort.id, ix, top + sort.h * 0.5, 16.0, palette::muted());
                    }
                }
                hits.push(sort);
            }
            if !phone {
                tool(ui, hits, ButtonId::ToggleProfileSearch, x + w - 48.0, top + 2.0, 36.0);
            }
            top += if library_rhythm { 45.75 } else { 44.0 };
        }
        let selected = self.backend.selected_profile();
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
        // Desktop turns whole rows with the wheel; the phone scrolls by the pixel (the page's
        // `feed_scroll`) and clips the rows to the viewport.
        let (rows, first, shift) = if phone {
            let limit = (items.len() as f32 * row_h - viewport).max(0.0);
            self.feed_limit.set(limit);
            (items.len(), 0, self.feed_scroll.get().min(limit))
        } else {
            let rows = (viewport / row_h).floor().max(0.0) as usize;
            let last = items.len().saturating_sub(rows);
            let first = self.library.offset.min(last);
            self.library
                .bounds
                .set(Some((x, top, w, rows as f32 * row_h, last)));
            (rows, first, 0.0)
        };
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        if items.is_empty()
            && let Some(p) = ui.paint()
        {
            let empty = if self.library.filter == 1 && query.is_empty() {
                tr("No pinned profiles")
            } else {
                tr("No matching profiles")
            };
            let edge = if phone { 0.0 } else { 14.0 };
            let fit = truncate_to_fit(p, Face::Medium, 12.0, empty, w - 2.0 * edge);
            p.text_line(
                Face::Medium,
                12.0,
                44.0,
                x + edge,
                top,
                palette::muted(),
                &fit,
            );
        }
        for (j, (i, profile)) in items.into_iter().skip(first).take(rows).enumerate() {
            let y = top + j as f32 * row_h - shift;
            if y + row_h <= top || y >= bottom {
                continue;
            }
            let row = if phone {
                HitRect {
                    id: ButtonId::SelectProfile(i),
                    x,
                    y,
                    w,
                    h: row_h,
                }
            } else {
                HitRect {
                    id: ButtonId::SelectProfile(i),
                    x: x + 6.0,
                    y,
                    w: w - if compact { 12.0 } else { 44.0 },
                    h: row_h - 2.0,
                }
            };
            let pin = HitRect {
                id: ButtonId::PinProfile(i),
                x: x + w - 38.0,
                y,
                w: 32.0,
                h: row.h,
            };
            let active = profile.id == selected;
            let pinned = self.pinned(&profile.id);
            if let Some(p) = ui.paint() {
                let hover = row.contains(p.cursor) || !phone && pin.contains(p.cursor);
                let sub = if self.backend.profile_kind(&profile.id).is_vanilla() {
                    format!("{} · Vanilla", profile.game)
                } else {
                    format!(
                        "{} · {}",
                        profile.game,
                        super::widgets::count_label(profile.mods, "mod", "mods")
                    )
                };
                if phone {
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
                } else {
                    if active || hover {
                        p.rounded(
                            x + 6.0,
                            y,
                            w - 12.0,
                            row.h,
                            8.0,
                            if active {
                                palette::row_active()
                            } else {
                                palette::surface_hover()
                            },
                        );
                    }
                    let art = if compact {
                        34.0
                    } else {
                        (row_h - 12.0).min(46.0)
                    };
                    self.draw_cover(
                        p,
                        &profile.id,
                        x + if compact { (w - art) * 0.5 } else { 17.0 },
                        y + (row.h - art) * 0.5,
                        art,
                    );
                    if !compact {
                        let tx = x + art + 26.0;
                        let tw = pin.x - tx;
                        let fit = truncate_to_fit(p, Face::SemiBold, 14.0, &profile.name, tw);
                        let sub = truncate_to_fit(p, Face::Regular, 11.5, &sub, tw);
                        let cy = y + row.h * 0.5;
                        p.text_line(
                            Face::SemiBold,
                            14.0,
                            21.0,
                            tx,
                            cy - 20.0,
                            if active {
                                palette::accent()
                            } else {
                                palette::text()
                            },
                            &fit,
                        );
                        p.text_line(
                            Face::Regular,
                            11.5,
                            18.0,
                            tx,
                            cy + 1.0,
                            palette::muted(),
                            &sub,
                        );
                        if pinned || hover {
                            icon(
                                p,
                                pin.id,
                                pin.x + 16.0,
                                cy,
                                16.0,
                                if pinned {
                                    palette::accent()
                                } else {
                                    palette::body()
                                },
                            );
                        } else if active {
                            draw_icon_check(p, pin.x + 16.0, cy, 14.0, palette::accent());
                        }
                    }
                }
            }
            hits.push(row);
            if !phone && !compact {
                hits.push(pin);
            }
        }
        if phone {
            clip_list(ui, hits, first_vertex, first_hit, x, top, w, viewport);
        }
    }

    pub(super) fn draw_session_bar(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        layout: Desktop,
        profiles: &[Profile],
        setup: &Setup,
        account: &Option<Account>,
    ) {
        let y = ui.ro().h - 70.0;
        let x = layout.left + 10.0;
        let w = ui.ro().w - 2.0 * x;
        let selected = self.backend.selected_profile();
        let live = self.running_since;
        let progress = if let Setup::Running(p) = setup {
            Some(p)
        } else {
            None
        };
        let timeline = (w * 0.42).min(670.0);
        let side = (w - timeline) * 0.5;
        let button = if matches!(setup, Setup::Ready | Setup::Needed) {
            114.0
        } else {
            156.0
        };
        // Only reserve the centre track while it is actually visible.
        let profile_width = if live.is_some() || progress.is_some() {
            side - 20.0
        } else {
            w - button - 24.0
        };
        let sub = if live.is_some() {
            format!("{} · Minecraft {}", tr("Now playing"), self.backend.profile_game(&selected))
        } else if let Some(prog) = progress {
            super::widgets::stage_name(prog.stage).to_owned()
        } else {
            format!(
                "Minecraft {} · {}",
                self.backend.profile_game(&selected),
                account.as_ref().map_or(tr("Player"), account_short)
            )
        };
        let text_width = (profile_width - 59.0).max(0.0);
        if let Some(p) = ui.paint() {
            p.rounded(0.0, y, w + 2.0 * x, 1.0, 0.0, palette::border());
            self.draw_cover(p, &selected, x, y + 11.5, 47.0);
            let name = profiles
                .iter()
                .find(|q| q.id == selected)
                .map_or(tr("Vanilla"), |q| q.name.as_str());
            let fit = truncate_to_fit(p, Face::SemiBold, 14.0, name, text_width);
            let sub = truncate_to_fit(p, Face::Regular, 13.0, &sub, text_width);
            p.text_line(
                Face::SemiBold,
                14.0,
                22.0,
                x + 59.0,
                y + 13.0,
                palette::text(),
                &fit,
            );
            p.text_line(
                Face::Regular,
                13.0,
                19.0,
                x + 59.0,
                y + 35.0,
                palette::muted(),
                &sub,
            );
            if live.is_some() || progress.is_some() {
                let tx = x + side + 60.0;
                let tw = (timeline - 120.0).max(1.0);
                let (label, amount) = if let Some(start) = live {
                    let sec = start.elapsed().as_secs();
                    p.rounded(tx - 56.0, y + 31.0, 8.0, 8.0, 4.0, palette::accent());
                    p.text_line(
                        Face::SemiBold,
                        11.5,
                        70.0,
                        tx - 42.0,
                        y,
                        palette::text(),
                        tr("LIVE"),
                    );
                    let clock = if sec >= 3600 {
                        format!("{}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
                    } else {
                        format!("{}:{:02}", sec / 60, sec % 60)
                    };
                    (clock, 1.0)
                } else {
                    let frac = progress
                        .map_or(0.0, super::widgets::stage_fraction)
                        .clamp(0.0, 1.0);
                    (format!("{:.0}%", frac * 100.0), frac)
                };
                p.rounded(tx, y + 32.5, tw, 5.0, 2.5, palette::border());
                if amount > 0.0 {
                    p.rounded(tx, y + 32.5, tw * amount, 5.0, 2.5, palette::text());
                }
                p.text_line(
                    Face::Medium,
                    12.0,
                    70.0,
                    tx + tw + 10.0,
                    y,
                    palette::body(),
                    &label,
                );
            }
        }
        if live.is_some() {
            let bx = x + w - 114.0;
            if let Some(p) = ui.paint() {
                let ink = palette::bg_outer();
                p.rounded(
                    bx,
                    y + 15.0,
                    114.0,
                    40.0,
                    20.0,
                    if self.stop_sent {
                        palette::muted()
                    } else {
                        palette::text()
                    },
                );
                let label = if self.stop_sent {
                    tr("Saving…")
                } else {
                    tr("Stop")
                };
                let label = truncate_to_fit(p, Face::SemiBold, 15.0, label, 72.0);
                let left = bx + 47.0 - p.measure(Face::SemiBold, 15.0, &label) * 0.5;
                p.rounded(left, y + 29.0, 12.0, 12.0, 2.0, ink);
                p.text_line(
                    Face::SemiBold,
                    15.0,
                    40.0,
                    left + 20.0,
                    y + 15.0,
                    ink,
                    &label,
                );
            }
            if !self.stop_sent {
                hits.push(HitRect {
                    id: ButtonId::StopGame,
                    x: bx,
                    y: y + 13.0,
                    w: 114.0,
                    h: 44.0,
                });
            }
        } else if progress.is_some() {
            if let Some(p) = ui.paint() {
                let label = truncate_to_fit(p, Face::Medium, 13.0, tr("Show details"), side - 32.0);
                let label_w = p.measure(Face::Medium, 13.0, &label);
                p.text_line(
                    Face::Medium,
                    13.0,
                    70.0,
                    x + w - label_w - 16.0,
                    y,
                    palette::body(),
                    &label,
                );
            }
            hits.push(HitRect {
                id: ButtonId::ViewInstallScreen,
                x,
                y,
                w,
                h: 70.0,
            });
        } else {
            if let Some(i) = profiles.iter().position(|q| q.id == selected) {
                let name_w = ui.ro().measure(Face::SemiBold, 14.0, &profiles[i].name);
                let sub_w = ui.ro().measure(Face::Regular, 13.0, &sub);
                hits.push(HitRect {
                    id: ButtonId::SelectProfile(i),
                    x,
                    y,
                    w: profile_width.min(59.0 + name_w.max(sub_w)),
                    h: 70.0,
                });
            }
            self.draw_play_action(
                ui,
                hits,
                x + w - button,
                y + 15.0,
                button,
                40.0,
                account,
                setup,
                profiles,
                false,
            );
        }
    }

    pub(super) fn draw_wardrobe_dialog(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, y: f32, w: f32, h: f32, account: &Option<Account>,
    ) {
        let microsoft = matches!(account, Some(Account::Microsoft { .. }));
        let height = (h - 28.0).min(if microsoft { 732.0 } else { 606.0 });
        let top = y + (h - height) * 0.5;
        let left = x + 23.0;
        let width = w - 46.0;
        let bottom = top + height - 22.0;
        let stage = top + 68.0;
        let stage_h = (height - if microsoft { 405.0 } else { 296.0 }).clamp(64.0, 288.0);
        let name_y = stage + stage_h + 10.0;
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
        if let Some(p) = ui.paint() {
            p.rounded(x, top, w, height, 18.0, color::hex(0x1c1c20, 255));
            p.border(x, top, w, height, 18.0, palette::border());
            p.text_line(Face::SemiBold, 21.0, 44.0, left, top + 14.0, palette::text(), tr("Wardrobe"));
            p.rounded(left, stage, width, stage_h, 10.0, color::hex(0x1a191e, 255));
            draw_turntable_glow(p, cx, cy, stage_h * 0.49);
            let cape = match &capes {
                super::CapeState::Ready(all) => all.iter().find(|c| c.active).and_then(|c| self.backend.cape_art(&c.id)),
                _ => None,
            };
            let pixels = skin.as_deref().unwrap_or_else(|| preview_mannequin());
            draw_skin_3d(p, cx, cy, stage_h / 39.0, pixels, self.skin_slim, self.skin_yaw, self.skin_pitch, cape.as_ref());
            let name = if skin.is_none() {
                tr("Preview").to_owned()
            } else {
                self.preview_name(account, slots.iter().flatten().count() > 1)
            };
            let name = truncate_to_fit(p, Face::SemiBold, 15.0, &name, width - 114.0);
            p.text_line(Face::SemiBold, 15.0, 34.0, left, name_y, palette::text(), &name);
        }
        tool(ui, hits, ButtonId::CloseWardrobe, x + w - 58.0, top + 14.0, 40.0);
        if slots.iter().flatten().count() > 1 {
            for right in [false, true] {
                tool(ui, hits, ButtonId::CycleSkin(right), if right { left + width - 36.0 } else { left }, cy - 18.0, 36.0);
            }
        }
        draw_button(ui, hits, ButtonId::ResetSkinView, left + width - 104.0, name_y, 104.0, 34.0, Tone::Secondary, tr("Reset view"));
        if matches!(account, Some(Account::Ely { .. })) {
            draw_button(ui, hits, ButtonId::OpenElySkins, left, name_y + 47.0, width, 40.0, Tone::Secondary, tr("Manage on Ely.by"));
        } else {
            super::widgets::draw_segmented(ui, hits, left, name_y + 44.0, width, 44.0,
                &[(Some(ButtonId::SkinArms(false)), tr("Classic")), (Some(ButtonId::SkinArms(true)), tr("Slim"))],
                usize::from(self.skin_slim), true);
            if microsoft {
                self.draw_cape_control(ui, hits, left, name_y + 94.0, width, 36.0, 58.0, &capes);
            }
            if self.skin_pick.is_some() || slot.is_some() {
                let label = if self.skin_uploading { tr("Saving…") } else if self.skin_retry { tr("Retry Save") }
                    else if microsoft { tr("Save to Microsoft profile") } else { tr("Save to profile") };
                draw_button(ui, hits, ButtonId::UseSkin, left, bottom - 92.0, width, 40.0, Tone::Secondary, label);
            }
            if let Some(error) = &self.skin_error && let Some(p) = ui.paint() {
                let text = truncate_to_fit(p, Face::Regular, 12.0, error, width - 236.0);
                p.text_line(Face::Regular, 12.0, 40.0, left, bottom - 40.0, palette::body(), &text);
            }
            draw_button(ui, hits, ButtonId::PickSkin, left + width - 228.0, bottom - 40.0, 140.0, 40.0, Tone::Secondary, tr("Upload skin"));
        }
        draw_button(ui, hits, ButtonId::CloseWardrobe, left + width - 80.0, bottom - 40.0, 80.0, 40.0, Tone::Primary, tr("Done"));
    }

    fn wardrobe(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        layout: Desktop,
        account: &Option<Account>,
    ) {
        let (x, w, h) = (layout.right_x(), layout.right, layout.height);
        let pad = if ui.ro().w <= 1100.0 { 12.0 } else { 17.0 };
        let ix = x + pad;
        let iw = w - 2.0 * pad;
        let microsoft = matches!(account, Some(Account::Microsoft { .. }));
        let capes = if microsoft {
            self.backend.capes()
        } else {
            super::CapeState::Idle
        };
        let strip = matches!(&capes,super::CapeState::Ready(items) if !items.is_empty());
        let cape_h = if strip {
            88.0
        } else if microsoft {
            38.0
        } else {
            0.0
        };
        let feed = self.desktop_feed && self.route == super::Route::Home;
        let sy = HEADER + 62.0;
        let art_h = (ui.ro().h * 0.28).clamp(210.0, (iw * 1.18).max(210.0))
            .min((h - 140.0 - cape_h).max(110.0));
        let name_y = sy + art_h + 8.0;
        let news_y = name_y + 62.0 + cape_h;
        let slots = account.as_ref().map(|a| self.backend.skin_slots(a)).unwrap_or_default();
        let can_cycle = slots.iter().flatten().count() > 1;
        let skin = slots[self.skin_slot].as_ref().map(|slot| (slot.skin.clone(), slot.slim))
            .or_else(|| account.as_ref().and_then(|a| self.backend.player_skin(a)));
        if self.library.layout.get().is_some() {
            self.panel_model.set(Some((ix + 34.0, sy, iw - 68.0, art_h)));
        }
        let (px, py) = ui.ro().cursor;
        let reveal = self.header_reveal(1, (x..x + w).contains(&px) && (HEADER..HEADER + h).contains(&py));
        if let Some(p) = ui.paint() {
            p.rounded(x, HEADER, w, h, 11.0, color::hex(0x141416, 255));
            p.text_line(
                Face::SemiBold,
                16.0,
                54.0,
                ix + 2.0 + 44.0 * reveal,
                HEADER + 3.0,
                palette::text(),
                &truncate_to_fit(p, Face::SemiBold, 16.0, tr("Your skin"), iw - 76.0),
            );
            let cx = ix + iw * 0.5;
            let cy = sy + art_h * 0.5;
            p.rounded(ix, sy, iw, art_h, 10.0, color::hex(0x1a191e, 255));
            draw_turntable_glow(p, cx, cy, iw.min(art_h) * 0.53);
            for i in 0..28 {
                let fx = ix + 8.0 + ((i * 71 + 3) % 101) as f32 * 0.0098 * (iw - 16.0);
                let fy = sy + 8.0 + ((i * 29 + 7) % 89) as f32 * 0.0112 * (art_h - 16.0);
                p.rounded(
                    fx,
                    fy,
                    1.6,
                    1.6,
                    0.0,
                    color::with_alpha(palette::accent(), 0.23),
                );
            }
            p.rounded(
                cx - iw * 0.21,
                sy + art_h * 0.89,
                iw * 0.42,
                6.0,
                3.0,
                color::hex(0x000000, 85),
            );
            let cape = match &capes {
                super::CapeState::Ready(all) => all
                    .iter()
                    .find(|c| c.active)
                    .and_then(|c| self.backend.cape_art(&c.id)),
                _ => None,
            };
            let (pixels, slim): (&[u8], bool) = match &skin {
                Some((pixels, slim)) => (pixels.as_ref(), *slim),
                None => (preview_mannequin(), false),
            };
            draw_skin_3d(
                p,
                cx,
                cy,
                (art_h / 39.0).min(iw / 27.0),
                pixels,
                slim,
                self.skin_yaw,
                self.skin_pitch,
                cape.as_ref(),
            );
            let display = if skin.is_none() {
                tr("Preview").to_owned()
            } else {
                self.preview_name(account, can_cycle)
            };
            let name = truncate_to_fit(p, Face::SemiBold, 14.0, &display, iw - 102.0);
            p.text_line(
                Face::SemiBold,
                14.0,
                22.0,
                ix,
                name_y + 4.0,
                palette::text(),
                &name,
            );
            let kind = if slim {
                tr("Slim")
            } else {
                tr("Classic")
            };
            p.text_line(
                Face::Regular,
                12.0,
                18.0,
                ix,
                name_y + 26.0,
                palette::muted(),
                kind,
            );
            if !feed {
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
        tool(ui, hits, ButtonId::ToggleWardrobe, ix - 6.0, HEADER + 8.0, 40.0);
        super::motion::shape(ui, mark, ((reveal - 0.65) / 0.35).clamp(0.0, 1.0), 0.0, 0.0, 1.0, 0.0, 0.0);
        let mark = super::motion::mark(ui);
        tool(ui, hits, ButtonId::Desktop(Command::ExpandWardrobe), ix + iw - 36.0, HEADER + 10.0, 36.0);
        super::motion::shape(ui, mark, ((reveal - 0.65) / 0.35).clamp(0.0, 1.0), 0.0, 0.0, 1.0, 0.0, 0.0);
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
                    12.0,
                    if hit.contains(p.cursor) {
                        palette::accent()
                    } else {
                        palette::text()
                    },
                    !right,
                );
            }
            hits.push(hit);
        }
        let edit = HitRect {
            id: ButtonId::EditSkin,
            x: ix + iw - 96.0,
            y: name_y + 12.0,
            w: 96.0,
            h: 30.0,
        };
        if let Some(p) = ui.paint() {
            let ink = if edit.contains(p.cursor) { palette::text() } else { palette::body() };
            p.border(edit.x, edit.y, edit.w, edit.h, 15.0, color::with_alpha(ink, 0.4));
            super::widgets::draw_icon_pencil(p, edit.x + 17.0, edit.y + 15.0, 15.0, ink);
            let label = truncate_to_fit(p, Face::SemiBold, 12.0, tr("Edit skin"), 59.0);
            p.text_line(Face::SemiBold, 12.0, edit.h, edit.x + 31.0, edit.y, ink, &label);
        }
        hits.push(edit);
        if microsoft {
            self.draw_cape_control(
                ui,
                hits,
                ix,
                name_y + 51.0,
                iw,
                30.0,
                if strip { 48.0 } else { 0.0 },
                &capes,
            );
        }
        if feed {
            return;
        }
        let nh = (HEADER + h - news_y - 56.0).min(164.0);
        if nh >= 54.0 {
            self.news_card(ui, hits, ix, news_y + 44.0, iw, nh);
        } else {
            hits.push(HitRect {
                id: ButtonId::ReleaseNotes,
                x: ix,
                y: news_y,
                w: iw,
                h: 40.0,
            });
        }
    }

    pub(super) fn draw_home_card(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        setup: &Setup,
        profiles: &[Profile],
        _success: u32,
        _danger: u32,
    ) -> f32 {
        let selected = self.backend.selected_profile();
        let profile = profiles
            .iter()
            .find(|p| p.id == selected)
            .or_else(|| profiles.first());
        let id = profile.map_or(VANILLA, |p| p.id.as_str());
        let ready = self.launch_control(setup, profile).is_some();
        let mut panel = Desktop::new(
            ui.ro().w,
            ui.ro().h
                - if matches!(setup, Setup::Running(_)) {
                    70.0
                } else {
                    0.0
                },
            true,
        );
        panel.panels(self.library.collapsed, self.library.hidden);
        panel.resize(self.library.widths);
        let left = panel.left + panel.library + GAP;
        let compact = panel.detail < 600.0;
        let hero = (if compact { 158.0_f32 } else { 244.0 }).min((h - 255.0).max(108.0));
        let art = (hero - if compact { 36.0 } else { 52.0 }).min(w * 0.32);
        let ay = y + (hero - art) * 0.5;
        let tx = x + art + if compact { 18.0 } else { 26.0 };
        let room = x + w - tx;
        let tint = self.cover_tint(id);
        if let Some(p) = ui.paint() {
            let panel_fill = palette::card_solid();
            let seam = landscape(p, left, y, panel.detail, hero, tint, 11.0, panel_fill);
            fade(
                p,
                left,
                y + hero,
                panel.detail,
                (h - hero).min(190.0),
                0.0,
                seam,
                panel_fill,
                false,
            );
            p.rounded(
                x - 2.0,
                ay + 5.0,
                art + 4.0,
                art,
                7.0,
                color::hex(0x000000, 55),
            );
            self.draw_cover(p, id, x, ay, art);
            let name = profile.map_or(tr("Vanilla"), |p| p.name.as_str());
            let size = p
                .fit(
                    Face::SemiBold,
                    if compact { 32.0 } else { 54.0 },
                    name,
                    room,
                )
                .max(22.0);
            let title = truncate_to_fit(p, Face::SemiBold, size, name, room);
            let mid = y + hero * 0.5;
            p.text_line(
                Face::SemiBold,
                13.0,
                20.0,
                tx,
                mid - size * 0.6 - 25.0,
                palette::text(),
                tr("Minecraft profile"),
            );
            p.text_line(
                Face::SemiBold,
                size,
                size * 1.2,
                tx,
                mid - size * 0.62 - 4.0,
                palette::text(),
                &title,
            );
            let my = mid + size * 0.62 + 9.0;
            let sub = profile.map_or_else(String::new, |p| {
                format!(
                    "Minecraft {}   ·   {}   ·   {}",
                    p.game,
                    super::widgets::count_label(p.worlds, tr("world"), tr("worlds")),
                    super::widgets::format_size(p.size)
                )
            });
            p.profile_cover(super::artwork::cover(5), tx, my + 2.0, 16.0, false);
            let fit = truncate_to_fit(
                p,
                Face::Medium,
                12.5,
                self.status_note.as_ref().unwrap_or(&sub),
                room - 24.0,
            );
            p.text_line(
                Face::Medium,
                12.5,
                20.0,
                tx + 24.0,
                my,
                palette::text(),
                &fit,
            );
        }
        hits.push(HitRect {
            id: ButtonId::EditIcon,
            x,
            y: ay,
            w: art,
            h: art,
        });
        let action_h: f32 = if compact { 76.0 } else { 89.0 };
        let mid = y + hero + action_h * 0.5;
        let d = if ready {
            (action_h - 20.0_f32).min(58.0)
        } else {
            44.0
        };
        let play = if ready {
            d
        } else {
            (w - 304.0).clamp(118.0, 174.0)
        };
        let account = self.backend.account();
        self.draw_play_action(
            ui,
            hits,
            x,
            mid - d * 0.5,
            play,
            d,
            &account,
            setup,
            profiles,
            false,
        );
        let add_x = x + play + if compact { 8.0 } else { 14.0 };
        let add_w = if compact { 54.0 } else { 145.0 };
        let imported = self.profile_content == super::ProfileContent::Imported;
        let id = if imported { ButtonId::OpenInstalledImport } else { ButtonId::Discover(self.profile_content) };
        let add = HitRect {
            id,
            x: add_x,
            y: mid - 19.0,
            w: add_w,
            h: 38.0,
        };
        if let Some(p) = ui.paint() {
            if add.contains(p.cursor) {
                p.rounded(add_x, add.y, add_w, 38.0, 19.0, palette::surface_hover());
            }
            p.border(add_x, add.y, add_w, 38.0, 19.0, color::hex(0xffffff, 94));
            icon(p, id, add_x + if compact { 27.0 } else { 20.0 }, mid, 18.0, palette::text());
            if !compact {
            let label = truncate_to_fit(p, Face::SemiBold, 13.0,
                if imported { tr("Import") } else { tr("Add content") }, add_w - 42.0);
            p.text_line(
                Face::SemiBold,
                13.0,
                38.0,
                add_x + 35.0,
                add.y,
                palette::text(),
                &label,
            );
            }
        }
        hits.push(add);
        let menu = add_x + add_w + 6.0;
        tool(
            ui,
            hits,
            ButtonId::Desktop(Command::ProfileOptions),
            menu,
            mid - 20.0,
            40.0,
        );
        self.desk_pill
            .set(Some((menu.min(x + w - 278.0), mid - 20.0, 278.0, 40.0)));
        tool(
            ui,
            hits,
            ButtonId::SearchInstalled,
            x + w - 86.0,
            mid - 20.0,
            40.0,
        );
        tool(
            ui,
            hits,
            ButtonId::SortContents,
            x + w - 40.0,
            mid - 20.0,
            40.0,
        );
        hero + action_h
    }
}

/// Blend two packed colours channel by channel, `t` of the way from `a` to `b`.
fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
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
/// to a seam colour (the dark 53% over `page`) at the bottom, with stars and a silhouette. Its
/// top corners take `radius`; the bottom is square. Returns the seam: the fade below the hero
/// starts from it and ends in `page`.
pub(super) fn landscape(p: &mut Ui, x: f32, y: f32, w: f32, h: f32, tint: u32, radius: f32, page: u32) -> u32 {
    let light = palette::mix(color::hex(0xffffff, 255), tint, 0.12);
    let dark = palette::mix(color::hex(0x000000, 255), tint, 0.40);
    let seam = palette::mix(dark, page, 0.53);
    let start = p.batch.vertices.len();
    p.rounded(x, y, w, h, radius, 0xffffffff);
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
