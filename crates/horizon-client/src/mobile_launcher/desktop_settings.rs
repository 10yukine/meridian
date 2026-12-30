//! The PC's Settings: one column in the middle of the page, in groups, with a search.
use super::desktop::{field_text, tool};
use super::desktop_input::{Bar, PAGE};
use super::desktop_profile::{SWITCH, draw_switch};
use super::settings::{diagnostics_status_for, game_option_description};
use super::shell::INSET;
use super::widgets::{
    Canvas, HitRect, clip_list, draw_icon_check, draw_icon_chevron, draw_icon_search, format_size, palette,
    truncate_to_fit,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{
    ImportKind, LanguageDownload, Setup,
    i18n::{tr, trf},
    update::State as UpdateState,
};
use crate::ui_theme::{self, Face, Ui, color};

/// The column's width, a drop-down's, and a group's distance from the one above.
const COLUMN: f32 = 836.0;
const FIELD: f32 = 271.0;
const APART: f32 = 34.0;

enum Control {
    Switch(ButtonId, bool),
    /// Opens a list.
    List(ButtonId, String),
    /// Outlined buttons, the last one at the right.
    Buttons(Vec<(ButtonId, String)>),
    Themes,
    Arguments(String),
    None,
}

struct Row {
    label: &'static str,
    about: &'static str,
    control: Control,
    /// Beside the control, and under the row.
    fact: Option<(String, u32)>,
    note: Option<(String, u32)>,
}

impl Row {
    fn new(label: &'static str, control: Control) -> Self {
        Self { label, about: "", control, fact: None, note: None }
    }

    /// Export World alone gets a full-width second line (or more for long names)
    /// if its selected world cannot fit beside the label and action buttons.
    fn stacked_world(&self, ui: &Ui, w: f32) -> Vec<String> {
        let (Control::Buttons(presses), Some((world, _))) = (&self.control, &self.fact) else {
            return Vec::new();
        };
        if !presses.iter().any(|(id, _)| *id == ButtonId::ExportWorld) {
            return Vec::new();
        }
        let buttons = presses.iter().map(|(_, label)|
            (ui.measure(Face::SemiBold, 14.0, label) + 32.0).max(80.0)
        ).sum::<f32>() + 8.0 * presses.len().saturating_sub(1) as f32;
        let inline = w - buttons - 32.0 - ui.measure(Face::Regular, 14.0, self.label);
        if ui.measure(Face::Regular, 14.0, world) <= inline {
            Vec::new()
        } else {
            ui_theme::wrapping_lines(ui, Face::Regular, 14.0, world, w)
        }
    }

    fn height(&self, world_lines: usize) -> f32 {
        let row = if self.about.is_empty() { 40.0 } else { 56.0 };
        row + 20.0 * world_lines as f32 + if self.note.is_some() { 20.0 } else { 0.0 }
    }
}

impl MobileLauncher {
    fn settings_groups(&self, onboarding: bool, setup: &Setup, good: u32, bad: u32) -> Vec<(String, Vec<Row>)> {
        let button = |id: ButtonId, label: &str| (id, label.to_owned());
        let language = self.backend.language_download();
        let named = |language: crate::launcher_backend::i18n::Language| {
            if ui_theme::system_launcher_text() || language.bundled_font_supported() || self.pack_font_ready.get() {
                language.name()
            } else {
                language.english_name()
            }
        };
        let chosen = match &language {
            LanguageDownload::Downloading(language) => format!("{}…", named(*language)),
            _ => named(self.backend.language()).to_owned(),
        };
        let mut launcher = vec![
            Row {
                note: match language {
                    LanguageDownload::Failed(reason) => Some((reason, bad)),
                    _ => None,
                },
                ..Row::new(tr("Language"), Control::List(ButtonId::ToggleLanguagePicker, chosen))
            },
            Row {
                fact: Some((palette::THEMES[self.theme].0.to_owned(), palette::accent())),
                ..Row::new(tr("Color theme"), Control::Themes)
            },
            Row::new(tr("Launcher Font"), Control::Buttons(vec![button(
                ButtonId::ToggleLauncherFont,
                if ui_theme::pixel_font() { tr("Pixel") } else { tr("Modern") },
            )])),
            Row::new(tr("Animations"), Control::Switch(ButtonId::ToggleAnimations, self.motion.on.get())),
        ];
        if onboarding {
            return vec![(tr("Launcher").to_owned(), launcher)];
        }
        launcher.push(Row {
            note: self.game_args_error.clone().map(|reason| (reason, bad)),
            ..Row::new(tr("Game Arguments"), Control::Arguments(self.backend.game_args()))
        });
        let offer = self.backend.reclaimable().filter(|&bytes| bytes > 0 && matches!(setup, Setup::Ready));
        match (&self.freed, offer) {
            (Some(Err(reason)), _) => launcher.push(Row {
                fact: Some((reason.clone(), bad)),
                ..Row::new(tr("Free Up Space"), Control::None)
            }),
            (_, Some(bytes)) => launcher.push(Row::new(
                tr("Free Up Space"), Control::Buttons(vec![(ButtonId::FreeSpace, format_size(bytes))]),
            )),
            (Some(Ok(bytes)), None) => launcher.push(Row {
                fact: Some((trf("Freed {size}", &[("size", &format_size(*bytes))]), good)),
                ..Row::new(tr("Free Up Space"), Control::None)
            }),
            (None, None) => {}
        }

        let profile = self.backend.selected_profile();
        let options = self.backend.game_options(&profile);
        let name = self.backend.profiles().into_iter().find(|p| p.id == profile).map_or(profile.clone(), |p| p.name);
        let mut game: Vec<Row> = [
            (tr("Dynamic Lights"), options.dynamic_lights),
            (tr("Coordinates HUD"), options.coords),
            (tr("Inventory Sort"), options.sort),
            (tr("Far Terrain (LOD)"), options.far_terrain),
            (tr("Auto-Jump"), options.auto_jump),
            (tr("Pause in Background"), options.pause_in_background),
        ]
        .into_iter()
        .zip(0..)
        .map(|((label, on), i)| Row {
            about: tr(game_option_description(i, true)),
            ..Row::new(label, Control::Switch(ButtonId::ToggleGameOption(i), on))
        })
        .collect();
        game.push(Row {
            about: tr(game_option_description(6, true)),
            note: self.game_options_error.clone().map(|reason| (reason, bad)),
            ..Row::new(
                tr("Performance Mode"),
                Control::Buttons(vec![button(ButtonId::ToggleGameOption(6), tr(options.perf_mode.label()))]),
            )
        });

        let busy = || Some((tr("Working…").to_owned(), palette::muted()));
        let mut files: Vec<Row> = [
            (tr("Import World"), tr("Import .zip"), ImportKind::World),
            (tr("Import Resource Pack"), tr("Import .zip"), ImportKind::ResourcePack),
            (tr("Import Shader Pack"), tr("Import"), ImportKind::ShaderPack),
        ]
        .into_iter()
        .map(|(label, press, kind)| {
            if self.file_busy {
                Row { fact: busy(), ..Row::new(label, Control::None) }
            } else {
                Row::new(label, Control::Buttons(vec![button(ButtonId::ImportFile(kind), press)]))
            }
        })
        .collect();
        let worlds = self.backend.profile_worlds(&profile);
        let mut export = Row::new(tr("Export World"), Control::None);
        if self.file_busy {
            export.fact = busy();
        } else if worlds.is_empty() {
            export.fact = Some((tr("No worlds in this profile").to_owned(), palette::muted()));
        } else {
            let mut presses = vec![button(ButtonId::ExportWorld, tr("Export .zip"))];
            if worlds.len() > 1 {
                presses.insert(0, button(ButtonId::CycleExportWorld, tr("Next")));
            }
            export.fact = Some((worlds[self.export_world_idx % worlds.len()].clone(), palette::text()));
            export.control = Control::Buttons(presses);
        }
        export.note = match &self.file_status {
            _ if self.file_busy => None,
            Some(Ok(done)) => Some((done.clone(), good)),
            Some(Err(reason)) => Some((reason.clone(), bad)),
            None => None,
        };
        files.push(export);

        let version = format!("Meridian {} · Minecraft {}", crate::launcher_backend::VERSION, self.backend.profile_game(&profile));
        let update = match self.updates.state() {
            UpdateState::Available(_) => button(ButtonId::OpenUpdates, tr("Update available")),
            _ => button(ButtonId::CheckUpdates, tr("Check for updates")),
        };
        let mut diagnostics = Row::new(tr("Diagnostics"), Control::Buttons(vec![
            button(ButtonId::OpenHealthModal, tr("Health")),
            button(ButtonId::ExportDiagnostics, tr("Export")),
        ]));
        if self.diagnostics_exporting {
            diagnostics.control = Control::None;
            diagnostics.fact = Some((tr("Exporting…").to_owned(), palette::muted()));
        } else if let Some(result) = &self.diagnostics {
            let (text, ok) = diagnostics_status_for(result, true);
            diagnostics.note = Some((text, if ok { good } else { bad }));
        }
        let about = vec![
            Row { fact: Some((version, palette::value())), ..Row::new(tr("Version"), Control::None) },
            Row::new(tr("Updates"), Control::Buttons(vec![update])),
            Row::new(tr("Open Source"), Control::Buttons(vec![
                button(ButtonId::OpenSourceCode, tr("Source Code")),
                button(ButtonId::OpenLicenses, tr("Licenses")),
            ])),
            diagnostics,
        ];
        vec![
            (tr("Launcher").to_owned(), launcher),
            (trf("For {profile}", &[("profile", &name)]), game),
            (tr("Files").to_owned(), files),
            (tr("About").to_owned(), about),
        ]
    }

    pub(super) fn draw_desktop_settings(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w, h): (f32, f32, f32, f32),
        onboarding: bool, setup: &Setup, (good, bad): (u32, u32),
    ) {
        let (left, page_w) = (x - INSET, w + 2.0 * INSET);
        let col = w.min(COLUMN);
        let x = x + ((w - col) * 0.5).round();
        let query = self.settings_filter.trim().to_lowercase();
        let mut groups = self.settings_groups(onboarding, setup, good, bad);
        for (_, rows) in &mut groups {
            rows.retain(|row| query.is_empty() || row.label.to_lowercase().contains(&query));
        }
        groups.retain(|(_, rows)| !rows.is_empty());
        // The notice is never cut off: a narrow page gives it a second line.
        let notice = if !onboarding && query.is_empty() {
            let note = tr("Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.");
            ui_theme::wrapping_lines(ui.ro(), Face::Regular, 12.0, note, col)
        } else {
            Vec::new()
        };
        let content = 110.0 + groups.iter().map(|(_, rows)|
            34.0 + rows.iter().map(|row| row.height(row.stacked_world(ui.ro(), col).len())).sum::<f32>() + APART
        ).sum::<f32>() + if notice.is_empty() { 0.0 } else { 22.0 + 18.0 * notice.len() as f32 };
        let limit = (content - h).max(0.0);
        self.settings_scroll_max.set(limit);
        let scroll = self.settings_scroll.min(limit);
        let over = {
            let (px, py) = ui.ro().cursor;
            (left..left + page_w).contains(&px) && (y..y + h).contains(&py)
        };
        let (first_vertex, first_hit) = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());

        let mut cy = y - scroll;
        let mut title_x = x;
        if onboarding {
            tool(ui, hits, ButtonId::SettingsBack, x - 8.0, cy + 30.0, 40.0);
            title_x += 40.0;
        }
        if let Some(p) = ui.paint() {
            p.text_line(Face::SemiBold, 32.0, 40.0, title_x, cy + 30.0, palette::text(), tr("Settings"));
        }
        if !onboarding {
            self.settings_search(ui, hits, x + col, cy + 31.0, (col - 170.0).min(240.0));
        }
        cy += 104.0;
        for (title, rows) in &groups {
            if let Some(p) = ui.paint() {
                let title = truncate_to_fit(p, Face::SemiBold, 16.0, title, col);
                p.text_line(Face::SemiBold, 16.0, 36.0, x, cy, palette::text(), &title);
            }
            cy += 34.0;
            for row in rows {
                let world = row.stacked_world(ui.ro(), col);
                let row_h = row.height(world.len());
                if cy + row_h > y && cy < y + h {
                    self.settings_row(ui, hits, (x, cy, col), row, &world);
                }
                cy += row_h;
            }
            cy += APART;
        }
        if let Some(p) = ui.paint() {
            if groups.is_empty() {
                p.text_centered(Face::Regular, 14.0, x + col * 0.5, cy + 8.0, palette::muted(), tr("No matching settings"));
            }
            for (i, line) in notice.iter().enumerate() {
                p.text_line(Face::Regular, 12.0, 20.0, x, cy + i as f32 * 18.0, palette::muted(), line);
            }
        }
        clip_list(ui, hits, first_vertex, first_hit, left, y, page_w, h);
        self.scroll_bar(ui, hits, PAGE, over, Bar { right: left + page_w, top: y, viewport: h, content, scroll });
    }

    #[cfg(test)]
    pub(super) fn desktop_export_world_layout(&self, ui: &Ui, w: f32) -> (Vec<String>, f32) {
        let groups = self.settings_groups(false, &self.backend.setup(), 0, 0);
        let row = groups.iter().flat_map(|(_, rows)| rows).find(|row|
            matches!(&row.control, Control::Buttons(presses) if presses.iter().any(|(id, _)| *id == ButtonId::ExportWorld))
        ).expect("selected export world");
        let lines = row.stacked_world(ui, w.min(COLUMN));
        let height = row.height(lines.len());
        (lines, height)
    }

    /// A magnifier that opens into a field, its right edge at `right`.
    fn settings_search(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, right: f32, y: f32, w: f32) {
        let open = self.settings_filter_focused || !self.settings_filter.is_empty();
        let w = if open { w } else { 32.0 };
        let field = HitRect { id: ButtonId::FocusSettingsFilter, x: right - w, y, w, h: 32.0 };
        if let Some(p) = ui.paint() {
            let hover = field.contains(p.cursor);
            if open || hover {
                p.rounded(field.x, y, w, 32.0, 4.0, if hover { palette::pill() } else { palette::raised() });
            }
            draw_icon_search(p, field.x + 16.0, y + 16.0, 16.0, if hover { palette::text() } else { palette::value() }, false);
            if open {
                let empty = self.settings_filter.is_empty();
                let (text, ink) = if empty { (tr("Filter settings"), palette::value()) } else { (self.settings_filter.as_str(), palette::text()) };
                field_text(p, field.x + 32.0, y, w - 44.0, 32.0, 14.0, text, ink, self.settings_filter_focused.then_some(!empty));
            }
        }
        hits.push(field);
    }

    fn settings_row(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w): (f32, f32, f32), row: &Row, stacked_world: &[String]) {
        let h = row.height(0) - if row.note.is_some() { 20.0 } else { 0.0 };
        let (right, by) = (x + w, y + (h - 32.0) * 0.5);
        let label_w = ui.ro().measure(Face::Regular, 14.0, row.label);
        // Where the control begins.
        let edge = match &row.control {
            Control::None => right,
            Control::Switch(id, on) => {
                let at = HitRect { id: *id, x: right - SWITCH.0 - 6.0, y: by, w: SWITCH.0 + 6.0, h: 32.0 };
                if let Some(p) = ui.paint() {
                    draw_switch(p, right - SWITCH.0, y + (h - SWITCH.1) * 0.5, *on, at.contains(p.cursor));
                }
                hits.push(at);
                at.x
            }
            Control::List(id, value) => {
                let w = FIELD.min(w - label_w - 24.0).max(96.0);
                let at = HitRect { id: *id, x: right - w, y: by, w, h: 32.0 };
                if let Some(p) = ui.paint() {
                    p.rounded(at.x, by, w, 32.0, 4.0, if at.contains(p.cursor) { palette::pill() } else { palette::raised() });
                    let value = truncate_to_fit(p, Face::Regular, 14.0, value, w - 52.0);
                    p.text_line(Face::Regular, 14.0, 32.0, at.x + 16.0, by, palette::text(), &value);
                    draw_icon_chevron(p, right - 20.0, by + 16.0, 16.0, palette::value(), false);
                }
                hits.push(at);
                at.x
            }
            Control::Buttons(presses) => {
                let mut edge = right;
                for (id, label) in presses.iter().rev() {
                    let w = (ui.ro().measure(Face::SemiBold, 14.0, label) + 32.0).max(80.0);
                    let at = HitRect { id: *id, x: edge - w, y: by, w, h: 32.0 };
                    if let Some(p) = ui.paint() {
                        let hover = at.contains(p.cursor);
                        p.border(at.x, by, w, 32.0, 16.0, if hover { palette::text() } else { color::hex(0x7f7f7f, 255) });
                        let text_w = p.measure(Face::SemiBold, 14.0, label);
                        p.text_line(Face::SemiBold, 14.0, 32.0, at.x + (w - text_w) * 0.5, by, palette::text(), label);
                    }
                    hits.push(at);
                    edge -= w + 8.0;
                }
                edge + 8.0
            }
            Control::Themes => {
                let step = 36.0;
                let first = right - step * palette::THEMES.len() as f32;
                for (i, &(_, rgb)) in palette::THEMES.iter().enumerate() {
                    let at = HitRect { id: ButtonId::SelectTheme(i), x: first + step * i as f32, y: by - 2.0, w: step, h: 36.0 };
                    if let Some(p) = ui.paint() {
                        let (cx, cy) = (at.x + step * 0.5, at.y + 18.0);
                        let r = if at.contains(p.cursor) { 12.0 } else { 11.0 };
                        p.rounded(cx - r, cy - r, 2.0 * r, 2.0 * r, r, color::hex(rgb, 255));
                        if i == self.theme {
                            p.border(cx - 15.0, cy - 15.0, 30.0, 30.0, 15.0, palette::text());
                            draw_icon_check(p, cx, cy, 12.0, palette::bg_outer());
                        }
                    }
                    hits.push(at);
                }
                first
            }
            Control::Arguments(saved) => {
                let w = FIELD.min(w - label_w - 24.0).max(96.0);
                let at = HitRect { id: ButtonId::FocusGameArgs, x: right - w, y: by, w, h: 32.0 };
                if let Some(p) = ui.paint() {
                    p.rounded(at.x, by, w, 32.0, 4.0, if at.contains(p.cursor) { palette::pill() } else { palette::raised() });
                    let text = if self.game_args_focused { self.game_args_draft.as_str() } else { saved.as_str() };
                    let (text, ink) = if text.is_empty() { (tr("None"), palette::value()) } else { (text, palette::text()) };
                    let caret = self.game_args_focused.then_some(!self.game_args_draft.is_empty());
                    field_text(p, at.x + 16.0, by, w - 32.0, 32.0, 14.0, text, ink, caret);
                }
                hits.push(at);
                at.x
            }
        };
        let Some(p) = ui.paint() else { return };
        let mut end = edge - 16.0;
        if let Some((fact, ink)) = &row.fact && stacked_world.is_empty() {
            let room = end - x - label_w - 16.0;
            // A theme's name is extra: the marked colour says it too, so a part of the name helps nobody.
            let whole = !matches!(row.control, Control::Themes) || p.measure(Face::Regular, 14.0, fact) <= room;
            let fact = if whole { truncate_to_fit(p, Face::Regular, 14.0, fact, room) } else { String::new() };
            end -= p.measure(Face::Regular, 14.0, &fact);
            if edge == right {
                end += 16.0;
            }
            p.text_line(Face::Regular, 14.0, h, end, y, *ink, &fact);
            end -= 16.0;
        }
        if row.about.is_empty() {
            p.text_line(Face::Regular, 14.0, h, x, y, palette::value(), row.label);
        } else {
            p.text_line(Face::Regular, 14.0, 20.0, x, y + 9.0, palette::text(), row.label);
            let about = truncate_to_fit(p, Face::Regular, 12.0, row.about, end - x);
            p.text_line(Face::Regular, 12.0, 16.0, x, y + 30.0, palette::muted(), &about);
        }
        if let Some((_, ink)) = &row.fact {
            for (i, line) in stacked_world.iter().enumerate() {
                p.text_line(Face::Regular, 14.0, 20.0, x, y + h + i as f32 * 20.0, *ink, line);
            }
        }
        if let Some((note, ink)) = &row.note {
            let note = truncate_to_fit(p, Face::Regular, 12.0, note, w);
            p.text_line(Face::Regular, 12.0, 16.0, x, y + h + 20.0 * stacked_world.len() as f32 - 2.0, *ink, &note);
        }
    }
}
