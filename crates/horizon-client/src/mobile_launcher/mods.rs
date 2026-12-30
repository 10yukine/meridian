//! Profile tabs, installed content and catalogue browsers.

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_icon_chevron_x, draw_plate, format_size, palette,
    truncate_to_fit, wrap_lines,
};
#[cfg(not(target_os = "android"))]
use super::widgets::{
    draw_icon_box, draw_icon_check, draw_icon_trash_button, draw_input_box, draw_m3_switch,
    draw_segmented, draw_tab_with_tools,
};
use super::{ButtonId, MobileLauncher, ProfileContent, Route};
use crate::launcher_backend::{ImportKind, ModInfo, Profile, i18n::{tr, trf}};
#[cfg(not(target_os = "android"))]
use crate::launcher_backend::{ModSearch, ProfileMod, VANILLA};
use crate::ui_theme::{self, Face, color};
#[cfg(not(target_os = "android"))]
use std::time::Instant;

const MOD_SHEET_LINE: f32 = 20.0;

pub(super) struct PhoneModDetailsBody {
    pub(super) title: String,
    meta: String,
    lines: Vec<String>,
    source: ModInfo,
    width: f32,
    /// The button under the text: its label, and whether it can still be pressed.
    pub(super) add: Option<(String, bool)>,
}

impl PhoneModDetailsBody {
    pub(super) fn new(ui: &Canvas<'_, '_>, info: &ModInfo, inner_width: f32, add: Option<(String, bool)>) -> Self {
        let description = if info.description.trim().is_empty() {
            tr("No description available.")
        } else {
            &info.description
        };
        let meta = match (info.version.trim(), info.size) {
            ("", 0) => String::new(),
            ("", size) => format_size(size),
            (version, 0) => format!("v{version}"),
            (version, size) => format!("v{version} · {}", format_size(size)),
        };
        Self {
            title: info.name.clone(),
            meta,
            lines: wrap_lines(ui.ro(), Face::Regular, 14.0, description, inner_width.max(16.0)),
            source: info.clone(),
            width: inner_width,
            add,
        }
    }

    pub(super) fn matches(&self, info: &ModInfo, width: f32, add: &Option<(String, bool)>) -> bool {
        self.width == width && self.source == *info && self.add == *add
    }

    fn description_top(&self) -> f32 {
        if self.meta.is_empty() { 14.0 } else { 43.0 }
    }

    pub(super) fn height(&self) -> f32 {
        self.description_top() + self.lines.len() as f32 * MOD_SHEET_LINE + 12.0
    }

    pub(super) fn draw(&self, ui: &mut Canvas<'_, '_>, frame: super::phone_settings_sheet::Frame, offset: f32) {
        let r = frame.layout.body;
        let top = r.y - offset;
        let start = ui.paint().map(|p| p.batch.vertices.len());
        if let Some(p) = ui.paint() {
            if !self.meta.is_empty() && top + 32.0 > r.y {
                let meta = truncate_to_fit(p, Face::Regular, 13.0, &self.meta, r.w - 8.0);
                p.text_line(Face::Regular, 13.0, 20.0, r.x, top + 12.0, palette::value(), &meta);
            }
            let first = top + self.description_top();
            for (index, line) in self.lines.iter().enumerate() {
                let y = first + index as f32 * MOD_SHEET_LINE;
                if y >= r.bottom() { break; }
                if y + MOD_SHEET_LINE > r.y {
                    p.text_line(Face::Regular, 14.0, MOD_SHEET_LINE, r.x, y, palette::text(), line);
                }
            }
        }
        super::widgets::clip_list_paint(ui, start, r.x, r.y, r.w, r.h);
    }
}

impl MobileLauncher {
    /// What a catalogue mod's details offer: adding it to the active profile, or that it's in there.
    pub(super) fn details_add(&self, info: &ModInfo) -> Option<(String, bool)> {
        let id = self.backend.selected_profile();
        if self.profile_detail || self.backend.profile_kind(&id).is_vanilla() { return None; }
        let profile = self.backend.profiles().into_iter().find(|p| p.id == id)?;
        let added = self.backend.mods(&id).iter().any(|m| m.info.id == info.id);
        let label = if added { "Added to {profile}" } else { "Add to {profile}" };
        Some((super::trf(label, &[("profile", &profile.name)]), !added))
    }

    pub(super) fn add_details_mod(&mut self) {
        let Some(info) = self.mod_details.clone()
            .filter(|info| self.details_add(info).is_some_and(|(_, open)| open)) else { return };
        let id = self.backend.selected_profile();
        if let Err(why) = self.backend.add_mod(&id, &info.id) {
            self.mod_details = None;
            self.status_note = Some(why);
        }
    }

    /// Imports started in a profile tab target the profile shown on that tab.
    pub fn import_profile(&self, kind: ImportKind) -> String {
        let selected = self.backend.selected_profile();
        // An incoming file for the active named Vanilla owner never falls through
        // to another profile. A legacy Mods tab is only a destination when explicit.
        if kind == ImportKind::Mod && self.backend.profile_is_named_vanilla(&selected)
            && !(self.route == Route::Mods && self.legacy_mods && !self.browsing)
        {
            return selected;
        }
        if kind == ImportKind::Mod
            || self.route == Route::Mods
                && matches!(
                    (self.profile_content, kind),
                    (
                        ProfileContent::Imported,
                        ImportKind::ResourcePack | ImportKind::ShaderPack
                    ) | (ProfileContent::Packs, ImportKind::ResourcePack)
                        | (ProfileContent::Shaders, ImportKind::ShaderPack)
                )
        {
            self.effective_mods_profile_id(&self.backend.profiles())
        } else {
            selected
        }
    }

    #[doc(hidden)]
    pub fn blocked_named_vanilla_import(&self, kind: ImportKind, profile: &str) -> bool {
        matches!(kind, ImportKind::Mod | ImportKind::NativeBundle)
            && self.backend.profile_is_named_vanilla(profile)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_mod_details(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        info: &ModInfo,
    ) {
        let pad = 16.0;
        let line_h = 19.0;
        let inner_w = w - pad * 2.0;
        let description = if info.description.trim().is_empty() {
            tr("No description available.")
        } else {
            &info.description
        };
        let lines = wrap_lines(ui.ro(), Face::Regular, 12.0, description, inner_w);
        let lines_fit = ((avail_h - 94.0) / line_h).floor().max(0.0) as usize;
        let lines = &lines[..lines.len().min(lines_fit)];
        let h = (94.0 + lines.len() as f32 * line_h).min(avail_h);
        let top = y + (avail_h - h) * 0.5;
        let ix = x + pad;
        draw_plate(ui, x, top, w, h, palette::border());
        if let Some(p) = ui.paint() {
            let title = truncate_to_fit(p, Face::SemiBold, 17.0, &info.name, inner_w - 90.0);
            p.text_line(
                Face::SemiBold,
                17.0,
                36.0,
                ix,
                top + pad,
                palette::text(),
                &title,
            );
            let meta = format!("v{} · {}", info.version, format_size(info.size));
            let meta = truncate_to_fit(p, Face::Mono, ui_theme::small(), &meta, inner_w);
            p.text_line(
                Face::Mono,
                ui_theme::small(),
                18.0,
                ix,
                top + 55.0,
                palette::muted(),
                &meta,
            );
            for (i, line) in lines.iter().enumerate() {
                p.text_line(
                    Face::Regular,
                    12.0,
                    line_h,
                    ix,
                    top + 77.0 + i as f32 * line_h,
                    palette::body(),
                    line,
                );
            }
        }
        draw_button(
            ui,
            hits,
            ButtonId::CloseModDetails,
            ix + inner_w - 74.0,
            top + pad,
            74.0,
            36.0,
            Tone::Secondary,
            tr("Done"),
        );
    }

    /// The phone's Profiles page: the desktop sidebar's list at phone sizes. A row opens that
    /// profile's Detail; the header's circles search and add profiles.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_profiles_page(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        profiles: &[Profile],
    ) {
        self.mod_lists.set(None);
        self.mod_pages.set([1, 1]);
        // The phone reference compresses the library in short landscape, not in portrait.
        // Both row sizes still exceed the 44 dp touch minimum.
        let view = ui.ro();
        let compact = view.w > view.h && view.w >= 620.0;
        let edge = if view.w < 600.0 && self.android_profiles_views(view.w, view.h) { 4.0 } else { 0.0 };
        let list = super::desktop::LibraryList {
            phone: true,
            // Rows and pills start 4 dp outside the header's margin on an upright phone.
            x: x - edge,
            w: w + 2.0 * edge,
            top: y,
            bottom: y + h,
            compact,
            filters: true,
            row_h: if compact { 55.0 } else { 77.0 },
        };
        self.draw_library_list(ui, hits, profiles, list);
    }
}

// The legacy profile-tab + catalogue renderer is not part of the Android binary.
#[cfg(not(target_os = "android"))]
impl MobileLauncher {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_mods_view(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        profiles: &[Profile],
        col_success: u32,
        col_danger: u32,
    ) {
        let ultra_v = avail_h < 150.0;
        let compact_v = avail_h < 300.0;
        self.mod_lists.set(None);
        self.mod_pages.set([1, 1]);

        let ix = x;
        let iw = w;
        let pane_gap = 16.0;
        let pane_w = ((iw - pane_gap) * 0.5).round();
        let right_x = ix + pane_w + pane_gap;
        let mut cy = y + if ultra_v {
            0.0
        } else if compact_v {
            2.0
        } else {
            4.0
        };
        let top_btn_h = if ultra_v { 26.0 } else { 30.0 };

        let dialog = self.desktop && self.catalog_open;
        let new_lbl = tr("+ New Profile");
        let new_w = (ui.ro().measure(Face::Medium, ui_theme::sizes().ui, new_lbl) + 24.0)
            .max(124.0)
            .min(iw * 0.45);
        let selector_room = iw - (right_x - ix) - new_w - 10.0;
        let selector_inline = selector_room >= 252.0;
        // Wrapped tabs can use the full row when a single pane would squash the labels.
        let (selector_x, selector_w) = if selector_inline {
            (right_x, selector_room.min(308.0))
        } else if pane_w >= 252.0 {
            (right_x, pane_w.min(300.0))
        } else {
            (ix, iw.min(300.0))
        };
        let (selector_x, selector_w) = if dialog {
            (ix, iw.min(360.0))
        } else {
            (selector_x, selector_w)
        };
        let selector_y = if dialog || selector_inline {
            cy
        } else {
            cy + top_btn_h + 6.0
        };
        if !dialog {
            draw_button(
                ui,
                hits,
                self.new_profile_entry(),
                ix + iw - new_w,
                cy,
                new_w,
                top_btn_h,
                Tone::Secondary,
                new_lbl,
            );
        }
        if selector_y + top_btn_h <= y + avail_h {
            draw_segmented(
                ui,
                hits,
                selector_x,
                selector_y,
                selector_w,
                top_btn_h,
                &[
                    (
                        Some(ButtonId::SelectProfileContent(ProfileContent::Packs)),
                        tr("Packs"),
                    ),
                    (
                        Some(ButtonId::SelectProfileContent(ProfileContent::Shaders)),
                        tr("Shaders"),
                    ),
                    (
                        Some(ButtonId::SelectProfileContent(ProfileContent::Mods)),
                        tr("Mods"),
                    ),
                    (
                        Some(ButtonId::SelectProfileContent(ProfileContent::Imported)),
                        tr("Imported"),
                    ),
                ],
                match self.profile_content {
                    ProfileContent::Packs => 0,
                    ProfileContent::Shaders => 1,
                    ProfileContent::Mods => 2,
                    ProfileContent::Imported => 3,
                },
                self.desktop,
            );
        }

        let pid = self.effective_mods_profile_id(profiles);
        if !dialog {
            // The tabs keep to one row that a sideways drag scrolls, so the mods below keep their
            // room. Inline, it stops at the end of the left pane.
            let view_w = if selector_inline {
                pane_w
            } else {
                iw - new_w - 10.0
            };
            let tool_w = top_btn_h;
            let done_w = 72.0;
            let field_w = (view_w - done_w - 6.0).clamp(60.0, 200.0);
            // Always show the profile's display name (not its folder id).
            let tab_ws: Vec<f32> = profiles
                .iter()
                .map(|prof| {
                    // At the size the tab draws its name (a long one ends in an ellipsis).
                    let label_w = (ui
                        .ro()
                        .measure(Face::Medium, ui_theme::sizes().ui, &prof.name)
                        + 26.0)
                        .clamp(72.0, 180.0);
                    if prof.id == pid && prof.id != VANILLA {
                        // Keep the icon, rename and delete targets together on the active tab.
                        label_w.min((view_w - 3.0 * tool_w).max(48.0))
                    } else {
                        label_w
                    }
                })
                .collect();
            let widths: Vec<f32> = profiles
                .iter()
                .zip(&tab_ws)
                .map(|(prof, &cw)| {
                    if self
                        .profile_rename
                        .as_ref()
                        .is_some_and(|(id, _)| *id == prof.id)
                    {
                        field_w + 6.0 + done_w
                    } else if prof.id == pid && prof.id != VANILLA {
                        cw + 3.0 * tool_w
                    } else {
                        cw
                    }
                })
                .collect();
            let max = (widths.iter().map(|w| w + 6.0).sum::<f32>() - 6.0 - view_w).max(0.0);
            let mut scroll = self.tab_scroll.get();
            // A tab newly shown, opened for its name, or after a strip width change scrolls into view once.
            let shown = (
                pid.clone(),
                self.profile_rename.is_some(),
                view_w.round() as u32,
            );
            if self.tab_revealed.take().as_ref() != Some(&shown)
                && let Some(i) = profiles.iter().position(|p| p.id == pid)
            {
                let left: f32 = widths[..i].iter().map(|w| w + 6.0).sum();
                scroll = scroll.min(left).max(left + widths[i] - view_w);
            }
            let scroll = scroll.clamp(0.0, max);
            self.tab_scroll.set(scroll);
            self.tab_revealed.set(Some(shown));
            self.scroll_max.set(max.ceil() as usize);
            let (first_hit, first_vertex) =
                (hits.len(), ui.paint().map(|p| p.batch.vertices.len()));
            let mut chip_x = ix - scroll;
            for (i, prof) in profiles.iter().enumerate() {
                let (at, want) = (chip_x, widths[i]);
                chip_x += want + 6.0;
                if at + want <= ix || at >= ix + view_w {
                    continue;
                }
                let chip_x = at;
                let renaming = self
                    .profile_rename
                    .as_ref()
                    .filter(|(id, _)| *id == prof.id);
                let cw = tab_ws[i];
                let label = &truncate_to_fit(
                    ui.ro(),
                    Face::Medium,
                    ui_theme::sizes().ui,
                    &prof.name,
                    cw - 16.0,
                );
                // The modded profile shown carries its own tools in its cell: rename and delete.
                let tools = prof.id == pid && prof.id != VANILLA;
                // Its name typed in place, and Done: with the keyboard up, this row is what shows.
                if let Some((_, typed)) = renaming {
                    draw_input_box(
                        ui,
                        hits,
                        ButtonId::FocusRenameInput,
                        chip_x,
                        cy,
                        field_w,
                        top_btn_h,
                        "",
                        typed,
                        false,
                        true,
                    );
                    // The old name, after the caret, until a new one is typed: it stays if none is.
                    if typed.is_empty()
                        && let Some(p) = ui.paint()
                    {
                        let hint = truncate_to_fit(
                            p,
                            Face::Regular,
                            ui_theme::sizes().ui,
                            &prof.name,
                            field_w - 36.0,
                        );
                        p.text_line(
                            Face::Regular,
                            ui_theme::sizes().ui,
                            top_btn_h,
                            chip_x + 24.0,
                            cy,
                            palette::muted(),
                            &hint,
                        );
                    }
                    draw_button(
                        ui,
                        hits,
                        ButtonId::SaveRenameProfile,
                        chip_x + field_w + 6.0,
                        cy,
                        done_w,
                        top_btn_h,
                        Tone::Primary,
                        tr("Done"),
                    );
                    continue;
                }
                if tools {
                    let size = top_btn_h - 4.0;
                    if let Some(p) = ui.paint() {
                        self.draw_cover(p, &prof.id, chip_x + 2.0, cy + 2.0, size);
                    }
                    hits.push(HitRect {
                        id: ButtonId::EditIcon,
                        x: chip_x,
                        y: cy,
                        w: tool_w,
                        h: top_btn_h,
                    });
                    let chip_x = chip_x + tool_w;
                    draw_tab_with_tools(
                        ui,
                        hits,
                        ButtonId::ModManagerPickProfile(i),
                        ButtonId::RenameTabProfile,
                        ButtonId::DeleteTabProfile,
                        chip_x,
                        cy,
                        cw,
                        tool_w,
                        top_btn_h,
                        label,
                    );
                    continue;
                }
                draw_button(
                    ui,
                    hits,
                    ButtonId::ModManagerPickProfile(i),
                    chip_x,
                    cy,
                    cw,
                    top_btn_h,
                    if prof.id == pid {
                        Tone::Banner
                    } else {
                        Tone::Secondary
                    },
                    label,
                );
            }
            // Tabs past either end are cut at the row's edges, drawing and taps alike.
            let (x0, x1) = (ix, ix + view_w);
            if let (Some(start), Some(p)) = (first_vertex, ui.paint()) {
                let g = |v: f32| (v * p.density).round() / p.batch.scale;
                let (gx0, gx1, gy0, gy1) = (g(x0), g(x1), g(y), g(y + avail_h));
                p.batch.clip_since(start, gx0, gy0, gx1, gy1);
            }
            let cut: Vec<HitRect> = hits
                .drain(first_hit..)
                .filter_map(|mut h| {
                    let right = (h.x + h.w).min(x1);
                    h.x = h.x.max(x0);
                    h.w = right - h.x;
                    (h.w > 0.0).then_some(h)
                })
                .collect();
            hits.extend(cut);
        }
        cy = selector_y
            + top_btn_h
            + if ultra_v {
                4.0
            } else if compact_v {
                8.0
            } else {
                12.0
            };

        let status: Option<(&str, u32)> = if let Some(err) = &self.mods_error {
            Some((err.as_str(), col_danger))
        } else if let Some(status) = &self.file_status {
            Some(match status {
                Ok(msg) => (msg.as_str(), col_success),
                Err(err) => (err.as_str(), col_danger),
            })
        } else {
            None
        };
        if let Some((text, ink)) = status {
            let max_lines = if avail_h < 190.0 { 1 } else { 2 };
            cy += draw_wrapped_status(ui, ix, cy, iw, text, ink, max_lines);
        }

        let pane_h = (y + avail_h - cy).max(0.0);
        let lists = super::shell::Lists::new(ix, cy, iw, pane_h);
        let (catalog_x, catalog_y) = lists.catalogue();
        if dialog && self.profile_content == ProfileContent::Mods {
            self.mod_lists.set(Some(lists));
            let mods = self.backend.mods(&pid);
            let readonly = self.backend.profile_kind(&pid).is_vanilla();
            if !readonly && !self.file_busy {
                draw_button(
                    ui,
                    hits,
                    ButtonId::ImportFile(ImportKind::Mod),
                    ix + iw - 136.0,
                    selector_y,
                    136.0,
                    top_btn_h,
                    Tone::Secondary,
                    tr("Add from file"),
                );
            } else if readonly {
                draw_button(
                    ui,
                    hits,
                    self.new_profile_entry(),
                    ix + iw - 136.0,
                    selector_y,
                    136.0,
                    top_btn_h,
                    Tone::Secondary,
                    tr("New profile"),
                );
            }
            self.draw_registry_pane(
                ui,
                hits,
                ix,
                cy,
                iw,
                pane_h,
                &mods,
                readonly,
                None,
                Instant::now(),
                compact_v,
                col_success,
                col_danger,
            );
            return;
        }
        if self.profile_content == ProfileContent::Imported {
            // Vanilla accepts packs and shaders, but never offers a mod import.
            if self.backend.profile_kind(&pid).is_vanilla() {
                if self.file_busy {
                    draw_pack_text(ui, ix, cy, iw, tr("Importing…"), palette::muted());
                } else {
                    for (i, (kind, label)) in [
                        (ImportKind::ResourcePack, tr("Import Resource Pack")),
                        (ImportKind::ShaderPack, tr("Import Shader Pack")),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let stacked = iw < 440.0 && pane_h >= 88.0;
                        let bw = if stacked {
                            iw.min(286.0)
                        } else {
                            pane_w.min(286.0)
                        };
                        let bx = if stacked {
                            ix
                        } else {
                            ix + (bw + pane_gap) * i as f32
                        };
                        let by = if stacked { cy + i as f32 * 48.0 } else { cy };
                        if pane_h >= 30.0 {
                            draw_button(
                                ui,
                                hits,
                                ButtonId::ImportFile(kind),
                                bx,
                                by,
                                bw,
                                40.0_f32.min(pane_h),
                                Tone::Secondary,
                                label,
                            );
                        }
                    }
                }
                return;
            }
            let mods = self.backend.mods(&pid);
            self.mod_lists.set(Some(lists));
            self.draw_profile_mods_pane(
                ui,
                hits,
                ix,
                cy,
                lists.width,
                lists.height,
                &mods,
                None,
                Instant::now(),
                compact_v,
            );
            if !self.file_busy {
                let bw = lists.width.min(286.0);
                for (i, (label, kind)) in [
                    ("Import Resource Pack", ImportKind::ResourcePack),
                    ("Import Shader Pack", ImportKind::ShaderPack),
                ]
                .into_iter()
                .enumerate()
                {
                    let by = catalog_y + i as f32 * 48.0;
                    if by + 40.0 <= y + avail_h {
                        draw_button(
                            ui,
                            hits,
                            ButtonId::ImportFile(kind),
                            catalog_x,
                            by,
                            bw,
                            40.0,
                            Tone::Secondary,
                            tr(label),
                        );
                    }
                }
            }
            return;
        }
        if let Some(p) = ui.paint() {
            if lists.stacked {
                p.rounded(ix, catalog_y - 8.0, iw, 1.0, 0.0, palette::border_subtle());
            } else {
                p.rounded(
                    catalog_x - 8.0,
                    cy,
                    1.0,
                    pane_h,
                    0.0,
                    palette::border_subtle(),
                );
            }
        }
        self.mod_lists.set(Some(lists));
        if matches!(
            self.profile_content,
            ProfileContent::Packs | ProfileContent::Shaders
        ) {
            self.draw_pack_panes(ui, hits, lists, col_danger);
            return;
        }
        if self.backend.profile_kind(&pid).is_vanilla() {
            // The catalogue stays browseable without offering installs into Vanilla.
            if lists.height >= 58.0 {
                draw_vanilla_note(
                    ui,
                    hits,
                    ix,
                    cy,
                    lists.width,
                    lists.height,
                    lists.height < 260.0,
                    self.new_profile_entry(),
                );
            }
            if lists.height >= 30.0 {
                self.draw_registry_pane(
                    ui,
                    hits,
                    catalog_x,
                    catalog_y,
                    lists.width,
                    lists.height,
                    &[],
                    true,
                    None,
                    Instant::now(),
                    compact_v,
                    col_success,
                    col_danger,
                );
            }
            return;
        }
        let profile_mods = self.backend.mods(&pid);

        // Another profile's tab: its panes fade up 8 dp (0.22 s).
        let (_, tab_since) = super::motion::changed(&self.tab_motion, tab_key(&pid));
        // A mod just added slides into Profile Mods and fades "Added" in the registry (0.32 s).
        let now_mods = (tab_key(&pid), profile_mods.len());
        let (before_mods, added_since) = super::motion::changed(&self.added_motion, now_mods);
        let added_id = (before_mods.0 == now_mods.0 && now_mods.1 == before_mods.1 + 1)
            .then(|| {
                self.last_added_mod
                    .as_ref()
                    .filter(|(p, _)| *p == pid)
                    .map(|(_, id)| id.as_str())
                    .or_else(|| profile_mods.last().map(|m| m.info.id.as_str()))
            })
            .flatten();
        let panes_start = super::motion::mark(ui);
        self.draw_profile_mods_pane(
            ui,
            hits,
            ix,
            cy,
            lists.width,
            lists.height,
            &profile_mods,
            added_id,
            added_since,
            compact_v,
        );
        self.draw_registry_pane(
            ui,
            hits,
            catalog_x,
            catalog_y,
            lists.width,
            lists.height,
            &profile_mods,
            false,
            added_id,
            added_since,
            compact_v,
            col_success,
            col_danger,
        );
        let shown = self.motion.ease(tab_since, 0.0, 0.22);
        let rise = 8.0 * (1.0 - shown);
        super::motion::shape(ui, panes_start, shown, 0.0, rise, 1.0, 0.0, 0.0);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_profile_mods_pane(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        mods: &[ProfileMod],
        added_id: Option<&str>,
        added_since: Instant,
        compact_v: bool,
    ) {
        let imported =
            self.route == Route::Mods && self.profile_content == ProfileContent::Imported;
        // Retain the original indices for details and enable/disable after filtering.
        let mods: Vec<_> = mods
            .iter()
            .enumerate()
            .filter(|(_, pm)| !imported || (pm.local && !pm.builtin))
            .collect();
        let px = x;
        let pw = w;
        let mut py = y;
        let add_h = 28.0;
        let head_w = if self.file_busy {
            let busy_lbl = tr("Importing…");
            let busy_w = ui.ro().measure(Face::Medium, ui_theme::small(), busy_lbl);
            if let Some(p) = ui.paint() {
                p.text_line(
                    Face::Medium,
                    ui_theme::small(),
                    add_h,
                    px + pw - busy_w,
                    py,
                    palette::accent_star(),
                    busy_lbl,
                );
            }
            (pw - busy_w - 10.0).max(0.0)
        } else {
            // A mod file from the phone goes to this profile (`import_profile`).
            let add_lbl = tr("Add from file");
            let add_w = (ui.ro().measure(Face::Medium, ui_theme::sizes().ui, add_lbl) + 24.0)
                .min(pw * 0.5)
                .round();
            draw_button(
                ui,
                hits,
                ButtonId::ImportFile(ImportKind::Mod),
                px + pw - add_w,
                py,
                add_w,
                add_h,
                Tone::Secondary,
                add_lbl,
            );
            pw - add_w - 10.0
        };
        if let Some(p) = ui.paint() {
            let title = if imported {
                tr("Imported mods")
            } else {
                tr("Profile Mods")
            };
            let fit_title = truncate_to_fit(p, Face::SemiBold, 13.5, title, head_w);
            p.text_line(
                Face::SemiBold,
                13.5,
                20.0,
                px,
                py + 4.0,
                palette::text(),
                &fit_title,
            );
            if !mods.is_empty() {
                let enabled = mods.iter().filter(|(_, m)| m.enabled).count();
                let total_size: u64 = mods.iter().map(|(_, m)| m.info.size).sum();
                let summary = if total_size > 0 {
                    format!("{enabled}/{} · {}", mods.len(), format_size(total_size))
                } else {
                    format!("{enabled}/{}", mods.len())
                };
                let tw = p.measure(Face::SemiBold, 13.5, &fit_title);
                let sw = p.measure(Face::Mono, 11.0, &summary);
                if tw + 10.0 + sw <= head_w {
                    p.text_line(
                        Face::Mono,
                        11.0,
                        20.0,
                        px + head_w - sw,
                        py + 4.0,
                        palette::muted(),
                        &summary,
                    );
                }
            }
        }
        py += add_h + 6.0;

        if mods.is_empty() {
            if let Some(p) = ui.paint() {
                let cx = x + w * 0.5;
                let room = y + h - py;
                let sz = if compact_v { 36.0 } else { 44.0 };
                let [icon_h, sub_h, title_h] = fit_note(room, [sz + 10.0, 20.0, 18.0]);
                if title_h == 0.0 {
                    return;
                }
                let by = py + ((room - icon_h - sub_h - title_h) * 0.5).floor();
                if icon_h > 0.0 {
                    let bx = (cx - sz * 0.5).round();
                    p.rounded(
                        bx,
                        by,
                        sz,
                        sz,
                        11.0,
                        color::with_alpha(palette::accent(), 0.16),
                    );
                    p.border(
                        bx,
                        by,
                        sz,
                        sz,
                        11.0,
                        color::with_alpha(palette::accent_star(), 0.45),
                    );
                    draw_icon_box(p, cx, by + sz * 0.5, sz * 0.48, palette::accent_star());
                }
                let title = if imported {
                    tr("No imported mods yet")
                } else {
                    tr("No mods in this profile yet")
                };
                let title = truncate_to_fit(p, Face::Medium, 13.5, title, pw);
                let tw = p.measure(Face::Medium, 13.5, &title);
                p.text_line(
                    Face::Medium,
                    13.5,
                    title_h,
                    (cx - tw * 0.5).round(),
                    by + icon_h,
                    palette::text(),
                    &title,
                );
                if sub_h > 0.0 {
                    let sub = if imported {
                        tr("Use Add from file to import a mod.")
                    } else {
                        tr("Add them from the mod catalogue.")
                    };
                    let sub = truncate_to_fit(p, Face::Regular, ui_theme::small(), sub, pw);
                    let sw = p.measure(Face::Regular, ui_theme::small(), &sub);
                    p.text_line(
                        Face::Regular,
                        ui_theme::small(),
                        16.0,
                        (cx - sw * 0.5).round(),
                        by + icon_h + 20.0,
                        palette::muted(),
                        &sub,
                    );
                }
            }
            return;
        }

        let row_h: f32 = if compact_v { 44.0 } else { 46.0 };
        let bottom_limit = y + h - 8.0;
        let total_space = (bottom_limit - py).max(0.0);
        if total_space < row_h {
            return;
        }
        let (per_page, total_pages, rows_limit) = pages(mods.len(), py, y + h, row_h);
        self.mod_pages.set([total_pages, self.mod_pages.get()[1]]);
        let page = self.mods_list_page.min(total_pages - 1);
        let shown = self.dots_at(0, page);
        let start = page * per_page;
        let end = (start + per_page).min(mods.len());

        let trash_sz = 44.0;
        let switch_w = super::widgets::SWITCH_WIDTH;
        for (i, pm) in mods.into_iter().skip(start).take(end - start) {
            if py + row_h > rows_limit + 0.5 {
                break;
            }
            let row_start = super::motion::mark(ui);
            let fixed = pm.local || pm.builtin;
            let row_hit = HitRect {
                id: ButtonId::OpenProfileModDetails(i),
                x: px,
                y: py,
                w: (pw - switch_w - if fixed { 16.0 } else { trash_sz + 24.0 }).max(0.0),
                h: row_h,
            };
            hits.push(row_hit);
            if let Some(p) = ui.paint() {
                if row_hit.contains(p.cursor) {
                    p.rounded(
                        px,
                        py + 1.0,
                        pw,
                        (row_h - 2.0).max(0.0),
                        8.0,
                        palette::surface_hover(),
                    );
                }
                p.rounded(px, py + row_h - 1.0, pw, 1.0, 0.0, palette::border_subtle());
                // A built-in or local mod has no Remove: its file can't be fetched from the registry.
                let max_nw =
                    (pw - if fixed { 0.0 } else { trash_sz + 8.0 } - switch_w - 24.0).max(46.0);
                let fit_n = truncate_to_fit(p, Face::Medium, 14.0, &pm.info.name, max_nw);
                p.text_line(
                    Face::Medium,
                    14.0,
                    20.0,
                    px + 10.0,
                    py + if compact_v { 4.0 } else { 6.0 },
                    palette::text(),
                    &fit_n,
                );
                let meta = if pm.builtin {
                    format!("v{}  ·  {}", pm.info.version, tr("Built in"))
                } else if pm.local {
                    format!("v{}  ·  {}", pm.info.version, tr("Local"))
                } else {
                    format!("v{}  ·  {}", pm.info.version, format_size(pm.info.size))
                };
                let fit_m = truncate_to_fit(p, Face::Regular, 11.0, &meta, max_nw);
                p.text_line(
                    Face::Regular,
                    11.0,
                    16.0,
                    px + 10.0,
                    py + if compact_v { 24.0 } else { 28.0 },
                    palette::muted(),
                    &fit_m,
                );
            }
            let switch_right = if fixed {
                px + pw - 6.0
            } else {
                draw_icon_trash_button(
                    ui,
                    hits,
                    ButtonId::RemoveProfileMod(i),
                    px + pw - 6.0 - trash_sz,
                    py + ((row_h - trash_sz) * 0.5).round(),
                    trash_sz,
                );
                px + pw - 14.0 - trash_sz
            };
            draw_m3_switch(
                ui,
                hits,
                ButtonId::ToggleProfileMod(i),
                switch_right,
                py,
                row_h,
                pm.enabled,
            );
            if added_id == Some(pm.info.id.as_str()) {
                let shown = self.motion.ease(added_since, 0.0, 0.32);
                let slide = 16.0 * (1.0 - shown);
                super::motion::shape(ui, row_start, shown, slide, 0.0, 1.0, 0.0, 0.0);
            }
            py += row_h;
        }

        draw_page_dots(
            ui,
            hits,
            self.desktop.then_some(ButtonId::ProfileModsPrev),
            ButtonId::ProfileModsNext,
            px,
            rows_limit,
            y + h,
            pw,
            page,
            shown,
            total_pages,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pack_panes(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        lists: super::shell::Lists,
        error_ink: u32,
    ) {
        let (x, y, w, h) = (lists.x, lists.y, lists.width, lists.height);
        let (right_x, search_y) = lists.catalogue();
        let control_h = 30.0;
        if h < control_h || w < 90.0 {
            return;
        }
        let kind = match self.profile_content {
            ProfileContent::Packs => ImportKind::ResourcePack,
            ProfileContent::Shaders => ImportKind::ShaderPack,
            ProfileContent::Mods | ProfileContent::Imported => return,
        };
        let files = &self.profile_pack_files;
        let (left_top, catalog_top) = if self.desktop {
            let (left_title, right_title) = pack_pane_headings(self.profile_content);
            let head_w = if self.file_busy {
                let busy_lbl = tr("Importing…");
                let busy_w = ui.ro().measure(Face::Medium, ui_theme::small(), busy_lbl);
                if let Some(p) = ui.paint() {
                    p.text_line(
                        Face::Medium,
                        ui_theme::small(),
                        control_h,
                        x + w - busy_w,
                        y,
                        palette::accent_star(),
                        busy_lbl,
                    );
                }
                (w - busy_w - 10.0).max(0.0)
            } else {
                let add_lbl = tr("Add from file");
                let add_w = (ui.ro().measure(Face::Medium, ui_theme::sizes().ui, add_lbl) + 24.0)
                    .min(w * 0.5)
                    .round();
                draw_button(
                    ui,
                    hits,
                    ButtonId::ImportFile(kind),
                    x + w - add_w,
                    y,
                    add_w,
                    control_h,
                    Tone::Secondary,
                    add_lbl,
                );
                w - add_w - 10.0
            };
            let ultra_pane = h < 84.0;
            let mut right_y = search_y;
            if let Some(p) = ui.paint() {
                let title = tr(left_title);
                let fit_title = truncate_to_fit(p, Face::SemiBold, 13.5, title, head_w);
                p.text_line(
                    Face::SemiBold,
                    13.5,
                    20.0,
                    x,
                    y + 4.0,
                    palette::text(),
                    &fit_title,
                );
                if !files.is_empty() {
                    let count = files.len().to_string();
                    let tw = p.measure(Face::SemiBold, 13.5, &fit_title);
                    let cw = p.measure(Face::Mono, 11.0, &count);
                    if tw + 10.0 + cw <= head_w {
                        p.text_line(
                            Face::Mono,
                            11.0,
                            20.0,
                            x + head_w - cw,
                            y + 4.0,
                            palette::muted(),
                            &count,
                        );
                    }
                }
                if !ultra_pane {
                    let rtitle = tr(right_title);
                    let fit_rtitle = truncate_to_fit(p, Face::SemiBold, 13.5, rtitle, w);
                    p.text_line(
                        Face::SemiBold,
                        13.5,
                        20.0,
                        right_x,
                        right_y,
                        palette::text(),
                        &fit_rtitle,
                    );
                    if let Some(browser) = &self.profile_pack_browser
                        && !browser.hits.is_empty()
                    {
                        let count = format!("({})", browser.hits.len());
                        let tw = p.measure(Face::SemiBold, 13.5, &fit_rtitle);
                        let cw = p.measure(Face::Mono, 11.0, &count);
                        if tw + 6.0 + cw <= w {
                            p.text_line(
                                Face::Mono,
                                11.0,
                                20.0,
                                right_x + tw + 6.0,
                                right_y,
                                palette::muted(),
                                &count,
                            );
                        }
                    }
                }
            }
            if !ultra_pane {
                right_y += 22.0;
            }
            let find_w = 56.0;
            draw_input_box(
                ui,
                hits,
                ButtonId::FocusModSearch,
                right_x,
                right_y,
                w - find_w - 6.0,
                control_h,
                if self.mod_search_query.is_empty() && !self.mod_search_focused {
                    tr("Search")
                } else {
                    ""
                },
                &self.mod_search_query,
                false,
                self.mod_search_focused,
            );
            draw_button(
                ui,
                hits,
                ButtonId::SubmitModSearch,
                right_x + w - find_w,
                right_y,
                find_w,
                control_h,
                Tone::Secondary,
                tr("Find"),
            );
            (y + control_h + 6.0, right_y + control_h + 6.0)
        } else {
            if !self.file_busy {
                draw_button(
                    ui,
                    hits,
                    ButtonId::ImportFile(kind),
                    x,
                    y,
                    w.min(120.0),
                    control_h,
                    Tone::Secondary,
                    tr("Add from file"),
                );
            }
            let find_w = 54.0;
            draw_input_box(
                ui,
                hits,
                ButtonId::FocusModSearch,
                right_x,
                search_y,
                w - find_w - 6.0,
                control_h,
                if self.mod_search_query.is_empty() && !self.mod_search_focused {
                    tr("Search")
                } else {
                    ""
                },
                &self.mod_search_query,
                false,
                self.mod_search_focused,
            );
            draw_button(
                ui,
                hits,
                ButtonId::SubmitModSearch,
                right_x + w - find_w,
                search_y,
                find_w,
                control_h,
                Tone::Secondary,
                tr("Find"),
            );
            let top = y + control_h + 6.0;
            (top, search_y + control_h + 6.0)
        };

        let bottom = y + h;
        if bottom - left_top < 22.0 {
            return;
        }
        let local_rows = 28.0;
        let (per_page, local_pages, local_end) = pages(files.len(), left_top, bottom, local_rows);
        let local_page = self.mods_list_page.min(local_pages - 1);
        self.mod_pages.set([local_pages, 1]);
        if files.is_empty() {
            draw_pack_text(
                ui,
                x,
                left_top,
                w,
                tr(empty_pack_installed_label(self.profile_content)),
                palette::muted(),
            );
        }
        for (row, file) in files
            .iter()
            .skip(local_page * per_page)
            .take(per_page)
            .enumerate()
        {
            let row_y = left_top + row as f32 * local_rows;
            if row_y + local_rows > local_end {
                break;
            }
            draw_pack_text(ui, x, row_y, w, file, palette::text());
        }
        draw_page_dots(
            ui,
            hits,
            self.desktop.then_some(ButtonId::ProfileModsPrev),
            ButtonId::ProfileModsNext,
            x,
            local_end,
            bottom,
            w,
            local_page,
            self.dots_at(0, local_page),
            local_pages,
        );

        let Some(browser) = &self.profile_pack_browser else {
            return;
        };
        let bottom = search_y + h;
        let mut catalog_top = catalog_top;
        if catalog_top + 22.0 > bottom {
            return;
        }
        if let Some(status) = &browser.status {
            catalog_top += draw_wrapped_status(ui, right_x, catalog_top, w, status, error_ink, 1);
        }
        if browser.hits.is_empty() {
            if catalog_top + 22.0 <= bottom && browser.status.is_none() {
                let message = if browser.busy {
                    tr("Searching the catalogue...")
                } else {
                    tr(empty_pack_matched_label(self.profile_content))
                };
                draw_pack_text(ui, right_x, catalog_top, w, message, palette::muted());
            }
            return;
        }
        let row_h = 32.0;
        let (per_page, catalog_pages, catalog_end) =
            pages(browser.hits.len(), catalog_top, bottom, row_h);
        let page = self.mod_registry_page.min(catalog_pages - 1);
        self.mod_pages.set([local_pages, catalog_pages]);
        let start = page * per_page;
        for (row, hit) in browser.hits.iter().skip(start).take(per_page).enumerate() {
            let row_y = catalog_top + row as f32 * row_h;
            if row_y + row_h > catalog_end {
                break;
            }
            let index = start + row;
            let button_w = 68.0_f32.min(w * 0.45);
            draw_pack_text(
                ui,
                right_x,
                row_y + 3.0,
                w - button_w - 6.0,
                &hit.title,
                palette::text(),
            );
            if browser.installed.contains(&index) || browser.installing == Some(index) {
                let status = if browser.installing == Some(index) {
                    tr("Installing...")
                } else {
                    tr("Installed")
                };
                draw_pack_text(
                    ui,
                    right_x + w - button_w,
                    row_y + 3.0,
                    button_w,
                    status,
                    palette::muted(),
                );
            } else if !browser.busy {
                draw_button(
                    ui,
                    hits,
                    ButtonId::InstallProfilePack(index),
                    right_x + w - button_w,
                    row_y,
                    button_w,
                    28.0,
                    Tone::Primary,
                    tr("Install"),
                );
            }
        }
        draw_page_dots(
            ui,
            hits,
            self.desktop.then_some(ButtonId::RegistryModsPrev),
            ButtonId::RegistryModsNext,
            right_x,
            catalog_end,
            bottom,
            w,
            page,
            self.dots_at(1, page),
            catalog_pages,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_registry_pane(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        profile_mods: &[ProfileMod],
        read_only: bool,
        added_id: Option<&str>,
        added_since: Instant,
        compact_v: bool,
        col_success: u32,
        col_danger: u32,
    ) {
        let px = x;
        let pw = w;
        let ultra_pane = h < 84.0;
        let mut py = y;

        let search = self.backend.mod_search();
        if !ultra_pane {
            if let Some(p) = ui.paint() {
                let title = tr("Mod Catalogue");
                let fit_title = truncate_to_fit(p, Face::SemiBold, 13.5, title, pw);
                p.text_line(
                    Face::SemiBold,
                    13.5,
                    20.0,
                    px,
                    py,
                    palette::text(),
                    &fit_title,
                );
                if let ModSearch::Done(results) = &search {
                    let count = format!("({})", results.len());
                    let tw = p.measure(Face::SemiBold, 13.5, &fit_title);
                    let cw = p.measure(Face::Mono, 11.0, &count);
                    if tw + 6.0 + cw <= pw {
                        p.text_line(
                            Face::Mono,
                            11.0,
                            20.0,
                            px + tw + 6.0,
                            py,
                            palette::muted(),
                            &count,
                        );
                    }
                }
            }
            py += 22.0;
        }

        let search_btn_w = 56.0;
        let search_h = if self.catalog_open {
            42.0
        } else if compact_v || ultra_pane {
            30.0
        } else {
            32.0
        };
        draw_input_box(
            ui,
            hits,
            ButtonId::FocusModSearch,
            px,
            py,
            pw - search_btn_w - 6.0,
            search_h,
            if self.mod_search_query.is_empty() && !self.mod_search_focused {
                tr("Search mods")
            } else {
                ""
            },
            &self.mod_search_query,
            false,
            self.mod_search_focused,
        );
        draw_button(
            ui,
            hits,
            ButtonId::SubmitModSearch,
            px + pw - search_btn_w,
            py,
            search_btn_w,
            search_h,
            Tone::Secondary,
            if matches!(&search, ModSearch::Failed(_)) {
                tr("Retry")
            } else {
                tr("Find")
            },
        );
        py += search_h + 6.0;

        if py + 28.0 > y + h {
            return;
        }
        match search {
            ModSearch::Idle | ModSearch::Searching => {
                draw_pack_text(
                    ui,
                    px,
                    py + 6.0,
                    pw,
                    tr("Searching the catalogue..."),
                    palette::muted(),
                );
            }
            ModSearch::Failed(err) => {
                draw_pack_text(
                    ui,
                    px,
                    py + 6.0,
                    pw,
                    tr("Mod catalogue unavailable."),
                    col_danger,
                );
                if let Some(p) = ui.paint() {
                    let reason = err
                        .split_once(": status ")
                        .map_or_else(|| tr(&err), |(_, status)| status);
                    for (i, line) in wrap_lines(p, Face::Regular, ui_theme::small(), reason, pw)
                        .iter()
                        .take(((y + h - py - 28.0) / 16.0).floor().max(0.0) as usize)
                        .enumerate()
                    {
                        p.text_line(
                            Face::Regular,
                            ui_theme::small(),
                            16.0,
                            px,
                            py + 28.0 + i as f32 * 16.0,
                            palette::muted(),
                            line,
                        );
                    }
                }
            }
            ModSearch::Done(results) => {
                if results.is_empty() {
                    let text = self.backend.search_game_without_mods().map_or_else(
                        || tr("No mods matched.").to_owned(),
                        |game| trf("No mods for {game} yet.", &[("game", &game)]),
                    );
                    draw_pack_text(
                        ui,
                        px,
                        py + 6.0,
                        pw,
                        &text,
                        palette::muted(),
                    );
                    return;
                }
                let row_h: f32 = if self.catalog_open {
                    58.0
                } else if compact_v {
                    40.0
                } else {
                    48.0
                };
                let bottom_limit = y + h - 8.0;
                let total_space = (bottom_limit - py).max(0.0);
                if total_space < row_h {
                    return;
                }
                let (per_page, total_pages, rows_limit) = pages(results.len(), py, y + h, row_h);
                self.mod_pages.set([self.mod_pages.get()[0], total_pages]);
                let page = self.mod_registry_page.min(total_pages - 1);
                let shown = self.dots_at(1, page);
                let start = page * per_page;
                let end = (start + per_page).min(results.len());

                for (i, m) in results.iter().enumerate().skip(start).take(end - start) {
                    if py + row_h > rows_limit + 0.5 {
                        break;
                    }
                    let already = profile_mods.iter().any(|pm| pm.info.id == m.id);
                    let row_hit = HitRect {
                        id: ButtonId::OpenRegistryModDetails(i),
                        x: px,
                        y: py,
                        w: (pw - if already || read_only { 0.0 } else { 72.0 }).max(0.0),
                        h: row_h,
                    };
                    hits.push(row_hit);
                    if let Some(p) = ui.paint() {
                        if row_hit.contains(p.cursor) {
                            p.rounded(
                                px,
                                py + 1.0,
                                pw,
                                (row_h - 2.0).max(0.0),
                                8.0,
                                palette::surface_hover(),
                            );
                        }
                        p.rounded(px, py + row_h - 1.0, pw, 1.0, 0.0, palette::border_subtle());
                        let offset = if self.catalog_open {
                            super::pack_catalog::draw_catalogue_tile(p, (px + 6.0, py + 7.0, 40.0),
                                &m.name, self.registry_art(&m.id), false, 3.0, 6.0);
                            56.0
                        } else {
                            10.0
                        };
                        let max_nw = (pw - offset - if read_only { 10.0 } else { 72.0 }).max(46.0);
                        let fit_n = truncate_to_fit(p, Face::Medium, 14.0, &m.name, max_nw);
                        p.text_line(
                            Face::Medium,
                            14.0,
                            18.0,
                            px + offset,
                            py + if compact_v { 3.0 } else { 6.0 },
                            palette::text(),
                            &fit_n,
                        );
                        let sub = format!("{}  ·  {}", format_size(m.size), m.description);
                        let fit_s = truncate_to_fit(p, Face::Regular, 11.0, &sub, max_nw);
                        p.text_line(
                            Face::Regular,
                            11.0,
                            16.0,
                            px + offset,
                            py + if compact_v { 22.0 } else { 26.0 },
                            palette::muted(),
                            &fit_s,
                        );
                    }
                    if already {
                        let added_start = super::motion::mark(ui);
                        if let Some(p) = ui.paint() {
                            let added_lbl = tr("Added");
                            let aw = p.measure(Face::SemiBold, 11.0, added_lbl);
                            let check_sz = 12.0;
                            let text_x = px + pw - 8.0 - aw;
                            let check_cx = text_x - 4.0 - check_sz * 0.5;
                            draw_icon_check(p, check_cx, py + row_h * 0.5, check_sz, col_success);
                            p.text_line(
                                Face::SemiBold,
                                11.0,
                                row_h,
                                text_x,
                                py,
                                col_success,
                                added_lbl,
                            );
                        }
                        if added_id == Some(m.id.as_str()) {
                            let shown = self.motion.ease(added_since, 0.0, 0.32);
                            super::motion::shape(ui, added_start, shown, 0.0, 0.0, 1.0, 0.0, 0.0);
                        }
                    } else if !read_only {
                        draw_button(
                            ui,
                            hits,
                            ButtonId::AddRegistryMod(i),
                            px + pw - 66.0,
                            py + ((row_h - if self.catalog_open { 36.0 } else { 26.0 }) * 0.5)
                                .round(),
                            60.0,
                            if self.catalog_open { 36.0 } else { 26.0 },
                            Tone::Primary,
                            tr("+ Add"),
                        );
                    }
                    py += row_h;
                }

                draw_page_dots(
                    ui,
                    hits,
                    self.desktop.then_some(ButtonId::RegistryModsPrev),
                    ButtonId::RegistryModsNext,
                    px,
                    rows_limit,
                    y + h,
                    pw,
                    page,
                    shown,
                    total_pages,
                );
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
fn draw_pack_text(ui: &mut Canvas<'_, '_>, x: f32, y: f32, w: f32, text: &str, ink: u32) {
    if let Some(p) = ui.paint() {
        let size = ui_theme::small();
        let text = truncate_to_fit(p, Face::Regular, size, text, w);
        p.text_line(Face::Regular, size, 22.0, x, y, ink, &text);
    }
}

/// A profile's id as a number, so a change of profile can be told apart from a frame to the next.
#[cfg(not(target_os = "android"))]
fn tab_key(pid: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    pid.hash(&mut hasher);
    hasher.finish()
}

/// The page dots' strip at the bottom of a list that doesn't fit.
const DOTS_H: f32 = 16.0;

/// A list of `count` rows of `row_h` from `top` down to its pane's `bottom`: how many rows a
/// page shows, how many pages, and where the rows end. One that doesn't fit keeps the pane's
/// last [`DOTS_H`] for its page dots, when it has the room.
pub(super) fn pages(count: usize, top: f32, bottom: f32, row_h: f32) -> (usize, usize, f32) {
    let fits = |end: f32| (((end - top) / row_h).floor() as usize).max(1);
    let mut end = bottom - 8.0;
    if count > fits(end) && bottom - DOTS_H - top >= row_h {
        end = bottom - DOTS_H;
    }
    let per_page = fits(end);
    (per_page, count.max(1).div_ceil(per_page), end)
}

/// At most this many page dots show; past it the row pans.
const MAX_DOTS: usize = 5;
/// How long the dots take to pan to a page turned to.
pub(super) const DOTS_SECS: f32 = 0.22;

/// The page dots of `pages` pages with the row at `shown` (a page, or between two while it
/// pans): each dot's page, its place in the row (0 to 4, fractions while panning), its size (1
/// whole; the row's end dots shrink while more pages lie past them) and how lit it is.
pub(super) fn dot_row(shown: f32, pages: usize) -> Vec<(usize, f32, f32, f32)> {
    let span = pages.min(MAX_DOTS) as f32;
    let past = pages as f32 - span;
    // The row keeps the page shown in its middle, between its ends.
    let start = (shown - (span - 1.0) * 0.5).clamp(0.0, past);
    let (more_left, more_right) = (start.min(1.0), (past - start).clamp(0.0, 1.0));
    // A dot `d` places from a row end that has more past it: half size at the end, gone past it.
    let size = |d: f32, more: f32| 1.0 - more * (1.0 - (0.5 + 0.5 * d).clamp(0.0, 1.0));
    (0..pages)
        .filter_map(|i| {
            let at = i as f32 - start;
            let s = size(at, more_left).min(size(span - 1.0 - at, more_right));
            let lit = (1.0 - (i as f32 - shown).abs()).max(0.0);
            (at > -1.0 && at < span && s > 0.05).then_some((i, at, s, lit))
        })
        .collect()
}

/// Under a list of more than one page, between the rows' `end` and the pane's `bottom`: up to
/// five dots, the page shown lit ([`dot_row`], at `shown`). On a phone a swipe turns pages and
/// tapping the dots advances; on a PC (`desktop_prev` is `Some`), Prev/Next chevrons sit beside the
/// dots and dim when at either end.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_page_dots(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    desktop_prev: Option<ButtonId>,
    id: ButtonId,
    x: f32,
    end: f32,
    bottom: f32,
    w: f32,
    page: usize,
    shown: f32,
    pages: usize,
) {
    if pages < 2 || bottom - end < DOTS_H - 0.5 {
        return;
    }
    let y = bottom - DOTS_H;
    let (dot, step) = (6.0, 14.0);
    let span = pages.min(MAX_DOTS) as f32;
    let left = x + (w - (span - 1.0) * step) * 0.5;
    let mid = y + DOTS_H * 0.5;

    let arrow_w = 24.0;
    let arrow_gap = 10.0;
    let dots_left = left - dot * 0.5;
    let dots_right = left + (span - 1.0) * step + dot * 0.5;
    let prev_hit = desktop_prev.map(|prev_id| HitRect {
        id: prev_id,
        x: (dots_left - arrow_gap - arrow_w).max(x),
        y,
        w: arrow_w,
        h: DOTS_H,
    });
    let next_hit = HitRect {
        id,
        x: (dots_right + arrow_gap).min(x + w - arrow_w),
        y,
        w: arrow_w,
        h: DOTS_H,
    };
    let can_prev = page > 0;
    let can_next = page + 1 < pages;

    let dots_hit = HitRect {
        id,
        x,
        y,
        w,
        h: DOTS_H,
    };
    if let Some(prev_hit) = prev_hit {
        if can_prev {
            hits.push(prev_hit);
        }
        if can_next {
            hits.push(next_hit);
        }
    } else {
        hits.push(dots_hit);
    }

    let Some(p) = ui.paint() else { return };
    if let Some(prev_hit) = prev_hit {
        for (hit, enabled, is_left) in [(prev_hit, can_prev, true), (next_hit, can_next, false)] {
            let hovered = enabled && hit.contains(p.cursor);
            if hovered {
                p.rounded(hit.x, hit.y, hit.w, hit.h, 5.0, palette::surface_hover());
                p.border(hit.x, hit.y, hit.w, hit.h, 5.0, palette::border_subtle());
            }
            let col = if hovered {
                palette::accent_star()
            } else if enabled {
                palette::text()
            } else {
                color::with_alpha(palette::muted(), 0.28)
            };
            draw_icon_chevron_x(p, hit.x + hit.w * 0.5, mid, 9.0, col, is_left);
        }
    } else if dots_hit.contains(p.cursor) {
        p.rounded(x, y, w, DOTS_H, 5.0, palette::surface_hover());
    }
    for (_, at, size, lit) in dot_row(shown, pages) {
        let (d, cx) = (dot * size, left + at * step);
        let dim = color::with_alpha(palette::muted(), 0.45);
        p.rounded(cx - d * 0.5, mid - d * 0.5, d, d, d * 0.5, dim);
        if lit > 0.0 {
            let col = color::with_alpha(palette::text(), lit);
            p.rounded(cx - d * 0.5, mid - d * 0.5, d, d, d * 0.5, col);
        }
    }
}

/// Vanilla's explanation and "Create Modded Profile" button, centered in `(x, y, w, rem_h)`
/// (either across the full page when no built-in mods exist, or in the right pane beside them).
#[cfg(not(target_os = "android"))]
pub(super) fn draw_vanilla_note(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    x: f32,
    y: f32,
    w: f32,
    rem_h: f32,
    compact_v: bool,
    create: ButtonId,
) {
    let center_x = x + w * 0.5;
    let badge_sz = if compact_v { 44.0 } else { 58.0 };
    let sub = tr("Mods go in their own profiles, so Vanilla worlds stay untouched.");
    let sub_max = (w - 24.0).clamp(120.0, 460.0);
    let mut sub_lines: Vec<String> =
        wrap_lines(ui.ro(), Face::Regular, ui_theme::small(), sub, sub_max)
            .into_iter()
            .take(2)
            .collect();
    let cta_w = 216.0_f32.min((w - 16.0).max(120.0));
    let cta_h = if compact_v { 38.0 } else { 44.0 };
    let badge_gap = if compact_v { 10.0 } else { 18.0 };
    let [badge_h, sub_h, heading_h] = fit_note(
        rem_h - 20.0 - 14.0 - cta_h,
        [
            badge_sz + badge_gap,
            sub_lines.len() as f32 * 18.0,
            if compact_v { 24.0 } else { 30.0 },
        ],
    );
    if sub_h == 0.0 {
        sub_lines.clear();
    }
    let text_h = badge_h + heading_h + sub_h;
    let block_h = text_h + 14.0 + cta_h;
    let mut ey = y + ((rem_h - block_h) * 0.5).max(4.0).round();
    let cta_y = (ey + text_h + 14.0).min((y + rem_h - cta_h - 10.0).max(y));

    if let Some(p) = ui.paint() {
        if badge_h > 0.0 {
            draw_icon_box(
                p,
                center_x,
                ey + badge_sz * 0.5,
                badge_sz * 0.46,
                palette::muted(),
            );
        }
        ey += badge_h;

        if heading_h > 0.0 {
            let heading = truncate_to_fit(
                p,
                Face::SemiBold,
                if compact_v { 17.0 } else { 19.0 },
                tr("Vanilla plays without mods"),
                (w - 12.0).max(80.0),
            );
            let h_sz = if compact_v { 17.0 } else { 19.0 };
            let hw = p.measure(Face::SemiBold, h_sz, &heading);
            p.text_line(
                Face::SemiBold,
                h_sz,
                24.0,
                (center_x - hw * 0.5).round(),
                ey,
                palette::text(),
                &heading,
            );
        }
        ey += heading_h;

        for (li, line) in sub_lines.iter().enumerate() {
            let lw = p.measure(Face::Regular, ui_theme::small(), line);
            p.text_line(
                Face::Regular,
                ui_theme::small(),
                18.0,
                (center_x - lw * 0.5).round(),
                ey + li as f32 * 18.0,
                palette::muted(),
                line,
            );
        }
    }
    draw_button(
        ui,
        hits,
        create,
        (center_x - cta_w * 0.5).round(),
        cta_y,
        cta_w,
        cta_h,
        Tone::Primary,
        tr("Create Modded Profile"),
    );
}

/// Draws `text` wrapped up to `max_lines` (truncating any overflow with an ellipsis on the last
/// visible line) and returns the vertical height consumed including bottom spacing.
pub(super) fn draw_wrapped_status(
    ui: &mut Canvas<'_, '_>,
    x: f32,
    y: f32,
    w: f32,
    text: &str,
    ink: u32,
    max_lines: usize,
) -> f32 {
    if max_lines == 0 {
        return 0.0;
    }
    let size = ui_theme::small();
    let lines = wrap_lines(ui.ro(), Face::Regular, size, text, w);
    let shown: Vec<String> = if lines.len() <= max_lines {
        lines
    } else {
        let mut kept: Vec<String> = lines[..max_lines - 1].to_vec();
        let rest = lines[max_lines - 1..].join(" ");
        kept.push(truncate_to_fit(ui.ro(), Face::Regular, size, &rest, w));
        kept
    };
    if let Some(p) = ui.paint() {
        for (i, line) in shown.iter().enumerate() {
            p.text_line(Face::Regular, size, 16.0, x, y + i as f32 * 16.0, ink, line);
        }
    }
    shown.len() as f32 * 16.0 + 4.0
}

#[cfg(not(target_os = "android"))]
pub(super) fn pack_pane_headings(content: ProfileContent) -> (&'static str, &'static str) {
    match content {
        ProfileContent::Packs => ("Resource Packs", "Pack Catalogue"),
        ProfileContent::Shaders => ("Shader Packs", "Shader Catalogue"),
        ProfileContent::Mods => ("Profile Mods", "Mod Catalogue"),
        ProfileContent::Imported => ("Imported mods", "Import files"),
    }
}

#[cfg(not(target_os = "android"))]
pub(super) fn empty_pack_installed_label(content: ProfileContent) -> &'static str {
    match content {
        ProfileContent::Shaders => "No shader packs installed.",
        _ => "No packs installed.",
    }
}

#[cfg(not(target_os = "android"))]
pub(super) fn empty_pack_matched_label(content: ProfileContent) -> &'static str {
    match content {
        ProfileContent::Shaders => "No shader packs matched.",
        _ => "No packs matched.",
    }
}

/// Fit an empty state within `room`: on a short screen,
/// the badge goes first, then the explanation, then the heading.
#[cfg(not(target_os = "android"))]
pub(super) fn fit_note(room: f32, mut parts: [f32; 3]) -> [f32; 3] {
    let mut i = 0;
    while i < parts.len() && parts.iter().sum::<f32>() > room {
        parts[i] = 0.0;
        i += 1;
    }
    parts
}
