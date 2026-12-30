//! The PC's search: the field in the top bar, what drops down under it, the results and the tiles.
use super::desktop::{field_text, icon};
use super::desktop_input::{Bar, PAGE};
use super::desktop_menu::{Command, DIALOG, popover};
use super::shell::{HEADER, INSET};
use super::widgets::{Canvas, HitRect, clip_list, draw_icon_search, palette, truncate_to_fit, wrap_lines};
use super::{ButtonId, MobileLauncher, Page, ProfileContent, Route, artwork, fine, pack_catalog};
use crate::launcher_backend::{ModSearch, Profile, i18n::{tr, trf}};
use crate::ui_theme::{Face, color, hashed};

const ROW: f32 = 64.0;
/// A tile's size, and the space between two.
const TILE: (f32, f32) = (270.0, 152.0);
const APART: f32 = 24.0;

impl MobileLauncher {
    /// The list under the field is there while the field has the caret.
    pub(super) fn search_drops(&self) -> bool {
        self.desktop && self.route == Route::Mods && self.browsing && self.mod_search_focused
    }

    pub(super) fn browse_input(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32, w: f32) {
        self.library.search_at.set((x, w));
        let query = self.mod_search_query.as_str();
        let field = HitRect { id: ButtonId::FocusModSearch, x, y, w, h: 48.0 };
        let submit = HitRect { id: ButtonId::SubmitModSearch, x, y, w: 48.0, h: 48.0 };
        let clear = HitRect { id: ButtonId::ClearPhoneSearch, x: x + w - 44.0, y: y + 8.0, w: 32.0, h: 32.0 };
        if let Some(p) = ui.paint() {
            p.rounded(x, y, w, 48.0, 24.0, palette::pill());
            if self.mod_search_focused {
                for inset in [0.0, 1.0] {
                    p.border(x + inset, y + inset, w - 2.0 * inset, 48.0 - 2.0 * inset, 24.0 - inset, palette::text());
                }
            }
            draw_icon_search(p, x + 24.0, y + 23.0, 24.0, palette::value(), false);
            let empty = query.is_empty();
            let (text, ink) = if empty { (tr("What do you want to play?"), palette::value()) } else { (query, palette::text()) };
            field_text(p, x + 49.0, y, w - 100.0, 48.0, 16.0, text, ink, self.mod_search_focused.then_some(!empty));
            if !empty {
                draw_icon_search(p, clear.x + 16.0, y + 24.0, 16.0, if clear.contains(p.cursor) { palette::text() } else { palette::value() }, true);
            }
        }
        hits.push(field);
        if !query.trim().is_empty() {
            hits.push(submit);
        }
        if !query.is_empty() {
            hits.push(clear);
        }
    }

    /// Recent profiles, or what fits the words typed so far, over the page.
    pub(super) fn draw_search_drop(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, profiles: &[Profile]) {
        let (x, w) = self.library.search_at.get();
        let (x, w) = if w < 320.0 { ((x + w - 320.0).max(8.0), 320.0) } else { (x, w) };
        let top = HEADER - 4.0;
        let fits = (((ui.ro().h - top - 24.0 - 50.0) / ROW).floor().max(1.0) as usize).min(6);
        let source = self.backend.mod_search();
        let query = self.mod_search_query.trim().to_lowercase();
        let mut rows = if query.is_empty() {
            let mut recent: Vec<usize> = (0..profiles.len()).collect();
            recent.sort_by_key(|&i| self.library.recent_rank(&profiles[i].id));
            recent.iter().map(|&i| (profiles[i].name.as_str(), tr("Profile"), ButtonId::SelectProfile(i))).collect()
        } else {
            self.browse_results(profiles, &source, &query)
        };
        let all = trf("Search the catalog for “{query}”", &[("query", self.mod_search_query.trim())]);
        rows.truncate(if query.is_empty() { fits } else { fits - 1 });
        if !query.is_empty() {
            rows.push((all.as_str(), tr("Mods, packs and shaders"), ButtonId::SubmitModSearch));
        }
        if rows.is_empty() {
            return;
        }
        let head = if query.is_empty() { 42.0 } else { 8.0 };
        let h = head + ROW * rows.len() as f32 + 8.0;
        // Nothing under it takes the mouse.
        for hit in hits.iter_mut() {
            let covered = hit.x >= x && hit.x + hit.w <= x + w && hit.y >= top && hit.y + hit.h <= top + h;
            if covered { hit.w = 0.0; }
        }
        hits.push(HitRect { id: ButtonId::Desktop(Command::DropDown), x, y: top, w, h });
        if let Some(p) = ui.paint() {
            popover(p, x, top, w, h, color::hex(DIALOG, 255));
            if query.is_empty() {
                p.text_line(Face::SemiBold, 16.0, 24.0, x + 17.0, top + 15.0, palette::text(), tr("Recents"));
            }
        }
        for (n, row) in rows.into_iter().enumerate() {
            self.search_row(ui, hits, (x + 8.0, top + head + ROW * n as f32, w - 16.0), row, profiles, &source, true);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn search_row(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w): (f32, f32, f32),
        (title, kind, id): (&str, &str, ButtonId), profiles: &[Profile], source: &ModSearch, over_page: bool,
    ) {
        let row = HitRect { id, x, y, w, h: ROW };
        if let Some(p) = ui.paint() {
            if row.contains(p.cursor) {
                p.rounded(x, y, w, ROW, 4.0, if over_page { color::hex(0x3e3e3e, 255) } else { palette::raised() });
            }
            let mut kind = kind.to_owned();
            match id {
                ButtonId::SelectProfile(i) => {
                    self.draw_cover(p, &profiles[i].id, x + 8.0, y + 8.0, 48.0);
                    kind = format!("{kind} · {}", profiles[i].game);
                }
                ButtonId::FindProject(..) => pack_catalog::draw_catalogue_tile(
                    p, (x + 8.0, y + 8.0, 48.0), title, self.catalogue_result_art(id, source), false, 4.0, 7.0,
                ),
                _ => {
                    p.rounded(x + 8.0, y + 8.0, 48.0, 48.0, 4.0, color::hex(0x3e3e3e, 255));
                    if id == ButtonId::SubmitModSearch {
                        draw_icon_search(p, x + 32.0, y + 32.0, 24.0, palette::text(), false);
                    } else {
                        icon(p, id, x + 32.0, y + 32.0, 24.0, palette::text());
                    }
                }
            }
            let title = truncate_to_fit(p, Face::Medium, 16.0, title, w - 80.0);
            p.text_line(Face::Medium, 16.0, 22.0, x + 68.0, y + 10.0, palette::text(), &title);
            let kind = truncate_to_fit(p, Face::Regular, 14.0, &kind, w - 80.0);
            p.text_line(Face::Regular, 14.0, 20.0, x + 68.0, y + 33.0, palette::value(), &kind);
        }
        hits.push(row);
    }

    pub(super) fn draw_desktop_browse(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, a: &Page<'_>) {
        self.mod_lists.set(None);
        let (left, page_w) = (a.x - INSET, a.w + 2.0 * INSET);
        let w = a.w.min(4.0 * TILE.0 + 3.0 * APART);
        let x = a.x + ((a.w - w) * 0.5).round();
        let query = self.mod_search_query.trim().to_lowercase();
        let source = self.backend.mod_search();
        // While typing, what fits is under the field and the page stays as it was.
        let results = if query.is_empty() || self.search_drops() { None } else { Some(self.browse_results(a.profiles, &source, &query)) };
        let cols = ((w + APART) / (TILE.0 * 0.8 + APART)).floor().clamp(2.0, 4.0) as usize;
        let tile_w = ((w + APART) / cols as f32).floor() - APART;
        let tile_h = (tile_w * TILE.1 / TILE.0).round();
        let tiles = [
            (tr("Resource packs"), ButtonId::Discover(ProfileContent::Packs), 0x7a2968),
            (tr("Shaders"), ButtonId::Discover(ProfileContent::Shaders), 0xb54925),
            (tr("Mods"), ButtonId::Discover(ProfileContent::Mods), 0x176b45),
            (tr("New profile"), ButtonId::Desktop(Command::NewProfile), 0x244b8f),
            (tr("Skins & Capes"), ButtonId::OpenSkins, 0x8c284a),
            (tr("Import files"), ButtonId::OpenInstalledImport, 0x47387a),
        ];
        let head = if a.h >= 640.0 { 115.0 } else { 76.0 };
        let content = head + 24.0 + match &results {
            Some(results) => ROW * results.len().max(1) as f32,
            None => tiles.len().div_ceil(cols) as f32 * (tile_h + APART),
        };
        let limit = (content - a.h).max(0.0);
        self.feed_limit.set(limit);
        let scroll = self.feed_scroll.get().min(limit);
        let over = {
            let (px, py) = ui.ro().cursor;
            (left..left + page_w).contains(&px) && (a.y..a.y + a.h).contains(&py)
        };
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        let top = a.y - scroll;
        if let Some(p) = ui.paint() {
            let title = if results.is_some() { trf("Results for “{query}”", &[("query", self.mod_search_query.trim())]) } else { tr("Browse all").to_owned() };
            let title = truncate_to_fit(p, Face::SemiBold, 24.0, &title, w);
            p.text_line(Face::SemiBold, 24.0, 32.0, x, top + head - 52.0, palette::text(), &title);
            if results.as_ref().is_some_and(Vec::is_empty) {
                let note = truncate_to_fit(p, Face::Regular, 14.0, tr("No local matches. Submit to search the catalog."), w);
                p.text_line(Face::Regular, 14.0, 24.0, x, top + head, palette::muted(), &note);
            }
        }
        if let Some(results) = results {
            for (n, row) in results.into_iter().enumerate() {
                let y = top + head + ROW * n as f32;
                if y + ROW > a.y && y < a.y + a.h {
                    self.search_row(ui, hits, (x - 8.0, y, w + 16.0), row, a.profiles, &source, false);
                }
            }
        } else {
            for (i, (label, id, tint)) in tiles.into_iter().enumerate() {
                let at = HitRect {
                    id,
                    x: x + (i % cols) as f32 * (tile_w + APART),
                    y: top + head + (i / cols) as f32 * (tile_h + APART),
                    w: tile_w,
                    h: tile_h,
                };
                if let Some(p) = ui.paint() {
                    p.rounded(at.x, at.y, at.w, at.h, 8.0, color::hex(tint, 255));
                    if at.contains(p.cursor) {
                        p.rounded(at.x, at.y, at.w, at.h, 8.0, color::hex(0xffffff, 20));
                    }
                    let art = at.w * 0.45;
                    let (within, mid) = ([at.x, at.y, at.w, at.h, 8.0], [at.w - art * 0.328, at.h - art * 0.442]);
                    let head = a.account.as_ref().filter(|_| id == ButtonId::OpenSkins)
                        .and_then(|account| self.backend.player_head(account));
                    if let Some(head) = head {
                        fine::tilted(p, hashed(head), within, mid, art, 25.0_f32.to_radians(), usize::MAX, |n| fine::face(&head, n));
                    } else {
                        let cover = artwork::cover([1, 3, 0, 2, 4, 5][i]);
                        let most = cover.width as usize;
                        fine::tilted(p, hashed(&cover.key), within, mid, art, 25.0_f32.to_radians(), most, |n| cover.pixels_at(n as u32).into_owned());
                    }
                    // A name too long for the space beside the picture goes on in a second line.
                    let (size, line) = if tile_w < 220.0 { (16.0, 20.0) } else { (24.0, 29.0) };
                    for (n, part) in wrap_lines(p, Face::SemiBold, size, label, at.w * 0.62).iter().enumerate() {
                        let part = truncate_to_fit(p, Face::SemiBold, size, part, at.w - 32.0);
                        p.text_line(Face::SemiBold, size, line, at.x + 16.0, at.y + 15.0 + line * n as f32, palette::text(), &part);
                    }
                }
                hits.push(at);
            }
        }
        clip_list(ui, hits, first_vertex, first_hit, left, a.y, page_w, a.h);
        self.scroll_bar(ui, hits, PAGE, over, Bar { right: left + page_w, top: a.y, viewport: a.h, content, scroll });
    }
}
