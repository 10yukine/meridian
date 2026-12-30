//! Stable, profile-scoped actions for Android portrait Detail. The legacy desktop and
//! landscape menus remain separate. Sharing previews a scoped poster before handing it to Android.

use std::cell::Cell;

use super::contour_icons::{self as contour, Icon};
use super::{
    Action, ButtonId, DesktopCommand, DesktopMenu, MobileLauncher, Profile, ProfileContent, Route,
    SafeInsets, Setup, VANILLA,
    phone_add::AddCommand,
    widgets::{self, Canvas, HitRect, palette, truncate_to_fit},
};
use crate::launcher_backend::i18n::tr;
use crate::ui_theme::{Face, Ui, color};

const TAP: f32 = 48.0;
const PLATE: u32 = 0x202020;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    ToolbarShare,
    Poster(super::phone_share::Command),
    Share,
    AddContent,
    Pin,
    Name,
    Cover,
    Delete,
    CreateProfile,
    Done,
}

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn hit(self, command: Command) -> HitRect {
        HitRect { id: ButtonId::PhoneDetail(command), x: self.x, y: self.y, w: self.w, h: self.h }
    }

    fn contains(self, (x, y): (f32, f32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

/// A stable underlay belongs to a sheet session. A keyboard probe, in contrast,
/// only belongs to one tap-to-edit interval within that session.
#[derive(Default)]
pub(super) struct NameState {
    session: u64,
    generation: u64,
    pub(super) focused: bool,
    obscured_px: u32,
    #[cfg(test)]
    pub(super) preview: bool,
}

impl NameState {
    pub(super) fn begin(&mut self) {
        self.session = self.session.wrapping_add(1);
        self.focused = false;
        self.obscured_px = 0;
    }

    pub(super) fn focus(&mut self) {
        // A new tap during Android's hidden-settle interval must invalidate old replies.
        if !self.focused || self.obscured_px == 0 {
            self.generation = self.generation.wrapping_add(1);
        }
        self.focused = true;
    }

    pub(super) fn read_only(&self) -> bool {
        #[cfg(test)]
        if self.preview { return true; }
        cfg!(all(target_os = "android", feature = "offline-qa"))
    }
}

struct NameLayout {
    top: f32,
    cancel: Rect,
    save: Rect,
    art: Option<Rect>,
    field: Option<Rect>,
    details: Option<Rect>,
    rows: Option<[Rect; 2]>,
}

impl NameLayout {
    fn new((w, h): (f32, f32), safe: SafeInsets, overlap: f32) -> Option<Self> {
        let width = (w - safe.left - safe.right).min(520.0);
        let left = safe.left + (w - safe.left - safe.right - width) * 0.5;
        let right = left + width;
        let edge = h - overlap.clamp(0.0, h);
        // The 15dp tail in the photo includes the gesture area. Do not subtract it
        // twice or carry a navigation inset up above the visible keyboard.
        let inset = if overlap > 0.0 { 0.0 } else { safe.bottom };
        let room = edge - safe.top;
        if width < 132.0 || room - inset < TAP { return None; }
        let tail = inset.max(15.0_f32.min((room - 118.0).max(0.0)));
        let content = (room - tail).min(395.0);
        let top = edge - tail - content;
        let gutter = if width < 300.0 { 8.0 } else { 14.0 };
        let x = left + gutter;
        let end = right - gutter - 3.0;
        // Full-height: 114dp heading, 140dp edit block and two 62dp actions.
        // Compress spacing first. Omit secondary actions before clipping a hit.
        let rows = (content >= 260.0).then(|| {
            let rh = ((content - 164.0) * 0.5).clamp(TAP, 62.0);
            let last = Rect { x, y: top + content - rh, w: end - x, h: rh };
            [Rect { y: last.y - rh, ..last }, last]
        });
        let body_end = rows.map_or(top + content, |r| r[0].y);
        let heading = (body_end - top - 157.0).clamp(54.0, 114.0);
        let tap_y = top + (heading * 0.5 - 4.0 - TAP * 0.5).max(0.0);
        let action_w = ((width - 2.0 * gutter) * 0.32).clamp(TAP, 80.0);
        let cancel = Rect { x, y: tap_y, w: action_w, h: TAP };
        let save = Rect { x: right - gutter - action_w, ..cancel };
        let y = top + heading;
        let size = (width * 0.294).round().min(122.0).min(body_end - y - 4.0);
        let art = (size >= 62.0 && end - x - size >= 145.0)
            .then_some(Rect { x, y, w: size, h: size });
        let tx = art.map_or(x, |r| r.x + r.w + 18.0);
        let field = (y + 42.5 <= body_end).then_some(Rect { x: tx, y: y - 5.5, w: end - tx, h: TAP });
        let detail_y = y + if body_end - y < 80.0 { 44.0 } else { 54.0 };
        let details = (body_end - detail_y >= 18.0).then_some(Rect {
            x: tx, y: detail_y, w: end - tx, h: (body_end - detail_y).min(86.0),
        });
        Some(Self { top, cancel, save, art, field, details, rows })
    }
}

fn desktop_hit(r: Rect, command: DesktopCommand) -> HitRect {
    HitRect { id: ButtonId::Desktop(command), x: r.x, y: r.y, w: r.w, h: r.h }
}

fn name_field(p: &mut Ui, r: Rect, name: &str, focused: bool) {
    p.rounded(r.x, r.y + 5.5, r.w, 37.0, 4.0, color::hex(0x363636, 255));
    let room = r.w - 21.0;
    let mut text = name;
    // The launcher edits at the end. Keep that end (and the caret) on screen
    // even for a 32-character name containing multibyte glyphs.
    if focused {
        while !text.is_empty() && p.measure(Face::Regular, 17.0, text) > room {
            text = &text[text.chars().next().unwrap().len_utf8()..];
        }
        let cx = r.x + 10.0 + p.measure(Face::Regular, 17.0, text);
        p.rounded(cx, r.y + 13.0, 1.5, 22.0, 0.0, palette::accent());
    }
    let placeholder = name.is_empty() && !focused;
    let text = if placeholder { tr("Profile name") } else { text };
    let fit = truncate_to_fit(p, Face::Regular, 17.0, text, room);
    let ink = if placeholder { palette::value() } else { palette::text() };
    p.text_line(Face::Regular, 17.0, r.h, r.x + 9.0, r.y, ink, &fit);
}

fn name_details(p: &mut Ui, r: Rect, profile: &Profile, error: Option<&str>) {
    // The backend exposes a description, but no description setter. Show actual
    // profile information as a quieter read-only block, never a second text input.
    let tall = r.h >= 60.0;
    let pad = if tall { 9.0 } else { 0.0 };
    let w = r.w - pad * 2.0;
    let x = r.x + pad;
    let mut y = r.y + pad;
    if tall {
        p.rounded(r.x, r.y, r.w, r.h, 4.0, color::hex(0x2b2b2b, 255));
    }
    if error.is_none() && tall {
        let mods = widgets::count_label(profile.mods, tr("mod"), tr("mods"));
        let worlds = widgets::count_label(profile.worlds, tr("world"), tr("worlds"));
        let stats = format!("{mods} · {worlds}");
        let fit = truncate_to_fit(p, Face::Medium, 14.0, &stats, w);
        p.text_line(Face::Medium, 14.0, 20.0, x, y, palette::body(), &fit);
        y += 22.0;
    }
    let ink = if error.is_some() { color::hex(0xff9ba6, 255) } else { palette::value() };
    let text = error.unwrap_or(&profile.description);
    for line in widgets::wrap_lines(p, Face::Regular, 14.0, text, w) {
        if y + 18.0 > r.y + r.h { break; }
        let fit = truncate_to_fit(p, Face::Regular, 14.0, &line, w);
        p.text_line(Face::Regular, 14.0, 18.0, x, y, ink, &fit);
        y += 19.0;
    }
}

#[derive(Clone)]
enum Drag {
    Rows,
    Grip { vertical: Option<bool>, distance: f32 },
}

#[derive(Clone)]
pub(super) struct Sheet {
    pub(super) profile_id: String,
    pub(super) notice: bool,
    from_library: bool,
    pub(super) poster: super::profile_poster::Session,
    mod_count: usize,
    offset: Cell<f32>,
    list: Cell<Option<(Rect, f32)>>,
    grip: Cell<Option<Rect>>,
    drag: Option<Drag>,
}

impl Sheet {
    fn new(profile_id: String, notice: bool) -> Self {
        Self {
            profile_id,
            notice,
            from_library: false,
            poster: Default::default(),
            mod_count: 0,
            offset: Cell::new(0.0),
            list: Cell::new(None),
            grip: Cell::new(None),
            drag: None,
        }
    }

    pub(super) fn drag_from(&mut self, at: (f32, f32)) {
        self.drag = if self.grip.get().is_some_and(|rect| rect.contains(at)) {
            Some(Drag::Grip { vertical: None, distance: 0.0 })
        } else if self.on_rows(at) {
            Some(Drag::Rows)
        } else {
            None
        };
    }

    fn on_rows(&self, at: (f32, f32)) -> bool {
        self.list.get().is_some_and(|(rect, limit)| limit > 0.0 && rect.contains(at))
    }

    fn scroll(&self, dy: f32) {
        if let Some((_, limit)) = self.list.get() {
            self.offset.set((self.offset.get() - dy).clamp(0.0, limit));
        }
    }

    pub(super) fn wheel(&self, at: (f32, f32), dy: f32) {
        if self.on_rows(at) {
            self.scroll(dy);
        }
    }

    pub(super) fn drag(&mut self, dx: f32, dy: f32) -> bool {
        match &mut self.drag {
            Some(Drag::Rows) => self.scroll(dy),
            Some(Drag::Grip { vertical, distance }) if dx != 0.0 || dy != 0.0 => {
                if *vertical.get_or_insert(dy.abs() > dx.abs()) {
                    *distance = (*distance + dy).max(0.0);
                    return *distance >= TAP;
                }
            }
            _ => {}
        }
        false
    }
}

fn options(profile: &Profile, pinned: bool, preparing: bool) -> Vec<(Command, &'static str)> {
    // A running preparation owns profile and filesystem mutations, not sharing.
    if preparing { return vec![(Command::Share, tr("Share"))]; }
    let mut rows = vec![
        (Command::Share, tr("Share")),
        (Command::AddContent, tr("+ Add content").trim_start_matches('+').trim_start()),
        (Command::Pin, if pinned { tr("Unpin profile") } else { tr("Pin profile") }),
    ];
    if profile.id != VANILLA {
        rows.extend([
            (Command::Name, tr("Name")),
            (Command::Cover, tr("Cover art")),
            (Command::Delete, tr("Delete profile")),
        ]);
    }
    rows
}

pub(super) fn draw_share(p: &mut Ui, cx: f32, cy: f32, size: f32, ink: u32) {
    if contour::draw(p, Icon::Share, cx, cy, size, ink) { return; }
    widgets::tabler(
        p, cx, cy, size, &[
            "M6 9a3 3 0 1 0 0 6a3 3 0 1 0 0 -6",
            "M18 3a3 3 0 1 0 0 6a3 3 0 1 0 0 -6",
            "M18 15a3 3 0 1 0 0 6a3 3 0 1 0 0 -6",
            "M9 10.5l6-3 M9 13.5l6 3",
        ], ink,
    );
}

fn icon(p: &mut Ui, command: Command, cx: f32, cy: f32, ink: u32) {
    let contour = match command {
        Command::Cover => Some((Icon::Image, 27.0)),
        Command::Delete => Some((Icon::Delete, 26.0)),
        _ => None,
    };
    if let Some((icon, size)) = contour
        && super::contour_icons::draw(p, icon, cx, cy, size, ink) { return; }
    match command {
        Command::Share => draw_share(p, cx, cy, 25.0, ink),
        Command::AddContent | Command::CreateProfile => widgets::draw_icon_plus_ring(p, cx, cy, widgets::PHONE_ADD_RING_DP, ink),
        Command::Pin => widgets::draw_phone_pin(p, cx, cy, 22.0, ink),
        Command::Name => widgets::draw_icon_pencil(p, cx, cy, 25.0, ink),
        Command::Cover => widgets::tabler(p, cx, cy, 27.0, &[
            "M14 3 H5 A2 2 0 0 0 3 5 V19 A2 2 0 0 0 5 21 H19 A2 2 0 0 0 21 19 V10",
            "M9 16 L10 13 L18.5 4.5 L21 7 L12.5 15.5 Z",
            "M6.5 7 V11 M4.5 9 H8.5",
        ], ink),
        Command::Delete => widgets::tabler(p, cx, cy, 26.0, &[
            "M4 7 H20 M9 7 V4 H15 V7 M6 7 L7 20 H17 L18 7",
        ], ink),
        _ => {}
    }
}

impl MobileLauncher {
    fn portrait_detail_active(&self) -> bool {
        self.android_add_sheet_enabled()
            && self.route == Route::Home
            && self.profile_detail
            && self.running_since.is_none()
            && !self.is_onboarding(&self.backend.accounts())
    }

    pub(super) fn active_detail_for_sheet(&self, sheet_id: &str) -> Option<Profile> {
        if self.portrait_detail_active() && self.backend.selected_profile() == sheet_id {
            self.backend.profiles().into_iter().find(|p| p.id == sheet_id)
        } else {
            None
        }
    }

    pub(super) fn open_portrait_profile_options(&mut self, (w, h): (f32, f32)) -> bool {
        if w >= h
            || !self.portrait_detail_active()
            || self.library.menu.is_some()
        {
            return false;
        }
        let id = self.backend.selected_profile();
        if self.active_detail_for_sheet(&id).is_none() {
            return false;
        }
        self.library.menu = Some(DesktopMenu::PhoneDetail(Sheet::new(id, false)));
        true
    }

    #[cfg(any(test, target_os = "android"))]
    pub(super) fn open_phone_library_profile_options(&mut self, owner: String) {
        let mut sheet = Sheet::new(owner, false);
        sheet.from_library = true;
        self.library.menu = Some(DesktopMenu::PhoneDetail(sheet));
    }

    fn profile_for_phone_action_sheet(&self, sheet: &Sheet, w: f32, h: f32) -> Option<Profile> {
        if sheet.from_library {
            if !self.phone_library_context(w, h) || self.running_since.is_some()
                || self.is_onboarding(&self.backend.accounts())
            {
                return None;
            }
            self.backend.profiles().into_iter().find(|p| p.id == sheet.profile_id)
        } else {
            self.active_detail_for_sheet(&sheet.profile_id)
        }
    }

    fn profile_share_sheet(&self, id: String) -> Sheet {
        let mods = self.backend.mods(&id);
        let mut sheet = Sheet::new(id, true);
        sheet.mod_count = mods.iter().filter(|m| m.enabled && !m.builtin).count();
        sheet
    }

    pub(super) fn handle_phone_detail(&mut self, command: Command, (w, h): (f32, f32)) -> Option<Action> {
        if w >= h {
            return None;
        }
        if command == Command::ToolbarShare {
            if self.portrait_detail_active() && self.library.menu.is_none() && self.detail_add.is_none() {
                let id = self.backend.selected_profile();
                if self.active_detail_for_sheet(&id).is_some() {
                    self.library.menu = Some(DesktopMenu::PhoneDetail(self.profile_share_sheet(id)));
                }
            }
            return None;
        }
        let mut from_library = false;
        let profile = match &self.library.menu {
            Some(DesktopMenu::PhoneDetail(sheet)) => {
                from_library = sheet.from_library;
                let profile = self.profile_for_phone_action_sheet(sheet, w, h)?;
                if sheet.notice {
                    if let Command::Poster(c) = command {
                        return self.share_command(c, &sheet.poster, &sheet.profile_id, &profile.name, sheet.mod_count);
                    }
                    if command == Command::Done { self.library.menu = None; }
                    return None;
                }
                profile
            }
            Some(DesktopMenu::ProfileForm { id: Some(id), name, phone_detail: true, .. }) => {
                let profile = self.active_detail_for_sheet(id)?;
                // A stale tap or a shortcut must never abandon an unsaved draft.
                if id == VANILLA || (command != Command::Cover && *name != profile.name)
                    || !matches!(command, Command::Pin | Command::Cover | Command::Delete)
                    || (command == Command::Cover && !self.editable_profile_cover(id))
                {
                    return None;
                }
                profile
            }
            _ => return None,
        };
        let preparing = matches!(self.backend.setup(), Setup::Running(_));
        if !options(&profile, self.pinned(&profile.id), preparing).iter().any(|(id, _)| *id == command) {
            return None;
        }
        if self.phone_detail_name.read_only() && matches!(command, Command::Pin | Command::Delete) {
            if let Some(DesktopMenu::ProfileForm { error, .. }) = &mut self.library.menu {
                *error = Some(tr("Offline QA: profile changes are disabled.").to_owned());
            }
            return None;
        }
        if from_library && matches!(command, Command::Cover | Command::Name | Command::AddContent | Command::CreateProfile) {
            // Opening/dismissing the menu never selects. Only an explicit Detail-only
            // command may select its validated owner and enter that profile's Detail.
            if command == Command::Cover && !self.editable_profile_cover(&profile.id) {
                return None;
            }
            self.library.menu = None;
            if let Err(error) = self.backend.select_profile(&profile.id) {
                self.status_note = Some(error);
                return None;
            }
            self.open_player_detail();
            self.active_detail_for_sheet(&profile.id)?;
        }
        if command == Command::Cover {
            self.open_phone_cover();
            return None;
        }
        self.library.menu = None;
        match command {
            Command::Share => {
                let mut share = self.profile_share_sheet(profile.id);
                share.from_library = from_library;
                self.library.menu = Some(DesktopMenu::PhoneDetail(share));
            }
            Command::AddContent => {
                let kind = match self.profile_content {
                    ProfileContent::Imported => ProfileContent::Packs,
                    ProfileContent::Mods if self.backend.profile_kind(&profile.id).is_vanilla() => ProfileContent::Packs,
                    kind => kind,
                };
                return self.handle_detail_add(AddCommand::Open(kind));
            }
            Command::Pin => self.pin(&profile.id),
            Command::Name if profile.id != VANILLA => self.open_phone_detail_name(profile.id),
            Command::Delete if profile.id != VANILLA => {
                // Same confirmation state and existing Confirm/Cancel path, pinned to this id.
                self.confirm_remove_profile = Some((profile.id, profile.name));
            }
            _ => {}
        }
        None
    }

    #[doc(hidden)]
    pub fn android_profile_name_sheet_open(&self) -> bool {
        self.android_add_sheet_enabled() && matches!(self.library.menu,
            Some(DesktopMenu::ProfileForm { phone_detail: true, id: Some(_), .. }))
    }

    #[doc(hidden)]
    pub fn android_profile_name_ime_ticket(&self) -> Option<u64> {
        (self.android_profile_name_sheet_open() && self.phone_detail_name.focused)
            .then_some(self.phone_detail_name.generation)
    }

    #[doc(hidden)]
    pub fn release_android_profile_name_ime(&mut self) -> bool {
        if !self.android_profile_name_sheet_open() { return false; }
        std::mem::take(&mut self.phone_detail_name.focused)
    }

    // Both sheets need the original Detail behind them through a partial or full
    // platform resize. Their session keys must never alias, even when both start at 1.
    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn android_overlay_sheet_ticket(&self) -> Option<u64> {
        if self.android_profile_name_sheet_open() {
            Some(self.phone_detail_name.session.wrapping_mul(2) | 1)
        } else {
            self.android_add_sheet_ticket().map(|n| n.wrapping_mul(2))
        }
    }

    #[cfg(any(test, target_os = "android"))]
    #[doc(hidden)]
    pub fn set_android_overlay_ime_occlusion(&mut self, pixels: u32) -> bool {
        if self.android_profile_name_sheet_open() {
            std::mem::replace(&mut self.phone_detail_name.obscured_px, pixels) != pixels
        } else {
            self.set_android_add_ime_occlusion(pixels)
        }
    }

    pub(super) fn draw_phone_detail_name(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, id: &str, name: &str, error: Option<&str>,
        frame: Option<super::phone_sheet_motion::Frame<super::phone_sheet_motion::ProfileSheet>>,
    ) {
        let (w, h) = (ui.ro().w, ui.ro().h);
        let overlap = self.phone_detail_name.obscured_px as f32 / ui.ro().density;
        let Some(layout) = NameLayout::new((w, h), self.safe, overlap) else { return; };
        let Some(profile) = self.active_detail_for_sheet(id).filter(|p| p.id != VANILLA) else { return; };
        let y = layout.top;
        let actionable = frame.as_ref().is_none_or(|f| f.actionable());
        let shown = frame.map_or(1.0, |f| f.scrim);
        let slide = frame.map_or(0.0, |f| f.slide(h - y));
        self.library.menu_bounds.set(Some((0.0, y + slide, w, h - y)));
        let save = layout.save;
        let cancel = layout.cancel;
        let can_save = layout.field.is_some() && name.trim() != profile.name;
        let can_cover = w < h && self.editable_profile_cover(id) && !matches!(self.backend.setup(), Setup::Running(_));
        let can_leave = name == profile.name && can_cover;
        hits.push(desktop_hit(cancel, DesktopCommand::Dismiss));
        if can_save { hits.push(desktop_hit(save, DesktopCommand::SaveProfile)); }
        if let Some(field) = layout.field {
            hits.push(desktop_hit(field, DesktopCommand::FocusName));
        }
        if let Some(r) = layout.art.filter(|_| can_cover) { hits.push(r.hit(Command::Cover)); }
        if can_leave {
            if let Some([pin, delete]) = layout.rows {
                hits.push(pin.hit(Command::Pin));
                hits.push(delete.hit(Command::Delete));
            }
        }

        if !actionable { hits.clear(); }
        let Some(p) = ui.paint() else { return; };
        p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, (178.0 * shown).round() as u8));
        let start = p.batch.vertices.len();
        let plate = color::hex(PLATE, 255);
        p.rounded(0.0, y, w, h - y, 16.0, plate);
        p.rounded(0.0, y + 16.0, w, h - y - 16.0, 0.0, plate);
        let close = truncate_to_fit(p, Face::SemiBold, 14.0, tr("Cancel"), cancel.w - 4.0);
        p.text_line(Face::SemiBold, 14.0, TAP, cancel.x, cancel.y, palette::text(), &close);
        let center = (cancel.x + save.x + save.w) * 0.5;
        let title = truncate_to_fit(p, Face::SemiBold, 17.0, tr("Name & details"), save.x - cancel.x - cancel.w);
        let title_x = center - p.measure(Face::SemiBold, 17.0, &title) * 0.5;
        p.text_line(Face::SemiBold, 17.0, TAP, title_x, save.y, palette::text(), &title);
        if let Some(field) = layout.field {
            let label = truncate_to_fit(p, Face::SemiBold, 14.0, tr("Save"), save.w - 4.0);
            let sx = save.x + (save.w - p.measure(Face::SemiBold, 14.0, &label)) * 0.5;
            let ink = if can_save { palette::accent() } else { palette::mix(palette::accent(), plate, 0.4) };
            p.text_line(Face::SemiBold, 14.0, TAP, sx, save.y, ink, &label);
            name_field(p, field, name, self.phone_detail_name.focused);
        }
        if let Some(r) = layout.art {
            self.draw_album_cover(p, id, r.x, r.y, r.w);
            if can_cover {
                let (cx, cy) = (r.x + r.w - 28.0, r.y + r.h - 28.0);
                p.rounded(cx - 17.0, cy - 17.0, 34.0, 34.0, 17.0, color::hex(0x000000, 144));
                widgets::draw_icon_pencil(p, cx, cy, 20.0, palette::text());
            }
        }
        if let Some(r) = layout.details { name_details(p, r, &profile, error); }
        if let Some([pin, delete]) = layout.rows {
            let pin_label = if self.pinned(id) { tr("Unpin profile") } else { tr("Pin profile") };
            for (r, command, label) in [(pin, Command::Pin, pin_label), (delete, Command::Delete, tr("Delete profile"))] {
                let ink = if can_leave { palette::text() } else { palette::muted() };
                icon(p, command, r.x + 13.0, r.y + r.h * 0.5, palette::value());
                let text = truncate_to_fit(p, Face::Regular, 16.5, label, r.w - 36.0);
                p.text_line(Face::Regular, 16.5, r.h, r.x + 36.0, r.y, ink, &text);
            }
        }
        let end = p.batch.vertices.len();
        super::motion::shape_range(p, start..end, 1.0, 0.0, slide, 1.0, 0.0, 0.0, 0.0);
    }

    pub(super) fn draw_phone_detail_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, sheet: &Sheet,
        frame: Option<super::phone_sheet_motion::Frame<super::phone_sheet_motion::ProfileSheet>>,
    ) {
        sheet.list.set(None);
        sheet.grip.set(None);
        let (w, h) = (ui.ro().w, ui.ro().h);
        if w >= h {
            return;
        }
        let Some(profile) = self.profile_for_phone_action_sheet(sheet, w, h) else { return; };
        let safe = self.safe;
        let bottom = h - safe.bottom;
        let available = bottom - safe.top - 8.0;
        let gutter = if w >= 360.0 { 16.0 } else { 12.0 };
        let x = safe.left + gutter;
        let right = w - safe.right - gutter;
        if available < TAP + 24.0 || right - x < 2.0 * TAP {
            return;
        }

        if sheet.notice {
            let (shown, scrim, actionable) = frame.map_or((1.0, 1.0, true), |f| {
                (f.shown, f.scrim, f.actionable())
            });
            let y = self.draw_share_sheet(
                ui, hits, &sheet.poster, &sheet.profile_id, &profile.name, sheet.mod_count,
                (w, h, safe.left, safe.top, w - safe.left - safe.right, bottom), (shown, scrim, actionable),
                |c| ButtonId::PhoneDetail(if c == super::phone_share::Command::Close { Command::Done } else { Command::Poster(c) }),
            );
            self.library.menu_bounds.set(Some((0.0, y, w, h - y)));
            sheet.grip.set(actionable.then_some(Rect { x: 0.0, y, w, h: 24.0 }));
            return;
        }

        let rows = options(&profile, self.pinned(&profile.id), matches!(self.backend.setup(), Setup::Running(_)));
        let header = if available >= 434.0 { 105.0 } else if available >= 204.0 { 76.0 } else { 34.0 };
        let row_h = ((available - header - 8.0) / rows.len() as f32).floor().clamp(TAP, 61.0);
        let panel_h = (header + rows.len() as f32 * row_h + 8.0).min(available);
        let y = bottom - panel_h;
        let actionable = frame.as_ref().is_none_or(|f| f.actionable());
        let shown = frame.map_or(1.0, |f| f.scrim);
        let slide = frame.map_or(0.0, |f| f.slide(h - y));
        self.library.menu_bounds.set(Some((0.0, y + slide, w, h - y)));
        sheet.grip.set(actionable.then_some(Rect { x: 0.0, y, w, h: 24.0 }));

        if let Some(p) = ui.paint() {
            // Dim only: the painted Detail remains at its original positions and stays sharp.
            p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, (154.0 * shown).round() as u8));
        }
        let panel = super::motion::mark(ui);
        if let Some(p) = ui.paint() {
            let plate = color::hex(PLATE, 255);
            p.rounded(0.0, y, w, h - y, 20.0, plate);
            p.rounded(0.0, y + 20.0, w, h - y - 20.0, 0.0, plate);
            p.rounded(w * 0.5 - 19.0, y + 11.0, 38.0, 4.0, 2.0, color::hex(0xffffff, 72));
        }

        let top = y + header;
        let list_bottom = bottom - 8.0;
        let list_h = list_bottom - top;
        if list_h < TAP {
            super::motion::shape(ui, panel, 1.0, 0.0, slide, 1.0, 0.0, 0.0);
            return;
        }
        if let Some(p) = ui.paint() {
            if header >= 76.0 {
                let thumb = if header >= 100.0 { 52.0 } else { 40.0 };
                let ty = y + 22.0 + (header - 22.0 - thumb) * 0.5;
                self.draw_cover(p, &profile.id, x, ty, thumb);
                let tx = x + thumb + 13.0;
                let title = truncate_to_fit(p, Face::SemiBold, 16.0, &profile.name, right - tx);
                p.text_line(Face::SemiBold, 16.0, 25.0, tx, ty + (thumb - 43.0) * 0.5, palette::text(), &title);
                if let Some(account) = self.backend.account() {
                    let user = super::account_short(&account);
                    let author = crate::launcher_backend::i18n::trf("by {player}", &[("player", user)]);
                    let fit = truncate_to_fit(p, Face::Regular, 13.0, &author, right - tx);
                    p.text_line(Face::Regular, 13.0, 18.0, tx, ty + (thumb - 43.0) * 0.5 + 25.0, palette::value(), &fit);
                }
            }
            p.rounded(0.0, top - 1.0, w, 1.0, 0.0, color::hex(0x404040, 255));
        }

        let full = Rect { x, y: top, w: right - x, h: list_h };
        let max = (row_h * rows.len() as f32 - list_h).max(0.0);
        let offset = sheet.offset.get().clamp(0.0, max);
        sheet.offset.set(offset);
        sheet.list.set(actionable.then_some((full, max)));
        for (n, (command, label)) in rows.into_iter().enumerate() {
            let row_y = top + n as f32 * row_h - offset;
            let row_end = row_y + row_h;
            if row_end <= top || row_y >= list_bottom { continue; }
            let row = Rect { y: row_y, h: row_h, ..full }.hit(command);
            let fully_visible = row_y >= top - 0.01 && row_end <= list_bottom + 0.01;
            if let Some(p) = ui.paint() {
                let start = p.batch.vertices.len();
                if actionable && fully_visible && row.contains(p.cursor) {
                    p.rounded(row.x, row.y, row.w, row.h, 9.0, color::hex(0x303030, 255));
                }
                icon(p, command, x + 14.0, row_y + row_h * 0.5, palette::value());
                let tx = x + 40.0;
                let name = truncate_to_fit(p, Face::Regular, 16.5, label, right - tx);
                p.text_line(Face::Regular, 16.5, row_h, tx, row_y, palette::text(), &name);
                if !fully_visible {
                    let scale = p.density / p.batch.scale;
                    p.batch.clip_since(start, x * scale, top * scale, right * scale, list_bottom * scale);
                }
            }
            if actionable && fully_visible { hits.push(row); }
        }
        super::motion::shape(ui, panel, 1.0, 0.0, slide, 1.0, 0.0, 0.0);
    }
}

#[cfg(test)]
mod name_layout_tests {
    use super::*;

    #[test]
    fn whole_sheet_tracks_the_keyboard_edge_without_changing_its_internal_layout() {
        let safe = SafeInsets { left: 0.0, top: 28.0, right: 0.0, bottom: 10.0 };
        for (overlap, top) in [(0.0, 514.0), (382.0, 132.0), (0.0, 514.0)] {
            let l = NameLayout::new((416.0, 924.0), safe, overlap).unwrap();
            assert_eq!(l.top, top);
            assert_eq!((l.cancel.x, l.cancel.y + 24.0), (14.0, top + 53.0));
            assert_eq!((l.save.x + l.save.w * 0.5, l.save.y + 24.0), (362.0, top + 53.0));
            let art = l.art.unwrap();
            assert_eq!((art.x, art.y, art.w, art.h), (14.0, top + 114.0, 122.0, 122.0));
            let field = l.field.unwrap();
            assert_eq!((field.x, field.y + 5.5, field.w, field.h), (154.0, top + 114.0, 245.0, TAP));
            let details = l.details.unwrap();
            assert_eq!((details.x, details.y, details.h), (154.0, top + 168.0, 86.0));
            let [pin, delete] = l.rows.unwrap();
            assert_eq!((pin.y + pin.h * 0.5, delete.y + delete.h * 0.5), (top + 302.0, top + 364.0));
            assert_eq!(delete.y + delete.h + 15.0, 924.0 - overlap);
        }
    }

    #[test]
    fn compact_controls_are_safe_and_shrink_before_the_edit_hit_is_lost() {
        for width in [156.0, 260.0, 320.0, 416.0, 768.0] {
            for tail in [0.0, 10.0, 36.0] {
                let safe = SafeInsets { left: 8.0, top: 28.0, right: 15.0, bottom: tail };
                for height in 70..620 {
                    let Some(l) = NameLayout::new((width, height as f32), safe, 0.0) else { continue; };
                    let mut hits = vec![l.cancel];
                    if let Some(field) = l.field {
                        hits.extend([l.save, field]);
                    } else {
                        assert!(l.art.is_none() && l.rows.is_none());
                    }
                    hits.extend(l.art);
                    hits.extend(l.rows.into_iter().flatten());
                    for (n, r) in hits.iter().enumerate() {
                        assert!(r.w >= TAP && r.h >= TAP && r.y >= safe.top && r.x >= safe.left);
                        assert!(r.x + r.w <= width - safe.right + 0.01);
                        assert!(r.y + r.h <= height as f32 - tail + 0.01);
                        for b in &hits[n + 1..] {
                            assert!(r.x + r.w <= b.x || b.x + b.w <= r.x
                                || r.y + r.h <= b.y || b.y + b.h <= r.y);
                        }
                    }
                }
            }
        }
    }
}
