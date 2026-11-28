//! The Minecraft capes owned by the active Microsoft account.

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_icon_check, draw_plate, palette, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{
    CapeState,
    i18n::{tr, trf},
};
use crate::ui_theme::{self, Face, color};

impl MobileLauncher {
    pub(super) fn draw_cape_control(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let label = match self.backend.capes() {
            CapeState::Ready(capes) => {
                let active = capes.iter().find(|cape| cape.active);
                let name = active.map_or(tr("None"), |cape| cape.name.as_str());
                trf("Cape · {name}", &[("name", name)])
            }
            _ => tr("Capes").to_owned(),
        };
        draw_button(
            ui,
            hits,
            ButtonId::OpenCapes,
            x,
            y,
            w,
            h,
            Tone::Secondary,
            &label,
        );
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
                            for (j, rgba) in art.rgba.chunks_exact(4).enumerate() {
                                if rgba[3] == 0 {
                                    continue;
                                }
                                let (u, v) = (j % art.width as usize, j / art.width as usize);
                                let rgb = u32::from_be_bytes([0, rgba[0], rgba[1], rgba[2]]);
                                p.rounded(
                                    tx + u as f32 * scale,
                                    ay + v as f32 * scale,
                                    scale,
                                    scale,
                                    0.0,
                                    color::hex(rgb, rgba[3]),
                                );
                            }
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
