//! The PC's Skins & Capes page: the player's header, their six kept skins and the account's capes as cards.
use super::capes::draw_cape_art;
use super::desktop::chips;
use super::desktop_input::{Bar, PAGE};
use super::shell::INSET;
use super::widgets::{
    Canvas, HitRect, account_short, clip_list, draw_icon_ban, draw_skin_3d, palette, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher, Page, SKIN_SLOTS};
use crate::launcher_backend::{Account, Cape, CapeState, SkinUpload, i18n::{tr, trf}};
use crate::ui_theme::{Face, PC_COVER_RADIUS, Ui, color};

/// Around a card's picture: what lights up under the mouse.
const PAD: f32 = 12.0;

// These studio surfaces intentionally have a very subdued accent hue. Retain
// the approved Meridian Violet pixels exactly, and transplant each surface's
// existing brightness range/chroma to the chosen swatch hue on other themes.
// This colours only launcher chrome, never the player's skin or cape artwork.
fn studio_rgb(theme: usize, violet: u32) -> u32 {
    if theme == palette::DEFAULT_THEME { return violet; }
    let accent = palette::THEMES[theme].1;
    let channels = |rgb: u32| [rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255];
    let [r, g, b] = channels(violet);
    let low = r.min(g).min(b);
    let spread = r.max(g).max(b) - low;
    let [r, g, b] = channels(accent);
    let min = r.min(g).min(b);
    let range = r.max(g).max(b) - min;
    let tint = |value: u32| if range == 0 { low } else { low + ((value - min) * spread + range / 2) / range };
    tint(r) << 16 | tint(g) << 8 | tint(b)
}

pub(super) fn studio_color(theme: usize, violet: u32) -> u32 {
    color::hex(studio_rgb(theme, violet), 255)
}

/// A skin or a cape: its picture, given the middle and the side of its square, over its name and what it is.
fn card(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, hit: HitRect, (lit, chosen): (bool, bool), (name, sub): (&str, &str), tile: u32,
    picture: impl FnOnce(&mut Ui, f32, f32, f32),
) {
    if let Some(p) = ui.paint() {
        let (x, y, side) = (hit.x + PAD, hit.y + PAD, hit.w - 2.0 * PAD);
        if lit {
            p.rounded(hit.x, hit.y, hit.w, hit.h, PC_COVER_RADIUS, palette::raised());
        }
        // What is worn is marked as on the phone.
        p.rounded(x, y, side, side, PC_COVER_RADIUS, if chosen { palette::accent_fill() } else { tile });
        if chosen {
            p.border(x, y, side, side, PC_COVER_RADIUS, palette::accent());
        }
        picture(p, x + side * 0.5, y + side * 0.5, side);
        let ink = if chosen { palette::accent() } else { palette::text() };
        p.text_line(Face::Medium, 14.0, 20.0, x, y + side + 8.0, ink, &truncate_to_fit(p, Face::Medium, 14.0, name, side));
        p.text_line(Face::Regular, 14.0, 20.0, x, y + side + 28.0, palette::muted(), &truncate_to_fit(p, Face::Regular, 14.0, sub, side));
    }
    hits.push(hit);
}

/// The turntable and its inspector share a centred, capped hero. The card
/// shows real slot positions: three on a regular desktop, or fewer where
/// necessary. Its height never depends on how many skins happen to be saved.
#[derive(Debug)]
struct StudioLayout {
    hero: f32,
    width: f32,
    model_w: f32,
    model_h: f32,
    card_w: f32,
    card_top: f32,
    card_h: f32,
    row_h: f32,
    rows: usize,
    compact: bool,
}

impl StudioLayout {
    fn actions_top(&self) -> f32 { self.card_top + self.card_h + 12.0 }
    fn capes_top(&self) -> f32 { (self.hero + 24.0).max(self.actions_top() + 32.0 + 24.0) }
}

fn studio_layout(w: f32, h: f32, kept: bool) -> StudioLayout {
    let hero = (h * 0.64).clamp(334.0, 470.0);
    let width = w.min(1260.0);
    let model_w = width * 0.58;
    let model_h = hero - 100.0;
    let card_w = width - model_w - 24.0;
    let room = hero - 76.0;
    let compact = width < 1000.0;
    // Keep a full-width status line and a separate pager below it on compact
    // windows; use one calm footer row where both fit side by side.
    let fixed = if compact { 160.0 } else { 142.0 };
    let available = room - fixed;
    let rows = (available / 48.0).floor().clamp(1.0, 3.0) as usize;
    let row_h = (available / rows as f32).floor().clamp(48.0, if compact { 54.0 } else { 58.0 });
    let card_h = if kept { fixed + rows as f32 * row_h } else { 116.0 };
    let card_top = 72.0 + (room - card_h).max(0.0) * 0.5;
    StudioLayout { hero, width, model_w, model_h, card_w, card_top, card_h, row_h, rows, compact }
}

/// Anchor a group to a slot, rather than carrying a stale ordinal across resizes.
/// Three, two and one all divide SKIN_SLOTS, so the last group never needs ghost rows.
fn studio_page_start(anchor: usize, rows: usize) -> usize {
    let rows = rows.clamp(1, 3);
    (anchor.min(SKIN_SLOTS - 1) / rows) * rows
}

pub(super) fn cycle_studio_page(anchor: usize, rows: usize) -> usize {
    let rows = rows.clamp(1, 3);
    (studio_page_start(anchor, rows) + rows) % SKIN_SLOTS
}

fn cape_grid(width: f32) -> (usize, f32) {
    let cols = ((width + 2.0 * PAD) / 148.0).floor().max(2.0) as usize;
    (cols, ((width + 2.0 * PAD) / cols as f32).floor().min(148.0))
}

/// A sticky control owns its own small pocket, not a full-width header. Keep
/// one hit/focus target for each underlying control, using its largest exposed
/// rectangle when the pocket crosses it. Touching edges are not an overlap.
fn outside_restore(hit: HitRect, restore: HitRect) -> Option<HitRect> {
    let (right, bottom) = (hit.x + hit.w, hit.y + hit.h);
    let (rx, ry) = (restore.x + restore.w, restore.y + restore.h);
    if right <= restore.x || hit.x >= rx || bottom <= restore.y || hit.y >= ry {
        return Some(hit);
    }
    // Half a dp of breathing room also avoids floating-point edge overlap on
    // fractional-DPI windows. The largest exposed area remains actionable.
    let (left_end, right_start) = (restore.x - 0.5, rx + 0.5);
    let (top_end, bottom_start) = (restore.y - 0.5, ry + 0.5);
    [
        HitRect { w: left_end - hit.x, ..hit },
        HitRect { x: right_start, w: right - right_start, ..hit },
        HitRect { h: top_end - hit.y, ..hit },
        HitRect { y: bottom_start, h: bottom - bottom_start, ..hit },
    ]
    .into_iter()
    .filter(|part| part.w > 0.0 && part.h > 0.0)
    .max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))
}

impl MobileLauncher {
    // The account window preserves the visible studio exactly as it was, but
    // only the real studio route may expose a switch target or accept commands.
    fn studio_slots_available(&self) -> bool {
        self.desktop && self.page_shown() == super::Route::Skins && !self.library.profile_overview
            && !self.wardrobe_open && !self.cape_modal_open && !self.skin_uploading
            && !self.skin_retry && self.desktop_skin_picker.is_none()
            && matches!(self.backend.account(), Some(Account::Microsoft { .. } | Account::Offline { .. }))
    }

    pub(super) fn can_switch_studio_slots(&self) -> bool {
        self.route == super::Route::Skins && self.studio_slots_available()
    }

    pub(super) fn draw_desktop_skins(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, page: &Page<'_>) {
        let (x, y, w, h) = (page.x, page.y, page.w, page.h);
        let (left, page_w) = (x - INSET, w + 2.0 * INSET);
        let pointer = ui.ro().cursor;
        let over = (left..left + page_w).contains(&pointer.0) && (y..y + h).contains(&pointer.1);
        let restore = HitRect { id: ButtonId::Desktop(super::desktop_menu::Command::CloseStudio),
            x: x + w - 36.0, y: y + 12.0, w: 36.0, h: 36.0 };
        // No hover state or tooltip leaks through the sticky restore control.
        let cursor = if restore.contains(pointer) { (-1.0, -1.0) } else { pointer };
        if let Some(p) = ui.paint() { p.cursor = cursor; }

        let account = page.account.as_ref();
        let microsoft = matches!(account, Some(Account::Microsoft { .. }));
        // Ely.by keeps a player's skin on its own website.
        let kept = microsoft || matches!(account, Some(Account::Offline { .. }));
        let slots = account.map(|a| self.backend.skin_slots(a)).unwrap_or_default();
        let chosen = self.skin_slot.min(SKIN_SLOTS - 1);
        let slot = slots[chosen].as_ref();
        let arms = |own: bool| if self.skin_slim_edited { self.skin_slim } else { own };
        let skin = match (&self.skin_pick, slot) {
            (Some(pick), _) => Some((pick.skin.clone(), self.skin_slim)),
            (None, Some(slot)) => Some((slot.skin.clone(), arms(slot.slim))),
            _ => account.and_then(|a| self.backend.player_skin(a)).map(|(skin, own)| (skin, arms(own))),
        };
        let slim = skin.as_ref().map_or(self.skin_slim, |skin| skin.1);
        let skin_name = |i: usize| trf("Skin {number}", &[("number", &(i + 1).to_string())]);
        let capes = microsoft.then(|| self.backend.capes());
        let all: &[Cape] = if let Some(CapeState::Ready(all)) = &capes { all } else { &[] };
        let worn = all.iter().position(|cape| cape.active);
        let g = studio_layout(w, h, kept);
        self.library.studio_skin_rows.set(g.rows);

        // Each empty row offers Add skin itself. Keep the existing retry action
        // and all-slots-full replacement action; do not duplicate the add button.
        let upload = self.backend.skin_upload();
        let retry = !self.skin_uploading && (self.skin_retry || matches!(&upload, SkinUpload::Failed(_)));
        let header_action = if kept && retry { Some((ButtonId::UseSkin, tr("Retry Save"))) }
            else if kept && slots.iter().all(Option::is_some) { Some((ButtonId::PickSkin, tr("Replace skin"))) }
            else { None };

        // Natural 124dp cape thumbnails, without stretching a small collection
        // into enormous cards. Wider pages fit more columns, not larger art.
        let gallery_x = x + (w - g.width) * 0.5;
        let (cols, pitch) = cape_grid(g.width);
        let cape_h = pitch + 28.0;
        let rows = |cards: usize| cards.div_ceil(cols) as f32;
        let capes_at = g.capes_top();
        let total = match &capes {
            None => capes_at + 96.0,
            Some(_) if all.is_empty() => capes_at + 128.0,
            Some(_) => capes_at + 40.0 + rows(all.len() + 1) * cape_h + 24.0,
        };
        let limit = (total - h).max(0.0);
        self.feed_limit.set(limit);
        let scroll = self.feed_scroll.get().min(limit);
        let top = y - scroll;
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        let place = |id, i: usize, from: f32, h: f32| HitRect {
            id,
            x: gallery_x - PAD + (i % cols) as f32 * pitch,
            y: top + from + (i / cols) as f32 * h,
            w: pitch,
            h,
        };
        let seen = |hit: &HitRect| hit.y < y + h && hit.y + hit.h > y;

        self.skin_drag_bounds.set(None);
        let model_x = x + (w - g.width) * 0.5;
        let card_x = model_x + g.model_w + 24.0;
        let card_y = top + g.card_top;
        let padding = if g.width >= 1000.0 { 22.0 } else { 16.0 };
        let detail_x = card_x + padding;
        let detail_w = g.card_w - 2.0 * padding;
        // Same top-right placement as the phone's Skins heading. Keep the
        // optional Replace/Retry button to its left; the inspector stays put.
        let header_w = detail_w - if kept { 44.0 } else { 0.0 };
        let action_w = header_action.map_or(0.0, |(_, label)|
            (ui.ro().measure(Face::Medium, 13.0, label) + 24.0).min(header_w * 0.45));
        let title_w = header_w - if header_action.is_some() { action_w + 12.0 } else { 0.0 };
        let sy = top + 60.0;
        let sh = g.model_h;
        let cx = model_x + g.model_w * 0.5;
        let stage = (model_x, sy.max(y), g.model_w, (sy + sh).min(y + h) - sy.max(y));
        self.panel_model.set((stage.3 > 0.0).then_some(stage));
        if let Some(p) = ui.paint() {
            super::desktop::fade(p, left, top, page_w, capes_at, 8.0,
                studio_color(self.theme, 0x282330), palette::page(), false);
            let name = account.map_or(tr("Player"), account_short);
            p.text_line(Face::SemiBold, 28.0, 48.0, model_x, top + 10.0, palette::text(), tr("Skins & Capes"));
            p.text_line(Face::Regular, 14.0, 20.0, model_x, top + 50.0, palette::muted(),
                &truncate_to_fit(p, Face::Regular, 14.0, name, g.model_w));
            let pixels: &[u8] = skin.as_ref().map(|(skin, _)| skin.as_ref()).unwrap_or_else(|| super::desktop::preview_mannequin());
            let cape = worn.and_then(|i| self.backend.cape_art(&all[i].id));
            if stage.3 > 0.0 {
                // Unboxed actual model, like the approved turntable concept. The
                // ambient glow is the same one used by the existing skin viewer.
                super::widgets::draw_turntable_glow(p, cx, sy + sh * 0.55, (sh * 0.44).min(g.model_w * 0.42));
                draw_skin_3d(p, cx, sy + sh * 0.5, (sh / 37.0).min(g.model_w / 27.0),
                    pixels, slim, self.skin_yaw, self.skin_pitch, cape.as_ref());
            }
            p.rounded(card_x, card_y + 3.0, g.card_w, g.card_h, 12.0, color::hex(0x000000, 26));
            p.rounded(card_x, card_y, g.card_w, g.card_h, 12.0, studio_color(self.theme, 0x24212a));
            p.border(card_x, card_y, g.card_w, g.card_h, 12.0, studio_color(self.theme, 0x3a3441));
            p.text_line(Face::SemiBold, 18.0, 32.0, detail_x, card_y + 8.0, palette::text(),
                &truncate_to_fit(p, Face::SemiBold, 18.0, tr("Skin profiles"), title_w));
            p.text_line(Face::Regular, 14.0, 24.0, detail_x, card_y + 44.0, palette::muted(), tr("Model"));
        }
        if kept {
            let row_top = card_y + if g.compact { 110.0 } else { 104.0 };
            let row_h = g.row_h;
            let first = studio_page_start(self.library.studio_skin_anchor, g.rows);
            let end = first + g.rows;
            let status_y = row_top + g.rows as f32 * row_h + if g.compact { 18.0 } else { 10.0 };
            for (n, i) in (first..end).enumerate() {
                let saved = slots[i].as_ref();
                // A validated file awaiting its local write is a real preview,
                // not an empty placeholder even if the disk write has failed.
                let pending = self.skin_pick.as_ref().filter(|_| i == chosen);
                let preview = pending.map(|pick| (pick.skin.as_ref(), self.skin_slim))
                    .or_else(|| saved.map(|slot| (&slot.skin[..], slot.slim)));
                let current = i == chosen && preview.is_some();
                let hit = HitRect { id: ButtonId::SkinSlot(i), x: detail_x, y: row_top + row_h * n as f32,
                    w: detail_w, h: row_h };
                if let Some(p) = ui.paint() {
                    if n > 0 {
                        p.rounded(hit.x + 8.0, hit.y, hit.w - 16.0, 1.0, 0.0, color::hex(0xffffff, 14));
                    }
                    if current || hit.contains(cursor) {
                        let fill = if current { studio_color(self.theme, 0x362d43) } else { studio_color(self.theme, 0x2d2934) };
                        p.rounded(hit.x, hit.y + 2.0, hit.w, hit.h - 4.0, 6.0, fill);
                    }
                    // Real saved full-body previews and the empty Add affordance
                    // use the exact same muted box, so the card never jumps.
                    let thumb_h = row_h - 8.0;
                    let thumb_w = (thumb_h + 10.0).min(66.0);
                    let thumb_x = hit.x + 4.0;
                    let thumb_y = hit.y + 4.0;
                    let fill = if current { palette::accent_fill() } else { studio_color(self.theme, 0x2b2832) };
                    p.rounded(thumb_x, thumb_y, thumb_w, thumb_h, 6.0, fill);
                    let border = if current { palette::accent() } else { studio_color(self.theme, 0x3a3541) };
                    p.border(thumb_x, thumb_y, thumb_w, thumb_h, 6.0, border);
                    let thumb_cx = thumb_x + thumb_w * 0.5;
                    let thumb_cy = thumb_y + thumb_h * 0.5;
                    if let Some((pixels, model_slim)) = preview {
                        draw_skin_3d(p, thumb_cx, thumb_cy,
                            (thumb_h - 8.0) / 39.0, pixels, model_slim, -0.35, 0.12, None);
                    } else {
                        super::desktop::icon(p, ButtonId::OpenNewProfile, thumb_cx, thumb_cy, 18.0, palette::muted());
                    }
                    let text_x = thumb_x + thumb_w + 12.0;
                    let text_w = hit.x + hit.w - text_x - 30.0;
                    let inset = (row_h - 32.0) * 0.5;
                    let ink = if preview.is_some() { palette::text() } else { palette::muted() };
                    let state = if let Some((_, model_slim)) = preview {
                        let kind = if model_slim { tr("Slim") } else { tr("Classic") };
                        let worn = saved.is_some_and(|slot| slot.worn);
                        if current && (pending.is_some() || self.skin_uploading || self.skin_retry || !worn) {
                            format!("{kind} · {}", tr("Preview"))
                        } else if worn {
                            format!("{kind} · {}", tr("Equipped"))
                        } else { kind.to_owned() }
                    } else { tr("Add skin").to_owned() };
                    p.text_line(Face::Medium, 13.0, 17.0, text_x, hit.y + inset, ink,
                        &truncate_to_fit(p, Face::Medium, 13.0, &skin_name(i), text_w));
                    p.text_line(Face::Regular, 11.0, 15.0, text_x, hit.y + inset + 17.0, palette::value(),
                        &truncate_to_fit(p, Face::Regular, 11.0, &state, text_w));
                    if current {
                        super::widgets::draw_icon_check(p, hit.x + hit.w - 14.0, hit.y + row_h * 0.5, 14.0, palette::accent());
                    }
                }
                hits.push(hit);
            }
            if let Some(p) = ui.paint() {
                let (status, ink) = match (&self.skin_error, upload) {
                    (Some(why), _) => (why.clone(), page.col_danger),
                    _ if self.skin_uploading => (tr("Saving.").to_owned(), palette::muted()),
                    (_, SkinUpload::Failed(why)) => (why, page.col_danger),
                    _ if slot.is_some() && microsoft => (tr("Saved locally · Syncs on Play").to_owned(), palette::muted()),
                    _ if slot.is_some() => (tr("Skin updated.").to_owned(), page.col_success),
                    _ if slots.iter().any(Option::is_some) => (tr("Select skin").to_owned(), palette::muted()),
                    _ => (tr("No saved skins").to_owned(), palette::muted()),
                };
                p.text_line(Face::Regular, 12.0, 16.0, detail_x, status_y, ink,
                    &truncate_to_fit(p, Face::Regular, 12.0, &status, detail_w));
            }
            let id = ButtonId::Desktop(super::desktop_menu::Command::SwitchSkinProfiles);
            let swap = HitRect { id, x: detail_x + detail_w - 36.0, y: card_y + 7.0, w: 36.0, h: 36.0 };
            // One non-mutating circular page switch, like Android. Do not accept
            // stale clicks or focus while a picker/save/skin editor owns input.
            let enabled = self.can_switch_studio_slots();
            if enabled {
                super::desktop::tool(ui, hits, id, swap.x, swap.y, swap.w);
            } else if let Some(p) = ui.paint() {
                let ink = if self.studio_slots_available() { palette::value() } else { studio_color(self.theme, 0x56535b) };
                super::desktop::icon(p, id, swap.x + 18.0, swap.y + 18.0, 23.0, ink);
            }
            if enabled && let Some(p) = ui.paint()
                && (swap.contains(cursor) || self.library.focus.is_some_and(|(focus, _)| focus == id))
            {
                super::desktop::bar_name(p, &(tr("Switch skin profiles").to_owned(), swap.x + 18.0, swap.y + 18.0));
            }
        }
        // Keep the rotation hint below the model, and the two inspector actions
        // centred under that card: Reset to the left, Edit to the right. Their
        // row extends the gallery start only when a compact viewport needs it.
        if let Some(p) = ui.paint() {
            let hint = tr("Drag to rotate");
            let label = truncate_to_fit(p, Face::Regular, 12.0, hint, (g.model_w - 24.0).max(0.0));
            let tw = p.measure(Face::Regular, 12.0, &label);
            p.text_line(Face::Regular, 12.0, 32.0, cx - tw * 0.5, top + g.hero - 36.0, palette::muted(), &label);
        }
        let action_y = top + g.actions_top();
        let gap = if kept { 12.0 } else { 0.0 };
        let available = (detail_w - gap).max(0.0);
        let scale = (available / if kept { 224.0 } else { 120.0 }).min(1.0);
        let reset_w = 120.0 * scale;
        let edit_w = if kept { 104.0 * scale } else { 0.0 };
        let at = card_x + (g.card_w - reset_w - gap - edit_w) * 0.5;
        super::widgets::draw_button(ui, hits, ButtonId::ResetSkinView, at, action_y,
            reset_w, 32.0, super::widgets::Tone::Secondary, tr("Reset view"));
        if kept {
            super::widgets::draw_button(ui, hits, ButtonId::EditSkin, at + reset_w + gap, action_y,
                edit_w, 32.0, super::widgets::Tone::Secondary, tr("Edit skin"));
        }
        if kept {
            if let Some((id, label)) = header_action {
                super::widgets::draw_button(ui, hits, id, detail_x + header_w - action_w, card_y + 9.0,
                    action_w, 30.0, super::widgets::Tone::Secondary, label);
            }
            super::widgets::draw_segmented(ui, hits, detail_x, card_y + 68.0, detail_w, 32.0,
                &[(Some(ButtonId::SkinArms(false)), tr("Classic")), (Some(ButtonId::SkinArms(true)), tr("Slim"))],
                usize::from(slim), true);
        } else if account.is_some() {
            chips(ui, hits, detail_x, card_y + 68.0, detail_w, &[(ButtonId::OpenElySkins, tr("Change Skin on ely.by"), false)]);
        }
        if capes.is_none() {
            if let Some(p) = ui.paint() {
                p.text_line(Face::SemiBold, 24.0, 40.0, gallery_x, top + capes_at - 8.0, palette::text(), tr("Capes"));
                p.text_line(Face::Regular, 14.0, 24.0, gallery_x, top + capes_at + 36.0, palette::muted(), tr("No capes on this account."));
            }
        }

        if let Some(state) = &capes {
            let (note, retry) = match state {
                CapeState::Ready(all) if all.is_empty() => (tr("No capes on this account."), false),
                CapeState::Ready(_) => ("", false),
                CapeState::Loading => (tr("Loading…"), false),
                CapeState::Failed(why) => (why.as_str(), true),
                CapeState::Idle => (tr("Unavailable"), true),
            };
            if let Some(p) = ui.paint() {
                p.text_line(Face::SemiBold, 24.0, 40.0, gallery_x, top + capes_at - 8.0, palette::text(), tr("Capes"));
                let note = truncate_to_fit(p, Face::Regular, 14.0, note, g.width);
                p.text_line(Face::Regular, 14.0, 20.0, gallery_x, top + capes_at + 32.0, palette::muted(), &note);
            }
            if retry {
                chips(ui, hits, gallery_x, top + capes_at + 68.0, g.width, &[(ButtonId::RetryCapes, tr("Retry"), false)]);
            }
        }
        for i in 0..=all.len() {
            let own = i.checked_sub(1);
            let hit = place(ButtonId::UseCape(own), i, capes_at + 40.0, cape_h);
            if all.is_empty() || !seen(&hit) {
                continue;
            }
            let lit = over && hit.contains(cursor);
            let name = own.map_or(tr("None"), |i| all[i].name.as_str());
            card(ui, hits, hit, (lit, own == worn), (name, ""), studio_color(self.theme, 0x1a191e), |p, cx, cy, side| {
                let Some(i) = own else { return draw_icon_ban(p, cx, cy, 40.0, palette::muted()) };
                if let Some(art) = self.backend.cape_art(&all[i].id) {
                    // Whole pixels, so that all of its squares are alike.
                    let whole = |v: f32| (v * p.density).floor() / p.density;
                    let scale = whole(side * 0.72 / art.height as f32);
                    let [w, h] = [art.width, art.height].map(|n| n as f32 * scale * 0.5);
                    draw_cape_art(p, &art, whole(cx - w), whole(cy - h), scale);
                }
            });
        }
        clip_list(ui, hits, first_vertex, first_hit, left, y, page_w, h);
        let exposed: Vec<_> = hits.drain(first_hit..).filter_map(|hit| outside_restore(hit, restore)).collect();
        hits.extend(exposed);
        if let Some(p) = ui.paint() {
            p.cursor = pointer;
            // Only the scrolled state needs a small opaque backing for the
            // icon over moving content. Keep the initial gradient and title
            // untouched; no opaque toolbar or duplicate heading.
            if scroll > 0.0 {
                p.rounded(restore.x, restore.y, restore.w, restore.h, restore.w * 0.5, palette::page());
            }
        }
        super::desktop::tool(ui, hits, restore.id, restore.x, restore.y, restore.w);
        if let Some(p) = ui.paint() && (restore.contains(p.cursor) || self.library.focus.is_some_and(|(id, _)| id == restore.id)) {
            super::desktop::bar_name(p, &(tr("Return to previous page").to_owned(), restore.x + 18.0, restore.y + 18.0));
        }
        self.scroll_bar(ui, hits, PAGE, over, Bar { right: left + page_w, top: y, viewport: h, content: total, scroll });
    }
}


#[cfg(test)]
mod studio_geometry_tests {
    use super::*;

    #[test]
    fn sticky_restore_pocket_preserves_the_largest_visible_hit_without_overlap() {
        // The native 1280x720 scaled failure: a clipped SkinSlot(1) row
        // straddled the restore target by 14dp at its right edge.
        let row = HitRect { id: ButtonId::SkinSlot(1), x: 763.2216, y: 64.0,
            w: 428.195, h: 57.63994 };
        let restore = HitRect { id: ButtonId::Desktop(super::super::desktop_menu::Command::CloseStudio),
            x: 1177.4166, y: 76.0, w: 36.0, h: 36.0 };
        let cut = outside_restore(row, restore).unwrap();
        assert_eq!(cut.id, row.id);
        assert_eq!((cut.x, cut.y, cut.h), (row.x, row.y, row.h));
        assert!(cut.w > row.w * 0.95 && cut.x + cut.w <= restore.x);
        assert!(cut.contains((row.x + 18.0, restore.y + 18.0)));
        assert!(!cut.contains((restore.x + 1.0, restore.y + 18.0)));

        // Small controls partly crossing the pocket can keep the portion
        // below it, without duplicate focus targets or an invisible hit.
        let small = HitRect { x: restore.x, y: restore.y + 24.0, w: 30.0, h: 36.0, ..row };
        let cut = outside_restore(small, restore).unwrap();
        assert_eq!(cut.w, small.w);
        assert!(cut.y >= restore.y + restore.h && cut.h > 20.0);
        let covered = HitRect { x: restore.x + 4.0, y: restore.y + 4.0, w: 20.0, h: 20.0, ..row };
        assert!(outside_restore(covered, restore).is_none());
        let clear = HitRect { y: restore.y + restore.h, ..row };
        let cut = outside_restore(clear, restore).unwrap();
        assert_eq!((cut.x, cut.y, cut.w, cut.h), (clear.x, clear.y, clear.w, clear.h));
    }

    #[test]
    fn regular_studio_has_two_three_slot_pages_and_fixed_card_geometry() {
        for (w, h) in [(1376.0, 748.0), (1136.0, 608.0), (1216.0, 568.0), (1856.0, 881.0)] {
            let g = studio_layout(w, h, true);
            assert_eq!(g.rows, 3, "{w}x{h}");
            assert!(g.card_w < 540.0 && g.card_h <= 326.0);
            assert!(g.card_top + g.card_h <= g.hero);
            assert_eq!(g.actions_top(), g.card_top + g.card_h + 12.0);
            assert!(g.capes_top() >= g.actions_top() + 32.0 + 24.0);
            assert!(60.0 + g.model_h < g.hero - 36.0);
            assert_eq!(studio_page_start(0, g.rows), 0);
            assert_eq!(cycle_studio_page(0, g.rows), 3);
            assert_eq!(cycle_studio_page(3, g.rows), 0);
        }
    }

    #[test]
    fn compact_studio_pages_are_stable_complete_and_within_the_hero() {
        for (w, h) in [(736.0, 448.0), (976.0, 548.0), (1044.0, 540.0), (520.0, 360.0)] {
            let g = studio_layout(w, h, true);
            assert!((1..=3).contains(&g.rows) && SKIN_SLOTS % g.rows == 0);
            assert!(g.card_top + g.card_h <= g.hero);
            assert_eq!(g.actions_top(), g.card_top + g.card_h + 12.0);
            assert!(g.capes_top() >= g.actions_top() + 32.0 + 24.0);
            assert!(g.row_h >= 48.0);
            let mut seen = Vec::new();
            let mut first = 0;
            for _ in 0..SKIN_SLOTS / g.rows {
                seen.extend(first..first + g.rows);
                first = cycle_studio_page(first, g.rows);
            }
            assert_eq!(seen, (0..SKIN_SLOTS).collect::<Vec<_>>());
            assert_eq!(first, 0);
            for anchor in 0..SKIN_SLOTS {
                let start = studio_page_start(anchor, g.rows);
                assert!((start..start + g.rows).contains(&anchor));
            }
        }
        assert_eq!(studio_layout(736.0, 448.0, true).rows, 2);
        // A resized page retains its anchor rather than getting stuck at a stale ordinal.
        assert_eq!(studio_page_start(5, 3), 3);
        assert_eq!(cycle_studio_page(5, 3), 0);
        assert_eq!(studio_page_start(5, 2), 4);
        assert_eq!(cycle_studio_page(5, 2), 0);
    }

    #[test]
    fn studio_surfaces_follow_every_theme_without_changing_violet_or_text_contrast() {
        let surfaces = [0x282330, 0x24212a, 0x3a3441, 0x362d43, 0x2d2934, 0x2b2832, 0x3a3541, 0x1a191e];
        let channels = |rgb: u32| [rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255];
        let luminance = |rgb| channels(rgb).into_iter().zip([0.2126, 0.7152, 0.0722]).map(|(v, weight)| {
            let x = v as f64 / 255.0;
            weight * if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        }).sum::<f64>();
        for original in surfaces {
            assert_eq!(studio_color(palette::DEFAULT_THEME, original), color::hex(original, 255));
            let [r, g, b] = channels(studio_rgb(1, original));
            assert!(g > r && g > b, "Emerald surface is not green: {original:06x}");
            for (theme, &(_, accent)) in palette::THEMES.iter().enumerate() {
                let target = studio_rgb(theme, original);
                let c = channels(target); let a = channels(accent);
                assert_eq!(c.iter().min(), channels(original).iter().min());
                assert_eq!(c.iter().max(), channels(original).iter().max());
                if theme != palette::DEFAULT_THEME {
                    for i in 0..3 { for j in 0..3 { if a[i] >= a[j] { assert!(c[i] >= c[j]); } } }
                }
                assert!((luminance(0xaaa8b1) + 0.05) / (luminance(target) + 0.05) >= 4.5);
            }
        }
        assert_eq!(studio_rgb(1, 0x282330), 0x233028);
        assert_eq!(studio_rgb(1, 0x24212a), 0x212a24);
    }

    #[test]
    fn cape_collection_fit_more_columns_instead_of_scaling_thumbnails() {
        for width in [736.0, 1136.0, 1260.0] {
            let (cols, pitch) = cape_grid(width);
            assert!((110.0..=130.0).contains(&(pitch - 2.0 * PAD)));
            assert!(cols as f32 * pitch <= width + 2.0 * PAD);
        }
        assert!(cape_grid(1260.0).0 > cape_grid(736.0).0);
    }
}
