//! Add content on the PC: the phone's sheet, its search and its installs, listed in the right panel
//! beside the page.
use super::super::desktop::{chips, field_text};
use super::super::desktop_input::{Bar, PANEL};
use super::super::desktop_menu::Command;
use super::super::pack_catalog::{Thumb, draw_catalogue_tile};
use super::super::shell::CORNER;
use super::super::{Action, widgets};
use super::*;

const LINE: f32 = 64.0;

struct Line<'a> {
    title: String,
    about: String,
    art: Thumb<'a>,
    state: State,
}

enum State {
    Add(AddCommand),
    Retry(AddCommand),
    Added,
    Passive(&'static str),
}

impl MobileLauncher {
    /// Runs `what` on the panel's sheet the way the phone runs it on its own.
    fn with_add_panel<T>(&mut self, what: impl FnOnce(&mut Self) -> T) -> T {
        std::mem::swap(&mut self.detail_add, &mut self.library.add);
        let result = what(self);
        std::mem::swap(&mut self.detail_add, &mut self.library.add);
        result
    }

    /// Opens Add content for the selected profile in the right panel.
    pub(in super::super) fn open_add_panel(&mut self, kind: ProfileContent, focus: bool) {
        if kind == ProfileContent::Imported {
            self.handle_button(ButtonId::OpenInstalledImport);
            return;
        }
        self.stop_typing();
        self.library.add = None;
        self.with_add_panel(|launcher| launcher.open_profile_add(kind, AddOrigin::Panel));
        if kind == ProfileContent::Mods && !matches!(self.backend.mod_search(), ModSearch::Done(_) | ModSearch::Searching) {
            self.backend.search_mods("");
        }
        if let Some(sheet) = &mut self.library.add {
            sheet.focused = focus;
        }
    }

    /// Opens it on an entry of the catalogue that another page shows.
    pub(in super::super) fn open_add_entry(&mut self, kind: ProfileContent, index: usize) {
        let pack = self.catalogue_hit(kind, index).map(|(_, hit)| hit.clone());
        let name = match self.backend.mod_search() {
            ModSearch::Done(mods) if kind == ProfileContent::Mods => mods.get(index).map(|item| item.name.clone()),
            _ => None,
        };
        self.open_add_panel(kind, false);
        if let Some(sheet) = &mut self.library.add {
            sheet.featured_pack = pack;
            sheet.query = name.unwrap_or_default();
        }
    }

    /// Looks the words in the top bar's search up in the whole catalogue.
    pub(in super::super) fn search_catalogue(&mut self) {
        let query = self.mod_search_query.trim().to_owned();
        if query.is_empty() {
            return;
        }
        self.mod_search_focused = false;
        let vanilla = self.backend.profile_kind(&self.backend.selected_profile()).is_vanilla();
        let wanted = query.to_lowercase();
        let mods = !vanilla
            && matches!(self.backend.mod_search(), ModSearch::Done(entries)
                if entries.iter().any(|item| Self::registry_matches(&item.name, &item.description, &wanted)));
        self.open_add_panel(if mods { ProfileContent::Mods } else { ProfileContent::Packs }, false);
        self.search_add_panel(&query);
    }

    fn search_add_panel(&mut self, query: &str) {
        if let Some(sheet) = &mut self.library.add {
            sheet.query = query.chars().take(MAX_QUERY).collect();
            sheet.reset_search();
            self.with_add_panel(Self::submit_detail_add_search);
        }
    }

    pub(in super::super) fn handle_add_panel(&mut self, command: AddCommand) -> Option<Action> {
        // Another kind keeps the words that are being looked for.
        let query = match command {
            AddCommand::Select(_) => self.library.add.as_ref().map(|sheet| sheet.query.clone()),
            _ => None,
        };
        let action = self.with_add_panel(|launcher| launcher.handle_detail_add(command));
        if let Some(query) = query.filter(|query| !query.trim().is_empty()) {
            self.search_add_panel(&query);
        }
        action
    }

    pub(in super::super) fn poll_add_panel(&mut self) -> bool {
        // The panel belongs to the selected profile and account.
        if let Some(sheet) = &self.library.add
            && (sheet.profile_id != self.backend.selected_profile()
                || sheet.pack_owner != self.phone_pack_owner(&sheet.profile_id))
        {
            let (kind, query, focused) = (sheet.kind, sheet.query.clone(), sheet.focused);
            self.open_add_panel(kind, false);
            if let Some(sheet) = &mut self.library.add {
                (sheet.query, sheet.focused) = (query, focused);
            }
        }
        self.with_add_panel(Self::poll_detail_add_search)
    }

    /// The wheel over the list.
    pub(in super::super) fn wheel_add_panel(&mut self, at: (f32, f32), delta: f32) -> bool {
        let Some(sheet) = &mut self.library.add else { return false };
        sheet.drag_from(at);
        sheet.scroll(delta);
        std::mem::take(&mut sheet.dragging)
    }

    pub(in super::super) fn scroll_add_panel(&mut self, by: f32) {
        if let Some(sheet) = &mut self.library.add {
            let limit = sheet.max_scroll.get();
            sheet.scroll = (sheet.scroll.min(limit) + by).clamp(0.0, limit);
        }
    }

    /// What the panel lists, and a note above it.
    fn add_lines(&self, sheet: &AddSheet) -> (Vec<Line<'_>>, Option<String>) {
        let query = sheet.query.trim().to_lowercase();
        let Some(project) = search_project(sheet.kind) else {
            if self.backend.profile_kind(&sheet.profile_id).is_vanilla() {
                return (Vec::new(), Some(tr("Vanilla plays without mods").to_owned()));
            }
            let registry = self.backend.mod_search();
            let mut lines = Vec::new();
            if let ModSearch::Done(entries) = &registry {
                let installed = self.backend.mods(&sheet.profile_id);
                for (i, item) in entries.iter().enumerate() {
                    if !Self::registry_matches(&item.name, &item.description, &query) {
                        continue;
                    }
                    let there = installed.iter().any(|m| m.info.id == item.id);
                    lines.push(Line {
                        title: item.name.clone(),
                        about: if item.description.is_empty() { item.version.clone() } else { item.description.clone() },
                        art: self.registry_art(&item.id),
                        state: if there { State::Added } else { State::Add(AddCommand::AddMod(i)) },
                    });
                }
            }
            let note = match (&sheet.mod_error, &registry) {
                (Some(error), _) => Some(error.clone()),
                _ if !lines.is_empty() => None,
                (_, ModSearch::Searching) => Some(tr("Searching the catalogue…").to_owned()),
                (_, ModSearch::Failed(_)) => Some(tr("The catalogue didn’t answer. Press Enter to try again.").to_owned()),
                _ => Some(self.backend.search_game_without_mods().map_or_else(
                    || tr("No mods matched.").to_owned(),
                    |game| trf("No mods for {game} yet.", &[("game", &game)]),
                )),
            };
            return (lines, note);
        };
        let mut found: Vec<&Hit> = match &sheet.search {
            SearchView::Results(hits) => hits.iter().collect(),
            SearchView::Preview => self.pack_catalogue_preview(sheet.kind, &query).1,
            _ => Vec::new(),
        };
        if query.is_empty() && let Some(first) = &sheet.featured_pack {
            found.retain(|hit| hit.id != first.id);
            found.insert(0, first);
        }
        sheet.pack_rows.borrow_mut().bind(&found);
        let owner = sheet.pack_owner.as_ref();
        let lines: Vec<_> = found.iter().enumerate().map(|(i, hit)| {
            let install = || sheet.pack_rows.borrow().ticket(sheet.session, i).map(AddCommand::InstallPack);
            let state = match self.phone_pack_status(owner, sheet.kind, &hit.id) {
                PackStatus::Install => install().map_or(State::Passive(""), State::Add),
                PackStatus::Retry => install().map_or(State::Passive(""), State::Retry),
                PackStatus::Installed => State::Added,
                PackStatus::Installing => State::Passive(tr("Installing...")),
                PackStatus::Busy => State::Passive(tr("Busy")),
                PackStatus::Unavailable => State::Passive(tr("Unavailable")),
            };
            Line { title: hit.title.clone(), about: hit.author.clone(), art: self.discovery_art.hit_art(project, hit), state }
        }).collect();
        let note = match (&sheet.pack_error, &sheet.search) {
            (Some(error), _) => Some((*error).to_owned()),
            _ if !lines.is_empty() => None,
            (_, SearchView::Loading(_)) => Some(tr("Searching the catalogue…").to_owned()),
            (_, SearchView::Waiting) if self.add_pack_search.busy() => Some(tr("Previous search is finishing").to_owned()),
            (_, SearchView::Results(_)) => Some(tr("No catalogue results").to_owned()),
            (_, SearchView::Failed) => Some(tr("The catalogue didn’t answer. Press Enter to try again.").to_owned()),
            (_, SearchView::Offline) => Some(tr("Live search is disabled in Offline QA").to_owned()),
            _ if query.is_empty() => Some(tr("No catalogue preview available").to_owned()),
            _ => None,
        };
        (lines, note)
    }

    pub(in super::super) fn draw_add_panel(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, profiles: &[Profile], (x, y, w, h): Bounds,
    ) {
        let Some(sheet) = &self.library.add else { return };
        self.panel_model.set(None);
        let (ix, iw) = (x + 16.0, w - 32.0);
        let close = HitRect { id: ButtonId::DetailAdd(AddCommand::Close), x: x + w - 48.0, y: y + 15.0, w: 32.0, h: 32.0 };
        let field = HitRect { id: ButtonId::DetailAdd(AddCommand::Focus), x: ix, y: y + 63.0, w: iw, h: 48.0 };
        let clear = HitRect { id: ButtonId::DetailAdd(AddCommand::Clear), x: ix + iw - 40.0, y: field.y + 8.0, w: 32.0, h: 32.0 };
        let mods = sheet.kind == ProfileContent::Mods;
        if let Some(p) = ui.paint() {
            p.rounded(x, y, w, h, CORNER, palette::page());
            let name = profiles.iter().find(|profile| profile.id == sheet.profile_id).map_or("", |profile| &profile.name);
            let title = truncate_to_fit(p, Face::SemiBold, 16.0, &trf("Add to {profile}", &[("profile", name)]), iw - 40.0);
            p.text_line(Face::SemiBold, 16.0, 24.0, ix, y + 19.0, palette::text(), &title);
            if close.contains(p.cursor) {
                p.rounded(close.x, close.y, close.w, close.h, 16.0, palette::raised());
            }
            draw_icon_search(p, close.x + 16.0, close.y + 16.0, 16.0, palette::value(), true);
            let over = field.contains(p.cursor);
            p.rounded(field.x, field.y, field.w, field.h, 24.0, if over || sheet.focused { palette::pill() } else { palette::raised() });
            if sheet.focused {
                for inset in [0.0, 1.0] {
                    p.border(field.x + inset, field.y + inset, field.w - 2.0 * inset, field.h - 2.0 * inset, 24.0 - inset, palette::text());
                }
            }
            draw_icon_search(p, ix + 20.0, field.y + 24.0, 16.0, palette::value(), false);
            let empty = sheet.query.is_empty();
            let (text, ink) = if empty {
                (tr(match sheet.kind {
                    ProfileContent::Packs => "Find packs",
                    ProfileContent::Shaders => "Find shaders",
                    _ => "Find mods",
                }), palette::value())
            } else {
                (sheet.query.as_str(), palette::text())
            };
            field_text(p, ix + 40.0, field.y, iw - 86.0, field.h, 16.0, text, ink, sheet.focused.then_some(!empty));
            if !empty {
                draw_icon_search(p, clear.x + 16.0, field.y + 24.0, 16.0, if clear.contains(p.cursor) { palette::text() } else { palette::value() }, true);
            }
        }
        hits.extend([close, field]);
        if !sheet.query.is_empty() {
            hits.push(clear);
        }
        let kinds = [(ProfileContent::Mods, tr("Mods")), (ProfileContent::Packs, tr("Packs")), (ProfileContent::Shaders, tr("Shaders"))]
            .map(|(kind, label)| (ButtonId::DetailAdd(AddCommand::Select(kind)), label, kind == sheet.kind));
        chips(ui, hits, ix, y + 127.0, iw, &kinds);

        let (lines, note) = self.add_lines(sheet);
        let mut top = y + if h >= 640.0 { 199.0 } else { 171.0 };
        if let Some(note) = note {
            let mut text = widgets::wrap_lines(ui.ro(), Face::Regular, 14.0, &note, iw);
            text.truncate(3);
            for line in &text {
                if let Some(p) = ui.paint() {
                    p.text_line(Face::Regular, 14.0, 20.0, ix, top, palette::muted(), line);
                }
                top += 20.0;
            }
            top += 8.0;
        }
        // Packs and shaders: what is shown is only the start of the catalogue.
        let ask = !mods && !sheet.query.trim().is_empty() && matches!(sheet.search, SearchView::Preview | SearchView::Waiting);
        let viewport = (y + h - 8.0 - top).max(0.0);
        let content = LINE * (lines.len() + usize::from(ask)) as f32;
        let limit = (content - viewport).max(0.0);
        sheet.results.set(Some((x, top, w, viewport)));
        sheet.max_scroll.set(limit);
        let scroll = sheet.scroll.clamp(0.0, limit);
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        let shown = |n: usize| {
            let line = top + LINE * n as f32 - scroll;
            (line + LINE > top && line < top + viewport).then_some(line)
        };
        for (n, line) in lines.iter().enumerate() {
            let Some(ly) = shown(n) else { continue };
            let button = HitRect { id: ButtonId::Desktop(Command::ScrollBar), x: ix + iw - 36.0, y: ly + 12.0, w: 40.0, h: 40.0 };
            if let Some(p) = ui.paint() {
                let over = HitRect { x: x + 8.0, y: ly, w: w - 16.0, h: LINE, ..button }.contains(p.cursor);
                if over {
                    p.rounded(x + 8.0, ly, w - 16.0, LINE, 4.0, palette::raised());
                }
                draw_catalogue_tile(p, (ix, ly + 8.0, 48.0), &line.title, line.art, false, 4.0, 7.0);
                let label = match &line.state {
                    State::Passive(label) => Some(*label),
                    State::Retry(_) => Some(tr("Retry")),
                    _ => None,
                };
                let label_w = label.map_or(40.0, |label| p.measure(Face::SemiBold, 13.0, label));
                let room = iw - 60.0 - label_w - 12.0;
                let title = truncate_to_fit(p, Face::Medium, 16.0, &line.title, room);
                p.text_line(Face::Medium, 16.0, 22.0, ix + 60.0, ly + 10.0, palette::text(), &title);
                let about = truncate_to_fit(p, Face::Regular, 14.0, &line.about, room);
                p.text_line(Face::Regular, 14.0, 20.0, ix + 60.0, ly + 33.0, palette::value(), &about);
                let ink = match &line.state {
                    State::Add(_) if button.contains(p.cursor) => palette::text(),
                    State::Retry(_) => palette::text(),
                    State::Added => color::hex(0x1ed760, 255),
                    _ => palette::value(),
                };
                if let Some(label) = label {
                    p.text_line(Face::SemiBold, 13.0, LINE, ix + iw - label_w, ly, ink, label);
                } else {
                    let icon = if matches!(line.state, State::Added) { Icon::Check } else { Icon::AddRing };
                    contour::draw(p, icon, button.x + 20.0, button.y + 20.0, 16.0, ink);
                }
            }
            match line.state {
                State::Add(command) => hits.push(HitRect { id: ButtonId::DetailAdd(command), ..button }),
                State::Retry(command) => hits.push(HitRect { id: ButtonId::DetailAdd(command), x: ix + iw - 56.0, w: 58.0, ..button }),
                _ => {}
            }
        }
        if ask && let Some(ly) = shown(lines.len()) {
            let row = HitRect { id: ButtonId::DetailAdd(AddCommand::Submit), x: x + 8.0, y: ly, w: w - 16.0, h: LINE };
            if let Some(p) = ui.paint() {
                if row.contains(p.cursor) {
                    p.rounded(row.x, ly, row.w, LINE, 4.0, palette::raised());
                }
                p.rounded(ix, ly + 8.0, 48.0, 48.0, 4.0, palette::pill());
                draw_icon_search(p, ix + 24.0, ly + 32.0, 24.0, palette::text(), false);
                let words = truncate_to_fit(p, Face::Medium, 16.0, &format!("“{}”", sheet.query.trim()), iw - 68.0);
                p.text_line(Face::Medium, 16.0, 22.0, ix + 60.0, ly + 10.0, palette::text(), &words);
                let ask = truncate_to_fit(p, Face::Regular, 14.0, tr("Search the catalog"), iw - 68.0);
                p.text_line(Face::Regular, 14.0, 20.0, ix + 60.0, ly + 33.0, palette::muted(), &ask);
            }
            hits.push(row);
        }
        clip_list(ui, hits, first_vertex, first_hit, x, top, w, viewport);
        let over = {
            let (px, py) = ui.ro().cursor;
            (x..x + w).contains(&px) && (y..y + h).contains(&py)
        };
        self.scroll_bar(ui, hits, PANEL, over, Bar { right: x + w, top, viewport, content, scroll });
    }
}
