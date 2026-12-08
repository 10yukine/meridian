//! Home (the selected profile and its game log), floating Profile Switcher popup, and the
//! Remove profile modal.

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_icon_check, draw_icon_copy, draw_icon_search,
    draw_input_box, draw_plate, draw_segmented, effective_profile_state, log_levels, palette,
    profile_badge_parts, profile_stats_line, stage_fraction, truncate_to_fit, wrap_lines,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{
    Profile, ProfileState, Setup, VANILLA,
    i18n::{tr, trf},
};
use crate::ui_theme::{self, Face, color};

impl MobileLauncher {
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_home(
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
        let compact_v = avail_h < 320.0;
        let selected_id = self.backend.selected_profile();
        let selected = profiles
            .iter()
            .find(|p| p.id == selected_id)
            .or_else(|| profiles.first());
        let sel_name = selected.map_or(tr("Vanilla"), |p| p.name.as_str());
        let sel_state = selected.map_or(ProfileState::Available, |p| {
            effective_profile_state(p, setup)
        });
        let profile = selected.map_or(VANILLA, |p| p.id.as_str());
        if self.log_search_open && avail_h < 160.0 {
            self.draw_short_log_search(ui, hits, x, y, w, avail_h, profile);
            return;
        }

        if self.desktop {
            let card_h = self.draw_home_card(
                ui,
                hits,
                x,
                y,
                w,
                setup,
                profiles,
                col_success,
                col_danger,
            );
            let log_y = y + card_h + 14.0;
            self.draw_game_log(ui, hits, x, log_y, w, y + avail_h - log_y, profile, col_danger);
            return;
        }
        // The page is the backdrop. Name and status sit on it; the log fills what is left.
        let hero_h = avail_h;
        let pad_y = if compact_v { 2.0 } else { 4.0 };
        let hdr_y = y + pad_y;
        let hdr_h = 26.0;
        let ix = x;
        let iw = w;

        let installing = matches!(setup, Setup::Running(_));
        let (badge, bcol) = profile_badge_parts(&sel_state, true, col_success, col_danger);
        let badge_w = ui.ro().measure(Face::Medium, 10.5, &badge) + 16.0;
        let badge_h = 21.0;
        let prog_label = tr("View progress");
        let prog_w = (ui
            .ro()
            .measure(Face::Medium, ui_theme::sizes().ui, prog_label)
            + 22.0)
            .max(96.0);
        let header_prog = installing && iw >= prog_w + 120.0;
        let ident_right = if header_prog {
            ix + iw - prog_w - 10.0
        } else {
            ix + iw
        };

        if header_prog {
            draw_button(
                ui,
                hits,
                ButtonId::ViewInstallScreen,
                ix + iw - prog_w,
                hdr_y,
                prog_w,
                hdr_h,
                Tone::Banner,
                prog_label,
            );
        }

        if let Some(p) = ui.paint() {
            // Single compact row: profile title, status badge pill, and inline stats/note.
            let title_max_w = (ident_right - ix - badge_w - 10.0).max(40.0);
            let fit_name = truncate_to_fit(p, Face::SemiBold, 17.5, sel_name, title_max_w);
            let title_w = p.measure(Face::SemiBold, 17.5, &fit_name);
            p.text_line(
                Face::SemiBold,
                17.5,
                hdr_h,
                ix,
                hdr_y,
                palette::text(),
                &fit_name,
            );

            let bx = ix + title_w + 10.0;
            let by = hdr_y + ((hdr_h - badge_h) * 0.5).round();
            p.rounded(bx, by, badge_w, badge_h, 6.0, color::with_alpha(bcol, 0.16));
            p.border(bx, by, badge_w, badge_h, 6.0, color::with_alpha(bcol, 0.65));
            let btw = p.measure(Face::Medium, 10.5, &badge);
            p.text_line(
                Face::Medium,
                10.5,
                badge_h,
                bx + ((badge_w - btw) * 0.5).round(),
                by,
                bcol,
                &badge,
            );

            let sub_x = bx + badge_w + 10.0;
            let sub_room = ident_right - sub_x;
            if sub_room >= 56.0 {
                if let Some(note) = &self.status_note {
                    let fit_sub = truncate_to_fit(p, Face::Mono, 11.5, note, sub_room);
                    p.text_line(
                        Face::Mono,
                        11.5,
                        hdr_h,
                        sub_x,
                        hdr_y,
                        palette::accent_star(),
                        &fit_sub,
                    );
                } else if let Some(prof) = selected {
                    let stats = profile_stats_line(prof);
                    let fit_sub = truncate_to_fit(p, Face::Mono, 11.5, &stats, sub_room);
                    p.text_line(
                        Face::Mono,
                        11.5,
                        hdr_h,
                        sub_x,
                        hdr_y,
                        palette::muted(),
                        &fit_sub,
                    );
                }
            }

            if let ProfileState::Installing(prog) = &sel_state {
                let frac = stage_fraction(prog);
                let bar_y = hdr_y + hdr_h + 4.0;
                let bar_h = if compact_v { 4.0 } else { 5.0 };
                p.rounded(ix, bar_y, iw, bar_h, bar_h * 0.5, palette::surface());
                if frac > 0.0 {
                    p.rounded(
                        ix,
                        bar_y,
                        (iw * frac).max(8.0),
                        bar_h,
                        bar_h * 0.5,
                        palette::accent(),
                    );
                }
            }
        }
        let bar_block = if matches!(sel_state, ProfileState::Installing(_)) {
            if compact_v { 8.0 } else { 9.0 }
        } else {
            0.0
        };
        let mut log_y = hdr_y + hdr_h + bar_block + 8.0;
        let log_end = if installing && !header_prog {
            let btn_h: f32 = if compact_v { 30.0 } else { 36.0 };
            let btn_y = y + hero_h - btn_h - if compact_v { 8.0 } else { 16.0 };
            draw_button(
                ui,
                hits,
                ButtonId::ViewInstallScreen,
                ix,
                btn_y,
                prog_w.min(iw),
                btn_h,
                Tone::Banner,
                prog_label,
            );
            btn_y - 10.0
        } else {
            y + hero_h - pad_y
        };
        let status_room = log_end - log_y;
        if status_room >= 16.0
            && let Some(status) = &self.file_status
        {
            let (text, ink) = match status {
                Ok(msg) => (msg.as_str(), col_success),
                Err(err) => (err.as_str(), col_danger),
            };
            let max_lines = if compact_v || status_room < 32.0 {
                1
            } else {
                2
            };
            log_y += super::mods::draw_wrapped_status(ui, ix, log_y, iw, text, ink, max_lines);
        }
        self.draw_game_log(
            ui,
            hits,
            ix,
            log_y,
            iw,
            log_end - log_y,
            profile,
            col_danger,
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

        let col_warn = color::hex(crate::menu_style::get().settings.warn, 255);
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
        let left_used = title_w + 8.0 + count_w + 10.0;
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
        );
        if !shown.is_empty() {
            draw_button(
                ui,
                hits,
                ButtonId::CopyLog,
                copy_x,
                iy,
                copy_w,
                26.0,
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
            if self.log_copied && !shown.is_empty() {
                draw_icon_check(p, cx, cy, 15.0, palette::accent_star());
            } else {
                let ink = if shown.is_empty() {
                    palette::muted()
                } else {
                    palette::body()
                };
                draw_icon_copy(p, cx, cy, 16.0, ink);
            }
        }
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
        if box_h < 18.0 {
            self.log_scroll_max.set(0.0);
            return;
        }
        let (size, line_h) = (11.0, 16.0);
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
            let empty = if lines.is_empty() {
                tr("The game's log shows here once you play.")
            } else if self.log_query.trim().is_empty() {
                tr("Nothing at this level.")
            } else {
                tr("No matching log entries.")
            };
            let fit_empty = truncate_to_fit(p, Face::Regular, ui_theme::small(), empty, iw);
            let ew = p.measure(Face::Regular, ui_theme::small(), &fit_empty);
            let ex = ix + ((iw - ew) * 0.5).max(0.0).round();
            let ey = box_y + ((box_h - 18.0) * 0.5).max(0.0).round();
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
                16.0,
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
        if popup_y > 0.0 {
            hits.push(HitRect {
                id: ButtonId::CloseProfilePopup,
                x: 0.0,
                y: 0.0,
                w: ui_w,
                h: popup_y,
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
            p.text_line(
                Face::SemiBold,
                12.5,
                hdr_h,
                hdr_x + 4.0,
                hdr_y,
                palette::muted(),
                tr("Profiles"),
            );
        }
        draw_button(
            ui,
            hits,
            ButtonId::OpenNewProfile,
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

                let dot_col = match &state {
                    ProfileState::Installed => col_success,
                    ProfileState::Installing(_) | ProfileState::Available => palette::accent_star(),
                    ProfileState::Failed(_) => col_danger,
                };
                p.rounded(
                    ix + 10.0,
                    ly + ((row_h - 6.0) * 0.5).round(),
                    6.0,
                    6.0,
                    3.0,
                    dot_col,
                );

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
                    ProfileState::Installed => palette::muted(),
                };

                let tx = ix + 24.0;
                let max_row_w = (iw - 34.0).max(60.0);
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
                let fit_meta = truncate_to_fit(
                    p,
                    Face::Regular,
                    ui_theme::small(),
                    &right_meta,
                    max_row_w * 0.56,
                );
                let mw = p.measure(Face::Regular, ui_theme::small(), &fit_meta);
                let name_room = (max_row_w - mw - 12.0).max(52.0);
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
                    p.rounded(tx, bar_y, iw - 34.0, 2.5, 1.2, palette::bg_outer());
                    if frac > 0.0 {
                        p.rounded(
                            tx,
                            bar_y,
                            ((iw - 34.0) * frac).max(8.0),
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
        col_danger: u32,
    ) {
        let compact_v = avail_h < 280.0;
        let card_h = (if compact_v { 176.0_f32 } else { 196.0 }).min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        draw_plate(ui, x, cy_top, w, card_h, col_danger);

        let inner_x = x + 24.0;
        let inner_w = w - 48.0;
        let mut cy = cy_top + if compact_v { 12.0 } else { 22.0 };

        if let Some(p) = ui.paint() {
            p.text_line(
                Face::SemiBold,
                if compact_v {
                    19.0
                } else {
                    ui_theme::sizes().title
                },
                if compact_v { 24.0 } else { 32.0 },
                inner_x,
                cy,
                palette::text(),
                &trf("Delete \"{name}\"?", &[("name", name)]),
            );
            cy += if compact_v { 28.0 } else { 38.0 };
            let body = match worlds {
                0 => tr("Everything in it is deleted for good. Vanilla worlds stay.").to_owned(),
                1 => tr("Its mods and 1 saved world are deleted for good. Vanilla worlds stay.")
                    .to_owned(),
                _ => trf(
                    "Its mods and {count} saved worlds are deleted for good. Vanilla worlds stay.",
                    &[("count", &worlds.to_string())],
                ),
            };
            for (i, line) in wrap_lines(p, Face::Regular, ui_theme::sizes().ui, &body, inner_w)
                .into_iter()
                .take(4)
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

        let btn_h = if compact_v { 42.0 } else { 48.0 };
        let btn_y = cy_top + card_h - btn_h - if compact_v { 10.0 } else { 16.0 };
        let half_w = (inner_w - 12.0) * 0.5;
        draw_button(
            ui,
            hits,
            ButtonId::CancelRemoveProfile,
            inner_x,
            btn_y,
            half_w,
            btn_h,
            Tone::Secondary,
            tr("Keep Profile"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::ConfirmRemoveProfile,
            inner_x + half_w + 12.0,
            btn_y,
            half_w,
            btn_h,
            Tone::Danger,
            if worlds == 0 {
                tr("Delete Profile")
            } else {
                tr("Delete Profile & Worlds")
            },
        );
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
