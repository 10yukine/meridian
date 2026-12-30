//! The PC's Home: a new announcement, filters, the last profiles as shortcuts and what there is to
//! discover. A wider page shows more cards; nothing on it is enlarged.
use super::contour_icons::{self as contour, Icon};
use super::desktop::{chips, fade, icon, lerp_color};
use super::desktop_input::{Bar, PAGE};
use super::desktop_menu::Command;
use super::shell::{CORNER, HEADER, HOME_INSET};
use super::widgets::{
    Canvas, HitRect, clip_list, draw_icon_play, draw_north_star_badge, palette, truncate_to_fit, wrap_lines,
};
use super::{ButtonId, MobileLauncher, ProfileContent, motion};
use crate::launcher_backend::{ModSearch, Profile, i18n::{tr, trf}};
use crate::ui_theme::{Face, color};

/// The colour at the top of the page has run out this far down.
const TINT: f32 = 256.0;
/// Around a card's picture: what lights up under the mouse.
const CARD_PAD: f32 = 12.0;
/// The two lines under a card's picture.
const CARD_TEXT: f32 = 48.0;

impl MobileLauncher {
    pub(super) fn draw_desktop_feed(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        (x, y, w, h): (f32, f32, f32, f32),
        profiles: &[Profile],
        status_colors: (u32, u32),
    ) {
        let (left, page_w) = (x - HOME_INSET, w + 2.0 * HOME_INSET);
        let cursor = ui.ro().cursor;
        let selected = self.backend.selected_profile();
        let all = self.feed_filter.is_none();

        // The active profile, then the others as they were last played.
        let mut recent: Vec<_> = profiles.iter().enumerate().collect();
        recent.sort_by_key(|(_, p)| (p.id != selected, self.library.recent_rank(&p.id)));
        recent.truncate(if all { 8 } else { 0 });
        let cols = if page_w >= 780.0 { 4 } else { 2 };
        let (tile_h, gap) = match page_w {
            1700.0.. => (80.0, 12.0),
            1200.0.. => (64.0, 12.0),
            _ => (48.0, 8.0),
        };
        let tile_w = ((w - gap * (cols - 1) as f32) / cols as f32).floor();
        // With the space under them.
        let shortcuts_h = recent.len().div_ceil(cols) as f32 * (tile_h + gap) - gap + if page_w >= 1000.0 { 52.0 } else { 44.0 };
        let hero = (all && !self.library.news_read).then(|| hero_size(w));
        let hero_h = hero.map_or(0.0, |(_, _, h)| h + 32.0);

        let (art, pitch) = if page_w >= 1000.0 { (172.0, 196.0) } else { (154.0, 178.0) };
        let fits = ((w + 2.0 * CARD_PAD) / pitch).floor().max(1.0) as usize;
        let source = self.backend.mod_search();
        let shelves: Vec<_> = [
            (ProfileContent::Packs, tr("Discover packs")),
            (ProfileContent::Shaders, tr("Discover shaders")),
            (ProfileContent::Mods, tr("Discover mods")),
        ]
        .into_iter()
        .filter(|(kind, _)| self.feed_filter.is_none_or(|filter| filter == *kind))
        .map(|(kind, title)| {
            // Name and second line of each project; still loading; failed.
            let (items, busy, failed): (Vec<(&str, &str)>, bool, bool) = match kind {
                ProfileContent::Mods => match &source {
                    ModSearch::Done(mods) => {
                        (mods.iter().map(|m| (m.name.as_str(), m.version.as_str())).collect(), false, false)
                    }
                    ModSearch::Failed(_) => (Vec::new(), false, true),
                    _ => (Vec::new(), true, false),
                },
                _ => self.catalogue_browser(kind).map_or((Vec::new(), true, false), |b| {
                    let hits = b.hits.iter().map(|hit| (hit.title.as_str(), hit.author.as_str())).collect();
                    (hits, b.busy, b.status.is_some())
                }),
            };
            let blank = items.is_empty() && busy;
            // All: one row that runs on under the page's edge. A filter: everything, in whole rows.
            let rows = if blank || all { 1 } else { items.len().div_ceil(fits) };
            let height = if items.is_empty() && !blank { 84.0 } else { 59.0 + rows as f32 * card_h(art) };
            (kind, title, items, blank, failed, height)
        })
        .collect();

        let status_h = self.page_status(&mut Canvas::Hit(ui.ro()), x, y + 12.0, w, y + h, status_colors);
        let top = y + if status_h > 0.0 { status_h + 12.0 } else { 0.0 };
        let viewport = (y + h - top).max(0.0);
        let total = 68.0
            + hero_h
            + if all { shortcuts_h } else { 0.0 }
            + shelves.iter().map(|shelf| shelf.5).sum::<f32>()
            + 24.0;
        let limit = (total - viewport).max(0.0);
        self.feed_limit.set(limit);
        let scroll = self.feed_scroll.get().min(limit);
        let over = (left..left + page_w).contains(&cursor.0) && (top..top + viewport).contains(&cursor.1);

        let mut cy = top - scroll + 68.0 + hero_h;
        let tiles: Vec<_> = recent
            .iter()
            .enumerate()
            .map(|(n, (i, _))| HitRect {
                id: ButtonId::SelectProfile(*i),
                x: x + (n % cols) as f32 * (tile_w + gap),
                y: cy + (n / cols) as f32 * (tile_h + gap),
                w: tile_w,
                h: tile_h,
            })
            .collect();
        let under = tiles.iter().position(|tile| over && tile.contains(cursor));

        // The colour of the photo that leads the page: the shortcut's under the mouse, else the
        // announcement's, else the active profile's. It scrolls away with the page.
        let tint = match under {
            Some(n) => self.cover_tint(&recent[n].1.id),
            None if hero.is_some() => super::artwork::news_tint(),
            None => self.cover_tint(&selected),
        };
        if self.home_tint.get().0 == 0 {
            self.home_tint.set((tint, tint, motion::long_ago()));
        }
        let (was, since) = motion::changed(&self.home_tint, tint);
        let tint = lerp_color(was, tint, self.motion.ease(since, 0.0, 0.3));
        if scroll < TINT && let Some(p) = ui.paint() {
            let at = |down: f32| palette::mix(tint, palette::page(), 0.7 * (1.0 - down / TINT).max(0.0));
            let len = (TINT - scroll).min(h);
            fade(p, left, HEADER, page_w, len, CORNER, at(scroll), at(scroll + len), false);
        }
        self.page_status(ui, x, y + 12.0, w, y + h, status_colors);

        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        if let Some(size) = hero {
            self.desktop_hero(ui, hits, (x, top - scroll + 16.0, w), size);
        }
        chips(ui, hits, x, cy - 48.0, w, &[
            (ButtonId::FeedFilter(None), tr("All"), all),
            (ButtonId::FeedFilter(Some(ProfileContent::Packs)), tr("Packs"), self.feed_filter == Some(ProfileContent::Packs)),
            (ButtonId::FeedFilter(Some(ProfileContent::Shaders)), tr("Shaders"), self.feed_filter == Some(ProfileContent::Shaders)),
            (ButtonId::FeedFilter(Some(ProfileContent::Mods)), tr("Mods"), self.feed_filter == Some(ProfileContent::Mods)),
        ]);
        for (n, (tile, (i, profile))) in tiles.into_iter().zip(&recent).enumerate() {
            let hover = under == Some(n);
            let d = if tile_h < 64.0 { 32.0 } else { 48.0 };
            let (size, line) = if tile_h < 64.0 { (14.0, 18.0) } else { (16.0, 20.0) };
            let tx = tile.x + tile_h + if tile_h < 64.0 { 10.0 } else { 16.0 };
            let room = tile.x + tile.w - 8.0 - tx;
            let trailing = tile.x + tile.w - (tile_h - d) * 0.5 - d;
            // A hover must never rewrap/truncate the title. If Play would occupy
            // the text's room, overlay the cover instead, as in the library row.
            let play_x = if ui.ro().measure(Face::SemiBold, size, &profile.name) <= trailing - 8.0 - tx {
                trailing
            } else {
                tile.x + (tile_h - d) * 0.5
            };
            let play = self.cover_action(*i, &profile.id).filter(|_| hover).map(|id| HitRect {
                id,
                x: play_x,
                y: tile.y + (tile_h - d) * 0.5,
                w: d,
                h: d,
            });
            if let Some(p) = ui.paint() {
                p.rounded(tile.x, tile.y, tile.w, tile.h, 4.0, color::hex(0xffffff, if hover { 51 } else { 26 }));
                self.draw_cover(p, &profile.id, tile.x, tile.y, tile_h);
                let mut lines = wrap_lines(p, Face::SemiBold, size, &profile.name, room);
                if lines.len() > 1 {
                    let rest = lines.split_off(1).join(" ");
                    lines.push(rest);
                }
                let ty = tile.y + (tile_h - line * lines.len() as f32) * 0.5;
                for (n, text) in lines.iter().enumerate() {
                    let text = truncate_to_fit(p, Face::SemiBold, size, text, room);
                    p.text_line(Face::SemiBold, size, line, tx, ty + n as f32 * line, palette::text(), &text);
                }
                if let Some(play) = &play {
                    play_circle(p, play);
                }
            }
            // The last rectangle under the mouse takes the click.
            hits.push(tile);
            hits.extend(play);
        }
        if all {
            cy += shortcuts_h;
        }

        for (kind, title, items, blank, failed, height) in shelves {
            if cy < top + viewport && cy + height > top {
                self.shelf_heading(ui, hits, x, cy, w, title, ButtonId::Discover(kind));
                let ty = cy + 43.0 + CARD_PAD;
                if blank && let Some(p) = ui.paint() {
                    // A loading shelf keeps its place, so the page doesn't jump when it fills.
                    for tx in (0..=fits).map(|n| x + n as f32 * pitch).take_while(|tx| *tx < left + page_w) {
                        p.rounded(tx, ty, art, art, 6.0, palette::raised());
                        p.rounded(tx, ty + art + 13.0, art * 0.7, 10.0, 5.0, palette::raised());
                        p.rounded(tx, ty + art + 34.0, art * 0.4, 8.0, 4.0, palette::raised());
                    }
                } else if items.is_empty() && let Some(p) = ui.paint() {
                    let no_mods = (kind == ProfileContent::Mods && !failed)
                        .then(|| self.backend.search_game_without_mods())
                        .flatten()
                        .map(|game| trf("No mods for {game} yet.", &[("game", &game)]));
                    let text = no_mods.as_deref().unwrap_or(if failed {
                        tr("Could not load featured projects.")
                    } else {
                        tr("No featured projects available.")
                    });
                    let text = truncate_to_fit(p, Face::Regular, 14.0, text, w);
                    p.text_line(Face::Regular, 14.0, 28.0, x, cy + 40.0, palette::muted(), &text);
                }
                let shown = if all { fits + 1 } else { items.len() };
                let more = all && items.len() > fits;
                for (n, (name, meta)) in items.iter().take(shown).enumerate() {
                    let (col, row) = if all { (n, 0) } else { (n % fits, n / fits) };
                    let (tx, ty) = (x + col as f32 * pitch, ty + row as f32 * card_h(art));
                    if tx >= left + page_w || ty >= top + viewport || ty + art + CARD_TEXT <= top {
                        continue;
                    }
                    let id = self.home_discovery_target(kind, n);
                    let card = HitRect { id, x: tx - CARD_PAD, y: ty - CARD_PAD, w: art + 2.0 * CARD_PAD, h: card_h(art) };
                    if let Some(p) = ui.paint() {
                        if over && card.contains(cursor) {
                            p.rounded(card.x, card.y, card.w, card.h, 6.0, palette::raised());
                        }
                        let icon = self.catalogue_result_art(ButtonId::FindProject(kind, n), &source);
                        super::pack_catalog::draw_catalogue_tile(p, (tx, ty, art), name, icon, false, 6.0, 6.0);
                        let name = truncate_to_fit(p, Face::Medium, 14.0, name, art);
                        p.text_line(Face::Medium, 14.0, 20.0, tx, ty + art + 8.0, palette::text(), &name);
                        let meta = truncate_to_fit(p, Face::Regular, 14.0, meta, art);
                        p.text_line(Face::Regular, 14.0, 20.0, tx, ty + art + 28.0, palette::muted(), &meta);
                    }
                    hits.push(card);
                }
                if more && let Some(p) = ui.paint() {
                    let page = palette::page();
                    fade(p, left + page_w - 72.0, cy + 43.0, 72.0, card_h(art), 0.0, color::with_alpha(page, 0.0), page, true);
                }
            }
            cy += height;
        }
        let (prev, since) = motion::changed(&self.feed_motion, (self.desktop_feed, self.feed_filter));
        if let Some(mark) = first_vertex && prev != (self.desktop_feed, self.feed_filter) {
            let k = self.motion.ease(since, 0.0, 0.18);
            motion::shape(ui, mark, 0.4 + 0.6 * k, 0.0, 5.0 * (1.0 - k), 1.0, x, top);
        }
        clip_list(ui, hits, first_vertex, first_hit, left, top, page_w, viewport);
        self.scroll_bar(ui, hits, PAGE, over, Bar { right: left + page_w, top, viewport, content: total, scroll });
    }

    /// A shelf's title and, at the right, the way to all of it.
    #[allow(clippy::too_many_arguments)]
    fn shelf_heading(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32, w: f32, title: &str, id: ButtonId) {
        let link = tr("Show all");
        let link_w = ui.ro().measure(Face::SemiBold, 14.0, link);
        let more = HitRect { id, x: x + w - link_w - 17.0, y, w: link_w + 16.0, h: 40.0 };
        if let Some(p) = ui.paint() {
            let title = truncate_to_fit(p, Face::SemiBold, 24.0, title, w - link_w - 24.0);
            p.text_line(Face::SemiBold, 24.0, 40.0, x, y, palette::text(), &title);
            let ink = if more.contains(p.cursor) { palette::text() } else { palette::muted() };
            p.text_line(Face::SemiBold, 14.0, 40.0, x + w - link_w - 9.0, y, ink, link);
        }
        hits.push(more);
    }

    /// The announcement on top of Home, until it has been read or closed: the picture beside the
    /// text, or above it where there is no room.
    fn desktop_hero(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w): (f32, f32, f32), (photo, photo_h, h): (f32, f32, f32),
    ) {
        let card = HitRect { id: ButtonId::ReleaseNotes, x, y, w, h };
        let close = HitRect { id: ButtonId::Desktop(Command::CloseNews), x: x + w - 44.0, y: y + 4.0, w: 40.0, h: 40.0 };
        if let Some(p) = ui.paint() {
            let closing = close.contains(p.cursor);
            let hover = card.contains(p.cursor) && !closing;
            let (beside, wide) = (h == photo_h, w >= WIDE);
            let (pad, size) = if !wide { (12.0, 20.0) } else if photo > 500.0 { (24.0, 32.0) } else { (16.0, 24.0) };
            p.rounded(x, y, w, h, CORNER, color::hex(0x000000, 110));
            let tx = if beside {
                p.launcher_photo_left(x, y, photo, photo_h, CORNER);
                x + photo + pad
            } else {
                p.launcher_photo_rounded(x + 12.0, y + 40.0, photo, photo_h, 6.0);
                x + 12.0
            };
            let room = x + w - 12.0 - tx;
            // Who it is from.
            let what = tr("Announcements");
            if wide {
                let top = y + pad - 4.0;
                p.rounded(tx, top, 48.0, 48.0, 4.0, palette::page());
                draw_north_star_badge(p, tx + 6.0, top + 6.0, 36.0);
                p.text_line(Face::Medium, 16.0, 24.0, tx + 60.0, top + 1.0, palette::text(), "Meridian");
                let what = truncate_to_fit(p, Face::Regular, 14.0, what, close.x - tx - 60.0);
                p.text_line(Face::Regular, 14.0, 20.0, tx + 60.0, top + 26.0, palette::muted(), &what);
            } else {
                draw_north_star_badge(p, tx, y + 10.0, 20.0);
                p.text_line(Face::SemiBold, 14.0, 40.0, tx + 28.0, y, palette::text(), "Meridian");
                let at = tx + 34.0 + p.measure(Face::SemiBold, 14.0, "Meridian");
                if at + p.measure(Face::Regular, 14.0, what) <= close.x {
                    p.text_line(Face::Regular, 14.0, 40.0, at, y, palette::muted(), what);
                }
            }
            // What it says, the version and the news in a line each if they don't fit in one.
            let line = size * 1.25;
            let name = format!("Meridian {}", crate::launcher_backend::VERSION);
            let title = format!("{name} {}", tr("is out now"));
            let one = p.measure(Face::SemiBold, size, &title) <= room;
            let lines = if one { vec![title.as_str()] } else { vec![name.as_str(), tr("is out now")] };
            let mid = if !beside { y + 66.0 + photo_h } else { y + h * if wide { 0.53 } else { 0.475 } };
            for (n, text) in lines.iter().enumerate() {
                let text = truncate_to_fit(p, Face::SemiBold, size, text, room);
                let at = mid + (n as f32 - lines.len() as f32 * 0.5) * line;
                p.text_line(Face::SemiBold, size, line, tx, at, palette::text(), &text);
            }
            let action = truncate_to_fit(p, Face::SemiBold, 14.0, tr("What’s new"), room - 32.0);
            let pill = p.measure(Face::SemiBold, 14.0, &action) + 32.0;
            let by = y + h - pad - 32.0;
            p.rounded(tx, by, pill, 32.0, 16.0, if hover { palette::accent_star() } else { palette::accent() });
            p.text_line(Face::SemiBold, 14.0, 32.0, tx + 16.0, by, palette::bg_outer(), &action);
            let ink = if closing { palette::text() } else { palette::value() };
            icon(p, ButtonId::Desktop(Command::Dismiss), close.x + 20.0, close.y + 20.0, 16.0, ink);
        }
        hits.push(card);
        hits.push(close);
    }

    /// The announcement in the right panel: the picture over the text.
    pub(super) fn desktop_news(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32, w: f32, h: f32) {
        let card = HitRect { id: ButtonId::ReleaseNotes, x, y, w, h };
        if let Some(p) = ui.paint() {
            let hover = card.contains(p.cursor);
            let title = format!("Meridian {} {}", crate::launcher_backend::VERSION, tr("is out now"));
            p.rounded(x, y, w, h, CORNER, if hover { palette::pill() } else { palette::raised() });
            let photo = h - 72.0;
            if photo >= 32.0 {
                p.launcher_photo_rounded(x, y, w, photo, CORNER);
            }
            let ty = y + photo.max(0.0) + 12.0;
            // A language with longer words has them a little smaller.
            let size = p.fit(Face::SemiBold, 16.0, &title, w - 32.0).max(13.0);
            let title = truncate_to_fit(p, Face::SemiBold, size, &title, w - 32.0);
            p.text_line(Face::SemiBold, size, 22.0, x + 16.0, ty, palette::text(), &title);
            let action = truncate_to_fit(p, Face::Medium, 14.0, tr("What’s new"), w - 32.0);
            let ink = if hover { palette::accent_star() } else { palette::muted() };
            p.text_line(Face::Medium, 14.0, 20.0, x + 16.0, ty + 24.0, ink, &action);
        }
        hits.push(card);
    }
}

/// From this width on Home's announcement has its large text.
const WIDE: f32 = 700.0;

/// Its picture and its whole height on a page with room for `w`.
fn hero_size(w: f32) -> (f32, f32, f32) {
    let photo = match w {
        920.0.. => 582.0,
        WIDE.. => 475.0,
        456.0.. => 306.0,
        _ => w - 24.0,
    };
    let photo_h = (photo / 1.914).round();
    (photo, photo_h, if w >= 456.0 { photo_h } else { photo_h + 136.0 })
}

/// A card with the space around it.
fn card_h(art: f32) -> f32 {
    art + CARD_TEXT + 2.0 * CARD_PAD
}

/// The round Play over a cover or a shortcut, or Stop over the one that runs.
pub(super) fn play_circle(p: &mut crate::ui_theme::Ui, hit: &HitRect) {
    let d = hit.w + if hit.contains(p.cursor) { 2.0 } else { 0.0 };
    let (cx, cy) = (hit.x + hit.w * 0.5, hit.y + hit.h * 0.5);
    p.shadow(hit.x, hit.y + 8.0, hit.w, hit.h, hit.w * 0.5, 8.0, 77);
    p.rounded(cx - d * 0.5, cy - d * 0.5, d, d, d * 0.5, palette::accent());
    let size = if hit.w >= 48.0 { 24.0 } else { 16.0 };
    if hit.id == ButtonId::StopGame {
        contour::draw(p, Icon::Stop, cx, cy, size, palette::bg_outer());
    } else {
        draw_icon_play(p, cx, cy, size, palette::bg_outer());
    }
}
