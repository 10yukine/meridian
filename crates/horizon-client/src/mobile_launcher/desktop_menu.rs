//! Local menus keep their originating page alive; only explicit actions leave the launcher.
use super::contour_icons::{self as contour, Icon};
use super::phone_mod_actions::Command as ModAction;
use super::phone_profile_create::validated_name;
use crate::launcher_backend::{engines, profile_art};
use std::sync::Arc;
use super::{
    Account, ButtonId, Canvas, Face, HitRect, MobileLauncher, Route, Setup, Tone, Ui,
    VANILLA, account_short, color, desktop, draw_button, palette, tr, trf,
    truncate_to_fit, widgets,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LibraryOrder {
    #[default]
    Recents,
    Name,
    ModCount,
}

impl LibraryOrder {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Recents => tr("Recents"),
            Self::Name => tr("Name"),
            Self::ModCount => tr("Mod count"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Account,
    Profile,
    News,
    Release,
    Website,
    Discord,
    SignOut,
    ConfirmSignOut,
    Detail,
    MaximizeLibrary,
    StopDownload,
    ExpandWardrobe,
    CloseStudio,
    SwitchSkinProfiles,
    ProfileOptions,
    /// A scroll bar takes the mouse from what is under it, and so does the search's list.
    ScrollBar,
    DropDown,
    Create,
    NewProfile,
    EditProfile,
    ShareProfile,
    FocusName,
    /// What a new profile plays, chosen in its dialog.
    FormVanilla(bool),
    FormGame(&'static str),
    FormCover,
    SaveProfile,
    CloseNews,
    /// The profile after or before the active one, from the bottom bar.
    StepProfile(bool),
    Dismiss,
}

#[derive(Clone)]
pub(super) enum Menu {
    Account,
    News,
    Release,
    Sort,
    Create,
    SignOut {
        index: usize,
        account: Account,
    },
    Profile {
        id: String,
        anchor: (f32, f32),
    },
    PhoneDetail(super::phone_detail::Sheet),
    PhoneInstalled(super::phone_mod_actions::Sheet),
    ProfileForm {
        id: Option<String>,
        phone_detail: bool,
        name: String,
        error: Option<String>,
        /// What a new profile plays, for good.
        game: &'static str,
        vanilla: bool,
        /// Validated local image staged until a real profile ID exists.
        draft_cover: Option<Arc<profile_art::Art>>,
        cover_picking: bool,
    },
}

/// The fill of a dialog on the PC.
pub(super) const DIALOG: u32 = 0x282828;

impl Menu {
    pub(super) fn phone_sheet_kind(&self) -> Option<super::phone_sheet_motion::ProfileSheet> {
        use super::phone_sheet_motion::ProfileSheet;
        match self {
            Self::PhoneDetail(sheet) => Some(if sheet.notice { ProfileSheet::Share } else { ProfileSheet::Options }),
            Self::PhoneInstalled(sheet) => Some(if sheet.confirm { ProfileSheet::RemoveMod } else { ProfileSheet::Mod }),
            Self::ProfileForm { id: Some(_), phone_detail: true, .. } => Some(ProfileSheet::Name),
            _ => None,
        }
    }
}

impl MobileLauncher {
    pub(super) fn reset_profile_scroll(&mut self) {
        self.library.scroll.set(0.0);
        if self.profiles_page() {
            self.feed_scroll.set(0.0);
        }
    }

    pub(super) fn close_profile_search(&mut self) {
        self.library.query.clear();
        self.library.search_open = false;
        self.library.search_focused = false;
        self.reset_profile_scroll();
    }

    pub(super) fn reset_preview_view(&mut self) {
        (self.skin_yaw, self.skin_pitch) = (-0.44, 0.15);
    }

    pub(super) fn over_preview(&self, at: (f32, f32)) -> bool {
        self.panel_model
            .get()
            .is_some_and(|(x, y, w, h)| (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1))
    }

    pub(super) fn preview_name(&self, account: &Option<Account>, multiple: bool) -> String {
        if multiple {
            trf(
                "Skin {number}",
                &[("number", &(self.skin_slot + 1).to_string())],
            )
        } else {
            account
                .as_ref()
                .map_or(tr("Player"), account_short)
                .to_owned()
        }
    }

    /// Arrow keys belong to the model only after a press or drag on the visible stage.
    pub fn rotate_focused_preview(&mut self, right: bool) -> bool {
        if (!self.desktop && self.route != Route::Skins)
            || !self.library.model_focused
            || self.panel_model.get().is_none()
            || self.running_since.is_some() && !self.desktop
            || self.library.menu.is_some()
            || (self.desktop && self.cape_modal_open)
            || self.wants_text()
        {
            return false;
        }
        self.skin_yaw += if right { 0.25 } else { -0.25 };
        true
    }

    /// A right click on a profile in the left panel, or on a mod's or pack's row, opens its menu there.
    pub fn desktop_profile_context(&mut self, ui: &Ui) -> bool {
        if !self.desktop || self.library.menu.is_some() {
            return false;
        }
        let hits = self.layout(&mut Canvas::Hit(ui));
        let Some(layout) = self.library.layout.get() else {
            return false;
        };
        let page = layout.page();
        let row = hits.iter().find(|hit| {
            matches!(hit.id, ButtonId::PhoneModAction(super::phone_mod_actions::Command::Open(_)) | ButtonId::OpenInstalledPackMenu(_))
                && (hit.y - 8.0..hit.y + 48.0).contains(&ui.cursor.1)
                && (page.0..page.0 + page.2).contains(&ui.cursor.0)
        });
        if let Some(row) = row {
            if self.game_holds(row.id) {
                return true;
            }
            self.library.menu_anchor = ui.cursor;
            let (id, size) = (Some(row.id), (ui.w, ui.h));
            if !self.click_installed_pack_menu(id, ui.cursor, size) {
                self.click_phone_mod_action(id, ui.cursor, size);
            }
            return true;
        }
        let Some((x, y, w, h, _)) = self.library.bounds.get() else {
            return false;
        };
        if !(x..x + w).contains(&ui.cursor.0) || !(y..y + h).contains(&ui.cursor.1) {
            return false;
        }
        let Some(ButtonId::SelectProfile(index)) =
            hits.iter().find(|h| h.contains(ui.cursor)).map(|h| h.id)
        else {
            return false;
        };
        let Some(profile) = self.backend.profiles().get(index).cloned() else {
            return false;
        };
        self.navigate(ButtonId::SelectProfile(index));
        if self.backend.selected_profile() != profile.id {
            return false;
        }
        if !self.game_holds(ButtonId::ProfileOptions) {
            self.profile_menu(profile.id, ui.cursor);
        }
        true
    }

    fn profile_menu(&mut self, id: String, anchor: (f32, f32)) {
        if matches!(self.backend.setup(), Setup::Running(_)) {
            self.handle_button(ButtonId::ViewInstallScreen);
        } else {
            self.library.menu = Some(Menu::Profile { id, anchor });
        }
    }

    /// The phone's ellipsis acts on the current profile without navigating or selecting a row.
    pub(super) fn active_profile_menu(&mut self) {
        if self.running_since.is_some() || self.is_onboarding(&self.backend.accounts()) {
            return;
        }
        let (x, y) = self.library.menu_anchor;
        self.profile_menu(self.backend.selected_profile(), (x - 206.0, y + 24.0));
    }

    /// Scoped to the existing menu owner, not to a later selected profile.
    pub(super) fn desktop_profile_link_action(&mut self, id: &str, verified: bool) -> Option<super::Action> {
        if !self.desktop || self.running_since.is_some() || self.install_modal_open
            || self.is_onboarding(&self.backend.accounts()) || !self.backend.profiles().iter().any(|p| p.id == id)
        { return None; }
        if !verified {
            self.note(tr("Profile links are unavailable in this build."));
            return None;
        }
        match self.backend.export_profile_recipe(id).and_then(|recipe| recipe.share_url()) {
            Ok(url) => Some(super::Action::CopyDesktopProfileLink(url)),
            Err(_) => { self.note(tr("Could not prepare profile link.")); None }
        }
    }

    /// Show success only after the native clipboard accepts the canonical URL.
    pub fn finish_desktop_profile_link_copy(&mut self, copied: bool) {
        if self.desktop {
            self.note(tr(if copied { "Profile link copied." } else { "Could not copy profile link." }));
        }
    }

    pub(super) fn desktop_command(&mut self, command: Command, previous: Option<Menu>) {
        if !self.desktop
            && !matches!(
                command,
                Command::NewProfile
                    | Command::EditProfile
                    | Command::SaveProfile
                    | Command::FocusName
                    | Command::Dismiss
            )
        {
            return;
        }
        match command {
            Command::Account => self.library.menu = Some(Menu::Account),
            Command::News => self.library.menu = Some(Menu::News),
            Command::CloseNews => self.close_news(),
            Command::StepProfile(next) => {
                if self.running_since.is_none() && !matches!(self.backend.setup(), super::Setup::Running(_) | super::Setup::Failed { .. })
                    && let Some(i) = self.neighbour(&self.backend.profiles(), next) {
                    self.select_in_place(i);
                }
            }
            Command::Release => self.library.menu = Some(Menu::Release),
            Command::Create => self.library.menu = Some(Menu::Create),
            Command::SignOut => {
                if let Some(index) = self.backend.active_account() {
                    // Cancel returns to Accounts, whose own Back restores the origin.
                    if self.route != Route::AccountSwitcher {
                        self.handle_button(ButtonId::OpenAccountSwitcher);
                    }
                    self.ask_sign_out(index);
                }
            }
            Command::ConfirmSignOut => {
                if let Some(Menu::SignOut { index, account }) = previous
                    && self.backend.accounts().get(index) == Some(&account)
                {
                    self.forget_account(index);
                }
            }
            Command::Detail => {
                self.handle_button(ButtonId::GoHome);
                self.desktop_feed = false;
            }
            Command::Profile => {
                self.library.profile_overview = true;
                self.feed_scroll.set(0.0);
                self.mod_lists.set(None);
                self.profile_popup_open = false;
                self.mod_search_focused = false;
                self.route = Route::Skins;
            }
            Command::MaximizeLibrary => {
                self.library.maximized = !self.library.maximized;
                self.mod_search_focused = false;
            }
            Command::StopDownload => {
                // The transfer can finish between the last painted frame and the click.
                if self.running_since.is_none() && matches!(self.backend.setup(), super::Setup::Running(_)) {
                    self.handle_button(ButtonId::CancelSetup);
                }
            }
            Command::ExpandWardrobe => {
                self.handle_button(ButtonId::OpenSkins);
            }
            Command::CloseStudio => {
                if self.history_pos > 0 {
                    self.handle_button(ButtonId::DesktopHistory(false));
                } else {
                    self.handle_button(ButtonId::GoHome);
                }
            }
            Command::SwitchSkinProfiles => {
                if self.can_switch_studio_slots() {
                    self.library.studio_skin_anchor = super::desktop_skins::cycle_studio_page(
                        self.library.studio_skin_anchor, self.library.studio_skin_rows.get());
                }
            }
            Command::ProfileOptions => {
                if let Some((x, y, _, h)) = self.desk_pill.get() {
                    self.profile_menu(self.backend.selected_profile(), (x, y + h + 4.0));
                }
            }
            Command::NewProfile => self.open_profile_form(None),
            Command::EditProfile => {
                if let Some(Menu::Profile { id, .. }) = previous
                    && (self.desktop || id != VANILLA)
                    && id == self.backend.selected_profile()
                {
                    self.open_profile_form(Some(id));
                }
            }
            Command::ShareProfile => {}, // Returns an action in handle_button, no dialog.
            Command::SaveProfile => {
                if let Some(Menu::ProfileForm { id, phone_detail, name, game, vanilla, draft_cover, .. }) = previous {
                    self.save_profile_form(id, name, phone_detail, game, vanilla, draft_cover);
                }
            }
            Command::FocusName => {
                self.library.menu = previous;
                if self.android_profile_name_sheet_open() {
                    self.phone_detail_name.focus();
                }
            }
            Command::FormVanilla(_) | Command::FormGame(_) => {
                self.library.menu = previous;
                if let Some(Menu::ProfileForm { id: None, game, vanilla, error, .. }) = &mut self.library.menu {
                    *error = None;
                    match command {
                        Command::FormVanilla(on) => *vanilla = on,
                        Command::FormGame(version) if self.backend.offered_games().contains(&version) => *game = version,
                        _ => {}
                    }
                }
            }
            Command::FormCover => {
                // Existing profiles retain the existing cover editor; new
                // profiles take the direct native picker path.
                if let Some(Menu::ProfileForm { id: Some(id), .. }) = &previous
                    && *id == self.backend.selected_profile() {
                    self.open_profile_icon_for(id.clone());
                    self.library.form = previous.filter(|_| self.icon_editor.is_some());
                }
            }
            Command::ScrollBar | Command::DropDown => self.library.menu = previous,
            // The two links open in `handle_button`, which can hand out an address.
            Command::Dismiss | Command::Website | Command::Discord => {}
        }
    }

    pub(super) fn ask_sign_out(&mut self, index: usize) {
        if let Some(account) = self.backend.accounts().get(index).cloned() {
            self.library.menu = Some(Menu::SignOut { index, account });
        }
    }

    pub(super) fn forget_account(&mut self, index: usize) {
        if let Err(err) = self.backend.remove_account(index) {
            self.status_note = Some(err);
        } else {
            self.play_with_last_appearance = false;
            self.sync_skin_account();
            if self.backend.accounts().is_empty() {
                self.route = Route::Home;
                self.adding_account = false;
                self.close_profile_search();
                self.history.clear();
                self.history_pos = 0;
            }
        }
    }

    /// Opening or cancelling a dialog must never create a profile directory.
    pub(super) fn open_profile_form(&mut self, id: Option<String>) {
        self.open_profile_form_at(id, false);
    }

    pub(super) fn open_phone_detail_name(&mut self, id: String) {
        self.phone_detail_name.begin();
        self.open_profile_form_at(Some(id), true);
    }

    fn open_profile_form_at(&mut self, id: Option<String>, phone_detail: bool) {
        if matches!(self.backend.setup(), Setup::Running(_)) {
            self.handle_button(ButtonId::ViewInstallScreen);
            return;
        }
        let name = match id.as_ref() {
            None => String::new(),
            Some(id) => {
                let Some(profile) = self
                    .backend
                    .profiles()
                    .into_iter()
                    .find(|p| p.id == *id && (p.id != VANILLA || self.desktop && !phone_detail))
                else {
                    return;
                };
                profile.name
            }
        };
        self.mod_search_focused = false;
        self.library.menu = Some(Menu::ProfileForm {
            id,
            phone_detail,
            name,
            error: None,
            game: self.backend.offered_games().first().copied().unwrap_or(engines::MAIN),
            vanilla: false,
            draft_cover: None,
            cover_picking: false,
        });
    }

    pub(super) fn desktop_form_cover_picking(&self) -> bool {
        self.desktop && matches!(&self.library.menu,
            Some(Menu::ProfileForm { id: None, cover_picking: true, .. }))
    }

    /// Open the existing native image picker, not the artwork gallery. This
    /// draft owns the one-shot request until it returns.
    pub(super) fn pick_new_profile_cover(&mut self, mut previous: Option<Menu>) -> Option<super::Action> {
        let Some(Menu::ProfileForm { id: None, cover_picking, error, .. }) = &mut previous else {
            self.library.menu = previous;
            return None;
        };
        let action = if let Some(root) = self.pack_root.as_deref() {
            // Discard an earlier abandoned one-shot receipt.
            for _ in 0..3 {
                if profile_art::take_picked(root).is_none() { break; }
            }
            *cover_picking = true;
            *error = None;
            Some(super::Action::PickProfileIcon)
        } else {
            *error = Some(tr("Profile folder unavailable.").to_owned());
            None
        };
        self.library.menu = previous;
        action
    }

    fn save_profile_form(
        &mut self, id: Option<String>, name: String, phone_detail: bool, game: &'static str, vanilla: bool,
        draft_cover: Option<Arc<profile_art::Art>>,
    ) {
        let profiles = self.backend.profiles();
        // The built-in profile's name and identity are immutable. Its cover
        // is saved by the existing editor; Save returns to the profile.
        if self.desktop && !phone_detail && id.as_deref() == Some(VANILLA) {
            return;
        }
        let trimmed = name.trim();
        if phone_detail {
            let Some(owner) = id.as_deref() else { return; };
            let Some(current) = self.active_detail_for_sheet(owner) else { return; };
            if owner == VANILLA { return; }
            if trimmed == current.name {
                self.library.menu = Some(Menu::ProfileForm { id, phone_detail, name, error: None, game, vanilla,
                    draft_cover, cover_picking: false });
                return;
            }
        }
        let result = if trimmed.is_empty() {
            Err(tr("Choose a name for your profile.").to_owned())
        } else if profiles
            .iter()
            .any(|p| Some(&p.id) != id.as_ref() && p.name.eq_ignore_ascii_case(trimmed))
        {
            Err(tr("That profile name is already taken.").to_owned())
        } else if matches!(self.backend.setup(), Setup::Running(_)) {
            Err(tr("Wait for setup to finish.").to_owned())
        } else if id.is_none() && draft_cover.is_some() && self.pack_root.is_none() {
            Err(tr("Profile folder unavailable.").to_owned())
        } else if phone_detail && self.phone_detail_name.read_only() {
            Err(tr("Offline QA: no profile was renamed.").to_owned())
        } else if let Some(existing) = &id {
            if existing == VANILLA
                || *existing != self.backend.selected_profile()
                || !profiles.iter().any(|p| &p.id == existing)
            {
                return;
            }
            self.backend
                .rename_profile(existing, trimmed)
                .map(|()| existing.clone())
        } else if let Err(reason) = validated_name(trimmed, &profiles, &self.backend.setup()) {
            Err(reason.text().to_owned())
        } else if vanilla {
            self.backend.create_named_vanilla(trimmed, game)
        } else {
            self.backend.create_profile(trimmed, None, &[], game)
        };
        match result {
            // A rename updates the current row; preserve its tab and position.
            Ok(_) if id.is_some() => {}
            Ok(saved) => {
                // Persist upload only once a real profile ID exists. With no
                // upload, the established premade artwork remains untouched.
                let cover_error = draft_cover.as_deref().and_then(|art| self.save_draft_cover(&saved, art).err());
                if let Some(index) = self.backend.profiles().iter().position(|p| p.id == saved) {
                    if !self.desktop {
                        self.route = Route::Home;
                        self.profile_detail = true;
                    }
                    self.handle_button(ButtonId::SelectProfile(index));
                }
                if let Some(error) = cover_error {
                    self.note(format!("{}: {error}", tr("Profile created, but the cover could not be saved")));
                }
            }
            Err(reason) => {
                self.library.menu = Some(Menu::ProfileForm {
                    id,
                    phone_detail,
                    name,
                    error: Some(reason),
                    game,
                    vanilla,
                    draft_cover,
                    cover_picking: false,
                })
            }
        }
    }

    pub(super) fn draw_desktop_menu(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        menu: &Menu,
        frame: Option<super::phone_sheet_motion::Frame<super::phone_sheet_motion::ProfileSheet>>,
    ) {
        use ButtonId::{Desktop, OpenSourceCode};
        let trigger = match menu {
            Menu::Account => Some(Desktop(Command::Account)),
            Menu::News => Some(Desktop(Command::News)),
            Menu::Sort => Some(ButtonId::LibrarySort),
            Menu::Create => Some(Desktop(Command::Create)),
            _ => None,
        }
        .and_then(|id| hits.iter().find(|h| h.id == id).copied());
        hits.clear();
        if matches!(menu, Menu::Account | Menu::News) {
            hits.extend(trigger);
        }
        let w = ui.ro().w;
        let at = trigger.map_or((w - 16.0, 60.0), |r| (r.x + r.w, r.y + r.h + 6.0));
        match menu {
            Menu::Account => {
                let signed_in = self.backend.account();
                let label = signed_in.as_ref().map_or_else(
                    || tr("Sign in").to_owned(),
                    |a| trf("Sign out {name}", &[("name", account_short(a))]),
                );
                let last = if signed_in.is_some() {
                    Desktop(Command::SignOut)
                } else {
                    ButtonId::AddAccount
                };
                self.menu_rows(
                    ui,
                    hits,
                    (at.0 - 240.0, at.1),
                    240.0,
                    &[
                        (tr("Profile"), Some(Desktop(Command::Profile))),
                        (tr("Accounts"), Some(ButtonId::OpenAccountSwitcher)),
                        (tr("Runtime health"), Some(ButtonId::OpenHealthModal)),
                        (tr("Game log"), Some(ButtonId::OpenLog)),
                        (tr("Settings"), Some(ButtonId::OpenSettings)),
                        ("Discord", Some(Desktop(Command::Discord))),
                        ("GitHub", Some(OpenSourceCode)),
                        (&label, Some(last)),
                    ],
                );
            }
            Menu::Sort => {
                let anchor = trigger.map_or((16.0, 64.0), |r| (r.x, r.y + r.h + 2.0));
                let rows = [
                    LibraryOrder::Recents,
                    LibraryOrder::Name,
                    LibraryOrder::ModCount,
                ]
                .map(|order| (order.label(), Some(ButtonId::ChooseLibrarySort(order))));
                self.menu_rows(ui, hits, anchor, 198.0, &rows);
            }
            Menu::Create => {
                let anchor = trigger.map_or((16.0, 110.0), |r| (r.x, r.y + r.h + 8.0));
                self.create_menu(ui, hits, anchor);
            }
            Menu::News => {
                // Don't pass off the design fixture's four sample stories as real announcements.
                let label = format!(
                    "Meridian {} · {}",
                    crate::launcher_backend::VERSION,
                    tr("What's new")
                );
                self.menu_rows(
                    ui,
                    hits,
                    (at.0 - 262.0, at.1),
                    262.0,
                    &[
                        (&label, Some(Desktop(Command::Release))),
                        (tr("Check for updates"), Some(ButtonId::OpenUpdates)),
                    ],
                );
            }
            Menu::PhoneDetail(sheet) => self.draw_phone_detail_sheet(ui, hits, sheet, frame),
            Menu::PhoneInstalled(sheet) => self.draw_phone_installed_action_sheet(ui, hits, sheet, frame),
            Menu::Profile { id, anchor } => {
                let profiles = self.backend.profiles();
                let Some(index) = profiles.iter().position(|p| p.id == *id) else {
                    return;
                };
                let pin = (
                    if self.pinned(id) {
                        tr("Unpin profile")
                    } else {
                        tr("Pin profile")
                    },
                    Some(ButtonId::PinProfile(index)),
                );
                if *id == VANILLA && self.desktop {
                    self.menu_rows(ui, hits, *anchor, 242.0, &[
                        (tr("Edit profile"), Some(Desktop(Command::EditProfile))),
                        pin,
                        (tr("Share"), Some(Desktop(Command::ShareProfile))),
                    ]);
                } else if *id == VANILLA {
                    self.menu_rows(
                        ui,
                        hits,
                        *anchor,
                        242.0,
                        &[
                            (
                                tr("Create modded profile"),
                                Some(Desktop(Command::NewProfile)),
                            ),
                            pin,
                        ],
                    );
                } else if !self.desktop {
                    self.menu_rows(
                        ui,
                        hits,
                        *anchor,
                        224.0,
                        &[
                            (tr("Edit profile"), Some(Desktop(Command::EditProfile))),
                            pin,
                            (tr("Delete profile"), Some(ButtonId::DeleteTabProfile)),
                        ],
                    );
                } else {
                    let mut rows = vec![
                        (tr("Edit profile"), Some(Desktop(Command::EditProfile))),
                        pin,
                        (tr("Share"), Some(Desktop(Command::ShareProfile))),
                        (tr("Duplicate"), None),
                        (tr("Export"), None),
                        (tr("Delete profile"), Some(ButtonId::DeleteTabProfile)),
                    ];
                    // The PC only lists what works.
                    rows.retain(|(_, id)| id.is_some() || !self.desktop);
                    self.menu_rows(ui, hits, *anchor, 232.0, &rows);
                }
            }
            Menu::ProfileForm { id, name, error, game, vanilla, draft_cover, cover_picking, .. } if self.desktop => {
                self.profile_form(ui, hits, id.as_deref(), name, error.as_deref(), (*vanilla, game),
                    draft_cover.as_deref(), *cover_picking);
            }
            Menu::ProfileForm { id, phone_detail, name, error, .. } => {
                if *phone_detail && self.android_add_sheet_enabled() && let Some(owner) = id {
                    self.draw_phone_detail_name(ui, hits, owner, name, error.as_deref(), frame);
                    return;
                }
                let create = id.is_none();
                if !self.desktop && ui.ro().h - self.safe.top - self.safe.bottom < 266.0 {
                    self.draw_short_profile_form(ui, hits, name, error.as_deref(), create);
                    return;
                }
                let (x, y, width) = self.menu_dialog(
                    ui,
                    hits,
                    248.0,
                    if create {
                        tr("Create profile")
                    } else {
                        tr("Edit profile")
                    },
                );
                if let Some(p) = ui.paint() {
                    p.text_line(
                        Face::Medium,
                        13.0,
                        22.0,
                        x,
                        y + 64.0,
                        palette::body(),
                        tr("Profile name"),
                    );
                    if let Some(error) = error {
                        let fit = truncate_to_fit(p, Face::Medium, 13.0, error, width);
                        p.text_line(
                            Face::Medium,
                            13.0,
                            30.0,
                            x,
                            y + 136.0,
                            color::hex(0xff9ba6, 255),
                            &fit,
                        );
                    }
                }
                widgets::draw_input_pill(
                    ui,
                    hits,
                    Desktop(Command::FocusName),
                    x,
                    y + 88.0,
                    width,
                    44.0,
                    "",
                    name,
                    true,
                );
                self.menu_buttons(
                    ui,
                    hits,
                    (x, y + 182.0, width),
                    Desktop(Command::SaveProfile),
                    Tone::Primary,
                    if create { tr("Create") } else { tr("Save") },
                );
            }
            Menu::SignOut { account, .. } => {
                let title = trf("Sign out {name}?", &[("name", account_short(account))]);
                let message = tr("Remove this account from the launcher on this device?");
                if self.desktop {
                    let yes = (Some(Desktop(Command::ConfirmSignOut)), Tone::Delete, tr("Sign out"));
                    self.menu_question(ui, hits, &title, message, yes, Desktop(Command::Dismiss));
                    return;
                }
                let (x, y, width) = self.menu_dialog(ui, hits, 202.0, &title);
                menu_message(ui, x, y + 68.0, width, message);
                self.menu_buttons(
                    ui,
                    hits,
                    (x, y + 136.0, width),
                    Desktop(Command::ConfirmSignOut),
                    Tone::Danger,
                    tr("Sign out"),
                );
            }
            Menu::Release => {
                let message = tr("See the latest Meridian release notes on GitHub.");
                let notes = (Some(ButtonId::ReleaseNotes), Tone::Answer, tr("Release notes"));
                self.menu_question(ui, hits, tr("What's new"), message, notes, Desktop(Command::Dismiss));
            }
        }
    }

    pub(super) fn menu_rows(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        anchor: (f32, f32),
        width: f32,
        rows: &[(&str, Option<ButtonId>)],
    ) {
        // The PC's menus are tighter and flat; the phone's have rows for a finger and a border.
        let (pitch, pad, lead, size) = if self.desktop { (32.0_f32, 8.0, 41.0, 14.0) } else { (46.0, 6.0, 37.0, 13.5) };
        let safe = self.safe;
        let margin = 8.0;
        let x0 = safe.left + margin;
        let y0 = safe.top + margin;
        let right = (ui.ro().w - safe.right - margin).max(x0);
        let bottom = (ui.ro().h - safe.bottom - margin).max(y0);
        let width = width.min(right - x0);
        let row_h = pitch.min(((bottom - y0 - 2.0 * pad) / rows.len() as f32).max(1.0));
        let height = 2.0 * pad + row_h * rows.len() as f32;
        let x = anchor.0.clamp(x0, (right - width).max(x0));
        let y = anchor.1.clamp(y0, (bottom - height).max(y0));
        self.library.menu_bounds.set(Some((x, y, width, height)));
        if let Some(p) = ui.paint() {
            if self.desktop {
                popover(p, x, y, width, height, palette::raised());
            } else {
                p.rounded(x - 3.0, y - 1.0, width + 6.0, height + 6.0, 14.0, color::hex(0x000000, 92));
                p.rounded(x, y, width, height, 11.0, color::hex(0x252529, 255));
                p.border(x, y, width, height, 11.0, palette::border());
            }
        }
        for (i, &(label, id)) in rows.iter().enumerate() {
            let row = HitRect {
                id: id.unwrap_or(ButtonId::Desktop(Command::Dismiss)),
                x: x + pad,
                y: y + pad + i as f32 * row_h,
                w: width - 2.0 * pad,
                h: row_h,
            };
            if let Some(p) = ui.paint() {
                let active = match id {
                    Some(ButtonId::ChooseLibrarySort(order)) => self.library.order == order,
                    Some(ButtonId::SetInstalledOrder(order)) => self.installed_order == order,
                    Some(ButtonId::ToggleInstalledEnabled) => self.installed_enabled_only,
                    _ => false,
                };
                if id.is_some() && row.contains(p.cursor) || active && self.desktop {
                    let fill = if self.desktop { palette::pill() } else { color::hex(0xffffff, 24) };
                    p.rounded(row.x, row.y, row.w, row.h, if self.desktop { 4.0 } else { 6.0 }, fill);
                }
                let cy = row.y + row.h * 0.5;
                let cx = row.x + 20.0;
                let ink = match id {
                    None => color::hex(0xffffff, 91),
                    Some(
                        ButtonId::Desktop(Command::SignOut) | ButtonId::DeleteTabProfile
                        | ButtonId::AskRemoveInstalledPack | ButtonId::PhoneModAction(ModAction::AskRemove),
                    ) => color::hex(0xff9ba6, 255),
                    _ if active => palette::accent(),
                    _ => palette::text(),
                };
                if active {
                    widgets::draw_icon_check(p, cx, cy, if self.desktop { 16.0 } else { 15.0 }, ink);
                } else if let Some(id) = id {
                    let icon = match id {
                        ButtonId::ChooseLibrarySort(_) => ButtonId::LibrarySort,
                        ButtonId::Desktop(Command::Release) => ButtonId::ReleaseNotes,
                        _ => id,
                    };
                    // This shared menu also hosts the portrait Profiles sort picker.
                    // Keep unrelated menu rows and desktop glyphs as they were.
                    let painted = matches!(id, ButtonId::ChooseLibrarySort(_))
                        && self.android_add_sheet_enabled()
                        && contour::draw(p, Icon::Sort, cx, cy, 18.0, ink);
                    // The PC's order menus mark the chosen row; the others need no picture.
                    let plain = self.desktop && matches!(
                        id, ButtonId::ChooseLibrarySort(_) | ButtonId::SetInstalledOrder(_) | ButtonId::ToggleInstalledEnabled
                    );
                    if !painted && !plain {
                        desktop::icon(p, icon, cx, cy, 16.0, ink);
                    }
                }
                let fit = truncate_to_fit(p, Face::Medium, size, label, row.w - lead - 11.0);
                p.text_line(Face::Medium, size, row.h, row.x + lead, row.y, ink, &fit);
            }
            if id.is_some() {
                hits.push(row);
            }
        }
    }

    /// What the Create button offers: a round icon, a title and a line about it.
    fn create_menu(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, anchor: (f32, f32)) {
        let rows = [
            (Command::NewProfile, ButtonId::OpenMods, tr("New profile"), tr("With its own mods, packs and worlds")),
            (Command::Dismiss, ButtonId::OpenInstalledImport, tr("Import"), tr("Mods, packs or worlds from this PC")),
        ];
        let (w, h) = (350.0_f32.min(ui.ro().w - 16.0), 12.0 + 64.0 * rows.len() as f32);
        let x = anchor.0.min(ui.ro().w - 8.0 - w);
        let y = anchor.1.min(ui.ro().h - 8.0 - h);
        self.library.menu_bounds.set(Some((x, y, w, h)));
        if let Some(p) = ui.paint() {
            popover(p, x, y, w, h, color::hex(DIALOG, 255));
        }
        for (i, (command, picture, title, about)) in rows.into_iter().enumerate() {
            let id = if command == Command::Dismiss { picture } else { ButtonId::Desktop(command) };
            let row = HitRect { id, x: x + 6.0, y: y + 6.0 + 64.0 * i as f32, w: w - 12.0, h: 64.0 };
            big_row(ui, hits, row, picture, title, about);
        }
    }

    /// The PC's dialog for a new or an existing profile: cover, name and what it plays.
    fn profile_form(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        id: Option<&str>, name: &str, error: Option<&str>, (vanilla, game): (bool, &'static str),
        draft_cover: Option<&profile_art::Art>, cover_picking: bool,
    ) {
        const PICTURE: f32 = 180.0;
        let first_hit = hits.len();
        let name_locked = id == Some(VANILLA);
        let (sw, sh) = (ui.ro().w, ui.ro().h);
        let (w, h) = (524.0_f32.min(sw - 32.0), 340.0_f32.min(sh - 16.0));
        let (x, y) = (((sw - w) * 0.5).round(), ((sh - h) * 0.5).round());
        self.library.menu_bounds.set(Some((x, y, w, h)));
        let cover = HitRect { id: ButtonId::Desktop(Command::FormCover), x: x + 24.0, y: y + 77.0, w: PICTURE, h: PICTURE };
        let (fx, fw) = (cover.x + PICTURE + 16.0, w - PICTURE - 64.0);
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            p.rounded(0.0, 0.0, sw, sh, 0.0, color::hex(0x000000, 151));
            popover(p, x, y, w, h, color::hex(DIALOG, 255));
            let title = if id.is_some() { tr("Edit profile") } else { tr("New profile") };
            p.text_line(Face::SemiBold, 24.0, 32.0, x + 24.0, y + 22.0, palette::text(), title);
            if let Some(id) = id {
                self.draw_cover(p, id, cover.x, cover.y, PICTURE);
                if cover.contains(p.cursor) {
                    desktop::choose_cover(p, cover.x, cover.y, PICTURE);
                }
            } else if let Some(art) = draft_cover {
                p.profile_cover(art, cover.x, cover.y, PICTURE, false);
                if cover.contains(p.cursor) && !cover_picking {
                    desktop::choose_cover(p, cover.x, cover.y, PICTURE);
                }
            } else {
                let lit = cover.contains(p.cursor) && !cover_picking;
                p.rounded(cover.x, cover.y, PICTURE, PICTURE, 4.0,
                    color::hex(if lit { 0x484848 } else { 0x3e3e3e }, 255));
                let ink = if lit { palette::text() } else { palette::value() };
                widgets::draw_icon_pencil(p, cover.x + 90.0, cover.y + 78.0, 38.0, ink);
                let label = tr(if cover_picking { "Choosing image..." } else { "Choose cover" });
                let fit = truncate_to_fit(p, Face::Medium, 14.0, label, PICTURE - 16.0);
                let tw = p.measure(Face::Medium, 14.0, &fit);
                p.text_line(Face::Medium, 14.0, 20.0, cover.x + (PICTURE - tw) * 0.5,
                    cover.y + 112.0, ink, &fit);
            }
            if let Some(error) = error {
                let line = truncate_to_fit(p, Face::Medium, 13.0, error, w - 180.0);
                p.text_line(Face::Medium, 13.0, 48.0, x + 24.0, y + h - 72.0, color::hex(0xff9ba6, 255), &line);
            }
        }
        hits.push(cover);
        desktop::tool(ui, hits, ButtonId::Desktop(Command::Dismiss), x + w - 48.0, y + 21.0, 32.0);
        let field = HitRect { id: ButtonId::Desktop(Command::FocusName), x: fx, y: cover.y, w: fw, h: 40.0 };
        if let Some(p) = ui.paint() {
            p.rounded(field.x, field.y, field.w, field.h, 4.0, color::hex(0x3e3e3e, 255));
            let (text, ink) = if name_locked { (name, palette::value()) }
                else if name.is_empty() { (tr("Profile name"), palette::value()) } else { (name, palette::text()) };
            desktop::field_text(p, fx + 12.0, field.y, fw - 24.0, 40.0, 14.0, text, ink,
                (!name_locked).then_some(!name.is_empty()));
        }
        if !name_locked { hits.push(field); }
        let heading = |ui: &mut Canvas<'_, '_>, y: f32, text: &str| {
            if let Some(p) = ui.paint() {
                p.text_line(Face::Regular, 14.0, 20.0, fx, y, palette::value(), text);
            }
        };
        if let Some(id) = id {
            let profile = self.backend.profiles().into_iter().find(|p| p.id == id);
            heading(ui, cover.y + 58.0, tr("Minecraft version"));
            if let (Some(p), Some(profile)) = (ui.paint(), profile) {
                p.text_line(Face::Regular, 16.0, 24.0, fx, cover.y + 80.0, palette::text(), &profile.game);
            }
        } else {
            let form = ButtonId::Desktop;
            heading(ui, cover.y + 56.0, tr("Profile type"));
            desktop::chips(ui, hits, fx, cover.y + 80.0, fw, &[
                (form(Command::FormVanilla(false)), tr("Modded"), !vanilla),
                (form(Command::FormVanilla(true)), tr("Vanilla"), vanilla),
            ]);
            heading(ui, cover.y + 124.0, tr("Minecraft version"));
            let games: Vec<_> = self.backend.offered_games().iter()
                .map(|&version| (form(Command::FormGame(version)), version, version == game)).collect();
            desktop::chips(ui, hits, fx, cover.y + 148.0, fw, &games);
        }
        let label = if id.is_some() { tr("Save") } else { tr("Create") };
        let save = (ui.ro().measure(Face::SemiBold, 15.0, label) + 56.0).max(100.0);
        draw_button(
            ui, hits, ButtonId::Desktop(Command::SaveProfile), x + w - 24.0 - save, y + h - 72.0, save, 48.0,
            Tone::Answer, label,
        );
        if cover_picking { hits.truncate(first_hit); }
    }

    /// A question of the PC's in the middle of the dimmed window.
    pub(super) fn menu_question(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, title: &str, body: &str,
        yes: (Option<ButtonId>, Tone, &str), no: ButtonId,
    ) {
        let (w, h) = (ui.ro().w, ui.ro().h);
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, 151));
        }
        let card = question_card(ui, hits, (0.0, 0.0, w, h), title, body, yes, (no, tr("Cancel")));
        self.library.menu_bounds.set(Some(card));
    }

    /// A question in the dialog area `at`: a card of its own on the PC.
    pub(super) fn question(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, at: (f32, f32, f32, f32), title: &str, body: &str,
        yes: (ButtonId, Tone, &str), no: (ButtonId, &str),
    ) {
        if self.desktop {
            question_card(ui, hits, at, title, body, (Some(yes.0), yes.1, yes.2), no);
        } else {
            widgets::draw_question(ui, hits, at, title, body, yes, no);
        }
    }

    fn menu_dialog(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        height: f32,
        title: &str,
    ) -> (f32, f32, f32) {
        let (w, h) = (ui.ro().w, ui.ro().h);
        let safe = self.safe;
        let width = (w - safe.left - safe.right - 32.0).min(452.0);
        let x = safe.left + (w - safe.left - safe.right - width) * 0.5;
        let y = safe.top + (h - safe.top - safe.bottom - height) * 0.5;
        self.library.menu_bounds.set(Some((x, y, width, height)));
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, 151));
            p.rounded(x, y, width, height, 18.0, color::hex(0x1c1c20, 255));
            p.border(x, y, width, height, 18.0, palette::border());
            let fit = truncate_to_fit(p, Face::SemiBold, 21.0, title, width - 88.0);
            p.text_line(
                Face::SemiBold,
                21.0,
                44.0,
                x + 23.0,
                y + 12.0,
                palette::text(),
                &fit,
            );
        }
        desktop::tool(
            ui,
            hits,
            ButtonId::Desktop(Command::Dismiss),
            x + width - 57.0,
            y + 14.0,
            40.0,
        );
        (x + 23.0, y, width - 46.0)
    }

    /// The landscape IME can leave less than 170 dp. Never strand Save below the keyboard.
    fn draw_short_profile_form(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        name: &str,
        error: Option<&str>,
        create: bool,
    ) {
        let (w, h) = (ui.ro().w, ui.ro().h);
        let safe = self.safe;
        let width = (w - safe.left - safe.right - 16.0).min(494.0);
        let height = (h - safe.top - safe.bottom - 8.0).min(154.0);
        let x = safe.left + (w - safe.left - safe.right - width) * 0.5;
        let y = safe.top + (h - safe.top - safe.bottom - height) * 0.5;
        self.library.menu_bounds.set(Some((x, y, width, height)));
        let show_header = height >= 136.0;
        let by = if show_header { y + 35.0 } else { y + 5.0 };
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, 151));
            p.rounded(x, y, width, height, 14.0, palette::card_solid());
            if show_header {
                let title = error.unwrap_or(if create {
                    tr("Create profile")
                } else {
                    tr("Edit profile")
                });
                let fit = truncate_to_fit(p, Face::SemiBold, 14.0, title, width - 24.0);
                p.text_line(
                    Face::SemiBold,
                    14.0,
                    34.0,
                    x + 12.0,
                    y,
                    if error.is_some() {
                        color::hex(0xff9ba6, 255)
                    } else {
                        palette::text()
                    },
                    &fit,
                );
            }
        }
        let save = if create { tr("Create") } else { tr("Save") };
        if height >= 100.0 {
            widgets::draw_input_pill(
                ui,
                hits,
                ButtonId::Desktop(Command::FocusName),
                x + 10.0,
                by,
                width - 20.0,
                44.0,
                "",
                name,
                true,
            );
            self.menu_buttons(
                ui,
                hits,
                (x + 10.0, by + 49.0, width - 20.0),
                ButtonId::Desktop(Command::SaveProfile),
                Tone::Primary,
                save,
            );
        } else {
            let button = (width * 0.22).min(92.0);
            let row = (height - 10.0).min(44.0);
            widgets::draw_input_pill(
                ui,
                hits,
                ButtonId::Desktop(Command::FocusName),
                x + 8.0,
                by,
                width - button - 64.0,
                row,
                "",
                name,
                true,
            );
            draw_button(
                ui,
                hits,
                ButtonId::Desktop(Command::SaveProfile),
                x + width - button - 50.0,
                by,
                button,
                row,
                Tone::Primary,
                save,
            );
            desktop::tool(
                ui,
                hits,
                ButtonId::Desktop(Command::Dismiss),
                x + width - 46.0,
                by,
                row,
            );
        }
    }

    fn menu_buttons(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        area: (f32, f32, f32),
        primary: ButtonId,
        tone: Tone,
        label: &str,
    ) {
        let (x, y, width) = area;
        let w = (width - 12.0) * 0.5;
        draw_button(
            ui,
            hits,
            ButtonId::Desktop(Command::Dismiss),
            x,
            y,
            w,
            42.0,
            Tone::Secondary,
            tr("Cancel"),
        );
        draw_button(ui, hits, primary, x + w + 12.0, y, w, 42.0, tone, label);
    }
}

/// The plate of a menu or a dialog on the PC, over a soft shadow.
pub(super) fn popover(p: &mut Ui, x: f32, y: f32, w: f32, h: f32, fill: u32) {
    p.shadow(x, y + 16.0, w, h, 8.0, 24.0, 77);
    p.shadow(x, y + 6.0, w, h, 8.0, 8.0, 51);
    p.rounded(x, y, w, h, 8.0, fill);
}

/// A menu's row with a round picture, 64 high: what it does and a line about it.
pub(super) fn big_row(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, row: HitRect, picture: ButtonId, title: &str, about: &str,
) {
    if let Some(p) = ui.paint() {
        if row.contains(p.cursor) {
            p.rounded(row.x, row.y, row.w, row.h, 4.0, color::hex(0xffffff, 26));
        }
        p.rounded(row.x + 6.0, row.y + 8.0, 48.0, 48.0, 24.0, color::hex(0x3e3e3e, 255));
        desktop::icon(p, picture, row.x + 30.0, row.y + 32.0, 24.0, palette::text());
        let room = row.w - 80.0;
        let title = truncate_to_fit(p, Face::SemiBold, 16.0, title, room);
        p.text_line(Face::SemiBold, 16.0, 22.0, row.x + 67.0, row.y + 10.0, palette::text(), &title);
        let about = truncate_to_fit(p, Face::Regular, 14.0, about, room);
        p.text_line(Face::Regular, 14.0, 20.0, row.x + 67.0, row.y + 33.0, palette::value(), &about);
    }
    hits.push(row);
}

/// A question on the PC, centred in `at`: 420 wide, its answers at the right. Returns its place.
fn question_card(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w, h): (f32, f32, f32, f32), title: &str, body: &str,
    (yes, tone, yes_label): (Option<ButtonId>, Tone, &str), (no, no_label): (ButtonId, &str),
) -> (f32, f32, f32, f32) {
    const PAD: f32 = 32.0;
    let card_w = 420.0_f32.min(w - 16.0);
    let room = card_w - 2.0 * PAD;
    let wrap = |ui: &Ui, face, size, text: &str, most: usize| {
        let mut lines = widgets::wrap_lines(ui, face, size, text, room);
        lines.truncate(most);
        // A path or an address can be one word longer than the card.
        lines.iter().map(|line| truncate_to_fit(ui, face, size, line, room)).collect::<Vec<_>>()
    };
    let titles = wrap(ui.ro(), Face::SemiBold, 24.0, title, 2);
    let used = 28.0 + 32.0 * titles.len() as f32 + 9.0;
    let most = ((h - used - 112.0) / 20.0).clamp(1.0, 6.0) as usize;
    let lines = wrap(ui.ro(), Face::Regular, 14.0, body, most);
    let card_h = used + 20.0 * lines.len() as f32 + 112.0;
    let (x, y) = ((x + (w - card_w) * 0.5).round(), (y + ((h - card_h) * 0.5).max(0.0)).round());
    if let Some(p) = ui.paint() {
        popover(p, x, y, card_w, card_h, color::hex(DIALOG, 255));
        for (i, line) in titles.iter().enumerate() {
            p.text_line(Face::SemiBold, 24.0, 32.0, x + PAD, y + 28.0 + 32.0 * i as f32, palette::text(), line);
        }
        for (i, line) in lines.iter().enumerate() {
            p.text_line(Face::Regular, 14.0, 20.0, x + PAD, y + used + 20.0 * i as f32, palette::body(), line);
        }
    }
    let answer = |ui: &Ui, label: &str| ui.measure(Face::SemiBold, 15.0, label) + 56.0;
    let (yes_w, no_w) = (answer(ui.ro(), yes_label).max(112.0), answer(ui.ro(), no_label));
    let (yes_x, by) = (x + card_w - PAD - yes_w, y + card_h - 80.0);
    draw_button(ui, hits, no, (yes_x - 8.0 - no_w).max(x + 8.0), by, no_w, 48.0, Tone::Plain, no_label);
    if let Some(yes) = yes {
        draw_button(ui, hits, yes, yes_x, by, yes_w, 48.0, tone, yes_label);
    }
    (x, y, card_w, card_h)
}

fn menu_message(ui: &mut Canvas<'_, '_>, x: f32, y: f32, w: f32, message: &str) {
    if let Some(p) = ui.paint() {
        for (i, line) in widgets::wrap_lines(p, Face::Regular, 15.0, message, w)
            .iter()
            .take(3)
            .enumerate()
        {
            p.text_line(
                Face::Regular,
                15.0,
                20.0,
                x,
                y + i as f32 * 20.0,
                palette::body(),
                line,
            );
        }
    }
}
