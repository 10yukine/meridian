//! Android profile creation shares a validated, origin-bound flow.
use std::cell::Cell;
use std::time::Instant;

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_segmented, palette, truncate_to_fit,
};
use super::{Action, ButtonId, MobileLauncher, Route, SafeInsets};
use crate::launcher_backend::{
    Profile, ProfileKind, Setup, VANILLA, engines, i18n::tr, valid_profile_name,
};
use crate::ui_theme::{Face, Ui, color};

use super::phone_create_grip::{Frame as GripFrame, Grip, Outcome as GripOutcome};

const TAP: f32 = 44.0;
const MAX_NAME: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Open, Close, Modded, Vanilla, FocusName, Confirm,
    /// The Minecraft version the new profile plays, for good.
    Game(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

impl Rect {
    fn hit(self, id: Command) -> HitRect {
        HitRect { id: ButtonId::PhoneProfileCreate(id), x: self.x, y: self.y, w: self.w, h: self.h }
    }
    fn contains(self, (x, y): (f32, f32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Origin {
    Profiles,
    VanillaDetail,
    ProfilePicker { route: Route, detail: bool },
    LegacyMods,
}

pub(super) enum Flow {
    Choices(Choices),
    Naming(Draft),
}

pub(super) struct Choices {
    origin: Origin,
    motion: super::phone_sheet_motion::State<()>,
    dismissing: bool,
    bounds: Cell<Option<Rect>>,
    grip: Grip,
}

pub(super) struct Draft {
    origin: Origin,
    ticket: u64,
    kind: ProfileKind,
    game: &'static str,
    name: String,
    focused: bool,
    failure: Option<String>,
    ime_measured: bool,
}

impl Flow {
    pub(super) fn choices(origin: Origin) -> Self {
        Self::Choices(Choices {
            origin, motion: Default::default(), dismissing: false,
            bounds: Cell::new(None), grip: Grip::default(),
        })
    }
    fn naming(origin: Origin, ticket: u64, kind: ProfileKind, game: &'static str) -> Self {
        Self::Naming(Draft {
            origin, ticket, kind, game, name: String::new(), focused: true, failure: None, ime_measured: false,
        })
    }
    pub(super) fn naming_page(&self) -> bool { matches!(self, Self::Naming(_)) }
    pub(super) fn tapped_outside(&self, at: (f32, f32)) -> bool {
        matches!(self, Self::Choices(choices)
            if !choices.grip.locked() && choices.bounds.get().is_some_and(|rect| !rect.contains(at)))
    }
    pub(super) fn start_grip(&mut self, at: (f32, f32)) {
        if let Self::Choices(choices) = self { choices.grip.start(at); }
    }
    pub(super) fn track_grip(&mut self, dx: f32, dy: f32) {
        if let Self::Choices(choices) = self { choices.grip.track(dx, dy); }
    }
    pub(super) fn finish_grip(&mut self, released: bool, animate: bool) -> bool {
        let Self::Choices(choices) = self else { return false; };
        choices.grip.finish(released, animate, super::phone_settings_sheet::TAP, Instant::now())
    }
    pub(super) fn defer_back_if_grip_held(&mut self) -> bool {
        let Self::Choices(choices) = self else { return false; };
        choices.grip.defer_back()
    }
    pub(super) fn grip_settling(&self) -> bool {
        matches!(self, Self::Choices(choices) if choices.grip.settling())
    }
    pub(super) fn animating(&self, now: Instant, animate: bool) -> bool {
        matches!(self, Self::Choices(choices) if choices.motion.animating(now, animate))
    }
    pub(super) fn dismiss(&mut self, animate: bool) -> bool {
        let Self::Choices(choices) = self else { return false; };
        if choices.dismissing { return true; }
        choices.dismissing = choices.motion.frame(None, Instant::now(), animate).is_some();
        choices.dismissing
    }
    pub(super) fn wants_text(&self) -> bool {
        matches!(self, Self::Naming(draft) if draft.focused)
    }
    pub(super) fn type_text(&mut self, text: &str) {
        let Self::Naming(draft) = self else { return; };
        if !draft.focused { return; }
        let mut len = draft.name.chars().count();
        for c in text.chars() {
            if matches!(c, '\r' | '\n') {
                // IME Done / Enter ends editing, never creates.
                draft.focused = false;
                return;
            }
            if len < MAX_NAME && !c.is_control() {
                draft.name.push(c);
                len += 1;
                draft.failure = None;
            }
        }
    }
    pub(super) fn backspace(&mut self) {
        if let Self::Naming(draft) = self
            && draft.focused && draft.name.pop().is_some()
        {
            draft.failure = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InvalidName { Empty, Invalid, Reserved, Duplicate, Busy }

impl InvalidName {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Empty => tr("Choose a name for your profile."),
            Self::Invalid => tr("Use 1 to 32 characters for the profile name."),
            Self::Reserved => tr("Vanilla is already built in."),
            Self::Duplicate => tr("That profile name is already taken."),
            Self::Busy => tr("Wait for setup to finish."),
        }
    }
}

pub(super) fn validated_name<'a>(raw: &'a str, profiles: &[Profile], setup: &Setup) -> Result<&'a str, InvalidName> {
    let name = raw.trim();
    if name.is_empty() { return Err(InvalidName::Empty); }
    if !valid_profile_name(name) { return Err(InvalidName::Invalid); }
    if name.eq_ignore_ascii_case("Vanilla") || name.eq_ignore_ascii_case(tr("Vanilla")) {
        return Err(InvalidName::Reserved);
    }
    if profiles.iter().any(|p| p.name.eq_ignore_ascii_case(name)) {
        return Err(InvalidName::Duplicate);
    }
    if matches!(setup, Setup::Running(_)) { return Err(InvalidName::Busy); }
    Ok(name)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct NameLayout {
    pub(super) title: Option<Rect>,
    pub(super) field: Option<Rect>,
    pub(super) note: Option<Rect>,
    /// The Minecraft version, in an app that carries more than one.
    pub(super) version: Option<Rect>,
    pub(super) cancel: Option<Rect>,
    pub(super) create: Option<Rect>,
}

impl NameLayout {
    /// Height is the visible host viewport. Before the QA probe measures it, use
    /// a conservative upper region rather than an assumed keyboard size.
    pub(super) fn new(
        width: f32, height: f32, safe: SafeInsets, waiting_for_ime: bool, versions: bool,
    ) -> Self {
        let mut plan = Self {
            title: None, field: None, note: None, version: None, cancel: None, create: None,
        };
        let w = (width - safe.left - safe.right - 36.0).clamp(0.0, 420.0);
        let x = safe.left + (width - safe.left - safe.right - w) * 0.5;
        let top = safe.top + 8.0;
        let available = (height - safe.bottom - top - 8.0).max(0.0);
        let available = if waiting_for_ime { available.min(254.0) } else { available };
        if w < TAP || available < TAP { return plan; }
        if available < 2.0 * TAP + 8.0 {
            let y = top + (available - TAP) * 0.5;
            plan.cancel = Some(Rect { x, y, w: w.min(104.0), h: TAP });
            if w >= 224.0 {
                let field_w = w - 112.0;
                plan.cancel = Some(Rect { x: x + field_w + 8.0, y, w: 104.0, h: TAP });
                plan.field = Some(Rect { x, y, w: field_w, h: TAP });
            }
            return plan; // no barely visible Create hit under the keyboard
        }
        // The version gets its own row; on a short form it sits beside the name instead.
        let row = versions && available >= 3.0 * TAP + 16.0;
        let beside = versions && !row;
        if beside && w < 268.0 {
            // Never create without showing which version: Cancel, or closing the keyboard, is left.
            let y = top + (available - 2.0 * TAP - 8.0) * 0.5;
            plan.field = Some(Rect { x, y, w, h: TAP });
            plan.cancel = Some(Rect { x, y: y + TAP + 8.0, w, h: TAP });
            return plan;
        }
        let roomy = if row { available - TAP - 8.0 } else { available };
        // With room, the heading stands well above the name.
        let airy = roomy >= 300.0;
        let heading_h = if airy { 30.0 } else if roomy >= 205.0 { 46.0 } else if roomy >= 151.0 { 32.0 } else { 0.0 };
        let heading_gap = if airy { 52.0 } else if heading_h > 0.0 { 10.0 } else { 0.0 };
        let note_h = if roomy >= 177.0 { 22.0 } else { 0.0 };
        let field_h = if airy { 58.0 } else if roomy >= 205.0 { 50.0 } else { TAP };
        let gap = if airy && !row { 37.0 } else if roomy >= 205.0 { 14.0 } else { 8.0 };
        // The version gets as much room above it (the note's line) as below.
        let step = if note_h > 0.0 { note_h } else { gap };
        let tail = if row { 2.0 * (step + TAP) } else { note_h + gap + TAP };
        let total = heading_h + heading_gap + field_h + tail;
        let y = top + (available - total).max(0.0) * if airy { 0.39 } else { 0.5 };
        if heading_h > 0.0 { plan.title = Some(Rect { x, y, w, h: heading_h }); }
        let field_y = y + heading_h + heading_gap;
        let field_w = if beside { w - 140.0 } else { w };
        plan.field = Some(Rect { x, y: field_y, w: field_w, h: field_h });
        if beside {
            plan.version = Some(Rect { x: x + field_w + 8.0, y: field_y, w: 132.0, h: field_h });
        }
        if note_h > 0.0 {
            plan.note = Some(Rect { x, y: field_y + field_h, w, h: note_h });
        }
        if row {
            plan.version = Some(Rect { x, y: field_y + field_h + step, w, h: TAP });
        }
        let button_y = y + total - TAP;
        let button_w = ((w - 16.0) * 0.5).min(112.0);
        if button_w >= TAP {
            let bx = x + (w - button_w * 2.0 - 16.0) * 0.5;
            plan.cancel = Some(Rect { x: bx, y: button_y, w: button_w, h: TAP });
            plan.create = Some(Rect { x: bx + button_w + 16.0, y: button_y, w: button_w, h: TAP });
        } else {
            plan.cancel = Some(Rect { x, y: button_y, w, h: TAP });
        }
        plan
    }
}

/// The name in large letters on a line, in the middle. A long one gets smaller first, then its
/// end stays in sight, where it is typed.
fn draw_name_line(p: &mut Ui, r: Rect, name: &str, focused: bool) {
    let shown = if name.is_empty() { tr("Profile name") } else { name };
    let largest = if r.h >= 50.0 { 28.0 } else { 22.0 };
    let size = (largest * r.w / p.measure(Face::SemiBold, largest, shown).max(1.0)).clamp(17.0, largest);
    let mut text = shown;
    while p.measure(Face::SemiBold, size, text) > r.w && let Some(first) = text.chars().next() {
        text = &text[first.len_utf8()..];
    }
    let text_w = p.measure(Face::SemiBold, size, text);
    let (x, h) = (r.x + (r.w - text_w) * 0.5, r.h - 4.0);
    let ink = if name.is_empty() { color::with_alpha(palette::text(), 0.38) } else { palette::text() };
    p.text_line(Face::SemiBold, size, h, x, r.y, ink, text);
    if focused {
        let at = if name.is_empty() { x - 4.0 } else { x + text_w + 2.0 };
        p.rounded(at, r.y + h * 0.5 - size * 0.55, 2.0, size * 1.1, 1.0, palette::accent());
    }
    p.rounded(r.x + 12.0, r.y + r.h - 1.0, r.w - 24.0, 1.0, 0.0, color::with_alpha(palette::text(), 0.3));
}

impl MobileLauncher {
    pub(super) fn android_typed_create_enabled(&self) -> bool {
        #[cfg(test)]
        let enabled = self.test_android_profile_create;
        #[cfg(not(test))]
        let enabled = cfg!(target_os = "android");
        enabled && !self.desktop
    }

    pub(super) fn new_profile_entry(&self) -> ButtonId {
        if self.android_typed_create_enabled() {
            ButtonId::PhoneProfileCreate(Command::Open)
        } else {
            ButtonId::OpenNewProfile
        }
    }

    fn phone_create_origin(&self) -> Option<Origin> {
        if !self.android_typed_create_enabled() || self.phone_profile_search.is_some()
            || self.phone_installed.is_some()
        {
            return None;
        }
        if self.profile_popup_open {
            return Some(Origin::ProfilePicker { route: self.route, detail: self.profile_detail });
        }
        if self.profiles_page() {
            return Some(Origin::Profiles);
        }
        if self.active_detail_for_sheet(VANILLA).is_some() {
            return Some(Origin::VanillaDetail);
        }
        if self.route == Route::Mods && self.legacy_mods && !self.browsing {
            return Some(Origin::LegacyMods);
        }
        None
    }

    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    #[doc(hidden)]
    pub fn android_profile_create_ime_ticket(&self) -> Option<u64> {
        if let Some(Flow::Naming(draft)) = &self.phone_profile_create { Some(draft.ticket) } else { None }
    }

    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    #[doc(hidden)]
    pub fn set_offline_qa_profile_create_ime_measured(&mut self, measured: bool) -> bool {
        if let Some(Flow::Naming(draft)) = &mut self.phone_profile_create {
            return std::mem::replace(&mut draft.ime_measured, measured) != measured;
        }
        false
    }

    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    #[doc(hidden)]
    pub fn release_offline_qa_profile_create_ime(&mut self) {
        if let Some(Flow::Naming(draft)) = &mut self.phone_profile_create {
            draft.focused = false;
        }
    }

    pub(super) fn handle_phone_profile_create(&mut self, command: Command) -> Option<Action> {
        // Keep the original page in place. A stale draft cannot migrate between
        // Profiles, picker, legacy content or Detail.
        let origin = match &self.phone_profile_create {
            None if command == Command::Open => self.phone_create_origin()?,
            None => return None,
            Some(Flow::Choices(choices)) => choices.origin,
            Some(Flow::Naming(draft)) => draft.origin,
        };
        let active = match origin {
            Origin::Profiles => self.profiles_page() && !self.profile_popup_open,
            Origin::VanillaDetail => self.active_detail_for_sheet(VANILLA).is_some() && !self.profile_popup_open
                && !matches!(self.backend.setup(), Setup::Running(_)),
            Origin::ProfilePicker { route, detail } => self.profile_popup_open
                && self.route == route && self.profile_detail == detail,
            Origin::LegacyMods => self.route == Route::Mods && self.legacy_mods
                && !self.browsing && !self.profile_popup_open,
        };
        if !active || self.running_since.is_some() || self.is_onboarding(&self.backend.accounts()) {
            self.phone_profile_create = None;
            return None;
        }
        if matches!(&self.phone_profile_create, Some(Flow::Choices(choices)) if choices.grip.locked() || choices.dismissing) {
            return None;
        }
        match command {
            Command::Open if self.phone_profile_create.is_none() => {
                self.phone_profile_create = Some(Flow::choices(origin));
            }
            Command::Close => {
                if !self.phone_profile_create.as_mut().is_some_and(|flow| flow.dismiss(self.motion.on.get())) {
                    self.phone_profile_create = None;
                }
            }
            Command::Modded | Command::Vanilla
                if matches!(self.phone_profile_create, Some(Flow::Choices(_))) =>
            {
                let kind = if command == Command::Vanilla { ProfileKind::Vanilla } else { ProfileKind::Modded };
                self.phone_profile_create_ticket = self.phone_profile_create_ticket.wrapping_add(1);
                let game = self.backend.offered_games().first().copied().unwrap_or(engines::MAIN);
                self.phone_profile_create = Some(Flow::naming(origin, self.phone_profile_create_ticket, kind, game));
            }
            Command::Game(game) if self.backend.offered_games().contains(&game) => {
                if let Some(Flow::Naming(draft)) = &mut self.phone_profile_create {
                    draft.game = game;
                }
            }
            Command::FocusName => {
                if let Some(Flow::Naming(draft)) = &mut self.phone_profile_create {
                    draft.focused = true;
                }
            }
            Command::Confirm => {
                #[cfg(test)]
                let offline_qa = self.test_offline_qa_profile_create;
                #[cfg(not(test))]
                let offline_qa = cfg!(all(target_os = "android", feature = "offline-qa"));
                let Some(Flow::Naming(draft)) = &mut self.phone_profile_create else { return None; };
                let name = match validated_name(&draft.name, &self.backend.profiles(), &self.backend.setup()) {
                    Ok(name) => name.to_owned(),
                    Err(reason) => {
                        draft.failure = Some(reason.text().to_owned());
                        return None;
                    }
                };
                // Even an explicit press must remain a non-writing UI case on the isolated phone.
                if offline_qa {
                    draft.focused = false;
                    draft.failure = Some(tr("Offline QA: no profile was created.").to_owned());
                    return None;
                }
                let created = match draft.kind {
                    ProfileKind::Modded => self.backend.create_profile(&name, None, &[], draft.game),
                    ProfileKind::Vanilla => self.backend.create_named_vanilla(&name, draft.game),
                };
                match created {
                    Ok(id) => {
                        self.phone_profile_create = None;
                        if let Some(index) = self.backend.profiles().iter()
                            .position(|profile| profile.id == id && profile.id != VANILLA)
                        {
                            return self.handle_button(ButtonId::SelectProfile(index));
                        }
                        self.status_note = Some(tr("Profile created. Open it from Profiles.").to_owned());
                    }
                    Err(reason) => {
                        draft.focused = false;
                        draft.failure = Some(reason);
                    }
                }
            }
            _ => {}
        }
        None
    }

    pub(super) fn poll_phone_create_grip(&mut self) -> bool {
        let Some(Flow::Choices(choices)) = &mut self.phone_profile_create else { return false; };
        let now = Instant::now();
        let animate = self.motion.on.get();
        if choices.dismissing && choices.motion.frame(None, now, animate).is_none() {
            self.phone_profile_create = None;
            return true;
        }
        match choices.grip.poll(now, animate) {
            GripOutcome::Unchanged => false,
            GripOutcome::Restored => true,
            GripOutcome::Dismissed => {
                self.phone_profile_create = None;
                true
            }
        }
    }

    pub(super) fn draw_phone_profile_choices(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
    ) {
        let Some(Flow::Choices(choices)) = &self.phone_profile_create else { return; };
        let (width, height, safe) = (ui.ro().w, ui.ro().h, self.safe);
        let visible_bottom = height - safe.bottom;
        let available = (visible_bottom - safe.top).max(0.0);
        let w = width.min(540.0);
        let x = (width - w) * 0.5;
        let h = available.min(212.0);
        let now = Instant::now();
        let Some(frame) = choices.motion.frame((!choices.dismissing).then_some(()), now, self.motion.on.get()) else { return; };
        let top = visible_bottom - h;
        let show_title = h >= 168.0;
        let grip_height = if show_title { 24.0 } else { 23.0 };
        let travel = (height - top).max(1.0);
        choices.grip.layout((frame.actionable() && width < height && h >= grip_height).then_some(GripFrame {
            x, top, width: w, grip_height, travel,
        }));
        let offset = choices.grip.position(now);
        let y = top + frame.slide(travel) + offset;
        choices.bounds.set(Some(Rect { x, y, w, h: (height - y).max(0.0) }));
        let dim = (154.0 * frame.scrim * (1.0 - offset / travel)).round() as u8;
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, width, height, 0.0, color::hex(0x000000, dim));
            if y < height {
                let plate = color::hex(0x202020, 255);
                p.rounded(x, y, w, height - y, 20.0, plate);
                p.rounded(x, y + 20.0, w, (height - y - 20.0).max(0.0), 0.0, plate);
                p.rounded(x + (w - 38.0) * 0.5, y + 11.0, 38.0, 4.0, 2.0, color::hex(0xffffff, 72));
            }
        }
        let left = x.max(safe.left) + 16.0;
        let right = (x + w).min(width - safe.right) - 16.0;
        let span = (right - left).max(0.0);
        let content_mark = ui.paint().map(|p| p.batch.vertices.len());
        if show_title && let Some(p) = ui.paint() {
            let label = truncate_to_fit(p, Face::SemiBold, 22.0, tr("Create"), span);
            p.text_line(Face::SemiBold, 22.0, 42.0, left, y + 22.0, palette::text(), &label);
        }
        let row_h = if h >= 198.0 { 64.0 } else { 48.0 };
        let first_row = if show_title { 66.0 } else { 23.0 };
        for (i, (command, title, hint)) in [
            (Command::Modded, tr("Modded profile"), tr("Create a profile you can add mods to")),
            (Command::Vanilla, tr("Vanilla profile"), tr("Create a separate Vanilla instance")),
        ].into_iter().enumerate() {
            let relative = first_row + i as f32 * row_h;
            if top + relative + row_h > visible_bottom - 3.0 || span < TAP { break; }
            let at = y + relative;
            if at >= visible_bottom { break; }
            let row = Rect { x: left, y: at, w: span, h: row_h };
            if let Some(p) = ui.paint() {
                let ink = palette::text();
                let disc = row_h.min(56.0) - 8.0;
                let cx = left + disc * 0.5;
                let cy = at + row_h * 0.5;
                p.rounded(left, cy - disc * 0.5, disc, disc, disc * 0.5, color::hex(0x3d3d3d, 255));
                if command == Command::Modded {
                    super::widgets::draw_icon_mods(p, cx, cy, 22.0, ink);
                } else {
                    super::widgets::draw_icon_box(p, cx, cy, 22.0, ink);
                }
                let tx = left + disc + 12.0;
                let label = truncate_to_fit(p, Face::SemiBold, 16.0, title, right - tx);
                let hint = truncate_to_fit(p, Face::Regular, 13.0, hint, right - tx);
                p.text_line(Face::SemiBold, 16.0, 21.0, tx, cy - 20.0, ink, &label);
                p.text_line(Face::Regular, 13.0, 18.0, tx, cy + 2.0, palette::muted(), &hint);
            }
            if frame.actionable() && !choices.grip.locked() && at + row_h <= visible_bottom - 3.0 {
                hits.push(row.hit(command));
            }
        }
        if visible_bottom > 0.0 && let (Some(mark), Some(p)) = (content_mark, ui.paint()) {
            let scale = p.density / p.batch.scale;
            p.batch.clip_since(mark, x * scale, 0.0, (x + w) * scale, visible_bottom * scale);
        }
    }

    pub(super) fn draw_phone_profile_naming(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>) {
        let Some(Flow::Naming(draft)) = &self.phone_profile_create else { return; };
        let (width, height) = (ui.ro().w, ui.ro().h);
        let waiting = cfg!(any(test, all(target_os = "android", feature = "offline-qa")))
            && draft.focused && !draft.ime_measured;
        let games = self.backend.offered_games();
        let plan = NameLayout::new(width, height, self.safe, waiting, games.len() > 1);
        if let Some(p) = ui.paint() {
            let dark = palette::page();
            p.rounded(0.0, 0.0, width, height, 0.0, dark);
            super::desktop::fade(p, 0.0, 0.0, width, height * 0.75, 0.0,
                palette::mix(dark, palette::accent(), 0.20), dark, false);
            if let Some(r) = plan.title {
                let size = 21.5;
                let label = if draft.kind.is_vanilla() {
                    tr("Name your Vanilla profile")
                } else {
                    tr("Give your profile a name")
                };
                let title = truncate_to_fit(p, Face::SemiBold, size, label, r.w);
                let text_w = p.measure(Face::SemiBold, size, &title);
                p.text_line(Face::SemiBold, size, r.h, r.x + (r.w - text_w) * 0.5, r.y, palette::text(), &title);
            }
        }
        if let Some(r) = plan.field {
            if let Some(p) = ui.paint() { draw_name_line(p, r, &draft.name, draft.focused); }
            hits.push(r.hit(Command::FocusName));
        }
        let profiles = self.backend.profiles();
        let setup = self.backend.setup();
        let valid = validated_name(&draft.name, &profiles, &setup);
        if let Some(r) = plan.note && let Some(p) = ui.paint() {
            let error = draft.failure.as_deref()
                .or_else(|| valid.as_ref().err().filter(|e| **e != InvalidName::Empty).map(|e| e.text()));
            if let Some(error) = error {
                let fit = truncate_to_fit(p, Face::Regular, 12.5, error, r.w);
                let text_w = p.measure(Face::Regular, 12.5, &fit);
                p.text_line(Face::Regular, 12.5, r.h, r.x + (r.w - text_w) * 0.5, r.y,
                    color::hex(0xffa3af, 255), &fit);
            }
        }
        if let Some(r) = plan.version {
            // "Minecraft 26.4.1" where it fits, the bare number beside the name.
            let long = r.w / games.len() as f32 >= 132.0;
            let labels = games.iter()
                .map(|game| if long { format!("Minecraft {game}") } else { (*game).to_owned() })
                .collect::<Vec<_>>();
            let items = games.iter().zip(&labels)
                .map(|(game, label)| (Some(ButtonId::PhoneProfileCreate(Command::Game(game))), label.as_str()))
                .collect::<Vec<_>>();
            let active = games.iter().position(|game| *game == draft.game).unwrap_or(0);
            draw_segmented(ui, hits, r.x, r.y, r.w, r.h, &items, active, false);
        }
        if let Some(r) = plan.cancel {
            if let Some(p) = ui.paint() {
                p.border(r.x, r.y, r.w, r.h, r.h * 0.5, color::with_alpha(palette::text(), 0.4));
                let label = truncate_to_fit(p, Face::SemiBold, 14.0, tr("Cancel"), r.w - 24.0);
                let label_w = p.measure(Face::SemiBold, 14.0, &label);
                p.text_line(Face::SemiBold, 14.0, r.h, r.x + (r.w - label_w) * 0.5, r.y, palette::text(), &label);
            }
            hits.push(r.hit(Command::Close));
        }
        if let Some(r) = plan.create {
            if valid.is_ok() {
                draw_button(ui, hits, ButtonId::PhoneProfileCreate(Command::Confirm), r.x, r.y, r.w, r.h,
                    Tone::Primary, tr("Create"));
            } else if let Some(p) = ui.paint() {
                p.rounded(r.x, r.y, r.w, r.h, r.h * 0.5, palette::surface());
                let text = truncate_to_fit(p, Face::SemiBold, 14.0, tr("Create"), r.w - 18.0);
                let tw = p.measure(Face::SemiBold, 14.0, &text);
                p.text_line(Face::SemiBold, 14.0, r.h, r.x + (r.w - tw) * 0.5, r.y, palette::muted(), &text);
            }
        }
    }
}
