//! Local menus keep their originating page alive; only explicit actions leave the launcher.
use super::contour_icons::{self as contour, Icon};
use super::{
    Account, ButtonId, Canvas, Face, HitRect, MobileLauncher, Page, Route, Setup, Tone, Ui,
    VANILLA, account_provider_tag, account_short, color, desktop, draw_button, palette, tr, trf,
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
    ExpandWardrobe,
    ProfileOptions,
    ProfileRowOptions(usize),
    NewProfile,
    EditProfile,
    FocusName,
    SaveProfile,
    Dismiss,
}

#[derive(Clone)]
pub(super) enum Menu {
    Account,
    News,
    Release,
    Website,
    Discord,
    Sort,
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
    },
}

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
        self.library.offset = 0;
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
            || self.running_since.is_some()
            || self.library.menu.is_some()
            || (self.desktop && self.cape_modal_open)
            || self.wants_text()
        {
            return false;
        }
        self.skin_yaw += if right { 0.25 } else { -0.25 };
        true
    }

    /// Match the sidebar's context click, never the profile picker, feed cards or a pin button.
    pub fn desktop_profile_context(&mut self, ui: &Ui) -> bool {
        if !self.desktop || self.running_since.is_some() || self.library.menu.is_some() {
            return false;
        }
        let hits = self.layout(&mut Canvas::Hit(ui));
        if self.library.layout.get().is_none() {
            return false;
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
        self.profile_menu(profile.id, ui.cursor);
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
            Command::Release => self.library.menu = Some(Menu::Release),
            Command::Discord => self.library.menu = Some(Menu::Discord),
            Command::Website => self.library.menu = Some(Menu::Website),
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
            Command::ExpandWardrobe => {
                self.handle_button(ButtonId::EditSkin);
            }
            Command::ProfileOptions => {
                if let Some((x, y, _, h)) = self.desk_pill.get() {
                    self.profile_menu(self.backend.selected_profile(), (x, y + h + 4.0));
                }
            }
            Command::ProfileRowOptions(index) => {
                if let Some(profile) = self.backend.profiles().get(index).cloned() {
                    if let Err(error) = self.backend.select_profile(&profile.id) {
                        self.status_note = Some(error);
                    } else {
                        self.mods_profile_id = Some(profile.id.clone());
                        self.refresh_pack_view();
                        self.profile_menu(profile.id, self.library.menu_anchor);
                    }
                }
            }
            Command::NewProfile => self.open_profile_form(None),
            Command::EditProfile => {
                if let Some(Menu::Profile { id, .. }) = previous
                    && id != VANILLA
                    && id == self.backend.selected_profile()
                {
                    self.open_profile_form(Some(id));
                }
            }
            Command::SaveProfile => {
                if let Some(Menu::ProfileForm { id, phone_detail, name, .. }) = previous {
                    self.save_profile_form(id, name, phone_detail);
                }
            }
            Command::FocusName => {
                self.library.menu = previous;
                if self.android_profile_name_sheet_open() {
                    self.phone_detail_name.focus();
                }
            }
            Command::Dismiss => {}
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
                    .find(|p| p.id == *id && p.id != VANILLA)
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
        });
    }

    fn save_profile_form(&mut self, id: Option<String>, name: String, phone_detail: bool) {
        let profiles = self.backend.profiles();
        let trimmed = name.trim();
        if phone_detail {
            let Some(owner) = id.as_deref() else { return; };
            let Some(current) = self.active_detail_for_sheet(owner) else { return; };
            if owner == VANILLA { return; }
            if trimmed == current.name {
                self.library.menu = Some(Menu::ProfileForm { id, phone_detail, name, error: None });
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
        } else {
            self.backend.create_profile(trimmed, None, &[], crate::launcher_backend::engines::MAIN)
        };
        match result {
            // A rename updates the current row; preserve its tab and position.
            Ok(_) if id.is_some() => {}
            Ok(saved) => {
                if let Some(index) = self.backend.profiles().iter().position(|p| p.id == saved) {
                    if !self.desktop {
                        self.route = Route::Home;
                        self.profile_detail = true;
                    }
                    self.handle_button(ButtonId::SelectProfile(index));
                }
            }
            Err(reason) => {
                self.library.menu = Some(Menu::ProfileForm {
                    id,
                    phone_detail,
                    name,
                    error: Some(reason),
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
                if *id == VANILLA {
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
                    self.menu_rows(
                        ui,
                        hits,
                        *anchor,
                        232.0,
                        &[
                            (tr("Edit profile"), Some(Desktop(Command::EditProfile))),
                            pin,
                            (tr("Duplicate"), None),
                            (tr("Export"), None),
                            (tr("Delete profile"), Some(ButtonId::DeleteTabProfile)),
                        ],
                    );
                }
            }
            Menu::ProfileForm { id, phone_detail, name, error } => {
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
                let (x, y, width) = self.menu_dialog(ui, hits, 202.0, &title);
                menu_message(
                    ui,
                    x,
                    y + 68.0,
                    width,
                    tr("Remove this account from the launcher on this device?"),
                );
                self.menu_buttons(
                    ui,
                    hits,
                    (x, y + 136.0, width),
                    Desktop(Command::ConfirmSignOut),
                    Tone::Danger,
                    tr("Sign out"),
                );
            }
            Menu::Website | Menu::Discord | Menu::Release => {
                let (title, message, button, label) = match menu {
                    Menu::Website => (
                        tr("Meridian Website"),
                        tr("The official Meridian website is coming soon."),
                        OpenSourceCode,
                        "GitHub",
                    ),
                    Menu::Discord => (
                        tr("Meridian on Discord"),
                        tr("The Meridian Discord community is coming soon."),
                        OpenSourceCode,
                        "GitHub",
                    ),
                    _ => (
                        tr("What's new"),
                        tr("See the latest Meridian release notes on GitHub."),
                        ButtonId::ReleaseNotes,
                        tr("Release notes"),
                    ),
                };
                let (x, y, width) = self.menu_dialog(ui, hits, 202.0, title);
                menu_message(ui, x, y + 68.0, width, message);
                self.menu_buttons(
                    ui,
                    hits,
                    (x, y + 136.0, width),
                    button,
                    Tone::Primary,
                    label,
                );
            }
        }
    }

    fn menu_rows(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        anchor: (f32, f32),
        width: f32,
        rows: &[(&str, Option<ButtonId>)],
    ) {
        let safe = self.safe;
        let margin = 8.0;
        let x0 = safe.left + margin;
        let y0 = safe.top + margin;
        let right = (ui.ro().w - safe.right - margin).max(x0);
        let bottom = (ui.ro().h - safe.bottom - margin).max(y0);
        let width = width.min(right - x0);
        let row_h = if self.desktop { 38.0_f32 } else { 46.0_f32 }
            .min(((bottom - y0 - 12.0) / rows.len() as f32).max(1.0));
        let height = 12.0 + row_h * rows.len() as f32;
        let x = anchor.0.clamp(x0, (right - width).max(x0));
        let y = anchor.1.clamp(y0, (bottom - height).max(y0));
        self.library.menu_bounds.set(Some((x, y, width, height)));
        if let Some(p) = ui.paint() {
            p.rounded(
                x - 3.0,
                y - 1.0,
                width + 6.0,
                height + 6.0,
                14.0,
                color::hex(0x000000, 92),
            );
            p.rounded(x, y, width, height, 11.0, color::hex(0x252529, 255));
            p.border(x, y, width, height, 11.0, palette::border());
        }
        for (i, &(label, id)) in rows.iter().enumerate() {
            let row = HitRect {
                id: id.unwrap_or(ButtonId::Desktop(Command::Dismiss)),
                x: x + 6.0,
                y: y + 6.0 + i as f32 * row_h,
                w: width - 12.0,
                h: row_h,
            };
            if let Some(p) = ui.paint() {
                if id.is_some() && row.contains(p.cursor) {
                    p.rounded(row.x, row.y, row.w, row.h, 6.0, color::hex(0xffffff, 24));
                }
                let cy = row.y + row.h * 0.5;
                let cx = row.x + 20.0;
                let active =
                    matches!(id,Some(ButtonId::ChooseLibrarySort(o)) if self.library.order == o);
                let ink = match id {
                    None => color::hex(0xffffff, 91),
                    Some(ButtonId::Desktop(Command::SignOut) | ButtonId::DeleteTabProfile) => {
                        color::hex(0xff9ba6, 255)
                    }
                    _ if active => palette::accent(),
                    _ => palette::text(),
                };
                if active {
                    widgets::draw_icon_check(p, cx, cy, 15.0, ink);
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
                    if !painted {
                        desktop::icon(p, icon, cx, cy, 16.0, ink);
                    }
                }
                let fit = truncate_to_fit(p, Face::Medium, 13.5, label, row.w - 48.0);
                p.text_line(Face::Medium, 13.5, row.h, row.x + 37.0, row.y, ink, &fit);
            }
            if id.is_some() {
                hits.push(row);
            }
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

    pub(super) fn draw_desktop_accounts(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        page: &Page<'_>,
    ) {
        hits.clear();
        self.panel_model.set(None);
        let (sw, sh) = (ui.ro().w, ui.ro().h);
        let width = (sw - 48.0).min(540.0);
        let height = (204.0 + page.accounts.len().max(1) as f32 * 74.0).min((sh - 44.0).min(570.0));
        let (x, y) = ((sw - width) * 0.5, (sh - height) * 0.5);
        self.library.menu_bounds.set(Some((x, y, width, height)));
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            p.rounded(0.0, 0.0, sw, sh, 0.0, color::hex(0x000000, 151));
            p.rounded(x, y, width, height, 18.0, color::hex(0x1c1c20, 255));
            p.border(x, y, width, height, 18.0, palette::border());
        }
        self.draw_account_switcher(
            ui,
            hits,
            x + 22.0,
            y + 2.0,
            width - 44.0,
            height - 84.0,
            page.accounts,
            page.active,
            page.col_success,
        );
        let actions = [
            (ButtonId::EditSkin, tr("Manage skins")),
            (ButtonId::OpenSettings, tr("Settings")),
            (ButtonId::Desktop(Command::Discord), "Discord"),
            (ButtonId::OpenSourceCode, "GitHub"),
        ];
        let button = (width - 68.0) / 4.0;
        for (i, (id, label)) in actions.into_iter().enumerate() {
            draw_button(
                ui,
                hits,
                id,
                x + 22.0 + (button + 8.0) * i as f32,
                y + height - 61.0,
                button,
                40.0,
                Tone::Secondary,
                label,
            );
        }
    }

    pub(super) fn draw_desktop_profile(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        page: &Page<'_>,
    ) {
        let (x, y, w, h) = (page.x, page.y, page.w, page.h);
        let compact = h < 380.0;
        let hero = if compact { 140.0 } else { 188.0 };
        let avatar = if compact { 58.0 } else { 82.0 };
        let inset = if w < 544.0 { 16.0 } else { 28.0 };
        let top = y + (hero - 54.0 - avatar) * 0.5;
        if let Some(p) = ui.paint() {
            desktop::landscape(
                p,
                x - inset,
                y,
                w + inset * 2.0,
                hero,
                color::hex(0x64465e, 255),
                11.0,
                color::hex(0x141416, 255),
            );
            let name = page.account.as_ref().map_or(tr("Player"), account_short);
            let head = page
                .account
                .as_ref()
                .and_then(|a| self.backend.player_head(a));
            widgets::draw_avatar(p, x, top, avatar, head.as_ref(), name);
            let tx = x + avatar + 18.0;
            let room = w - avatar - 20.0;
            let size = if compact { 24.0 } else { 34.0 };
            let fit = truncate_to_fit(p, Face::SemiBold, size, name, room);
            if !compact {
                p.text_line(
                    Face::Medium,
                    13.0,
                    20.0,
                    tx,
                    top,
                    palette::body(),
                    tr("Profile"),
                );
            }
            p.text_line(
                Face::SemiBold,
                size,
                size + 8.0,
                tx,
                top + if compact { 0.0 } else { 18.0 },
                palette::text(),
                &fit,
            );
            let provider = page
                .account
                .as_ref()
                .map_or(tr("Account"), account_provider_tag);
            let sub = format!(
                "{provider} · {}",
                widgets::count_label(page.profiles.len(), tr("profile"), tr("profiles"))
            );
            let fit = truncate_to_fit(p, Face::Medium, 13.0, &sub, room);
            p.text_line(
                Face::Medium,
                13.0,
                20.0,
                tx,
                top + avatar - 19.0,
                palette::body(),
                &fit,
            );
            let title = truncate_to_fit(p, Face::SemiBold, 20.0, tr("Your profiles"), w - 142.0);
            p.text_line(
                Face::SemiBold,
                20.0,
                52.0,
                x,
                y + hero + 6.0,
                palette::text(),
                &title,
            );
        }
        let by = y + hero - 51.0;
        let button = (w - 60.0).min(380.0) / 3.0;
        for (i, (id, label)) in [
            (ButtonId::EditSkin, tr("Edit skin")),
            (ButtonId::OpenSkins, tr("Skins & Capes")),
            (ButtonId::OpenMods, tr("Manage content")),
        ]
        .into_iter()
        .enumerate()
        {
            draw_button(
                ui,
                hits,
                id,
                x + i as f32 * (button + 8.0),
                by,
                button,
                38.0,
                Tone::Secondary,
                label,
            );
        }
        desktop::tool(
            ui,
            hits,
            ButtonId::OpenSettings,
            x + 3.0 * (button + 8.0),
            by,
            36.0,
        );
        draw_button(
            ui,
            hits,
            ButtonId::Desktop(Command::NewProfile),
            x + w - 130.0,
            y + hero + 14.0,
            130.0,
            36.0,
            Tone::Ghost,
            tr("+ New profile"),
        );
        let list = y + hero + 62.0;
        let visible = (y + h - list).max(0.0);
        let row_h = if compact { 54.0 } else { 66.0 };
        let limit = (page.profiles.len() as f32 * row_h - visible).max(0.0);
        self.feed_limit.set(limit);
        let cut = (ui.paint().map(|p| p.batch.vertices.len()), hits.len());
        let selected = self.backend.selected_profile();
        for (i, profile) in page.profiles.iter().enumerate() {
            let ry = list + i as f32 * row_h - self.feed_scroll.get().min(limit);
            if ry + row_h <= list || ry >= list + visible {
                continue;
            }
            let row = HitRect {
                id: ButtonId::SelectProfile(i),
                x,
                y: ry,
                w: w - 44.0,
                h: row_h - 2.0,
            };
            let active = profile.id == selected;
            if let Some(p) = ui.paint() {
                if active || row.contains(p.cursor) {
                    p.rounded(
                        row.x,
                        row.y,
                        w,
                        row.h,
                        8.0,
                        if row.contains(p.cursor) {
                            palette::surface_hover()
                        } else {
                            palette::surface()
                        },
                    );
                }
                let art = row.h - 12.0;
                self.draw_cover(p, &profile.id, x + 6.0, ry + 6.0, art);
                let tx = x + art + 19.0;
                let room = x + row.w - tx - 6.0;
                let title = truncate_to_fit(p, Face::SemiBold, 15.0, &profile.name, room);
                let sub = if self.backend.profile_kind(&profile.id).is_vanilla() {
                    tr("Vanilla").into()
                } else {
                    widgets::count_label(profile.mods, tr("mod"), tr("mods"))
                };
                p.text_line(
                    Face::SemiBold,
                    15.0,
                    22.0,
                    tx,
                    ry + row.h * 0.5 - 21.0,
                    if active {
                        palette::accent()
                    } else {
                        palette::text()
                    },
                    &title,
                );
                p.text_line(
                    Face::Medium,
                    12.0,
                    18.0,
                    tx,
                    ry + row.h * 0.5 + 1.0,
                    palette::muted(),
                    &sub,
                );
            }
            hits.push(row);
            desktop::tool(
                ui,
                hits,
                ButtonId::Desktop(Command::ProfileRowOptions(i)),
                x + w - 43.0,
                ry + row.h * 0.5 - 20.0,
                40.0,
            );
        }
        widgets::clip_list(ui, hits, cut.0, cut.1, x, list, w, visible);
    }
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
