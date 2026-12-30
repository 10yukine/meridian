//! Four-stage game installation screen (`Check -> Download -> Verify -> Prepare`) and failure retry.

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_icon_check, draw_plate, format_progress_stats,
    palette, stage_fraction, stage_heading, stage_index, stage_name, truncate_to_fit, wrap_lines,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{
    Progress, Stage,
    i18n::{tr, trf},
};
use crate::ui_theme::{self, Face, color};

impl MobileLauncher {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_setup_running(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        progress: &Progress,
        col_success: u32,
    ) {
        let compact_v = avail_h < 300.0;
        let pad_x = 18.0;
        let pad_y = if compact_v { 12.0 } else { 16.0 };
        let gap = if compact_v { 8.0 } else { 12.0 };
        let eyebrow_h = 14.0;
        let head_h = if compact_v { 20.0 } else { 22.0 };
        let hdr_block = eyebrow_h + 2.0 + head_h;
        let node_h = if compact_v { 40.0 } else { 46.0 };
        let pill_gap = 8.0;
        let bar_h = 8.0;
        let stat_h = 16.0;
        let note_h = if progress.note.is_some() && avail_h >= 246.0 {
            16.0
        } else {
            0.0
        };
        let btn_h = 34.0;

        let needed_h: f32 = pad_y * 2.0
            + hdr_block
            + gap
            + node_h
            + gap
            + bar_h
            + 6.0
            + stat_h
            + (if note_h > 0.0 { 4.0 + note_h } else { 0.0 })
            + gap
            + btn_h;
        let card_h = needed_h.min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        draw_plate(ui, x, cy_top, w, card_h, palette::border());

        let inner_x = x + pad_x;
        let inner_w = w - pad_x * 2.0;
        let mut cy = cy_top + pad_y;
        let frac = stage_fraction(progress);
        let pct = (frac * 100.0).round() as u32;
        let current_idx = stage_index(progress.stage);

        let game = self.backend.profile_game(&self.backend.selected_profile());
        if let Some(p) = ui.paint() {
            let pct_str = format!("{pct}%");
            let pct_w = p.measure(Face::Mono, 15.0, &pct_str);
            let eyebrow = truncate_to_fit(
                p,
                Face::Mono,
                10.0,
                &tr("MINECRAFT 26.3 SETUP").replace("26.3", &game),
                (inner_w - pct_w - 12.0).max(60.0),
            );
            p.text_line(
                Face::Mono,
                10.0,
                eyebrow_h,
                inner_x,
                cy,
                palette::accent_star(),
                &eyebrow,
            );
            p.text_line(
                Face::Mono,
                15.0,
                eyebrow_h,
                inner_x + inner_w - pct_w,
                cy,
                palette::accent_star(),
                &pct_str,
            );
            let head_text = &stage_heading(progress.stage).replace("26.3", &game);
            let head_sz = p.fit(Face::SemiBold, 16.0, head_text, inner_w);
            let heading = truncate_to_fit(p, Face::SemiBold, head_sz, head_text, inner_w);
            p.text_line(
                Face::SemiBold,
                head_sz,
                head_h,
                inner_x,
                cy + eyebrow_h + 2.0,
                palette::text(),
                &heading,
            );
        }
        cy += hdr_block + gap;

        let pill_w = (inner_w - pill_gap * 3.0) / 4.0;
        if let Some(p) = ui.paint() {
            for (i, label) in [tr("Check"), tr("Download"), tr("Verify"), tr("Prepare")]
                .into_iter()
                .enumerate()
            {
                let px = inner_x + i as f32 * (pill_w + pill_gap);
                let (bg, bdr, badge_bg, badge_ink, ink, sub) = if i < current_idx {
                    (
                        color::with_alpha(col_success, 0.10),
                        color::with_alpha(col_success, 0.50),
                        col_success,
                        palette::bg_outer(),
                        palette::text(),
                        tr("Done"),
                    )
                } else if i == current_idx {
                    (
                        color::with_alpha(palette::accent(), 0.16),
                        palette::accent_star(),
                        palette::accent_fill(),
                        palette::text(),
                        palette::text(),
                        tr("Running"),
                    )
                } else {
                    (
                        palette::surface(),
                        palette::border_subtle(),
                        palette::surface_hover(),
                        palette::muted(),
                        palette::muted(),
                        tr("Queued"),
                    )
                };
                p.rounded(px, cy, pill_w, node_h, 11.0, bg);
                p.border(px, cy, pill_w, node_h, 11.0, bdr);

                let badge_sz = 20.0;
                let badge_x = px + 9.0;
                let badge_y = cy + ((node_h - badge_sz) * 0.5).round();
                p.rounded(badge_x, badge_y, badge_sz, badge_sz, 10.0, badge_bg);
                if i < current_idx {
                    draw_icon_check(
                        p,
                        badge_x + badge_sz * 0.5,
                        badge_y + badge_sz * 0.5,
                        11.0,
                        badge_ink,
                    );
                } else {
                    let num = ["1", "2", "3", "4"][i];
                    let nw = p.measure(Face::Mono, 11.0, num);
                    p.text_line(
                        Face::Mono,
                        11.0,
                        badge_sz,
                        badge_x + ((badge_sz - nw) * 0.5).round(),
                        badge_y,
                        badge_ink,
                        num,
                    );
                }

                let text_x = px + 37.0;
                let text_room = (px + pill_w - 6.0 - text_x).max(16.0);
                let fit_lbl = truncate_to_fit(p, Face::SemiBold, 12.0, label, text_room);
                let fit_sub = truncate_to_fit(p, Face::Regular, 10.0, sub, text_room);
                let lbl_y = cy + ((node_h - 26.0) * 0.5).round();
                p.text_line(Face::SemiBold, 12.0, 14.0, text_x, lbl_y, ink, &fit_lbl);
                p.text_line(
                    Face::Regular,
                    10.0,
                    12.0,
                    text_x,
                    lbl_y + 14.0,
                    palette::muted(),
                    &fit_sub,
                );
            }
        }
        cy += node_h + gap;

        if let Some(p) = ui.paint() {
            p.rounded(inner_x, cy, inner_w, bar_h, 4.0, palette::surface());
            p.border(inner_x, cy, inner_w, bar_h, 4.0, palette::border_subtle());
            if frac > 0.0 {
                p.rounded(
                    inner_x,
                    cy,
                    (inner_w * frac).max(8.0),
                    bar_h,
                    4.0,
                    palette::accent(),
                );
            }
            let stat_y = cy + bar_h + 6.0;
            let (left_stat, right_stat) = format_progress_stats(progress, frac);
            let pct_prefix = format!("{pct}%");
            let extra = right_stat
                .strip_prefix(&pct_prefix)
                .unwrap_or(&right_stat)
                .trim_start_matches([' ', '·']);
            let combined_stat = if extra.is_empty() {
                left_stat
            } else {
                format!("{left_stat} · {extra}")
            };
            let stage_of = trf("Stage {n} of 4", &[("n", &(current_idx + 1).to_string())]);
            let stage_of_w = p.measure(Face::Mono, 11.0, &stage_of);
            let fit_stat = truncate_to_fit(
                p,
                Face::Mono,
                11.0,
                &combined_stat,
                (inner_w - stage_of_w - 12.0).max(40.0),
            );
            p.text_line(
                Face::Mono,
                11.0,
                stat_h,
                inner_x,
                stat_y,
                palette::muted(),
                &fit_stat,
            );
            p.text_line(
                Face::Mono,
                11.0,
                stat_h,
                inner_x + inner_w - stage_of_w,
                stat_y,
                palette::muted(),
                &stage_of,
            );
            if note_h > 0.0
                && let Some(note) = &progress.note
            {
                let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), note, inner_w);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    note_h,
                    inner_x,
                    stat_y + stat_h + 4.0,
                    palette::muted(),
                    &fit,
                );
            }
        }

        let btn_y = cy_top + card_h - pad_y - btn_h;
        let btn_gap = 8.0;
        let cancel_lbl = tr("Cancel Install");
        let min_lbl = tr("Minimize");
        let raw_cancel_w = ui.ro().measure(Face::Medium, ui_theme::sizes().ui, cancel_lbl) + 24.0;
        let raw_min_w = ui.ro().measure(Face::Medium, ui_theme::sizes().ui, min_lbl) + 24.0;
        let cancel_w = raw_cancel_w.clamp(92.0, (inner_w - btn_gap - 72.0).max(80.0));
        let min_w = raw_min_w.clamp(72.0, (inner_w - btn_gap - cancel_w).max(60.0));
        let cancel_x = inner_x + inner_w - cancel_w;
        let min_x = cancel_x - btn_gap - min_w;
        draw_button(
            ui,
            hits,
            ButtonId::CloseInstallModal,
            min_x,
            btn_y,
            min_w,
            btn_h,
            Tone::Secondary,
            min_lbl,
        );
        draw_button(
            ui,
            hits,
            ButtonId::CancelSetup,
            cancel_x,
            btn_y,
            cancel_w,
            btn_h,
            Tone::Danger,
            cancel_lbl,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_setup_failed(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        stage: Stage,
        error: &str,
        col_danger: u32,
    ) {
        let compact_v = avail_h < 300.0;
        let pad_x = 18.0;
        let pad_y = if compact_v { 14.0 } else { 18.0 };
        let inner_x = x + pad_x;
        let inner_w = w - pad_x * 2.0;

        let lines: Vec<String> = wrap_lines(ui.ro(), Face::Regular, 12.0, error, inner_w)
            .into_iter()
            .take(4)
            .collect();
        let head_h = 22.0;
        let line_h = 18.0;
        let body_h = (lines.len().max(1) as f32) * line_h;
        let btn_h = 34.0;
        let needed_h: f32 = pad_y * 2.0 + head_h + 8.0 + body_h + 14.0 + btn_h;
        let card_h = needed_h.min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        draw_plate(ui, x, cy_top, w, card_h, col_danger);

        let mut cy = cy_top + pad_y;
        if let Some(p) = ui.paint() {
            let head = trf(
                "Install stopped at {stage}",
                &[("stage", stage_name(stage))],
            );
            let head = if let Some(owner) = self.failed_phone_prep_name() {
                format!("{owner} · {head}")
            } else { head };
            let head_sz = p.fit(Face::SemiBold, 16.0, &head, inner_w);
            let fit_head = truncate_to_fit(p, Face::SemiBold, head_sz, &head, inner_w);
            p.text_line(
                Face::SemiBold,
                head_sz,
                head_h,
                inner_x,
                cy,
                palette::text(),
                &fit_head,
            );
            cy += head_h + 8.0;
            for (i, line) in lines.iter().enumerate() {
                p.text_line(
                    Face::Regular,
                    12.0,
                    line_h,
                    inner_x,
                    cy + i as f32 * line_h,
                    palette::body(),
                    line,
                );
            }
        }

        let btn_y = cy_top + card_h - pad_y - btn_h;
        let btn_gap = 8.0;
        let close_lbl = tr("Close");
        let close_w = (ui.ro().measure(Face::Medium, ui_theme::sizes().ui, close_lbl) + 28.0)
            .clamp(76.0, (inner_w * 0.42).max(76.0));
        let retry_w = (inner_w - btn_gap - close_w).max(90.0);
        draw_button(
            ui,
            hits,
            ButtonId::RetrySetup,
            inner_x,
            btn_y,
            retry_w,
            btn_h,
            Tone::Primary,
            tr("Retry Install"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::CloseInstallModal,
            inner_x + retry_w + btn_gap,
            btn_y,
            close_w,
            btn_h,
            Tone::Secondary,
            close_lbl,
        );
    }
}
