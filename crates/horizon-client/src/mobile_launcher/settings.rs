//! Skins preview and Launcher Settings views.

use super::widgets::{
    Canvas, HitRect, Tone, account_provider_tag, account_short, blank_skin, draw_button,
    draw_icon_star_diamond, draw_input_box, draw_m3_switch, draw_plate, draw_player_head,
    draw_scrollbar, draw_segmented, draw_skin_3d, draw_switch, draw_turntable_glow, format_size,
    palette, profile_stats_line, truncate_to_fit, wrap_lines,
};
use super::{ButtonId, MobileLauncher, PendingOpenPrompt, SettingsTab};
use crate::launcher_backend::{
    Account, CapeState, ImportKind, Language, LanguageDownload, Profile, SKIN_SLOTS, Setup,
    SkinUpload,
    i18n::{self, tr, trf},
};
use crate::ui_theme::{self, Face, color};

/// The centred Settings column inside `(x, w)`: at most 740 dp wide.
pub(super) fn column(x: f32, w: f32) -> (f32, f32) {
    let shell_w = w.min(740.0);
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
        let (ctl_w, mid_x, mid_w, wardrobe) = if ms_or_offline {
            let col_gap = if w < 720.0 { 12.0 } else { 16.0 };
            let ctl_w = (w * 0.25).clamp(160.0, 216.0);
            let mid_w_target = (w * 0.27).clamp(148.0, 248.0);
            let gw = (w - ctl_w - mid_w_target - 2.0 * col_gap).max(186.0);
            let gx = ix + w - gw;
            let mid_x = ctl_x + ctl_w + col_gap;
            let mid_w = (gx - col_gap - mid_x).max(96.0);
            (ctl_w, mid_x, mid_w, Some((gx, gw)))
        } else {
            let col_gap = if w < 720.0 { 16.0 } else { 24.0 };
            let ctl_w = (w * 0.36).clamp(180.0, 260.0).min((w - 112.0).max(140.0));
            let mid_x = ctl_x + ctl_w + col_gap;
            let mid_w = (ix + w - mid_x).max(96.0);
            (ctl_w, mid_x, mid_w, None)
        };

        self.skin_drag_bounds.set(Some((mid_x, cy, mid_w, tile_h)));

        let texel = ((tile_h - 6.0) / 32.5)
            .min((mid_w - 6.0) / 16.5)
            .clamp(2.0, 14.5);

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

                if let Some((gx, gw)) = wardrobe {
                    // Six saved-skin slots (3x2) on the right.
                    let slot_gap = 7.0;
                    let grid_h = tile_h.min(340.0);
                    let grid_y = cy + ((tile_h - grid_h) * 0.5).max(0.0).round();
                    let slot_w = ((gw - 2.0 * slot_gap) / 3.0).floor().max(54.0);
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
        } else {
            column(x, w)
        };
        let mut cy = cy_top
            + if onboarding {
                if compact_v { 10.0 } else { 20.0 }
            } else {
                0.0
            };
        if onboarding {
            let hdr_h = if compact_v { 32.0 } else { 38.0 };
            draw_button(
                ui,
                hits,
                ButtonId::SettingsBack,
                inner_x,
                cy,
                96.0,
                hdr_h,
                Tone::Secondary,
                tr("Back"),
            );
            if let Some(p) = ui.paint() {
                p.text_line(
                    Face::SemiBold,
                    if compact_v { 19.0 } else { 22.0 },
                    hdr_h,
                    inner_x + 112.0,
                    cy,
                    palette::text(),
                    tr("Launcher Settings"),
                );
            }
            cy += hdr_h + if compact_v { 10.0 } else { 18.0 };
        }

        // One list: each row's name on the left, its control flush on the right.
        let row_h: f32 = if compact_v { 36.0 } else { 42.0 };
        let ctl_h: f32 = 28.0;
        let card_end = cy_top + card_h - 6.0;
        // Typing the game's arguments with the keyboard up: that field is all that shows.
        let typing_args = self.game_args_focused && avail_h < 220.0;
        let ui_size = ui_theme::sizes().ui;

        // Signed-in Settings splits into Launcher, Game, and Files tabs so phone screens reach
        // every switch without scrolling through twenty rows.
        let active_tab = if onboarding || typing_args {
            SettingsTab::Launcher
        } else {
            let tab_h = if compact_v { 26.0 } else { 30.0 };
            let seg_w = 240.0_f32.min((inner_w - 90.0).max(150.0));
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
                seg_w,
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
            );
            if let Some(p) = ui.paint() {
                let sel_id = self.backend.selected_profile();
                let prof_name = self
                    .backend
                    .profiles()
                    .into_iter()
                    .find(|pr| pr.id == sel_id)
                    .map(|pr| pr.name)
                    .unwrap_or(sel_id);
                let room = (inner_x + inner_w - (inner_x + seg_w + 12.0)).max(24.0);
                let fit = truncate_to_fit(p, Face::Mono, 11.5, &prof_name, room);
                let tw = p.measure(Face::Mono, 11.5, &fit);
                p.text_line(
                    Face::Mono,
                    11.5,
                    tab_h,
                    inner_x + inner_w - tw,
                    cy,
                    palette::muted(),
                    &fit,
                );
            }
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

        let g_row_h: f32 = if compact_v { 40.0 } else { 48.0 };
        let f_row_h: f32 = if compact_v { 36.0 } else { 44.0 };
        let status_shown = self.file_busy || self.file_status.is_some();
        let content_h = match active_tab {
            SettingsTab::Game => {
                // Six switches and up to two value buttons (Performance Mode, and Android-only Refresh Rate).
                let rows = if self.desktop { 7.0 } else { 8.0 };
                let content_h = rows * g_row_h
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
                    let mut content_h = 3.0 * row_h + lang_err_h;
                    if !onboarding {
                        content_h += row_h + error_h;
                    }
                    if free_shown {
                        content_h += row_h;
                    }
                    if full {
                        let about_rows = if self.desktop { 4.0 } else { 5.0 };
                        content_h += about_rows * row_h + 26.0;
                    }
                    content_h
                }
            }
        };
        let viewport_h = (card_end - cy_list).max(0.0);
        let max_scroll = (content_h - viewport_h).max(0.0);
        self.settings_scroll_max.set(max_scroll);
        let offset = self.settings_scroll.min(max_scroll);
        let right_pad = if max_scroll > 0.0 { 12.0 } else { 0.0 };
        let ctl_right = inner_x + inner_w - right_pad;
        let list_w = inner_w - right_pad;

        // A row's name, and the hairline under the row (`h` tall).
        let name = |ui: &mut Canvas<'_, '_>, cy: f32, h: f32, text: &str| {
            if let Some(p) = ui.paint() {
                let line = palette::border_subtle();
                p.rounded(inner_x, cy + h - 1.0, list_w, 1.0, 0.0, line);
                p.text_line(Face::Medium, ui_size, h, inner_x, cy, palette::text(), text);
            }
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
        let finish_list = |ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>| {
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
            if max_scroll > 0.0
                && let Some(p) = ui.paint()
            {
                draw_scrollbar(
                    p,
                    inner_x + inner_w - 4.0,
                    cy_list,
                    viewport_h.max(16.0),
                    viewport_h.ceil() as usize,
                    content_h.ceil() as usize,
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
            let switch_w = 46.0;
            let switch_h = 26.0;
            let text_w = (ctl_right - switch_w - 14.0 - inner_x).max(80.0);
            for (idx, title, desc, on) in items {
                if let Some(ry) = rows.next(g_row_h, g_row_h) {
                    if let Some(p) = ui.paint() {
                        p.rounded(
                            inner_x,
                            ry + g_row_h - 1.0,
                            list_w,
                            1.0,
                            0.0,
                            palette::border_subtle(),
                        );
                        let fit_t = truncate_to_fit(p, Face::Medium, ui_size, title, text_w);
                        p.text_line(
                            Face::Medium,
                            ui_size,
                            20.0,
                            inner_x,
                            ry + if compact_v { 2.0 } else { 5.0 },
                            palette::text(),
                            &fit_t,
                        );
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
                    let sy = ry + ((g_row_h - switch_h) * 0.5).round();
                    draw_m3_switch(
                        ui,
                        hits,
                        ButtonId::ToggleGameOption(idx),
                        ctl_right - switch_w,
                        sy,
                        switch_w,
                        switch_h,
                        on,
                    );
                }
            }
            // The same rows with a value button that cycles the choice, in the list's 28dp style.
            for (idx, title, desc, val_label) in selectors {
                if self.desktop && idx == 7 {
                    continue;
                }
                if let Some(ry) = rows.next(g_row_h, g_row_h) {
                    let bx = buttons(
                        ui,
                        hits,
                        ry,
                        g_row_h,
                        &[(ButtonId::ToggleGameOption(idx), val_label, Tone::Secondary)],
                    );
                    if let Some(p) = ui.paint() {
                        let text_w = (bx - 14.0 - inner_x).max(80.0);
                        p.rounded(
                            inner_x,
                            ry + g_row_h - 1.0,
                            list_w,
                            1.0,
                            0.0,
                            palette::border_subtle(),
                        );
                        let fit_t = truncate_to_fit(p, Face::Medium, ui_size, title, text_w);
                        p.text_line(
                            Face::Medium,
                            ui_size,
                            20.0,
                            inner_x,
                            ry + if compact_v { 2.0 } else { 5.0 },
                            palette::text(),
                            &fit_t,
                        );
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
            finish_list(ui, hits);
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
                if (crate::launcher_backend::RELEASE || self.desktop)
                    && matches!(kind, ImportKind::NativeBundle)
                {
                    continue;
                }
                if self.desktop && matches!(kind, ImportKind::TouchLayout) {
                    continue;
                }
                if let Some(ry) = rows.next(f_row_h, f_row_h) {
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
                        buttons(
                            ui,
                            hits,
                            ry,
                            f_row_h,
                            &[(ButtonId::ImportFile(kind), btn_label, Tone::Secondary)],
                        );
                    }
                }
            }
            if let Some(ry) = rows.next(f_row_h, f_row_h) {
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
            finish_list(ui, hits);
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

        if !typing_args && let Some(cy) = rows.next(row_h + lang_err_h, row_h + lang_err_h) {
            name(ui, cy, row_h + lang_err_h, tr("Language"));
            let chosen = self.backend.language();
            let pack_ready = self.pack_font_ready.get();
            let display_lang = |lang: Language| {
                if lang.bundled_font_supported() || pack_ready {
                    lang.name()
                } else {
                    lang.english_name()
                }
            };
            let label = match &lang_status {
                LanguageDownload::Downloading(lang) => format!("{}…", display_lang(*lang)),
                _ => display_lang(chosen).to_owned(),
            };
            buttons(
                ui,
                hits,
                cy,
                row_h,
                &[(
                    ButtonId::ToggleLanguagePicker,
                    label.as_str(),
                    Tone::Secondary,
                )],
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
        if !typing_args && let Some(cy) = rows.next(row_h, row_h) {
            name(ui, cy, row_h, tr("Launcher Font"));
            let pixel = ui_theme::pixel_font();
            let font_w = 144.0_f32.min((list_w - 100.0).max(110.0));
            let ids = if pixel {
                [Some(ButtonId::ToggleLauncherFont), None]
            } else {
                [None, Some(ButtonId::ToggleLauncherFont)]
            };
            draw_switch(
                ui,
                hits,
                ids,
                ctl_right - font_w,
                ctl_y(cy),
                font_w,
                ctl_h,
                [tr("Modern"), tr("Pixel")],
                pixel,
            );
        }
        // Moving pages, pop-ups and lists (`motion.rs`); off, everything changes at once.
        if !typing_args && let Some(cy) = rows.next(row_h, row_h) {
            name(ui, cy, row_h, tr("Animations"));
            draw_m3_switch(
                ui,
                hits,
                ButtonId::ToggleAnimations,
                ctl_right - 46.0,
                cy + ((row_h - 26.0) * 0.5).round(),
                46.0,
                26.0,
                self.motion.on.get(),
            );
        }

        // The game's arguments: words, "quoted words" as one; why they were refused, under them.
        if !onboarding && let Some(cy) = rows.next(row_h + error_h, row_h + error_h) {
            name(ui, cy, row_h + error_h, tr("Game Arguments"));
            let saved = self.backend.game_args();
            let text = if self.game_args_focused {
                self.game_args_draft.as_str()
            } else {
                saved.as_str()
            };
            let args_w = 192.0_f32.min((list_w - 110.0).max(120.0));
            draw_input_box(
                ui,
                hits,
                ButtonId::FocusGameArgs,
                ctl_right - args_w,
                ctl_y(cy),
                args_w,
                ctl_h,
                if text.is_empty() { tr("None") } else { "" },
                text,
                false,
                self.game_args_focused,
            );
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
        if free_shown && let Some(cy) = rows.next(row_h, row_h) {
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
                    let label = trf("Free {size}", &[("size", &format_size(bytes))]);
                    buttons(
                        ui,
                        hits,
                        cy,
                        row_h,
                        &[(ButtonId::FreeSpace, label.as_str(), Tone::Secondary)],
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
            if let Some(cy) = rows.next(row_h, row_h) {
                name(ui, cy, row_h, tr("Version"));
                let version = &format!(
                    "Meridian {} · Minecraft 26.3",
                    crate::launcher_backend::VERSION
                );
                value(ui, cy, row_h, Face::Mono, 11.5, version, palette::body());
            }
            if let Some(cy) = rows.next(row_h, row_h) {
                use crate::launcher_backend::update::State;
                let (id, label, tone) = match self.updates.state() {
                    State::Available(_) => {
                        (ButtonId::OpenUpdates, tr("Update available"), Tone::Banner)
                    }
                    _ => (
                        ButtonId::CheckUpdates,
                        tr("Check for updates"),
                        Tone::Secondary,
                    ),
                };
                name(ui, cy, row_h, tr("Updates"));
                buttons(ui, hits, cy, row_h, &[(id, label, tone)]);
            }
            if let Some(cy) = rows.next(row_h, row_h) {
                name(ui, cy, row_h, tr("Open Source"));
                let links = [
                    (ButtonId::OpenSourceCode, tr("Source Code"), Tone::Secondary),
                    (ButtonId::OpenLicenses, tr("Licenses"), Tone::Secondary),
                ];
                buttons(ui, hits, cy, row_h, &links);
            }
            if !self.desktop
                && let Some(cy) = rows.next(row_h, row_h)
            {
                name(ui, cy, row_h, tr("Quit Launcher"));
                buttons(
                    ui,
                    hits,
                    cy,
                    row_h,
                    &[(ButtonId::Quit, tr("Quit"), Tone::Danger)],
                );
            }
            if let Some(cy) = rows.next(row_h, row_h) {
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
                            (ButtonId::OpenHealthModal, tr("Health"), Tone::Secondary),
                            (ButtonId::ExportDiagnostics, tr("Export"), Tone::Secondary),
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
            if let (Some(cy), Some(p)) = (rows.next(26.0, 26.0), ui.paint()) {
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
        finish_list(ui, hits);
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
            let title = format!("{} {}?", tr("Import"), kind_label);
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
            let body = if open.replaces {
                trf(
                    "Import '{name}' ({detail}) into profile '{profile}'? This replaces the installed mod.",
                    &args,
                )
            } else if open.detail.is_empty() {
                trf("Import '{name}' into profile '{profile}'?", &args)
            } else {
                trf("Import '{name}' ({detail}) into profile '{profile}'?", &args)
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
            tr("Import"),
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
        let compact_v = avail_h < 300.0;
        let pad = if compact_v { 12.0 } else { 18.0 };
        let hdr_h = if compact_v { 30.0 } else { 36.0 };
        let row_h = if compact_v { 32.0 } else { 36.0 };
        let row_gap = 4.0;
        let step = row_h + row_gap;
        self.language_step.set(step);
        let max_card_h = (avail_h - 16.0).clamp(112.0, 356.0);
        let list_avail = (max_card_h - pad * 2.0 - hdr_h - 10.0).max(row_h);
        let max_rows = ((list_avail + row_gap) / step).floor().max(1.0) as usize;
        let shown_rows = max_rows.min(Language::ALL.len());
        let card_h = (pad * 2.0 + hdr_h + 10.0 + shown_rows as f32 * step - row_gap).min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        draw_plate(ui, x, cy_top, w, card_h, palette::border());

        let inner_x = x + pad;
        let inner_w = (w - pad * 2.0).max(160.0);
        let hdr_y = cy_top + pad;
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
        let done_x = inner_x + inner_w - done_w;
        draw_button(
            ui,
            hits,
            ButtonId::CloseLanguagePicker,
            done_x,
            hdr_y,
            done_w,
            hdr_h,
            Tone::Secondary,
            tr("Done"),
        );
        let max_scroll = Language::ALL.len().saturating_sub(shown_rows);
        self.scroll_max.set(max_scroll);
        let row_w = inner_w - if max_scroll > 0 { 10.0 } else { 0.0 };
        let start = self.language_scroll.min(max_scroll);
        let chosen = self.backend.language();
        let dl_status = self.backend.language_download();
        let pack_ready = self.pack_font_ready.get();
        let rows_top = hdr_y + hdr_h + 10.0;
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
            let supported = lang.bundled_font_supported() || pack_ready;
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
                p.rounded(inner_x, ry, row_w, row_h, 9.0, fill);
                p.border(inner_x, ry, row_w, row_h, 9.0, bdr);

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
                    row_w * 0.62,
                );
                p.text_line(
                    Face::Medium,
                    ui_theme::sizes().ui,
                    row_h,
                    inner_x + 14.0,
                    ry,
                    if supported {
                        palette::text()
                    } else {
                        palette::muted()
                    },
                    &name_fit,
                );

                let (tag, tag_col) = if !supported {
                    (tr("Install game first").to_owned(), palette::muted())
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
                let tw = p.measure(Face::Regular, ui_theme::small(), &tag);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    row_h,
                    inner_x + row_w - 14.0 - tw,
                    ry,
                    tag_col,
                    &tag,
                );
            }
            if supported {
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
        if max_scroll > 0 && let Some(p) = ui.paint() {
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
        if max_scroll > 0 {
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

        let (badge_lbl, badge_col) = match setup {
            Setup::Ready => (tr("Healthy"), col_success),
            Setup::Running(_) => (tr("Installing"), palette::accent_star()),
            Setup::Needed => (tr("Setup needed"), palette::accent_star()),
            Setup::Failed { .. } => (tr("Error"), col_danger),
        };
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

        let version_val = format!("Meridian {} · MC 26.3", crate::launcher_backend::VERSION);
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
            ("GPU / API", graphics, palette::text()),
            ("DRIVER", driver.to_owned(), palette::text()),
            ("ACTIVE PROFILE", profile_name, palette::text()),
            ("PROFILE STATS", profile_stats, palette::text()),
            ("GAME FILES", files_val.to_owned(), files_col),
            ("INSTALL CACHE", cache_val, palette::text()),
        ];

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
            (format!("{version_val} · {ui_val}"), palette::muted())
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
