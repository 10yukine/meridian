//! Installed Android portrait album rows and their profile-scoped action sheet.
//! The sheet never selects a route or infers a mod owner from a fallback profile.

use std::cell::Cell;

use super::contour_icons::{self as contour, Icon};
use super::installed_row_metrics::InstalledRowMetrics;
use super::{
    ButtonId, DesktopMenu, MobileLauncher, Profile, ProfileContent, Route, Setup, VANILLA,
    phone_share::{IMPORTED_WARNING_RGB, unshared_local_mod},
    widgets::{self, Canvas, HitRect, Tone, draw_button, palette, truncate_to_fit},
};
use crate::launcher_backend::{ProfileMod, i18n::{tr, trf}};
use super::installed_pack_rows::{PackTarget, PackStamp};
use crate::ui_theme::{Face, Ui, color};

pub(super) const ROW: f32 = 70.0;
const TAP: f32 = 48.0;
const PLATE: u32 = 0x202020;
const RADIUS: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Open(usize),
    OpenDetails(usize),
    SetEnabled(bool),
    Details,
    AskRemove,
    CancelRemove,
    ConfirmRemove,
}

#[derive(Clone)]
pub(super) struct Target {
    owner: String,
    id: String,
}

#[derive(Clone)]
pub(super) struct Sheet {
    target: SheetTarget,
    pub(super) confirm: bool,
    top: Cell<Option<f32>>,
    grip_drag: Option<(Option<bool>, f32)>,
}

#[derive(Clone)]
enum SheetTarget {
    Mod(Target),
    Pack(PackTarget, Option<PackStamp>),
}

impl Sheet {
    fn new(target: Target) -> Self {
        Self { target: SheetTarget::Mod(target), confirm: false, top: Cell::new(None), grip_drag: None }
    }

    pub(super) fn remove_mod(owner: String, id: String) -> Self {
        Self { confirm: true, ..Self::new(Target { owner, id }) }
    }

    pub(super) fn new_pack(target: PackTarget, stamp: Option<PackStamp>) -> Self {
        Self { target: SheetTarget::Pack(target, stamp), confirm: stamp.is_some(), top: Cell::new(None), grip_drag: None }
    }

    pub(super) fn pack(&self) -> Option<(&PackTarget, Option<PackStamp>)> {
        match &self.target {
            SheetTarget::Pack(target, stamp) => Some((target, *stamp)),
            SheetTarget::Mod(_) => None,
        }
    }

    fn mod_target(&self) -> Option<&Target> {
        match &self.target {
            SheetTarget::Mod(target) => Some(target),
            SheetTarget::Pack(..) => None,
        }
    }

    pub(super) fn tapped_outside(&self, (_, y): (f32, f32)) -> bool {
        self.top.get().is_none_or(|top| y < top)
    }

    pub(super) fn drag_from(&mut self, (_, y): (f32, f32)) {
        self.grip_drag = self.top.get().filter(|top| (*top..*top + 30.0).contains(&y))
            .map(|_| (None, 0.0));
    }

    pub(super) fn drag(&mut self, dx: f32, dy: f32) -> bool {
        let Some((axis, distance)) = &mut self.grip_drag else { return false };
        if axis.is_none() && dx == 0.0 && dy == 0.0 {
            return false;
        }
        if *axis.get_or_insert(dy.abs() > dx.abs()) {
            *distance = (*distance + dy).max(0.0);
        }
        *distance >= TAP
    }
}

fn source(pm: &ProfileMod) -> String {
    if pm.builtin { tr("Built in").to_owned() }
    else if pm.local { tr("Local").to_owned() }
    else if pm.info.size > 0 { widgets::format_size(pm.info.size) }
    else { tr("Mod").to_owned() }
}

fn meta(pm: &ProfileMod) -> String {
    if pm.info.version.trim().is_empty() {
        source(pm)
    } else {
        format!("{} · {}", pm.info.version, source(pm))
    }
}

fn imported_mod_subtitle(p: &mut Ui<'_>, x: f32, y: f32, width: f32) {
    const HEIGHT: f32 = 19.0;
    const GAP: f32 = 4.0;
    const MARK: f32 = 12.0;
    let title = tr("Imported mod");
    let warning = tr("Not shared");
    let size = [13.0, 12.0, 11.0, 10.0]
        .into_iter()
        .find(|&size| {
            p.measure(Face::Regular, size, title)
                + p.measure(Face::Regular, size, warning)
                + GAP
                + MARK
                <= width
        })
        .unwrap_or(10.0);

    // If the row gets exceptionally narrow, shorten the source label before
    // touching the disclosure. The ordinary trailing controls keep their space.
    let warn_w = p.measure(Face::Regular, size, warning);
    let max_title = width - GAP - MARK - warn_w;
    let source = if p.measure(Face::Regular, size, title) <= max_title {
        title
    } else {
        tr("Imported")
    };
    let title = if p.measure(Face::Regular, size, source) <= max_title {
        source
    } else {
        ""
    };
    let title_advance = if title.is_empty() {
        0.0
    } else {
        p.text_line(Face::Regular, size, HEIGHT, x, y, palette::value(), title);
        p.measure(Face::Regular, size, title) + GAP
    };
    let mut remaining = width - title_advance;
    let mut start = x + title_advance;
    let amber = color::hex(IMPORTED_WARNING_RGB, 255);
    if remaining >= MARK + warn_w {
        let (cx, cy) = (start + 5.0, y + HEIGHT * 0.5);
        if !contour::draw(p, Icon::Warning, cx, cy, 12.0, amber) {
            widgets::tabler(
                p,
                cx,
                cy,
                11.0,
                &["M12 3 L22 20 H2 Z M12 9 V13 M12 16 V16.2"],
                amber,
            );
        }
        start += MARK;
        remaining -= MARK;
    }
    let warning = truncate_to_fit(p, Face::Regular, size, warning, remaining);
    p.text_line(Face::Regular, size, HEIGHT, start, y, amber, &warning);
}

fn hit(command: Command, x: f32, y: f32, w: f32, h: f32) -> HitRect {
    HitRect { id: ButtonId::PhoneModAction(command), x, y, w, h }
}

pub(super) const PHONE_MOD_ENABLED_RGB: u32 = 0x1ed760;

fn indicator(p: &mut Ui<'_>, cx: f32, cy: f32) {
    p.rounded(cx - 12.0, cy - 12.0, 24.0, 24.0, 12.0, color::hex(PHONE_MOD_ENABLED_RGB, 255));
    widgets::draw_icon_check(p, cx, cy, 14.0, palette::bg_outer());
}

fn option_icon(p: &mut Ui<'_>, command: Command, cx: f32, cy: f32, ink: u32) {
    let icon = match command {
        Command::SetEnabled(false) => Icon::RemoveRing,
        Command::SetEnabled(true) => Icon::Checked,
        Command::Details => Icon::Info,
        Command::AskRemove => Icon::Delete,
        _ => return,
    };
    if contour::draw(p, icon, cx, cy, 25.0, ink) { return; }
    let segs: &[&str] = match command {
        Command::SetEnabled(false) => &[
            "M8 12 H16",
            "M21 12 A9 9 0 0 1 12 21 A9 9 0 0 1 3 12 A9 9 0 0 1 12 3 A9 9 0 0 1 21 12",
        ],
        Command::SetEnabled(true) => &[
            "M8 12 L11 15 L16 10",
            "M21 12 A9 9 0 0 1 12 21 A9 9 0 0 1 3 12 A9 9 0 0 1 12 3 A9 9 0 0 1 21 12",
        ],
        Command::Details => &[
            "M12 11 V16 M12 8 H12.01",
            "M21 12 A9 9 0 0 1 12 21 A9 9 0 0 1 3 12 A9 9 0 0 1 12 3 A9 9 0 0 1 21 12",
        ],
        Command::AskRemove => &["M4 7 H20 M9 7 V4 H15 V7 M6 7 L7 20 H17 L18 7"],
        _ => return,
    };
    widgets::tabler(p, cx, cy, 25.0, segs, ink);
}

pub(super) struct ActionRow {
    id: ButtonId,
    icon: Command,
    label: &'static str,
}

impl ActionRow {
    fn mod_action(command: Command, label: &'static str) -> Self {
        Self { id: ButtonId::PhoneModAction(command), icon: command, label }
    }

    pub(super) fn remove(id: ButtonId) -> Self {
        Self { id, icon: Command::AskRemove, label: tr("Remove from profile") }
    }
}

/// Where the PC opens the menu of a row's button, clicked at `at`: below it and to its left.
pub(super) fn menu_below((x, y): (f32, f32)) -> (f32, f32) {
    (x - 216.0, y + 16.0)
}

impl MobileLauncher {
    pub(super) fn phone_installed_actions_open(&self) -> bool {
        matches!(self.library.menu, Some(DesktopMenu::PhoneInstalled(_)))
    }

    /// Where an installed mod has a menu: the phone's portrait rows, and the PC.
    pub(super) fn portrait_mod_rows(&self, w: f32, h: f32) -> bool {
        self.desktop || (w < h || self.phone_installed.is_some()) && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail
            && (self.profile_content == ProfileContent::Mods || self.phone_installed.is_some()
                || self.phone_detail_all.selected)
    }

    pub(super) fn portrait_pack_rows(&self, w: f32, h: f32) -> bool {
        self.desktop || (w < h || self.phone_installed.is_some()) && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail
            && (matches!(self.profile_content, ProfileContent::Packs | ProfileContent::Shaders)
                || self.phone_installed.is_some() || self.phone_detail_all.selected)
    }

    pub(super) fn phone_installed_sheet_allowed(&self, sheet: &Sheet, w: f32, h: f32) -> bool {
        if sheet.pack().is_some() { self.portrait_pack_rows(w, h) } else { self.portrait_mod_rows(w, h) }
    }

    fn resolve_phone_mod(&self, target: &Target) -> Option<(Profile, ProfileMod)> {
        if self.running_since.is_some() || self.is_onboarding(&self.backend.accounts())
            || target.owner == VANILLA || self.backend.selected_profile() != target.owner
            || self.backend.profile_kind(&target.owner).is_vanilla()
        {
            return None;
        }
        let profile = self.backend.profiles().into_iter().find(|p| p.id == target.owner)?;
        let mut candidates = self.backend.mods(&target.owner).into_iter().filter(|pm| pm.info.id == target.id);
        let pm = candidates.next()?;
        // A replacement may reorder the cache. Never act on an ambiguous result or stale index.
        candidates.next().is_none().then_some((profile, pm))
    }

    /// The menu button of a mod in a list on the PC.
    pub(super) fn mod_menu_button(&self, owner: &str, pm: &ProfileMod) -> ButtonId {
        let mut targets = self.phone_mod_targets.borrow_mut();
        targets.push(Target { owner: owner.to_owned(), id: pm.info.id.clone() });
        ButtonId::PhoneModAction(Command::Open(targets.len() - 1))
    }

    fn mod_actions_available(&self) -> bool {
        !self.file_busy && !matches!(self.backend.setup(), Setup::Running(_))
    }

    fn can_remove_profile_mod(pm: &ProfileMod) -> bool {
        // Shipped modules can only be switched off; an imported file is deleted with its entry.
        // Existing Store scope/hash checks stay in charge.
        !pm.builtin
    }

    pub(super) fn click_phone_mod_action(
        &mut self, id: Option<ButtonId>, at: (f32, f32), (w, h): (f32, f32),
    ) {
        if !self.portrait_mod_rows(w, h) {
            if self.phone_installed_actions_open() { self.library.menu = None; }
            return;
        }
        let Some(ButtonId::PhoneModAction(command)) = id else {
            if let Some(DesktopMenu::PhoneInstalled(sheet)) = &self.library.menu
                && sheet.tapped_outside(at)
            {
                self.library.menu = None;
            }
            return;
        };
        match command {
            Command::Open(i) | Command::OpenDetails(i) if self.library.menu.is_none() => {
                let Some(target) = self.phone_mod_targets.borrow().get(i).cloned() else { return };
                let Some((_, pm)) = self.resolve_phone_mod(&target) else { return };
                if matches!(command, Command::Open(_)) {
                    self.library.menu_anchor = menu_below(at);
                    if self.phone_installed.is_some() {
                        self.installed_search_focused = false;
                    }
                    self.library.menu = Some(DesktopMenu::PhoneInstalled(Sheet::new(target)));
                } else {
                    self.installed_search_focused = false;
                    self.mod_details = Some(pm.info);
                }
            }
            Command::Open(_) | Command::OpenDetails(_) => {}
            _ => {
                let Some(DesktopMenu::PhoneInstalled(sheet)) = &self.library.menu else { return };
                let Some(target) = sheet.mod_target().cloned() else { return };
                let confirm = sheet.confirm;
                let Some((_, pm)) = self.resolve_phone_mod(&target) else {
                    self.library.menu = None;
                    return;
                };
                let actions_allowed = self.mod_actions_available();
                let removable = Self::can_remove_profile_mod(&pm);
                match command {
                    Command::SetEnabled(enabled) if !confirm && actions_allowed && enabled != pm.enabled => {
                        self.library.menu = None;
                        self.mods_error = self.backend.set_mod_enabled(&target.owner, &target.id, enabled).err();
                    }
                    Command::Details if !confirm => {
                        self.library.menu = None;
                        self.installed_search_focused = false;
                        self.mod_details = Some(pm.info);
                    }
                    Command::AskRemove if !confirm && actions_allowed && removable => {
                        let mut next = Sheet::new(target);
                        next.confirm = true;
                        self.library.menu = Some(DesktopMenu::PhoneInstalled(next));
                    }
                    Command::CancelRemove if confirm && self.desktop => self.library.menu = None,
                    Command::CancelRemove if confirm => {
                        self.library.menu = Some(DesktopMenu::PhoneInstalled(Sheet::new(target)));
                    }
                    Command::ConfirmRemove if confirm && actions_allowed && removable => {
                        self.library.menu = None;
                        self.mods_error = self.backend.remove_mod(&target.owner, &target.id).err();
                    }
                    _ => {}
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_phone_profile_mod_row(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, y: f32, w: f32, h: f32, owner: &str, pm: &ProfileMod,
    ) {
        if w < 132.0 || h < TAP { return; }
        let slot = {
            let mut targets = self.phone_mod_targets.borrow_mut();
            let slot = targets.len();
            targets.push(Target { owner: owner.to_owned(), id: pm.info.id.clone() });
            slot
        };
        let action = hit(Command::Open(slot), x + w - TAP, y + (h - TAP) * 0.5, TAP, TAP);
        let details = hit(Command::OpenDetails(slot), x, y, w - TAP - 42.0, h);
        let show_imported_note = self.phone_installed.is_none() && ui.ro().w < ui.ro().h && unshared_local_mod(pm);
        if let Some(p) = ui.paint() {
            let InstalledRowMetrics { center_y: cy, art_size, art_y, text_x, title_y, subtitle_y } =
                InstalledRowMetrics::new(x, y, h);
            let text_w = (details.x + details.w - 4.0 - text_x).max(1.0);
            if details.contains(p.cursor) {
                p.rounded(details.x, y, details.w, h, 6.0, palette::surface_hover());
            }
            super::pack_catalog::draw_catalogue_tile(p, (x, art_y, art_size),
                &pm.info.name, self.profile_mod_art(pm), false, 5.0, 5.0);
            let name = truncate_to_fit(p, Face::Regular, 16.0, &pm.info.name, text_w);
            p.text_line(Face::Regular, 16.0, 24.0, text_x, title_y, palette::text(), &name);
            if show_imported_note {
                imported_mod_subtitle(p, text_x, subtitle_y, text_w);
            } else {
                let subtitle = truncate_to_fit(p, Face::Regular, 13.0, &meta(pm), text_w);
                p.text_line(Face::Regular, 13.0, 19.0, text_x, subtitle_y, palette::value(), &subtitle);
            }
            let cx = action.x + TAP * 0.5;
            if pm.enabled {
                indicator(p, cx - 52.0, cy);
            }
            if !contour::draw(p, Icon::MoreV, cx, cy, 24.0, palette::value()) {
                for d in [-6.0, 0.0, 6.0] {
                    p.rounded(cx - 1.5, cy + d - 1.5, 3.0, 3.0, 1.5, palette::value());
                }
            }
        }
        hits.push(details);
        hits.push(action);
    }

    pub(super) fn draw_phone_installed_action_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, sheet: &Sheet,
        frame: Option<super::phone_sheet_motion::Frame<super::phone_sheet_motion::ProfileSheet>>,
    ) {
        sheet.top.set(None);
        let (w, h) = (ui.ro().w, ui.ro().h);
        if !self.phone_installed_sheet_allowed(sheet, w, h) { return; }
        if let Some((target, stamp)) = sheet.pack() {
            self.draw_phone_pack_sheet(ui, hits, sheet, target, stamp, frame);
            return;
        }
        let Some((profile, pm)) = sheet.mod_target().and_then(|target| self.resolve_phone_mod(target)) else { return };
        let can_change = self.mod_actions_available();
        let can_remove = can_change && Self::can_remove_profile_mod(&pm);
        let rows = [
            can_change.then_some(ActionRow::mod_action(Command::SetEnabled(!pm.enabled),
                if pm.enabled { tr("Disable mod") } else { tr("Enable mod") })),
            Some(ActionRow::mod_action(Command::Details, tr("Mod details"))),
            can_remove.then_some(ActionRow::mod_action(Command::AskRemove, tr("Remove from profile"))),
        ];
        self.draw_phone_installed_sheet(ui, hits, sheet, frame,
            (&pm.info.name, &meta(&pm), self.profile_mod_art(&pm), &profile.name),
            &rows, (ButtonId::PhoneModAction(Command::CancelRemove),
                can_remove.then_some(ButtonId::PhoneModAction(Command::ConfirmRemove))));
    }

    /// One action sheet for installed mods, resource packs and shaders. Identity and
    /// allowed actions are resolved by each owner-scoped caller, not by this painter.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_phone_installed_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, sheet: &Sheet,
        frame: Option<super::phone_sheet_motion::Frame<super::phone_sheet_motion::ProfileSheet>>,
        (title, subtitle, artwork, profile_name): (&str, &str, super::pack_catalog::Thumb<'_>, &str),
        rows: &[Option<ActionRow>], (cancel, remove): (ButtonId, Option<ButtonId>),
    ) {
        if self.desktop {
            let rows: Vec<_> = rows.iter().flatten().map(|row| (row.label, Some(row.id))).collect();
            self.draw_installed_menu(ui, hits, sheet.confirm, (title, profile_name), &rows, (cancel, remove));
            return;
        }
        let (w, h) = (ui.ro().w, ui.ro().h);
        let count = rows.iter().flatten().count();
        let gutter = if w >= 360.0 { 16.0 } else { 14.0 };
        let x = self.safe.left + gutter;
        let right = w - self.safe.right - gutter;
        let bottom = h - self.safe.bottom;
        let available = bottom - self.safe.top - 8.0;
        let min_multi = count as f32 * TAP + 8.0;
        if available < min_multi + 32.0 || sheet.confirm && available < 156.0 || right - x < 120.0 {
            return;
        }
        let header = if available >= min_multi + 97.0 { 97.0 }
            else if available >= min_multi + 68.0 { 68.0 } else { 32.0 };
        let pitch = ((available - header - 8.0) / count.max(1) as f32).min(56.0);
        let panel_h = if sheet.confirm { 174.0_f32.min(available) } else { header + pitch * count as f32 + 8.0 };
        let y = bottom - panel_h;
        let actionable = frame.as_ref().is_none_or(|f| f.actionable());
        let shown = frame.map_or(1.0, |f| f.scrim);
        let slide = frame.map_or(0.0, |f| f.slide(h - y));
        sheet.top.set(Some(y + slide));
        if let Some(p) = ui.paint() {
            // Dim, never blur or transform the live album below the sheet.
            p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, (128.0 * shown).round() as u8));
        }
        let panel = super::motion::mark(ui);
        if let Some(p) = ui.paint() {
            let bg = color::hex(PLATE, 255);
            p.rounded(0.0, y, w, h - y, RADIUS, bg);
            p.rounded(0.0, y + RADIUS, w, h - y - RADIUS, 0.0, bg);
            p.rounded(w * 0.5 - 19.0, y + 11.0, 38.0, 4.0, 2.0, color::hex(0xffffff, 64));
        }
        if sheet.confirm {
            if let Some(p) = ui.paint() {
                let title = trf("Remove {mod}?", &[("mod", title)]);
                let caption = trf("Only from {profile}.", &[("profile", profile_name)]);
                // Centred over its two answers, like the question that deletes a profile.
                for (face, size, line_h, top, ink, text) in [
                    (Face::SemiBold, 20.0, 30.0, 30.0, palette::text(), &title),
                    (Face::Regular, 14.0, 23.0, 65.0, palette::value(), &caption),
                ] {
                    let text = truncate_to_fit(p, face, size, text, right - x);
                    let tw = p.measure(face, size, &text);
                    p.text_line(face, size, line_h, x + (right - x - tw) * 0.5, y + top, ink, &text);
                }
            }
            let span = (right - x - 8.0) * 0.5;
            let by = bottom - TAP - 12.0;
            draw_button(ui, hits, cancel,
                x, by, span, TAP, Tone::Plain, tr("Cancel"));
            if let Some(remove) = remove {
                draw_button(ui, hits, remove,
                    right - span, by, span, TAP, Tone::Delete, tr("Remove"));
            }
            super::motion::shape(ui, panel, 1.0, 0.0, slide, 1.0, 0.0, 0.0);
            if !actionable { hits.clear(); }
            return;
        }
        if let Some(p) = ui.paint() {
            if header >= 68.0 {
                let art = if header >= 97.0 { 48.0 } else { 38.0 };
                let top = y + (header + 22.0 - art) * 0.5;
                super::pack_catalog::draw_catalogue_tile(p, (x, top - 3.0, art),
                    title, artwork, false, 5.0, 5.0);
                let tx = x + art + 12.0;
                let name = truncate_to_fit(p, Face::SemiBold, 16.0, title, right - tx);
                let tag = truncate_to_fit(p, Face::Regular, 13.0, subtitle, right - tx);
                let text_y = top + (art - 44.0) * 0.5;
                p.text_line(Face::SemiBold, 16.0, 25.0, tx, text_y - 4.0, palette::text(), &name);
                p.text_line(Face::Regular, 13.0, 19.0, tx, text_y + 25.0, palette::value(), &tag);
            } else {
                let name = truncate_to_fit(p, Face::Medium, 13.0, title, right - x);
                p.text_line(Face::Medium, 13.0, 16.0, x, y + 15.0, palette::text(), &name);
            }
            p.rounded(0.0, y + header - 1.0, w, 1.0, 0.0, color::hex(0x404040, 255));
        }
        for (i, action) in rows.iter().flatten().enumerate() {
            let row = HitRect { id: action.id, x, y: y + header + i as f32 * pitch, w: right - x, h: pitch };
            if let Some(p) = ui.paint() {
                if actionable && row.contains(p.cursor) {
                    p.rounded(row.x, row.y, row.w, row.h, 8.0, color::hex(0x303030, 255));
                }
                let danger = color::hex(crate::menu_style::get().settings.danger, 255);
                let remove = action.icon == Command::AskRemove;
                option_icon(p, action.icon, x + 12.0, row.y + pitch * 0.5, if remove { danger } else { palette::value() });
                let tx = x + 36.0;
                let label = truncate_to_fit(p, Face::Regular, 16.0, action.label, right - tx);
                p.text_line(Face::Regular, 16.0, pitch, tx, row.y, if remove { danger } else { palette::text() }, &label);
            }
            if actionable { hits.push(row); }
        }
        super::motion::shape(ui, panel, 1.0, 0.0, slide, 1.0, 0.0, 0.0);
    }
}
