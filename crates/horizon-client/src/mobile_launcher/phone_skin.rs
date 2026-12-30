//! Touch wardrobe. Arm preferences save locally; a new skin/cape stays a draft until confirmed.
use super::*;
use super::contour_icons::{self as contour, Icon};
use super::phone_create_grip::{Frame as GripFrame, Grip, Outcome as GripOutcome};
use crate::launcher_backend::{Cape, SkinSlot};
use widgets::{draw_icon_chevron_x, draw_skin_3d};

type Bounds = (f32, f32, f32, f32);

#[path = "portrait_wardrobe.rs"]
mod portrait;
pub(super) use portrait::local_skin_head;

#[derive(Clone, Copy)]
struct StageLook<'a> {
    slot: usize,
    slim: bool,
    yaw: f32,
    pitch: f32,
    pick: Option<&'a PickedSkin>,
    /// The live sheet may show a tentative cape; the retained page always shows the active one.
    preview_cape: bool,
    portrait: bool,
    page: bool,
}


#[derive(Default)]
pub(super) struct State {
    before: Option<Preview>,
    picker: Option<(Account, usize)>,
    committed: Option<Account>,
    cape: Option<CapePreview>,
    cape_grip: Grip,
    bounds: Cell<Option<Bounds>>,
    portrait: Cell<bool>,
    // An explicitly browsed page belongs to the selected skin visible at the time.
    // A changed or newly equipped slot instead brings its own page into view.
    slot_page: Option<(usize, usize)>,
    slot_slide: Option<(usize, usize, Instant)>,
}

struct Preview {
    owner: Account,
    slot: usize,
    slim: bool,
    edited: bool,
    retry: bool,
    view: (f32, f32),
    cape_scroll: f32,
}

struct CapePreview {
    owner: Account,
    view: (f32, f32),
    cape_scroll: f32,
    // None: untouched. Some(None): explicitly previewing no cape.
    selection: Option<Option<String>>,
    error: Option<String>,
}

impl MobileLauncher {
    fn phone_skin_owner(&self) -> Option<Account> {
        self.backend
            .account()
            .filter(|a| self.route == Route::Skins && !matches!(a, Account::Ely { .. }))
    }

    fn phone_preview(&self, owner: Account) -> Preview {
        Preview {
            owner,
            slot: self.skin_slot,
            slim: self.skin_slim,
            edited: self.skin_slim_edited,
            retry: self.skin_retry,
            view: (self.skin_yaw, self.skin_pitch),
            cape_scroll: self.cape_scroll.get(),
        }
    }

    fn open_phone_wardrobe(&mut self, owner: &Account) {
        if !self.wardrobe_open {
            self.cape_grid_scroll.set(0.0);
            self.phone_skin.before = Some(self.phone_preview(owner.clone()));
            self.wardrobe_open = true;
            self.mod_search_focused = false;
        }
    }

    fn close_phone_wardrobe(&mut self) {
        self.wardrobe_open = false;
        self.panel_drag = false;
        self.skin_pick = None;
        self.skin_error = None;
        self.phone_skin.picker = None;
        let Some(before) = self.phone_skin.before.take() else {
            return;
        };
        if self.backend.account().as_ref() != Some(&before.owner) {
            self.sync_skin_account();
            return;
        }
        self.skin_slot = before.slot;
        self.skin_slim = before.slim;
        self.skin_slim_edited = before.edited;
        self.skin_retry = before.retry;
        (self.skin_yaw, self.skin_pitch) = before.view;
        if self.portrait_skin_scroll_snapshot() {
            self.cape_scroll.set(before.cape_scroll);
        }
    }

    pub(super) fn phone_skin_owner_changed(&self) -> bool {
        let Some(owner) = self
            .phone_skin
            .before
            .as_ref()
            .map(|d| &d.owner)
            .or_else(|| self.phone_skin.cape.as_ref().map(|d| &d.owner))
        else {
            return false;
        };
        self.phone_skin_owner().as_ref() != Some(owner)
    }

    pub(super) fn complete_phone_skin(&mut self) {
        let Some(owner) = self.phone_skin.committed.take() else {
            return;
        };
        if self.backend.account().as_ref() != Some(&owner) {
            return;
        }
        let result = self.backend.skin_upload();
        self.skin_retry = result != SkinUpload::Done;
        if !self.skin_retry {
            self.skin_pick = None;
            // Closing the editor after a successful commit must not restore an old outfit.
            if let Some(before) = &self.phone_skin.before {
                let cape_scroll = before.cape_scroll;
                let mut saved = self.phone_preview(owner);
                saved.cape_scroll = cape_scroll;
                self.phone_skin.before = Some(saved);
            } else if !self.wardrobe_open {
                self.sync_skin_account();
            }
        } else if !self.wardrobe_open {
            self.sync_skin_account();
            if let SkinUpload::Failed(why) = result {
                self.note(why.clone());
                self.skin_error = Some(why);
            }
        }
    }

    pub(super) fn phone_picked_skin(&mut self, result: Result<PickedSkin, String>) {
        // A native picker can finish after Back, a slot change or an account switch.
        let Some((owner, slot)) = self.phone_skin.picker.take() else {
            return;
        };
        if !self.wardrobe_open
            || self.skin_uploading
            || self.skin_slot != slot
            || self.phone_skin_owner().as_ref() != Some(&owner)
        {
            return;
        }
        match result {
            Ok(pick) => {
                self.skin_pick = Some(pick);
                self.skin_retry = false;
                self.skin_error = None;
            }
            Err(why) => self.skin_error = Some(why),
        }
    }

    fn can_use_phone_skin(&self, slot: Option<&SkinSlot>) -> bool {
        !self.skin_uploading
            && (self.skin_pick.is_some()
                || slot.is_some_and(|s| !s.worn || s.slim != self.skin_slim || self.skin_retry))
    }

    pub(super) fn phone_skin_action(&mut self, id: ButtonId) -> Option<Action> {
        if id == ButtonId::CloseWardrobe {
            self.close_phone_wardrobe();
            return None;
        }
        let owner = self.phone_skin_owner()?;
        if self.skin_uploading
            || self.phone_skin.cape.is_some()
            || self
                .phone_skin
                .before
                .as_ref()
                .is_some_and(|s| s.owner != owner)
        {
            return None;
        }
        match id {
            ButtonId::FlipPortraitSkinSlots
                if self.phone_skin.portrait.get() && !self.wardrobe_open =>
            {
                let slot = self.skin_slot;
                let page = self.phone_slot_page(slot);
                if self.phone_skin_slot_slide().is_none() {
                    self.phone_skin.slot_page = Some((slot, (page + 1) % SKIN_SLOTS.div_ceil(PORTRAIT_SLOTS)));
                    self.phone_skin.slot_slide = self.motion.on.get().then(|| (slot, page, Instant::now()));
                }
            }
            ButtonId::EditSkin => self.open_phone_wardrobe(&owner),
            ButtonId::SkinArms(slim) => {
                let saved = self.backend.skin_slots(&owner);
                let current = saved.get(self.skin_slot).and_then(Option::as_ref);
                let local = self.android_add_sheet_enabled() && self.phone_skin.portrait.get()
                    && self.skin_pick.is_none() && self.phone_skin.picker.is_none()
                    && current.is_some_and(|s| !self.wardrobe_open || s.worn);
                if local {
                    // A non-worn outfit being tried in the sheet is still a cancellable
                    // draft. The page selection (or the worn outfit) is a local preference.
                    match self.backend.set_saved_skin_model(&owner, self.skin_slot, slim) {
                        Ok(()) => {
                            self.skin_slim = slim;
                            self.skin_slim_edited = false;
                            self.skin_error = None;
                            if current.is_some_and(|s| s.worn) { self.play_with_last_appearance = false; }
                            if let Some(before) = self.phone_skin.before.as_mut()
                                && before.slot == self.skin_slot && before.owner == owner {
                                before.slim = slim;
                                before.edited = false;
                            }
                        }
                        Err(why) => {
                            if !self.wardrobe_open {
                                self.note(why.clone());
                            }
                            self.skin_error = Some(why);
                        }
                    }
                } else {
                    self.skin_slim = slim;
                    self.skin_slim_edited = true;
                }
            }
            ButtonId::SkinSlot(_) | ButtonId::CycleSkin(_) => {
                let slots = self.backend.skin_slots(&owner);
                let index = match id {
                    ButtonId::SkinSlot(i) if i < SKIN_SLOTS => i,
                    ButtonId::CycleSkin(right) => (1..SKIN_SLOTS)
                        .map(|step| {
                            (self.skin_slot + if right { step } else { SKIN_SLOTS - step })
                                % SKIN_SLOTS
                        })
                        .find(|&i| slots[i].is_some())?,
                    _ => return None,
                };
                let saved = slots[index].as_ref();
                if !self.wardrobe_open && saved.is_some() {
                    self.phone_skin.slot_page = None;
                    self.phone_skin.slot_slide = None;
                }
                if saved.is_none() {
                    // The mock's + opens the editor and immediately asks for a PNG.
                    self.open_phone_wardrobe(&owner);
                }
                self.phone_skin.picker = None;
                self.skin_slot = index;
                self.skin_slim = saved.is_some_and(|s| s.slim);
                self.skin_slim_edited = false;
                self.skin_pick = None;
                self.skin_error = None;
                self.skin_retry = false;
                if let Some(slot) = saved {
                    if !self.wardrobe_open && matches!(id, ButtonId::SkinSlot(_))
                        && self.android_add_sheet_enabled() && self.phone_skin.portrait.get()
                        && !slot.worn
                    {
                        // The main wardrobe tile equips immediately on this device; the
                        // editor remains a cancellable preview until Use skin is pressed.
                        self.phone_skin.committed = Some(owner.clone());
                        self.auto_save_skin(index, slot.png.clone(), slot.slim);
                    }
                } else {
                    return self.phone_skin_action(ButtonId::PickSkin);
                }
            }
            ButtonId::PickSkin if self.wardrobe_open => {
                self.skin_error = None;
                self.phone_skin.picker = Some((owner, self.skin_slot));
                return Some(Action::PickSkin);
            }
            ButtonId::UseSkin if self.wardrobe_open && self.phone_skin.before.is_some() => {
                let slots = self.backend.skin_slots(&owner);
                let saved = slots.get(self.skin_slot)?.as_ref();
                if !self.can_use_phone_skin(saved) {
                    return None;
                }
                let png = self
                    .skin_pick
                    .as_ref()
                    .map(|p| p.png.clone())
                    .or_else(|| saved.map(|s| s.png.clone()))?;
                self.phone_skin.picker = None;
                self.phone_skin.committed = Some(owner.clone());
                self.auto_save_skin(self.skin_slot, png, self.skin_slim);

            }
            _ => {}
        }
        None
    }

    fn portrait_skin_scroll_snapshot(&self) -> bool {
        self.phone_skin.portrait.get()
    }

    pub(super) fn phone_cape_grip_locked(&self) -> bool {
        self.cape_modal_open && !self.desktop && self.phone_skin.cape_grip.locked()
    }

    pub(super) fn phone_cape_grip_settling(&self) -> bool {
        self.phone_cape_grip_locked() && self.phone_skin.cape_grip.settling()
    }

    pub(super) fn start_phone_cape_grip(&mut self, at: (f32, f32)) -> bool {
        if self.cape_modal_open && !self.desktop {
            self.phone_skin.cape_grip.start(at);
        }
        self.phone_cape_grip_locked()
    }

    pub(super) fn track_phone_cape_grip(&mut self, dx: f32, dy: f32) -> bool {
        if !self.phone_cape_grip_locked() { return false; }
        self.phone_skin.cape_grip.track(dx, dy);
        true
    }

    pub(super) fn defer_phone_cape_grip_back(&mut self) -> bool {
        self.phone_cape_grip_locked() && self.phone_skin.cape_grip.defer_back()
    }

    pub(super) fn finish_phone_cape_grip(&mut self, released: bool) {
        if self.phone_cape_grip_locked()
            && self.phone_skin.cape_grip.finish(released, self.motion.on.get(), 48.0, Instant::now())
        {
            self.close_phone_capes();
        }
    }

    pub(super) fn poll_phone_cape_grip(&mut self) -> bool {
        if !self.phone_cape_grip_settling() { return false; }
        match self.phone_skin.cape_grip.poll(Instant::now(), self.motion.on.get()) {
            GripOutcome::Unchanged => false,
            GripOutcome::Restored => true,
            GripOutcome::Dismissed => {
                self.phone_appearance_motion.clear(); // The grip already slid it out.
                self.close_phone_capes();
                true
            }
        }
    }

    fn close_phone_capes(&mut self) {
        self.phone_skin.cape_grip = Grip::default();
        self.cape_modal_open = false;
        self.panel_drag = false;
        if let Some(draft) = self.phone_skin.cape.take() {
            (self.skin_yaw, self.skin_pitch) = draft.view;
            if self.portrait_skin_scroll_snapshot() {
                self.cape_scroll.set(draft.cape_scroll);
            }
        }
    }

    fn phone_cape_index(&self, capes: &[Cape]) -> Option<usize> {
        match self
            .phone_skin
            .cape
            .as_ref()
            .and_then(|d| d.selection.as_ref())
        {
            Some(id) => capes.iter().position(|c| Some(&c.id) == id.as_ref()),
            None => capes.iter().position(|c| c.active),
        }
    }

    fn phone_cape_change(&self, capes: &[Cape]) -> Option<Option<String>> {
        let selection = self.phone_skin.cape.as_ref()?.selection.as_ref()?;
        if selection
            .as_ref()
            .is_some_and(|id| !capes.iter().any(|c| &c.id == id))
        {
            return None; // Ownership may have changed during a refresh.
        }
        (selection.as_ref() != capes.iter().find(|c| c.active).map(|c| &c.id))
            .then(|| selection.clone())
    }

    pub(super) fn apply_inline_cape(&mut self, index: Option<usize>) {
        if self.desktop || self.cape_modal_open || self.skin_uploading { return; }
        let Some(owner @ Account::Microsoft { .. }) = self.phone_skin_owner() else { return; };
        let Some((snapshot_owner, account_index, ids)) = self.inline_capes.borrow_mut().take() else { return; };
        if owner != snapshot_owner || self.backend.active_account() != account_index { return; }
        let Some(selection) = index.map_or(Some(None), |i| ids.get(i).cloned().map(Some)) else { return; };
        let CapeState::Ready(capes) = self.backend.capes() else { return; };
        if selection.as_ref().is_some_and(|id| !capes.iter().any(|cape| &cape.id == id))
            || selection.as_ref() == capes.iter().find(|cape| cape.active).map(|cape| &cape.id)
        {
            return;
        }
        match self.backend.use_cape(selection) {
            Ok(()) => {
                self.skin_error = None;
                self.play_with_last_appearance = false;
            }
            Err(why) => self.skin_error = Some(why),
        }
    }

    pub(super) fn phone_cape_action(&mut self, id: ButtonId) {
        if id == ButtonId::CloseCapes {
            self.close_phone_capes();
            return;
        }
        let Some(owner @ Account::Microsoft { .. }) = self.phone_skin_owner() else {
            return;
        };
        if !self.cape_modal_open && matches!(id, ButtonId::OpenCapes | ButtonId::UseCape(_)) {
            self.phone_skin.cape = Some(CapePreview {
                owner: owner.clone(),
                view: (self.skin_yaw, self.skin_pitch),
                cape_scroll: self.cape_scroll.get(),
                selection: None,
                error: None,
            });
            self.phone_skin.cape_grip = Grip::default();
            self.cape_modal_open = true;
            self.cape_page = 0;
        }
        if !self.cape_modal_open
            || !self
                .phone_skin
                .cape
                .as_ref()
                .is_some_and(|d| d.owner == owner)
        {
            return;
        }
        let state = self.backend.capes();
        match id {
            ButtonId::OpenCapes if matches!(state, CapeState::Idle) => self.backend.load_capes(),
            ButtonId::TurnPhoneCape => {
                self.skin_yaw = if self.skin_yaw.cos() > 0.0 {
                    2.82
                } else {
                    -0.44
                };
                self.skin_pitch = 0.15;
            }
            ButtonId::UseCape(index) => {
                let CapeState::Ready(capes) = state else {
                    return;
                };
                let selection = match index {
                    Some(i) => {
                        let Some(cape) = capes.get(i) else { return };
                        Some(cape.id.clone())
                    }
                    None => None,
                };
                if let Some(draft) = self.phone_skin.cape.as_mut() {
                    draft.selection = Some(selection);
                    draft.error = None;
                }
                self.skin_yaw = if index.is_some() { 2.82 } else { -0.44 };
            }
            ButtonId::ApplyPhoneCape => {
                let CapeState::Ready(capes) = state else {
                    return;
                };
                let Some(selection) = self.phone_cape_change(&capes) else {
                    return;
                };
                match self.backend.use_cape(selection) {
                    Ok(()) => {
                        self.play_with_last_appearance = false;
                        self.close_phone_capes();
                    }
                    Err(why) => {
                        if let Some(draft) = self.phone_skin.cape.as_mut() {
                            draft.error = Some(why);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn clear_phone_picker(&mut self) {
        self.phone_skin.picker = None;
    }

    pub(super) fn dismiss_phone_sheet_at(&mut self, at: (f32, f32)) {
        if let Some((x, y, w, h)) = self.phone_skin.bounds.get()
            && !((x..x + w).contains(&at.0) && (y..y + h).contains(&at.1))
        {
            if self.cape_modal_open {
                self.close_phone_capes();
            } else if self.wardrobe_open {
                self.close_phone_wardrobe();
            }
        }
    }
}

// A phone can have six real slots. Wrap into two rows before shrinking a touch target.
const TAP: f32 = 44.0;
const ACTION_TAP: f32 = 48.0;
const SLOT_GAP: f32 = 8.0;
const PORTRAIT_SLOTS: usize = 3;
const SLOT_SLIDE_SECS: f32 = 0.22;

fn skin_slot_slide_offset(from: usize, to: usize, elapsed: f32) -> Option<(f32, f32)> {
    if from == to || elapsed < 0.0 || elapsed >= SLOT_SLIDE_SECS { return None; }
    let t = elapsed / SLOT_SLIDE_SECS;
    let eased = t * t * (3.0 - 2.0 * t);
    let direction = if from < to { -1.0 } else { 1.0 };
    Some((direction * eased, direction * (eased - 1.0)))
}
const CONTROL_GAP: f32 = 8.0;

fn row_height(compact: bool) -> f32 {
    if compact { 48.0 } else { 52.0 }
}

const CAPE_TILE_MAX: f32 = 82.0;
const SHEET_COMPACT_GAP: f32 = 10.0;
const SHEET_PORTRAIT_HEAD: f32 = 24.0 + ACTION_TAP + 12.0;
const SHEET_BOTTOM: f32 = 12.0;

fn cape_grid_columns(w: f32) -> usize {
    ((w + 6.0) / 71.0).floor().clamp(2.0, 4.0) as usize
}

fn portrait_cape_preview(sheet_h: f32) -> f32 {
    ((sheet_h - SHEET_BOTTOM - SHEET_PORTRAIT_HEAD) * 0.38).min(248.0)
}

fn single_row_cape_sheet(full_h: f32, grid_w: f32, choices: Option<usize>) -> f32 {
    if !choices.is_some_and(|n| n <= cape_grid_columns(grid_w)) {
        return full_h;
    }
    let fit = SHEET_PORTRAIT_HEAD
        + portrait_cape_preview(full_h)
        + 2.0 * row_height(true)
        + 3.0 * SHEET_COMPACT_GAP
        + CAPE_TILE_MAX
        + SHEET_BOTTOM;
    // Don't move the bottom sheet for marginal changes. Only a fully ready
    // one-row gallery passes here; status cards and large inventories stay put.
    if full_h - fit >= ACTION_TAP { fit.ceil() } else { full_h }
}

fn label(p: &mut Ui, rect: Bounds, text: &str, size: f32, ink: u32) {
    let (x, y, w, h) = rect;
    let line = truncate_to_fit(p, Face::SemiBold, size, text, w.max(1.0));
    p.text_line(Face::SemiBold, size, h, x, y, ink, &line);
}

fn arms(ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, rect: Bounds, slim: bool) {
    let (x, y, w, h) = rect;
    let gap = CONTROL_GAP.min((w - 2.0 * TAP).max(0.0));
    let cell = (w - gap) * 0.5;
    if let Some(p) = ui.paint() {
        p.rounded(x, y, w, h, h * 0.5, color::hex(0x1d1d22, 255));
    }
    for value in [false, true] {
        let left = if value { x + cell + gap } else { x };
        hits.push(HitRect {
            id: ButtonId::SkinArms(value),
            x: left,
            y,
            w: cell,
            h,
        });
        if let Some(p) = ui.paint() {
            let selected = slim == value;
            if selected {
                p.rounded(
                    left + 3.0, y + 3.0, cell - 6.0, h - 6.0, (h - 6.0) * 0.5,
                    color::hex(0xffffff, 255),
                );
            }
            let text = if value { tr("Slim") } else { tr("Classic") };
            let size = p.fit(Face::SemiBold, 15.0, text, cell - 14.0);
            let fit = truncate_to_fit(p, Face::SemiBold, size, text, cell - 14.0);
            let tw = p.measure(Face::SemiBold, size, &fit);
            let ink = if selected { color::hex(0x121212, 255) } else { palette::body() };
            p.text_line(Face::SemiBold, size, h, left + (cell - tw) * 0.5, y, ink, &fit);
        }
    }
}

impl MobileLauncher {
    fn skin_name(&self, slots: &[Option<SkinSlot>]) -> String {
        Self::skin_look_name(slots, self.stage_look(false, false))
    }

    pub(super) fn phone_skin_slot_slide(&self) -> Option<(usize, f32, f32)> {
        if self.route != Route::Skins || !self.motion.on.get() || self.wardrobe_open
            || self.cape_modal_open || !self.phone_skin.portrait.get() {
            return None;
        }
        let (slot, from, since) = self.phone_skin.slot_slide?;
        if self.skin_slot != slot { return None; }
        let (outgoing, incoming) = skin_slot_slide_offset(from, self.phone_slot_page(slot), since.elapsed().as_secs_f32())?;
        Some((from, outgoing, incoming))
    }

    fn phone_slot_page(&self, selected: usize) -> usize {
        self.phone_skin.slot_page
            .filter(|(at, _)| *at == selected)
            .map_or(selected / PORTRAIT_SLOTS, |(_, page)| page)
    }

    fn stage_look(&self, portrait: bool, retained: bool) -> StageLook<'_> {
        let before = retained.then_some(self.phone_skin.before.as_ref()).flatten();
        let cape = retained.then_some(self.phone_skin.cape.as_ref()).flatten();
        let (yaw, pitch) = before.map(|s| s.view).or_else(|| cape.map(|s| s.view))
            .unwrap_or((self.skin_yaw, self.skin_pitch));
        StageLook {
            slot: before.map_or(self.skin_slot, |s| s.slot),
            slim: before.map_or(self.skin_slim, |s| s.slim),
            yaw, pitch,
            pick: if retained { None } else { self.skin_pick.as_ref() },
            preview_cape: !retained,
            portrait,
            page: false,
        }
    }

    fn skin_look_name(slots: &[Option<SkinSlot>], look: StageLook<'_>) -> String {
        if look.pick.is_none() && slots[look.slot].is_none() {
            return tr("Preview").to_owned();
        }
        trf(
            "Skin {number}",
            &[("number", &(look.slot + 1).to_string())],
        )
    }

    fn phone_stage(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        rect: Bounds,
        account: &Account,
        slots: &[Option<SkinSlot>],
        capes: &CapeState,
        look: StageLook<'_>,
    ) {
        let (x, y, w, h) = rect;
        let arrows = !look.page && (!look.preview_cape || !self.cape_modal_open)
            && (!look.preview_cape || !self.skin_uploading)
            && w >= 132.0
            && h >= ACTION_TAP
            && slots
                .iter()
                .enumerate()
                .any(|(i, s)| i != look.slot && s.is_some());
        // Leave a narrow dead band between either arrow's hit box and model dragging.
        let edge = if arrows { ACTION_TAP + ((w - 132.0) * 0.5).clamp(0.0, 4.0) } else { 0.0 };
        let drag = (x + edge, y, w - 2.0 * edge, h);
        if self.route == Route::Skins {
            self.skin_drag_bounds.set(Some(drag));
            self.panel_model.set(Some(drag));
        }
        let (cx, cy) = (x + w * 0.5, y + h * 0.5);
        if let Some(p) = ui.paint() {
            let slot = slots[look.slot].as_ref();
            let skin = look.pick
                .map(|pick| pick.skin.clone())
                .or_else(|| slot.map(|s| s.skin.clone()))
                .or_else(|| self.backend.player_skin(account).map(|s| s.0));
            let texture = skin
                .as_deref()
                .unwrap_or_else(|| desktop::preview_mannequin());
            let cape = if let CapeState::Ready(capes) = capes {
                let index = if look.preview_cape {
                    self.phone_cape_index(capes)
                } else {
                    capes.iter().position(|cape| cape.active)
                };
                index.and_then(|i| self.backend.cape_art(&capes[i].id))
            } else {
                None
            };
            // Portrait sits directly on its route/sheet. Keep only the contact
            // shadow so the boots are grounded and the drag stage is not a card.
            if !look.portrait {
                let ground = palette::mix(palette::accent(), color::hex(0x18181e, 255), 0.07);
                p.rounded(x, y, w, h, 18.0, ground);
                widgets::draw_turntable_glow(p, cx, cy, (h * 0.5).min(w * 0.5));
                for i in 0..28 {
                    let sx = x + 14.0 + (w - 28.0) * ((i * 37 + 9) % 109) as f32 / 109.0;
                    let sy = y + 14.0 + (h - 28.0) * ((i * 47 + 5) % 97) as f32 / 97.0;
                    let d = if i % 6 == 0 { 2.0 } else { 1.0 };
                    p.rounded(sx.round(), sy.round(), d, d, 0.0, color::with_alpha(palette::accent_star(), 0.42));
                }
            }
            let vertical_pad = if look.portrait { 29.0 } else { 10.0 };
            let texel = ((h - vertical_pad) / 34.0).min((w - 8.0) / 19.0).clamp(1.0, 14.5);
            p.rounded(
                cx - texel * 6.0,
                cy + texel * 14.6,
                texel * 12.0,
                texel * 1.9,
                texel,
                color::hex(0x0a0712, 105),
            );
            draw_skin_3d(
                p,
                cx.round(),
                cy.round(),
                texel,
                texture,
                look.slim,
                look.yaw,
                look.pitch,
                cape.as_ref(),
            );
        }
        if arrows {
            for (right, left) in [(false, x), (true, x + w - ACTION_TAP)] {
                hits.push(HitRect {
                    id: ButtonId::CycleSkin(right),
                    x: left,
                    y: cy - ACTION_TAP * 0.5,
                    w: ACTION_TAP,
                    h: ACTION_TAP,
                });
                if let Some(p) = ui.paint() {
                    let arrow_x = left + ACTION_TAP * 0.5;
                    p.rounded(arrow_x - 16.0, cy - 16.0, 32.0, 32.0, 16.0, color::hex(0x100e17, 185));
                    draw_icon_chevron_x(p, arrow_x, cy, 14.0, palette::text(), !right);
                }
            }
        }
    }

    fn phone_slots(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        rect: Bounds,
        slots: &[Option<SkinSlot>],
        columns: usize,
        first_slot: usize,
        shown_slot: usize,
        portrait: bool,
    ) {
        let (x, y, w, h) = rect;
        let gap = SLOT_GAP;
        let step = (w + gap) / columns as f32;
        for (i, slot) in slots.iter().enumerate() {
            let left = x + step * (i % columns) as f32;
            let top = y + (h + gap) * (i / columns) as f32;
            let width = step - gap;
            hits.push(HitRect {
                id: ButtonId::SkinSlot(i + first_slot),
                x: left,
                y: top,
                w: width,
                h,
            });
            if let Some(p) = ui.paint() {
                let active = shown_slot == i + first_slot && slot.is_some();
                let fill = if active {
                    palette::accent_fill()
                } else {
                    color::hex(0x232329, 255)
                };
                let radius = if portrait { 9.0 } else { 12.0 };
                p.rounded(left, top, width, h, radius, fill);
                if active {
                    p.border(left, top, width, h, radius, palette::accent());
                }
                let (cx, cy) = (left + width * 0.5, top + h * 0.5);
                if let Some(slot) = slot {
                    draw_skin_3d(
                        p,
                        cx.round(),
                        cy.round(),
                        (h - 8.0) / 34.0,
                        &slot.skin,
                        slot.slim,
                        -0.35,
                        0.12,
                        None,
                    );
                } else {
                    let ink = palette::text();
                    let painted = self.android_add_sheet_enabled()
                        && contour::draw(p, Icon::Add, cx, cy, 18.0, ink);
                    if !painted {
                        desktop::icon(p, ButtonId::OpenNewProfile, cx, cy, 18.0, ink);
                    }
                }
            }
        }
    }

    pub(super) fn draw_phone_skins(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        a: &Page<'_>,
    ) {
        let Some(account) = a.account.as_ref() else {
            return;
        };
        let slots = self.backend.skin_slots(account);
        let microsoft = matches!(account, Account::Microsoft { .. });
        let capes = if microsoft {
            self.backend.capes()
        } else {
            CapeState::Idle
        };
        self.cape_strip_bounds.set(None);
        let portrait = self.portrait_skin_page(ui.ro().w, ui.ro().h);
        self.phone_skin.portrait.set(portrait);
        if portrait {
            self.draw_portrait_skins(ui, hits, a, account, &slots, &capes);
            return;
        }
        let (x, y, w, h) = (a.x, a.y, a.w, a.h);
        let side = w >= 330.0 && (h < 340.0 || w > h);
        let avatar = shell::launch_width(
            ui.ro().w - self.safe.left - self.safe.right,
            ui.ro().h - self.safe.top - self.safe.bottom,
            false,
        ) > 0.0;
        let split = (w * 0.41).round().min(w - 152.0);
        let (rx, rw) = if side {
            (x + split + 12.0, w - split - 12.0)
        } else {
            (x, w)
        };
        let columns = if rw >= TAP * SKIN_SLOTS as f32 + SLOT_GAP * (SKIN_SLOTS - 1) as f32 {
            SKIN_SLOTS
        } else {
            3
        };
        let rows = SKIN_SLOTS.div_ceil(columns) as f32;
        let gap = if side { 10.0 } else if h < 455.0 { 8.0 } else { 16.0 };
        let control_h = row_height(side || h < 455.0);
        let slot_h = if side {
            ((h - 2.0 * control_h - 2.0 * gap - (rows - 1.0) * SLOT_GAP) / rows)
                .floor().clamp(TAP, 60.0)
        } else if h >= 470.0 {
            64.0
        } else {
            TAP
        };
        let grid = slot_h * rows + SLOT_GAP * (rows - 1.0);
        let right_h = 2.0 * control_h + 2.0 * gap + grid;
        let short = side && right_h > h;
        let cape_below_stage = side && microsoft && !short
            && h < right_h + control_h + 49.0 + gap;
        let cape_height = if !microsoft {
            0.0
        } else if side {
            // In compact landscape keep the stage tall. All capes opens the same
            // gallery when their strip cannot fit below the stage clear of the dock.
            if (cape_below_stage && h >= 258.0) || !cape_below_stage {
                control_h + 49.0
            } else {
                control_h
            }
        } else if h >= right_h + 206.0 {
            103.0
        } else {
            control_h
        };
        let stage_h = if side {
            h - if short {
                control_h + gap
            } else if cape_below_stage {
                cape_height + gap
            } else {
                0.0
            }
        } else {
            (h - right_h - gap - if microsoft { cape_height + gap } else { 0.0 }).min(302.0)
        };
        let stage_h = stage_h.max(TAP);
        self.phone_stage(
            ui,
            hits,
            (x, y, if side { split } else { w }, stage_h),
            account,
            &slots,
            &capes,
            self.stage_look(false, false),
        );
        let title_y = if side { y } else { y + stage_h + gap };
        let avatar_w = if avatar { 48.0 } else { 0.0 };
        if avatar {
            self.draw_account_button(
                ui, hits, rx, title_y + (control_h - TAP) * 0.5, TAP, TAP, a.account, 0.0,
            );
        }
        let edit_w = (rw - avatar_w - 56.0).clamp(64.0, 112.0);
        let edit_x = rx + rw - edit_w;
        hits.push(HitRect {
            id: ButtonId::EditSkin,
            x: edit_x,
            y: title_y,
            w: edit_w,
            h: control_h,
        });
        if let Some(p) = ui.paint() {
            let text_x = rx + avatar_w;
            let text_w = edit_x - text_x - 4.0;
            label(
                p,
                (text_x, title_y, text_w, 23.0),
                &self.skin_name(&slots),
                if side { 15.0 } else { 18.0 },
                palette::text(),
            );
            let model = if self.skin_slim {
                tr("Slim")
            } else {
                tr("Classic")
            };
            label(
                p,
                (text_x, title_y + 23.0, text_w, 19.0),
                model,
                12.0,
                palette::muted(),
            );
            let pencil = edit_w >= 96.0;
            let padding = if pencil { 36.0 } else { 9.0 };
            p.border(
                edit_x,
                title_y + 5.0,
                edit_w,
                control_h - 10.0,
                (control_h - 10.0) * 0.5,
                color::hex(0xffffff, 75),
            );
            if pencil {
                widgets::draw_icon_pencil(p, edit_x + 20.0, title_y + control_h * 0.5, 16.0, palette::text());
            }
            let size = p.fit(
                Face::SemiBold,
                13.0,
                tr("Edit skin"),
                edit_w - padding - 7.0,
            );
            label(
                p,
                (edit_x + padding, title_y, edit_w - padding - 4.0, control_h),
                tr("Edit skin"),
                size,
                palette::text(),
            );
        }
        let grid_y = title_y + control_h + gap;
        self.phone_slots(ui, hits, (rx, grid_y, rw, slot_h), &slots, columns, 0, self.skin_slot, false);
        let switch = if short {
            (x, y + stage_h + gap, split, control_h)
        } else {
            (rx, grid_y + grid + gap, rw, control_h)
        };
        arms(ui, hits, switch, self.skin_slim);
        if microsoft && !short {
            let (left, top, width) = if cape_below_stage {
                (x, y + stage_h + gap, split)
            } else {
                (rx, title_y + right_h + gap, rw)
            };
            self.draw_cape_control(
                ui,
                hits,
                left,
                top,
                width,
                control_h,
                if cape_height - control_h - 5.0 >= TAP {
                    cape_height - control_h - 5.0
                } else {
                    0.0
                },
                &capes,
            );
        }
    }
}

impl MobileLauncher {
    // Both sheets replace only the overlay. Back from Capes reveals the same wardrobe draft.
    pub(super) fn draw_phone_appearance_sheet(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        safe: Bounds,
        account: &Option<Account>,
        frame: Option<super::phone_sheet_motion::Frame<bool>>,
    ) {
        self.panel_model.set(None);
        self.skin_drag_bounds.set(None);
        self.cape_strip_bounds.set(None);
        let cape = frame.map_or(self.cape_modal_open, |f| f.kind);
        if !cape && self.portrait_skin_page(ui.ro().w, ui.ro().h)
            && let Some(owner) = account.as_ref().filter(|a| !matches!(a, Account::Ely { .. }))
        {
            self.draw_portrait_wardrobe(ui, hits, safe, owner, frame);
            return;
        }
        let (left, top, width, height) = safe;
        let side = width >= 400.0 && height < 525.0;
        let w = width.min(if side { 600.0 } else { 510.0 });
        let full_h = (height - if side { 0.0 } else { SHEET_BOTTOM }).min(752.0);
        let owner = account.as_ref().filter(|a| !matches!(a, Account::Ely { .. }));
        let microsoft = matches!(owner, Some(Account::Microsoft { .. }));
        let capes = if microsoft { self.backend.capes() } else { CapeState::Idle };
        let pad = if side { 14.0 } else { 17.0 };
        let iw = w - 2.0 * pad;
        let h = if cape && !side && let CapeState::Ready(items) = &capes {
            single_row_cape_sheet(full_h, iw, Some(items.len() + 1))
        } else {
            full_h
        };
        let x = left + ((width - w) * 0.5).round();
        let rest_y = top + if side { (height - h) * 0.5 } else { height - h };
        // Only the strip above the Capes header takes the gesture. Model and tiles retain
        // their own drag behavior, and the measured resting frame stays fixed during motion.
        let actionable = frame.as_ref().is_none_or(|f| f.actionable());
        self.phone_skin.cape_grip.layout((actionable && cape && !side && self.portrait_skin_page(ui.ro().w, ui.ro().h)
            && owner.is_some() && h >= 24.0).then_some(GripFrame {
            x, top: rest_y, width: w, grip_height: 24.0, travel: (ui.ro().h - rest_y).max(1.0),
        }));
        let slide = frame.map_or(0.0, |f| f.slide(ui.ro().h - rest_y));
        let y = rest_y + slide + self.phone_skin.cape_grip.position(Instant::now());
        self.phone_skin.bounds.set(Some((x, y, w, h)));
        let ix = x + pad;
        let title_y = y + if side { 6.0 } else { 24.0 };
        let close = if cape {
            ButtonId::CloseCapes
        } else {
            ButtonId::CloseWardrobe
        };
        hits.push(HitRect {
            id: close,
            x: ix + iw - ACTION_TAP,
            y: title_y,
            w: ACTION_TAP,
            h: ACTION_TAP,
        });
        if let Some(p) = ui.paint() {
            p.rounded(x, y, w, h, 20.0, color::hex(0x1d1d20, 255));
            p.border(x, y, w, h, 20.0, palette::border());
            if !side {
                p.rounded(
                    x + w * 0.5 - 18.0,
                    y + 12.0,
                    36.0,
                    4.0,
                    2.0,
                    color::hex(0xffffff, 67),
                );
            }
            let title = if cape { tr("Capes") } else { tr("Wardrobe") };
            label(
                p,
                (ix, title_y, iw - ACTION_TAP, ACTION_TAP),
                title,
                21.0,
                palette::text(),
            );
            widgets::draw_icon_search(
                p,
                ix + iw - ACTION_TAP * 0.5,
                title_y + ACTION_TAP * 0.5,
                18.0,
                palette::body(),
                true,
            );
        }
        let Some(owner) = owner else { return };
        let slots = self.backend.skin_slots(owner);
        let gap = if side || h < 630.0 { SHEET_COMPACT_GAP } else { 18.0 };
        let control_h = row_height(side || h < 630.0);
        let by = if side { title_y + ACTION_TAP + 8.0 } else { y + SHEET_PORTRAIT_HEAD };
        let bottom = y + h - SHEET_BOTTOM;
        let body_h = bottom - by;
        let sw = if side { (iw * 0.42).round() } else { iw };
        let sh = if side {
            body_h - control_h - gap
        } else if cape {
            portrait_cape_preview(full_h)
        } else {
            let reserved = if microsoft && body_h >= 440.0 {
                105.0
            } else if microsoft {
                control_h
            } else {
                0.0
            };
            (body_h - 3.0 * control_h - 30.0 - 5.0 * gap - reserved).clamp(60.0, 308.0)
        };
        let portrait = self.portrait_skin_page(ui.ro().w, ui.ro().h);
        self.phone_stage(ui, hits, (ix, by, sw, sh), owner, &slots, &capes, self.stage_look(portrait, false));
        let name_y = by + sh + gap;
        let name = if cape {
            if let CapeState::Ready(items) = &capes {
                self.phone_cape_index(items)
                    .map_or_else(|| tr("None").to_owned(), |i| items[i].name.clone())
            } else {
                tr("Capes").to_owned()
            }
        } else {
            self.skin_name(&slots)
        };
        let action_w = (sw - 60.0).clamp(66.0, 104.0);
        if let Some(p) = ui.paint() {
            label(
                p,
                (ix, name_y, sw - action_w - 10.0, control_h),
                &name,
                if side { 14.0 } else { 16.0 },
                if cape {
                    palette::accent_star()
                } else {
                    palette::text()
                },
            );
        }
        let (id, title) = if cape {
            (ButtonId::TurnPhoneCape, tr("Turn around"))
        } else {
            (ButtonId::ResetSkinView, tr("Reset view"))
        };
        draw_button(
            ui,
            hits,
            id,
            ix + sw - action_w,
            name_y,
            action_w,
            control_h,
            Tone::Secondary,
            title,
        );
        let (rx, ry, rw) = if side {
            (ix + sw + 14.0, by, iw - sw - 14.0)
        } else {
            (ix, name_y + control_h + gap, iw)
        };
        let foot = bottom - control_h;
        if cape {
            self.phone_cape_grid(ui, hits, (rx, ry, rw, foot - ry - gap), &capes);
            let apply = matches!(&capes, CapeState::Ready(items) if self.phone_cape_change(items).is_some());
            let (id, title) = if apply {
                (ButtonId::ApplyPhoneCape, tr("Apply cape"))
            } else {
                (close, tr("Done"))
            };
            let button_w = if apply { 115.0 } else { 76.0 };
            draw_button(
                ui,
                hits,
                id,
                rx + rw - button_w,
                foot,
                button_w,
                control_h,
                Tone::Primary,
                title,
            );
            let error = self
                .phone_skin
                .cape
                .as_ref()
                .and_then(|s| s.error.as_deref());
            if let (Some(p), Some(error)) = (ui.paint(), error) {
                label(
                    p, (rx, foot, rw - button_w - 12.0, control_h), error, 12.0,
                    color::hex(0xff9b9b, 255),
                );
            }
            return;
        }
        arms(ui, hits, (rx, ry, rw, control_h), self.skin_slim);
        let caption_y = foot - 36.0;
        if microsoft {
            let header = ry + control_h + gap;
            let strip = (caption_y - header - control_h - 8.0).min(58.0);
            self.draw_cape_control(
                ui,
                hits,
                rx,
                header,
                rw,
                control_h,
                if strip >= TAP { strip } else { 0.0 },
                &capes,
            );
        }
        let saved = slots[self.skin_slot].as_ref();
        let can_apply = self.can_use_phone_skin(saved);
        let upload = self.backend.skin_upload();
        let mut error = self.skin_error.as_deref();
        if self.skin_retry
            && let SkinUpload::Failed(reason) = &upload
        {
            error = Some(reason);
        }
        let note = if let Some(reason) = error {
            Some(reason)
        } else if self.skin_uploading {
            Some(tr("Saving…"))
        } else if cfg!(all(target_os = "android", feature = "offline-qa")) {
            Some("QA sample · saved for this session")
        } else if !microsoft {
            Some(tr("Offline · saves on this device"))
        } else {
            None
        };
        if let (Some(p), Some(note)) = (ui.paint(), note) {
            label(
                p,
                (rx, caption_y, rw, 30.0),
                note,
                13.0,
                if error.is_some() {
                    color::hex(0xff9b9b, 255)
                } else {
                    palette::body()
                },
            );
        }
        let apply_w = (rw * 0.45).min(if can_apply { 112.0 } else { 82.0 });
        let footer_gap = 14.0;
        let pick_w = (rw - apply_w - footer_gap).min(142.0);
        if !self.skin_uploading {
            draw_button(
                ui,
                hits,
                ButtonId::PickSkin,
                rx + rw - apply_w - footer_gap - pick_w,
                foot,
                pick_w,
                control_h,
                Tone::Secondary,
                tr("Upload skin"),
            );
        }
        let (id, title) = if can_apply {
            (
                ButtonId::UseSkin,
                if self.skin_retry {
                    tr("Retry")
                } else {
                    tr("Use skin")
                },
            )
        } else {
            (close, tr("Done"))
        };
        draw_button(
            ui,
            hits,
            id,
            rx + rw - apply_w,
            foot,
            apply_w,
            control_h,
            Tone::Primary,
            title,
        );
    }

    fn phone_cape_grid(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        rect: Bounds,
        state: &CapeState,
    ) {
        let (x, y, w, h) = rect;
        let items = match state {
            CapeState::Ready(items) if !items.is_empty() => items,
            _ => {
                let note = match state {
                    CapeState::Ready(_) => tr("No capes on this account."),
                    CapeState::Failed(reason) => reason.as_str(),
                    _ => tr("Loading…"),
                };
                if let Some(p) = ui.paint() {
                    label(p, (x, y, w, TAP), note, 13.0, palette::body());
                }
                if matches!(state, CapeState::Failed(_)) {
                    draw_button(
                        ui,
                        hits,
                        ButtonId::RetryCapes,
                        x,
                        y + TAP + 4.0,
                        w,
                        TAP,
                        Tone::Secondary,
                        tr("Retry"),
                    );
                }
                return;
            }
        };
        let count = items.len() + 1;
        let columns = cape_grid_columns(w);
        let paged = count > columns * (((h + 6.0) / 64.0).floor().max(1.0) as usize);
        let available = h - if paged { TAP + 6.0 } else { 0.0 };
        let rows =
            (((available + 6.0) / 64.0).floor().max(1.0) as usize).min(count.div_ceil(columns));
        let per_page = rows * columns;
        let page = self.cape_page.min(count.div_ceil(per_page) - 1);
        let cw = ((w + 6.0) / columns as f32).floor() - 6.0;
        let ch = (((available + 6.0) / rows as f32).floor() - 6.0).clamp(TAP, CAPE_TILE_MAX);
        let active = self.phone_cape_index(items);
        for index in page * per_page..count.min((page + 1) * per_page) {
            let offset = index - page * per_page;
            let left = x + (offset % columns) as f32 * (cw + 6.0);
            let top = y + (offset / columns) as f32 * (ch + 6.0);
            let cape_index = index.checked_sub(1);
            hits.push(HitRect {
                id: ButtonId::UseCape(cape_index),
                x: left,
                y: top,
                w: cw,
                h: ch,
            });
            if let Some(p) = ui.paint() {
                let selected = cape_index == active;
                let fill = if selected {
                    palette::accent_fill()
                } else {
                    color::hex(0x252529, 255)
                };
                p.rounded(left, top, cw, ch, 10.0, fill);
                if selected {
                    p.border(left, top, cw, ch, 10.0, palette::accent());
                }
                let cx = left + cw * 0.5;
                let cy = top + (ch - 18.0) * 0.5;
                let name = if let Some(i) = cape_index {
                    if let Some(art) = self.backend.cape_art(&items[i].id) {
                        let zoom =
                            ((cw - 10.0) / art.width as f32).min((ch - 23.0) / art.height as f32);
                        capes::draw_cape_art(
                            p,
                            &art,
                            cx - zoom * art.width as f32 * 0.5,
                            cy - zoom * art.height as f32 * 0.5,
                            zoom,
                        );
                    }
                    items[i].name.as_str()
                } else {
                    widgets::draw_icon_ban(p, cx, cy, 15.0, palette::muted());
                    tr("None")
                };
                let name = truncate_to_fit(p, Face::Medium, 11.0, name, cw - 5.0);
                let tw = p.measure(Face::Medium, 11.0, &name);
                p.text_line(
                    Face::Medium,
                    11.0,
                    18.0,
                    cx - tw * 0.5,
                    top + ch - 19.0,
                    if selected {
                        palette::accent_star()
                    } else {
                        palette::body()
                    },
                    &name,
                );
            }
        }
        if paged {
            let top = y + h - TAP;
            for (next, show, left) in [
                (false, page > 0, x),
                (true, (page + 1) * per_page < count, x + w - TAP),
            ] {
                if show {
                    hits.push(HitRect {
                        id: ButtonId::CapePage(next),
                        x: left,
                        y: top,
                        w: TAP,
                        h: TAP,
                    });
                    if let Some(p) = ui.paint() {
                        draw_icon_chevron_x(
                            p,
                            left + 22.0,
                            top + 22.0,
                            11.0,
                            palette::text(),
                            !next,
                        );
                    }
                }
            }
            if let Some(p) = ui.paint() {
                let pages = format!("{} / {}", page + 1, count.div_ceil(per_page));
                let tw = p.measure(Face::Medium, 12.0, &pages);
                p.text_line(
                    Face::Medium,
                    12.0,
                    TAP,
                    x + (w - tw) * 0.5,
                    top,
                    palette::muted(),
                    &pages,
                );
            }
        }
    }
}
