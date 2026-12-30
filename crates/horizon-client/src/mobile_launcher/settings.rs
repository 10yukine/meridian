//! Skins preview and Launcher Settings views.

use super::contour_icons::{self as contour, Icon};
use super::phone_page_header::{Frame as HeaderFrame, INK_RAISE, INSET as HEADER_INSET, TAP as HEADER_TAP};
use super::widgets::{
    Canvas, HitRect, Tone, account_provider_tag, account_short, blank_skin, draw_button,
    draw_icon_chevron_x, draw_icon_star_diamond, draw_input_pill, draw_m3_switch, draw_plate,
    draw_player_head, draw_scrollbar, draw_segmented, draw_skin_3d, draw_turntable_glow,
    format_size, palette, profile_stats_line, truncate_to_fit, wrap_lines,
};
use super::{
    ButtonId, MobileLauncher, PendingOpenPrompt, SettingsTab, motion,
    phone_settings_sheet::{self, Frame as SettingsSheetFrame, Kind as SettingsSheetKind, Layout as SettingsSheetLayout},
};
use crate::launcher_backend::{
    Account, CapeState, ImportKind, Language, LanguageDownload, Profile, SKIN_SLOTS, Setup,
    SkinUpload,
    i18n::{self, tr, trf},
};
use crate::ui_theme::{self, Face, color};

const LANDING_TAP: f32 = 44.0;
const LANDING_ROW: f32 = 64.0;
const LANDING_CARD: f32 = 76.0;
const LANDING_CARD_TOP: f32 = 6.0;
const LANDING_GAP: f32 = 8.0;
const LANDING_NOTE: f32 = 20.0;
const LANDING_LOGOUT_BEFORE: f32 = 14.0;
const LANDING_LOGOUT_AFTER: f32 = 6.0;
const HEALTH_ROW: f32 = 40.0;
const HEALTH_BODY: f32 = 8.0 * HEALTH_ROW;

struct HealthReport {
    badge: (&'static str, u32),
    cells: [(&'static str, String, u32); 6],
    version: String,
    interface: String,
}

#[derive(Default)]
pub(super) struct PhoneSettings {
    pub(super) portrait: std::cell::Cell<bool>,
    pub(super) section: bool,
    pub(super) files_shortcut: bool,
    pub(super) filter_open: bool,
    pub(super) filter_return_scroll: f32,
    pub(super) section_return_scroll: f32,
    pub(super) section_from_filter: bool,
    pub(super) account_page: Option<super::phone_account_details::Page>,
}

impl PhoneSettings {
    pub(super) fn landing(&self) -> bool {
        self.portrait.get() && !self.section
    }

    pub(super) fn enter_section(&mut self, scroll: f32) {
        self.section_return_scroll = scroll;
        self.section_from_filter = self.filter_open;
        self.section = true;
        self.filter_open = false;
        self.account_page = None;
    }

    pub(super) fn leave_section(&mut self) -> Option<f32> {
        if !std::mem::take(&mut self.section) {
            return None;
        }
        self.account_page = None;
        self.filter_open = std::mem::take(&mut self.section_from_filter);
        Some(self.section_return_scroll)
    }

    pub(super) fn reset(&mut self) {
        self.section = false;
        self.files_shortcut = false;
        self.section_from_filter = false;
        self.account_page = None;
        self.filter_open = false;
        self.filter_return_scroll = 0.0;
        self.section_return_scroll = 0.0;
    }
}

/// Keep Android portrait Settings when the IME shortens its viewport; an ordinary
/// rotated handset or an Android tablet in landscape still uses the existing tabs.
pub(super) fn phone_settings_portrait(w: f32, h: f32, filtering: bool) -> bool {
    h > w || filtering && w < 560.0 && h < 450.0
}

// Narrow portrait columns use a slightly denser Settings layout. At 384 dp
// viewport width the 16 dp side padding leaves a 352 dp content column; preserve
// the roomy geometry by the time that column reaches about 380 dp.
fn phone_settings_compactness(column_width: f32) -> f32 {
    ((380.0 - column_width) / 28.0).clamp(0.0, 1.0)
}

pub(super) fn phone_settings_header_height(shell_height: f32, safe_width: f32) -> f32 {
    shell_height.max(52.0) + 2.0 * phone_settings_compactness(safe_width - 32.0)
}

fn phone_settings_ink_raise(safe_width: f32) -> f32 {
    INK_RAISE * (1.0 - phone_settings_compactness(safe_width - 32.0))
}

/// Build the same portrait toolbar frame with and without an on-screen keyboard.
pub(super) fn phone_settings_header(left: f32, safe_top: f32, safe_width: f32, shell_height: f32) -> HeaderFrame {
    let mut frame = HeaderFrame::content(left, safe_top, safe_width);
    frame.height = phone_settings_header_height(shell_height, safe_width);
    // Preserve the optical raise based on the existing inset-adjusted width.
    frame.ink_raise = phone_settings_ink_raise(frame.width + 2.0 * HEADER_INSET);
    frame
}

#[cfg(test)]
#[test]
fn portrait_settings_header_preserves_safe_geometry_when_ime_keeps_route_open() {
    for width in [320.0, 384.0, 411.0] {
        assert!(phone_settings_portrait(width, 800.0, false));
        assert!(phone_settings_portrait(width, 290.0, true));
        assert!(!phone_settings_portrait(width, 290.0, false));
        let left = 7.5;
        let top = 29.0;
        let frame = phone_settings_header(left, top, width, 54.0);
        let compactness = ((412.0 - width) / 28.0_f32).clamp(0.0, 1.0);
        let height = 54.0 + 2.0 * compactness;
        let hit_y = top + (height - 44.0) * 0.5;
        let hit = frame.back(ButtonId::SettingsBack);
        assert_eq!((hit.x, hit.y, hit.w, hit.h), (13.5, hit_y, 44.0, 44.0));
        assert_eq!(frame.width, width - 12.0);
        assert_eq!(frame.ink_y(), hit_y - 4.0 * (1.0 - compactness));
        assert_eq!(frame.bottom(), top + height);
    }
    assert!(!phone_settings_portrait(640.0, 410.0, true));
}

type LandingRect = (f32, f32, f32, f32);

struct QuickSetting {
    id: ButtonId,
    label: &'static str,
    on: bool,
    icon: &'static str,
}

fn quick_settings(animations: bool, pixel_font: bool, dynamic_lights: bool) -> [QuickSetting; 3] {
    [
        QuickSetting {
            id: ButtonId::ToggleAnimations,
            label: tr("Animations"),
            on: animations,
            icon: "M4 16l4-6 4 5 4-8 4 3",
        },
        QuickSetting {
            id: ButtonId::ToggleLauncherFont,
            label: tr("Pixel font"),
            on: pixel_font,
            icon: "M6 19V7h3V4h6v3h3v12 M6 12h12",
        },
        QuickSetting {
            id: ButtonId::ToggleGameOption(0),
            label: tr("Dynamic Lights"),
            on: dynamic_lights,
            icon: "M9 18h6 M10 21h4 M9 15c0-2-3-3-3-6c0-3 2.5-5 6-5c3.5 0 6 2 6 5c0 3-3 4-3 6z",
        },
    ]
}

struct LandingLayout {
    x: f32,
    w: f32,
    top: f32,
    bottom: f32,
    cards: bool,
    cards_error: bool,
    cards_height: f32,
    card_top: f32,
    card_height: f32,
    row_height: f32,
    content: f32,
    offset: f32,
    limit: f32,
}

impl LandingLayout {
    fn new(
        (x, y, w, h): LandingRect,
        filtering: bool,
        rows: usize,
        logout: bool,
        scroll: f32,
        game_options_error: bool,
    ) -> Self {
        let top = y;
        let bottom = y + h;
        let cards = !filtering && w >= 268.0;
        let cards_error = cards && game_options_error;
        let compactness = if filtering { 0.0 } else { phone_settings_compactness(w) };
        // The header grows by this much on a narrow phone. Keep the first
        // card's absolute top fixed and reclaim space below the cards instead.
        let card_top = LANDING_CARD_TOP - 2.0 * compactness;
        let card_height = LANDING_CARD - 6.0 * compactness;
        let row_height = LANDING_ROW - 4.0 * compactness;
        let cards_height = if cards {
            card_top + card_height + (LANDING_GAP - compactness)
                + if cards_error { LANDING_NOTE } else { 0.0 }
        } else {
            0.0
        };
        let viewport = (bottom - top).max(0.0);
        let rows_height = rows as f32 * row_height + cards_height;
        // In-flow footer: use a spacer when all content fits, otherwise the
        // final button scrolls above the unchanged dock like the rest of the list.
        let content = if logout {
            (rows_height + LANDING_LOGOUT_BEFORE + LANDING_TAP + LANDING_LOGOUT_AFTER).max(viewport)
        } else {
            rows_height
        };
        let limit = (content - viewport).max(0.0);
        Self {
            x,
            w,
            top,
            bottom,
            cards,
            cards_error,
            cards_height,
            card_top,
            card_height,
            row_height,
            content,
            offset: scroll.clamp(0.0, limit),
            limit,
        }
    }

    fn card(&self, n: usize) -> LandingRect {
        let w = (self.w - 2.0 * LANDING_GAP) / 3.0;
        (self.x + n as f32 * (w + LANDING_GAP), self.top + self.card_top - self.offset, w, self.card_height)
    }

    fn card_error(&self) -> LandingRect {
        let y = self.top + self.card_top + self.card_height;
        (self.x, y - self.offset, self.w, LANDING_NOTE)
    }

    fn row(&self, n: usize) -> LandingRect {
        let y = self.top + self.cards_height + n as f32 * self.row_height;
        (self.x, y - self.offset, self.w, self.row_height)
    }

    fn logout(&self, width: f32) -> LandingRect {
        let w = width.min(self.w);
        let y = self.top + self.content - self.offset - LANDING_TAP - LANDING_LOGOUT_AFTER;
        (self.x + (self.w - w) * 0.5, y, w, LANDING_TAP)
    }

    fn visible(&self, (_, y, _, h): LandingRect) -> bool {
        y + h > self.top && y < self.bottom
    }

    // The clipped visible part remains the target, but never advertise a partial
    // tap area under 44 dp: scroll that row farther into view first.
    fn hit(&self, id: ButtonId, (x, y, w, h): LandingRect) -> Option<HitRect> {
        let first = y.max(self.top);
        let last = (y + h).min(self.bottom);
        (w >= LANDING_TAP && last - first >= LANDING_TAP)
            .then_some(HitRect { id, x, y: first, w, h: last - first })
    }
}

#[cfg(test)]
#[test]
fn phone_settings_cards_reserve_extra_space_only_for_a_save_error() {
    let viewport = (14.0, 96.0, 384.0, 720.0);
    let ordinary = LandingLayout::new(viewport, false, 5, true, 0.0, false);
    let error = LandingLayout::new(viewport, false, 5, true, 0.0, true);
    assert_eq!(ordinary.row(0).1 - (ordinary.card(0).1 + LANDING_CARD), LANDING_GAP);
    assert_eq!(error.row(0).1 - ordinary.row(0).1, LANDING_NOTE);
    assert_eq!(error.card_error().1, error.card(0).1 + LANDING_CARD);
    assert_eq!(error.logout(92.0), ordinary.logout(92.0));
    let search = LandingLayout::new(viewport, true, 2, false, 0.0, false);
    assert!(!search.cards);
    assert_eq!(search.row(0).1, viewport.1);
}

#[cfg(test)]
#[test]
fn compact_settings_preserves_card_top_and_tightens_category_rows() {
    let full_header = phone_settings_header_height(54.0, 412.0);
    let small_header = phone_settings_header_height(54.0, 384.0);
    assert_eq!(full_header, 54.0);
    assert_eq!(small_header, 56.0);
    let full = LandingLayout::new((16.0, full_header, 380.0, 640.0), false, 5, true, 0.0, false);
    let small = LandingLayout::new((16.0, small_header, 352.0, 640.0), false, 5, true, 0.0, false);
    let error = LandingLayout::new((16.0, small_header, 352.0, 640.0), false, 5, true, 0.0, true);
    assert_eq!(small.card(0).1, full.card(0).1);
    assert_eq!(small.card(0).3, 70.0);
    assert_eq!(full.card(0).3, 76.0);
    assert_eq!(full.row(0).1 - small.row(0).1, 7.0);
    assert_eq!(small.row(1).1 - small.row(0).1, 60.0);
    assert_eq!(error.card_error().1, small.card(0).1 + small.card(0).3);
    assert_eq!(error.row(0).1 - small.row(0).1, LANDING_NOTE);
    assert_eq!(small.hit(ButtonId::OpenPhoneAccountDetails, small.row(0)).unwrap().h, 60.0);
    assert_eq!(small.logout(92.0), error.logout(92.0));
    assert_eq!(phone_settings_header_height(54.0, 398.0), 55.0);
    assert_eq!(phone_settings_ink_raise(384.0), 0.0);
    assert_eq!(phone_settings_ink_raise(412.0), 4.0);
}

fn settings_filter_waiting(filtering: bool, query: &str) -> bool {
    filtering && query.trim().is_empty()
}

fn settings_query_tail(mut query: &str, mut fits: impl FnMut(&str) -> bool) -> &str {
    while !fits(query) {
        let Some(first) = query.chars().next() else { break };
        query = &query[first.len_utf8()..];
    }
    query
}

#[cfg(test)]
#[test]
fn phone_settings_search_waits_for_a_query() {
    assert!(!settings_filter_waiting(false, ""));
    assert!(settings_filter_waiting(true, ""));
    assert!(settings_filter_waiting(true, " 	 "));
    assert!(!settings_filter_waiting(true, "files"));
}

#[cfg(test)]
#[test]
fn phone_settings_search_keeps_complete_unicode_at_the_caret() {
    assert_eq!(settings_query_tail("packs 雪🙂", |s| s.chars().count() <= 2), "雪🙂");
    assert_eq!(settings_query_tail("files", |s| s.len() <= 5), "files");
    assert_eq!(settings_query_tail("雪🙂", |_| false), "");
}

fn landing_match(query: &str, label: &str, desc: &str) -> bool {
    query.is_empty() || label.to_lowercase().contains(query) || desc.to_lowercase().contains(query)
}

/// The centred Settings column inside `(x, w)`: at most 740 dp wide.
pub(super) fn column(x: f32, w: f32) -> (f32, f32) {
    let shell_w = (w - 24.0).min(704.0);
    (x + ((w - shell_w) * 0.5).round(), shell_w)
}

impl MobileLauncher {
    /// The account's skin: a chosen PNG goes to a Microsoft account's profile, or stays on this
    /// phone for an offline account's game; an Ely.by account changes its own on ely.by.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_skins_view(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        account: &Option<Account>,
        col_success: u32,
        col_danger: u32,
    ) {
        let compact_v = avail_h < 300.0;

        let ix = x;
        let pad_v = if compact_v { 4.0 } else { 8.0 };
        let cy = y + pad_v;
        let tile_h = (y + avail_h - cy - pad_v).max(80.0);

        let slots = account
            .as_ref()
            .map(|a| self.backend.skin_slots(a))
            .unwrap_or_default();
        let selected_idx = self.skin_slot.min(SKIN_SLOTS - 1);
        let selected_slot = slots[selected_idx].as_ref();
        let effective_slim = match (
            self.skin_pick.is_some() || self.skin_slim_edited,
            selected_slot,
        ) {
            (false, Some(slot)) => slot.slim,
            _ => self.skin_slim,
        };
        let skin = self
            .skin_pick
            .as_ref()
            .map(|pick| (pick.skin.clone(), effective_slim))
            .or_else(|| selected_slot.map(|slot| (slot.skin.clone(), effective_slim)))
            .or_else(|| {
                account
                    .as_ref()
                    .and_then(|a| self.backend.player_skin(a))
                    .map(|(s, slim)| {
                        (
                            s,
                            if self.skin_slim_edited {
                                self.skin_slim
                            } else {
                                slim
                            },
                        )
                    })
            });
        let name = account.as_ref().map_or(tr("Player"), account_short);
        let provider = account
            .as_ref()
            .map_or(tr("Not signed in"), account_provider_tag);
        // Opening Skins turns the figure in to where it rests (0.9 s).
        let (page, _, since) = self.page_motion.get();
        let turned = if page == super::Route::Skins {
            self.motion.ease(since, 0.0, 0.9)
        } else {
            1.0
        };

        let ms_or_offline = matches!(
            account,
            Some(Account::Microsoft { .. } | Account::Offline { .. })
        );
        let microsoft = matches!(account, Some(Account::Microsoft { .. }));
        let capes = if microsoft {
            self.backend.capes()
        } else {
            CapeState::Idle
        };
        self.cape_strip_bounds.set(None);
        let ctl_x = ix;
        // The three columns normally need 160 + 96 + 186 dp plus two 12 dp gaps.
        // Stack the wardrobe below the model in tall windows; keep landscape side by side.
        let (tile_h, ctl_w, mid_x, mid_w, wardrobe) =
            if ms_or_offline && w < 466.0 && tile_h >= 320.0 {
                let top_h = (tile_h * 0.54).round().max(190.0);
                let ctl_w = (w * 0.5).floor().min(216.0);
                let mid_x = ix + ctl_w + 12.0;
                let grid = (ix, w, cy + top_h + 12.0, tile_h - top_h - 12.0);
                (top_h, ctl_w, mid_x, w - ctl_w - 12.0, Some(grid))
            } else if ms_or_offline {
                let col_gap = if w < 260.0 {
                    5.0
                } else if w < 720.0 {
                    12.0
                } else {
                    16.0
                };
                let ctl_w = (w * 0.25).clamp(160.0, 216.0).min((w * 0.35).floor());
                let mid_w_target = (w * 0.27).clamp(148.0, 248.0);
                let gw = (w - ctl_w - mid_w_target - 2.0 * col_gap)
                    .max(186.0_f32.min((w * 0.40).floor()));
                let gx = ix + w - gw;
                let mid_x = ctl_x + ctl_w + col_gap;
                let mid_w = (gx - col_gap - mid_x).max(0.0);
                (tile_h, ctl_w, mid_x, mid_w, Some((gx, gw, cy, tile_h)))
            } else {
                let col_gap = if w < 720.0 { 16.0 } else { 24.0 };
                let ctl_w = (w * 0.36).clamp(180.0, 260.0).min((w - 112.0).max(140.0));
                let mid_x = ctl_x + ctl_w + col_gap;
                let mid_w = (ix + w - mid_x).max(96.0);
                (tile_h, ctl_w, mid_x, mid_w, None)
            };

        self.skin_drag_bounds.set(Some((mid_x, cy, mid_w, tile_h)));

        let texel = ((tile_h - 6.0) / 32.5)
            .min((mid_w - 6.0) / 16.5)
            .clamp(1.0, 14.5);

        if let Some(p) = ui.paint() {
            let model_cx = mid_x + mid_w * 0.5;
            let model_cy = cy + tile_h * 0.5;
            draw_turntable_glow(p, model_cx, model_cy, (tile_h * 0.44).min(mid_w * 0.54));
            if let Some((skin, slim)) = &skin {
                let cape = match &capes {
                    CapeState::Ready(capes) => capes
                        .iter()
                        .find(|cape| cape.active)
                        .and_then(|cape| self.backend.cape_art(&cape.id)),
                    _ => None,
                };
                draw_skin_3d(
                    p,
                    model_cx.round(),
                    model_cy.round(),
                    texel,
                    skin,
                    *slim,
                    self.skin_yaw - 1.4 * (1.0 - turned),
                    self.skin_pitch,
                    cape.as_ref(),
                );
            } else {
                let head = account.as_ref().and_then(|a| self.backend.player_head(a));
                let head_sz = (mid_w - 12.0).min(tile_h - 12.0).clamp(52.0, 136.0);
                draw_player_head(
                    p,
                    (model_cx - head_sz * 0.5).round(),
                    (model_cy - head_sz * 0.5).round(),
                    head_sz,
                    head.as_ref(),
                    name,
                );
            }
        }

        let upload = self.backend.skin_upload();
        let slot_dirty =
            self.skin_pick.is_some() || selected_slot.is_some_and(|s| s.slim != effective_slim);
        let show_retry = ms_or_offline
            && !self.skin_uploading
            && (self.skin_retry || matches!(&upload, SkinUpload::Failed(_)));
        let upload_status = if !ms_or_offline {
            None
        } else if self.skin_uploading {
            Some((tr("Saving…").to_owned(), palette::muted()))
        } else {
            match &upload {
                SkinUpload::Failed(why) => Some((why.clone(), col_danger)),
                SkinUpload::Done if !slot_dirty => {
                    let label = if microsoft {
                        tr("Saved for Play.")
                    } else {
                        tr("Skin updated.")
                    };
                    Some((label.to_owned(), col_success))
                }
                _ => None,
            }
        };
        let status = self
            .skin_error
            .clone()
            .map(|why| (why, col_danger))
            .or(upload_status)
            .or_else(|| {
                (self.desktop && ms_or_offline).then(|| {
                    (
                        tr("Or drop a PNG skin onto this window.").to_owned(),
                        palette::muted(),
                    )
                })
            });

        let head_h = if compact_v { 42.0 } else { 46.0 };
        let btn_gap = if compact_v { 6.0 } else { 8.0 };
        let status_h = if status.is_some() {
            18.0 + btn_gap
        } else {
            0.0
        };
        let buttons = 2.0 + f32::from(u8::from(show_retry));
        let cape_head_h = if microsoft { 26.0 } else { 0.0 };
        let gaps = (buttons - 1.0 + f32::from(u8::from(microsoft))) * btn_gap;
        let strip_room = tile_h - head_h - status_h - gaps - 26.0 * buttons - cape_head_h - 5.0;
        let strip_h = if microsoft && strip_room >= 30.0 {
            strip_room.min((ctl_w * 0.33).clamp(48.0, 66.0))
        } else {
            0.0
        };
        let cape_h = cape_head_h + if strip_h > 0.0 { 5.0 + strip_h } else { 0.0 };
        let (btn_h, stack_h) = if ms_or_offline {
            let btn_h = ((tile_h - head_h - status_h - gaps - cape_h) / buttons)
                .floor()
                .clamp(26.0, 32.0);
            let stack_h = head_h + buttons * btn_h + gaps + cape_h + status_h;
            (btn_h, stack_h)
        } else if matches!(account, Some(Account::Ely { .. })) {
            let btn_h = 32.0_f32.min((tile_h - head_h - status_h).max(26.0));
            (btn_h, head_h + btn_h + status_h)
        } else {
            (0.0, head_h + status_h)
        };
        let start_y = (cy + ((tile_h - stack_h) * 0.5).max(0.0))
            .clamp(cy, (cy + tile_h - stack_h).max(cy))
            .round();

        if let Some(p) = ui.paint() {
            let fit_name = truncate_to_fit(p, Face::SemiBold, 17.5, name, ctl_w);
            p.text_line(
                Face::SemiBold,
                17.5,
                22.0,
                ctl_x,
                start_y,
                palette::text(),
                &fit_name,
            );
            let sub = if ms_or_offline {
                format!(
                    "{provider} · Slot {} · {}",
                    selected_idx + 1,
                    tr("Auto-saved")
                )
            } else {
                provider.to_owned()
            };
            let fit_sub = truncate_to_fit(p, Face::Regular, 11.0, &sub, ctl_w);
            p.text_line(
                Face::Regular,
                11.0,
                16.0,
                ctl_x,
                start_y + 22.0,
                palette::muted(),
                &fit_sub,
            );
        }

        let mut by = start_y + head_h;
        match account {
            Some(Account::Microsoft { .. } | Account::Offline { .. }) => {
                draw_button(
                    ui,
                    hits,
                    ButtonId::PickSkin,
                    ctl_x,
                    by,
                    ctl_w,
                    btn_h,
                    Tone::Secondary,
                    tr("Choose Skin File"),
                );
                by += btn_h + btn_gap;

                draw_segmented(
                    ui,
                    hits,
                    ctl_x,
                    by,
                    ctl_w,
                    btn_h,
                    &[
                        (Some(ButtonId::SkinArms(false)), tr("Classic")),
                        (Some(ButtonId::SkinArms(true)), tr("Slim")),
                    ],
                    usize::from(effective_slim),
                    self.desktop,
                );
                by += btn_h + btn_gap;

                if microsoft {
                    self.draw_cape_control(
                        ui,
                        hits,
                        ctl_x,
                        by,
                        ctl_w,
                        cape_head_h,
                        strip_h,
                        &capes,
                    );
                    by += cape_h + btn_gap;
                }

                if show_retry {
                    draw_button(
                        ui,
                        hits,
                        ButtonId::UseSkin,
                        ctl_x,
                        by,
                        ctl_w,
                        btn_h,
                        Tone::Primary,
                        tr("Retry Save"),
                    );
                    by += btn_h + btn_gap;
                }

                if let Some((gx, gw, grid_top, grid_room)) = wardrobe {
                    // Keep the six slots (3x2) wholly outside the model's drag area.
                    let slot_gap = 7.0;
                    let grid_h = grid_room.min(340.0);
                    let grid_y = grid_top + ((grid_room - grid_h) * 0.5).round();
                    let slot_w = ((gw - 2.0 * slot_gap) / 3.0).floor().max(1.0);
                    let slot_h = ((grid_h - slot_gap) * 0.5).floor().max(48.0);
                    let slot_texel = ((slot_h - 14.0) / 33.0)
                        .min((slot_w - 10.0) / 17.0)
                        .clamp(1.5, 6.0);
                    for (i, slot) in slots.iter().enumerate().take(SKIN_SLOTS) {
                        let sx = gx + (i % 3) as f32 * (slot_w + slot_gap);
                        let sy = grid_y + (i / 3) as f32 * (slot_h + slot_gap);
                        let hit = HitRect {
                            id: ButtonId::SkinSlot(i),
                            x: sx,
                            y: sy,
                            w: slot_w,
                            h: slot_h,
                        };
                        if let Some(p) = ui.paint() {
                            let selected = i == selected_idx;
                            let hovered = hit.contains(p.cursor);
                            let (fill, border_col) = match (selected, hovered) {
                                (true, true) => (
                                    color::with_alpha(palette::accent(), 0.26),
                                    palette::accent_star(),
                                ),
                                (true, false) => (
                                    color::with_alpha(palette::accent(), 0.18),
                                    palette::accent_star(),
                                ),
                                (false, true) => (palette::surface_hover(), palette::accent()),
                                (false, false) => (palette::card(), palette::border()),
                            };
                            p.rounded(sx, sy, slot_w, slot_h, 11.0, fill);
                            p.border(sx, sy, slot_w, slot_h, 11.0, border_col);

                            let fcx = sx + (slot_w * 0.5).round();
                            let fcy = sy + (slot_h * 0.5 + 4.0).round();
                            if let Some(saved) = slot {
                                draw_skin_3d(
                                    p,
                                    fcx,
                                    fcy,
                                    slot_texel,
                                    &saved.skin,
                                    saved.slim,
                                    0.45,
                                    0.18,
                                    None,
                                );
                            } else {
                                draw_skin_3d(
                                    p,
                                    fcx,
                                    fcy,
                                    slot_texel,
                                    blank_skin(),
                                    false,
                                    0.45,
                                    0.18,
                                    None,
                                );
                            }

                            let num = ["1", "2", "3", "4", "5", "6"][i];
                            let num_ink = if selected {
                                palette::text()
                            } else {
                                palette::muted()
                            };
                            p.text_line(
                                Face::Medium,
                                ui_theme::small(),
                                18.0,
                                sx + 7.0,
                                sy + 4.0,
                                num_ink,
                                num,
                            );
                            if slot.as_ref().is_some_and(|s| s.worn) {
                                draw_icon_star_diamond(
                                    p,
                                    sx + slot_w - 13.0,
                                    sy + 12.0,
                                    12.0,
                                    col_success,
                                );
                            } else if slot.is_none() {
                                let plus = "+";
                                let pw = p.measure(Face::SemiBold, 15.0, plus);
                                p.text_line(
                                    Face::SemiBold,
                                    15.0,
                                    18.0,
                                    sx + slot_w - pw - 7.0,
                                    sy + 3.0,
                                    num_ink,
                                    plus,
                                );
                            }
                        }
                        hits.push(hit);
                    }
                }
            }
            Some(Account::Ely { .. }) => {
                draw_button(
                    ui,
                    hits,
                    ButtonId::OpenElySkins,
                    ctl_x,
                    by,
                    ctl_w.min(220.0),
                    btn_h,
                    Tone::Secondary,
                    tr("Change Skin on ely.by"),
                );
                by += btn_h + btn_gap;
            }
            None => {}
        }

        if let (Some((text, col)), Some(p)) = (status, ui.paint()) {
            let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), &text, ctl_w);
            p.text_line(Face::Regular, ui_theme::small(), 18.0, ctl_x, by, col, &fit);
        }
    }

    pub(super) fn settings_filter_is_active(&self) -> bool {
        self.settings_filter_focused
            && (!self.phone_settings.filter_open || self.phone_settings.landing())
    }

    pub(super) fn phone_settings_logout_context(&self) -> bool {
        self.android_add_sheet_enabled()
            && self.route == super::Route::Settings
            && !self.adding_account
            && !self.phone_settings.section
            && !self.phone_settings.filter_open
            && !matches!(self.backend.sign_in(),
                crate::launcher_backend::SignIn::Starting | crate::launcher_backend::SignIn::Code { .. })
    }

    // Exercise the same one-tap entry in QA, but leave the fixture signed in.
    pub(super) fn phone_settings_logout(&mut self, preview: bool) {
        if !self.phone_settings.landing() || !self.phone_settings_logout_context() {
            return;
        }
        let Some(index) = self.backend.active_account() else { return; };
        if self.backend.accounts().get(index).is_none() {
            return;
        }
        if preview {
            self.note(tr("Offline QA: no account was signed out."));
        } else {
            self.forget_account(index);
        }
    }

    /// Offline QA must never call real account removal.
    pub(super) const fn phone_settings_logout_is_preview() -> bool {
        cfg!(test) || cfg!(all(target_os = "android", feature = "offline-qa"))
    }

    pub(super) fn draw_phone_settings_header(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, frame: HeaderFrame,
    ) {
        let d = HEADER_TAP;
        let x = frame.x;
        let width = frame.width;
        let y = frame.hit_y();
        let search_x = x + width - d;
        let section = self.phone_settings.section;
        let title = if self.phone_settings.account_page.is_some() {
            tr("Account")
        } else if section {
            super::phone_settings_section::title(self.settings_tab)
        } else {
            tr("Settings")
        };
        let search = !section && width >= 3.0 * d;
        let filtering = search && self.phone_settings.filter_open;
        let query = self.settings_filter.as_str();
        let field_x = x + d + 6.0;
        let field_w = (x + width - 12.0 - field_x).max(0.0);
        // Optical placement only; keep the touch frames at full size.
        let ink_y = frame.ink_y();
        let win_w = ui.ro().w;
        if let Some(p) = ui.paint() {
            frame.paint(p, win_w, if filtering { "" } else { title });
            if filtering {
                let hint = query.is_empty();
                let input = if hint { tr("Filter settings") } else { query };
                let focused = self.settings_filter_focused;
                let size = 16.0;
                let lead = if hint && focused { 3.0 } else { 0.0 };
                let room = (field_w - lead - 4.0).max(0.0);
                let shown = if !hint && focused {
                    settings_query_tail(input, |tail| p.measure(Face::Regular, size, tail) <= room).to_owned()
                } else {
                    truncate_to_fit(p, Face::Regular, size, input, room)
                };
                let ink = if hint { palette::muted() } else { palette::text() };
                p.text_line(Face::Regular, size, d, field_x + lead, ink_y, ink, &shown);
                if focused {
                    let caret = if hint { 0.0 } else { p.measure(Face::Regular, size, &shown) };
                    p.rounded(field_x + caret, ink_y + (d - 18.0) * 0.5,
                        1.0, 18.0, 0.0, palette::accent());
                }
            } else if search {
                let (cx, cy) = (search_x + d * 0.5, ink_y + d * 0.5);
                super::widgets::draw_icon_search(p, cx, cy, 28.0, palette::text(), false);
            }
        }
        hits.push(frame.back(ButtonId::SettingsBack));
        if filtering {
            hits.push(HitRect { id: ButtonId::FocusSettingsFilter, x: field_x, y, w: field_w, h: d });
        } else if search {
            hits.push(HitRect { id: ButtonId::TogglePhoneSettingsFilter, x: search_x, y, w: d, h: d });
        }
    }

    pub(super) fn draw_phone_settings_landing(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        (x, y, w, h): LandingRect,
        col_danger: u32,
    ) {
        let filtering = self.phone_settings.filter_open;
        let query = if filtering { self.settings_filter.trim().to_lowercase() } else { String::new() };
        let account = self.backend.account();
        if settings_filter_waiting(filtering, &query) {
            self.settings_scroll_max.set(0.0);
            if w >= 132.0 && h >= 92.0 && let Some(p) = ui.paint() {
                for (row, (face, label)) in [
                    (Face::SemiBold, tr("Filter settings")),
                    (Face::Regular, tr("Search by category or keyword")),
                ].into_iter().enumerate() {
                    let label = truncate_to_fit(p, face, 15.0, label, w - 24.0);
                    let tx = x + (w - p.measure(face, 15.0, &label)) * 0.5;
                    p.text_line(face, 15.0, 24.0, tx, y + 38.0 + row as f32 * 24.0,
                        palette::body(), &label);
                }
            }
            return;
        }
        let sections = [
            (ButtonId::OpenPhoneAccountDetails, tr("Account"), tr("Account details"),
                &["M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0 -18",
                  "M12 7a3 3 0 1 0 0 6a3 3 0 1 0 0 -6 M6 18c1-4 3.5-5 6-5c2.5 0 5 1 6 5"][..]),
            (ButtonId::OpenPhoneSettingsTab(SettingsTab::Launcher), tr("Launcher"),
                tr("Color theme, language, and font"),
                &["M4 5h16v14H4z M4 8h16 M8 14l2 2 4-4"][..]),
            (ButtonId::OpenPhoneSettingsTab(SettingsTab::Game), tr("Game"),
                tr("Performance, refresh rate, and gameplay"),
                &["M5 9h14l2 5v3h-3l-2-2H8l-2 2H3v-3z M6 12h4 M8 10v4 M15 12h1 M18 12h1"][..]),
            (ButtonId::OpenPhoneSettingsTab(SettingsTab::Files), tr("Files"),
                tr("Import packs, worlds, and touch layouts"),
                &["M3 6h7l2 2h9v11H3z"][..]),
            (ButtonId::OpenHealthModal, tr("Device health"), tr("Install status and launcher diagnostics"),
                &["M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0 -18",
                  "M6 12h3l2-4 3 8 2-4h2"][..]),
        ];
        let rows: Vec<_> = sections.into_iter()
            .filter(|(id, title, description, _)| {
                (*id != ButtonId::OpenPhoneAccountDetails || account.is_some()) && landing_match(&query, title, description)
            })
            .collect();
        let logout = !filtering && account.is_some() && self.phone_settings_logout_context();
        let g = LandingLayout::new(
            (x, y, w, h),
            filtering,
            rows.len(),
            logout,
            self.settings_scroll,
            self.game_options_error.is_some(),
        );
        self.settings_scroll_max.set(g.limit);

        if g.bottom <= g.top || w < LANDING_TAP {
            return;
        }
        let first = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();

        if g.cards {
            let opts = self.backend.game_options(&self.backend.selected_profile());
            let cards = quick_settings(self.motion.on.get(), ui_theme::pixel_font(), opts.dynamic_lights);
            for (i, QuickSetting { id, label, on, icon }) in cards.into_iter().enumerate() {
                let state = if on { tr("On") } else { tr("Off") };
                let rect = g.card(i);
                if !g.visible(rect) {
                    continue;
                }
                let (tx, ty, tw, th) = rect;
                let ink_shift = (LANDING_CARD - th) / 3.0;
                if let Some(p) = ui.paint() {
                    p.rounded(tx, ty, tw, th, 8.0, color::hex(0x282828, 255));
                    let glyph = match id {
                        ButtonId::ToggleAnimations => Icon::Motion,
                        ButtonId::ToggleLauncherFont => Icon::PixelFont,
                        _ => Icon::Lightbulb,
                    };
                    if !contour::draw(p, glyph, tx + tw * 0.5, ty + 21.0 - ink_shift, 23.0, palette::text()) {
                        super::widgets::tabler(p, tx + tw * 0.5, ty + 21.0 - ink_shift, 23.0, &[icon], palette::text());
                    }
                    let label = truncate_to_fit(p, Face::Medium, 12.0, label, tw - 10.0);
                    let state = truncate_to_fit(p, Face::Regular, 11.0, state, tw - 10.0);
                    let lw = p.measure(Face::Medium, 12.0, &label);
                    let sw = p.measure(Face::Regular, 11.0, &state);
                    p.text_line(Face::Medium, 12.0, 16.0, tx + (tw - lw) * 0.5, ty + 37.0 - ink_shift, palette::text(), &label);
                    p.text_line(Face::Regular, 11.0, 15.0, tx + (tw - sw) * 0.5, ty + 54.0 - ink_shift, palette::muted(), &state);
                }
                hits.extend(g.hit(id, rect));
            }

            let rect @ (nx, ny, nw, nh) = g.card_error();
            if g.cards_error && g.visible(rect) && let Some(p) = ui.paint() {
                let label = tr("Could not save all game settings.");
                let fit = truncate_to_fit(p, Face::Regular, 11.0, label, nw - 8.0);
                let tw = p.measure(Face::Regular, 11.0, &fit);
                p.text_line(Face::Regular, 11.0, nh, nx + (nw - tw) * 0.5, ny, col_danger, &fit);
            }
        }
        for (i, &(id, title, desc, paths)) in rows.iter().enumerate() {
            let rect = g.row(i);
            if !g.visible(rect) {
                continue;
            }
            let (rx, ry, rw, rh) = rect;
            if let Some(p) = ui.paint() {
                let lead_offset = 40.0 - (LANDING_ROW - rh);
                let lead = rx + lead_offset;
                let room = (rw - lead_offset - 14.0).max(0.0);
                let glyph = match id {
                    ButtonId::OpenPhoneAccountDetails => Icon::AccountCircle,
                    ButtonId::OpenPhoneSettingsTab(SettingsTab::Launcher) => Icon::LauncherSettings,
                    ButtonId::OpenPhoneSettingsTab(SettingsTab::Game) => Icon::Gamepad,
                    ButtonId::OpenPhoneSettingsTab(SettingsTab::Files) => Icon::Folder,
                    _ => Icon::Health,
                };
                if !contour::draw(p, glyph, rx + 13.0, ry + rh * 0.5, 24.0, palette::text()) {
                    super::widgets::tabler(p, rx + 13.0, ry + rh * 0.5, 24.0, paths, palette::text());
                }
                let title = truncate_to_fit(p, Face::Regular, 17.0, title, room);
                let desc = truncate_to_fit(p, Face::Regular, 13.0, desc, room);
                p.text_line(Face::Regular, 17.0, 21.0, lead, ry + 10.0, palette::text(), &title);
                p.text_line(Face::Regular, 13.0, 19.0, lead, ry + 33.0, palette::value(), &desc);
            }
            hits.extend(g.hit(id, rect));
        }
        if logout {
            let label = tr("Log out");
            let target_w = (ui.ro().measure(Face::SemiBold, 14.0, label) + 38.0).clamp(92.0, 156.0);
            let rect = g.logout(target_w);
            if g.visible(rect) {
                let (bx, by, bw, bh) = rect;
                if let Some(p) = ui.paint() {
                    // The white pill is visually compact; its target stays 44 dp.
                    p.rounded(bx + 4.0, by + 4.0, bw - 8.0, bh - 8.0, (bh - 8.0) * 0.5, palette::text());
                    let label = truncate_to_fit(p, Face::SemiBold, 14.0, label, bw - 18.0);
                    let tw = p.measure(Face::SemiBold, 14.0, &label);
                    p.text_line(Face::SemiBold, 14.0, bh, bx + (bw - tw) * 0.5, by, palette::page(), &label);
                }
                hits.extend(g.hit(ButtonId::PhoneSettingsLogout, rect));
            }
        }
        if rows.is_empty() && let Some(p) = ui.paint() {
            let empty = truncate_to_fit(p, Face::Medium, 15.0, tr("No matching categories"), w - 12.0);
            p.text_line(Face::Medium, 15.0, 28.0, x + 6.0, g.top + 12.0, palette::body(), &empty);
        }
        super::widgets::clip_list(ui, hits, first, first_hit, x, g.top, w, g.bottom - g.top);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_settings_view(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        onboarding: bool,
        setup: &Setup,
        col_success: u32,
        col_danger: u32,
    ) {
        let compact_v = avail_h < 300.0;
        let card_h = if onboarding {
            318.0_f32.min(avail_h)
        } else {
            avail_h
        };
        let cy_top = if onboarding {
            y + ((avail_h - card_h) * 0.5).max(0.0).round()
        } else {
            y
        };
        // Before sign-in there is no rail, so Settings stays one card. After it, the page is the backdrop.
        if onboarding {
            draw_plate(ui, x, cy_top, w, card_h, palette::border());
        }

        let (inner_x, inner_w) = if onboarding {
            let inset = 22.0;
            (x + inset, w - inset * 2.0)
        } else if self.desktop {
            column(x, w)
        } else {
            (x, w)
        };
        let mut cy = cy_top
            + if onboarding {
                if compact_v { 10.0 } else { 20.0 }
            } else {
                0.0
            };
        if onboarding {
            let hdr_h = 44.0;
            super::desktop::tool(ui, hits, ButtonId::SettingsBack, inner_x, cy, hdr_h);
            if let Some(p) = ui.paint() {
                let title =
                    truncate_to_fit(p, Face::SemiBold, 22.0, tr("Settings"), inner_w - 52.0);
                p.text_line(
                    Face::SemiBold,
                    22.0,
                    hdr_h,
                    inner_x + 52.0,
                    cy,
                    palette::text(),
                    &title,
                );
            }
            cy += hdr_h + if compact_v { 10.0 } else { 18.0 };
        }

        if self.desktop && !onboarding {
            cy += 35.0;
            let field = (inner_w - 142.0).min(240.0);
            if let Some(p) = ui.paint() {
                let title = truncate_to_fit(p, Face::SemiBold, 29.0, tr("Settings"), inner_w - field - 12.0);
                p.text_line(Face::SemiBold, 29.0, 36.0, inner_x, cy, palette::text(), &title);
            }
            draw_input_pill(
                ui, hits, ButtonId::FocusSettingsFilter, inner_x + inner_w - field, cy,
                field, 36.0, if self.settings_filter.is_empty() && !self.settings_filter_focused { tr("Filter settings") } else { "" }, &self.settings_filter, self.settings_filter_focused,
            );
            cy += 55.0;
        }

        // One list: each row's name on the left, its control flush on the right.
        // The onboarding card is short; it keeps the tighter pitch.
        let row_h: f32 = if self.desktop {
            42.0
        } else if onboarding {
            52.0
        } else {
            60.0
        };
        let ctl_h: f32 = if self.desktop { 32.0 } else { 44.0 };
        let card_end = cy_top + card_h - 6.0;
        // Typing the game's arguments with the keyboard up: that field is all that shows.
        let typing_args = self.game_args_focused && avail_h < 220.0;
        let ui_size = ui_theme::sizes().ui;

        // Signed-in Settings splits into Launcher, Game, and Files tabs so phone screens reach
        // every switch without scrolling through twenty rows.
        let active_tab = if onboarding || typing_args {
            SettingsTab::Launcher
        } else {
            let tab_h = if self.desktop { 46.0 } else { 48.0 };
            let active_idx = match self.settings_tab {
                SettingsTab::Launcher => 0,
                SettingsTab::Game => 1,
                SettingsTab::Files => 2,
            };
            draw_segmented(
                ui,
                hits,
                inner_x,
                cy,
                inner_w,
                tab_h,
                &[
                    (
                        Some(ButtonId::SelectSettingsTab(SettingsTab::Launcher)),
                        tr("Launcher"),
                    ),
                    (
                        Some(ButtonId::SelectSettingsTab(SettingsTab::Game)),
                        tr("Game"),
                    ),
                    (
                        Some(ButtonId::SelectSettingsTab(SettingsTab::Files)),
                        tr("Files"),
                    ),
                ],
                active_idx,
                self.desktop,
            );
            cy += tab_h + if compact_v { 4.0 } else { 8.0 };
            self.settings_tab
        };

        let cy_list = cy;
        let reclaim = self.backend.reclaimable().filter(|&bytes| bytes > 0);
        let offer = matches!(setup, Setup::Ready).then_some(reclaim).flatten();
        let full = !onboarding && !typing_args;
        let free_shown = full && (offer.is_some() || self.freed.is_some());
        let lang_status = self.backend.language_download();
        let lang_err_h = if matches!(lang_status, LanguageDownload::Failed(_)) {
            18.0
        } else {
            0.0
        };
        let error_h = if self.game_args_error.is_some() {
            18.0
        } else {
            0.0
        };

        // The phone category draft belongs only to the portrait landing. If the
        // device rotates mid-search, do not invisibly filter the legacy Settings tabs.
        let query = if self.phone_settings.filter_open || self.phone_settings.section_from_filter {
            String::new()
        } else {
            self.settings_filter.trim().to_lowercase()
        };
        let matches = |label: &str| query.is_empty() || label.to_lowercase().contains(&query);
        let g_row_h: f32 = if self.desktop { 42.0 } else { 48.0 };
        let f_row_h: f32 = if self.desktop { 44.0 } else { 60.0 };
        let status_shown = self.file_busy || self.file_status.is_some();
        let theme_h = if inner_w >= 276.0 { 80.0 } else { 124.0 };
        // "For <profile>" tops the Game tab: its options belong to the selected profile.
        let for_h = 24.0;
        // A gap before the About group, on the phone only.
        let about_gap = if self.desktop { 0.0 } else { 14.0 };
        let content_h = match active_tab {
            SettingsTab::Game => {
                // Six switches and up to two value buttons (Performance Mode, and Android-only Refresh Rate).
                let rows = if self.desktop { 7.0 } else { 8.0 };
                let content_h = rows * g_row_h
                    + for_h
                    + if self.game_options_error.is_some() {
                        22.0
                    } else {
                        0.0
                    };
                content_h
            }
            SettingsTab::Files => {
                // Five import rows and Export World; a release build has no Native Build row,
                // because no player can write `native/trusted-sha256.txt` there. A PC has neither
                // Native Build (`.mnbundle` swaps the Android library) nor Touch Layout (mobile-only).
                let rows = if self.desktop {
                    4.0
                } else if crate::launcher_backend::RELEASE {
                    5.0
                } else {
                    6.0
                };
                let content_h = rows * f_row_h + if status_shown { 24.0 } else { 0.0 };
                content_h
            }
            SettingsTab::Launcher => {
                if typing_args {
                    row_h + error_h
                } else {
                    let mut content_h = 3.0 * row_h + lang_err_h + theme_h;
                    if !onboarding {
                        content_h += row_h + error_h;
                    }
                    if free_shown {
                        content_h += row_h;
                    }
                    if full {
                        let about_rows = if self.desktop { 4.0 } else { 5.0 };
                        content_h += about_rows * row_h + about_gap + 26.0;
                    }
                    content_h
                }
            }
        };
        let viewport_h = (card_end - cy_list).max(0.0);
        let max_scroll = if query.is_empty() { (content_h - viewport_h).max(0.0) } else { self.settings_scroll_max.get() };
        self.settings_scroll_max.set(max_scroll);
        let offset = self.settings_scroll.min(max_scroll);
        let right_pad = if max_scroll > 0.0 && query.is_empty() { 12.0 } else { 0.0 };
        let ctl_right = inner_x + inner_w - right_pad;
        let list_w = inner_w - right_pad;

        // Row names: SemiBold 15 on the phone, the desktop keeps Medium at the UI size.
        let (label_face, label_size) = if self.desktop {
            (Face::Medium, ui_size)
        } else {
            (Face::SemiBold, 15.0)
        };
        // A row's name (`h` tall).
        let name = |ui: &mut Canvas<'_, '_>, cy: f32, h: f32, text: &str| {
            if let Some(p) = ui.paint() {
                p.text_line(
                    label_face,
                    label_size,
                    h,
                    inner_x,
                    cy,
                    palette::text(),
                    text,
                );
            }
        };
        // A single-action row: value text and a chevron at the right; the whole row takes the tap.
        // Returns the value's left edge.
        let link = |ui: &mut Canvas<'_, '_>,
                    hits: &mut Vec<HitRect>,
                    id: ButtonId,
                    cy: f32,
                    rh: f32,
                    text: &str,
                    ink: u32,
                    chevron: bool|
         -> f32 {
            let mut left = ctl_right;
            if let Some(p) = ui.paint() {
                let right = if chevron { ctl_right - 18.0 } else { ctl_right };
                let room = (list_w - 140.0).max(80.0);
                let fit = truncate_to_fit(p, Face::Regular, 14.0, text, room);
                let tw = p.measure(Face::Regular, 14.0, &fit);
                p.text_line(Face::Regular, 14.0, rh, right - tw, cy, ink, &fit);
                if chevron {
                    let col = color::with_alpha(palette::value(), 0.45);
                    draw_icon_chevron_x(p, ctl_right - 6.0, cy + rh * 0.5, 12.0, col, false);
                }
                left = right - tw;
            }
            hits.push(HitRect {
                id,
                x: inner_x,
                y: cy,
                w: list_w,
                h: rh,
            });
            left
        };
        // A fact at the column's right end.
        let value = |ui: &mut Canvas<'_, '_>,
                     cy: f32,
                     rh: f32,
                     face: Face,
                     sz: f32,
                     text: &str,
                     ink: u32| {
            if let Some(p) = ui.paint() {
                let room = (list_w - 110.0).max(80.0);
                let fit = truncate_to_fit(p, face, sz, text, room);
                let tw = p.measure(face, sz, &fit);
                let tx = ctl_right - tw;
                p.text_line(face, sz, rh, tx, cy, ink, &fit);
            }
        };
        // Compact 28dp buttons at the column's right end; returns the leftmost button's left edge.
        let buttons = |ui: &mut Canvas<'_, '_>,
                       hits: &mut Vec<HitRect>,
                       cy: f32,
                       rh: f32,
                       items: &[(ButtonId, &str, Tone)]|
         -> f32 {
            let mut bx = ctl_right;
            let by = cy + ((rh - ctl_h) * 0.5).round();
            for &(id, label, tone) in items.iter().rev() {
                let bw = (ui.ro().measure(Face::Medium, ui_size, label) + 24.0).max(54.0);
                bx -= bw;
                draw_button(ui, hits, id, bx, by, bw, ctl_h, tone, label);
                bx -= 8.0;
            }
            bx + 8.0
        };

        // Clip both painted partial rows and their hit areas to the same viewport.
        let first_vertex = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();
        let finish_list = |ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, rows: &Rows| {
            let height = rows.y - cy_list + offset;
            let maximum = (height - viewport_h).max(0.0);
            self.settings_scroll_max.set(maximum);
            if height <= 0.0 && !query.is_empty() && let Some(p) = ui.paint() {
                p.text_centered(Face::Medium, 14.0, inner_x + inner_w * 0.5, cy_list + 16.0, palette::muted(), tr("No matching settings"));
            }
            if !self.desktop {
                for hit in &mut hits[first_hit..] {
                    if hit.h >= 26.0 && hit.h < 44.0 {
                        hit.y -= (44.0 - hit.h) * 0.5;
                        hit.h = 44.0;
                    }
                }
            }
            super::widgets::clip_list(
                ui,
                hits,
                first_vertex,
                first_hit,
                inner_x,
                cy_list,
                inner_w,
                viewport_h,
            );
            if maximum > 0.0
                && let Some(p) = ui.paint()
            {
                draw_scrollbar(
                    p,
                    inner_x + inner_w - 4.0,
                    cy_list,
                    viewport_h.max(16.0),
                    viewport_h.ceil() as usize,
                    height.ceil() as usize,
                    offset.round() as usize,
                );
            }
        };

        if active_tab == SettingsTab::Game {
            let profile = self.backend.selected_profile();
            let opts = self.backend.game_options(&profile);
            let items: [(u8, &str, &str, bool); 6] = [
                (
                    0,
                    tr("Dynamic Lights"),
                    tr("Held torches and glowing items light nearby blocks."),
                    opts.dynamic_lights,
                ),
                (
                    1,
                    tr("Coordinates HUD"),
                    tr("Shows your X, Y, Z position in the corner."),
                    opts.coords,
                ),
                (
                    2,
                    tr("Inventory Sort"),
                    tr(game_option_description(2, self.desktop)),
                    opts.sort,
                ),
                (
                    3,
                    tr("Far Terrain (LOD)"),
                    tr("Renders distant terrain beyond your render distance."),
                    opts.far_terrain,
                ),
                (
                    4,
                    tr("Auto-Jump"),
                    tr("Automatically jumps over one-block ledges while walking."),
                    opts.auto_jump,
                ),
                (
                    5,
                    tr("Pause in Background"),
                    tr("Pauses sound and saves when switching away from Meridian."),
                    opts.pause_in_background,
                ),
            ];
            let selectors: [(u8, &str, &str, &str); 2] = [
                (
                    6,
                    tr("Performance Mode"),
                    tr(game_option_description(6, self.desktop)),
                    tr(opts.perf_mode.label()),
                ),
                (
                    7,
                    tr("Refresh Rate"),
                    tr("Preferred display refresh rate on Android."),
                    tr(opts.refresh_rate.label()),
                ),
            ];
            let mut rows = Rows {
                y: cy_list - offset,
                top: cy_list,
                end: card_end,
            };
            if query.is_empty() && let Some(ry) = rows.next(for_h, for_h)
                && let Some(p) = ui.paint()
            {
                let sel_id = profile.clone();
                let prof_name = self
                    .backend
                    .profiles()
                    .into_iter()
                    .find(|pr| pr.id == sel_id)
                    .map(|pr| pr.name)
                    .unwrap_or(sel_id);
                let line = trf("For {profile}", &[("profile", &prof_name)]);
                let fit = truncate_to_fit(p, Face::Regular, 13.0, &line, list_w);
                p.text_line(
                    Face::Regular,
                    13.0,
                    20.0,
                    inner_x,
                    ry + 2.0,
                    palette::muted(),
                    &fit,
                );
            }
            let switch_w = super::widgets::SWITCH_WIDTH;
            let text_w = (ctl_right - switch_w - 14.0 - inner_x).max(80.0);
            for (idx, title, desc, on) in items {
                if matches(title) && let Some(ry) = rows.next(g_row_h, g_row_h) {
                    if let Some(p) = ui.paint() {
                        let fit_t = truncate_to_fit(p, label_face, label_size, title, text_w);
                        p.text_line(
                            label_face,
                            label_size,
                            20.0,
                            inner_x,
                            ry + if self.desktop { (g_row_h - 20.0) * 0.5 } else if compact_v { 2.0 } else { 5.0 },
                            palette::text(),
                            &fit_t,
                        );
                        if !self.desktop {
                        let fit_d =
                            truncate_to_fit(p, Face::Regular, ui_theme::small(), desc, text_w);
                        p.text_line(
                            Face::Regular,
                            ui_theme::small(),
                            16.0,
                            inner_x,
                            ry + if compact_v { 20.0 } else { 26.0 },
                            palette::muted(),
                            &fit_d,
                        );
                        }
                    }
                    draw_m3_switch(
                        ui,
                        hits,
                        ButtonId::ToggleGameOption(idx),
                        ctl_right,
                        ry,
                        g_row_h,
                        on,
                    );
                }
            }
            // The same rows with a value button that cycles the choice, in the list's 28dp style.
            for (idx, title, desc, val_label) in selectors {
                if self.desktop && idx == 7 {
                    continue;
                }
                if matches(title) && let Some(ry) = rows.next(g_row_h, g_row_h) {
                    let bx = link(
                        ui,
                        hits,
                        ButtonId::ToggleGameOption(idx),
                        ry,
                        g_row_h,
                        val_label,
                        palette::value(),
                        true,
                    );
                    if let Some(p) = ui.paint() {
                        let text_w = (bx - 14.0 - inner_x).max(80.0);
                        let fit_t = truncate_to_fit(p, label_face, label_size, title, text_w);
                        p.text_line(
                            label_face,
                            label_size,
                            20.0,
                            inner_x,
                            ry + if self.desktop { (g_row_h - 20.0) * 0.5 } else if compact_v { 2.0 } else { 5.0 },
                            palette::text(),
                            &fit_t,
                        );
                        if !self.desktop {
                        let fit_d =
                            truncate_to_fit(p, Face::Regular, ui_theme::small(), desc, text_w);
                        p.text_line(
                            Face::Regular,
                            ui_theme::small(),
                            16.0,
                            inner_x,
                            ry + if compact_v { 20.0 } else { 26.0 },
                            palette::muted(),
                            &fit_d,
                        );
                        }
                    }
                }
            }
            if let Some(err) = &self.game_options_error
                && let Some(ry) = rows.next(22.0, 20.0)
                && let Some(p) = ui.paint()
            {
                let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), err, list_w);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    20.0,
                    inner_x,
                    ry + 2.0,
                    col_danger,
                    &fit,
                );
            }
            finish_list(ui, hits, &rows);
            return;
        }

        if active_tab == SettingsTab::Files {
            let profile = self.backend.selected_profile();
            let worlds = self.backend.profile_worlds(&profile);
            let mut rows = Rows {
                y: cy_list - offset,
                top: cy_list,
                end: card_end,
            };
            for (title, btn_label, kind) in [
                (tr("Import World"), tr("Import .zip"), ImportKind::World),
                (
                    tr("Import Resource Pack"),
                    tr("Import .zip"),
                    ImportKind::ResourcePack,
                ),
                (
                    tr("Import Shader Pack"),
                    tr("Import"),
                    ImportKind::ShaderPack,
                ),
                (
                    tr("Import Native Build"),
                    tr("Import"),
                    ImportKind::NativeBundle,
                ),
                (
                    tr("Import Touch Layout"),
                    tr("Pojav / Amethyst"),
                    ImportKind::TouchLayout,
                ),
            ] {
                if (crate::launcher_backend::RELEASE || self.desktop
                        || self.backend.profile_is_named_vanilla(&self.backend.selected_profile()))
                    && matches!(kind, ImportKind::NativeBundle)
                {
                    continue;
                }
                if self.desktop && matches!(kind, ImportKind::TouchLayout) {
                    continue;
                }
                if matches(title) && let Some(ry) = rows.next(f_row_h, f_row_h) {
                    name(ui, ry, f_row_h, title);
                    if self.file_busy {
                        value(
                            ui,
                            ry,
                            f_row_h,
                            Face::Regular,
                            ui_theme::small(),
                            tr("Working…"),
                            palette::muted(),
                        );
                    } else {
                        link(
                            ui,
                            hits,
                            ButtonId::ImportFile(kind),
                            ry,
                            f_row_h,
                            btn_label,
                            palette::value(),
                            true,
                        );
                    }
                }
            }
            if matches(tr("Export World")) && let Some(ry) = rows.next(f_row_h, f_row_h) {
                name(ui, ry, f_row_h, tr("Export World"));
                if self.file_busy {
                    value(
                        ui,
                        ry,
                        f_row_h,
                        Face::Regular,
                        ui_theme::small(),
                        tr("Exporting…"),
                        palette::muted(),
                    );
                } else if worlds.is_empty() {
                    value(
                        ui,
                        ry,
                        f_row_h,
                        Face::Regular,
                        ui_theme::small(),
                        tr("No worlds in this profile"),
                        palette::muted(),
                    );
                } else {
                    let selected = &worlds[self.export_world_idx % worlds.len()];
                    let btn_x = if worlds.len() > 1 {
                        buttons(
                            ui,
                            hits,
                            ry,
                            f_row_h,
                            &[
                                (ButtonId::CycleExportWorld, tr("Next"), Tone::Secondary),
                                (ButtonId::ExportWorld, tr("Export .zip"), Tone::Primary),
                            ],
                        )
                    } else {
                        buttons(
                            ui,
                            hits,
                            ry,
                            f_row_h,
                            &[(ButtonId::ExportWorld, tr("Export .zip"), Tone::Primary)],
                        )
                    };
                    if let Some(p) = ui.paint() {
                        let left =
                            inner_x + p.measure(Face::Medium, ui_size, tr("Export World")) + 16.0;
                        let room = (btn_x - 12.0 - left).max(0.0);
                        let fit =
                            truncate_to_fit(p, Face::Regular, ui_theme::small(), selected, room);
                        let tw = p.measure(Face::Regular, ui_theme::small(), &fit);
                        p.text_line(
                            Face::Regular,
                            ui_theme::small(),
                            f_row_h,
                            btn_x - 12.0 - tw,
                            ry,
                            palette::body(),
                            &fit,
                        );
                    }
                }
            }
            if status_shown
                && let Some(ry) = rows.next(24.0, 22.0)
                && let Some(p) = ui.paint()
            {
                let (text, ink) = if self.file_busy {
                    (tr("Working…"), palette::accent_star())
                } else if let Some(Ok(msg)) = &self.file_status {
                    (msg.as_str(), col_success)
                } else if let Some(Err(err)) = &self.file_status {
                    (err.as_str(), col_danger)
                } else {
                    ("", palette::muted())
                };
                let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), text, list_w);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    22.0,
                    inner_x,
                    ry + 2.0,
                    ink,
                    &fit,
                );
            }
            finish_list(ui, hits, &rows);
            return;
        }

        // The rows under the title, as a drag scrolled them: rows scrolled past and rows past the
        // card's end aren't drawn, and how many are below sets how far a drag goes.
        let mut rows = Rows {
            y: cy_list - offset,
            top: cy_list,
            end: card_end,
        };
        let ctl_y = |cy: f32| cy + ((row_h - ctl_h) * 0.5).round();

        if !typing_args && matches(tr("Language")) && let Some(cy) = rows.next(row_h + lang_err_h, row_h + lang_err_h) {
            name(ui, cy, row_h + lang_err_h, tr("Language"));
            let chosen = self.backend.language();
            let pack_ready = self.pack_font_ready.get();
            let display_lang = |lang: Language| {
                if ui_theme::system_launcher_text() || lang.bundled_font_supported() || pack_ready {
                    lang.name()
                } else {
                    lang.english_name()
                }
            };
            let label = match &lang_status {
                LanguageDownload::Downloading(lang) => format!("{}…", display_lang(*lang)),
                _ => display_lang(chosen).to_owned(),
            };
            link(
                ui,
                hits,
                ButtonId::ToggleLanguagePicker,
                cy,
                row_h,
                label.as_str(),
                palette::value(),
                true,
            );
            if let LanguageDownload::Failed(err) = &lang_status
                && let Some(p) = ui.paint()
            {
                let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), err, list_w);
                let tw = p.measure(Face::Regular, ui_theme::small(), &fit);
                let tx = ctl_right - tw;
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    lang_err_h,
                    tx,
                    cy + row_h - 4.0,
                    col_danger,
                    &fit,
                );
            }
        }
        if !typing_args && matches(tr("Color theme")) && let Some(cy) = rows.next(theme_h, theme_h) {
            name(ui, cy, 30.0, tr("Color theme"));
            value(
                ui,
                cy,
                30.0,
                Face::Medium,
                13.0,
                palette::THEMES[self.theme].0,
                palette::accent(),
            );
            let cols = if theme_h > 80.0 { 3 } else { 6 };
            let cell = (list_w / cols as f32).min(44.0);
            let step = (list_w - cell) / (cols - 1) as f32;
            for (i, &(_, rgb)) in palette::THEMES.iter().enumerate() {
                let x = inner_x + (i % cols) as f32 * step;
                let y = cy + 32.0 + (i / cols) as f32 * 44.0;
                let hit = HitRect {
                    id: ButtonId::SelectTheme(i),
                    x,
                    y,
                    w: cell,
                    h: 44.0,
                };
                if let Some(p) = ui.paint() {
                    let cx = x + cell * 0.5;
                    let radius = if hit.contains(p.cursor) { 17.0 } else { 15.0 };
                    p.rounded(
                        cx - radius,
                        y + 22.0 - radius,
                        2.0 * radius,
                        2.0 * radius,
                        radius,
                        color::hex(rgb, 255),
                    );
                    if i == self.theme {
                        p.border(cx - 20.0, y + 2.0, 40.0, 40.0, 20.0, palette::accent());
                        super::widgets::draw_icon_check(p, cx, y + 22.0, 15.0, palette::bg_outer());
                    }
                }
                hits.push(hit);
            }
        }
        if !typing_args && matches(tr("Launcher Font")) && let Some(cy) = rows.next(row_h, row_h) {
            name(ui, cy, row_h, tr("Launcher Font"));
            let pixel = ui_theme::pixel_font();
            let current = if pixel { tr("Pixel") } else { tr("Modern") };
            link(
                ui,
                hits,
                ButtonId::ToggleLauncherFont,
                cy,
                row_h,
                current,
                palette::value(),
                true,
            );
        }
        // Moving pages, pop-ups and lists (`motion.rs`); off, everything changes at once.
        if !typing_args && matches(tr("Animations")) && let Some(cy) = rows.next(row_h, row_h) {
            name(ui, cy, row_h, tr("Animations"));
            draw_m3_switch(
                ui,
                hits,
                ButtonId::ToggleAnimations,
                ctl_right,
                cy,
                row_h,
                self.motion.on.get(),
            );
        }

        // The game's arguments: words, "quoted words" as one; why they were refused, under them.
        if !onboarding && matches(tr("Game Arguments")) && let Some(cy) = rows.next(row_h + error_h, row_h + error_h) {
            name(ui, cy, row_h + error_h, tr("Game Arguments"));
            let saved = self.backend.game_args();
            let text = if self.game_args_focused {
                self.game_args_draft.as_str()
            } else {
                saved.as_str()
            };
            if self.game_args_focused {
                let args_w = 192.0_f32.min((list_w - 110.0).max(120.0));
                draw_input_pill(
                    ui,
                    hits,
                    ButtonId::FocusGameArgs,
                    ctl_right - args_w,
                    ctl_y(cy),
                    args_w,
                    ctl_h,
                    "",
                    text,
                    true,
                );
            } else {
                link(
                    ui,
                    hits,
                    ButtonId::FocusGameArgs,
                    cy,
                    row_h,
                    if text.is_empty() { tr("None") } else { text },
                    palette::value(),
                    true,
                );
            }
            if let Some(err) = &self.game_args_error
                && let Some(p) = ui.paint()
            {
                let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), err, list_w);
                let tw = p.measure(Face::Regular, ui_theme::small(), &fit);
                let tx = ctl_right - tw;
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    error_h,
                    tx,
                    cy + row_h - 4.0,
                    col_danger,
                    &fit,
                );
            }
        }

        // What only installing uses, offered once the game is installed and the cache measured;
        // after freeing, what happened.
        if free_shown && matches(tr("Free Up Space")) && let Some(cy) = rows.next(row_h, row_h) {
            name(ui, cy, row_h, tr("Free Up Space"));
            match (&self.freed, offer) {
                (Some(Err(err)), _) => {
                    value(
                        ui,
                        cy,
                        row_h,
                        Face::Regular,
                        ui_theme::small(),
                        err,
                        col_danger,
                    );
                }
                (_, Some(bytes)) => {
                    link(
                        ui,
                        hits,
                        ButtonId::FreeSpace,
                        cy,
                        row_h,
                        &format_size(bytes),
                        palette::value(),
                        true,
                    );
                }
                (Some(Ok(bytes)), None) => {
                    let text = trf("Freed {size}", &[("size", &format_size(*bytes))]);
                    value(
                        ui,
                        cy,
                        row_h,
                        Face::Regular,
                        ui_theme::small(),
                        &text,
                        col_success,
                    );
                }
                (None, None) => {}
            }
        }

        if full {
            if about_gap > 0.0 {
                let _ = rows.next(about_gap, about_gap);
            }
            if matches(tr("Version")) && let Some(cy) = rows.next(row_h, row_h) {
                name(ui, cy, row_h, tr("Version"));
                let version = &format!(
                    "Meridian {} · Minecraft {}",
                    crate::launcher_backend::VERSION,
                    self.backend.profile_game(&self.backend.selected_profile())
                );
                value(ui, cy, row_h, Face::Regular, 14.0, version, palette::value());
            }
            if matches(tr("Updates")) && let Some(cy) = rows.next(row_h, row_h) {
                use crate::launcher_backend::update::State;
                let (id, label, ink) = match self.updates.state() {
                    State::Available(_) => (
                        ButtonId::OpenUpdates,
                        tr("Update available"),
                        palette::accent(),
                    ),
                    _ => (
                        ButtonId::CheckUpdates,
                        tr("Check for updates"),
                        palette::value(),
                    ),
                };
                name(ui, cy, row_h, tr("Updates"));
                link(ui, hits, id, cy, row_h, label, ink, true);
            }
            if matches(tr("Open Source")) && let Some(cy) = rows.next(row_h, row_h) {
                name(ui, cy, row_h, tr("Open Source"));
                let links = [
                    (ButtonId::OpenSourceCode, tr("Source Code"), Tone::Chip),
                    (ButtonId::OpenLicenses, tr("Licenses"), Tone::Chip),
                ];
                buttons(ui, hits, cy, row_h, &links);
            }
            if !self.desktop
                && let Some(cy) = rows.next(row_h, row_h)
            {
                name(ui, cy, row_h, tr("Quit Launcher"));
                link(
                    ui,
                    hits,
                    ButtonId::Quit,
                    cy,
                    row_h,
                    tr("Quit"),
                    col_danger,
                    false,
                );
            }
            if matches(tr("Diagnostics")) && let Some(cy) = rows.next(row_h, row_h) {
                name(ui, cy, row_h, tr("Diagnostics"));
                if self.diagnostics_exporting {
                    value(
                        ui,
                        cy,
                        row_h,
                        Face::Regular,
                        ui_theme::small(),
                        tr("Exporting…"),
                        palette::muted(),
                    );
                } else {
                    let btn_x = buttons(
                        ui,
                        hits,
                        cy,
                        row_h,
                        &[
                            (ButtonId::OpenHealthModal, tr("Health"), Tone::Chip),
                            (ButtonId::ExportDiagnostics, tr("Export"), Tone::Chip),
                        ],
                    );
                    if let Some(result) = &self.diagnostics
                        && let Some(p) = ui.paint()
                    {
                        let (text, ok) = diagnostics_status_for(result, self.desktop);
                        let ink = if ok { col_success } else { col_danger };
                        let left =
                            inner_x + p.measure(Face::Medium, ui_size, tr("Diagnostics")) + 16.0;
                        let room = (btn_x - 12.0 - left).max(0.0);
                        let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), &text, room);
                        let tw = p.measure(Face::Regular, ui_theme::small(), &fit);
                        p.text_line(
                            Face::Regular,
                            ui_theme::small(),
                            row_h,
                            btn_x - 12.0 - tw,
                            cy,
                            ink,
                            &fit,
                        );
                    }
                }
            }
            if query.is_empty() && let (Some(cy), Some(p)) = (rows.next(26.0, 26.0), ui.paint()) {
                let note = tr(
                    "Not an official Minecraft product. Not approved by or associated \
                            with Mojang or Microsoft.",
                );
                let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), note, list_w);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    22.0,
                    inner_x,
                    cy + 4.0,
                    palette::muted(),
                    &fit,
                );
            }
        }
        finish_list(ui, hits, &rows);
    }
    /// "Free up space?": what goes, what stays, and what it costs later.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_free_space_confirm(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        reclaimable: u64,
    ) {
        let size = format_size(reclaimable);
        let compact_v = avail_h < 280.0;
        let card_h = (if compact_v { 196.0_f32 } else { 224.0 }).min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        draw_plate(ui, x, cy_top, w, card_h, palette::border());
        let inner_x = x + 24.0;
        let inner_w = w - 48.0;
        let btn_h = if compact_v { 40.0 } else { 46.0 };
        let btn_y = cy_top + card_h - btn_h - if compact_v { 10.0 } else { 16.0 };
        if let Some(p) = ui.paint() {
            let mut cy = cy_top + if compact_v { 12.0 } else { 20.0 };
            p.text_line(
                Face::SemiBold,
                if compact_v { 19.0 } else { 22.0 },
                if compact_v { 26.0 } else { 32.0 },
                inner_x,
                cy,
                palette::text(),
                &trf("Free up {size}?", &[("size", &size)]),
            );
            cy += if compact_v { 30.0 } else { 40.0 };
            let body = tr(
                "Deletes the download cache and Java, which only installing uses. Your worlds and profiles stay. An update downloads them again.",
            );
            let lines = ((btn_y - 8.0 - cy) / 20.0).floor().max(0.0) as usize;
            for (i, line) in wrap_lines(p, Face::Regular, ui_theme::sizes().ui, body, inner_w)
                .into_iter()
                .take(lines)
                .enumerate()
            {
                p.text_line(
                    Face::Regular,
                    ui_theme::sizes().ui,
                    20.0,
                    inner_x,
                    cy + i as f32 * 20.0,
                    palette::body(),
                    &line,
                );
            }
        }
        let half_w = (inner_w - 12.0) * 0.5;
        draw_button(
            ui,
            hits,
            ButtonId::CancelFreeSpace,
            inner_x,
            btn_y,
            half_w,
            btn_h,
            Tone::Secondary,
            tr("Keep Files"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::ConfirmFreeSpace,
            inner_x + half_w + 12.0,
            btn_y,
            half_w,
            btn_h,
            Tone::Primary,
            &trf("Free Up {size}", &[("size", &size)]),
        );
    }

    /// Confirmation modal when a file is opened with or shared to Meridian from Android Files/Downloads.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_pending_open_confirm(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        open: &PendingOpenPrompt,
        profile_name: &str,
    ) {
        let kind_label = match open.kind {
            ImportKind::World => tr("World"),
            ImportKind::ResourcePack => tr("Resource Pack"),
            ImportKind::ShaderPack => tr("Shader Pack"),
            ImportKind::Mod => tr("Mod"),
            ImportKind::NativeBundle => tr("Native Build"),
            ImportKind::TouchLayout => tr("Touch Layout"),
        };
        let compact_v = avail_h < 280.0;
        let card_h = (if compact_v { 196.0_f32 } else { 224.0 }).min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        draw_plate(ui, x, cy_top, w, card_h, palette::border());
        let inner_x = x + 24.0;
        let inner_w = w - 48.0;
        let btn_h = if compact_v { 40.0 } else { 46.0 };
        let btn_y = cy_top + card_h - btn_h - if compact_v { 10.0 } else { 16.0 };
        if let Some(p) = ui.paint() {
            let mut cy = cy_top + if compact_v { 12.0 } else { 20.0 };
            let title = if open.recipe.is_some() { tr("Copy Meridian profile?").to_owned() }
                else { format!("{} {}?", tr("Import"), kind_label) };
            let fit_title = truncate_to_fit(
                p,
                Face::SemiBold,
                if compact_v { 19.0 } else { 22.0 },
                &title,
                inner_w,
            );
            p.text_line(
                Face::SemiBold,
                if compact_v { 19.0 } else { 22.0 },
                if compact_v { 26.0 } else { 32.0 },
                inner_x,
                cy,
                palette::text(),
                &fit_title,
            );
            cy += if compact_v { 30.0 } else { 40.0 };
            let args = [
                ("name", open.display_name.as_str()),
                ("detail", open.detail.as_str()),
                ("profile", profile_name),
            ];
            let body = if open.recipe.is_some() {
                trf("Create a new local copy of '{name}' ({detail})? Only built-in settings are included. Your current profile stays selected.", &args)
            } else if open.replaces {
                trf(
                    "Import '{name}' ({detail}) into profile '{profile}'? This replaces the installed mod.",
                    &args,
                )
            } else if open.detail.is_empty() {
                trf("Import '{name}' into profile '{profile}'?", &args)
            } else {
                trf(
                    "Import '{name}' ({detail}) into profile '{profile}'?",
                    &args,
                )
            };
            let lines = ((btn_y - 8.0 - cy) / 20.0).floor().max(0.0) as usize;
            for (i, line) in wrap_lines(p, Face::Regular, ui_theme::sizes().ui, &body, inner_w)
                .into_iter()
                .take(lines)
                .enumerate()
            {
                p.text_line(
                    Face::Regular,
                    ui_theme::sizes().ui,
                    20.0,
                    inner_x,
                    cy + i as f32 * 20.0,
                    palette::body(),
                    &line,
                );
            }
        }
        let half_w = (inner_w - 12.0) * 0.5;
        draw_button(
            ui,
            hits,
            ButtonId::CancelPendingOpen,
            inner_x,
            btn_y,
            half_w,
            btn_h,
            Tone::Secondary,
            tr("Cancel"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::ConfirmPendingOpen,
            inner_x + half_w + 12.0,
            btn_y,
            half_w,
            btn_h,
            Tone::Primary,
            if open.recipe.is_some() { tr("Copy profile") } else { tr("Import") },
        );
    }

    /// Language picker modal: the 87 launcher languages in `Language::ALL` order, each named in
    /// itself, with its download size (or `Installed` / `Active`) on the right.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_language_popup(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        col_success: u32,
    ) {
        self.draw_language_picker(ui, hits, x, y, w, avail_h, col_success, false);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_language_picker(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32,
        w: f32, avail_h: f32, col_success: u32, fullscreen: bool,
    ) {
        let compact_v = avail_h < 300.0;
        let pad = if fullscreen { 0.0 } else if compact_v { 12.0 } else { 18.0 };
        let hdr_h = if fullscreen { 0.0 } else if compact_v { 30.0 } else { 36.0 };
        let lead = if fullscreen { 0.0 } else { 10.0 };
        let row_h = if fullscreen { 56.0 } else if compact_v { 32.0 } else { 36.0 };
        if fullscreen && (w < 48.0 || avail_h < row_h) {
            return;
        }
        let row_gap = if fullscreen { 0.0 } else { 4.0 };
        let step = row_h + row_gap;
        self.language_step.set(step);
        let max_card_h = if fullscreen { avail_h } else { (avail_h - 16.0).clamp(112.0, 356.0) };
        let list_avail = (max_card_h - pad * 2.0 - hdr_h - lead).max(row_h);
        let max_rows = ((list_avail + row_gap) / step).floor().max(1.0) as usize;
        let shown_rows = max_rows.min(Language::ALL.len());
        let card_h = (pad * 2.0 + hdr_h + lead + shown_rows as f32 * step - row_gap).min(avail_h);
        let cy_top = if fullscreen { y } else { y + ((avail_h - card_h) * 0.5).max(0.0).round() };
        let inner_x = x + pad;
        let inner_w = if fullscreen { w } else { (w - pad * 2.0).max(160.0) };
        let hdr_y = cy_top + pad;
        if !fullscreen {
            draw_plate(ui, x, cy_top, w, card_h, palette::border());
            if let Some(p) = ui.paint() {
                p.text_line(
                    Face::SemiBold,
                    if compact_v { 18.0 } else { 20.0 },
                    hdr_h,
                    inner_x,
                    hdr_y,
                    palette::text(),
                    tr("Language"),
                );
            }
            let done_w = 78.0;
            draw_button(
                ui, hits, ButtonId::CloseLanguagePicker, inner_x + inner_w - done_w,
                hdr_y, done_w, hdr_h, Tone::Secondary, tr("Done"),
            );
        }
        let max_scroll = Language::ALL.len().saturating_sub(shown_rows);
        self.scroll_max.set(max_scroll);
        let row_w = inner_w - if max_scroll > 0 { 10.0 } else { 0.0 };
        let start = self.language_scroll.min(max_scroll);
        let chosen = self.backend.language();
        let dl_status = self.backend.language_download();
        let pack_ready = self.pack_font_ready.get();
        let rows_top = hdr_y + hdr_h + lead;
        let rows_h = shown_rows as f32 * step - row_gap;
        let first_vertex = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();
        let fraction = if start < max_scroll {
            self.language_fraction
        } else {
            0.0
        };
        let mut ry = rows_top - fraction * step;

        for (idx, lang) in Language::ALL
            .into_iter()
            .enumerate()
            .skip(start)
            .take(shown_rows + usize::from(fraction > 0.0))
        {
            let supported = ui_theme::system_launcher_text() || lang.bundled_font_supported() || pack_ready;
            let hit = HitRect {
                id: ButtonId::SelectLanguage(idx),
                x: inner_x,
                y: ry,
                w: row_w,
                h: row_h,
            };
            let is_chosen = lang == chosen;
            if let Some(p) = ui.paint() {
                let hovered = supported && hit.contains(p.cursor);
                let fill = if is_chosen {
                    color::with_alpha(palette::accent(), 0.20)
                } else if hovered {
                    palette::surface_hover()
                } else {
                    palette::surface()
                };
                let bdr = if is_chosen {
                    palette::accent_star()
                } else if hovered {
                    palette::border()
                } else {
                    palette::border_subtle()
                };
                if !fullscreen {
                    p.rounded(inner_x, ry, row_w, row_h, 9.0, fill);
                    p.border(inner_x, ry, row_w, row_h, 9.0, bdr);
                }
                let name_inset = if fullscreen { 0.0 } else { 14.0 };

                // Supported languages (all 87 once the prepared pack's Unifont sheets are loaded)
                // show their native name; scripts Geist lacks show their plain Latin name until
                // the game is installed so no missing-glyph boxes are drawn.
                let display_name = if supported {
                    lang.name()
                } else {
                    lang.english_name()
                };
                let name_fit = truncate_to_fit(
                    p,
                    Face::Medium,
                    ui_theme::sizes().ui,
                    display_name,
                    row_w * if fullscreen { 0.55 } else { 0.62 },
                );
                p.text_line(
                    Face::Medium,
                    ui_theme::sizes().ui,
                    row_h,
                    inner_x + name_inset,
                    ry,
                    if supported {
                        palette::text()
                    } else {
                        palette::muted()
                    },
                    &name_fit,
                );

                let (tag, tag_col) = if !supported {
                    (tr("Requires game files").to_owned(), palette::muted())
                } else {
                    match &dl_status {
                        LanguageDownload::Downloading(dl) if *dl == lang => {
                            (tr("Downloading").to_owned(), palette::accent())
                        }
                        _ if is_chosen => (tr("Active").to_owned(), col_success),
                        _ if lang == Language::English || self.backend.language_cached(lang) => {
                            (tr("Installed").to_owned(), palette::muted())
                        }
                        _ => (format_size(i18n::download_size(lang)), palette::muted()),
                    }
                };
                let tag = if fullscreen {
                    truncate_to_fit(p, Face::Regular, ui_theme::small(), &tag, row_w * 0.40)
                } else {
                    tag
                };
                let tw = p.measure(Face::Regular, ui_theme::small(), &tag);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    row_h,
                    inner_x + row_w - name_inset - tw,
                    ry,
                    tag_col,
                    &tag,
                );
            }
            if supported && (!fullscreen
                || (ry + row_h).min(rows_top + rows_h) - ry.max(rows_top) >= 48.0)
            {
                hits.push(hit);
            }
            ry += step;
        }
        super::widgets::clip_list(
            ui,
            hits,
            first_vertex,
            first_hit,
            inner_x,
            rows_top,
            row_w,
            rows_h,
        );
        if max_scroll > 0
            && let Some(p) = ui.paint()
        {
            // Include fractional row progress so the scrollbar follows a short drag.
            draw_scrollbar(
                p,
                inner_x + inner_w - 4.0,
                rows_top,
                rows_h,
                rows_h as usize,
                (rows_h + max_scroll as f32 * step) as usize,
                ((start as f32 + fraction) * step).round() as usize,
            );
        }
        if max_scroll > 0 && !fullscreen {
            // The track's gutter pages the list: a controller's pointer cannot drag.
            // ponytail: two halves of the track, not above/below the thumb; fine for a pointer.
            let half = (rows_h * 0.5).floor();
            for (id, y, h) in [
                (ButtonId::LanguageScrollUp, rows_top, half),
                (ButtonId::LanguageScrollDown, rows_top + half, rows_h - half),
            ] {
                hits.push(HitRect {
                    id,
                    x: inner_x + row_w,
                    y,
                    w: inner_w - row_w,
                    h,
                });
            }
        }
    }

    fn health_report(
        &self, setup: &Setup, profiles: &[Profile], col_success: u32, col_danger: u32,
    ) -> HealthReport {
        let (badge_lbl, badge_col) = match setup {
            Setup::Ready => (tr("Healthy"), col_success),
            Setup::Running(_) => (tr("Installing"), palette::accent_star()),
            Setup::Needed => (tr("Setup needed"), palette::accent_star()),
            Setup::Failed { .. } => (tr("Error"), col_danger),
        };
        let version_val = format!(
            "Meridian {} · MC {}",
            crate::launcher_backend::VERSION,
            self.backend.profile_game(&self.backend.selected_profile())
        );
        let (files_val, files_col) = match setup {
            Setup::Ready => (tr("Ready"), col_success),
            Setup::Running(_) => (tr("Installing"), palette::accent_star()),
            Setup::Needed => (tr("Not installed"), palette::muted()),
            Setup::Failed { .. } => (tr("Failed"), col_danger),
        };
        let selected_id = self.backend.selected_profile();
        let active_profile = profiles
            .iter()
            .find(|p| p.id == selected_id)
            .or_else(|| profiles.first());
        let profile_name = active_profile.map_or_else(|| selected_id.clone(), |p| p.name.clone());
        let profile_stats = active_profile.map_or_else(String::new, profile_stats_line);
        let cache_val = match self.backend.reclaimable().filter(|&bytes| bytes > 0) {
            Some(bytes) => format_size(bytes),
            None => tr("Clean").to_owned(),
        };
        let lang = self.backend.language();
        let adapter = crate::gfx::adapter();
        let graphics = adapter.as_ref().map_or_else(
            || tr("Unavailable").to_owned(),
            |adapter| format!("{} · {}", adapter.name, adapter.backend),
        );
        let driver = adapter
            .as_ref()
            .map(|adapter| adapter.driver.as_str())
            .filter(|driver| !driver.is_empty())
            .unwrap_or_else(|| tr("Unavailable"));
        let ui_val = format!(
            "{} · {} · {}",
            lang.name(),
            if ui_theme::pixel_font() {
                tr("Pixel")
            } else {
                tr("Modern")
            },
            if self.motion.on.get() {
                tr("Anim On")
            } else {
                tr("Anim Off")
            }
        );

        let cells: [(&str, String, u32); 6] = [
            ("Graphics", graphics, palette::text()),
            ("Driver", driver.to_owned(), palette::text()),
            ("Profile", profile_name, palette::text()),
            ("Contents", profile_stats, palette::text()),
            ("Game files", files_val.to_owned(), files_col),
            ("Install cache", cache_val, palette::text()),
        ];

        HealthReport { badge: (badge_lbl, badge_col), cells, version: version_val, interface: ui_val }
    }

    pub(super) fn phone_settings_sheet_layout(
        &self, kind: SettingsSheetKind, viewport: (f32, f32), safe: super::SafeInsets,
    ) -> Option<SettingsSheetLayout> {
        let (body, min_body, footer) = match kind {
            SettingsSheetKind::GameLog => return SettingsSheetLayout::game_log(
                viewport, (safe.left, safe.top, safe.right, safe.bottom), self.log_search_open,
            ),
            SettingsSheetKind::Health => (HEALTH_BODY, 46.0, if self.diagnostics.is_some() { 86.0 } else { 64.0 }),
            SettingsSheetKind::Language => (336.0, 56.0, 8.0),
            SettingsSheetKind::ModDetails => {
                let body = self.phone_mod_details_body.borrow();
                let body = body.as_ref()?;
                (body.height().clamp(75.0, 300.0), 46.0, if body.add.is_some() { 72.0 } else { 12.0 })
            },
        };
        SettingsSheetLayout::new(viewport, (safe.left, safe.top, safe.right, safe.bottom), body, min_body, footer)
    }

    pub(super) fn phone_settings_sheet_scroll_limit(&self, frame: SettingsSheetFrame) -> f32 {
        match frame.kind {
            SettingsSheetKind::Health => (HEALTH_BODY - frame.layout.body.h).max(0.0),
            SettingsSheetKind::Language | SettingsSheetKind::GameLog => 0.0, // Independent scroll positions.
            SettingsSheetKind::ModDetails => self.phone_mod_details_body.borrow().as_ref()
                .map_or(0.0, |body| (body.height() - frame.layout.body.h).max(0.0)),
        }
    }

    pub(super) fn close_phone_settings_sheet(&mut self, kind: SettingsSheetKind) {
        match kind {
            SettingsSheetKind::GameLog => self.close_game_log(),
            SettingsSheetKind::Health => self.health_modal_open = false,
            SettingsSheetKind::Language => self.language_popup_open = false,
            SettingsSheetKind::ModDetails => { self.mod_details = None; }
        }
        if !self.motion.on.get() { self.phone_settings_sheet.reset(); }
    }

    pub(super) fn scroll_sheet_rows(&mut self, kind: SettingsSheetKind, dy: f32) {
        match kind {
            SettingsSheetKind::Language => self.scroll_language_picker(dy),
            SettingsSheetKind::GameLog => self.scroll_game_log(dy),
            _ => {} // Other sheet content uses the built-in offset.
        }
    }

    pub(super) fn scroll_language_picker(&mut self, dy: f32) {
        let at = (self.language_scroll as f32 + self.language_fraction - dy / self.language_step.get())
            .clamp(0.0, self.scroll_max.get() as f32);
        self.language_scroll = at.floor() as usize;
        self.language_fraction = at.fract();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_phone_settings_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, frame: SettingsSheetFrame,
        setup: &Setup, profiles: &[Profile], col_success: u32, col_danger: u32,
    ) {
        use phone_settings_sheet::TAP;
        let g = frame.layout;
        let (w, h) = g.window;
        let y = g.top();
        let start_hit = hits.len();
        if let Some(p) = ui.paint() {
            // Keep the existing underlay sharp. Dim it without setting the batch blur marker.
            p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, (154.0 * frame.shown).round() as u8));
        }
        let start = motion::mark(ui);
        let header = g.header;
        let mod_body = self.phone_mod_details_body.borrow();
        let (title, close) = match frame.kind {
            SettingsSheetKind::GameLog => (tr("Game log"), ButtonId::CloseLog),
            SettingsSheetKind::Health => (tr("Runtime Health"), ButtonId::CloseHealthModal),
            SettingsSheetKind::Language => (tr("Language"), ButtonId::CloseLanguagePicker),
            SettingsSheetKind::ModDetails => (mod_body.as_ref().map_or(tr("Mod details"), |body| body.title.as_str()), ButtonId::CloseModDetails),
        };
        let report = (frame.kind == SettingsSheetKind::Health)
            .then(|| self.health_report(setup, profiles, col_success, col_danger));
        let done_w = 74.0;
        if let Some(p) = ui.paint() {
            let plate = color::hex(0x202020, 255);
            p.rounded(0.0, y, w, h - y, 20.0, plate);
            p.rounded(0.0, y + 20.0, w, h - y - 20.0, 0.0, plate);
            p.rounded(w * 0.5 - 19.0, y + 11.0, 38.0, 4.0, 2.0, color::hex(0xffffff, 72));
            let room = header.w - done_w - 10.0;
            let fit = truncate_to_fit(p, Face::SemiBold, 20.0, title, room);
            let title_y = header.y;
            let title_h = if report.is_some() || frame.kind == SettingsSheetKind::GameLog { 26.0 } else { TAP };
            p.text_line(Face::SemiBold, 20.0, title_h, header.x, title_y, palette::text(), &fit);
            if let Some(report) = &report {
                let (label, ink) = report.badge;
                let label = truncate_to_fit(p, Face::SemiBold, 10.5, label, room - 14.0);
                let badge_w = p.measure(Face::SemiBold, 10.5, &label) + 14.0;
                let badge_y = header.y + 26.0;
                p.rounded(header.x, badge_y, badge_w, 18.0, 9.0, color::with_alpha(ink, 0.18));
                p.text_line(Face::SemiBold, 10.5, 18.0, header.x + 7.0, badge_y, ink, &label);
            }
            p.rounded(0.0, g.body.y - 1.0, w, 1.0, 0.0, color::hex(0x383838, 255));
        }
        // A visually compact Done pill with a full Android target.
        let done = HitRect { id: close, x: header.x + header.w - done_w, y: header.y, w: done_w, h: TAP };
        if let Some(p) = ui.paint() {
            let fill = if done.contains(p.cursor) { 0x424242 } else { 0x333333 };
            p.rounded(done.x, done.y + 6.0, done.w, 36.0, 18.0, color::hex(fill, 255));
            let label = truncate_to_fit(p, Face::Medium, 14.0, tr("Done"), done.w - 12.0);
            let tx = done.x + (done.w - p.measure(Face::Medium, 14.0, &label)) * 0.5;
            p.text_line(Face::Medium, 14.0, done.h, tx, done.y, palette::text(), &label);
        }
        hits.push(done);

        if let Some(report) = report {
            self.draw_phone_health_body(ui, hits, frame, report, (col_success, col_danger));
        } else if frame.kind == SettingsSheetKind::GameLog {
            self.draw_phone_game_log(ui, hits, g, col_danger);
        } else if frame.kind == SettingsSheetKind::ModDetails {
            if let Some(body) = mod_body.as_ref() {
                let limit = (body.height() - g.body.h).max(0.0);
                body.draw(ui, frame, self.phone_settings_sheet.offset(limit));
                if let Some((label, open)) = &body.add {
                    let (y, w) = (g.body.y + g.body.h + 12.0, g.body.w);
                    if *open {
                        super::widgets::draw_button(ui, hits, ButtonId::AddDetailsMod, g.body.x, y, w, 48.0,
                            super::widgets::Tone::Primary, label);
                    } else if let Some(p) = ui.paint() {
                        let label = truncate_to_fit(p, Face::Medium, 14.0, label, w);
                        p.text_centered(Face::Medium, 14.0, g.body.x + w * 0.5, y + 15.0, palette::muted(), &label);
                    }
                }
            }
        } else {
            let g = g.body;
            let previous_max = self.scroll_max.get();
            // Reuse the full-size native rows, font support, state badges and selected language.
            self.draw_language_picker(ui, hits, g.x, g.y, g.w, g.h, col_success, true);
            if !frame.opening { self.scroll_max.set(previous_max); }
        }

        motion::shape(ui, start, 1.0, 0.0, frame.travel(), 1.0, 0.0, 0.0);
        if !frame.actionable() {
            hits.truncate(start_hit); // Never tap through partially slid-in or outgoing controls.
        }
    }

    fn draw_phone_health_body(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, frame: SettingsSheetFrame,
        report: HealthReport, (col_success, col_danger): (u32, u32),
    ) {
        use phone_settings_sheet::TAP;
        let g = frame.layout;
        let r = g.body;
        let limit = self.phone_settings_sheet_scroll_limit(frame);
        let offset = self.phone_settings_sheet.offset(limit);
        let content_top = r.y - offset;
        let start = ui.paint().map(|p| p.batch.vertices.len());
        if let Some(p) = ui.paint() {
            let scroll_w = if limit > 0.0 { 9.0 } else { 0.0 };
            // One line each, so a long driver name or profile summary isn't cut off.
            let rows = report.cells.into_iter().chain([
                (tr("Version"), report.version, palette::text()),
                (tr("Launcher"), report.interface, palette::text()),
            ]);
            for (i, (label, value, ink)) in rows.enumerate() {
                let y = content_top + i as f32 * HEALTH_ROW;
                let label = truncate_to_fit(p, Face::Regular, 14.0, label, (r.w - scroll_w) * 0.4);
                let label_w = p.measure(Face::Regular, 14.0, &label);
                let value = truncate_to_fit(p, Face::Medium, 14.0, &value, r.w - scroll_w - label_w - 14.0);
                let value_w = p.measure(Face::Medium, 14.0, &value);
                p.text_line(Face::Regular, 14.0, HEALTH_ROW, r.x, y, palette::value(), &label);
                p.text_line(Face::Medium, 14.0, HEALTH_ROW, r.x + r.w - scroll_w - value_w, y, ink, &value);
            }
            draw_scrollbar(p, r.x + r.w - 4.0, r.y, r.h, r.h as usize, HEALTH_BODY as usize, offset as usize);
        }
        super::widgets::clip_list_paint(ui, start, r.x, r.y, r.w, r.h);

        let footer = g.footer;
        let export_y = footer.bottom() - TAP - 8.0;
        if let Some(p) = ui.paint() {
            p.rounded(0.0, footer.y, g.window.0, 1.0, 0.0, color::hex(0x383838, 255));
            if self.diagnostics_exporting {
                let label = tr("Exporting.");
                let tw = p.measure(Face::Medium, 14.0, label);
                p.text_line(Face::Medium, 14.0, TAP, footer.x + (footer.w - tw) * 0.5,
                    export_y, palette::value(), label);
            } else if let Some(result) = &self.diagnostics {
                let (text, ok) = diagnostics_status_for(result, false);
                let fit = truncate_to_fit(p, Face::Regular, 12.0, &text, footer.w);
                p.text_line(Face::Regular, 12.0, 22.0, footer.x, footer.y + 4.0,
                    if ok { col_success } else { col_danger }, &fit);
            }
        }
        if !self.diagnostics_exporting {
            draw_button(ui, hits, ButtonId::ExportDiagnostics, footer.x, export_y, footer.w,
                TAP, Tone::Primary, tr("Export Diagnostics ZIP"));
        }
    }

    /// Runtime Health modal: version, game files, active profile, install cache, launcher UI,
    /// and a quick diagnostics ZIP export CTA.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_health_modal(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        setup: &Setup,
        profiles: &[Profile],
        col_success: u32,
        col_danger: u32,
    ) {
        let compact_v = avail_h < 300.0;
        let pad = if compact_v { 14.0 } else { 18.0 };
        let card_h = (if compact_v { 216.0_f32 } else { 252.0 }).min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        if let Some(p) = ui.paint() {
            p.rounded(x, cy_top, w, card_h, 16.0, palette::card_solid());
            p.border(x, cy_top, w, card_h, 16.0, palette::border());
        }

        let inner_x = x + pad;
        let inner_w = (w - pad * 2.0).max(160.0);
        let hdr_h = 28.0;
        let hdr_y = cy_top + pad;
        let done_w = 72.0;
        draw_button(
            ui,
            hits,
            ButtonId::CloseHealthModal,
            inner_x + inner_w - done_w,
            hdr_y,
            done_w,
            hdr_h,
            Tone::Secondary,
            tr("Done"),
        );

        let HealthReport { badge: (badge_lbl, badge_col), cells, version, interface } =
            self.health_report(setup, profiles, col_success, col_danger);
        if let Some(p) = ui.paint() {
            let bw = p.measure(Face::SemiBold, 10.5, badge_lbl) + 16.0;
            let title_room = (inner_w - done_w - 18.0 - bw).max(48.0);
            let fit_title =
                truncate_to_fit(p, Face::SemiBold, 16.5, tr("Runtime Health"), title_room);
            let tw = p.measure(Face::SemiBold, 16.5, &fit_title);
            p.text_line(
                Face::SemiBold,
                16.5,
                hdr_h,
                inner_x,
                hdr_y,
                palette::text(),
                &fit_title,
            );
            let bx = inner_x + tw + 10.0;
            let badge_h = 21.0;
            let badge_y = hdr_y + ((hdr_h - badge_h) * 0.5).round();
            p.rounded(
                bx,
                badge_y,
                bw,
                badge_h,
                6.0,
                color::with_alpha(badge_col, 0.16),
            );
            p.border(
                bx,
                badge_y,
                bw,
                badge_h,
                6.0,
                color::with_alpha(badge_col, 0.65),
            );
            p.text_line(
                Face::SemiBold,
                10.5,
                badge_h,
                bx + 8.0,
                badge_y,
                badge_col,
                badge_lbl,
            );
        }

        let cta_h = 32.0;
        let cta_y = cy_top + card_h - pad - cta_h;
        let grid_gap_v = if compact_v { 6.0 } else { 10.0 };
        let rows_top = hdr_y + hdr_h + grid_gap_v;
        let rows_bottom = cta_y - grid_gap_v;
        let row_h = ((rows_bottom - rows_top) / 3.0).floor().max(26.0);

        if let Some(p) = ui.paint() {
            let col_gap = 16.0;
            let col_w = (inner_w - col_gap) * 0.5;
            let key_y_off = if compact_v { 2.0 } else { 4.0 };
            let val_y_off = if compact_v { 15.0 } else { 19.0 };
            for (i, (key, val, val_col)) in cells.iter().enumerate() {
                let row = i / 2;
                let col = i % 2;
                let cx = inner_x + col as f32 * (col_w + col_gap);
                let ry = rows_top + row as f32 * row_h;
                if row < 2 {
                    p.rounded(
                        cx,
                        ry + row_h - 1.0,
                        col_w,
                        1.0,
                        0.0,
                        palette::border_subtle(),
                    );
                }
                let fit_k = truncate_to_fit(p, Face::Medium, 10.0, key, col_w);
                p.text_line(
                    Face::Medium,
                    10.0,
                    12.0,
                    cx,
                    ry + key_y_off,
                    palette::muted(),
                    &fit_k,
                );
                let fit_v = truncate_to_fit(p, Face::Mono, 12.0, val, col_w);
                p.text_line(Face::Mono, 12.0, 16.0, cx, ry + val_y_off, *val_col, &fit_v);
            }
        }

        let cta_w = 186.0_f32.min(inner_w * 0.55);
        let (left_text, left_col) = if self.diagnostics_exporting {
            (tr("Exporting…").to_owned(), palette::muted())
        } else if let Some(result) = &self.diagnostics {
            let (text, ok) = diagnostics_status_for(result, self.desktop);
            (text, if ok { col_success } else { col_danger })
        } else {
            (format!("{version} · {interface}"), palette::muted())
        };
        if let Some(p) = ui.paint() {
            let room = if self.diagnostics_exporting {
                inner_w
            } else {
                (inner_w - cta_w - 12.0).max(40.0)
            };
            let fit = truncate_to_fit(p, Face::Regular, 11.0, &left_text, room);
            p.text_line(Face::Regular, 11.0, cta_h, inner_x, cta_y, left_col, &fit);
        }
        if !self.diagnostics_exporting {
            draw_button(
                ui,
                hits,
                ButtonId::ExportDiagnostics,
                inner_x + inner_w - cta_w,
                cta_y,
                cta_w,
                cta_h,
                Tone::Primary,
                tr("Export Diagnostics ZIP"),
            );
        }
    }
}

/// Description for a Settings -> Game row (`idx`), adapted for desktop copy when needed.
pub(super) fn game_option_description(idx: u8, desktop: bool) -> &'static str {
    match idx {
        0 => "Held torches and glowing items light nearby blocks.",
        1 => "Shows your X, Y, Z position in the corner.",
        2 if desktop => "Adds a one-click sort button to inventories and chests.",
        2 => "Adds a one-tap sort button to inventories and chests.",
        3 => "Renders distant terrain beyond your render distance.",
        4 => "Automatically jumps over one-block ledges while walking.",
        5 => "Pauses sound and saves when switching away from Meridian.",
        6 if desktop => "Balances power use against target frame rate.",
        6 => "Balances battery life against target frame rate.",
        7 => "Preferred display refresh rate on Android.",
        _ => "",
    }
}

/// Status text for Settings' Diagnostics row: `(text, ok)` where `ok` uses the success colour
/// and `false` uses the danger colour.
#[cfg(test)]
pub(super) fn diagnostics_status(result: &Result<String, String>) -> (String, bool) {
    diagnostics_status_for(result, false)
}

pub(super) fn diagnostics_status_for(
    result: &Result<String, String>,
    desktop: bool,
) -> (String, bool) {
    match result {
        Ok(file) if desktop => (trf("Saved {file}", &[("file", file)]), true),
        Ok(file) => (trf("Shared {file}", &[("file", file)]), true),
        Err(err) => (err.clone(), false),
    }
}

/// Rows retain their physical positions while the viewport clips partial rows.
struct Rows {
    y: f32,
    top: f32,
    end: f32,
}

impl Rows {
    fn next(&mut self, step: f32, h: f32) -> Option<f32> {
        let y = self.y;
        self.y += step;
        (y < self.end && y + h > self.top).then_some(y)
    }
}
