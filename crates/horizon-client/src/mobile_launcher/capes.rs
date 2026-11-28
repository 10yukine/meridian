//! The Minecraft capes owned by the active Microsoft account.

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_icon_ban, draw_icon_check, draw_plate, palette,
    truncate_to_fit,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{
    CapeArt, CapeState,
    i18n::{tr, trf},
};
use crate::ui_theme::{self, Face, Ui, color};

fn draw_cape_art(p: &mut Ui, art: &CapeArt, x: f32, y: f32, scale: f32) {
    for (index, rgba) in art.rgba.chunks_exact(4).enumerate() {
        if rgba[3] == 0 {
            continue;
        }
        let (u, v) = (index % art.width as usize, index / art.width as usize);
        let rgb = u32::from_be_bytes([0, rgba[0], rgba[1], rgba[2]]);
        p.rounded(
            x + u as f32 * scale,
            y + v as f32 * scale,
            scale,
            scale,
            0.0,
            color::hex(rgb, rgba[3]),
        );
    }
}

impl MobileLauncher {
    pub(super) fn draw_cape_control(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        header_h: f32,
        strip_h: f32,
        state: &CapeState,
    ) {
        let (selected, all) = match state {
            CapeState::Ready(capes) => (
                capes
                    .iter()
                    .find(|cape| cape.active)
                    .map_or(tr("None"), |cape| &cape.name),
                trf("All ({count})", &[("count", &capes.len().to_string())]),
            ),
            CapeState::Failed(_) => (tr("Unavailable"), tr("All").to_owned()),
            _ => (tr("Loading…"), tr("All").to_owned()),
        };
        let all_w = (ui.ro().measure(Face::Medium, ui_theme::sizes().ui, &all) + 18.0)
            .clamp(54.0, w * 0.55);
        if let Some(p) = ui.paint() {
            let size = ui_theme::small();
            p.rounded(x, y - 3.0, w, 1.0, 0.0, palette::border_subtle());
            p.text_line(
                Face::Medium,
                size,
                header_h,
                x,
                y,
                palette::muted(),
                tr("Cape"),
            );
            let room = w - all_w - p.measure(Face::Medium, size, tr("Cape")) - 14.0;
            let label = truncate_to_fit(p, Face::SemiBold, size, selected, room);
            let sw = p.measure(Face::SemiBold, size, &label);
            p.text_line(
                Face::SemiBold,
                size,
                header_h,
                x + w - all_w - 8.0 - sw,
                y,
                palette::accent_star(),
                &label,
            );
        }
        draw_button(
            ui,
            hits,
            ButtonId::OpenCapes,
            x + w - all_w,
            y,
            all_w,
            header_h,
            Tone::Banner,
            &all,
        );

        let CapeState::Ready(capes) = state else {
            return;
        };
        if strip_h <= 0.0 || capes.is_empty() {
            return;
        }
        let top = y + header_h + 5.0;
        let gap = 6.0;
        let tile_w = (w * 0.25).clamp(36.0, 50.0);
        let step = tile_w + gap;
        let max = ((capes.len() + 1) as f32 * step - gap - w).max(0.0);
        let scroll = self.cape_scroll.get().clamp(0.0, max);
        self.cape_scroll.set(scroll);
        self.cape_strip_bounds
            .set(Some(((x, top, w, strip_h), max)));
        let selected = capes.iter().position(|cape| cape.active);
        let first = ui.paint().map(|p| p.batch.vertices.len());
        for index in 0..=capes.len() {
            let tile_x = x + index as f32 * step - scroll;
            let left = x.max(tile_x);
            let right = (x + w).min(tile_x + tile_w);
            if left >= right {
                continue;
            }
            let cape_index = index.checked_sub(1);
            let id = ButtonId::UseCape(cape_index);
            let hit_index = hits.len();
            draw_button(
                ui,
                hits,
                id,
                tile_x,
                top,
                tile_w,
                strip_h,
                if cape_index == selected {
                    Tone::Banner
                } else {
                    Tone::Secondary
                },
                "",
            );
            hits[hit_index].x = left;
            hits[hit_index].w = right - left;
            if let Some(p) = ui.paint() {
                let cx = tile_x + tile_w * 0.5;
                let cy = top + strip_h * 0.5;
                if let Some(cape) = cape_index.map(|i| &capes[i]) {
                    if let Some(art) = self.backend.cape_art(&cape.id) {
                        let scale = ((tile_w - 14.0) / art.width as f32)
                            .min((strip_h - 12.0) / art.height as f32);
                        draw_cape_art(
                            p,
                            &art,
                            cx - art.width as f32 * scale * 0.5,
                            cy - art.height as f32 * scale * 0.5,
                            scale,
                        );
                    } else {
                        let size = 9.0;
                        let label =
                            truncate_to_fit(p, Face::Medium, size, &cape.name, tile_w - 8.0);
                        let text_w = p.measure(Face::Medium, size, &label);
                        p.text_line(
                            Face::Medium,
                            size,
                            strip_h,
                            cx - text_w * 0.5,
                            top,
                            palette::muted(),
                            &label,
                        );
                    }
                } else {
                    draw_icon_ban(p, cx, cy, 17.0, palette::muted());
                }
            }
        }
        if let (Some(start), Some(p)) = (first, ui.paint()) {
            let g = |at: f32| (at * p.density).round() / p.batch.scale;
            p.batch
                .clip_since(start, g(x), g(top), g(x + w), g(top + strip_h));
        }
    }

    pub(super) fn draw_cape_picker(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
    ) {
        let state = self.backend.capes();
        let pad = 14.0;
        let gap = 8.0;
        let row_h = 42.0;
        let rows = if avail_h >= 260.0 {
            3
        } else if avail_h >= 202.0 {
            2
        } else {
            1
        };
        let cols = if w < 350.0 { 2 } else { 3 };
        let per_page = cols * rows;
        let item_count = match &state {
            CapeState::Ready(capes) if !capes.is_empty() => capes.len() + 1,
            _ => 0,
        };
        let pages = item_count.div_ceil(per_page);
        let page = self.cape_page.min(pages.saturating_sub(1));
        let shown_rows = item_count
            .saturating_sub(page * per_page)
            .min(per_page)
            .div_ceil(cols);
        let body_h = if shown_rows == 0 {
            if matches!(state, CapeState::Failed(_)) {
                80.0
            } else {
                36.0
            }
        } else {
            shown_rows as f32 * (row_h + gap) - gap + if pages > 1 { 32.0 + gap } else { 0.0 }
        };
        let h = pad * 2.0 + row_h + gap + body_h;
        let top = y + ((avail_h - h) * 0.5).max(0.0).round();
        let ix = x + pad;
        let iw = w - pad * 2.0;
        draw_plate(ui, x, top, w, h, palette::border());
        let header_y = top + pad;
        if let Some(p) = ui.paint() {
            p.text_line(
                Face::SemiBold,
                18.0,
                row_h,
                ix,
                header_y,
                palette::text(),
                tr("Capes"),
            );
        }
        draw_button(
            ui,
            hits,
            ButtonId::CloseCapes,
            ix + iw - 74.0,
            header_y,
            74.0,
            row_h,
            Tone::Secondary,
            tr("Done"),
        );
        let body_y = header_y + row_h + gap;
        match state {
            CapeState::Ready(capes) if !capes.is_empty() => {
                let cell_w = (iw - (cols - 1) as f32 * gap) / cols as f32;
                for i in page * per_page..(page * per_page + per_page).min(item_count) {
                    let at = i - page * per_page;
                    let (name, active) = if i == 0 {
                        (tr("None"), !capes.iter().any(|cape| cape.active))
                    } else {
                        let cape = &capes[i - 1];
                        (cape.name.as_str(), cape.active)
                    };
                    let tile_x = ix + (at % cols) as f32 * (cell_w + gap);
                    let tile_y = body_y + (at / cols) as f32 * (row_h + gap);
                    draw_button(
                        ui,
                        hits,
                        ButtonId::UseCape(i.checked_sub(1)),
                        tile_x,
                        tile_y,
                        cell_w,
                        row_h,
                        if active {
                            Tone::Banner
                        } else {
                            Tone::Secondary
                        },
                        "",
                    );
                    if let Some(p) = ui.paint() {
                        let ink = if active {
                            palette::text()
                        } else {
                            palette::body()
                        };
                        let art = i
                            .checked_sub(1)
                            .and_then(|i| self.backend.cape_art(&capes[i].id));
                        let mut tx = tile_x + 10.0;
                        if let Some(art) = art {
                            let scale = 1.6;
                            let ay = tile_y + (row_h - art.height as f32 * scale) * 0.5;
                            draw_cape_art(p, &art, tx, ay, scale);
                            tx += art.width as f32 * scale + 8.0;
                        }
                        let room = tile_x + cell_w - tx - if active { 27.0 } else { 10.0 };
                        let label = truncate_to_fit(p, Face::Medium, 12.0, name, room);
                        p.text_line(Face::Medium, 12.0, row_h, tx, tile_y, ink, &label);
                        if active {
                            draw_icon_check(
                                p,
                                tile_x + cell_w - 13.0,
                                tile_y + row_h * 0.5,
                                12.0,
                                palette::accent_star(),
                            );
                        }
                    }
                }
                if pages > 1 {
                    let nav_y = body_y + shown_rows as f32 * (row_h + gap);
                    let nav_w = 84.0;
                    if page > 0 {
                        draw_button(
                            ui,
                            hits,
                            ButtonId::CapePage(false),
                            ix,
                            nav_y,
                            nav_w,
                            32.0,
                            Tone::Secondary,
                            tr("Previous"),
                        );
                    }
                    if page + 1 < pages {
                        draw_button(
                            ui,
                            hits,
                            ButtonId::CapePage(true),
                            ix + iw - nav_w,
                            nav_y,
                            nav_w,
                            32.0,
                            Tone::Secondary,
                            tr("Next"),
                        );
                    }
                    if let Some(p) = ui.paint() {
                        let count = format!("{} / {pages}", page + 1);
                        let size = ui_theme::small();
                        let tx = ix + (iw - p.measure(Face::Mono, size, &count)) * 0.5;
                        p.text_line(Face::Mono, size, 32.0, tx, nav_y, palette::muted(), &count);
                    }
                }
            }
            state => {
                let (message, retry) = match &state {
                    CapeState::Ready(_) => (tr("This account has no capes."), false),
                    CapeState::Failed(error) => (error.as_str(), true),
                    _ => (tr("Loading capes…"), false),
                };
                if let Some(p) = ui.paint() {
                    let message = truncate_to_fit(p, Face::Regular, ui_theme::small(), message, iw);
                    p.text_line(
                        Face::Regular,
                        ui_theme::small(),
                        32.0,
                        ix,
                        body_y,
                        palette::muted(),
                        &message,
                    );
                }
                if retry {
                    draw_button(
                        ui,
                        hits,
                        ButtonId::RetryCapes,
                        ix,
                        body_y + 36.0,
                        86.0,
                        38.0,
                        Tone::Secondary,
                        tr("Retry"),
                    );
                }
            }
        }
    }
}
