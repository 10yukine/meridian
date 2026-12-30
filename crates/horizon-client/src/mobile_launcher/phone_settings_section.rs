//! Signed-in Android settings sections. Routes own only presentation; actions use the
//! launcher’s existing preferences, validation, and host-facing file/diagnostics handoffs.

use super::contour_icons::{self as contour, Icon};
use super::settings::{diagnostics_status_for, game_option_description};
use super::widgets::{
    Canvas, HitRect, SWITCH_WIDTH, clip_list_paint, draw_icon_check, draw_icon_chevron_x,
    draw_input_pill, draw_m3_switch, format_size, palette, tabler, truncate_to_fit, wrap_lines,
};
use super::{ButtonId, MobileLauncher, SettingsTab};
use crate::launcher_backend::{
    ImportKind, LanguageDownload, RELEASE, Setup, VERSION,
    i18n::{tr, trf},
    update::State,
};
use crate::ui_theme::{self, Face, color};

const TAP: f32 = 48.0;
const ROW: f32 = 56.0;
const DESCRIBED_ROW: f32 = 68.0;
const EDITOR: f32 = 82.0;

pub(super) fn title(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::Launcher => tr("Launcher"),
        SettingsTab::Game => tr("Game"),
        SettingsTab::Files => tr("Files"),
    }
}

enum End {
    Value(String, u32),
    Link(String),
    Cycle(String),
    Switch(bool),
}

enum Item {
    Group {
        label: &'static str,
        detail: Option<String>,
    },
    Row {
        title: &'static str,
        detail: Option<String>,
        id: Option<ButtonId>,
        end: End,
    },
    Swatches,
    Editor,
    Note(String, u32),
}

impl Item {
    fn group(label: &'static str) -> Self {
        Self::Group {
            label,
            detail: None,
        }
    }

    fn nav(title: &'static str, value: impl Into<String>, id: ButtonId) -> Self {
        Self::Row {
            title,
            detail: None,
            id: Some(id),
            end: End::Link(value.into()),
        }
    }

    fn fact(title: &'static str, value: impl Into<String>, ink: u32) -> Self {
        Self::Row {
            title,
            detail: None,
            id: None,
            end: End::Value(value.into(), ink),
        }
    }

    fn height(&self, swatch_columns: usize) -> f32 {
        match self {
            Self::Group { detail: None, .. } => 44.0,
            Self::Group {
                detail: Some(_), ..
            } => 59.0,
            Self::Row { detail: None, .. } => ROW,
            Self::Row {
                detail: Some(_), ..
            } => DESCRIBED_ROW,
            Self::Swatches => {
                32.0 + TAP * palette::THEMES.len().div_ceil(swatch_columns) as f32 + 8.0
            }
            Self::Editor => EDITOR,
            Self::Note(_, _) => 39.0,
        }
    }
}

#[derive(Clone, Copy)]
struct List {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl List {
    fn push(self, hits: &mut Vec<HitRect>, id: ButtonId, x: f32, y: f32, w: f32, h: f32) {
        let top = y.max(self.y);
        let bottom = (y + h).min(self.y + self.h);
        if w >= TAP && bottom - top >= TAP {
            hits.push(HitRect {
                id,
                x,
                y: top,
                w,
                h: bottom - top,
            });
        }
    }

    fn text(self, ui: &mut Canvas<'_, '_>, (x, y, room): (f32, f32, f32), text: &str, ink: u32) {
        if let Some(p) = ui.paint() {
            let lines = wrap_lines(p, Face::Regular, 13.0, text, room);
            for (i, text) in lines.iter().take(2).enumerate() {
                let fit = if i == 1 && lines.len() > 2 {
                    truncate_to_fit(p, Face::Regular, 13.0, &format!("{text}…"), room)
                } else {
                    truncate_to_fit(p, Face::Regular, 13.0, text, room)
                };
                p.text_line(Face::Regular, 13.0, 17.0, x, y + i as f32 * 17.0, ink, &fit);
            }
        }
    }

    fn row(
        self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        y: f32,
        h: f32,
        title: &str,
        detail: Option<&str>,
        id: Option<ButtonId>,
        end: &End,
    ) {
        let right = self.x + self.w;
        let center = y + h * 0.5;
        let mut label_w = self.w;
        if let Some(p) = ui.paint() {
            match end {
                End::Switch(_) => label_w -= SWITCH_WIDTH + 14.0,
                End::Link(value) | End::Cycle(value) | End::Value(value, _) => {
                    let arrow = matches!(end, End::Link(_));
                    let cycle = matches!(end, End::Cycle(_));
                    let icon_space = if arrow || cycle { 22.0 } else { 0.0 };
                    let ink = match end {
                        End::Value(_, ink) => *ink,
                        _ => palette::value(),
                    };
                    let value = truncate_to_fit(
                        p,
                        Face::Regular,
                        14.0,
                        value,
                        (self.w * 0.42 - icon_space).max(0.0),
                    );
                    let value_w = p.measure(Face::Regular, 14.0, &value);
                    p.text_line(
                        Face::Regular,
                        14.0,
                        h,
                        right - icon_space - value_w,
                        y,
                        ink,
                        &value,
                    );
                    label_w -= value_w + icon_space + 14.0;
                    if arrow {
                        draw_icon_chevron_x(p, right - 7.0, center, 12.0, ink, false);
                    } else if cycle {
                        if !contour::draw(p, Icon::Switch, right - 8.0, center, 16.0, ink) {
                            tabler(
                                p,
                                right - 8.0,
                                center,
                                16.0,
                                &["M6 8h12l-3 -3 M18 16H6l3 3"],
                                ink,
                            );
                        }
                    }
                }
            }
            let label_w = label_w.max(0.0);
            let label = truncate_to_fit(p, Face::Medium, 16.0, title, label_w);
            let label_h = if detail.is_some() { 22.0 } else { h };
            let label_y = if detail.is_some() { y + 8.0 } else { y };
            p.text_line(
                Face::Medium,
                16.0,
                label_h,
                self.x,
                label_y,
                palette::text(),
                &label,
            );
        }
        if let Some(detail) = detail {
            self.text(
                ui,
                (self.x, y + 31.0, label_w.max(0.0)),
                detail,
                palette::value(),
            );
        }
        if let Some(id) = id {
            if let End::Switch(on) = end {
                let before = hits.len();
                draw_m3_switch(ui, hits, id, right, y, h, *on);
                hits.truncate(before);
            }
            self.push(hits, id, self.x, y, self.w, h);
        }
    }

    fn swatches(
        self,
        launcher: &MobileLauncher,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        y: f32,
        cols: usize,
    ) {
        let (label, rgb) = palette::THEMES[launcher.theme];
        self.row(
            ui,
            hits,
            y,
            32.0,
            tr("Color theme"),
            None,
            None,
            &End::Value(tr(label).to_owned(), color::hex(rgb, 255)),
        );
        let step = self.w / cols as f32;
        for (i, &(_, rgb)) in palette::THEMES.iter().enumerate() {
            let x = self.x + (i % cols) as f32 * step;
            let by = y + 32.0 + (i / cols) as f32 * TAP;
            let (cx, cy) = (x + step * 0.5, by + TAP * 0.5);
            if let Some(p) = ui.paint() {
                p.rounded(cx - 14.0, cy - 14.0, 28.0, 28.0, 14.0, color::hex(rgb, 255));
                if i == launcher.theme {
                    p.border(cx - 19.0, cy - 19.0, 38.0, 38.0, 19.0, palette::accent());
                    draw_icon_check(p, cx, cy, 15.0, palette::page());
                }
            }
            self.push(hits, ButtonId::SelectTheme(i), x, by, step, TAP);
        }
    }

    fn editor(self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, y: f32, draft: &str) {
        if let Some(p) = ui.paint() {
            let text = truncate_to_fit(p, Face::Medium, 16.0, tr("Game Arguments"), self.w);
            p.text_line(Face::Medium, 16.0, 26.0, self.x, y, palette::text(), &text);
        }
        let mut edit_hits = Vec::new();
        draw_input_pill(
            ui,
            &mut edit_hits,
            ButtonId::FocusGameArgs,
            self.x,
            y + 27.0,
            self.w,
            TAP,
            "",
            draft,
            true,
        );
        self.push(hits, ButtonId::FocusGameArgs, self.x, y + 27.0, self.w, TAP);
    }
}

impl MobileLauncher {
    fn launcher_section(&self, setup: &Setup, ok: u32, danger: u32) -> Vec<Item> {
        let value = palette::value();
        let language = self.backend.language();
        let readable = |lang: crate::launcher_backend::Language| {
            if ui_theme::system_launcher_text() || lang.bundled_font_supported() || self.pack_font_ready.get() {
                lang.name()
            } else {
                lang.english_name()
            }
        };
        let lang_status = self.backend.language_download();
        let current = match &lang_status {
            LanguageDownload::Downloading(lang) => format!("{}…", readable(*lang)),
            _ => readable(language).to_owned(),
        };
        let editor_items = || {
            let args = self.backend.game_args();
            let field = if self.game_args_focused {
                Item::Editor
            } else {
                Item::nav(
                    tr("Game Arguments"),
                    if args.is_empty() {
                        tr("None").to_owned()
                    } else {
                        args
                    },
                    ButtonId::FocusGameArgs,
                )
            };
            let mut items = vec![field];
            if let Some(err) = &self.game_args_error {
                items.push(Item::Note(err.clone(), danger));
            }
            items
        };
        let mut rows = vec![
            Item::group(tr("Appearance")),
            Item::nav(tr("Language"), current, ButtonId::ToggleLanguagePicker),
        ];
        if let LanguageDownload::Failed(err) = lang_status {
            rows.push(Item::Note(err, danger));
        }
        rows.extend([
            Item::Swatches,
            Item::Row {
                title: tr("Launcher Font"),
                detail: None,
                id: Some(ButtonId::ToggleLauncherFont),
                end: End::Cycle(
                    tr(if ui_theme::pixel_font() {
                        "Pixel"
                    } else {
                        "Modern"
                    })
                    .into(),
                ),
            },
            Item::Row {
                title: tr("Animations"),
                detail: None,
                id: Some(ButtonId::ToggleAnimations),
                end: End::Switch(self.motion.on.get()),
            },
            Item::group(tr("Maintenance")),
        ]);
        rows.extend(editor_items());
        let reclaim = matches!(setup, Setup::Ready)
            .then(|| self.backend.reclaimable())
            .flatten()
            .filter(|&bytes| bytes > 0);
        if let Some(row) = match (&self.freed, reclaim) {
            (Some(Err(err)), _) => Some(Item::fact(tr("Free Up Space"), err.clone(), danger)),
            (_, Some(bytes)) => Some(Item::nav(
                tr("Free Up Space"),
                format_size(bytes),
                ButtonId::FreeSpace,
            )),
            (Some(Ok(bytes)), None) => Some(Item::fact(
                tr("Free Up Space"),
                trf("Freed {size}", &[("size", &format_size(*bytes))]),
                ok,
            )),
            (None, None) => None,
        } {
            rows.push(row);
        }
        rows.push(Item::nav(
            tr("Runtime Health"),
            "",
            ButtonId::OpenHealthModal,
        ));
        if self.diagnostics_exporting {
            rows.push(Item::fact(
                tr("Export diagnostics"),
                tr("Exporting."),
                value,
            ));
        } else {
            rows.push(Item::nav(
                tr("Export diagnostics"),
                "",
                ButtonId::ExportDiagnostics,
            ));
            if let Some(result) = &self.diagnostics {
                let (text, success) = diagnostics_status_for(result, false);
                rows.push(Item::Note(text, if success { ok } else { danger }));
            }
        }
        let (update_action, update_label) = match self.updates.state() {
            State::Available(_) => (ButtonId::OpenUpdates, tr("Update available")),
            _ => (ButtonId::CheckUpdates, tr("Check for updates")),
        };
        rows.extend([
            Item::group(tr("About")),
            Item::fact(tr("Version"), format!("Meridian {VERSION}"), value),
            Item::nav(tr("Updates"), update_label, update_action),
            Item::nav(tr("Source Code"), "", ButtonId::OpenSourceCode),
            Item::nav(tr("Licenses"), "", ButtonId::OpenLicenses),
            Item::Note(tr("Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.").to_owned(), palette::muted()),
            Item::Row { title: tr("Quit Launcher"), detail: None, id: (!self.file_busy).then_some(ButtonId::Quit), end: End::Value(tr("Quit").into(), danger) },
        ]);
        rows
    }

    fn game_section(&self, danger: u32) -> Vec<Item> {
        let id = self.backend.selected_profile();
        let profile = self
            .backend
            .profiles()
            .into_iter()
            .find(|profile| profile.id == id)
            .map_or(id.clone(), |profile| profile.name);
        let opts = self.backend.game_options(&id);
        let row = |i, title: &'static str, end| Item::Row {
            title: tr(title),
            detail: Some(tr(game_option_description(i, false)).to_owned()),
            id: Some(ButtonId::ToggleGameOption(i)),
            end,
        };
        let mut rows = vec![
            Item::Group {
                label: tr("Performance"),
                detail: Some(trf("For {profile}", &[("profile", &profile)])),
            },
            row(
                6,
                "Performance Mode",
                End::Cycle(tr(opts.perf_mode.label()).into()),
            ),
            Item::Row {
                title: tr("Refresh Rate"),
                detail: Some(tr("Preferred display refresh rate on Android.").into()),
                id: Some(ButtonId::ToggleGameOption(7)),
                end: End::Cycle(tr(opts.refresh_rate.label()).into()),
            },
            row(0, "Dynamic Lights", End::Switch(opts.dynamic_lights)),
            row(3, "Far Terrain (LOD)", End::Switch(opts.far_terrain)),
            Item::group(tr("Gameplay")),
            row(1, "Coordinates HUD", End::Switch(opts.coords)),
            row(2, "Inventory Sort", End::Switch(opts.sort)),
            row(4, "Auto-Jump", End::Switch(opts.auto_jump)),
            Item::group(tr("Background")),
            row(
                5,
                "Pause in Background",
                End::Switch(opts.pause_in_background),
            ),
        ];
        if let Some(err) = &self.game_options_error {
            rows.insert(1, Item::Note(err.clone(), danger));
        }
        rows
    }

    fn files_section(&self, ok: u32, danger: u32) -> Vec<Item> {
        let id = self.backend.selected_profile();
        let mut rows = vec![Item::group(tr("Import"))];
        let value = palette::value();
        if !self.file_busy && let Some(status) = &self.file_status {
            let (text, ink) = match status {
                Ok(text) => (text, ok),
                Err(text) => (text, danger),
            };
            rows.push(Item::Note(text.clone(), ink));
        }
        for (title, format, kind) in [
            (tr("World"), ".zip", ImportKind::World),
            (tr("Resource pack"), ".zip", ImportKind::ResourcePack),
            (tr("Shader Pack"), "", ImportKind::ShaderPack),
            (
                tr("Touch Layout"),
                tr("Pojav / Amethyst"),
                ImportKind::TouchLayout,
            ),
            (tr("Native Build"), "", ImportKind::NativeBundle),
        ] {
            if matches!(kind, ImportKind::NativeBundle)
                && (RELEASE || self.backend.profile_is_named_vanilla(&id))
            {
                continue;
            }
            if self.file_busy {
                let detail = if self.file_work == Some(Some(kind)) { tr("Importing…") } else { format };
                rows.push(Item::fact(title, detail, value));
            } else {
                rows.push(Item::nav(title, format, ButtonId::ImportFile(kind)));
            }
        }

        rows.push(Item::group(tr("Export")));
        let worlds = self.backend.profile_worlds(&id);
        if worlds.is_empty() {
            rows.push(Item::Row {
                title: tr("Export World"),
                detail: Some(tr("No worlds in this profile").to_owned()),
                id: None,
                end: End::Value(String::new(), value),
            });
        } else {
            let selected = worlds[self.export_world_idx % worlds.len()].clone();
            if !self.file_busy && worlds.len() > 1 {
                rows.push(Item::Row {
                    title: tr("World"),
                    detail: None,
                    id: Some(ButtonId::CycleExportWorld),
                    end: End::Cycle(selected),
                });
            } else {
                rows.push(Item::fact(tr("World"), selected, value));
            }
            if self.file_busy {
                let detail = if self.file_work == Some(None) { tr("Exporting…") } else { ".zip" };
                rows.push(Item::fact(tr("Export World"), detail, value));
            } else {
                rows.push(Item::nav(tr("Export World"), ".zip", ButtonId::ExportWorld));
            }
        }
        rows
    }

    pub(super) fn draw_phone_settings_section(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        (x, y, w, h): (f32, f32, f32, f32),
        setup: &Setup,
        ok: u32,
        danger: u32,
    ) {
        let list = List { x, y, w, h };
        if w < TAP || h <= 0.0 {
            self.settings_scroll_max.set(0.0);
            return;
        }
        let cols = if w >= 6.0 * TAP {
            6
        } else if w >= 3.0 * TAP {
            3
        } else {
            1
        };
        let compact_editor =
            self.settings_tab == SettingsTab::Launcher && self.game_args_focused && h < 255.0;
        let items = if compact_editor {
            vec![Item::Editor]
        } else {
            match self.settings_tab {
                SettingsTab::Launcher => self.launcher_section(setup, ok, danger),
                SettingsTab::Game => self.game_section(danger),
                SettingsTab::Files => self.files_section(ok, danger),
            }
        };
        let content = items.iter().map(|item| item.height(cols)).sum::<f32>();
        let max_scroll = (content - h).max(0.0);
        self.settings_scroll_max.set(max_scroll);
        let mut offset = if compact_editor {
            0.0
        } else {
            self.settings_scroll.clamp(0.0, max_scroll)
        };
        if self.game_args_focused && !compact_editor {
            let mut top = 0.0;
            for item in &items {
                if matches!(item, Item::Editor) {
                    offset = offset.max(top + EDITOR - h).min(top);
                    break;
                }
                top += item.height(cols);
            }
        }
        let start = ui.paint().map(|p| p.batch.vertices.len());
        let mut row_y = y - offset;
        for item in &items {
            let rh = item.height(cols);
            let by = row_y;
            row_y += rh;
            if by + rh <= y || by >= y + h {
                continue;
            }
            match item {
                Item::Group { label, detail } => {
                    if let Some(p) = ui.paint() {
                        let text = truncate_to_fit(p, Face::SemiBold, 19.0, label, w);
                        p.text_line(
                            Face::SemiBold,
                            19.0,
                            26.0,
                            x,
                            by + 13.0,
                            palette::text(),
                            &text,
                        );
                    }
                    if let Some(detail) = detail {
                        list.text(ui, (x, by + 37.0, w), detail, palette::value());
                    }
                }
                Item::Row {
                    title,
                    detail,
                    id,
                    end,
                } => list.row(ui, hits, by, rh, title, detail.as_deref(), *id, end),
                Item::Swatches => list.swatches(self, ui, hits, by, cols),
                Item::Editor => list.editor(ui, hits, by, &self.game_args_draft),
                Item::Note(text, ink) => list.text(ui, (x, by, w), text, *ink),
            }
        }
        clip_list_paint(ui, start, x, y, w, h);
    }
}
