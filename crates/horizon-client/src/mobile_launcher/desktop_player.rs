//! The PC's player page: who is signed in, the way to the skin, and every profile as a card.
use super::desktop::{chips, fade, hero_gradient};
use super::desktop_home::play_circle;
use super::desktop_input::{Bar, PAGE};
use super::desktop_menu::Command;
use super::desktop_profile::{header_sizes, header_text};
use super::shell::{CORNER, INSET};
use super::widgets::{
    Canvas, HitRect, account_provider_tag, account_short, clip_list, count_label, draw_avatar, palette, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher, Page};
use crate::launcher_backend::{Head, i18n::tr};
use crate::ui_theme::{Face, Ui, color};

/// Around a card's picture: what lights up under the mouse.
const PAD: f32 = 12.0;

/// The top of the player's account page: their head on its colour, a small line, their name and what they have.
pub(super) fn player_header(
    p: &mut Ui, (left, top, page_w): (f32, f32, f32), (hero, art, title_px): (f32, f32, f32), scroll: f32,
    head: Option<&Head>, (label, name, sub): (&str, &str, &str),
) {
    let (x, right) = (left + INSET, left + page_w - INSET);
    let tint = head.map_or(color::hex(0x64465e, 255), |head| super::artwork::page_tint(head));
    let seam = hero_gradient(p, left, top, page_w, hero, tint, CORNER, palette::page(), scroll.min(hero - CORNER));
    fade(p, left, top + hero, page_w, 227.0, 0.0, seam, palette::page(), false);
    let ay = top + hero - 24.0 - art;
    p.shadow(x, ay + 4.0, art, art, art * 0.5, 48.0, 128);
    draw_avatar(p, x, ay, art, head, name);
    let tx = x + art + if hero > 200.0 { 24.0 } else { 16.0 };
    let meta_y = header_text(p, (tx, right - tx), top + hero + 3.0, title_px, label, name);
    let sub = truncate_to_fit(p, Face::Medium, 14.0, sub, right - tx);
    p.text_line(Face::Medium, 14.0, 24.0, tx, meta_y, palette::text(), &sub);
}

impl MobileLauncher {
    pub(super) fn draw_desktop_player(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, page: &Page<'_>) {
        let (x, y, w, h) = (page.x, page.y, page.w, page.h);
        let (left, page_w) = (x - INSET, w + 2.0 * INSET);
        let cursor = ui.ro().cursor;
        let over = (left..left + page_w).contains(&cursor.0) && (y..y + h).contains(&cursor.1);
        let sizes @ (hero, ..) = header_sizes(page_w, h);
        let actions = if hero > 300.0 { 104.0 } else { 88.0 };
        // Whole columns: the covers grow a little to fill the width.
        let cols = ((w + 2.0 * PAD) / 178.0).floor().max(2.0);
        let pitch = ((w + 2.0 * PAD) / cols).floor();
        let (cover, card_h) = (pitch - 2.0 * PAD, pitch + 48.0);
        let list = hero + actions + 40.0 + PAD;
        let total = list + (page.profiles.len() as f32 / cols).ceil() * card_h + 24.0;
        let limit = (total - h).max(0.0);
        self.feed_limit.set(limit);
        let scroll = self.feed_scroll.get().min(limit);
        let top = y - scroll;
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());

        if let Some(p) = ui.paint() {
            let account = page.account.as_ref();
            let head = account.and_then(|a| self.backend.player_head(a));
            let name = account.map_or(tr("Player"), account_short);
            let provider = account.map_or(tr("Account"), account_provider_tag);
            let sub = format!("{provider}  ·  {}", count_label(page.profiles.len(), tr("profile"), tr("profiles")));
            player_header(p, (left, top, page_w), sizes, scroll, head.as_ref(), (tr("Player"), name, &sub));
        }
        chips(ui, hits, x, top + hero + (actions - 32.0) * 0.5, w, &[
            (ButtonId::EditSkin, tr("Edit skin"), false),
            (ButtonId::OpenSkins, tr("Skins & Capes"), false),
            (ButtonId::Desktop(Command::NewProfile), tr("New profile"), false),
        ]);

        if let Some(p) = ui.paint() {
            p.text_line(Face::SemiBold, 24.0, 40.0, x, top + hero + actions - 8.0, palette::text(), tr("Profiles"));
        }
        let selected = self.backend.selected_profile();
        for (i, profile) in page.profiles.iter().enumerate() {
            let (col, row) = (i % cols as usize, i / cols as usize);
            let card = HitRect {
                id: ButtonId::SelectProfile(i),
                x: x - PAD + col as f32 * pitch,
                y: top + list - PAD + row as f32 * card_h,
                w: pitch,
                h: card_h,
            };
            if card.y >= y + h || card.y + card.h <= y {
                continue;
            }
            let hover = over && card.contains(cursor);
            let play = self.cover_action(i, &profile.id).filter(|_| hover).map(|id| HitRect {
                id,
                x: card.x + PAD + cover - 56.0,
                y: card.y + PAD + cover - 56.0,
                w: 48.0,
                h: 48.0,
            });
            if let Some(p) = ui.paint() {
                if hover {
                    p.rounded(card.x, card.y, card.w, card.h, 6.0, palette::raised());
                }
                let (tx, ty) = (card.x + PAD, card.y + PAD + cover);
                self.draw_cover(p, &profile.id, tx, card.y + PAD, cover);
                let ink = if profile.id == selected { palette::accent() } else { palette::text() };
                let name = truncate_to_fit(p, Face::Medium, 14.0, &profile.name, cover);
                p.text_line(Face::Medium, 14.0, 20.0, tx, ty + 8.0, ink, &name);
                let sub = if self.backend.profile_kind(&profile.id).is_vanilla() {
                    tr("Vanilla").to_owned()
                } else {
                    count_label(profile.mods, tr("mod"), tr("mods"))
                };
                let sub = truncate_to_fit(p, Face::Regular, 14.0, &format!("{}  ·  {sub}", profile.game), cover);
                p.text_line(Face::Regular, 14.0, 20.0, tx, ty + 28.0, palette::muted(), &sub);
                if let Some(play) = &play {
                    play_circle(p, play);
                }
            }
            hits.push(card);
            hits.extend(play);
        }
        clip_list(ui, hits, first_vertex, first_hit, left, y, page_w, h);
        self.scroll_bar(ui, hits, PAGE, over, Bar { right: left + page_w, top: y, viewport: h, content: total, scroll });
    }
}
