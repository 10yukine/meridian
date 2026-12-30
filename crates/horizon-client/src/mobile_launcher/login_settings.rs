//! Android pre-sign-in settings: only preferences owned by this launcher.

use super::contour_icons::{self as contour, Icon};
use super::widgets::{
    Canvas, HitRect, clip_list_paint, draw_icon_check, draw_icon_chevron_x, draw_m3_switch,
    palette, tabler, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher, Route};
use crate::launcher_backend::{LanguageDownload, VERSION, i18n::tr};
use crate::ui_theme::{self, Face, color};

const TAP: f32 = 48.0;
const BAR: f32 = 56.0;
const ROW: f32 = 56.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picker {
    Theme,
    Font,
}

#[derive(Clone, Copy)]
enum Row<'a> {
    Disclosure(&'a str, Option<u32>),
    Choice { selected: bool, swatch: Option<u32> },
    Switch(bool),
    Note(&'a str),
}

#[derive(Clone, Copy)]
struct List {
    x: f32,
    top: f32,
    w: f32,
    bottom: f32,
}

impl List {
    fn row_y(self, content_y: f32, offset: f32) -> f32 {
        self.top + content_y - offset
    }

    fn hit(self, id: ButtonId, y: f32) -> Option<HitRect> {
        let top = y.max(self.top);
        let bottom = (y + ROW).min(self.bottom);
        (self.w >= TAP && bottom - top >= TAP).then_some(HitRect {
            id,
            x: self.x,
            y: top,
            w: self.w,
            h: bottom - top,
        })
    }

    fn row(
        self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        y: f32,
        id: Option<ButtonId>,
        label: &str,
        control: Row<'_>,
    ) {
        if y >= self.bottom || y + ROW <= self.top {
            return;
        }

        let right = self.x + self.w;
        let cy = y + ROW * 0.5;
        let (label_x, right_reserve) = match control {
            Row::Choice {
                swatch: Some(_), ..
            } => (self.x + 34.0, 34.0),
            Row::Choice { .. } => (self.x, 34.0),
            Row::Switch(_) => (self.x, 60.0),
            Row::Disclosure(_, _) | Row::Note(_) => (self.x, self.w * 0.50),
        };
        if let Some(p) = ui.paint() {
            let ink = if matches!(control, Row::Note(_)) {
                palette::value()
            } else {
                palette::text()
            };
            let size = if matches!(control, Row::Note(_)) {
                13.0
            } else {
                16.0
            };
            let label = truncate_to_fit(
                p,
                Face::Regular,
                size,
                label,
                (right - right_reserve - label_x).max(0.0),
            );
            p.text_line(Face::Regular, size, ROW, label_x, y, ink, &label);
            match control {
                Row::Disclosure(value, _) | Row::Note(value) => {
                    let arrow = matches!(control, Row::Disclosure(_, _));
                    let swatch = match control {
                        Row::Disclosure(_, swatch) => swatch,
                        _ => None,
                    };
                    let value_end = right - if arrow { 26.0 } else { 0.0 };
                    let room = self.w * 0.50
                        - if arrow { 26.0 } else { 0.0 }
                        - if swatch.is_some() { 22.0 } else { 0.0 };
                    let value = truncate_to_fit(p, Face::Regular, 14.0, value, room.max(0.0));
                    let value_x = value_end - p.measure(Face::Regular, 14.0, &value);
                    p.text_line(
                        Face::Regular,
                        14.0,
                        ROW,
                        value_x,
                        y,
                        palette::value(),
                        &value,
                    );
                    if let Some(rgb) = swatch {
                        p.rounded(
                            value_x - 22.0,
                            cy - 7.0,
                            14.0,
                            14.0,
                            7.0,
                            color::hex(rgb, 255),
                        );
                    }
                    if arrow {
                        draw_icon_chevron_x(p, right - 8.0, cy, if p.fine.get() { 16.0 } else { 12.0 }, palette::value(), false);
                    }
                }
                Row::Choice { selected, swatch } => {
                    if let Some(rgb) = swatch {
                        p.rounded(self.x, cy - 11.0, 22.0, 22.0, 11.0, color::hex(rgb, 255));
                    }
                    if selected {
                        draw_icon_check(p, right - 10.0, cy, if p.fine.get() { 16.0 } else { 21.0 }, palette::accent());
                    }
                }
                Row::Switch(_) => {}
            }
        }
        if let Some(id) = id {
            if let Row::Switch(on) = control {
                // Reuse the same painting as signed-in Settings, but make the whole row tappable.
                let before = hits.len();
                draw_m3_switch(ui, hits, id, right, y, ROW, on);
                hits.truncate(before);
            }
            hits.extend(self.hit(id, y));
        }
    }
}

impl MobileLauncher {
    pub(super) fn android_login_settings_active(&self) -> bool {
        self.android_add_sheet_enabled()
            && self.route == Route::Settings
            && self.is_onboarding(&self.backend.accounts())
    }

    pub(super) fn close_android_login_settings_child(&mut self) -> bool {
        if std::mem::take(&mut self.language_popup_open) {
            return true;
        }
        if self.login_settings_picker.take().is_some() {
            self.settings_scroll = self.login_settings_return_scroll;
            return true;
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_android_login_settings(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        (left, safe_top, width, bottom): (f32, f32, f32, f32),
        col_success: u32,
        col_danger: u32,
    ) {
        let (screen_w, screen_h) = (ui.ro().w, ui.ro().h);
        let bar = BAR.min((bottom - safe_top).max(0.0));
        let title = if self.language_popup_open {
            tr("Language")
        } else {
            match self.login_settings_picker {
                Some(Picker::Theme) => tr("Color theme"),
                Some(Picker::Font) => tr("Launcher Font"),
                None => tr("Settings"),
            }
        };
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, screen_w, screen_h, 0.0, palette::page());
            p.rounded(
                0.0,
                0.0,
                screen_w,
                safe_top + bar,
                0.0,
                color::hex(0x282828, 255),
            );
            let label = truncate_to_fit(
                p,
                Face::SemiBold,
                17.0,
                title,
                (width - 2.0 * TAP - 16.0).max(0.0),
            );
            let tw = p.measure(Face::SemiBold, 17.0, &label);
            p.text_line(
                Face::SemiBold,
                17.0,
                bar,
                left + (width - tw) * 0.5,
                safe_top,
                palette::text(),
                &label,
            );
            if bar >= TAP && width >= TAP + 4.0 {
                if !contour::draw(p, Icon::Back, left + TAP * 0.5 + 4.0, safe_top + bar * 0.5, 30.0, palette::text()) {
                    tabler(
                        p,
                        left + TAP * 0.5 + 4.0,
                        safe_top + bar * 0.5,
                        30.0,
                        &["M5 12h14 M5 12l7 -7 M5 12l7 7"],
                        palette::text(),
                    );
                }
            }
        }
        if bar >= TAP && width >= TAP + 4.0 {
            hits.push(HitRect {
                id: ButtonId::SettingsBack,
                x: left + 4.0,
                y: safe_top + (bar - TAP) * 0.5,
                w: TAP,
                h: TAP,
            });
        }

        let w = (width - 32.0).clamp(0.0, 560.0);
        let list = List {
            x: left + (width - w) * 0.5,
            top: safe_top + bar,
            w,
            bottom,
        };
        let viewport = (list.bottom - list.top).max(0.0);
        if viewport <= 0.0 || list.w < TAP {
            self.settings_scroll_max.set(0.0);
            return;
        }
        if self.language_popup_open {
            self.settings_scroll_max.set(0.0);
            self.draw_language_picker(
                ui,
                hits,
                list.x,
                list.top + 8.0,
                w,
                (viewport - 8.0).max(0.0),
                col_success,
                true,
            );
            return;
        }

        let language = self.backend.language();
        let lang_state = self.backend.language_download();
        let error_h = if self.login_settings_picker.is_none()
            && matches!(lang_state, LanguageDownload::Failed(_))
        {
            24.0
        } else {
            0.0
        };
        let padded_rows = match self.login_settings_picker {
            Some(Picker::Theme) => 8.0 + ROW * palette::THEMES.len() as f32 + 16.0,
            Some(Picker::Font) => 8.0 + ROW * 2.0 + 16.0,
            None => 12.0 + ROW * 5.0 + 44.0 + error_h + 16.0,
        };
        let limit = (padded_rows - viewport).max(0.0);
        self.settings_scroll_max.set(limit);
        let offset = self.settings_scroll.clamp(0.0, limit);
        let y = |at| list.row_y(at, offset);
        let first_vertex = ui.paint().map(|p| p.batch.vertices.len());

        match self.login_settings_picker {
            Some(Picker::Theme) => {
                for (i, &(name, rgb)) in palette::THEMES.iter().enumerate() {
                    list.row(
                        ui,
                        hits,
                        y(8.0 + i as f32 * ROW),
                        Some(ButtonId::SelectTheme(i)),
                        tr(name),
                        Row::Choice {
                            selected: i == self.theme,
                            swatch: Some(rgb),
                        },
                    );
                }
            }
            Some(Picker::Font) => {
                for (i, (pixel, name)) in [(false, tr("Modern")), (true, tr("Pixel"))]
                    .into_iter()
                    .enumerate()
                {
                    let selected = pixel == ui_theme::pixel_font();
                    list.row(
                        ui,
                        hits,
                        y(8.0 + i as f32 * ROW),
                        (!selected).then_some(ButtonId::ToggleLauncherFont),
                        name,
                        Row::Choice {
                            selected,
                            swatch: None,
                        },
                    );
                }
            }
            None => {
                let display_language = |lang: crate::launcher_backend::Language| {
                    if ui_theme::system_launcher_text() || lang.bundled_font_supported() || self.pack_font_ready.get() {
                        lang.name()
                    } else {
                        lang.english_name()
                    }
                };
                let current_language = match &lang_state {
                    LanguageDownload::Downloading(lang) => format!("{}…", display_language(*lang)),
                    _ => display_language(language).to_owned(),
                };
                list.row(
                    ui,
                    hits,
                    y(12.0),
                    Some(ButtonId::ToggleLanguagePicker),
                    tr("Language"),
                    Row::Disclosure(&current_language, None),
                );
                if let LanguageDownload::Failed(err) = &lang_state
                    && let Some(p) = ui.paint()
                {
                    let text = truncate_to_fit(p, Face::Regular, 13.0, err, w);
                    p.text_line(
                        Face::Regular,
                        13.0,
                        error_h,
                        list.x,
                        y(68.0),
                        col_danger,
                        &text,
                    );
                }

                let section = 80.0 + error_h;
                if let Some(p) = ui.paint() {
                    let text = truncate_to_fit(p, Face::SemiBold, 18.0, tr("Appearance"), w);
                    p.text_line(
                        Face::SemiBold,
                        18.0,
                        27.0,
                        list.x,
                        y(section),
                        palette::text(),
                        &text,
                    );
                }
                let start = section + 32.0;
                let (theme_name, theme_rgb) = palette::THEMES[self.theme];
                list.row(
                    ui,
                    hits,
                    y(start),
                    Some(ButtonId::OpenLoginSettingsPicker(Picker::Theme)),
                    tr("Color theme"),
                    Row::Disclosure(tr(theme_name), Some(theme_rgb)),
                );
                list.row(
                    ui,
                    hits,
                    y(start + ROW),
                    Some(ButtonId::OpenLoginSettingsPicker(Picker::Font)),
                    tr("Launcher Font"),
                    Row::Disclosure(
                        if ui_theme::pixel_font() {
                            tr("Pixel")
                        } else {
                            tr("Modern")
                        },
                        None,
                    ),
                );
                list.row(
                    ui,
                    hits,
                    y(start + 2.0 * ROW),
                    Some(ButtonId::ToggleAnimations),
                    tr("Animations"),
                    Row::Switch(self.motion.on.get()),
                );
                list.row(
                    ui,
                    hits,
                    y(start + 3.0 * ROW),
                    None,
                    tr("Version"),
                    Row::Note(VERSION),
                );
            }
        }
        clip_list_paint(ui, first_vertex, list.x, list.top, list.w, viewport);
    }
}
