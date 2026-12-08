//! The launcher's shell on a PC (R1, `docs/plans/r1-desktop-launcher-2026-11-30.md`): where PC
//! launchers put things. The pages in a left sidebar with Settings at its bottom, the account and
//! the setup chip at the top right, and Play beside the profile picker on Home's card. The phone's
//! top bar and dock don't show. Same palette, icons and words as the phone.

use super::widgets::{
    Canvas, HitRect, RailIcon, draw_icon_home, draw_icon_profiles, draw_icon_settings,
    draw_icon_skins, draw_north_star_badge, effective_profile_state, palette, profile_badge_parts,
    profile_stats_line, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher, Route, draw_setup_chip};
use crate::launcher_backend::{
    Account, Profile, ProfileState, Setup,
    i18n::tr,
};
use crate::ui_theme::{Face, color};

/// The sidebar's width, the account row's height and the page column's widest and margin (dp).
const SIDE_W: f32 = 196.0;
const TOP: f32 = 60.0;
const PAGE_MAX: f32 = 1040.0;
const PAGE_PAD: f32 = 24.0;
/// Scale from the 1024x576 dp design grid to a window of `width` x `height` physical pixels,
/// clamped to at least 1.0 (down to 1024x576 uses 1.0; larger windows scale up cleanly).
pub fn density(width: u32, height: u32) -> f32 {
    (width as f32 / 1024.0)
        .min(height as f32 / 576.0)
        .max(1.0)
}
/// Home's card: its height, and Play's and the picker's.
const CARD_H: f32 = 132.0;
const PLAY_W: f32 = 176.0;
const BUTTON_H: f32 = 46.0;

/// Where a page goes on a PC: right of the sidebar, under the account row, at most
/// [`PAGE_MAX`] wide and centred in what is left. (x, y, w, h).
pub(super) fn frame(ui_w: f32, ui_h: f32) -> (f32, f32, f32, f32) {
    let room = ui_w - SIDE_W;
    let x = SIDE_W + PAGE_PAD.max(((room - PAGE_MAX) * 0.5).round());
    let w = PAGE_MAX.min(room - PAGE_PAD * 2.0).max(280.0);
    (x, TOP, w, (ui_h - TOP - 20.0).max(0.0))
}

impl MobileLauncher {
    /// The left sidebar: the logo and "Meridian", Home, Profiles and Skins, and Settings at the
    /// bottom under a rule.
    pub(super) fn draw_side_bar(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, ui_h: f32) {
        let logo_hit = HitRect {
            id: ButtonId::GoHome,
            x: 10.0,
            y: 12.0,
            w: SIDE_W - 20.0,
            h: 36.0,
        };
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, SIDE_W, ui_h, 0.0, palette::rail());
            p.rounded(SIDE_W - 1.0, 0.0, 1.0, ui_h, 0.0, palette::border_subtle());
            if logo_hit.contains(p.cursor) {
                p.rounded(
                    logo_hit.x,
                    logo_hit.y,
                    logo_hit.w,
                    logo_hit.h,
                    9.0,
                    palette::surface_hover(),
                );
            }
            draw_north_star_badge(p, 16.0, 17.0, 26.0);
            p.text_line(Face::SemiBold, 15.0, 26.0, 52.0, 17.0, palette::text(), "Meridian");
            p.rounded(16.0, ui_h - 61.0, SIDE_W - 32.0, 1.0, 0.0, palette::border_subtle());
        }
        hits.push(logo_hit);
        let route = self.route;
        let items = [
            (ButtonId::GoHome, RailIcon::Home, tr("Home"), route == Route::Home),
            (ButtonId::OpenMods, RailIcon::Mods, tr("Profiles"), route == Route::Mods),
            (ButtonId::OpenSkins, RailIcon::Skins, tr("Skins"), route == Route::Skins),
        ];
        for (i, (id, icon, label, active)) in items.into_iter().enumerate() {
            draw_side_item(ui, hits, id, 70.0 + i as f32 * 40.0, active, icon, label);
        }
        draw_side_item(
            ui,
            hits,
            ButtonId::OpenSettings,
            ui_h - 52.0,
            route == Route::Settings,
            RailIcon::Settings,
            tr("Settings"),
        );
    }

    /// The row above the page: the page's title at the left; the setup chip and the account at
    /// the right (`turn`: the account list's openness, which turns its chevron).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_account_row(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        ui_w: f32,
        ui_h: f32,
        account: &Option<Account>,
        setup: &Setup,
        turn: f32,
        col_success: u32,
        col_danger: u32,
    ) {
        let (x, _, w, _) = frame(ui_w, ui_h);
        let (y, h): (f32, f32) = (10.0, 40.0);
        let title = match self.route {
            Route::Mods => Some(tr("Profiles")),
            Route::Skins => Some(tr("Skins")),
            Route::Settings => Some(tr("Settings")),
            Route::Home | Route::AccountSwitcher => None,
        };
        // The account's width follows its name: the head, the text and the chevron.
        let (name, sub) = match account {
            Some(a) => (super::widgets::account_short(a), super::widgets::account_provider_tag(a)),
            None => (tr("Account"), tr("Not signed in")),
        };
        let head = (h - 8.0).clamp(28.0, 38.0);
        let text_w = ui
            .ro()
            .measure(Face::SemiBold, 13.5, name)
            .max(ui.ro().measure(Face::Regular, 10.5, sub));
        let acct_w = (head + 42.0 + text_w).ceil().min(260.0);
        let acct_x = x + w - acct_w;
        let title_x = if self.route == Route::Settings {
            super::settings::column(x, w).0
        } else {
            x
        };
        if let (Some(title), Some(p)) = (title, ui.paint()) {
            let fit = truncate_to_fit(
                p,
                Face::SemiBold,
                19.0,
                title,
                (acct_x - title_x - 160.0).max(80.0),
            );
            p.text_line(Face::SemiBold, 19.0, h, title_x, y, palette::text(), &fit);
        }
        draw_setup_chip(ui, hits, acct_x - 12.0, y + 7.0, 26.0, setup, col_success, col_danger);
        self.draw_account_button(ui, hits, acct_x, y, acct_w, h, account, turn);
    }

    /// Home's card on a PC: the selected profile's name, status and stats, and at its right the
    /// profile picker beside Play (the dock's own two). Returns its height.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_home_card(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        setup: &Setup,
        profiles: &[Profile],
        col_success: u32,
        col_danger: u32,
    ) -> f32 {
        let selected_id = self.backend.selected_profile();
        let selected = profiles
            .iter()
            .find(|p| p.id == selected_id)
            .or_else(|| profiles.first());
        let state = selected.map_or(ProfileState::Available, |p| effective_profile_state(p, setup));
        let pick_w = (w * 0.26).clamp(150.0, 240.0);
        let play_x = x + w - 24.0 - PLAY_W;
        let pick_x = play_x - 10.0 - pick_w;
        let by = y + ((CARD_H - BUTTON_H) * 0.5).round();
        if let Some(p) = ui.paint() {
            p.rounded(x, y, w, CARD_H, 16.0, palette::card());
            p.border(x, y, w, CARD_H, 16.0, palette::border_subtle());
            let room = (pick_x - x - 40.0).max(60.0);
            let name = selected.map_or(tr("Vanilla"), |prof| prof.name.as_str());
            let fit = truncate_to_fit(p, Face::SemiBold, 26.0, name, room);
            p.text_line(Face::SemiBold, 26.0, 34.0, x + 24.0, y + 28.0, palette::text(), &fit);
            let (badge, bcol) = profile_badge_parts(&state, true, col_success, col_danger);
            let (bh, bx, bdy) = (21.0, x + 24.0, y + 72.0);
            let bw = p.measure(Face::Medium, 10.5, &badge) + 16.0;
            p.rounded(bx, bdy, bw, bh, 6.0, color::with_alpha(bcol, 0.16));
            p.border(bx, bdy, bw, bh, 6.0, color::with_alpha(bcol, 0.65));
            let btw = p.measure(Face::Medium, 10.5, &badge);
            p.text_line(Face::Medium, 10.5, bh, bx + ((bw - btw) * 0.5).round(), bdy, bcol, &badge);
            let (line, ink) = match (&self.status_note, selected) {
                (Some(note), _) => (note.clone(), palette::accent_star()),
                (None, Some(prof)) => (profile_stats_line(prof), palette::muted()),
                (None, None) => (String::new(), palette::muted()),
            };
            let fit = truncate_to_fit(p, Face::Mono, 11.5, &line, room - bw - 10.0);
            p.text_line(Face::Mono, 11.5, bh, bx + bw + 10.0, bdy, ink, &fit);
        }
        let turn = if self.profile_popup_open { 1.0 } else { 0.0 };
        self.draw_profile_pill(
            ui, hits, pick_x, by, pick_w, BUTTON_H, setup, profiles, false, turn, col_success,
            col_danger,
        );
        let account = self.backend.account();
        self.draw_play_action(ui, hits, play_x, by, PLAY_W, BUTTON_H, &account, setup, profiles);
        self.desk_pill.set(Some((pick_x, by, pick_w + 10.0 + PLAY_W, BUTTON_H)));
        CARD_H
    }
}

/// One of the sidebar's pages: its icon and name, lit when it's the page shown.
fn draw_side_item(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    y: f32,
    active: bool,
    icon: RailIcon,
    label: &str,
) {
    let (x, w, h) = (10.0, SIDE_W - 20.0, 36.0);
    let hit = HitRect { id, x, y, w, h };
    if let Some(p) = ui.paint() {
        let hovered = hit.contains(p.cursor);
        if active {
            p.rounded(x, y, w, h, 9.0, color::with_alpha(palette::accent(), 0.20));
            p.border(x, y, w, h, 9.0, color::with_alpha(palette::accent_star(), 0.68));
        } else if hovered {
            p.rounded(x, y, w, h, 9.0, palette::surface_hover());
        }
        let ink = if active {
            palette::text()
        } else if hovered {
            palette::body()
        } else {
            palette::muted()
        };
        let icon_col = if active { palette::accent_star() } else { ink };
        let (cx, cy) = (x + 20.0, y + h * 0.5);
        match icon {
            RailIcon::Home => draw_icon_home(p, cx, cy, 16.0, icon_col),
            RailIcon::Mods => draw_icon_profiles(p, cx, cy, 16.0, icon_col),
            RailIcon::Skins => draw_icon_skins(p, cx, cy, 16.0, icon_col),
            RailIcon::Settings => draw_icon_settings(p, cx, cy, 16.0, icon_col),
        }
        let face = if active { Face::SemiBold } else { Face::Medium };
        let fit = truncate_to_fit(p, face, 13.5, label, w - 48.0);
        p.text_line(face, 13.5, h, x + 40.0, y, ink, &fit);
    }
    hits.push(hit);
}
