//! The PC's profile page: the header, Play and what is installed, scrolling as one page. Once the
//! header is gone, a bar with Play and the name stays at the top.
use super::desktop_menu::Command;
use super::contour_icons::{self as contour, Icon};
use super::desktop::{bar_name, chips, choose_cover, fade, field_text, hero_gradient, icon, tool, whole_parts};
use super::desktop_input::{Bar, PAGE};
use super::shell::{CORNER, INSET};
use super::widgets::{
    Canvas, HitRect, Tone, clip_list, count_label, draw_button, format_size, palette, truncate_to_fit,
};
use super::{ButtonId, InstalledOrder, MobileLauncher, ProfileContent};
use crate::launcher_backend::{
    Profile, ProfileMod, Setup, VANILLA,
    i18n::{tr, trf},
};
use crate::ui_theme::{self, Face, color};

const ROW: f32 = 56.0;
/// The bar at the top once the header has scrolled away.
const BAR: f32 = 64.0;
pub(super) const SWITCH: (f32, f32) = (42.0, 24.0);

impl MobileLauncher {
    pub(super) fn draw_profile_page(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        (x, y, w, h): (f32, f32, f32, f32),
        setup: &Setup,
        profiles: &[Profile],
        status_colors: (u32, u32),
    ) {
        use ProfileContent::{Imported, Mods, Packs, Shaders};
        let selected = self.backend.selected_profile();
        let profile = profiles.iter().find(|p| p.id == selected).or_else(|| profiles.first());
        let id = profile.map_or(VANILLA, |p| p.id.as_str());
        let name = profile.map_or(tr("Vanilla"), |p| p.name.as_str());
        let (left, page_w) = (x - INSET, w + 2.0 * INSET);
        let cursor = ui.ro().cursor;
        let over = (left..left + page_w).contains(&cursor.0) && (y..y + h).contains(&cursor.1);

        // What is installed, of the chosen kind.
        let kind = self.profile_content;
        let query = self.installed_search.as_deref().unwrap_or("").trim().to_lowercase();
        let vanilla = self.backend.profile_kind(id).is_vanilla();
        let mods = if vanilla { Vec::new() } else { self.backend.mods(id) };
        let packs = matches!(kind, Packs | Shaders);
        let entries = self.shown_mods(&mods, kind, &query);
        let files = if packs { self.shown_packs(id, kind, &query, true) } else { Vec::new() };
        let n = if packs { files.len() } else { entries.len() };

        let (hero, art, title_px) = header_sizes(page_w, h);
        let action_row = if hero > 300.0 { 104.0 } else { 88.0 };
        let wrap_search = self.installed_search.is_some() && page_w < 620.0;
        let actions = action_row + if wrap_search { 40.0 } else { 0.0 };
        let status_h = self.page_status(&mut Canvas::Hit(ui.ro()), x, y, w, y + h, status_colors);
        let list = hero + actions + status_h + 48.0 + if n > 0 { 45.0 } else { 0.0 };
        let total = list + if n > 0 { n as f32 * ROW + 24.0 } else { 128.0 };
        let limit = (total - h).max(0.0);
        self.feed_limit.set(limit);
        let scroll = self.feed_scroll.get().min(limit);
        let top = y - scroll;
        self.mod_lists.set(None);
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());

        // The header.
        let tint = self.cover_tint(id);
        let cover = HitRect { id: ButtonId::EditIcon, x, y: top + hero - 24.0 - art, w: art, h: art };
        let mut seam = palette::page();
        if let Some(p) = ui.paint() {
            seam = hero_gradient(p, left, top, page_w, hero, tint, CORNER, palette::page(), scroll.min(hero - CORNER));
            fade(p, left, top + hero, page_w, 227.0, 0.0, seam, palette::page(), false);
            p.shadow(x, cover.y + 4.0, art, art, 16.0, 48.0, 128);
            self.draw_cover(p, id, x, cover.y, art);
            if over && cover.contains(cursor) {
                choose_cover(p, x, cover.y, art);
            }
            let tx = x + art + if hero > 200.0 { 24.0 } else { 16.0 };
            let room = x + w - tx;
            let meta_y = header_text(p, (tx, room), top + hero, title_px, tr("Minecraft profile"), name);
            p.profile_cover(super::artwork::cover(5), tx, meta_y + 3.0, 18.0, false);
            let sub = self.status_note.clone().unwrap_or_else(|| profile.map_or_else(String::new, |p| {
                format!("Minecraft {}  ·  {}  ·  {}", p.game, count_label(p.worlds, tr("world"), tr("worlds")), format_size(p.size))
            }));
            let sub = whole_parts(p, Face::Medium, 14.0, sub, room - 26.0);
            let sub = truncate_to_fit(p, Face::Medium, 14.0, &sub, room - 26.0);
            p.text_line(Face::Medium, 14.0, 24.0, tx + 26.0, meta_y, palette::text(), &sub);
        }
        hits.push(cover);

        // Play, what can be added, the profile's menu; at the right the search and the order.
        let mid = top + hero + action_row * 0.5;
        let account = self.backend.account();
        let ready = self.launch_control(setup, profile).is_some();
        let runs = self.runs(id);
        let play = if ready || runs { (56.0, 56.0) } else { ((w - 304.0).clamp(118.0, 174.0), 48.0) };
        if runs {
            self.stop_button(ui, hits, (x, mid - 28.0, 56.0, 56.0));
        } else {
            self.draw_play_action(ui, hits, x, mid - play.1 * 0.5, play.0, play.1, &account, setup, profiles, false);
        }
        let wide = page_w >= 540.0;
        // Imported is a local-files view, not a catalogue: keep the plus useful there too.
        let catalogue = if kind == Imported { if vanilla { Packs } else { Mods } } else { kind };
        let gap = if wide { 12.0 } else { 4.0 };
        let mut at = x + play.0 + if wide { 16.0 } else { 8.0 };
        let mut hint = None;
        for (id, glyph, label) in [
            (ButtonId::Discover(catalogue), Icon::AddRing, tr("Add content")),
            (ButtonId::OpenInstalledImport, Icon::DownloadRing, tr("Import files")),
        ] {
            let hit = HitRect { id, x: at, y: mid - 20.0, w: 40.0, h: 40.0 };
            if let Some(p) = ui.paint() {
                let hover = hit.contains(cursor);
                let ink = if hover { palette::text() } else { palette::value() };
                if !contour::draw(p, glyph, at + 20.0, mid, 25.0, ink) {
                    let paths: &[&str] = if id == ButtonId::OpenInstalledImport {
                        &["M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0 -20", "M12 7v10 M8.5 13.5l3.5 3.5 3.5-3.5"]
                    } else {
                        &["M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0 -20", "M12 7v10 M7 12h10"]
                    };
                    super::widgets::tabler(p, at + 20.0, mid, 25.0, paths, ink);
                }
                if hover { hint = Some((label.to_owned(), at + 20.0, mid)); }
            }
            hits.push(hit);
            at += hit.w + gap;
        }
        let more = at;
        tool(ui, hits, ButtonId::Desktop(Command::ProfileOptions), more, mid - 20.0, 40.0);
        if let (Some(p), Some(hint)) = (ui.paint(), hint.as_ref()) { bar_name(p, hint); }
        self.desk_pill.set(Some((more, mid - 20.0, 40.0, 40.0)));

        let order = match self.installed_order {
            InstalledOrder::Profile => tr("Profile order"),
            InstalledOrder::Name => tr("Name"),
            InstalledOrder::Enabled => tr("Enabled first"),
            InstalledOrder::Size => tr("Size"),
        };
        let order_w = if wide { ui.ro().measure(Face::Regular, 14.0, order) + 26.0 } else { 32.0 };
        let sort = HitRect { id: ButtonId::SortContents, x: x + w - order_w, y: mid - 20.0, w: order_w, h: 40.0 };
        if let Some(p) = ui.paint() {
            let ink = if sort.contains(cursor) { palette::text() } else { palette::muted() };
            if wide {
                p.text_line(Face::Regular, 14.0, 40.0, sort.x, sort.y, ink, order);
            }
            icon(p, sort.id, x + w - 8.0, mid, 16.0, ink);
        }
        hits.push(sort);
        if let Some(input) = self.installed_search.as_deref() {
            let field_w = if wrap_search { w } else { (sort.x - more - 64.0).min(212.0) };
            let field = HitRect { id: ButtonId::FocusInstalledSearch,
                x: if wrap_search { x } else { sort.x - 16.0 - field_w },
                y: if wrap_search { top + hero + action_row } else { mid - 16.0 }, w: field_w, h: 32.0 };
            if let Some(p) = ui.paint() {
                p.rounded(field.x, field.y, field.w, 32.0, 4.0, color::hex(0xffffff, 26));
                icon(p, ButtonId::SearchInstalled, field.x + 16.0, mid, 16.0, palette::muted());
                let (text, ink) = if input.is_empty() { (tr("Search installed content"), palette::muted()) } else { (input, palette::text()) };
                let focus = self.installed_search_focused.then_some(!input.is_empty());
                field_text(p, field.x + 32.0, field.y, field.w - 40.0, 32.0, 14.0, text, ink, focus);
            }
            let close = HitRect { id: ButtonId::SearchInstalled, w: 32.0, ..field };
            hits.push(field);
            hits.push(close);
        } else {
            tool(ui, hits, ButtonId::SearchInstalled, sort.x - 48.0, mid - 20.0, 40.0);
        }

        // The kinds, then the list.
        let mut cy = top + hero + actions;
        cy += self.page_status(ui, x, cy, w, cy + 400.0, status_colors);
        let imported = mods.iter().filter(|m| m.local && !m.builtin).count();
        let labels = [
            (Packs, tr("Packs"), self.pack_count(id, Packs)),
            (Shaders, tr("Shaders"), self.pack_count(id, Shaders)),
            (Mods, tr("Mods"), Some(mods.len())),
            (Imported, tr("Imported"), Some(imported)),
        ]
        .map(|(k, label, count)| (k, count.map_or_else(|| label.to_owned(), |n| format!("{label}  {n}"))));
        chips(ui, hits, x, cy, w, &labels.each_ref().map(|(k, label)| (ButtonId::SelectProfileContent(*k), label.as_str(), *k == kind)));
        cy += 48.0;
        if n == 0 {
            self.empty_profile(ui, hits, x, cy, w, id, vanilla, !query.is_empty());
        } else {
            let version = (wide && !packs).then_some(x + w - 256.0);
            let switch = x + w - 104.0;
            if let Some(p) = ui.paint() {
                let ink = palette::muted();
                p.text_line(Face::Regular, 14.0, 36.0, x + 20.0, cy, ink, "#");
                p.text_line(Face::Regular, 14.0, 36.0, x + 48.0, cy, ink, tr("Name"));
                if let Some(at) = version {
                    p.text_line(Face::Regular, 14.0, 36.0, at, cy, ink, tr("Version"));
                }
                if !packs {
                    let tw = p.measure(Face::Regular, 14.0, tr("Enabled"));
                    p.text_line(Face::Regular, 14.0, 36.0, switch + (SWITCH.0 - tw) * 0.5, cy, ink, tr("Enabled"));
                }
                p.rounded(x, cy + 36.0, w, 1.0, 0.0, palette::border());
            }
            cy += 45.0;
            for k in 0..n {
                let row = (x, cy + k as f32 * ROW, w, ROW);
                if row.1 + ROW <= y || row.1 >= y + h {
                    continue;
                }
                let hover = over && self.library.menu.is_none()
                    && (x..x + w).contains(&cursor.0) && (row.1..row.1 + ROW).contains(&cursor.1);
                if let Some(p) = ui.paint() {
                    if hover {
                        p.rounded(x, row.1, w, ROW, 4.0, color::hex(0xffffff, 26));
                    }
                    let place = (k + 1).to_string();
                    let tw = p.measure(Face::Regular, 14.0, &place);
                    p.text_line(Face::Regular, 14.0, ROW, x + 24.0 - tw * 0.5, row.1, palette::muted(), &place);
                }
                if packs {
                    self.pack_row(ui, hits, row, hover, id, kind, files[k]);
                } else {
                    let (i, pm) = entries[k];
                    self.mod_row(ui, hits, row, hover, id, i, pm, version, switch);
                }
            }
        }
        clip_list(ui, hits, first_vertex, first_hit, left, y, page_w, h);

        // The bar. Once it is solid, nothing under it shows at its rounded corners.
        let shown = ((scroll - hero + BAR) / 32.0).clamp(0.0, 1.0);
        if shown > 0.0 {
            clip_list(ui, hits, first_vertex.filter(|_| shown == 1.0), first_hit, left, y + BAR, page_w, h - BAR);
            let ready = scroll > hero + actions * 0.5;
            if let Some(p) = ui.paint() {
                let fill = color::with_alpha(seam, shown);
                p.rounded(left, y, page_w, BAR, CORNER, fill);
                if shown == 1.0 {
                    p.rounded(left, y + BAR - CORNER, page_w, CORNER, 0.0, fill);
                }
                if ready {
                    let tx = x + if play.0 == 56.0 { 48.0 } else { play.0 } + 16.0;
                    let title = truncate_to_fit(p, Face::SemiBold, 24.0, name, x + w - tx);
                    p.text_line(Face::SemiBold, 24.0, BAR, tx, y, palette::text(), &title);
                }
            }
            if ready {
                let d = if play.0 == 56.0 { 48.0 } else { play.0 };
                if runs {
                    self.stop_button(ui, hits, (x, y + 8.0, d, 48.0));
                } else {
                    self.draw_play_action(ui, hits, x, y + 8.0, d, 48.0, &account, setup, profiles, false);
                }
            }
        }
        self.scroll_bar(ui, hits, PAGE, over, Bar { right: left + page_w, top: y, viewport: h, content: total, scroll });
        if self.installed_sort_open {
            self.sort_menu(ui, hits, (x + w - 198.0, mid + 22.0));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mod_row(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w, h): (f32, f32, f32, f32), hover: bool,
        owner: &str, i: usize, pm: &ProfileMod, version: Option<f32>, switch: f32,
    ) {
        let details = HitRect { id: ButtonId::OpenProfileModDetails(i), x, y, w: switch - 8.0 - x, h };
        let toggle = HitRect { id: ButtonId::ToggleProfileMod(i), x: switch - 6.0, y: y + 8.0, w: SWITCH.0 + 12.0, h: h - 16.0 };
        let more = HitRect { id: self.mod_menu_button(owner, pm), x: x + w - 44.0, y: y + 8.0, w: 40.0, h: 40.0 };
        if let Some(p) = ui.paint() {
            super::pack_catalog::draw_catalogue_tile(p, (x + 48.0, y + 8.0, 40.0), &pm.info.name, self.profile_mod_art(pm), false, 4.0, 4.0);
            let tag = if pm.builtin {
                tr("Built in").to_owned()
            } else if pm.local {
                tr("Local").to_owned()
            } else {
                format_size(pm.info.size)
            };
            let room = version.unwrap_or(switch) - 16.0 - (x + 100.0);
            let ink = if pm.enabled { palette::text() } else { palette::muted() };
            two_lines(p, x + 100.0, y, room, ink, &pm.info.name, &tag);
            if let Some(at) = version {
                let text = truncate_to_fit(p, Face::Regular, 14.0, &pm.info.version, switch - 16.0 - at);
                p.text_line(Face::Regular, 14.0, h, at, y, palette::muted(), &text);
            }
            draw_switch(p, switch, y + (h - SWITCH.1) * 0.5, pm.enabled, toggle.contains(p.cursor));
            if hover {
                let ink = if more.contains(p.cursor) { palette::text() } else { palette::muted() };
                icon(p, ButtonId::Desktop(Command::ProfileOptions), more.x + 20.0, y + h * 0.5, 16.0, ink);
            }
        }
        hits.push(details);
        hits.push(toggle);
        hits.push(more);
    }

    #[allow(clippy::too_many_arguments)]
    fn pack_row(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w, h): (f32, f32, f32, f32), hover: bool,
        owner: &str, kind: ProfileContent, file: &str,
    ) {
        let more = self.pack_menu_button(owner, kind, file)
            .map(|id| HitRect { id, x: x + w - 44.0, y: y + 8.0, w: 40.0, h: 40.0 });
        if let Some(p) = ui.paint() {
            self.with_installed_pack_display(owner, kind, file, |title, subtitle, art| {
                super::pack_catalog::draw_catalogue_tile(p, (x + 48.0, y + 8.0, 40.0), title, art.into(), false, 4.0, 4.0);
                two_lines(p, x + 100.0, y, w - 160.0, palette::text(), title, subtitle);
            });
            if hover && let Some(more) = &more {
                let ink = if more.contains(p.cursor) { palette::text() } else { palette::muted() };
                icon(p, ButtonId::Desktop(Command::ProfileOptions), more.x + 20.0, y + h * 0.5, 16.0, ink);
            }
        }
        hits.extend(more);
    }

    fn sort_menu(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, at: (f32, f32)) {
        use InstalledOrder::*;
        let set = |order| Some(ButtonId::SetInstalledOrder(order));
        let mut rows = vec![(tr("Profile order"), set(Profile)), (tr("Name"), set(Name))];
        match self.profile_content {
            ProfileContent::Mods => rows.extend([
                (tr("Enabled first"), set(Enabled)),
                (tr("Enabled only"), Some(ButtonId::ToggleInstalledEnabled)),
            ]),
            ProfileContent::Imported => rows.push((tr("Size"), set(Size))),
            _ => {}
        }
        self.menu_rows(ui, hits, at, 198.0, &rows);
    }

    /// The menu of an installed mod or pack, and the question before one is removed.
    pub(super) fn draw_installed_menu(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, confirm: bool, (title, profile): (&str, &str),
        rows: &[(&str, Option<ButtonId>)], (cancel, remove): (ButtonId, Option<ButtonId>),
    ) {
        if !confirm {
            let (x, anchor_y) = self.library.menu_anchor;
            // Match menu_rows' desktop row height and padding. These menus
            // belong to installed rows, not to the transport bar underneath.
            let height = 16.0 + 32.0 * rows.len() as f32;
            let top = super::shell::HEADER + 8.0;
            let footer = ui.ro().h - super::shell::bar_height(ui.ro().h);
            let last_y = (footer - 8.0 - height).max(top);
            let y = if anchor_y > last_y {
                // The stored anchor is 16dp below the click. Flip to its other
                // side first; clamp only when the menu cannot fit there.
                anchor_y - 32.0 - height
            } else {
                anchor_y
            }.clamp(top, last_y);
            self.menu_rows(ui, hits, (x, y), 224.0, rows);
            return;
        }
        let title = trf("Remove {mod}?", &[("mod", title)]);
        let body = trf("Only from {profile}.", &[("profile", profile)]);
        self.menu_question(ui, hits, &title, &body, (remove, Tone::Delete, tr("Remove")), cancel);
    }

    /// A list without entries says so and offers the way to fill it.
    #[allow(clippy::too_many_arguments)]
    fn empty_profile(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32, w: f32, id: &str, vanilla: bool, searched: bool,
    ) {
        use ProfileContent::{Imported, Mods, Packs, Shaders};
        let kind = self.profile_content;
        let (title, action) = match kind {
            _ if searched || kind == Mods && self.installed_enabled_only && !vanilla => (tr("No matching installed content"), None),
            Mods if id == VANILLA => (tr("Vanilla runs without mods"), Some((self.new_profile_entry(), tr("New profile")))),
            Mods if vanilla => (tr("Vanilla runs without mods"), None),
            Mods => (tr("No mods in this profile yet"), Some((self.detail_add_action(kind), tr("Discover mods")))),
            Imported => (tr("No imported mods yet"), Some((self.detail_add_action(kind), tr("Import files")))),
            Packs => (tr("No resource packs yet"), Some((self.detail_add_action(kind), tr("Discover packs")))),
            Shaders => (tr("No shader packs yet"), Some((self.detail_add_action(kind), tr("Discover shaders")))),
        };
        if let Some(p) = ui.paint() {
            let title = truncate_to_fit(p, Face::SemiBold, 24.0, title, w);
            p.text_line(Face::SemiBold, 24.0, 32.0, x, y + 8.0, palette::text(), &title);
        }
        if let Some((id, label)) = action {
            let width = ui.ro().measure(Face::SemiBold, 14.0, label) + 40.0;
            draw_button(ui, hits, id, x, y + 56.0, width, 36.0, Tone::Secondary, label);
        }
    }
}

/// The height of a page's header, of its picture and the size of its name, for the room there is.
pub(super) fn header_sizes(page_w: f32, h: f32) -> (f32, f32, f32) {
    match page_w {
        900.0.. if h >= 640.0 => (310.0, 232.0, 96.0),
        600.0.. if h >= 480.0 => (244.0, 192.0, 54.0),
        _ => (158.0, 118.0, 32.0),
    }
}

/// What a page is and its name, as large as fits, above the header's last line. Returns that line's y.
pub(super) fn header_text(p: &mut ui_theme::Ui, (x, room): (f32, f32), bottom: f32, title_px: f32, label: &str, name: &str) -> f32 {
    let meta = bottom - 50.0;
    let size = p.fit(Face::SemiBold, title_px, name, room).max(if title_px > 60.0 { 32.0 } else { 22.0 });
    let title = truncate_to_fit(p, Face::SemiBold, size, name, room);
    let y = (meta - 7.0 - size * 1.2).round();
    p.text_line(Face::Medium, 14.0, 20.0, x, y - 21.0, palette::text(), label);
    // A large letter has room at its left: without it, it stands under the line above.
    p.text_line(Face::SemiBold, size, size * 1.2, x - size * 0.045, y, palette::text(), &title);
    meta
}

/// A row's title over its second line, beside the picture.
fn two_lines(p: &mut ui_theme::Ui, x: f32, y: f32, room: f32, ink: u32, title: &str, sub: &str) {
    let title = truncate_to_fit(p, Face::Medium, 16.0, title, room);
    p.text_line(Face::Medium, 16.0, 22.0, x, y + 7.0, ink, &title);
    let sub = truncate_to_fit(p, Face::Regular, 14.0, sub, room);
    p.text_line(Face::Regular, 14.0, 20.0, x, y + 29.0, palette::muted(), &sub);
}

pub(super) fn draw_switch(p: &mut ui_theme::Ui, x: f32, y: f32, on: bool, hover: bool) {
    let (w, h) = SWITCH;
    let bg = match (on, hover) {
        (true, true) => palette::accent_star(),
        (true, false) => palette::accent(),
        (false, true) => color::hex(0x7c7c7c, 255),
        (false, false) => color::hex(0x535353, 255),
    };
    p.rounded(x, y, w, h, h * 0.5, bg);
    p.rounded(x + if on { w - h + 2.0 } else { 2.0 }, y + 2.0, h - 4.0, h - 4.0, h * 0.5 - 2.0, color::hex(0xffffff, 255));
}
