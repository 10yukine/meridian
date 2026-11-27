//! Four-stage game installation screen (`Check -> Download -> Verify -> Prepare`) and failure retry.

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_plate, format_progress_stats, palette, stage_fraction,
    stage_heading, stage_index, stage_name, truncate_to_fit, wrap_lines,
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
        let card_h = (if compact_v { 286.0_f32 } else { 360.0 }).min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        draw_plate(ui, x, cy_top, w, card_h, palette::border());

        let inner_x = x + 24.0;
        let inner_w = w - 48.0;
        let mut cy = cy_top + if compact_v { 10.0 } else { 20.0 };
        let frac = stage_fraction(progress);
        let pct = (frac * 100.0).round() as u32;
        let current_idx = stage_index(progress.stage);

        if let Some(p) = ui.paint() {
            let eyebrow_h = if compact_v { 16.0 } else { 18.0 };
            let pct_str = format!("{pct}%");
            let pct_sz = if compact_v { 12.0 } else { 14.0 };
            let pct_w = p.measure(Face::Mono, pct_sz, &pct_str);
            let eyebrow = truncate_to_fit(
                p,
                Face::Medium,
                11.0,
                tr("MINECRAFT 26.3 SETUP"),
                (inner_w - pct_w - 12.0).max(60.0),
            );
            p.text_line(
                Face::Medium,
                11.0,
                eyebrow_h,
                inner_x,
                cy,
                palette::accent_star(),
                &eyebrow,
            );
            p.text_line(
                Face::Mono,
                pct_sz,
                eyebrow_h,
                inner_x + inner_w - pct_w,
                cy,
                palette::accent_star(),
                &pct_str,
            );
            cy += eyebrow_h + 2.0;

            let head_h = if compact_v { 22.0 } else { 28.0 };
            let head_sz = if compact_v {
                16.5
            } else {
                ui_theme::sizes().title
            };
            let stage_of = trf(
                "Stage {n} of 4",
                &[("n", &(current_idx + 1).to_string())],
            );
            let stage_of_w = p.measure(Face::Regular, ui_theme::small(), &stage_of);
            let heading = truncate_to_fit(
                p,
                Face::SemiBold,
                head_sz,
                stage_heading(progress.stage),
                (inner_w - stage_of_w - 12.0).max(80.0),
            );
            p.text_line(
                Face::SemiBold,
                head_sz,
                head_h,
                inner_x,
                cy,
                palette::text(),
                &heading,
            );
            p.text_line(
                Face::Regular,
                ui_theme::small(),
                head_h,
                inner_x + inner_w - stage_of_w,
                cy,
                palette::muted(),
                &stage_of,
            );
            cy += head_h + if compact_v { 8.0 } else { 14.0 };
        } else {
            cy += if compact_v { 48.0 } else { 62.0 };
        }

        let pill_gap = 8.0;
        let pill_w = (inner_w - pill_gap * 3.0) / 4.0;
        let pill_h = if compact_v { 30.0 } else { 48.0 };
        if let Some(p) = ui.paint() {
            for (i, label) in [tr("Check"), tr("Download"), tr("Verify"), tr("Prepare")]
                .into_iter()
                .enumerate()
            {
                let px = inner_x + i as f32 * (pill_w + pill_gap);
                let (bg, bdr, badge_bg, badge_ink, ink, sub, sub_ink) = if i < current_idx {
                    (
                        color::with_alpha(col_success, 0.14),
                        color::with_alpha(col_success, 0.65),
                        color::with_alpha(col_success, 0.24),
                        col_success,
                        palette::text(),
                        tr("Done"),
                        col_success,
                    )
                } else if i == current_idx {
                    (
                        color::with_alpha(palette::accent(), 0.20),
                        palette::accent_star(),
                        palette::accent_fill(),
                        palette::text(),
                        palette::text(),
                        tr("Running"),
                        palette::accent_star(),
                    )
                } else {
                    (
                        0,
                        palette::border_subtle(),
                        palette::surface(),
                        palette::muted(),
                        palette::muted(),
                        tr("Queued"),
                        palette::muted(),
                    )
                };
                if bg != 0 {
                    p.rounded(px, cy, pill_w, pill_h, 8.0, bg);
                }
                p.border(px, cy, pill_w, pill_h, 8.0, bdr);

                let num = ["1", "2", "3", "4"][i];
                if pill_h >= 42.0 {
                    let row_y = cy + 6.0;
                    let badge_sz = 18.0;
                    p.rounded(px + 8.0, row_y, badge_sz, badge_sz, 5.0, badge_bg);
                    let nw = p.measure(Face::Mono, 11.0, num);
                    p.text_line(
                        Face::Mono,
                        11.0,
                        badge_sz,
                        px + 8.0 + ((badge_sz - nw) * 0.5).round(),
                        row_y,
                        badge_ink,
                        num,
                    );
                    let fit_lbl = truncate_to_fit(
                        p,
                        Face::Medium,
                        ui_theme::small(),
                        label,
                        (pill_w - 38.0).max(20.0),
                    );
                    p.text_line(
                        Face::Medium,
                        ui_theme::small(),
                        badge_sz,
                        px + 8.0 + badge_sz + 6.0,
                        row_y,
                        ink,
                        &fit_lbl,
                    );
                    let fit_sub =
                        truncate_to_fit(p, Face::Regular, 11.0, sub, (pill_w - 16.0).max(20.0));
                    p.text_line(
                        Face::Regular,
                        11.0,
                        16.0,
                        px + 8.0,
                        cy + 26.0,
                        sub_ink,
                        &fit_sub,
                    );
                } else {
                    let badge_sz = 16.0;
                    let row_y = cy + ((pill_h - badge_sz) * 0.5).round();
                    p.rounded(px + 6.0, row_y, badge_sz, badge_sz, 4.0, badge_bg);
                    let nw = p.measure(Face::Mono, 10.5, num);
                    p.text_line(
                        Face::Mono,
                        10.5,
                        badge_sz,
                        px + 6.0 + ((badge_sz - nw) * 0.5).round(),
                        row_y,
                        badge_ink,
                        num,
                    );
                    let fit_lbl = truncate_to_fit(
                        p,
                        Face::Medium,
                        ui_theme::small(),
                        label,
                        (pill_w - 32.0).max(20.0),
                    );
                    p.text_line(
                        Face::Medium,
                        ui_theme::small(),
                        pill_h,
                        px + 6.0 + badge_sz + 5.0,
                        cy,
                        ink,
                        &fit_lbl,
                    );
                }
            }
        }
        cy += pill_h + if compact_v { 10.0 } else { 16.0 };

        let bar_h = if compact_v { 10.0 } else { 14.0 };
        if let Some(p) = ui.paint() {
            p.rounded(inner_x, cy, inner_w, bar_h, 6.0, palette::bg_outer());
            p.border(inner_x, cy, inner_w, bar_h, 6.0, palette::border());
            if frac > 0.0 {
                p.rounded(
                    inner_x,
                    cy,
                    (inner_w * frac).max(12.0),
                    bar_h,
                    6.0,
                    palette::accent(),
                );
            }
            cy += bar_h + 8.0;
            let (left_stat, right_stat) = format_progress_stats(progress, frac);
            p.text_line(
                Face::Mono,
                ui_theme::small(),
                18.0,
                inner_x,
                cy,
                palette::body(),
                &left_stat,
            );
            let rw = p.measure(Face::Mono, ui_theme::small(), &right_stat);
            p.text_line(
                Face::Mono,
                ui_theme::small(),
                18.0,
                inner_x + inner_w - rw,
                cy,
                palette::accent_star(),
                &right_stat,
            );
            cy += 20.0;
            if let Some(note) = &progress.note {
                let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), note, inner_w);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    18.0,
                    inner_x,
                    cy,
                    palette::muted(),
                    &fit,
                );
            }
        }

        let btn_h = if compact_v { 40.0 } else { 46.0 };
        let btn_y = cy_top + card_h - btn_h - if compact_v { 10.0 } else { 16.0 };
        let half_w = (inner_w - 12.0) * 0.5;
        draw_button(
            ui,
            hits,
            ButtonId::CloseInstallModal,
            inner_x,
            btn_y,
            half_w,
            btn_h,
            Tone::Secondary,
            tr("Minimize"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::CancelSetup,
            inner_x + half_w + 12.0,
            btn_y,
            half_w,
            btn_h,
            Tone::Danger,
            tr("Cancel Install"),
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
        let card_h = 290.0_f32.min(avail_h);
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
                28.0,
                inner_x,
                cy,
                palette::text(),
                &trf(
                    "Install stopped at {stage}",
                    &[("stage", stage_name(stage))],
                ),
            );
            cy += if compact_v { 30.0 } else { 36.0 };
            for (i, line) in wrap_lines(p, Face::Regular, ui_theme::sizes().ui, error, inner_w)
                .into_iter()
                .take(3)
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
            ButtonId::RetrySetup,
            inner_x,
            btn_y,
            half_w,
            btn_h,
            Tone::Primary,
            tr("Retry Install"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::CloseInstallModal,
            inner_x + half_w + 12.0,
            btn_y,
            half_w,
            btn_h,
            Tone::Secondary,
            tr("Close"),
        );
    }
}
