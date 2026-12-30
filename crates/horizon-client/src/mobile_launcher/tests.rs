#[path = "ime_tests.rs"]
mod ime_tests;
#[path = "desktop_tests.rs"]
mod desktop_tests;
#[path = "portrait_icon_tests.rs"]
mod portrait_icon_tests;
#[path = "portrait_wardrobe_tests.rs"]
mod portrait_wardrobe_tests;
use super::desktop_menu::Command as DesktopCommand;
use super::{ModsPresentation, PhoneSearchGroup, phone_add, phone_updates};
#[path = "phone_mod_actions_tests.rs"]
mod phone_mod_actions_tests;
#[path = "profile_search_tests.rs"]
mod profile_search_tests;

use super::widgets::{Canvas, count_label, log_levels, profile_stats_line};
use super::{
    Action, AuthForm, ButtonId, DesktopMenu, InstalledOrder, LICENSES, MobileLauncher, ProfileContent, Route, SOURCE_CODE,
    SafeInsets, SettingsTab,
};
use crate::hud::{HudAtlas, HudBatch};
use crate::launcher_backend::{
    Account, Backend, Cape, CapeState, ELY_SKINS, GameOptions, Head, ImportKind, Language,
    LanguageDownload, ModInfo, ModSearch, PickedSkin, Profile, ProfileMod, ProfileState, Progress,
    SKIN_SLOTS, Setup, SignIn, SkinSlot, SkinUpload, Stage, VANILLA, i18n, profile_id,
    valid_offline_name,
};
use crate::ui_theme::Ui;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The stub's skin side, shared with the test: the file the picker "chose", the uploads asked
/// for, each account's six slots, and how the last upload went.
#[derive(Default)]
struct SkinStub {
    picked: Option<Result<PickedSkin, String>>,
    uploads: Vec<(Vec<u8>, bool)>,
    slots: BTreeMap<String, [Option<SkinSlot>; SKIN_SLOTS]>,
    status: SkinUpload,
}

struct StubBackend {
    accounts: Vec<Account>,
    active: Option<usize>,
    sign_in: SignIn,
    setup: Setup,
    android_warm_base: bool,
    setup_download_state: Option<crate::launcher_backend::SetupDownload>,
    profiles: Vec<Profile>,
    selected_profile: String,
    named_vanilla: std::collections::BTreeSet<String>,
    mods: Vec<ProfileMod>,
    search: ModSearch,
    search_requests: Option<Arc<Mutex<Vec<String>>>>,
    /// The install cache [`Backend::free_space`] frees.
    reclaim: u64,
    skins: Arc<Mutex<SkinStub>>,
    /// The selected profile's game log.
    log: Vec<String>,
    /// The game's arguments, as kept.
    args: String,
    /// [`Backend::game_allowed`]: false is a release build no game owner signed in on.
    allowed: bool,
    language: Language,
    language_download: LanguageDownload,
    game_options: GameOptions,
    worlds: Vec<String>,
    capes: Vec<Cape>,
    /// The Minecraft versions the app carries.
    games: Vec<&'static str>,
}

impl Default for StubBackend {
    fn default() -> Self {
        Self {
            accounts: Vec::new(),
            active: None,
            sign_in: SignIn::Idle,
            setup: Setup::Needed,
            android_warm_base: false,
            setup_download_state: None,
            profiles: vec![Profile {
                game: crate::launcher_backend::engines::MAIN.into(),
                id: VANILLA.into(),
                name: "Vanilla".into(),
                description: "Minecraft as it comes, no mods.".into(),
                mods: 0,
                size: 672_000_000,
                worlds: 1,
                state: ProfileState::Available,
            }],
            selected_profile: VANILLA.into(),
            named_vanilla: Default::default(),
            mods: vec![ProfileMod {
                info: ModInfo {
                    id: "faster-chunks".into(),
                    name: "Faster Chunks".into(),
                    description: "Builds chunk meshes sooner.".into(),
                    version: "1.0.0".into(),
                    size: 2_400_000,
                },
                enabled: true,
                local: false,
                builtin: false,
            }],
            search: ModSearch::Done(vec![
                ModInfo {
                    id: "faster-chunks".into(),
                    name: "Faster Chunks".into(),
                    description: "Builds chunk meshes sooner.".into(),
                    version: "1.0.0".into(),
                    size: 2_400_000,
                },
                ModInfo {
                    id: "zoom".into(),
                    name: "Zoom".into(),
                    description: "Hold a key to zoom in.".into(),
                    version: "1.0.0".into(),
                    size: 300_000,
                },
            ]),
            search_requests: None,
            reclaim: 0,
            skins: Arc::default(),
            log: Vec::new(),
            args: String::new(),
            allowed: true,
            language: Language::English,
            language_download: LanguageDownload::Idle,
            game_options: GameOptions::default(),
            worlds: Vec::new(),
            capes: Vec::new(),
            games: vec![crate::launcher_backend::engines::MAIN],
        }
    }
}

impl Backend for StubBackend {
    fn capes(&self) -> CapeState {
        CapeState::Ready(self.capes.clone())
    }

    fn use_cape(&mut self, id: Option<String>) -> Result<(), String> {
        for cape in &mut self.capes {
            cape.active = id.as_deref() == Some(cape.id.as_str());
        }
        Ok(())
    }

    fn account(&self) -> Option<Account> {
        self.active.and_then(|i| self.accounts.get(i).cloned())
    }
    fn accounts(&self) -> Vec<Account> {
        self.accounts.clone()
    }
    fn active_account(&self) -> Option<usize> {
        self.active
    }
    fn switch_account(&mut self, index: usize) -> Result<(), String> {
        if index < self.accounts.len() {
            self.active = Some(index);
            Ok(())
        } else {
            Err("No such account.".into())
        }
    }
    fn remove_account(&mut self, index: usize) -> Result<(), String> {
        if index >= self.accounts.len() {
            return Err("No such account.".into());
        }
        self.accounts.remove(index);
        self.active = if self.accounts.is_empty() {
            None
        } else {
            Some(0)
        };
        Ok(())
    }
    fn player_head(&self, _account: &Account) -> Option<Head> {
        Some([220u8; 8 * 8 * 4])
    }
    fn sign_in_microsoft(&mut self) {
        self.sign_in = SignIn::Code {
            url: "https://www.microsoft.com/link".into(),
            code: "TESTCODE".into(),
        };
    }
    fn sign_in_ely(&mut self, username: &str, password: &str, _otp: &str) -> Result<(), String> {
        if password == "badpass" {
            self.sign_in = SignIn::Failed("Invalid credentials".into());
            return Ok(());
        }
        let acct = Account::Ely {
            name: username.to_owned(),
        };
        self.accounts.push(acct.clone());
        self.active = Some(self.accounts.len() - 1);
        self.sign_in = SignIn::Done(acct);
        Ok(())
    }
    fn sign_in(&self) -> SignIn {
        self.sign_in.clone()
    }
    fn game_allowed(&self) -> bool {
        self.allowed
    }
    fn sign_in_offline(&mut self, name: &str) -> Result<Account, String> {
        if !valid_offline_name(name) {
            return Err("Bad offline name".into());
        }
        let a = Account::Offline {
            name: name.to_owned(),
        };
        self.accounts.push(a.clone());
        self.active = Some(self.accounts.len() - 1);
        Ok(a)
    }
    fn sign_out(&mut self) {
        if let Some(i) = self.active {
            let _ = self.remove_account(i);
        }
        self.sign_in = SignIn::Idle;
    }
    fn dismiss_sign_in(&mut self) {
        self.sign_in = SignIn::Idle;
    }
    fn setup(&self) -> Setup {
        self.setup.clone()
    }
    fn launch_setup<'a>(&self, setup: &'a Setup) -> &'a Setup {
        if self.android_warm_base && matches!(setup, Setup::Failed { .. }) {
            &Setup::Ready
        } else {
            setup
        }
    }
    fn start_setup(&mut self) {
        self.setup = Setup::Running(Progress {
            stage: Stage::Download,
            done: 268_800_000,
            total: 672_000_000,
            bytes_per_second: 67_200_000,
            note: Some("Retrying asset host".into()),
        });
    }
    fn cancel_setup(&mut self) {
        self.setup = Setup::Needed;
        self.setup_download_state = None;
    }
    fn install_profile(&mut self, _id: &str) {
        if self.setup_download_state.is_some() { self.start_setup(); }
    }
    fn setup_download(&self) -> Option<crate::launcher_backend::SetupDownload> {
        if matches!(self.setup, Setup::Running(_)) { self.setup_download_state } else { None }
    }
    fn set_setup_download_paused(&mut self, paused: bool) -> bool {
        if self.setup_download().is_none() { return false; }
        self.setup_download_state = Some(if paused {
            crate::launcher_backend::SetupDownload::Paused
        } else {
            crate::launcher_backend::SetupDownload::Downloading
        });
        true
    }
    fn reclaimable(&self) -> Option<u64> {
        Some(self.reclaim)
    }
    fn free_space(&mut self) -> Result<u64, String> {
        Ok(std::mem::take(&mut self.reclaim))
    }
    fn take_picked_skin(&mut self) -> Option<Result<PickedSkin, String>> {
        self.skins.lock().unwrap().picked.take()
    }
    fn use_skin(&mut self, png: Vec<u8>, slim: bool) {
        let mut skins = self.skins.lock().unwrap();
        skins.uploads.push((png, slim));
        skins.status = SkinUpload::Uploading;
    }
    fn skin_upload(&self) -> SkinUpload {
        self.skins.lock().unwrap().status.clone()
    }
    fn skin_slots(&self, account: &Account) -> [Option<SkinSlot>; SKIN_SLOTS] {
        let key = format!("{account:?}");
        self.skins
            .lock()
            .unwrap()
            .slots
            .get(&key)
            .cloned()
            .unwrap_or_default()
    }
    fn set_saved_skin_model(&mut self, owner: &Account, slot: usize, slim: bool) -> Result<(), String> {
        if self.account().as_ref() != Some(owner) { return Err("Account changed.".into()); }
        self.skins.lock().unwrap().slots.get_mut(&format!("{owner:?}"))
            .and_then(|slots| slots.get_mut(slot)).and_then(Option::as_mut)
            .ok_or("Empty slot.")?.slim = slim;
        Ok(())
    }
    fn save_skin_slot(&mut self, slot: usize, png: Vec<u8>, slim: bool) {
        if let Some(account) = self.account()
            && slot < SKIN_SLOTS
        {
            let key = format!("{account:?}");
            let mut skins = self.skins.lock().unwrap();
            let entry = skins.slots.entry(key).or_default();
            for existing in entry.iter_mut().flatten() {
                existing.worn = false;
            }
            entry[slot] = Some(SkinSlot {
                png: png.clone(),
                skin: vec![9; 64 * 64 * 4].into(),
                slim,
                worn: true,
            });
        }
        self.use_skin(png, slim);
    }
    fn game_log(&self, _profile: &str) -> Vec<String> {
        self.log.clone()
    }
    fn game_args(&self) -> String {
        self.args.clone()
    }
    fn set_game_args(&mut self, text: &str) -> Result<(), String> {
        crate::launcher_backend::launch::split_args(text)?;
        self.args = text.trim().into();
        Ok(())
    }
    fn language(&self) -> Language {
        self.language
    }
    fn set_language(&mut self, language: Language) {
        self.language = language;
    }
    fn language_download(&self) -> LanguageDownload {
        self.language_download.clone()
    }
    fn profiles(&self) -> Vec<Profile> {
        self.profiles.clone()
    }
    fn selected_profile(&self) -> String {
        self.selected_profile.clone()
    }
    fn select_profile(&mut self, id: &str) -> Result<(), String> {
        self.selected_profile = id.to_owned();
        Ok(())
    }
    fn remove_profile(&mut self, id: &str) -> Result<(), String> {
        self.profiles.retain(|p| p.id != id);
        self.selected_profile = VANILLA.into();
        Ok(())
    }
    fn create_profile(
        &mut self,
        name: &str,
        _preset: Option<&str>,
        _mods: &[String],
        game: &str,
    ) -> Result<String, String> {
        let id = profile_id(name, &[]);
        self.profiles.push(Profile {
            game: game.into(),
            id: id.clone(),
            name: name.trim().into(),
            description: "Custom".into(),
            mods: 1,
            size: 2_400_000,
            worlds: 1,
            state: ProfileState::Installed,
        });
        Ok(id)
    }
    fn profile_kind(&self, id: &str) -> crate::launcher_backend::ProfileKind {
        if id == VANILLA || self.named_vanilla.contains(id) {
            crate::launcher_backend::ProfileKind::Vanilla
        } else {
            crate::launcher_backend::ProfileKind::Modded
        }
    }
    fn offered_games(&self) -> Vec<&'static str> { self.games.clone() }
    fn create_named_vanilla(&mut self, name: &str, game: &str) -> Result<String, String> {
        let id = self.create_profile(name, None, &[], game)?;
        self.named_vanilla.insert(id.clone());
        self.profiles.last_mut().unwrap().mods = 0;
        Ok(id)
    }
    fn rename_profile(&mut self, id: &str, name: &str) -> Result<(), String> {
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
            p.name = name.trim().into();
        }
        Ok(())
    }
    fn mods(&self, profile: &str) -> Vec<ProfileMod> {
        if profile == VANILLA {
            self.mods.iter().filter(|m| m.builtin).cloned().collect()
        } else {
            self.mods.clone()
        }
    }
    fn set_mod_enabled(&mut self, _profile: &str, id: &str, enabled: bool) -> Result<(), String> {
        if let Some(m) = self.mods.iter_mut().find(|m| m.info.id == id) {
            m.enabled = enabled;
        }
        Ok(())
    }
    fn search_mods(&mut self, query: &str) {
        if let Some(requests) = &self.search_requests {
            requests.lock().unwrap().push(query.to_owned());
        }
    }
    fn mod_search(&self) -> ModSearch {
        self.search.clone()
    }
    fn add_mod(&mut self, _profile: &str, id: &str) -> Result<(), String> {
        self.mods.push(ProfileMod {
            info: ModInfo {
                id: id.into(),
                name: "Zoom".into(),
                description: "Zoom in.".into(),
                version: "1.0.0".into(),
                size: 300_000,
            },
            enabled: true,
            local: false,
            builtin: false,
        });
        Ok(())
    }
    fn remove_mod(&mut self, _profile: &str, id: &str) -> Result<(), String> {
        self.mods.retain(|m| m.info.id != id);
        Ok(())
    }
    fn game_options(&self, _profile: &str) -> GameOptions {
        self.game_options
    }
    fn set_game_options(&mut self, _profile: &str, options: GameOptions) -> Result<(), String> {
        self.game_options = options;
        Ok(())
    }
    fn profile_worlds(&self, _profile: &str) -> Vec<String> {
        self.worlds.clone()
    }
}

fn with_ui<R>(size: [u32; 2], cursor_dp: (f32, f32), f: impl FnOnce(&mut Ui) -> R) -> R {
    thread_local! {
        static ATLAS: HudAtlas = HudAtlas::build(
            &horizon_assets::resource_source::ResourceSource::directory(
                std::path::PathBuf::from("/nonexistent/horizon-test-assets"),
            ),
        ).unwrap();
    }
    ATLAS.with(|atlas| {
        let mut batch = HudBatch::scratch(size);
        let dummy = Ui::new(atlas, &mut batch, (0.0, 0.0));
        let density = dummy.density;
        let cursor_gui = (
            cursor_dp.0 * density / batch.scale,
            cursor_dp.1 * density / batch.scale,
        );
        let mut ui = Ui::new(atlas, &mut batch, cursor_gui);
        f(&mut ui)
    })
}

fn click_button(launcher: &mut MobileLauncher, size: [u32; 2], id: ButtonId) -> Option<Action> {
    // Settings shows no gear or avatar, so there is nothing to click: already there.
    if id == ButtonId::OpenSettings && launcher.route == Route::Settings {
        return None;
    }
    let find = |launcher: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            hits.iter()
                .find(|h| h.id == id)
                .map(|hit| (hit.x + hit.w * 0.5, hit.y + hit.h * 0.5))
        })
    };
    let mut target = find(launcher);
    // The desktop avatar opens its menu first. Profile offers the full skins and content views.
    if target.is_none() && launcher.desktop {
        if launcher.route == Route::AccountSwitcher
            && matches!(id, ButtonId::GoHome | ButtonId::OpenMods | ButtonId::OpenSkins) {
            click_button(launcher, size, ButtonId::SettingsBack);
            target = find(launcher);
        }
        if target.is_none() && matches!(id, ButtonId::OpenAccountSwitcher | ButtonId::OpenMods | ButtonId::OpenSkins) {
            click_button(launcher, size, ButtonId::Desktop(DesktopCommand::Account));
            if id != ButtonId::OpenAccountSwitcher {
                click_button(launcher, size, ButtonId::Desktop(DesktopCommand::Profile));
            }
            target = find(launcher);
        }
    }
    // The phone's pages have no gear: Settings sits in the Accounts sheet, behind the avatar.
    if target.is_none() && id == ButtonId::OpenSettings {
        click_button(launcher, size, ButtonId::OpenAccountSwitcher);
        target = find(launcher);
    }
    let target = target.unwrap_or_else(|| panic!("expected button {id:?} present"));
    with_ui(size, target, |ui| launcher.click(ui))
}

/// Phone: a profile's content view (its tabs, catalogue and files) is where Detail's "Add content"
/// leads, and `detail_add_content_reaches_the_content_view_tools` walks that path. Tests that work
/// in the view start here, so they also run at heights too short to scroll a row into reach.
fn open_content_view(launcher: &mut MobileLauncher, size: [u32; 2]) {
    click_button(launcher, size, ButtonId::OpenMods);
    launcher.legacy_mods = true;
}

#[test]
fn pluralization_handles_singular_and_plural_counts() {
    assert_eq!(count_label(0, "world", "worlds"), "0 worlds");
    assert_eq!(count_label(1, "world", "worlds"), "1 world");
    assert_eq!(count_label(2, "world", "worlds"), "2 worlds");
    assert_eq!(count_label(1, "mod", "mods"), "1 mod");
    let prof = Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "My Pack".into(),
        description: String::new(),
        mods: 1,
        size: 3_800_000,
        worlds: 1,
        state: ProfileState::Installed,
    };
    assert_eq!(profile_stats_line(&prof), "1 mod, 1 world, 3.8 MB");
}

#[test]
fn offline_flow_leads_to_home_and_starts_install() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    let size = [1040, 700];
    click_button(&mut launcher, size, ButtonId::OpenOfflineEntry);
    for _ in 0..6 {
        launcher.backspace();
    }
    launcher.typed("A14Player");
    click_button(&mut launcher, size, ButtonId::ConfirmOffline);

    assert_eq!(
        launcher.backend.account(),
        Some(Account::Offline {
            name: "A14Player".into()
        })
    );
    click_button(&mut launcher, size, ButtonId::InstallSelected);
    assert!(launcher.install_modal_open);
    assert_eq!(launcher.route, Route::Home);
    assert!(matches!(launcher.backend.setup(), Setup::Running(_)));
}

#[test]
fn primary_play_prepares_missing_base_files_without_launching() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    launcher.backend.sign_in_offline("Steve").unwrap();
    let size = [1040, 700];
    assert!(click_button(&mut launcher, size, ButtonId::InstallSelected).is_none());
    assert!(matches!(launcher.backend.setup(), Setup::Running(_)));
    assert!(launcher.install_modal_open);
    assert!(launcher.handle_button(ButtonId::PlaySelected).is_none());
}

#[test]
fn primary_play_launches_only_an_installed_ready_profile() {
    let mut backend = StubBackend::default();
    backend.setup = Setup::Ready;
    backend.profiles[0].state = ProfileState::Installed;
    backend.sign_in_offline("Steve").unwrap();
    let mut launcher = MobileLauncher::new(Box::new(backend));
    let size = [1040, 700];
    assert!(matches!(click_button(&mut launcher, size, ButtonId::PlaySelected), Some(Action::Play)));
    assert!(!launcher.install_modal_open);
}

#[test]
fn installed_phone_tabs_have_touch_room_at_a32_and_landscape_sizes() {
    for size in [[384, 856], [390, 844], [411, 914], [844, 390], [856, 384]] {
        let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
        l.backend.sign_in_offline("Fixture").unwrap();
        l.profile_detail = true;
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let tabs = hits.iter().filter(|h| matches!(h.id, ButtonId::SelectProfileContent(_)))
                .collect::<Vec<_>>();
            assert_eq!(tabs.len(), 4, "{size:?}");
            for tab in &tabs {
                assert!(tab.w >= 48.0 && tab.h >= 48.0, "{size:?}");
            }
            assert!(tabs.windows(2).all(|t| t[1].x - t[0].x - t[0].w >= 7.9));
        });
    }
}

#[test]
fn installed_search_stays_on_the_profile_and_can_be_closed() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    launcher.backend.sign_in_offline("Steve").unwrap();
    launcher.profile_detail = true;
    launcher.handle_button(ButtonId::SearchInstalled);
    launcher.typed("Shader");
    assert_eq!(launcher.route, Route::Home);
    assert!(!launcher.browsing);
    assert_eq!(launcher.installed_search.as_deref(), Some("Shader"));
    launcher.backspace();
    assert_eq!(launcher.installed_search.as_deref(), Some("Shade"));
    assert!(launcher.escape());
    assert!(launcher.installed_search.is_none());
    assert!(!launcher.wants_text());
}

#[test]
fn installed_sort_menu_selects_an_order_without_navigating() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    launcher.backend.sign_in_offline("Steve").unwrap();
    launcher.profile_detail = true;
    launcher.handle_button(ButtonId::SelectProfileContent(ProfileContent::Mods));
    launcher.handle_button(ButtonId::SortContents);
    assert!(launcher.installed_sort_open);
    launcher.handle_button(ButtonId::SetInstalledOrder(InstalledOrder::Enabled));
    assert_eq!(launcher.installed_order, InstalledOrder::Enabled);
    assert!(!launcher.installed_sort_open);
    launcher.handle_button(ButtonId::SortContents);
    launcher.handle_button(ButtonId::ToggleInstalledEnabled);
    assert!(launcher.installed_enabled_only);
    assert_eq!(launcher.route, Route::Home);
    launcher.handle_button(ButtonId::SelectProfileContent(ProfileContent::Packs));
    assert_eq!(launcher.installed_order, InstalledOrder::Profile);
    assert!(!launcher.installed_enabled_only);
}

#[test]
fn imported_picker_keeps_detail_open_and_selects_real_file_type() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    launcher.backend.sign_in_offline("Steve").unwrap();
    launcher.profile_detail = true;
    launcher.handle_button(ButtonId::SelectProfileContent(ProfileContent::Imported));
    launcher.handle_button(ButtonId::OpenInstalledImport);
    assert!(launcher.installed_import_open);
    assert!(launcher.escape());
    assert!(!launcher.installed_import_open);
    launcher.handle_button(ButtonId::OpenInstalledImport);
    assert!(matches!(click_button(&mut launcher, [384, 856], ButtonId::ImportFile(ImportKind::Mod)),
        Some(Action::ImportFile(ImportKind::Mod))));
    assert_eq!(launcher.route, Route::Home);
    assert!(launcher.profile_detail && !launcher.installed_import_open);
    launcher.file_transfer_finished(None);
    assert!(launcher.installed_import_open, "cancel returns to the type picker");
}

#[test]
fn settings_navigation_preserves_running_setup_progress() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    let size = [1040, 700];
    launcher.backend.sign_in_offline("Steve").unwrap();
    launcher.backend.start_setup();
    launcher.install_modal_open = true;

    // Minimizing the install modal keeps setup running in the background.
    click_button(&mut launcher, size, ButtonId::CloseInstallModal);
    assert!(!launcher.install_modal_open);
    assert!(matches!(launcher.backend.setup(), Setup::Running(_)));

    click_button(&mut launcher, size, ButtonId::OpenSettings);
    assert_eq!(launcher.route, Route::Settings);
    assert!(matches!(launcher.backend.setup(), Setup::Running(_)));

    // Reopening from the status chip / View progress pill restores the modal.
    click_button(&mut launcher, size, ButtonId::ViewInstallScreen);
    assert!(launcher.install_modal_open);
    assert!(matches!(launcher.backend.setup(), Setup::Running(_)));

    // Cancelling setup stops the install and closes the modal.
    click_button(&mut launcher, size, ButtonId::CancelSetup);
    assert!(!launcher.install_modal_open);
    assert!(matches!(launcher.backend.setup(), Setup::Needed));

    // RetrySetup after a failure restarts setup and keeps the modal open.
    let mut failed = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Failed {
            stage: Stage::Download,
            error: "Network timeout".into(),
        },
        ..StubBackend::default()
    }));
    failed.install_modal_open = true;
    click_button(&mut failed, size, ButtonId::RetrySetup);
    assert!(failed.install_modal_open);
    assert!(matches!(failed.backend.setup(), Setup::Running(_)));
}

#[test]
fn ely_under_more_options_wipes_secrets_on_submit() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    let size = [1040, 700];
    click_button(&mut launcher, size, ButtonId::OpenElyEntry);
    launcher.typed("elyuser\tsecret123\t654321");
    click_button(&mut launcher, size, ButtonId::ConfirmEly);
    assert!(launcher.ely_password.is_empty());
    assert!(launcher.ely_otp.is_empty());
    assert_eq!(
        launcher.backend.account(),
        Some(Account::Ely {
            name: "elyuser".into()
        })
    );

    let mut fail_l = MobileLauncher::new(Box::new(StubBackend::default()));
    click_button(&mut fail_l, size, ButtonId::OpenElyEntry);
    fail_l.typed("elyuser\tbadpass");
    click_button(&mut fail_l, size, ButtonId::ConfirmEly);
    assert!(matches!(fail_l.backend.sign_in(), SignIn::Failed(_)));
    click_button(&mut fail_l, size, ButtonId::RetrySignIn);
    assert_eq!(fail_l.auth_form, Some(AuthForm::Ely));
}

#[test]
fn full_spec_flow_accounts_profiles_mods_skins_and_remove_confirmation() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    let size = [1040, 700];

    launcher.backend.sign_in_offline("Steve").unwrap();
    launcher.backend.sign_in_offline("Alex").unwrap();
    click_button(&mut launcher, size, ButtonId::OpenAccountSwitcher);
    click_button(&mut launcher, size, ButtonId::SwitchAccount(0));
    assert_eq!(
        launcher.backend().account(),
        Some(Account::Offline {
            name: "Steve".into()
        })
    );

    // Host hooks: crash note and wants_text() suppressed while profile popup is open.
    launcher.note("The game closed unexpectedly last time.");
    assert_eq!(
        launcher.status_note.as_deref(),
        Some("The game closed unexpectedly last time.")
    );
    assert!(!launcher.wants_text());

    // The landscape player's ellipsis acts on the current profile, never on the page.
    click_button(&mut launcher, size, ButtonId::ProfileOptions);
    assert!(launcher.library.menu.is_some() && !launcher.profile_popup_open);
    assert!(!launcher.wants_text());
    assert!(launcher.escape());
    assert!(launcher.library.menu.is_none());

    click_button(&mut launcher, size, ButtonId::OpenSettings);
    assert_eq!(launcher.route, Route::Settings);
    assert!(!crate::ui_theme::pixel_font());
    click_button(&mut launcher, size, ButtonId::ToggleLauncherFont);
    assert!(crate::ui_theme::pixel_font());
    click_button(&mut launcher, size, ButtonId::ToggleLauncherFont);
    assert!(!crate::ui_theme::pixel_font());

    click_button(&mut launcher, size, ButtonId::OpenSkins);
    assert_eq!(launcher.route, Route::Skins);
    click_button(&mut launcher, size, ButtonId::GoHome);

    // Open Profiles once on Vanilla (the list), then create a custom profile and confirm it
    // switches to it.
    click_button(&mut launcher, size, ButtonId::OpenMods);
    assert_eq!(launcher.route, Route::Mods);
    let ids = shown(&launcher, size);
    assert!(ids.contains(&ButtonId::SelectProfile(0)) && ids.contains(&ButtonId::OpenNewProfile));

    // Create profile with mixed-case display name distinct from its slug id
    click_button(&mut launcher, size, ButtonId::OpenNewProfile);
    launcher.typed("My Pack\n");
    assert_eq!(launcher.backend().selected_profile(), "profile-1");
    assert_eq!(launcher.backend().profiles()[1].name, "My Pack");
    click_button(&mut launcher, size, ButtonId::EditIcon);
    assert_hits_fit_without_overlap(&launcher, size, "profile artwork");
    click_button(&mut launcher, size, ButtonId::SelectIcon(5));
    click_button(&mut launcher, size, ButtonId::IconCircle(true));
    click_button(&mut launcher, size, ButtonId::CancelIcon);
    assert!(launcher.icon_editor.is_none());
    click_button(
        &mut launcher,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Imported),
    );
    assert_hits_fit_without_overlap(&launcher, size, "imported files");
    click_button(
        &mut launcher,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Mods),
    );
    // A new profile starts empty: its mods come from the registry beside it (Add).
    for id in ["faster-chunks", "zoom"] {
        launcher.backend.add_mod("profile-1", id).unwrap();
    }

    // Switch via the Profiles destination, not an invisible tap on the player header.
    for (index, expected) in [(0, VANILLA), (1, "profile-1")] {
        click_button(&mut launcher, size, ButtonId::OpenMods);
        click_button(&mut launcher, size, ButtonId::SelectProfile(index));
        assert!(launcher.profile_detail && !launcher.profile_popup_open);
        assert_eq!(launcher.backend().selected_profile(), expected);
    }

    open_content_view(&mut launcher, size);
    click_button(&mut launcher, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    assert_eq!(launcher.route, Route::Mods);
    click_button(&mut launcher, size, ButtonId::ToggleProfileMod(0));
    assert!(!launcher.backend().mods("profile-1")[0].enabled);
    click_button(&mut launcher, size, ButtonId::RemoveProfileMod(0));
    assert_eq!(launcher.backend().mods("profile-1").len(), 1);

    // The pencil on its tab: a new name typed over, Done keeps it.
    click_button(&mut launcher, size, ButtonId::RenameTabProfile);
    launcher.typed("Survival Plus");
    click_button(&mut launcher, size, ButtonId::SaveRenameProfile);
    assert_eq!(launcher.backend().profiles()[1].name, "Survival Plus");

    click_button(&mut launcher, size, ButtonId::DeleteTabProfile);
    assert!(launcher.confirm_remove_profile.is_some());
    click_button(&mut launcher, size, ButtonId::ConfirmRemoveProfile);
    assert_eq!(launcher.backend().selected_profile(), VANILLA);
    assert_eq!(launcher.backend().profiles().len(), 1);
}

fn assert_hits_fit_without_overlap(launcher: &MobileLauncher, size: [u32; 2], label: &str) {
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        assert!(!hits.is_empty(), "{label}: expected interactive hit rects");
        for (i, a) in hits.iter().enumerate() {
            assert!(
                a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= ui.w && a.y + a.h <= ui.h,
                "{label}: rect {:?} ({},{},{}x{}) out of {}x{} bounds",
                a.id,
                a.x,
                a.y,
                a.w,
                a.h,
                ui.w,
                ui.h
            );
            for b in hits.iter().skip(i + 1) {
                let overlap_x = a.x < b.x + b.w && b.x < a.x + a.w;
                let overlap_y = a.y < b.y + b.h && b.y < a.y + a.h;
                assert!(
                    !(overlap_x && overlap_y),
                    "{label}: {:?} ({},{},{}x{}) overlaps {:?} ({},{},{}x{})",
                    a.id,
                    a.x,
                    a.y,
                    a.w,
                    a.h,
                    b.id,
                    b.x,
                    b.y,
                    b.w,
                    b.h
                );
            }
        }
    });
}

#[test]
fn all_screens_fit_without_overlap_on_desktop_and_phone_landscape() {
    for size in [
        [1040, 700],
        [2400, 1080],
        [914, 411],
        [800, 360],
        [2400, 560],
        [1600, 450],
    ] {
        let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
        assert_hits_fit_without_overlap(&l, size, "welcome");

        click_button(&mut l, size, ButtonId::OpenElyEntry);
        assert_hits_fit_without_overlap(&l, size, "ely-entry");

        click_button(&mut l, size, ButtonId::CancelEly);
        click_button(&mut l, size, ButtonId::OpenOfflineEntry);
        assert_hits_fit_without_overlap(&l, size, "offline-entry");

        click_button(&mut l, size, ButtonId::CancelOffline);
        click_button(&mut l, size, ButtonId::SignInMicrosoft);
        assert_hits_fit_without_overlap(&l, size, "ms-code");

        let mut ready = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![
                Account::Microsoft {
                    name: "Steve".into(),
                },
                Account::Offline {
                    name: "Alex".into(),
                },
            ],
            active: Some(0),
            sign_in: SignIn::Idle,
            setup: Setup::Ready,
            profiles: vec![
                Profile {
                    game: crate::launcher_backend::engines::MAIN.into(),
                    id: VANILLA.into(),
                    name: "Vanilla".into(),
                    description: "Base".into(),
                    mods: 0,
                    size: 672_000_000,
                    worlds: 1,
                    state: ProfileState::Installed,
                },
                Profile {
                    game: crate::launcher_backend::engines::MAIN.into(),
                    id: "my-pack".into(),
                    name: "My Pack".into(),
                    description: "Custom".into(),
                    mods: 2,
                    size: 4_000_000,
                    worlds: 3,
                    state: ProfileState::Installed,
                },
            ],
            selected_profile: "my-pack".into(),
            ..StubBackend::default()
        }));
        assert_hits_fit_without_overlap(&ready, size, "home-ready");

        click_button(&mut ready, size, ButtonId::ProfileOptions);
        assert_hits_fit_without_overlap(&ready, size, "profile options");
        assert!(ready.escape());
        assert!(ready.library.menu.is_none());

        click_button(&mut ready, size, ButtonId::OpenAccountSwitcher);
        assert!(!ready.profile_popup_open);
        assert_hits_fit_without_overlap(&ready, size, "account-switcher");

        click_button(&mut ready, size, ButtonId::OpenMods);
        assert_hits_fit_without_overlap(&ready, size, "profiles-list");
        assert!(shown(&ready, size).contains(&ButtonId::FilterProfiles(0)));
        open_content_view(&mut ready, size);
        assert_hits_fit_without_overlap(&ready, size, "mod-manager");
        click_button(&mut ready, size, ButtonId::RenameTabProfile);
        assert_hits_fit_without_overlap(&ready, size, "rename-profile");
        click_button(&mut ready, size, ButtonId::SaveRenameProfile);

        click_button(&mut ready, size, ButtonId::ModManagerPickProfile(0));
        assert_hits_fit_without_overlap(&ready, size, "mod-manager-vanilla");

        click_button(&mut ready, size, ButtonId::OpenSkins);
        assert_hits_fit_without_overlap(&ready, size, "skins");

        click_button(&mut ready, size, ButtonId::OpenSettings);
        assert_hits_fit_without_overlap(&ready, size, "settings");

        open_content_view(&mut ready, size);
        click_button(&mut ready, size, ButtonId::ModManagerPickProfile(1));
        click_button(&mut ready, size, ButtonId::DeleteTabProfile);
        assert_hits_fit_without_overlap(&ready, size, "confirm-remove-profile");
        click_button(&mut ready, size, ButtonId::CancelRemoveProfile);

        let mut installing = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Running(Progress {
                stage: Stage::Download,
                done: 268_800_000,
                total: 672_000_000,
                bytes_per_second: 67_200_000,
                note: None,
            }),
            ..StubBackend::default()
        }));
        installing.install_modal_open = true;
        assert_hits_fit_without_overlap(&installing, size, "install-running");
        click_button(&mut installing, size, ButtonId::CloseInstallModal);
        assert_hits_fit_without_overlap(&installing, size, "home-during-install");
        click_button(&mut installing, size, ButtonId::OpenSettings);
        assert_hits_fit_without_overlap(&installing, size, "settings-during-install");
        with_ui(size, (0.0, 0.0), |ui| {
            installing.layout(&mut Canvas::Hit(ui));
        });
        installing.scroll(0.0, -10_000.0);
        click_button(&mut installing, size, ButtonId::OpenHealthModal);
        assert_hits_fit_without_overlap(&installing, size, "health-modal");

        let mut install_failed = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Failed {
                stage: Stage::Download,
                error: "Connection timed out.".into(),
            },
            ..StubBackend::default()
        }));
        install_failed.install_modal_open = true;
        assert_hits_fit_without_overlap(&install_failed, size, "install-failed");
    }
}

fn assert_text_entry_visible(
    launcher: &mut MobileLauncher,
    size: [u32; 2],
    label: &str,
    required: &[ButtonId],
) {
    assert!(
        launcher.wants_text(),
        "{label}: expected wants_text() == true"
    );
    assert_hits_fit_without_overlap(launcher, size, label);
    // A sign-in form taller than the room above the keyboard scrolls: `required[0]`, the focused
    // field, shows as it is, and every other control comes into full view as the form scrolls.
    let shown = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .into_iter()
                .filter(|h| h.w >= 48.0 && h.h >= 30.0)
                .map(|h| h.id)
                .collect::<Vec<_>>()
        })
    };
    let at_rest = shown(launcher);
    assert!(
        at_rest.contains(&required[0]),
        "{label} @ {size:?}: focused control {:?} missing or under 48x30",
        required[0]
    );
    let (start, max) = (launcher.auth_scroll.get(), launcher.auth_scroll_max.get());
    let mut reached = at_rest;
    let mut offset = 0.0;
    while offset <= max {
        launcher.auth_scroll.set(offset);
        reached.extend(shown(launcher));
        offset += 8.0;
    }
    launcher.auth_scroll.set(max);
    reached.extend(shown(launcher));
    launcher.auth_scroll.set(start);
    for &id in required {
        assert!(
            reached.contains(&id),
            "{label} @ {size:?}: control {id:?} missing, under 48x30 or out of scroll reach"
        );
    }
}

#[test]
fn text_entry_screens_fit_above_phone_keyboard() {
    // Desktop/legacy pixel keyboard sizes + Android native-density A32 keyboard-up sizes (~200-250dp).
    for size in [
        [2400, 560],
        [1600, 450],
        [1280, 320],
        [914, 250],
        [914, 213],
        [914, 200],
    ] {
        // 1. Play Offline name (empty with validation hint + filled valid name)
        let mut auth = MobileLauncher::new(Box::new(StubBackend::default()));
        click_button(&mut auth, size, ButtonId::OpenOfflineEntry);
        assert_text_entry_visible(
            &mut auth,
            size,
            "kb-offline-empty",
            &[
                ButtonId::FocusOfflineName,
                ButtonId::ConfirmOffline,
                ButtonId::CancelOffline,
            ],
        );
        auth.typed("Player_One");
        assert_text_entry_visible(
            &mut auth,
            size,
            "kb-offline-filled",
            &[
                ButtonId::FocusOfflineName,
                ButtonId::ConfirmOffline,
                ButtonId::CancelOffline,
            ],
        );

        // 2. Ely.by sign-in (username, password, 2FA focus states + error message)
        click_button(&mut auth, size, ButtonId::CancelOffline);
        click_button(&mut auth, size, ButtonId::OpenElyEntry);
        for (tag, focus) in [
            ("kb-ely-user", ButtonId::FocusElyUsername),
            ("kb-ely-pass", ButtonId::FocusElyPassword),
            ("kb-ely-otp", ButtonId::FocusElyOtp),
        ] {
            click_button(&mut auth, size, focus);
            assert_text_entry_visible(
                &mut auth,
                size,
                tag,
                &[
                    focus,
                    ButtonId::FocusElyUsername,
                    ButtonId::FocusElyPassword,
                    ButtonId::FocusElyOtp,
                    ButtonId::ConfirmEly,
                    ButtonId::CancelEly,
                ],
            );
        }
        auth.ely_error = Some("Invalid username or password.".into());
        assert_text_entry_visible(
            &mut auth,
            size,
            "kb-ely-error",
            &[
                ButtonId::FocusElyOtp, // still focused from the loop above
                ButtonId::FocusElyUsername,
                ButtonId::FocusElyPassword,
                ButtonId::FocusElyOtp,
                ButtonId::ConfirmEly,
                ButtonId::CancelEly,
            ],
        );

        // 3. New Profile (clean + validation error + extra mods list) & host note()
        let mut signed_in = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            profiles: vec![
                Profile {
                    game: crate::launcher_backend::engines::MAIN.into(),
                    id: VANILLA.into(),
                    name: "Vanilla".into(),
                    description: "Base".into(),
                    mods: 0,
                    size: 672_000_000,
                    worlds: 1,
                    state: ProfileState::Installed,
                },
                Profile {
                    game: crate::launcher_backend::engines::MAIN.into(),
                    id: "my-pack".into(),
                    name: "My Pack".into(),
                    description: "Custom".into(),
                    mods: 1,
                    size: 3_000_000,
                    worlds: 1,
                    state: ProfileState::Installed,
                },
            ],
            selected_profile: "my-pack".into(),
            ..StubBackend::default()
        }));
        signed_in.note("The game closed unexpectedly last time.");
        assert_eq!(
            signed_in.status_note.as_deref(),
            Some("The game closed unexpectedly last time.")
        );

        open_content_view(&mut signed_in, size);
        click_button(&mut signed_in, size, ButtonId::OpenNewProfile);
        assert_text_entry_visible(
            &mut signed_in,
            size,
            "kb-new-profile",
            &[ButtonId::FocusRenameInput, ButtonId::SaveRenameProfile],
        );
        signed_in.mods_error = Some("Enter 1 to 32 characters.".into());
        assert_text_entry_visible(
            &mut signed_in,
            size,
            "kb-new-profile-error",
            &[ButtonId::FocusRenameInput, ButtonId::SaveRenameProfile],
        );
        click_button(&mut signed_in, size, ButtonId::SaveRenameProfile);
        click_button(&mut signed_in, size, ButtonId::RenameTabProfile);
        assert_text_entry_visible(
            &mut signed_in,
            size,
            "kb-rename",
            &[ButtonId::FocusRenameInput, ButtonId::SaveRenameProfile],
        );

        // 5. Mod Manager search input focused
        click_button(&mut signed_in, size, ButtonId::SaveRenameProfile);
        click_button(&mut signed_in, size, ButtonId::FocusModSearch);
        assert_text_entry_visible(
            &mut signed_in,
            size,
            "kb-mod-search",
            &[ButtonId::FocusModSearch, ButtonId::SubmitModSearch],
        );
    }
}

#[test]
fn new_profile_is_made_at_once_and_named_in_place_on_its_tab() {
    let shows = |l: &MobileLauncher, size: [u32; 2], id: ButtonId| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui)).iter().any(|h| h.id == id)
        })
    };
    // 914x213: the A32 with its keyboard up.
    let (phone, keyboard) = ([914, 411], [914, 213]);
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    open_content_view(&mut l, phone);
    click_button(&mut l, phone, ButtonId::OpenNewProfile);
    // Made and shown at once, its name ready to type: only that row above the keyboard.
    assert_eq!(l.backend().profiles()[1].name, "Profile 1");
    assert_eq!(l.mods_profile_id.as_deref(), Some("profile-1"));
    assert!(l.wants_text());
    assert!(shows(&l, keyboard, ButtonId::FocusRenameInput));
    assert!(!shows(&l, keyboard, ButtonId::OpenAccountSwitcher));

    // Tapping away keeps the default name; the next one is "Profile 2".
    click_button(&mut l, phone, ButtonId::ModManagerPickProfile(0));
    assert!(!l.wants_text());
    assert_eq!(l.backend().profiles()[1].name, "Profile 1");
    click_button(&mut l, phone, ButtonId::OpenNewProfile);
    assert_eq!(l.backend().profiles()[2].name, "Profile 2");

    // Typing a name and Enter renames it in place.
    l.typed("Pack\n");
    assert_eq!(l.backend().profiles()[2].name, "Pack");
    assert!(!l.wants_text());
    // The pencil and the bin belong to the modded tab shown, never to Vanilla.
    assert!(shows(&l, phone, ButtonId::RenameTabProfile));
    click_button(&mut l, phone, ButtonId::ModManagerPickProfile(0));
    assert!(!shows(&l, phone, ButtonId::RenameTabProfile));
    assert!(!shows(&l, phone, ButtonId::DeleteTabProfile));
}

// Walk the visible rows like a user. A sliver clipped at the edge is not a usable target.
fn reveal_setting(l: &mut MobileLauncher, size: [u32; 2], id: ButtonId) -> bool {
    l.scroll(0.0, f32::MAX);
    loop {
        let visible = with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .iter()
                .any(|hit| hit.id == id && hit.h >= 44.0)
        });
        if visible || l.settings_scroll >= l.settings_scroll_max.get() {
            return visible;
        }
        let before = l.settings_scroll;
        l.scroll(0.0, -32.0);
        assert!(l.settings_scroll > before, "cannot scroll to {id:?}");
    }
}

#[test]
fn settings_frees_the_install_cache_only_when_asked_and_installed() {
    let shows = |l: &MobileLauncher, size: [u32; 2], id: ButtonId| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui)).iter().any(|h| h.id == id)
        })
    };
    let signed_in = |setup: Setup, reclaim: u64| {
        MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup,
            reclaim,
            ..StubBackend::default()
        }))
    };
    for size in [[914, 411], [856, 384], [2400, 1080]] {
        // Nothing to free, or still installing: no offer.
        let mut none = signed_in(Setup::Ready, 0);
        click_button(&mut none, size, ButtonId::OpenSettings);
        assert!(!reveal_setting(&mut none, size, ButtonId::FreeSpace), "{size:?}");
        let mut busy = signed_in(Setup::Needed, 800_000_000);
        click_button(&mut busy, size, ButtonId::OpenSettings);
        assert!(!reveal_setting(&mut busy, size, ButtonId::FreeSpace), "{size:?}");

        let mut l = signed_in(Setup::Ready, 800_000_000);
        click_button(&mut l, size, ButtonId::OpenSettings);
        assert!(reveal_setting(&mut l, size, ButtonId::FreeSpace));
        assert_hits_fit_without_overlap(&l, size, "settings-free-space");
        // It asks first; any other tap is a no.
        click_button(&mut l, size, ButtonId::FreeSpace);
        assert!(shows(&l, size, ButtonId::ConfirmFreeSpace), "{size:?}");
        assert_hits_fit_without_overlap(&l, size, "free-space-confirm");
        click_button(&mut l, size, ButtonId::CancelFreeSpace);
        assert!(!shows(&l, size, ButtonId::ConfirmFreeSpace));
        assert_eq!(l.backend().reclaimable(), Some(800_000_000));
        click_button(&mut l, size, ButtonId::FreeSpace);
        click_button(&mut l, size, ButtonId::ConfirmFreeSpace);
        assert_eq!(l.backend().reclaimable(), Some(0));
        assert_eq!(l.freed, Some(Ok(800_000_000)));
        assert!(!shows(&l, size, ButtonId::FreeSpace), "{size:?}");
        assert_eq!(l.route, Route::Settings);
    }
}

#[test]
fn mobile_navigation_stays_at_the_bottom_on_every_page() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    for size in [[320, 740], [856, 384], [914, 411]] {
        let safe = if size[0] < size[1] {
            SafeInsets {
                top: 59.0,
                bottom: 34.0,
                ..SafeInsets::default()
            }
        } else {
            SafeInsets::PHONE
        };
        launcher.set_safe_insets(safe);
        // Home has no top-bar gear; the avatar's Accounts sheet still reaches Settings.
        click_button(&mut launcher, size, ButtonId::GoHome);
        assert!(!shown(&launcher, size).contains(&ButtonId::OpenSettings), "{size:?}");
        click_button(&mut launcher, size, ButtonId::OpenAccountSwitcher);
        assert!(shown(&launcher, size).contains(&ButtonId::OpenSettings), "{size:?}");
        click_button(&mut launcher, size, ButtonId::GoHome);
        for route in [
            ButtonId::GoHome,
            ButtonId::SearchLibrary,
            ButtonId::OpenMods,
            ButtonId::OpenSkins,
            ButtonId::OpenSettings,
        ] {
            click_button(&mut launcher, size, route);
            assert_hits_fit_without_overlap(&launcher, size, "mobile navigation");
            with_ui(size, (0.0, 0.0), |ui| {
                let hits = launcher.layout(&mut Canvas::Hit(ui));
                let tabs = [
                    hits.iter().find(|h| h.id == ButtonId::GoHome).unwrap(),
                    hits.iter()
                        .find(|h| h.id == ButtonId::SearchLibrary)
                        .unwrap(),
                    hits.iter().find(|h| h.id == ButtonId::OpenMods).unwrap(),
                    hits.iter().find(|h| h.id == ButtonId::OpenSkins).unwrap(),
                ];
                // Settings' header is a back circle (and a title in portrait); no avatar there.
                let top = if route == ButtonId::OpenSettings {
                    assert!(hits.iter().all(|h| h.id != ButtonId::OpenAccountSwitcher));
                    hits.iter().find(|h| h.id == ButtonId::SettingsBack).unwrap()
                } else {
                    hits.iter()
                        .find(|h| h.id == ButtonId::OpenAccountSwitcher)
                        .unwrap()
                };
                // Only the short layout keeps a gear in the top bar.
                let settings = hits.iter().find(|h| h.id == ButtonId::OpenSettings);
                assert!(top.y < tabs[0].y && settings.is_none_or(|s| s.y < tabs[0].y));
                for pair in tabs.windows(2) {
                    assert!(
                        pair[0].x + pair[0].w <= pair[1].x && (pair[0].y - pair[1].y).abs() < 0.5
                    );
                }
                for tab in tabs {
                    assert!(tab.x >= safe.left - 0.5 && tab.x + tab.w <= ui.w - safe.right + 0.5);
                    assert!(tab.y + tab.h <= ui.h - safe.bottom + 0.5);
                    assert!(
                        ui.h - safe.bottom - (tab.y + tab.h) < 40.0,
                        "{size:?}: navigation is not anchored at the bottom"
                    );
                }
            });
        }
    }
}

#[test]
fn an_iphone_safe_area_keeps_every_control_inside_it() {
    // iPhone 15/16 and 16 Pro Max in landscape, as Apple gives their safe areas (points = dp).
    let phones = [
        (
            [852, 393],
            SafeInsets {
                top: 0.0,
                right: 59.0,
                bottom: 21.0,
                left: 59.0,
            },
        ),
        (
            [956, 440],
            SafeInsets {
                top: 0.0,
                right: 62.0,
                bottom: 21.0,
                left: 62.0,
            },
        ),
        // Every Android phone takes the iPhone's (Meridian): the Galaxy A14 is 856x384 dp.
        ([856, 384], SafeInsets::PHONE),
        (
            [812, 375],
            SafeInsets {
                top: 24.0,
                right: 59.0,
                bottom: 48.0,
                left: 59.0,
            },
        ),
        (
            [914, 411],
            SafeInsets {
                top: 29.0,
                right: 72.0,
                bottom: 34.0,
                left: 60.0,
            },
        ),
    ];
    for (size, safe) in phones {
        let inside = |l: &MobileLauncher, label: &str| {
            assert_hits_fit_without_overlap(l, size, label);
            with_ui(size, (0.0, 0.0), |ui| {
                for h in l.layout(&mut Canvas::Hit(ui)) {
                    // The pop-up's surroundings close it: they reach the screen's edges.
                    if h.id == ButtonId::CloseProfilePopup {
                        continue;
                    }
                    assert!(
                        h.x >= safe.left - 0.5
                            && h.x + h.w <= ui.w - safe.right + 0.5
                            && h.y >= safe.top - 0.5
                            && h.y + h.h <= ui.h - safe.bottom + 0.5,
                        "{label} {size:?}: {:?} at ({}, {}, {}x{}) leaves the safe area",
                        h.id,
                        h.x,
                        h.y,
                        h.w,
                        h.h
                    );
                }
            });
        };
        let mut l = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            ..StubBackend::default()
        }));
        l.set_safe_insets(safe);
        inside(&l, "home");
        for (id, label) in [
            (ButtonId::OpenMods, "mods"),
            (ButtonId::OpenSkins, "skins"),
            (ButtonId::OpenSettings, "settings"),
            (ButtonId::GoHome, "home-from-settings"),
            (ButtonId::OpenAccountSwitcher, "accounts"),
            (ButtonId::GoHome, "home-again"),
            (ButtonId::ProfileOptions, "profile options"),
        ] {
            click_button(&mut l, size, id);
            inside(&l, label);
        }
        assert!(l.escape());
        assert!(l.library.menu.is_none());
        // A question or modal over the page.
        l.confirm_free_space = true;
        inside(&l, "question");
        l.confirm_free_space = false;
        l.health_modal_open = true;
        inside(&l, "health-modal");
        l.health_modal_open = false;

        let mut modal_install = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Running(Progress {
                stage: Stage::Download,
                done: 268_800_000,
                total: 672_000_000,
                bytes_per_second: 67_200_000,
                note: None,
            }),
            ..StubBackend::default()
        }));
        modal_install.set_safe_insets(safe);
        modal_install.install_modal_open = true;
        inside(&modal_install, "install-modal");
        // Before sign-in: the welcome card and its top bar.
        let mut welcome = MobileLauncher::new(Box::new(StubBackend::default()));
        welcome.set_safe_insets(safe);
        inside(&welcome, "welcome");
    }
}

#[path = "phone_dock_tests.rs"]
mod phone_dock_tests;

#[test]
fn landscape_home_keeps_the_dock_clear_of_profile_actions() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Alex".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    for size in [[320, 740], [812, 375], [932, 430]] {
        let safe = if size[0] < size[1] {
            SafeInsets {
                top: 59.0,
                bottom: 34.0,
                ..SafeInsets::default()
            }
        } else {
            SafeInsets::PHONE
        };
        l.set_safe_insets(safe);
        assert_hits_fit_without_overlap(&l, size, "mobile home");
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let rect = |id| hits.iter().find(|h| h.id == id).unwrap();
            let profile = rect(ButtonId::OpenActiveProfile);
            let play = rect(ButtonId::PlaySelected);
            for id in [
                ButtonId::GoHome,
                ButtonId::SearchLibrary,
                ButtonId::OpenMods,
                ButtonId::OpenSkins,
            ] {
                let tab = rect(id);
                assert!(tab.w >= 40.0 && tab.h >= 40.0);
                assert!(tab.y + tab.h <= ui.h - safe.bottom + 0.5);
                assert!(profile.y + profile.h <= tab.y || profile.x >= tab.x + tab.w);
                assert!(play.y + play.h <= tab.y || play.x >= tab.x + tab.w);
            }
        });
    }
}

fn phone_player_fixture(size: [u32; 2], setup: Setup) -> MobileLauncher {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Alex".into() }],
        active: Some(0),
        setup,
        ..StubBackend::default()
    }));
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    l
}

#[test]
fn phone_player_returns_to_the_source_and_never_queues_an_extra_install() {
    for size in [[384, 856], [390, 844], [856, 384], [844, 390]] {
        let mut l = phone_player_fixture(size, Setup::Ready);
        for id in [ButtonId::OpenSkins, ButtonId::OpenMods, ButtonId::SearchLibrary] {
            click_button(&mut l, size, id);
            let origin = l.route;
            if id == ButtonId::SearchLibrary {
                l.phone_search_query = "needle".into();
            }
            assert_eq!(click_button(&mut l, size, ButtonId::OpenActiveProfile), None);
            assert!(l.route == Route::Home && l.profile_detail && !l.profile_popup_open);
            assert_hits_fit_without_overlap(&l, size, "player detail");
            assert!(l.escape());
            assert_eq!(l.route, origin);
            assert!(!l.profile_detail);
            if id == ButtonId::SearchLibrary {
                assert!(l.browsing);
                assert_eq!(l.phone_search_query, "needle");
            }
        }
        click_button(&mut l, size, ButtonId::GoHome);
        click_button(&mut l, size, ButtonId::OpenSettings);
        click_button(&mut l, size, ButtonId::SelectSettingsTab(SettingsTab::Files));
        click_button(&mut l, size, ButtonId::OpenActiveProfile);
        click_button(&mut l, size, ButtonId::BackFromPlayer);
        assert_eq!(l.route, Route::Settings);
        assert_eq!(l.settings_tab, SettingsTab::Files);
        assert!(l.escape());
        assert_eq!(l.route, Route::Home);

        let mut busy = phone_player_fixture(
            size,
            Setup::Running(Progress {
                stage: Stage::Download,
                done: 100,
                total: 200,
                bytes_per_second: 20,
                note: None,
            }),
        );
        busy.install_modal_open = false;
        let ids = shown(&busy, size);
        assert!(ids.contains(&ButtonId::ViewInstallScreen));
        assert!(!ids.contains(&ButtonId::InstallSelected));
        assert!(!ids.contains(&ButtonId::PlaySelected));
        assert_eq!(click_button(&mut busy, size, ButtonId::OpenActiveProfile), None);
        assert!(busy.install_modal_open && !busy.profile_detail);
    }
}

#[test]
fn phone_search_filter_paint_and_hit_passes_agree_in_short_ime_space() {
    let l = MobileLauncher::new(Box::<StubBackend>::default());
    with_ui([320, 640], (0.0, 0.0), |ui| {
        let mut read_hits = Vec::new();
        let mut draw_hits = Vec::new();
        let read_h = l.phone_search_filters(&mut Canvas::Hit(ui), &mut read_hits, 16.0, 42.0, 288.0, 52.0);
        let draw_h = l.phone_search_filters(&mut Canvas::Draw(ui), &mut draw_hits, 16.0, 42.0, 288.0, 52.0);
        assert_eq!(read_h, draw_h);
        assert!(read_h <= 52.0);
        assert_eq!(read_hits.len(), 5);
        assert_eq!(draw_hits.len(), read_hits.len());
        for (i, (hit, drawn)) in read_hits.iter().zip(draw_hits).enumerate() {
            assert_eq!((hit.id, hit.x, hit.y, hit.w, hit.h), (drawn.id, drawn.x, drawn.y, drawn.w, drawn.h));
            assert!(hit.w >= 48.0 && hit.h == 48.0);
            assert!(hit.x >= 16.0 && hit.x + hit.w <= 304.0);
            assert!(hit.y >= 42.0 && hit.y + hit.h <= 94.0);
            assert!(read_hits[..i].iter().all(|earlier| earlier.x + earlier.w <= hit.x));
        }
    });
}

#[test]
fn phone_search_filters_keep_query_and_route_without_reordering_enter() {
    for size in [[384, 856], [390, 844], [411, 914], [844, 390], [856, 384]] {
        let mut backend = StubBackend {
            accounts: vec![Account::Offline { name: "Fixture".into() }],
            active: Some(0),
            setup: Setup::Needed,
            ..StubBackend::default()
        };
        for (name, mods) in [("Cherry Grove", 12), ("Cherry Valley", 1)] {
            backend.profiles.push(Profile {
                id: name.to_lowercase().replace(' ', "-"),
                name: name.into(),
                mods,
                ..backend.profiles[0].clone()
            });
        }
        if let ModSearch::Done(items) = &mut backend.search {
            items[0].name = "Cherry utility".into();
        } else {
            panic!("fixture needs local registry results");
        }
        let mut l = MobileLauncher::new(Box::new(backend));
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        click_button(&mut l, size, ButtonId::SearchLibrary);
        click_button(&mut l, size, ButtonId::FocusModSearch);
        l.typed("Cherry");
        let filters = [
            None,
            Some(super::PhoneSearchGroup::Profiles),
            Some(super::PhoneSearchGroup::Packs),
            Some(super::PhoneSearchGroup::Shaders),
            Some(super::PhoneSearchGroup::Mods),
        ];
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            for filter in filters {
                let pill = hits.iter().find(|h| h.id == ButtonId::FilterPhoneSearch(filter)).unwrap();
                assert!(pill.w >= 48.0 && pill.h >= 48.0);
            }
        });
        assert_hits_fit_without_overlap(&l, size, "global phone search pills and rows");
        let profiles = l.backend.profiles();
        let cached = l.backend.mod_search();
        let ids = |l: &MobileLauncher| {
            l.phone_search_results(&profiles, &cached, "cherry")
                .iter().map(|r| r.2).collect::<Vec<_>>()
        };
        assert_eq!(ids(&l), [
            ButtonId::SelectProfile(1),
            ButtonId::SelectProfile(2),
            ButtonId::FindProject(ProfileContent::Mods, 0),
        ]);
        assert_eq!(click_button(&mut l, size, ButtonId::FilterPhoneSearch(filters[2])), None);
        assert!(ids(&l).is_empty());
        assert_eq!(l.phone_search_target(), None, "never navigate to a hidden result");
        assert_eq!(l.phone_search_query, "Cherry");
        assert_eq!(click_button(&mut l, size, ButtonId::FilterPhoneSearch(filters[4])), None);
        assert_eq!(l.phone_search_target(), Some(ButtonId::OpenRegistryModDetails(0)));
        assert_eq!(l.backend.mod_search(), cached, "selection never submits a new registry query");
        assert_eq!(click_button(&mut l, size, ButtonId::FilterPhoneSearch(filters[1])), None);
        assert_eq!(ids(&l), [ButtonId::SelectProfile(1), ButtonId::SelectProfile(2)]);
        assert_eq!(click_button(&mut l, size, ButtonId::SelectProfile(2)), None);
        assert_eq!(l.backend.selected_profile(), "cherry-valley");
        assert!(l.profile_detail);
        click_button(&mut l, size, ButtonId::BackFromPlayer);
        assert!(l.phone_browsing());
        assert_eq!(l.phone_search_filter, filters[1]);
        assert_eq!(l.phone_search_query, "Cherry");
        assert_eq!(l.phone_search_target(), Some(ButtonId::SelectProfile(1)));
        assert!(matches!(l.backend.setup(), Setup::Needed));
        assert!(!l.install_modal_open && !l.file_busy);
        click_button(&mut l, size, ButtonId::ClearPhoneSearch);
        assert!(l.phone_search_query.is_empty() && l.phone_search_filter.is_none());
    }
}


#[test]
fn android_global_search_keeps_six_tiles_aligned_and_restores_them_on_back() {
    for size in [[320, 498], [360, 740], [411, 914]] {
        let mut l = android_add_fixture(size);
        l.test_android_account_drawer = true;
        let safe = SafeInsets::android_window(size[0] as f32, size[1] as f32, SafeInsets::default(), true);
        l.set_safe_insets(safe);
        click_button(&mut l, size, ButtonId::SearchLibrary);
        let grid = |l: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            // Profiles and Skins also have smaller targets in the dock.
            let get = |id| *hits.iter().filter(|h| h.id == id).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
            let avatar = get(ButtonId::OpenPhoneAccountDrawer);
            let mut focus = hits.iter().filter(|h| h.id == ButtonId::FocusModSearch).copied().collect::<Vec<_>>();
            focus.sort_by(|a, b| a.x.total_cmp(&b.x));
            let [icon, entry] = focus.as_slice() else { panic!("both the idle magnifier and entry should focus Search") };
            assert_eq!((avatar.y, avatar.w, avatar.h), (safe.top + 2.0, 44.0, 44.0));
            assert_eq!((icon.y, icon.h, icon.w), (safe.top + 72.0, 48.0, 44.0));
            assert_eq!((entry.x, entry.y, entry.h), (icon.x + icon.w, icon.y, icon.h));
            assert!(!hits.iter().any(|h| h.id == ButtonId::SubmitModSearch));
            let field = icon;
            let tiles = [
                ButtonId::Discover(ProfileContent::Packs),
                ButtonId::Discover(ProfileContent::Shaders),
                ButtonId::Discover(ProfileContent::Mods),
                ButtonId::OpenMods,
                ButtonId::OpenSkins,
                ButtonId::BrowseFiles,
            ].map(get);
            let first = tiles[0];
            assert_eq!((first.x, first.y), (field.x, field.y + field.h + 18.0));
            assert_eq!(tiles[1].x + first.w, entry.x + entry.w);
            assert!(first.w >= 44.0 && first.h >= 44.0 && first.h <= 68.0);
            if size[1] >= 740 {
                assert_eq!(first.h, 68.0);
            }
            for (i, tile) in tiles.iter().enumerate() {
                assert_eq!((tile.w, tile.h), (first.w, first.h));
                assert_eq!(tile.x, first.x + (i % 2) as f32 * (first.w + 16.0));
                assert_eq!(tile.y, first.y + (i / 2) as f32 * (first.h + 16.0));
            }
            tiles.map(|h| (h.x, h.y, h.w, h.h))
        });
        let before = grid(&l);
        assert_hits_fit_without_overlap(&l, size, "portrait Search grid");
        // Tap each part by coordinates: click_button would always choose the first shared ID.
        let focus_centres = with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui)).into_iter()
                .filter(|h| h.id == ButtonId::FocusModSearch)
                .map(|h| (h.x + h.w * 0.5, h.y + h.h * 0.5))
                .collect::<Vec<_>>()
        });
        assert_eq!(focus_centres.len(), 2);
        for centre in focus_centres {
            assert!(with_ui(size, centre, |ui| l.click(ui)).is_none());
            assert!(l.wants_text());
            let focused = shown(&l, size);
            assert!(focused.contains(&ButtonId::ClosePhoneBrowseSearch));
            assert!(!focused.contains(&ButtonId::Discover(ProfileContent::Packs)));
            l.typed("Cherry");
            assert!(shown(&l, size).contains(&ButtonId::ClearPhoneSearch));
            assert!(l.escape() && l.phone_browsing() && !l.mod_search_focused);
            assert_eq!(grid(&l), before);
        }
    }
}

#[test]
fn android_global_search_back_clears_query_and_focus_but_clear_button_keeps_focus() {
    let mut backend = StubBackend {
        accounts: vec![Account::Offline { name: "Fixture".into() }],
        active: Some(0),
        setup: Setup::Needed,
        ..StubBackend::default()
    };
    backend.profiles[0].name = "Cherry Grove".into();
    let size = [390, 844];
    let mut l = MobileLauncher::new(Box::new(backend));
    l.test_android_add_sheet = true;
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    click_button(&mut l, size, ButtonId::SearchLibrary);
    click_button(&mut l, size, ButtonId::FocusModSearch);
    l.typed("Cherry");
    assert!(l.escape());
    assert!(l.phone_browsing());
    assert!(l.phone_search_query.is_empty());
    assert!(!l.mod_search_focused);
    assert!(l.phone_search_filter.is_none());
    l.typed("ignored while unfocused");
    assert!(l.phone_search_query.is_empty());
    click_button(&mut l, size, ButtonId::FocusModSearch);
    l.typed("Cherry");
    click_button(&mut l, size, ButtonId::ClearPhoneSearch);
    assert!(l.phone_search_query.is_empty() && l.mod_search_focused);
    l.typed("Cherry");
    assert_eq!(l.phone_search_query, "Cherry");
    assert!(!l.file_busy && !l.install_modal_open);
}

#[test]
fn phone_search_enter_and_tap_return_to_the_same_query_without_actions() {
    for size in [[384, 856], [856, 384], [390, 844], [844, 390]] {
        let mut b = StubBackend {
            accounts: vec![Account::Offline { name: "Alex".into() }],
            active: Some(0),
            setup: Setup::Needed,
            ..StubBackend::default()
        };
        for name in ["Cherry Grove", "Cherry Valley"] {
            b.profiles.push(Profile {
                id: name.to_lowercase().replace(' ', "-"),
                name: name.into(),
                ..b.profiles[0].clone()
            });
        }
        let mut l = MobileLauncher::new(Box::new(b));
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        l.mod_search_query = "catalogue only".into();
        click_button(&mut l, size, ButtonId::SearchLibrary);
        click_button(&mut l, size, ButtonId::FocusModSearch);
        l.typed("Cherry");
        assert_eq!(l.phone_search_query, "Cherry");
        assert_eq!(l.mod_search_query, "catalogue only");
        let ids = shown(&l, size);
        assert!(ids.contains(&ButtonId::ClearPhoneSearch));
        let displayed = ids.iter().find(|id| matches!(id, ButtonId::SelectProfile(_)));
        assert_eq!(displayed, Some(&ButtonId::SelectProfile(1)));
        assert_eq!(l.phone_search_target(), displayed.copied());
        assert_hits_fit_without_overlap(&l, size, "phone search with text");
        l.typed("\n");
        assert!(l.profile_detail && !l.wants_text());
        assert_eq!(l.backend().selected_profile(), "cherry-grove");
        assert!(matches!(l.backend().setup(), Setup::Needed));
        assert!(!l.install_modal_open && !l.installed_import_open && !l.file_busy);
        click_button(&mut l, size, ButtonId::BackFromPlayer);
        assert!(l.phone_browsing());
        assert_eq!(l.phone_search_query, "Cherry");
        assert_eq!(l.mod_search_query, "catalogue only");
        assert_eq!(click_button(&mut l, size, ButtonId::SelectProfile(2)), None);
        assert_eq!(l.backend().selected_profile(), "cherry-valley");
        assert!(l.escape() && l.phone_browsing());
        click_button(&mut l, size, ButtonId::GoHome);
        click_button(&mut l, size, ButtonId::SearchLibrary);
        assert_eq!(l.phone_search_query, "Cherry");
        click_button(&mut l, size, ButtonId::FocusModSearch);
        assert!(l.escape());
        assert!(l.phone_browsing() && l.phone_search_query.is_empty() && l.wants_text());

        // A file action is never executed merely because it happens to be result #1.
        l.typed("Import files");
        assert!(shown(&l, size).contains(&ButtonId::BrowseFiles));
        assert_eq!(l.handle_button(ButtonId::SubmitModSearch), None);
        assert!(l.phone_browsing() && !l.file_busy && !l.installed_import_open);
        click_button(&mut l, size, ButtonId::ClearPhoneSearch);
        assert!(l.phone_search_query.is_empty() && l.wants_text());
        assert_eq!(l.mod_search_query, "catalogue only");
        assert_hits_fit_without_overlap(&l, size, "phone search after clear");
    }
}

#[test]
fn phone_active_panel_can_be_tucked_away_and_restored_without_hiding_the_portrait_player() {
    for size in [[856, 384], [844, 390]] {
        let mut l = phone_player_fixture(size, Setup::Ready);
        click_button(&mut l, size, ButtonId::ToggleMobilePanel);
        assert!(l.mobile_panel_hidden);
        assert_hits_fit_without_overlap(&l, size, "collapsed landscape");
        let ids = shown(&l, size);
        assert!(ids.contains(&ButtonId::ToggleMobilePanel));
        assert!(!ids.contains(&ButtonId::OpenActiveProfile));
        assert!(!ids.contains(&ButtonId::PlaySelected));
        let tall = [size[1], size[0]];
        l.set_safe_insets(SafeInsets::minimum(tall[0] as f32, tall[1] as f32));
        let ids = shown(&l, tall);
        assert!(ids.contains(&ButtonId::OpenActiveProfile));
        assert!(!ids.contains(&ButtonId::ToggleMobilePanel));
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        click_button(&mut l, size, ButtonId::ToggleMobilePanel);
        assert!(!l.mobile_panel_hidden);
        assert!(shown(&l, size).contains(&ButtonId::OpenActiveProfile));
        assert_hits_fit_without_overlap(&l, size, "restored landscape");
    }
}

#[test]
fn phone_profile_options_have_one_anchor_and_the_player_label_is_not_a_picker() {
    for size in [[384, 856], [390, 844], [856, 384], [844, 390]] {
        let mut l = phone_player_fixture(size, Setup::Ready);
        let count = |l: &MobileLauncher| {
            shown(l, size).into_iter().filter(|id| *id == ButtonId::ProfileOptions).count()
        };
        let landscape = size[0] > size[1];
        assert_eq!(count(&l), usize::from(landscape));
        assert!(!shown(&l, size).contains(&ButtonId::ToggleProfilePicker));
        if landscape {
            with_ui(size, (0.0, 0.0), |ui| {
                let hits = l.layout(&mut Canvas::Hit(ui));
                let body = hits.iter().find(|h| h.id == ButtonId::OpenActiveProfile).unwrap();
                let more = hits.iter().find(|h| h.id == ButtonId::ProfileOptions).unwrap();
                let label = (body.x + body.w * 0.5, more.y + more.h * 0.5);
                assert!(!hits.iter().any(|h| h.contains(label)));
                assert!(more.w >= 44.0 && more.h >= 44.0);
            });
            click_button(&mut l, size, ButtonId::ProfileOptions);
            assert!(l.library.menu.is_some() && !l.profile_popup_open);
            assert!(l.escape());
            assert!(!l.profile_detail);
        }
        click_button(&mut l, size, ButtonId::OpenActiveProfile);
        assert_eq!(count(&l), 1);
        if landscape {
            click_button(&mut l, size, ButtonId::ToggleMobilePanel);
            assert_eq!(count(&l), 1);
        }
        click_button(&mut l, size, ButtonId::ProfileOptions);
        let ids = shown(&l, size);
        assert!(ids.contains(&ButtonId::PinProfile(0)));
        assert!(!ids.contains(&ButtonId::SelectProfile(0)));
        assert!(!ids.contains(&ButtonId::DeleteTabProfile));
        assert!(l.escape() && l.profile_detail && !l.profile_popup_open);
        assert_eq!(l.backend().selected_profile(), VANILLA);
        assert_hits_fit_without_overlap(&l, size, "detail after options");
    }
}

#[test]
fn phone_recent_swipes_lock_axis_and_reveal_unselected_profiles() {
    for size in [[384, 856], [856, 384]] {
        let mut b = StubBackend {
            accounts: vec![Account::Offline { name: "Alex".into() }],
            active: Some(0),
            setup: Setup::Ready,
            ..StubBackend::default()
        };
        for i in 1..10 {
            b.profiles.push(Profile {
                id: format!("pack-{i}"),
                name: format!("Pack {i}"),
                ..b.profiles[0].clone()
            });
        }
        let mut l = MobileLauncher::new(Box::new(b));
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        let at = |l: &MobileLauncher, i| {
            with_ui(size, (0.0, 0.0), |ui| {
                l.layout(&mut Canvas::Hit(ui))
                    .into_iter()
                    .find(|h| h.id == ButtonId::SelectProfile(i))
                    .map(|h| (h.x + h.w * 0.5, h.y + h.h * 0.5))
            })
        };
        assert!(at(&l, 9).is_none());
        l.drag_from(at(&l, 0).unwrap());
        l.scroll(-10_000.0, -1.0);
        l.scroll(0.0, -35.0);
        assert_eq!(l.feed_scroll.get(), 0.0);
        assert!(at(&l, 0).is_none());
        assert!(at(&l, 9).is_some());
        assert_eq!(l.backend().selected_profile(), VANILLA);
        assert!(!l.profile_detail);
        l.drag_from(at(&l, 9).unwrap());
        l.scroll(-2.0, -55.0);
        assert!(l.feed_scroll.get() > 0.0);
        assert_hits_fit_without_overlap(&l, size, "recent shelf after a drag");
    }
}

#[test]
fn compact_landscape_keeps_discovery_and_log_search_reachable() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Alex".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [812, 375];
    l.set_safe_insets(SafeInsets {
        top: 24.0,
        bottom: 48.0,
        ..SafeInsets::PHONE
    });
    assert_hits_fit_without_overlap(&l, size, "compact landscape home");
    let mut ids = shown(&l, size);
    for _ in 0..40 {
        l.scroll(0.0, -60.0);
        ids.extend(shown(&l, size));
    }
    l.scroll(0.0, 10000.0);
    let positions = [ProfileContent::Packs, ProfileContent::Shaders, ProfileContent::Mods]
        .map(|kind| ids.iter().position(|id| *id == ButtonId::Discover(kind)).unwrap());
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    click_button(&mut l, size, ButtonId::OpenLog);
    click_button(&mut l, size, ButtonId::ToggleLogSearch);
    assert!(shown(&l, size).contains(&ButtonId::FocusLogSearch));
    assert_hits_fit_without_overlap(&l, size, "compact landscape log search");
}

#[test]
fn narrow_layouts_keep_profile_tools_and_skin_targets_separate() {
    let mut backend = StubBackend {
        accounts: vec![
            Account::Offline {
                name: "LongAccountName1".into(),
            },
            Account::Offline {
                name: "LongAccountName2".into(),
            },
        ],
        active: Some(0),
        setup: Setup::Ready,
        selected_profile: "custom".into(),
        mods: Vec::new(),
        ..StubBackend::default()
    };
    backend.profiles.push(Profile {
        id: "custom".into(),
        name: "W".repeat(32),
        ..backend.profiles[0].clone()
    });
    let mut l = MobileLauncher::new(Box::new(backend));
    // Tall inputs stress the shared layout independently of Android's orientation policy.
    let tall = SafeInsets {
        top: 59.0,
        bottom: 34.0,
        ..SafeInsets::default()
    };
    for (size, safe) in [
        ([568, 320], SafeInsets::PHONE),
        ([320, 740], tall),
        ([360, 800], tall),
    ] {
        l.set_safe_insets(safe);
        let check = |l: &MobileLauncher, label: &str| {
            assert_hits_fit_without_overlap(l, size, label);
            with_ui(size, (0.0, 0.0), |ui| {
                l.draw(ui);
                l.layout(&mut Canvas::Hit(ui))
            })
        };
        check(&l, "narrow home");
        if size[1] > size[0] {
            click_button(&mut l, size, ButtonId::OpenActiveProfile);
            click_button(&mut l, size, ButtonId::ProfileOptions);
            let hits = check(&l, "narrow profile options");
            let pin = hits.iter().find(|h| h.id == ButtonId::PinProfile(1)).unwrap();
            assert!(pin.w >= 200.0 && pin.h >= 44.0);
            assert!(l.escape());
            click_button(&mut l, size, ButtonId::BackFromPlayer);
        } else {
            click_button(&mut l, size, ButtonId::ToggleProfilePicker);
            let hits = check(&l, "inline profile picker");
            let row = hits.iter().find(|h| h.id == ButtonId::SelectProfile(1)).unwrap();
            assert!(row.w >= 240.0, "{size:?}: menu shrank to dock pill width");
            click_button(&mut l, size, ButtonId::CloseProfilePopup);
        }
        click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
        check(&l, "narrow accounts");
        click_button(&mut l, size, ButtonId::OpenMods);
        let hits = check(&l, "narrow profiles list");
        for i in 0..4 {
            let pill = hits
                .iter()
                .find(|h| h.id == ButtonId::FilterProfiles(i))
                .unwrap();
            assert!(pill.w >= 44.0 && pill.h >= 44.0, "{size:?}: filter {i} is {}x{}", pill.w, pill.h);
        }
        // A row opens the profile's Detail; its "Add content" leads to the tools below.
        click_button(&mut l, size, ButtonId::SelectProfile(1));
        assert!(l.profile_detail);
        check(&l, "narrow profile detail");
        let content = l.profile_content;
        click_button(&mut l, size, ButtonId::Discover(content));
        let hits = check(&l, "narrow profile tools");
        for id in [
            ButtonId::EditIcon,
            ButtonId::RenameTabProfile,
            ButtonId::DeleteTabProfile,
        ] {
            let tool = hits.iter().find(|h| h.id == id).unwrap();
            assert!(tool.w >= 29.0, "{size:?}: {id:?} clipped to {}", tool.w);
        }
        let imported = ButtonId::SelectProfileContent(ProfileContent::Imported);
        assert!(hits.iter().find(|h| h.id == imported).unwrap().w >= 70.0);
        click_button(&mut l, size, ButtonId::OpenSkins);
        let hits = check(&l, "narrow wardrobe");
        let (x, y, w, h) = l.skin_drag_bounds.get().unwrap();
        for i in 0..SKIN_SLOTS {
            let slot = hits.iter().find(|s| s.id == ButtonId::SkinSlot(i)).unwrap();
            assert!(
                slot.x >= x + w || slot.y >= y + h,
                "{size:?}: slot {i} steals model drags"
            );
            assert!(slot.w >= 44.0 && slot.h >= 44.0);
        }
        click_button(&mut l, size, ButtonId::GoHome);
    }
}

#[test]
fn inline_profile_dropdown_fits_its_pill_and_scrolls_long_lists() {
    let mut profiles = vec![Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: VANILLA.into(),
        name: "Vanilla".into(),
        description: "Base".into(),
        mods: 0,
        size: 672_000_000,
        worlds: 1,
        state: ProfileState::Installed,
    }];
    for i in 1..=11 {
        profiles.push(Profile {
            game: crate::launcher_backend::engines::MAIN.into(),
            id: format!("pack-{i}"),
            name: format!("Modpack {i}"),
            description: "Custom pack".into(),
            mods: i,
            size: (i as u64) * 12_000_000,
            worlds: i % 3,
            state: ProfileState::Installed,
        });
    }

    for size in [[620, 360], [600, 440]] {
        let mut launcher = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            profiles: profiles.clone(),
            selected_profile: VANILLA.into(),
            ..StubBackend::default()
        }));

        click_button(&mut launcher, size, ButtonId::ToggleProfilePicker);
        assert!(launcher.profile_popup_open);
        assert_hits_fit_without_overlap(&launcher, size, "profile-dropdown-long");

        with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            let bar = hits
                .iter()
                .find(|h| h.id == ButtonId::ToggleProfilePicker)
                .unwrap();
            let first_row = hits
                .iter()
                .find(|h| h.id == ButtonId::SelectProfile(0))
                .unwrap();
            let scroll_down = hits
                .iter()
                .find(|h| h.id == ButtonId::ProfileScrollDown)
                .expect("expected scrollbar down region when 12 profiles overflow dropdown");

            // The short layout still has an inline picker above the list and dock.
            assert!(first_row.y >= bar.y + bar.h);
            assert!(scroll_down.y + scroll_down.h < ui.h - 44.0);
            assert!(
                first_row.x >= bar.x && scroll_down.x + scroll_down.w <= bar.x + bar.w,
                "size {size:?}: dropdown rows + scrollbar must match profile bar horizontal bounds"
            );
        });

        // A short drag moves the rows without waiting for a whole row.
        launcher.scroll(0.0, -10.0);
        assert!(launcher.profile_fraction > 0.0);
        assert_hits_fit_without_overlap(&launcher, size, "profile-dropdown-partial");
        launcher.scroll(0.0, 10.0);
        // Scroll down via scrollbar tap + a long drag up until the final profile is visible and selectable.
        click_button(&mut launcher, size, ButtonId::ProfileScrollDown);
        assert_eq!(launcher.profile_scroll, 1);
        launcher.scroll(0.0, -1000.0);
        assert_hits_fit_without_overlap(&launcher, size, "profile-dropdown-scrolled-bottom");
        click_button(&mut launcher, size, ButtonId::SelectProfile(11));
        assert!(!launcher.profile_popup_open);
        assert_eq!(launcher.backend().selected_profile(), "pack-11");
    }
}

#[test]
fn launcher_font_choice_persists_in_horizon_txt_across_restarts() {
    let unique = format!(
        "meridian-font-pref-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("horizon.txt"),
        "friendsRelay:wss://relay.example\n",
    )
    .unwrap();

    let size = [914, 411];
    crate::ui_theme::set_pixel_font(false);

    let make_launcher = |dir: &std::path::Path| {
        MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            ..StubBackend::default()
        }))
        .with_prefs_dir(dir.to_path_buf())
    };

    let mut first = make_launcher(&dir);
    assert!(!crate::ui_theme::pixel_font());
    click_button(&mut first, size, ButtonId::OpenSettings);
    click_button(&mut first, size, ButtonId::ToggleLauncherFont);
    assert!(crate::ui_theme::pixel_font());
    assert_eq!(
        crate::ui_theme::preference(&dir, "launcherFont").as_deref(),
        Some("pixel")
    );
    assert_eq!(
        crate::ui_theme::preference(&dir, "friendsRelay").as_deref(),
        Some("wss://relay.example")
    );

    // Simulate a fresh launcher process after switching back from the game.
    crate::ui_theme::set_pixel_font(false);
    let mut restarted = make_launcher(&dir);
    assert!(crate::ui_theme::pixel_font());

    // Toggle back to modern and verify that persists across the next restart too.
    click_button(&mut restarted, size, ButtonId::OpenSettings);
    click_button(&mut restarted, size, ButtonId::ToggleLauncherFont);
    assert!(!crate::ui_theme::pixel_font());
    assert_eq!(
        crate::ui_theme::preference(&dir, "launcherFont").as_deref(),
        Some("modern")
    );

    crate::ui_theme::set_pixel_font(true);
    let _third = make_launcher(&dir);
    assert!(!crate::ui_theme::pixel_font());

    crate::ui_theme::set_pixel_font(false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn skins_put_on_a_chosen_png_and_send_ely_to_its_website() {
    let skins = Arc::new(Mutex::new(SkinStub::default()));
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![
            Account::Microsoft {
                name: "Steve".into(),
            },
            Account::Ely {
                name: "Alex".into(),
            },
            Account::Offline {
                name: "Notch".into(),
            },
        ],
        active: Some(0),
        setup: Setup::Ready,
        skins: skins.clone(),
        ..StubBackend::default()
    }));
    let size = [914, 411];
    let ids = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .iter()
                .map(|h| h.id)
                .collect::<Vec<_>>()
        })
    };
    click_button(&mut l, size, ButtonId::OpenSkins);
    click_button(&mut l, size, ButtonId::EditSkin);
    assert_eq!(
        click_button(&mut l, size, ButtonId::PickSkin),
        Some(Action::PickSkin)
    );
    // Nothing to put on until the picker hands a file over.
    l.poll();
    assert!(!ids(&l).contains(&ButtonId::UseSkin));

    // The chosen PNG stays local to the editor until Use skin.
    skins.lock().unwrap().picked = Some(Ok(PickedSkin {
        png: b"skin.png".to_vec(),
        face: [7; 8 * 8 * 4],
        skin: vec![9; 64 * 64 * 4].into(),
    }));
    l.poll();
    assert!(!l.skin_slim);
    assert!(l.wardrobe_open && !l.skin_uploading);
    assert!(skins.lock().unwrap().uploads.is_empty());
    click_button(&mut l, size, ButtonId::UseSkin);
    assert!(l.skin_uploading);
    assert_eq!(
        skins.lock().unwrap().uploads,
        vec![(b"skin.png".to_vec(), false)]
    );
    for size in [[914, 411], [856, 384], [2400, 1080]] {
        assert_hits_fit_without_overlap(&l, size, "skin-chosen");
    }
    // While it goes on there is no retry button to tap.
    assert!(!ids(&l).contains(&ButtonId::UseSkin));
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    assert!(
        l.skin_pick.is_none(),
        "uploaded: the account's own head shows it"
    );

    // The model switch previews the new arms before committing them.
    click_button(&mut l, size, ButtonId::SkinArms(true));
    assert_eq!(skins.lock().unwrap().uploads.len(), 1);
    click_button(&mut l, size, ButtonId::UseSkin);
    assert_eq!(
        skins.lock().unwrap().uploads,
        vec![(b"skin.png".to_vec(), false), (b"skin.png".to_vec(), true)]
    );
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();

    click_button(&mut l, size, ButtonId::PickSkin);
    skins.lock().unwrap().picked = Some(Err("Choose a 64x64 PNG skin.".into()));
    l.poll();
    assert_eq!(l.skin_error.as_deref(), Some("Choose a 64x64 PNG skin."));
    assert!(l.escape() && !l.wardrobe_open);

    l.backend.switch_account(1).unwrap();
    assert_eq!(
        click_button(&mut l, size, ButtonId::OpenElySkins),
        Some(Action::OpenUrl(ELY_SKINS.into()))
    );
    assert!(
        !ids(&l).contains(&ButtonId::PickSkin),
        "Ely.by: on its website"
    );
    assert!(
        !ids(&l).contains(&ButtonId::SkinSlot(0)),
        "Ely.by: no slots"
    );
    assert_eq!(l.handle_button(ButtonId::PickSkin), None);
    assert_eq!(l.handle_button(ButtonId::EditSkin), None);
    assert!(!l.wardrobe_open);
    l.backend.switch_account(2).unwrap();
    click_button(&mut l, size, ButtonId::EditSkin);
    assert!(ids(&l).contains(&ButtonId::PickSkin));
    assert!(!ids(&l).contains(&ButtonId::OpenCapes));
    assert!(l.escape());
    for slot in 0..SKIN_SLOTS {
        assert!(ids(&l).contains(&ButtonId::SkinSlot(slot)));
    }
}

#[test]
fn desktop_wardrobe_preserves_page_and_drag_only_rotates() {
    let player = Account::Offline { name: "Alex".into() };
    let mut backend = StubBackend {
        accounts: vec![player.clone()],
        active: Some(0),
        setup: Setup::Needed,
        ..StubBackend::default()
    };
    backend.save_skin_slot(3, vec![3], true);
    backend.save_skin_slot(0, vec![0], false);
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    let size = [1024, 576];
    let page = l.route;
    let initial = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
    assert!(initial.iter().any(|h| h.id == ButtonId::InstallSelected));
    let (x, y, w, h) = l.panel_model.get().unwrap();
    l.drag_from((x + w * 0.5, y + h * 0.5));
    let yaw = l.skin_yaw;
    l.scroll(60.0, 0.0);
    assert!(l.skin_yaw > yaw);
    let rotated = l.skin_yaw;
    click_button(&mut l, size, ButtonId::CycleSkin(true));
    assert_eq!(l.skin_slot, 3);
    assert_eq!(l.skin_yaw, rotated);
    assert!(l.backend.skin_slots(&player)[0].as_ref().unwrap().worn);
    click_button(&mut l, size, ButtonId::EditSkin);
    assert!(l.showing_skins());
    assert_eq!(l.route, page);
    assert_hits_fit_without_overlap(&l, size, "wardrobe");
    click_button(&mut l, size, ButtonId::ResetSkinView);
    assert_eq!((l.skin_yaw, l.skin_pitch), (-0.44, 0.15));
    assert!(l.escape());
    assert!(!l.wardrobe_open);
    assert_eq!(l.route, page);
    assert_eq!(l.skin_slot, 0);
}

#[test]
fn desktop_settings_filter_narrows_and_restores_rows() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Steve".into() }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    let size = [1024, 576];
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::FocusSettingsFilter);
    l.typed("anim");
    let controls = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
    assert!(controls.iter().any(|h| h.id == ButtonId::ToggleAnimations));
    assert!(!controls.iter().any(|h| h.id == ButtonId::ToggleLanguagePicker));
    assert_eq!(l.settings_scroll_max.get(), 0.0);
    assert!(l.escape());
    assert!(l.settings_filter.is_empty());
    assert_eq!(l.route, Route::Settings);
}

#[test]
fn skin_slots_select_preview_save_and_keep_failed_uploads() {
    let skins = Arc::new(Mutex::new(SkinStub::default()));
    let steve = Account::Microsoft {
        name: "Steve".into(),
    };
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![steve.clone()],
        active: Some(0),
        setup: Setup::Ready,
        skins: skins.clone(),
        ..StubBackend::default()
    }));
    let size = [914, 411];
    let ids = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .iter()
                .map(|h| h.id)
                .collect::<Vec<_>>()
        })
    };

    click_button(&mut l, size, ButtonId::OpenSkins);
    assert_eq!(l.skin_slot, 0);
    for slot in 0..SKIN_SLOTS {
        assert!(ids(&l).contains(&ButtonId::SkinSlot(slot)));
    }

    // Tapping an empty slot selects it and opens the file picker straight away.
    assert_eq!(
        click_button(&mut l, size, ButtonId::SkinSlot(1)),
        Some(Action::PickSkin)
    );
    assert_eq!(l.skin_slot, 1);

    // An empty slot opens Wardrobe and asks for a PNG. It never writes by itself.
    skins.lock().unwrap().picked = Some(Ok(PickedSkin {
        png: b"slot-two.png".to_vec(),
        face: [7; 8 * 8 * 4],
        skin: vec![9; 64 * 64 * 4].into(),
    }));
    l.poll();
    assert!(l.wardrobe_open && l.backend.skin_slots(&steve)[1].is_none());
    assert!(skins.lock().unwrap().uploads.is_empty());
    click_button(&mut l, size, ButtonId::UseSkin);
    assert_eq!(skins.lock().unwrap().uploads.len(), 1);
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    let slots = l.backend.skin_slots(&steve);
    assert!(slots[0].is_none());
    assert_eq!(slots[1].as_ref().unwrap().png, b"slot-two.png");
    assert!(!slots[1].as_ref().unwrap().slim);
    assert!(slots[1].as_ref().unwrap().worn);
    assert!(!ids(&l).contains(&ButtonId::UseSkin));

    // Preview and save slim arms for this slot only.
    click_button(&mut l, size, ButtonId::SkinArms(true));
    assert!(!l.backend.skin_slots(&steve)[1].as_ref().unwrap().slim);
    click_button(&mut l, size, ButtonId::UseSkin);
    assert_eq!(skins.lock().unwrap().uploads.len(), 2);
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    assert!(l.backend.skin_slots(&steve)[1].as_ref().unwrap().slim);

    assert!(l.escape());
    // Picking a new skin into slot 6 (index 5) when upload fails keeps it in slot 6 and shows
    // the retry button (ButtonId::UseSkin) so the player can retry.
    assert_eq!(
        click_button(&mut l, size, ButtonId::SkinSlot(5)),
        Some(Action::PickSkin)
    );
    skins.lock().unwrap().picked = Some(Ok(PickedSkin {
        png: b"slot-six.png".to_vec(),
        face: [7; 8 * 8 * 4],
        skin: vec![9; 64 * 64 * 4].into(),
    }));
    l.poll();
    assert_eq!(skins.lock().unwrap().uploads.len(), 2);
    click_button(&mut l, size, ButtonId::UseSkin);
    assert_eq!(skins.lock().unwrap().uploads.len(), 3);
    skins.lock().unwrap().status = SkinUpload::Failed("Rate limited.".into());
    l.poll();
    assert_eq!(
        l.backend.skin_slots(&steve)[5].as_ref().unwrap().png,
        b"slot-six.png"
    );
    assert!(
        ids(&l).contains(&ButtonId::UseSkin),
        "Retry button stays on after failed upload"
    );

    // Tapping the retry button (UseSkin) retries saving/uploading the picked skin.
    click_button(&mut l, size, ButtonId::UseSkin);
    assert_eq!(skins.lock().unwrap().uploads.len(), 4);
    assert!(l.skin_uploading);
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    assert!(!ids(&l).contains(&ButtonId::UseSkin));
    assert!(l.backend.skin_slots(&steve)[5].as_ref().unwrap().worn);

    assert!(l.escape());
    // A filled slot previews in place. Edit skin → Use skin commits it.
    let uploads_before = skins.lock().unwrap().uploads.len();
    click_button(&mut l, size, ButtonId::SkinSlot(1));
    assert_eq!(l.skin_slot, 1);
    assert!(l.skin_slim);
    assert_eq!(skins.lock().unwrap().uploads.len(), uploads_before);
    assert!(l.backend.skin_slots(&steve)[5].as_ref().unwrap().worn);
    click_button(&mut l, size, ButtonId::EditSkin);
    click_button(&mut l, size, ButtonId::UseSkin);
    assert_eq!(skins.lock().unwrap().uploads.len(), uploads_before + 1);
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    assert!(l.backend.skin_slots(&steve)[1].as_ref().unwrap().worn);
}

#[test]
fn android_portrait_skin_tile_equips_locally_but_edit_stays_a_draft() {
    let owner = Account::Offline { name: "WardrobeQA".into() };
    let mut backend = StubBackend {
        accounts: vec![owner.clone()],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    backend.save_skin_slot(1, vec![1], true);
    backend.save_skin_slot(0, vec![0], false);
    let skins = backend.skins.clone();
    skins.lock().unwrap().status = SkinUpload::Done;
    let mut launcher = MobileLauncher::new(Box::new(backend));
    launcher.test_android_add_sheet = true;
    let size = [390, 844];
    click_button(&mut launcher, size, ButtonId::OpenSkins);
    assert_eq!(launcher.skin_slot, 0);
    click_button(&mut launcher, size, ButtonId::SkinSlot(1));
    assert!(launcher.backend.skin_slots(&owner)[1].as_ref().unwrap().worn);
    assert_eq!(skins.lock().unwrap().uploads.len(), 3);
    skins.lock().unwrap().status = SkinUpload::Done;
    launcher.poll();
    assert_eq!((launcher.skin_slot, launcher.skin_slim), (1, true));
    launcher.motion.on.set(false); // The sheet takes no taps while it slides in.
    click_button(&mut launcher, size, ButtonId::EditSkin);
    // The sheet has arrows instead of tiles, and what they show is only a draft.
    assert!(!shown(&launcher, size).iter().any(|id| matches!(id, ButtonId::SkinSlot(_))));
    click_button(&mut launcher, size, ButtonId::CycleSkin(false));
    assert_eq!(launcher.skin_slot, 0);
    assert!(launcher.backend.skin_slots(&owner)[1].as_ref().unwrap().worn);
    assert_eq!(skins.lock().unwrap().uploads.len(), 3);
    assert!(launcher.escape());
    assert_eq!((launcher.skin_slot, launcher.skin_slim), (1, true));
}

#[test]
fn phone_wardrobe_and_nested_capes_cancel_restore_their_own_preview() {
    let owner = Account::Microsoft {
        name: "Preview".into(),
    };
    let mut backend = StubBackend {
        accounts: vec![owner.clone()],
        active: Some(0),
        setup: Setup::Ready,
        capes: (0..18)
            .map(|i| Cape {
                id: format!("cape-{i}"),
                name: format!("Cape {i}"),
                url: None,
                active: i == 1,
            })
            .collect(),
        ..StubBackend::default()
    };
    backend.save_skin_slot(4, vec![4], true);
    backend.save_skin_slot(0, vec![0], false);
    let skins = backend.skins.clone();
    skins.lock().unwrap().status = SkinUpload::Done;
    let mut l = MobileLauncher::new(Box::new(backend));
    let initial_slots = l.backend.skin_slots(&owner);
    let initial_capes = l.backend.capes();
    for size in [
        [384, 856],
        [856, 384],
        [390, 844],
        [844, 390],
        [320, 740],
        [568, 320],
    ] {
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        click_button(&mut l, size, ButtonId::OpenSkins);
        assert_hits_fit_without_overlap(&l, size, "phone skins");
        click_button(&mut l, size, ButtonId::SkinSlot(0));
        let (x, y, w, h) = l.skin_drag_bounds.get().unwrap();
        l.drag_from((x + w * 0.5, y + h * 0.5));
        l.scroll(12.0, 1.0);
        let angle = (l.skin_yaw, l.skin_pitch);
        click_button(&mut l, size, ButtonId::CycleSkin(true));
        assert_eq!(l.skin_slot, 4);
        assert_eq!((l.skin_yaw, l.skin_pitch), angle);
        click_button(&mut l, size, ButtonId::EditSkin);
        assert_eq!(l.route, Route::Skins);
        assert_hits_fit_without_overlap(&l, size, "phone wardrobe");
        assert!(!shown(&l, size).contains(&ButtonId::GoHome));
        click_button(&mut l, size, ButtonId::CycleSkin(false));
        click_button(&mut l, size, ButtonId::SkinArms(true));
        click_button(&mut l, size, ButtonId::ResetSkinView);
        assert_eq!((l.skin_yaw, l.skin_pitch), (-0.44, 0.15));
        click_button(&mut l, size, ButtonId::OpenCapes);
        assert_hits_fit_without_overlap(&l, size, "phone capes");
        click_button(&mut l, size, ButtonId::UseCape(Some(0)));
        assert!(l.skin_yaw.cos() < 0.0);
        click_button(&mut l, size, ButtonId::TurnPhoneCape);
        assert!(l.skin_yaw.cos() > 0.0);
        if shown(&l, size).contains(&ButtonId::CapePage(true)) {
            click_button(&mut l, size, ButtonId::CapePage(true));
            assert_hits_fit_without_overlap(&l, size, "more phone capes");
            click_button(&mut l, size, ButtonId::CapePage(false));
        }
        assert!(l.escape() && !l.cape_modal_open && l.wardrobe_open);
        assert_eq!((l.skin_yaw, l.skin_pitch), (-0.44, 0.15));
        assert_eq!(l.skin_slot, 0);
        assert!(l.skin_slim);
        assert_eq!(l.backend.capes(), initial_capes);
        click_button(&mut l, size, ButtonId::OpenCapes);
        assert!(!shown(&l, size).contains(&ButtonId::ApplyPhoneCape));
        click_button(&mut l, size, ButtonId::CloseCapes);
        assert!(l.escape() && !l.wardrobe_open);
        assert_eq!((l.skin_slot, l.skin_slim), (4, true));
        assert_eq!((l.skin_yaw, l.skin_pitch), angle);
        assert_eq!(l.backend.skin_slots(&owner), initial_slots);
        assert_eq!(skins.lock().unwrap().uploads.len(), 2);
        click_button(&mut l, size, ButtonId::EditSkin);
        with_ui(size, (1.0, 1.0), |ui| {
            assert_eq!(l.click(ui), None);
        });
        assert!(!l.wardrobe_open && l.route == Route::Skins);
    }
}

#[test]
fn phone_skins_leave_space_between_touch_targets_without_collapsing_the_model() {
    let owner = Account::Microsoft { name: "Fixture".into() };
    for size in [[384, 856], [390, 844], [844, 390], [856, 384]] {
        let mut backend = StubBackend {
            accounts: vec![owner.clone()],
            active: Some(0),
            setup: Setup::Ready,
            capes: vec![Cape {
                id: "fixture-cape".into(),
                name: "Fixture cape".into(),
                url: None,
                active: false,
            }],
            ..StubBackend::default()
        };
        backend.save_skin_slot(3, vec![3], true);
        backend.save_skin_slot(0, vec![0], false);
        let mut l = MobileLauncher::new(Box::new(backend));
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        click_button(&mut l, size, ButtonId::OpenSkins);
        for sheet in [false, true] {
            if sheet {
                click_button(&mut l, size, ButtonId::EditSkin);
                assert!(l.wardrobe_open);
            }
            assert_hits_fit_without_overlap(&l, size, "skin spacing");
            with_ui(size, (0.0, 0.0), |ui| {
                let hits = l.layout(&mut Canvas::Hit(ui));
                let find = |id| hits.iter().find(|hit| hit.id == id).unwrap();
                let start = find(ButtonId::SkinArms(false));
                let end = find(ButtonId::SkinArms(true));
                assert!(start.w >= 44.0 && start.h >= 48.0 && end.w >= 44.0 && end.h >= 48.0);
                assert!(end.x - (start.x + start.w) >= 7.9);
                let left = find(ButtonId::CycleSkin(false));
                let right = find(ButtonId::CycleSkin(true));
                let (mx, my, mw, mh) = l.skin_drag_bounds.get().unwrap();
                assert!(mx - (left.x + left.w) >= 3.9);
                assert!(right.x - (mx + mw) >= 3.9);
                assert!(mw >= 60.0 && mh >= 140.0, "{size:?}: model {mw}×{mh}");
                assert!(
                    my + mh <= if sheet { ui.h - l.safe.bottom } else {
                        find(ButtonId::OpenSkins).y
                    },
                    "model stays clear of safe edge or dock"
                );
                let gallery = find(ButtonId::OpenCapes);
                assert!(gallery.w >= 44.0 && gallery.h >= 48.0);
                if sheet {
                    let upload = find(ButtonId::PickSkin);
                    let done = hits.iter().filter(|hit| hit.id == ButtonId::CloseWardrobe)
                        .max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
                    assert!(upload.h >= 48.0 && done.h >= 48.0);
                    assert!(done.x - (upload.x + upload.w) >= 13.9);
                } else {
                    let top = find(ButtonId::SkinSlot(0));
                    let neighbor = find(ButtonId::SkinSlot(1));
                    assert!(neighbor.x - (top.x + top.w) >= 7.9);
                    for i in 0..SKIN_SLOTS {
                        let slot = find(ButtonId::SkinSlot(i));
                        assert!(slot.w >= 44.0 && slot.h >= 44.0);
                    }
                }
            });
        }
    }
}


#[test]
fn phone_model_keys_need_focused_visible_stage_and_leave_the_slot_alone() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Model".into() }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [390, 844];
    click_button(&mut l, size, ButtonId::OpenSkins);
    let stage = |l: &MobileLauncher| {
        shown(l, size);
        let (x, y, w, h) = l.panel_model.get().unwrap();
        (x + w * 0.5, y + h * 0.5)
    };
    let at = stage(&l);
    assert!(!l.rotate_focused_preview(true));
    with_ui(size, at, |ui| { l.click(ui); });
    let angle = l.skin_yaw;
    assert!(l.rotate_focused_preview(true));
    assert_eq!(l.skin_yaw, angle + 0.25);
    assert_eq!(l.skin_slot, 0);
    click_button(&mut l, size, ButtonId::EditSkin);
    let at = stage(&l);
    assert!(!l.rotate_focused_preview(false));
    l.drag_from(at);
    assert!(l.rotate_focused_preview(false));
    assert!(l.escape());
    assert!(!l.rotate_focused_preview(true));
    click_button(&mut l, size, ButtonId::SearchLibrary);
    assert_eq!(l.route, Route::Mods);
    assert!(!l.rotate_focused_preview(false));
}

#[test]
fn phone_png_cancel_late_callback_and_wrong_account_never_write() {
    let skins = Arc::new(Mutex::new(SkinStub::default()));
    let owner = Account::Offline {
        name: "Local".into(),
    };
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![
            owner.clone(),
            Account::Ely {
                name: "Other".into(),
            },
        ],
        active: Some(0),
        setup: Setup::Ready,
        skins: skins.clone(),
        ..StubBackend::default()
    }));
    let size = [390, 844];
    let picked = || {
        Some(Ok(PickedSkin {
            png: b"offline.png".to_vec(),
            face: [5; 8 * 8 * 4],
            skin: vec![5; 64 * 64 * 4].into(),
        }))
    };
    click_button(&mut l, size, ButtonId::OpenSkins);
    assert_eq!(
        click_button(&mut l, size, ButtonId::SkinSlot(2)),
        Some(Action::PickSkin)
    );
    assert!(l.escape());
    skins.lock().unwrap().picked = picked();
    l.poll();
    assert!(l.skin_pick.is_none() && !l.wardrobe_open);
    click_button(&mut l, size, ButtonId::SkinSlot(2));
    skins.lock().unwrap().picked = picked();
    l.poll();
    assert!(l.skin_pick.is_some());
    click_button(&mut l, size, ButtonId::CloseWardrobe);
    click_button(&mut l, size, ButtonId::EditSkin);
    assert!(!shown(&l, size).contains(&ButtonId::UseSkin));
    assert!(!shown(&l, size).contains(&ButtonId::OpenCapes));
    click_button(&mut l, size, ButtonId::PickSkin);
    l.backend.switch_account(1).unwrap();
    skins.lock().unwrap().picked = picked();
    l.poll();
    l.handle_button(ButtonId::UseSkin);
    assert!(!l.wardrobe_open && l.skin_pick.is_none());
    assert!(skins.lock().unwrap().uploads.is_empty());
    l.backend.switch_account(0).unwrap();
    click_button(&mut l, size, ButtonId::SkinSlot(2));
    skins.lock().unwrap().picked = picked();
    l.poll();
    click_button(&mut l, size, ButtonId::UseSkin);
    l.handle_button(ButtonId::UseSkin);
    assert_eq!(skins.lock().unwrap().uploads.len(), 1);
    assert!(l.backend.skin_slots(&owner)[2].as_ref().unwrap().worn);
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    assert!(l.escape());
    assert_eq!(l.skin_slot, 2);
}

#[test]
fn log_lines_take_their_entrys_level() {
    let lines: Vec<String> = [
        "[08:53:52] [unnamed/INFO]: Horizon 0.1.0",
        "[08:53:52] [Narrator/ERROR]: Error while loading the narrator",
        "    at a stack frame",
        "[08:53:52] [unnamed/WARN]: Missing downlevel flags",
        "The underlying API does not support enough features",
        "[08:53:53] [Render thread/FATAL]: Out of memory",
    ]
    .map(str::to_owned)
    .to_vec();
    assert_eq!(log_levels(&lines), [0, 2, 2, 1, 1, 2]);
}

#[test]
fn home_shows_the_game_log_and_copies_the_level_chosen() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        log: [
            "[1] [main/INFO]: started",
            "[2] [main/ERROR]: broke",
            "    at here",
        ]
        .map(str::to_owned)
        .to_vec(),
        ..StubBackend::default()
    }));
    click_button(&mut l, [914, 411], ButtonId::OpenLog);
    for size in [[914, 411], [856, 384], [2400, 1080]] {
        assert_hits_fit_without_overlap(&l, size, "home-log");
    }
    let size = [914, 411];
    assert_eq!(
        click_button(&mut l, size, ButtonId::CopyLog),
        Some(Action::CopyText(
            "[1] [main/INFO]: started\n[2] [main/ERROR]: broke\n    at here".into()
        ))
    );
    assert!(l.log_copied);
    click_button(&mut l, size, ButtonId::LogLevel(2));
    assert!(!l.log_copied, "another tap: Copy again");
    assert_eq!(
        click_button(&mut l, size, ButtonId::CopyLog),
        Some(Action::CopyText(
            "[2] [main/ERROR]: broke\n    at here".into()
        ))
    );
}

#[test]
fn settings_keeps_game_arguments_and_links_about() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let ids = |l: &MobileLauncher, size: [u32; 2]| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .iter()
                .map(|h| h.id)
                .collect::<Vec<_>>()
        })
    };
    click_button(&mut l, [914, 411], ButtonId::OpenSettings);
    // Below everything: the arguments, then About, at every phone size.
    for size in [[914, 411], [856, 384], [2400, 1080]] {
        assert_hits_fit_without_overlap(&l, size, "settings");
        for id in [
            ButtonId::ToggleLauncherFont,
            ButtonId::ToggleAnimations,
            ButtonId::FocusGameArgs,
            ButtonId::OpenSourceCode,
            ButtonId::OpenLicenses,
        ] {
            assert!(reveal_setting(&mut l, size, id), "{size:?}: {id:?}");
        }
    }
    let size = [914, 411];
    assert!(reveal_setting(&mut l, size, ButtonId::FocusGameArgs));
    click_button(&mut l, size, ButtonId::FocusGameArgs);
    assert!(l.wants_text());
    // With the keyboard up, only the field and its page need room.
    let keyboard = ids(&l, [914, 213]);
    assert!(keyboard.contains(&ButtonId::FocusGameArgs));
    assert!(!keyboard.contains(&ButtonId::OpenMods));
    assert!(!keyboard.contains(&ButtonId::OpenAccountSwitcher));
    l.typed(r#"--render-distance 8 --world "New World""#);
    l.typed("\n");
    assert!(!l.wants_text());
    assert_eq!(
        l.backend().game_args(),
        r#"--render-distance 8 --world "New World""#
    );
    // An open quote is refused, with the reason, and the kept arguments stay.
    assert!(reveal_setting(&mut l, size, ButtonId::FocusGameArgs));
    click_button(&mut l, size, ButtonId::FocusGameArgs);
    l.typed(r#" "x"#);
    click_button(&mut l, size, ButtonId::GoHome);
    assert!(l.game_args_error.is_some());
    assert_eq!(
        l.backend().game_args(),
        r#"--render-distance 8 --world "New World""#
    );
    // Play refused on them (the host checks them as the game will): Settings says why.
    click_button(&mut l, size, ButtonId::GoHome);
    l.game_args_refused("missing value after --bogus");
    assert_eq!(l.route, Route::Settings);
    assert_eq!(
        l.game_args_error.as_deref(),
        Some("missing value after --bogus")
    );
    assert!(reveal_setting(&mut l, size, ButtonId::OpenSourceCode));
    assert_eq!(
        click_button(&mut l, size, ButtonId::OpenSourceCode),
        Some(Action::OpenUrl(SOURCE_CODE.into()))
    );
    assert_eq!(
        click_button(&mut l, size, ButtonId::OpenLicenses),
        Some(Action::OpenUrl(LICENSES.into()))
    );
}

#[test]
fn a_question_pops_up_over_the_page_and_alone_takes_taps() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [914, 411];
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::OpenNewProfile);
    click_button(&mut l, size, ButtonId::SaveRenameProfile);
    click_button(&mut l, size, ButtonId::DeleteTabProfile);
    let shown = with_ui(size, (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui))
            .iter()
            .map(|h| h.id)
            .collect::<Vec<_>>()
    });
    assert_eq!(
        shown,
        [
            ButtonId::CancelRemoveProfile,
            ButtonId::ConfirmRemoveProfile
        ]
    );
    for size in [[914, 411], [856, 384], [2400, 1080]] {
        assert_hits_fit_without_overlap(&l, size, "delete-popup");
    }
    click_button(&mut l, size, ButtonId::CancelRemoveProfile);
    assert_eq!(l.backend().profiles().len(), 2, "kept");
}

/// Delete, a failed install and the other questions share one box: 48 dp answers under each other
/// in the middle, 24 dp from its sides and bottom; side by side where the window is too short.
#[test]
fn every_question_has_the_same_shape() {
    for (size, stacked) in [([384, 856], true), ([856, 384], true), ([568, 220], false)] {
        let mut l = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline { name: "Steve".into() }],
            active: Some(0),
            setup: Setup::Failed {
                stage: Stage::Download,
                error: "No internet connection. Connect and try again.".into(),
            },
            ..StubBackend::default()
        }));
        l.motion.on.set(false);
        for question in 0..3 {
            l.confirm_remove_profile = (question == 0).then(|| ("work".into(), "Work".into()));
            l.confirm_free_space = question == 1;
            l.install_modal_open = question == 2;
            let hits = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
            let [no, yes] = hits[..] else { panic!("{size:?} {question}: {} taps", hits.len()) };
            assert_eq!((no.h, yes.h), (48.0, 48.0), "{size:?} {question}");
            if stacked {
                assert_eq!((no.x, no.w, no.y - yes.y), (yes.x, yes.w, 56.0), "{size:?} {question}");
                assert!((no.x + no.w * 0.5 - size[0] as f32 * 0.5).abs() <= 1.0, "{size:?} {question}");
                assert!(no.w <= super::widgets::QUESTION_W - 48.0, "{size:?} {question}");
            } else {
                assert!(no.y == yes.y && no.x + no.w < yes.x, "{size:?} {question}");
            }
        }
    }
}

/// The ids laid out at `size`.
fn shown(l: &MobileLauncher, size: [u32; 2]) -> Vec<ButtonId> {
    with_ui(size, (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui))
            .iter()
            .map(|h| h.id)
            .collect()
    })
}

#[test]
fn settings_fits_on_a_short_page_and_a_drag_scrolls_the_game_log_back() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        log: (0..60)
            .map(|i| format!("[{i}] [main/INFO]: line {i}"))
            .collect(),
        ..StubBackend::default()
    }));
    // On a short page under the top bar, a drag reaches Settings' last rows.
    let size = [914, 300];
    click_button(&mut l, size, ButtonId::OpenSettings);
    let top = shown(&l, size);
    assert!(top.contains(&ButtonId::ToggleLanguagePicker), "{top:?}");
    // The rows under it come into reach on the way down.
    let mut font = false;
    for _ in 0..40 {
        font |= shown(&l, size).contains(&ButtonId::ToggleLauncherFont);
        l.scroll(0.0, -20.0);
    }
    assert!(font, "the pixel font switch is reachable by scrolling");
    l.scroll(0.0, 10_000.0);
    l.scroll(0.0, -10_000.0);
    let bottom = shown(&l, size);
    assert!(bottom.contains(&ButtonId::ExportDiagnostics), "{bottom:?}");
    assert_hits_fit_without_overlap(&l, size, "settings-fits");

    // Home starts at the log's end; a drag down goes back, as far as its first line.
    let size = [914, 411];
    click_button(&mut l, size, ButtonId::GoHome);
    assert_eq!(l.log_scroll, 0.0, "another page starts unscrolled");
    click_button(&mut l, size, ButtonId::OpenLog);
    shown(&l, size);
    let back = l.log_scroll_max.get();
    assert!(back > 0.0, "{back}");
    l.scroll(0.0, 32.0);
    assert_eq!(l.log_scroll, 32.0);
    l.scroll(0.0, 10_000.0);
    assert_eq!(l.log_scroll, back);
}

#[test]
fn mods_tabs_scroll_sideways_on_one_row_and_a_new_profiles_name_shows() {
    let mut profiles = StubBackend::default().profiles;
    for i in 1..=9 {
        profiles.push(Profile {
            game: crate::launcher_backend::engines::MAIN.into(),
            id: format!("pack-{i}"),
            name: format!("A Longer Modpack Name {i}"),
            description: String::new(),
            mods: 1,
            size: 1_000_000,
            worlds: 0,
            state: ProfileState::Installed,
        });
    }
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        ..StubBackend::default()
    }));
    let size = [914, 411];
    // The tabs shown, by index, and the rows they sit on.
    let tabs = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let mut rows: Vec<f32> = Vec::new();
            let mut shown = Vec::new();
            for h in &hits {
                if let ButtonId::ModManagerPickProfile(i) = h.id {
                    shown.push(i);
                    if !rows.contains(&h.y) {
                        rows.push(h.y);
                    }
                }
            }
            (shown, rows.len())
        })
    };
    // The Profiles list scrolls by the finger: the last profile comes into reach, then the first.
    click_button(&mut l, size, ButtonId::OpenMods);
    let listed = |l: &MobileLauncher| -> Vec<usize> {
        shown(l, size)
            .into_iter()
            .filter_map(|id| match id {
                ButtonId::SelectProfile(i) => Some(i),
                _ => None,
            })
            .collect()
    };
    assert!(listed(&l).contains(&0) && !listed(&l).contains(&9));
    l.scroll(0.0, -10_000.0);
    assert!(listed(&l).contains(&9) && !listed(&l).contains(&0));
    assert_hits_fit_without_overlap(&l, size, "profiles-list-scrolled");
    l.scroll(0.0, 10_000.0);
    assert!(listed(&l).contains(&0));
    // The content view keeps its tabs on one row that a sideways drag scrolls.
    open_content_view(&mut l, size);
    let (first, rows) = tabs(&l);
    assert_eq!(rows, 1);
    assert!(first.contains(&0) && !first.contains(&9), "{first:?}");
    assert_hits_fit_without_overlap(&l, size, "mods-many-tabs");
    // A drag left brings the last tabs in; one right, the first again.
    l.scroll(-10_000.0, 0.0);
    let (last, rows) = tabs(&l);
    assert_eq!(rows, 1);
    assert!(last.contains(&9) && !last.contains(&0), "{last:?}");
    assert_hits_fit_without_overlap(&l, size, "mods-tabs-scrolled");
    l.scroll(10_000.0, 0.0);
    assert!(tabs(&l).0.contains(&0));
    // A new profile, last in the row, is scrolled to with its name field and Done.
    click_button(&mut l, size, ButtonId::OpenNewProfile);
    assert!(l.wants_text());
    let ids = shown(&l, size);
    assert!(
        ids.contains(&ButtonId::FocusRenameInput) && ids.contains(&ButtonId::SaveRenameProfile)
    );
    assert_hits_fit_without_overlap(&l, size, "mods-tabs-renaming");
}

#[test]
fn profile_content_selector_stays_aligned_when_switching_profiles() {
    let mut backend = StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    backend.profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "modded".into(),
        name: "Profile 1".into(),
        description: String::new(),
        mods: 0,
        size: 0,
        worlds: 0,
        state: ProfileState::Installed,
    });
    let mut l = MobileLauncher::new(Box::new(backend));
    let size = [914, 411];
    // The list names both profiles; the content view keeps its selector aligned for each.
    click_button(&mut l, size, ButtonId::OpenMods);
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::SelectProfile(0)) && ids.contains(&ButtonId::SelectProfile(1)));
    open_content_view(&mut l, size);
    assert_eq!(l.profile_content, ProfileContent::Packs);
    let selector = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let hit = |id| hits.iter().find(|h| h.id == id).unwrap();
            let mods = hit(ButtonId::SelectProfileContent(ProfileContent::Mods));
            let packs = hit(ButtonId::SelectProfileContent(ProfileContent::Packs));
            let shaders = hit(ButtonId::SelectProfileContent(ProfileContent::Shaders));
            let profile = hit(ButtonId::ModManagerPickProfile(0));
            let new = hit(ButtonId::OpenNewProfile);
            let imported = hit(ButtonId::SelectProfileContent(ProfileContent::Imported));
            // Four tabs no longer fit beside New profile here: they sit on their own row under it.
            assert!(profile.x + profile.w < new.x && profile.x + profile.w < packs.x);
            assert!(packs.y >= new.y + new.h && imported.x + imported.w <= new.x + new.w + 0.5);
            assert!(packs.x < shaders.x && shaders.x < mods.x && mods.x < imported.x);
            assert_eq!(new.y, profile.y);
            assert_eq!((mods.y, imported.y, shaders.y), (packs.y, packs.y, packs.y));
            (mods.x, mods.y)
        })
    };
    let vanilla = selector(&l);
    assert!(shown(&l, size).contains(&ButtonId::FocusModSearch));
    click_button(
        &mut l,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Packs),
    );
    assert_eq!(l.profile_content, ProfileContent::Packs);
    assert_eq!(selector(&l), vanilla);
    let controls = shown(&l, size);
    assert!(controls.contains(&ButtonId::ImportFile(ImportKind::ResourcePack)));
    assert!(controls.contains(&ButtonId::FocusModSearch));
    assert!(controls.contains(&ButtonId::SubmitModSearch));
    assert_hits_fit_without_overlap(&l, size, "resource-pack-controls");
    click_button(
        &mut l,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Shaders),
    );
    let controls = shown(&l, size);
    assert!(controls.contains(&ButtonId::ImportFile(ImportKind::ShaderPack)));
    assert!(controls.contains(&ButtonId::FocusModSearch));
    assert!(controls.contains(&ButtonId::SubmitModSearch));
    assert_hits_fit_without_overlap(&l, size, "shader-controls");
    click_button(
        &mut l,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Mods),
    );
    click_button(&mut l, size, ButtonId::ModManagerPickProfile(1));
    assert_eq!(selector(&l), vanilla);
    assert!(shown(&l, size).contains(&ButtonId::FocusModSearch));
    assert_hits_fit_without_overlap(&l, size, "profiles-content-selector");
}

#[test]
fn a_local_mod_has_its_switch_and_no_remove() {
    let info = |id: &str| ModInfo {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        version: "1.0.0".into(),
        size: 1_000,
    };
    let mut profiles = StubBackend::default().profiles;
    profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "Pack".into(),
        description: String::new(),
        mods: 2,
        size: 1_000_000,
        worlds: 0,
        state: ProfileState::Installed,
    });
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        selected_profile: "pack".into(),
        mods: vec![
            ProfileMod {
                info: info("from-registry"),
                enabled: true,
                local: false,
                builtin: false,
            },
            ProfileMod {
                info: info("logical_zoom"),
                enabled: false,
                local: true,
                builtin: false,
            },
        ],
        ..StubBackend::default()
    }));
    let size = [856, 384];
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::RemoveProfileMod(0)));
    assert!(
        ids.contains(&ButtonId::ToggleProfileMod(0))
            && ids.contains(&ButtonId::ToggleProfileMod(1))
    );
    assert!(!ids.contains(&ButtonId::RemoveProfileMod(1)));
    assert_hits_fit_without_overlap(&l, size, "mods-local");
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        for id in [ButtonId::RemoveProfileMod(0), ButtonId::ToggleProfileMod(0)] {
            let hit = hits.iter().find(|hit| hit.id == id).unwrap();
            assert!(hit.w >= 44.0 && hit.h >= 44.0, "{id:?} touch target");
        }
    });
    click_button(&mut l, size, ButtonId::ToggleProfileMod(1));
    assert!(l.backend().mods("pack")[1].enabled);
}

#[test]
fn a_builtin_mod_shows_on_modded_profiles_while_vanilla_stays_clean() {
    let info = |id: &str| ModInfo {
        id: id.into(),
        name: "Smooth Zoom".into(),
        description: "Hold C to zoom.".into(),
        version: "0.1.0".into(),
        size: 1_000,
    };
    let mut profiles = StubBackend::default().profiles;
    profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "Pack".into(),
        description: String::new(),
        mods: 1,
        size: 1_000_000,
        worlds: 0,
        state: ProfileState::Installed,
    });
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        selected_profile: VANILLA.into(),
        mods: vec![
            ProfileMod {
                info: info("logical_zoom"),
                enabled: true,
                local: false,
                builtin: true,
            },
            ProfileMod {
                info: info("from-registry"),
                enabled: true,
                local: false,
                builtin: false,
            },
        ],
        ..StubBackend::default()
    }));
    let size = [856, 384];
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    // Vanilla shows the clean no-mods page (built-in Smooth Zoom stays active without a Vanilla toggle card).
    let ids = shown(&l, size);
    assert!(!ids.contains(&ButtonId::ToggleProfileMod(0)));
    assert!(!ids.contains(&ButtonId::RemoveProfileMod(0)));
    assert!(ids.contains(&ButtonId::FocusModSearch));
    assert!(
        !ids.iter()
            .any(|id| matches!(id, ButtonId::AddRegistryMod(_)))
    );
    assert!(ids.contains(&ButtonId::OpenNewProfile));
    assert_hits_fit_without_overlap(&l, size, "mods-vanilla-clean");

    assert!(l.profile_mod_art(&l.backend().mods("pack")[0]).art().is_some(), "Smooth Zoom has its own picture");
    // Switching to a modded profile shows both the built-in mod (no Remove) and the registry mod (Remove).
    click_button(&mut l, size, ButtonId::ModManagerPickProfile(1));
    let ids = shown(&l, size);
    assert!(
        ids.contains(&ButtonId::ToggleProfileMod(0))
            && ids.contains(&ButtonId::ToggleProfileMod(1))
    );
    assert!(!ids.contains(&ButtonId::RemoveProfileMod(0)));
    assert!(ids.contains(&ButtonId::RemoveProfileMod(1)));
    assert_hits_fit_without_overlap(&l, size, "mods-pack-builtin");

    // Compiling mods replaces the dock's Play CTA cleanly without overlapping any control.
    l.set_compiling_mods(true);
    l.note("Compiling mods…");
    assert_hits_fit_without_overlap(&l, size, "mods-compiling-dock");
    click_button(&mut l, size, ButtonId::GoHome);
    assert_hits_fit_without_overlap(&l, size, "home-compiling-dock");
}

#[test]
fn mods_lists_turn_pages_by_swipe_and_show_dots_instead_of_buttons() {
    let info = |i: usize| ModInfo {
        id: format!("mod-{i}"),
        name: format!("Mod {i}"),
        description: String::new(),
        version: "1.0.0".into(),
        size: 1_000,
    };
    let mut profiles = StubBackend::default().profiles;
    profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "Pack".into(),
        description: String::new(),
        mods: 7,
        size: 1_000_000,
        worlds: 0,
        state: ProfileState::Installed,
    });
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        selected_profile: "pack".into(),
        // The profile's mods aren't the registry's, so every result has its Add.
        mods: (10..17)
            .map(|i| ProfileMod {
                info: info(i),
                enabled: true,
                local: false,
                builtin: false,
            })
            .collect(),
        search: ModSearch::Done((0..7).map(info).collect()),
        ..StubBackend::default()
    }));
    // The A14's screen in dp.
    let size = [856, 384];
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    let results = |l: &MobileLauncher| -> Vec<usize> {
        shown(l, size)
            .into_iter()
            .filter_map(|id| match id {
                ButtonId::AddRegistryMod(i) => Some(i),
                _ => None,
            })
            .collect()
    };
    // Two results a page beside the landscape dock, the dots under them; the profile's list pages too.
    assert_eq!(results(&l), [0, 1]);
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::RegistryModsNext) && ids.contains(&ButtonId::ProfileModsNext));
    assert_hits_fit_without_overlap(&l, size, "mods-pages");
    let row = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let h = hits
            .iter()
            .find(|h| h.id == ButtonId::AddRegistryMod(0))
            .unwrap();
        (h.x - 40.0, h.y + h.h * 0.5)
    });
    // A mostly vertical drag cannot accidentally turn the horizontal page.
    l.drag_from(row);
    l.scroll(-10.0, -100.0);
    l.scroll(-100.0, 0.0);
    assert_eq!(results(&l), [0, 1]);
    // A swipe left on the registry list: the next page once it has moved far enough, and one
    // page a swipe however far it goes.
    l.drag_from(row);
    l.scroll(-25.0, 0.0);
    assert_eq!(results(&l), [0, 1]);
    l.scroll(-25.0, 0.0);
    assert_eq!(results(&l), [2, 3]);
    l.scroll(-400.0, 0.0);
    assert_eq!(results(&l), [2, 3]);
    // A swipe right shows the page before; the profile's own list stayed on its first.
    l.drag_from(row);
    l.scroll(60.0, 0.0);
    assert_eq!(results(&l), [0, 1]);
    assert!(shown(&l, size).contains(&ButtonId::ToggleProfileMod(0)));
    // A drag on the tabs leaves the pages be.
    l.drag_from((row.0, 20.0));
    l.scroll(-400.0, 0.0);
    assert_eq!(results(&l), [0, 1]);
    // A tap on the dots shows the next page, and the first after the last.
    for page in [&[2, 3][..], &[4, 5], &[6], &[0, 1]] {
        click_button(&mut l, size, ButtonId::RegistryModsNext);
        assert_eq!(results(&l), page);
    }
    assert_eq!(super::mods::pages(3, 0.0, 160.0, 48.0), (3, 1, 152.0));
    assert_eq!(super::mods::pages(4, 0.0, 160.0, 48.0), (3, 2, 144.0));
    // No room for the dots: the rows that fit, and the swipe still turns the page.
    assert_eq!(super::mods::pages(4, 0.0, 60.0, 48.0), (1, 4, 52.0));

    // Five dots at most: the page shown keeps the middle, and an end dot is half size while
    // more pages lie past it.
    let row = |shown: f32, pages: usize| -> Vec<(usize, f32, f32)> {
        super::mods::dot_row(shown, pages)
            .into_iter()
            .map(|(i, _, size, lit)| (i, size, lit))
            .collect()
    };
    assert_eq!(
        row(0.0, 16),
        [
            (0, 1.0, 1.0),
            (1, 1.0, 0.0),
            (2, 1.0, 0.0),
            (3, 1.0, 0.0),
            (4, 0.5, 0.0)
        ]
    );
    let middle = row(8.0, 16);
    assert_eq!(
        middle.iter().map(|d| d.0).collect::<Vec<_>>(),
        [6, 7, 8, 9, 10]
    );
    assert!(middle[0].1 == 0.5 && middle[4].1 == 0.5 && middle[2] == (8, 1.0, 1.0));
    let last = row(15.0, 16);
    assert!(last[0] == (11, 0.5, 0.0) && last[4] == (15, 1.0, 1.0));
    assert_eq!(row(1.0, 3), [(0, 1.0, 0.0), (1, 1.0, 1.0), (2, 1.0, 0.0)]);
    // Halfway through a pan: the dot leaving shrinks, the one coming grows, both pages half lit.
    let panning = row(7.5, 16);
    assert_eq!(panning.len(), 6);
    assert!(panning[0].0 == 5 && panning[0].1 < 0.5 && panning[5].0 == 10);
    assert!(panning[2].2 == 0.5 && panning[3].2 == 0.5);
}

#[test]
fn account_switcher_pages_by_swipe_and_shows_dots_instead_of_buttons() {
    let accounts: Vec<Account> = (0..7)
        .map(|i| Account::Offline {
            name: format!("Player{i}"),
        })
        .collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts,
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    // The A14's screen in dp.
    let size = [856, 384];
    click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
    let visible = |l: &MobileLauncher| -> Vec<usize> {
        shown(l, size)
            .into_iter()
            .filter_map(|id| match id {
                ButtonId::RemoveAccount(i) => Some(i),
                _ => None,
            })
            .collect()
    };
    // Two accounts a page beside the landscape dock on A14, with page dots under them and no overlaps at any size.
    assert_eq!(visible(&l), [0, 1]);
    assert!(shown(&l, size).contains(&ButtonId::AccountsNext));
    for s in [
        [856, 384],
        [914, 411],
        [800, 360],
        [1040, 700],
        [2400, 1080],
    ] {
        assert_hits_fit_without_overlap(&l, s, "accounts-pages");
    }
    let row = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let h = hits
            .iter()
            .find(|h| h.id == ButtonId::RemoveAccount(0))
            .unwrap();
        (h.x - 40.0, h.y + h.h * 0.5)
    });
    // A swipe left turns one page once past SWIPE; further motion on the same swipe stays put.
    l.drag_from(row);
    l.scroll(-25.0, 0.0);
    assert_eq!(visible(&l), [0, 1]);
    l.scroll(-25.0, 0.0);
    assert_eq!(visible(&l), [2, 3]);
    l.scroll(-400.0, 0.0);
    assert_eq!(visible(&l), [2, 3]);
    // A swipe right returns to the previous page; a drag in the header does not turn pages.
    l.drag_from(row);
    l.scroll(60.0, 0.0);
    assert_eq!(visible(&l), [0, 1]);
    l.drag_from((row.0, 20.0));
    l.scroll(-400.0, 0.0);
    assert_eq!(visible(&l), [0, 1]);
    // Tapping the dots advances through pages and wraps back to the first, panning the dots.
    click_button(&mut l, size, ButtonId::AccountsNext);
    assert_eq!(visible(&l), [2, 3]);
    assert!(l.animating());
    click_button(&mut l, size, ButtonId::AccountsNext);
    assert_eq!(visible(&l), [4, 5]);
    click_button(&mut l, size, ButtonId::AccountsNext);
    assert_eq!(visible(&l), [6]);
    click_button(&mut l, size, ButtonId::AccountsNext);
    assert_eq!(visible(&l), [0, 1]);
}

#[test]
fn confirming_an_incoming_file_while_busy_keeps_its_prompt() {
    let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
    l.set_pending_open(super::PendingOpenPrompt {
        recipe: None,
        kind: ImportKind::Mod,
        display_name: "demo.hmod".into(),
        detail: "Demo 1.0".into(),
        replaces: false,
    });
    l.file_busy = true;
    assert_eq!(l.handle_button(ButtonId::ConfirmPendingOpen), None);
    assert!(l.has_pending_open());
    l.file_busy = false;
    assert_eq!(
        l.handle_button(ButtonId::ConfirmPendingOpen),
        Some(Action::ConfirmPendingOpen)
    );
    assert!(!l.has_pending_open());
}

#[test]
fn a_release_build_without_a_game_owner_says_why_on_the_offline_and_ely_forms() {
    use crate::launcher_backend::NEEDS_OWNER;
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        allowed: false,
        ..StubBackend::default()
    }));
    // The A14's and the A32's screens: the reason shows whole, without an ellipsis.
    for size in [[856, 384], [914, 411]] {
        l.handle_button(ButtonId::OpenOfflineEntry);
        assert_eq!(l.offline_error.as_deref(), Some(NEEDS_OWNER));
        assert_hits_fit_without_overlap(&l, size, "offline-needs-owner");
        let room = with_ui(size, (0.0, 0.0), |ui| {
            ui.measure(
                crate::ui_theme::Face::Regular,
                crate::ui_theme::small(),
                NEEDS_OWNER,
            )
        });
        assert!(room < size[0] as f32 - 160.0, "{size:?}: {room}");
        l.handle_button(ButtonId::CancelOffline);
        l.handle_button(ButtonId::OpenElyEntry);
        assert_eq!(l.ely_error.as_deref(), Some(NEEDS_OWNER));
        assert_hits_fit_without_overlap(&l, size, "ely-needs-owner");
        l.handle_button(ButtonId::CancelEly);
    }
    // A development build (or a phone an owner signed in on): the forms open clean.
    let mut open = MobileLauncher::new(Box::new(StubBackend::default()));
    open.handle_button(ButtonId::OpenOfflineEntry);
    assert_eq!(open.offline_error, None);
}

#[test]
fn release_build_welcome_gates_offline_until_a_game_owner_signs_in() {
    use crate::launcher_backend::NEEDS_OWNER;
    let mut gated = MobileLauncher::new(Box::new(StubBackend {
        allowed: false,
        ..StubBackend::default()
    }));
    gated.set_safe_insets(SafeInsets::PHONE);
    for size in [[856, 384], [914, 411], [1040, 700]] {
        let ids = shown(&gated, size);
        assert!(
            ids.contains(&ButtonId::SignInMicrosoft),
            "{size:?}: {ids:?}"
        );
        assert!(
            !ids.contains(&ButtonId::OpenOfflineEntry) && !ids.contains(&ButtonId::OpenElyEntry),
            "{size:?}: offline and Ely.by must stay hidden before an owner signs in: {ids:?}"
        );
        assert_hits_fit_without_overlap(&gated, size, "welcome-owner-gate");
        // The one-line reason fits inside the welcome card at the regular caption size.
        with_ui(size, (0.0, 0.0), |ui| {
            let reason_w = ui.measure(
                crate::ui_theme::Face::Regular,
                crate::ui_theme::small(),
                NEEDS_OWNER,
            );
            let card_w =
                ((ui.w - SafeInsets::PHONE.left - SafeInsets::PHONE.right) - 24.0).min(640.0);
            assert!(
                reason_w <= card_w - 56.0,
                "{size:?}: {reason_w} > {}",
                card_w - 56.0
            );
        });
    }

    // Once a Microsoft owner has signed in (`allowed: true`), adding an offline or Ely.by account
    // is reachable again from the welcome card.
    let mut owned = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Microsoft {
            name: "Owner".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        allowed: true,
        ..StubBackend::default()
    }));
    let size = [856, 384];
    click_button(&mut owned, size, ButtonId::OpenAccountSwitcher);
    click_button(&mut owned, size, ButtonId::AddAccount);
    let ids = shown(&owned, size);
    assert!(ids.contains(&ButtonId::SignInMicrosoft));
    assert!(ids.contains(&ButtonId::OpenOfflineEntry));
    assert!(ids.contains(&ButtonId::CancelAddAccount));
    click_button(&mut owned, size, ButtonId::CancelAddAccount);
    assert_eq!(owned.route, Route::AccountSwitcher);
    click_button(&mut owned, size, ButtonId::AddAccount);
    assert!(shown(&owned, size).contains(&ButtonId::OpenElyEntry));
    click_button(&mut owned, size, ButtonId::OpenOfflineEntry);
    owned.typed("GuestPlayer");
    click_button(&mut owned, size, ButtonId::ConfirmOffline);
    assert_eq!(
        owned.backend().account(),
        Some(Account::Offline {
            name: "GuestPlayer".into()
        })
    );
}

#[test]
fn a_page_change_moves_until_it_settles_and_animations_off_changes_at_once() {
    let signed_in = || StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    let size = [856, 384];
    let draw = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Draw(ui));
        })
    };
    // Nothing moves at startup; another page fades in, and the host draws frames meanwhile.
    let l = MobileLauncher::new(Box::new(signed_in()));
    draw(&l);
    assert!(!l.animating());
    let mut l = l;
    click_button(&mut l, size, ButtonId::OpenMods);
    draw(&l);
    assert!(l.animating());
    // Settings has the switch, and it turns motion off.
    click_button(&mut l, size, ButtonId::OpenSettings);
    shown(&l, size);
    l.scroll(0.0, -80.0);
    assert!(shown(&l, size).contains(&ButtonId::ToggleAnimations));
    assert_hits_fit_without_overlap(&l, size, "settings-animations");
    click_button(&mut l, size, ButtonId::ToggleAnimations);
    assert!(!l.motion.on.get());
    // Off: a page change is at once.
    let mut still = MobileLauncher::new(Box::new(signed_in()));
    still.motion.on.set(false);
    click_button(&mut still, size, ButtonId::OpenMods);
    draw(&still);
    assert!(!still.animating());

    // `changed` gives what a value was before and when it changed.
    let cell = std::cell::Cell::new((1, 1, super::motion::long_ago()));
    let (before, _) = super::motion::changed(&cell, 1);
    assert_eq!(before, 1);
    let (before, since) = super::motion::changed(&cell, 2);
    assert_eq!((before, cell.get().0), (1, 2));
    assert!(since.elapsed().as_secs_f32() < 1.0);
}

#[test]
fn live_bar_blocks_other_controls_and_stop_request_drains_once() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Alex".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [1280, 720];
    l.set_desktop(true);
    click_button(&mut l, size, ButtonId::OpenSettings);
    l.set_game_running(Some(std::time::Instant::now()));
    assert_eq!(l.route, Route::Home);
    assert_eq!(shown(&l, size), vec![ButtonId::StopGame]);
    assert!(!l.requested_game_stop());
    click_button(&mut l, size, ButtonId::StopGame);
    assert!(l.requested_game_stop());
    assert!(!l.requested_game_stop());
    assert!(shown(&l, size).is_empty());
    l.set_game_running(None);
    assert_eq!(l.route, Route::Home);
    assert!(!l.requested_game_stop());
    assert!(shown(&l, size).contains(&ButtonId::OpenSettings));
}

#[test]
fn settings_from_the_accounts_page_goes_back_to_the_page_below() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Alex".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [856, 384];
    click_button(&mut l, size, ButtonId::OpenSkins);
    click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
    assert_eq!(l.route, Route::AccountSwitcher);
    click_button(&mut l, size, ButtonId::OpenSettings);
    assert_eq!(l.route, Route::Settings);
    assert!(!shown(&l, size).contains(&ButtonId::OpenAccountSwitcher));
    assert!(l.escape());
    assert_eq!(l.route, Route::Skins);
}

#[test]
fn motion_polish_closes_popups_rotates_chevrons_and_fades_added() {
    use std::f32::consts::FRAC_PI_2;
    use std::f32::consts::PI;

    let size = [856, 384];
    // 1. `shape_range` turns vertices clockwise around `(cx, cy)` without drifting at 0 or PI.
    with_ui(size, (0.0, 0.0), |ui| {
        let k = ui.density / ui.batch.scale;
        let start = ui.batch.vertices.len();
        ui.batch.fill_quad(
            ui.atlas,
            [
                [110.0 * k, 50.0 * k],
                [110.0 * k, 50.0 * k],
                [110.0 * k, 50.0 * k],
                [110.0 * k, 50.0 * k],
            ],
            0xffff_ffff,
        );
        let end = ui.batch.vertices.len();
        super::motion::shape_range(ui, start..end, 1.0, 0.0, 0.0, 1.0, 100.0, 50.0, FRAC_PI_2);
        let q = ui.batch.vertices[start].pos;
        assert!((q[0] - 100.0 * k).abs() < 1e-2, "{q:?}");
        assert!((q[1] - 60.0 * k).abs() < 1e-2, "{q:?}");
        super::motion::shape_range(ui, start..end, 1.0, 0.0, 0.0, 1.0, 100.0, 50.0, FRAC_PI_2);
        let flip = ui.batch.vertices[start].pos;
        assert!((flip[0] - 90.0 * k).abs() < 1e-2, "{flip:?}");
        assert!((flip[1] - 50.0 * k).abs() < 1e-2, "{flip:?}");
        super::motion::shape_range(ui, start..end, 1.0, 0.0, 0.0, 1.0, 100.0, 50.0, PI);
        let back = ui.batch.vertices[start].pos;
        assert!((back[0] - 110.0 * k).abs() < 1e-2, "{back:?}");
        assert!((back[1] - 50.0 * k).abs() < 1e-2, "{back:?}");
    });

    let signed_in = || {
        let mut b = StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            reclaim: 500_000_000,
            ..StubBackend::default()
        };
        b.profiles.push(Profile {
            game: crate::launcher_backend::engines::MAIN.into(),
            id: "pack".into(),
            name: "Pack".into(),
            description: String::new(),
            mods: 0,
            size: 0,
            worlds: 0,
            state: ProfileState::Installed,
        });
        b.selected_profile = "pack".into();
        b.mods.clear();
        b
    };
    let draw_at = |l: &MobileLauncher, size| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Draw(ui));
            ui.batch.vertices.len()
        })
    };

    let draw_verts = |l: &MobileLauncher| draw_at(l, size);
    let inline = [620, 360];
    let draw_inline = |l: &MobileLauncher| draw_at(l, inline);

    // 2. Profile pop-up closing draws the closing pop-up without taking taps, and stops when idle.
    let mut l = MobileLauncher::new(Box::new(signed_in()));
    let base_verts = draw_inline(&l);
    let base_hits = shown(&l, inline);
    assert!(!l.animating());
    click_button(&mut l, inline, ButtonId::ToggleProfilePicker);
    draw_inline(&l);
    assert!(l.animating());
    // Settle the open state, then close it.
    l.popup_motion.set((true, false, super::motion::long_ago()));
    l.motion.on.set(false);
    draw_inline(&l);
    l.motion.on.set(true);
    assert!(!l.animating(), "settled open pop-up should be idle");
    click_button(&mut l, inline, ButtonId::CloseProfilePopup);
    let closing_verts = draw_inline(&l);
    assert!(l.animating(), "closing profile pop-up runs its 0.13 s exit");
    assert!(
        closing_verts > base_verts,
        "closing profile pop-up still draws while exiting ({closing_verts} vs {base_verts})"
    );
    let ids_while_closing = shown(&l, inline);
    assert!(!ids_while_closing.contains(&ButtonId::CloseProfilePopup));
    assert_eq!(
        ids_while_closing, base_hits,
        "only the original Home controls remain interactive"
    );
    assert_hits_fit_without_overlap(&l, inline, "profile-popup-closing");

    // 3. Question dialog closing (Delete profile & Free up space) animates out without blocking taps.
    let mut dlg = MobileLauncher::new(Box::new(signed_in()));
    click_button(&mut dlg, size, ButtonId::OpenSettings);
    assert!(reveal_setting(&mut dlg, size, ButtonId::FreeSpace));
    dlg.page_motion
        .set((Route::Settings, Route::Settings, super::motion::long_ago()));
    draw_verts(&dlg);
    let settings_verts = draw_verts(&dlg);
    click_button(&mut dlg, size, ButtonId::FreeSpace);
    draw_verts(&dlg);
    assert!(dlg.animating());
    dlg.dialog_motion
        .set((true, false, super::motion::long_ago()));
    dlg.motion.on.set(false);
    draw_verts(&dlg);
    dlg.motion.on.set(true);
    assert!(!dlg.animating(), "settled open dialog should be idle");
    click_button(&mut dlg, size, ButtonId::ConfirmFreeSpace);
    let dlg_closing_verts = draw_verts(&dlg);
    assert!(dlg.animating(), "closing dialog runs its 0.14 s exit");
    assert!(
        dlg_closing_verts > settings_verts,
        "closing dialog still draws while exiting"
    );
    assert!(!shown(&dlg, size).contains(&ButtonId::ConfirmFreeSpace));

    // 4. Dock account chevron & registry "Added" fade-in animate on, and stay still when Animations is Off.
    let mut mods_l = MobileLauncher::new(Box::new(signed_in()));
    open_content_view(&mut mods_l, size);
    click_button(&mut mods_l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    draw_verts(&mods_l);
    // Settle page/tab motion so only adding a mod animates.
    mods_l
        .page_motion
        .set((Route::Mods, Route::Mods, super::motion::long_ago()));
    mods_l.tab_motion.set((
        mods_l.tab_motion.get().0,
        mods_l.tab_motion.get().0,
        super::motion::long_ago(),
    ));
    mods_l.motion.on.set(false);
    draw_verts(&mods_l);
    mods_l.motion.on.set(true);
    assert!(!mods_l.animating(), "settled Mods page should be idle");
    // Add the very first mod to an empty modded profile: both Profile Mods and registry "Added" animate.
    click_button(&mut mods_l, size, ButtonId::AddRegistryMod(1));
    draw_verts(&mods_l);
    assert!(mods_l.animating(), "adding a mod fades in registry Added");

    // With Animations turned off, none of the closing/chevron/Added motions run.
    let mut still = MobileLauncher::new(Box::new(signed_in()));
    still.motion.on.set(false);
    click_button(&mut still, inline, ButtonId::ToggleProfilePicker);
    draw_inline(&still);
    click_button(&mut still, inline, ButtonId::CloseProfilePopup);
    draw_inline(&still);
    assert!(!still.animating());
    click_button(&mut still, size, ButtonId::OpenAccountSwitcher);
    draw_verts(&still);
    click_button(&mut still, size, ButtonId::OpenAccountSwitcher);
    draw_verts(&still);
    assert!(!still.animating());
    open_content_view(&mut still, size);
    click_button(&mut still, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    draw_verts(&still);
    click_button(&mut still, size, ButtonId::AddRegistryMod(1));
    draw_verts(&still);
    assert!(!still.animating());
}

#[cfg(not(target_os = "android"))]
#[test]
fn vanilla_note_drops_its_badge_then_its_explanation_when_room_runs_short() {
    let parts = [76.0, 36.0, 30.0];
    assert_eq!(super::mods::fit_note(200.0, parts), parts);
    assert_eq!(super::mods::fit_note(100.0, parts), [0.0, 36.0, 30.0]);
    assert_eq!(super::mods::fit_note(40.0, parts), [0.0, 0.0, 30.0]);
    assert_eq!(super::mods::fit_note(10.0, parts), [0.0; 3]);
}

#[test]
fn a_failed_sign_in_is_forgotten_and_not_approved_offers_the_offline_account() {
    use crate::launcher_backend::NOT_APPROVED;
    let size = [914, 411];
    // Signed in offline, an earlier Microsoft try failed: adding an account shows the ways in.
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        sign_in: SignIn::Failed(NOT_APPROVED.into()),
        ..StubBackend::default()
    }));
    click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
    click_button(&mut l, size, ButtonId::AddAccount);
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::SignInMicrosoft), "{ids:?}");
    assert_eq!(l.backend().sign_in(), SignIn::Idle);
    // Not approved yet: the offline account, not another try.
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        setup: Setup::Ready,
        sign_in: SignIn::Failed(NOT_APPROVED.into()),
        ..StubBackend::default()
    }));
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::OpenOfflineEntry) && !ids.contains(&ButtonId::RetrySignIn));
    for size in [[914, 411], [856, 384], [2400, 1080]] {
        assert_hits_fit_without_overlap(&l, size, "not-approved");
    }
    click_button(&mut l, size, ButtonId::OpenOfflineEntry);
    assert!(shown(&l, size).contains(&ButtonId::ConfirmOffline));
    // Another failure keeps Try Again; Back forgets it.
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        setup: Setup::Ready,
        sign_in: SignIn::Failed("No connection.".into()),
        ..StubBackend::default()
    }));
    assert!(shown(&l, size).contains(&ButtonId::RetrySignIn));
    click_button(&mut l, size, ButtonId::CancelSignIn);
    assert_eq!(l.backend().sign_in(), SignIn::Idle);
}

#[test]
fn the_skin_figure_shows_its_front_level_and_turns() {
    use super::widgets::skin_quads;
    // Only the head's front, its top-left pixel marked.
    let mut skin = vec![0u8; 64 * 64 * 4];
    for y in 8..16 {
        for x in 8..16 {
            skin[(y * 64 + x) * 4..][..4].copy_from_slice(&[10, 20, 30, 255]);
        }
    }
    skin[(8 * 64 + 8) * 4..][..4].copy_from_slice(&[250, 0, 0, 255]);
    let front = skin_quads(&skin, false, 0.0, 0.0, None);
    assert_eq!(front.len(), 64);
    // Its top-left pixel sits at the head's top-left, as the flat front view drew it.
    let top_left = front
        .iter()
        .min_by(|a, b| (a.0[0][0] + a.0[0][1]).total_cmp(&(b.0[0][0] + b.0[0][1])))
        .unwrap();
    assert_eq!(top_left.0[0], [-4.0, -16.0]);
    assert_eq!(front.iter().filter(|q| q.2 == top_left.2).count(), 1);
    // Turned a little and tilted it still shows; turned around, the front is out of sight.
    assert_eq!(skin_quads(&skin, false, 0.6, 0.4, None).len(), 64);
    assert!(skin_quads(&skin, false, std::f32::consts::PI, 0.2, None).is_empty());
}

#[test]
fn a_larger_phone_font_grows_the_launcher_only_as_far_as_it_fits() {
    use super::text_scale;
    assert_eq!(text_scale(1.0, 411.0), 1.0);
    assert_eq!(text_scale(1.1, 411.0), 1.1);
    assert_eq!(text_scale(2.0, 450.0), 1.25);
    assert_eq!(text_scale(1.3, 350.0), 1.0);
    assert_eq!(text_scale(0.85, 411.0), 1.0);
}

#[test]
fn the_tabs_leave_the_page_to_the_field_while_the_keyboard_is_up() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    assert!(shown(&l, [411, 876]).contains(&ButtonId::OpenSkins));
    l.set_keyboard_open(true);
    assert!(!shown(&l, [411, 876]).contains(&ButtonId::OpenSkins));
}

#[test]
fn a_skins_parts_draw_whole_and_in_order() {
    use super::widgets::skin_quads;
    const LEG: (usize, usize, usize, usize) = (0, 16, 16, 16);
    const BODY: (usize, usize, usize, usize) = (16, 16, 24, 16);
    const JACKET: (usize, usize, usize, usize) = (16, 32, 24, 16);
    let painted = |areas: &[(usize, usize, usize, usize)]| {
        let mut skin = vec![0u8; 64 * 64 * 4];
        for &(u, v, w, h) in areas {
            for y in v..v + h {
                for x in u..u + w {
                    skin[(y * 64 + x) * 4..][..4].copy_from_slice(&[255; 4]);
                }
            }
        }
        skin
    };
    for (yaw, pitch) in [(0.3, 0.1), (0.3, -0.1), (-2.5, 0.4), (1.5, -0.4)] {
        let quads = |areas: &[_]| skin_quads(&painted(areas), false, yaw, pitch, None);
        // The jacket covers the body it stands off from, right to its edges.
        assert_eq!(quads(&[BODY, JACKET]), [quads(&[BODY]), quads(&[JACKET])].concat());
        // From above the body hides the top of a leg; from below the leg is the nearer one.
        let (first, last) = if pitch > 0.0 { (LEG, BODY) } else { (BODY, LEG) };
        assert_eq!(quads(&[LEG, BODY]), [quads(&[first]), quads(&[last])].concat());
    }
}

#[test]
fn model_undersides_use_the_bottom_strip_only_when_viewed_from_below() {
    use super::widgets::skin_quads;
    for slim in [false, true] {
        let arm = if slim { 3 } else { 4 };
        for (u, v, width, depth) in [
            (0, 0, 8, 8), (32, 0, 8, 8),      // head and hat
            (0, 16, 4, 4), (16, 48, 4, 4),    // both soles
            (40, 16, arm, 4), (48, 48, arm, 4), // arm and sleeve
        ] {
            let mut skin = vec![0u8; 64 * 64 * 4];
            for y in v..v + depth {
                for x in u + depth + width..u + depth + 2 * width {
                    skin[(y * 64 + x) * 4..][..4].copy_from_slice(&[255, 0, 0, 255]);
                }
            }
            assert_eq!(skin_quads(&skin, slim, 0.2, -0.45, None).len(), width * depth);
            assert!(skin_quads(&skin, slim, 0.2, 0.45, None).is_empty());
        }
    }
}

#[test]
fn cape_turns_with_the_player_and_uses_each_face() {
    use super::widgets::skin_quads;
    use crate::launcher_backend::CapeArt;
    let skin = [0; 64 * 64 * 4];
    let cape = CapeArt {
        width: 10,
        height: 16,
        rgba: [255, 0, 0, 255].repeat(160).into(),
        inner_rgba: [0, 255, 0, 255].repeat(160).into(),
        edge_rgba: [0, 0, 255, 255].repeat(52).into(),
    };
    let front = skin_quads(&skin, false, 0.0, 0.0, Some(&cape));
    let back = skin_quads(&skin, false, std::f32::consts::PI, 0.0, Some(&cape));
    assert_eq!(front.len(), 170);
    assert_eq!(back.len(), 170);
    assert!(front.iter().all(|q| q.1 < 0.0));
    assert!(back.iter().all(|q| q.1 > 0.0));
    assert_ne!(front[0].2, back[0].2);
    for yaw in [-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2] {
        let edge = skin_quads(&skin, false, yaw, 0.0, Some(&cape));
        assert_eq!(edge.len(), 16);
        assert!(edge.iter().all(|q| (q.0[1][0] - q.0[0][0]).abs() > 0.9));
    }
}

#[test]
fn a_drag_on_skins_turns_the_figure() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    click_button(&mut l, [914, 411], ButtonId::OpenSkins);
    shown(&l, [914, 411]);
    let (x, y, w, h) = l.skin_drag_bounds.get().unwrap();
    let original = l.skin_yaw;
    l.drag_from((x - 1.0, y + h * 0.5));
    l.scroll(100.0, 100.0);
    assert_eq!(l.skin_yaw, original);
    l.drag_from((x + w * 0.5, y + h * 0.5));
    let (yaw, pitch) = (l.skin_yaw, l.skin_pitch);
    l.scroll(100.0, 1000.0);
    assert!(l.skin_yaw > yaw);
    assert!(l.skin_pitch > pitch && l.skin_pitch <= 0.6);
}

#[test]
fn tabler_outlines_read_as_lines_curves_and_arcs() {
    use super::widgets::svg_path;
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3;
    // Relative lines after a move, and a close.
    let pieces = svg_path("M5 12l-2 0l9 -9z");
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].0, [[5.0, 12.0], [3.0, 12.0], [12.0, 3.0]]);
    assert!(pieces[0].1);
    // Across and down, then a curve that ends where its last point says.
    let pieces = svg_path("M1 1h4v4c.5 0 1 .5 1 1");
    let points = &pieces[0].0;
    assert!(near(points[1], [5.0, 1.0]) && near(points[2], [5.0, 5.0]));
    assert!(near(*points.last().unwrap(), [6.0, 6.0]));
    // Two half arcs make Tabler's settings hub: every point 3 from its centre, back at the start.
    let pieces = svg_path("M9 12a3 3 0 1 0 6 0a3 3 0 0 0 -6 0");
    let ring = &pieces[0].0;
    assert!(ring.len() > 10);
    for p in ring {
        assert!(
            ((p[0] - 12.0).hypot(p[1] - 12.0) - 3.0).abs() < 1e-3,
            "{p:?}"
        );
    }
    assert!(near(*ring.last().unwrap(), [9.0, 12.0]));
    // Two pieces, and a stray number after a close stops the reading.
    assert_eq!(svg_path("M0 0L1 1M2 2L3 3").len(), 2);
    assert_eq!(svg_path("M0 0L1 1z 5").len(), 1);
}

#[test]
fn settings_diagnostics_row_requests_export_and_shows_outcome() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let draw = |l: &MobileLauncher, size: [u32; 2]| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Draw(ui));
        });
    };

    // The list scrolls on short screens: Diagnostics is its last row.
    let to_bottom = |l: &mut MobileLauncher, size: [u32; 2]| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui));
        });
        l.scroll(0.0, -10_000.0);
    };
    let size = [914, 411];
    click_button(&mut l, size, ButtonId::OpenSettings);
    for size in [[856, 384], [914, 411], [1040, 700]] {
        to_bottom(&mut l, size);
        assert_hits_fit_without_overlap(&l, size, "settings-diagnostics");
        let (quit_y, diag_y) = with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let quit = hits.iter().find(|h| h.id == ButtonId::Quit).unwrap();
            let diag = hits
                .iter()
                .find(|h| h.id == ButtonId::ExportDiagnostics)
                .unwrap();
            (quit.y, diag.y)
        });
        assert!(
            diag_y > quit_y,
            "{size:?}: Diagnostics must sit after Quit Launcher"
        );
    }

    // Tapping Export requests the host action, marks moving() while running, and ignores repeats.
    to_bottom(&mut l, size);
    assert!(!l.moving());
    assert_eq!(
        click_button(&mut l, size, ButtonId::ExportDiagnostics),
        Some(Action::ExportDiagnostics)
    );
    assert!(l.moving());
    assert!(!shown(&l, size).contains(&ButtonId::ExportDiagnostics));
    assert_eq!(l.handle_button(ButtonId::ExportDiagnostics), None);
    draw(&l, size);

    // Success outcome: "Shared <file name>", moving() clears, and Export is available again.
    l.diagnostics_saved(Ok("meridian-diagnostics-123.zip".into()));
    assert!(!l.moving());
    assert_eq!(
        super::settings::diagnostics_status(l.diagnostics.as_ref().unwrap()),
        ("Shared meridian-diagnostics-123.zip".into(), true)
    );
    assert!(shown(&l, size).contains(&ButtonId::ExportDiagnostics));
    for size in [[856, 384], [914, 411], [1040, 700]] {
        draw(&l, size);
        assert_hits_fit_without_overlap(&l, size, "settings-diagnostics-shared");
    }

    // Share-sheet failure outcome: error message shown in danger colour.
    assert_eq!(
        click_button(&mut l, size, ButtonId::ExportDiagnostics),
        Some(Action::ExportDiagnostics)
    );
    l.diagnostics_saved(Err("Couldn't open the share sheet".into()));
    assert!(!l.moving());
    assert_eq!(
        super::settings::diagnostics_status(l.diagnostics.as_ref().unwrap()),
        ("Couldn't open the share sheet".into(), false)
    );
    draw(&l, size);

    // Mock backend's default Err reaches the row with its message intact.
    assert_eq!(
        click_button(&mut l, size, ButtonId::ExportDiagnostics),
        Some(Action::ExportDiagnostics)
    );
    let default_err = StubBackend::default().export_diagnostics(&[]).unwrap_err();
    assert_eq!(default_err, "Diagnostics are unavailable in this launcher.");
    l.diagnostics_saved(Err(default_err.clone()));
    assert!(!l.moving());
    assert_eq!(
        super::settings::diagnostics_status(l.diagnostics.as_ref().unwrap()),
        (default_err, false)
    );
    draw(&l, size);

    // On the A14 with Free Up Space visible too, scrolling Settings reveals Diagnostics cleanly.
    let mut with_free = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        reclaim: 500_000_000,
        ..StubBackend::default()
    }));
    let a14 = [856, 384];
    click_button(&mut with_free, a14, ButtonId::OpenSettings);
    assert!(reveal_setting(&mut with_free, a14, ButtonId::ExportDiagnostics));
    assert_hits_fit_without_overlap(&with_free, a14, "settings-diagnostics-scrolled");
}

#[test]
fn language_picker_lists_all_87_languages_and_falls_back_until_loaded() {
    for lang in Language::ALL {
        let extra = match lang {
            Language::Igbo => "ṅ",
            Language::Yoruba => "ṣṢǹ",
            Language::Sakha => "ҥҕ",
            _ => "",
        };
        assert_eq!(
            lang.bundled_font_supported(),
            crate::ui_theme::bundled_font_covers(lang.name())
                && crate::ui_theme::bundled_font_covers(extra),
            "{lang:?} ({})",
            lang.name()
        );
        assert!(
            crate::ui_theme::bundled_font_covers(lang.english_name()),
            "{lang:?} ({})",
            lang.english_name()
        );
    }

    let size = [856, 384];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));

    click_button(&mut l, size, ButtonId::OpenSettings);
    assert!(shown(&l, size).contains(&ButtonId::ToggleLanguagePicker));
    assert_hits_fit_without_overlap(&l, size, "settings-language-row");

    // Opening the picker shows the top of the list; Chinese (index 4) is unavailable in Phase 1.
    click_button(&mut l, size, ButtonId::ToggleLanguagePicker);
    assert!(l.language_popup_open);
    for s in [[856, 384], [914, 411], [914, 300], [2400, 1080]] {
        assert_hits_fit_without_overlap(&l, s, "language-popup");
    }
    let top_ids = shown(&l, size);
    assert!(top_ids.contains(&ButtonId::SelectLanguage(1)));
    assert!(!top_ids.contains(&ButtonId::SelectLanguage(Language::Chinese.index())));

    // Partial rows scroll immediately, with their hit areas clipped to the list.
    l.scroll(0.0, -10.0);
    assert!(l.language_fraction > 0.0);
    assert_hits_fit_without_overlap(&l, size, "language-popup-partial");
    // Direct drags reach both ends without overshooting the list.
    l.scroll(0.0, -10_000.0);
    assert!(shown(&l, size).contains(&ButtonId::SelectLanguage(Language::Venetian.index())));
    let max_scroll = l.scroll_max.get();
    l.scroll(0.0, -40.0);
    assert_eq!(l.language_scroll, max_scroll);
    l.scroll(0.0, 40.0);
    assert!(l.language_scroll < max_scroll);
    l.scroll(0.0, 10_000.0);
    assert!(shown(&l, size).contains(&ButtonId::SelectLanguage(0)));
    // A controller's pointer cannot drag: a tap on the scrollbar track pages the list.
    click_button(&mut l, size, ButtonId::LanguageScrollDown);
    assert!(l.language_popup_open);
    assert_eq!(l.language_scroll, 4);
    click_button(&mut l, size, ButtonId::LanguageScrollUp);
    assert!(l.language_popup_open);
    assert_eq!(l.language_scroll, 0);

    // Pick French (index 1): before its table is loaded, `tr` falls back to English.
    click_button(&mut l, size, ButtonId::SelectLanguage(1));
    assert!(!l.language_popup_open);
    assert_eq!(l.backend().language(), Language::French);
    assert_eq!(i18n::tr("Settings"), "Settings");

    // Once verified and loaded, the UI thread switches to French and every shell screen fits.
    i18n::load_table_bytes(
        Language::French,
        br#"{"Settings":"Param\u00e8tres","Home":"Accueil","Play":"Jouer","Language":"Langue","Game log":"Journal du jeu","All":"Tout","Copy":"Copier","Sign out":"Se d\u00e9connecter"}"#,
    )
    .unwrap();
    shown(&l, size);
    assert_eq!(i18n::tr("Settings"), "Paramètres");
    assert_eq!(i18n::tr("Play"), "Jouer");
    for (btn, label) in [
        (ButtonId::OpenSettings, "settings-in-french"),
        (ButtonId::GoHome, "home-in-french"),
        (ButtonId::OpenMods, "mods-in-french"),
        (ButtonId::OpenSkins, "skins-in-french"),
        (ButtonId::OpenAccountSwitcher, "accounts-in-french"),
    ] {
        click_button(&mut l, size, btn);
        assert_hits_fit_without_overlap(&l, size, label);
    }

    // While a language pack downloads, `moving()` is true; a failed download fits on Settings.
    let downloading = MobileLauncher::new(Box::new(StubBackend {
        language: Language::German,
        language_download: LanguageDownload::Downloading(Language::German),
        ..StubBackend::default()
    }));
    assert!(downloading.moving());
    let mut failed = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        language: Language::German,
        language_download: LanguageDownload::Failed("Deutsch did not match its checksum.".into()),
        ..StubBackend::default()
    }));
    click_button(&mut failed, size, ButtonId::OpenSettings);
    assert_hits_fit_without_overlap(&failed, size, "settings-language-failed");
    i18n::set(Language::English);
}

#[test]
fn full_atlas_unlocks_all_87_languages_including_cjk_and_rtl() {
    // Minimal prepared pack font atlas (`pack_font_ready == true`) covering A + CJK + Arabic.
    let root = std::env::temp_dir().join(format!("meridian-pack-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let font = root.join("assets/minecraft/font");
    let tex = root.join("assets/minecraft/textures/font");
    std::fs::create_dir_all(&font).unwrap();
    std::fs::create_dir_all(&tex).unwrap();
    std::fs::write(
        font.join("default.json"),
        r#"{"providers":[{"type":"bitmap","file":"minecraft:font/ascii.png","ascent":7,"chars":["A中文設定设置"]}]}"#,
    )
    .unwrap();
    let mut png = Vec::new();
    let mut enc = png::Encoder::new(&mut png, 56, 8);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .unwrap()
        .write_image_data(&vec![255; 56 * 8 * 4])
        .unwrap();
    std::fs::write(tex.join("ascii.png"), png).unwrap();
    crate::ui_theme::reset_atlas();
    let pack_atlas = HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
        root.clone(),
    ))
    .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert!(crate::ui_theme::pack_font_ready(&pack_atlas));

    let size = [856, 384];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    assert!(!l.needs_full_atlas());

    // Opening the Language picker requests the full atlas so all 87 scripts render cleanly.
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::ToggleLanguagePicker);
    assert!(l.needs_full_atlas());

    // With the pack font loaded, Chinese (index 4) is selectable right alongside Geist languages.
    let mut batch = HudBatch::scratch(size);
    let hits = {
        let ui = Ui::new(&pack_atlas, &mut batch, (0.0, 0.0));
        l.layout(&mut Canvas::Hit(&ui))
    };
    let zh = hits
        .iter()
        .find(|h| h.id == ButtonId::SelectLanguage(Language::Chinese.index()))
        .expect("Chinese selectable once pack font is ready");
    let tap = (zh.x + zh.w * 0.5, zh.y + zh.h * 0.5);
    {
        let mut batch = HudBatch::scratch(size);
        let density = Ui::new(&pack_atlas, &mut batch, (0.0, 0.0)).density;
        let cursor_gui = (tap.0 * density / batch.scale, tap.1 * density / batch.scale);
        let ui = Ui::new(&pack_atlas, &mut batch, cursor_gui);
        l.click(&ui);
    }
    assert_eq!(l.backend().language(), Language::Chinese);
    assert!(l.needs_full_atlas());

    // Load Chinese table: active when drawing on the pack atlas, falls back to English without it.
    i18n::load_table_bytes(Language::Chinese, r#"{"Settings":"设置"}"#.as_bytes()).unwrap();
    {
        let mut batch = HudBatch::scratch(size);
        let mut ui = Ui::new(&pack_atlas, &mut batch, (0.0, 0.0));
        l.draw(&mut ui);
        let small_cjk = ui.measure(crate::ui_theme::Face::Medium, 12.0, "设置");
        let large_cjk = ui.measure(crate::ui_theme::Face::Medium, 24.0, "设置");
        assert!(small_cjk > 0.0 && large_cjk > small_cjk);
        assert_ne!(crate::bidi::visual_str("العربية").as_ref(), "العربية");
        ui.finish();
    }
    assert_eq!(i18n::tr("Settings"), "设置");
    crate::ui_theme::reset_atlas();
    // Without pack font sheets, `layout` safely falls back to English rather than drawing boxes.
    shown(&l, size);
    assert_eq!(i18n::tr("Settings"), "Settings");
    i18n::set(Language::English);
}

#[path = "portrait_settings_tests.rs"]
mod portrait_settings_tests;
#[path = "phone_settings_sheet_tests.rs"]
mod phone_settings_sheet_tests;

#[path = "login_settings_tests.rs"]
mod login_settings_tests;

#[test]
fn settings_game_tab_toggles_horizon_features() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [856, 384];
    click_button(&mut l, size, ButtonId::OpenSettings);
    assert_hits_fit_without_overlap(&l, size, "settings-launcher-tab");
    click_button(&mut l, size, ButtonId::SelectSettingsTab(SettingsTab::Game));
    assert_hits_fit_without_overlap(&l, size, "settings-game-tab");
    // The "For <profile>" line and 60 dp rows push the later switches down: scroll to each.
    for idx in 0..5u8 {
        assert!(reveal_setting(&mut l, size, ButtonId::ToggleGameOption(idx)));
        click_button(&mut l, size, ButtonId::ToggleGameOption(idx));
    }
    assert_hits_fit_without_overlap(&l, size, "settings-game-tab-scrolled");
    assert_eq!(
        l.backend().game_options(VANILLA),
        GameOptions {
            dynamic_lights: true,
            coords: true,
            sort: true,
            far_terrain: true,
            auto_jump: true,
            ..GameOptions::default()
        }
    );
}

#[test]
fn settings_files_tab_imports_and_exports_worlds() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        worlds: vec!["Survival".into(), "Creative".into()],
        ..StubBackend::default()
    }));
    let size = [856, 384];
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(
        &mut l,
        size,
        ButtonId::SelectSettingsTab(SettingsTab::Files),
    );
    assert_hits_fit_without_overlap(&l, size, "settings-files-tab");

    // Each import is a whole-row tap: the row's rect spans the list.
    assert!(reveal_setting(&mut l, size, ButtonId::ImportFile(ImportKind::TouchLayout)));
    assert_eq!(
        click_button(&mut l, size, ButtonId::ImportFile(ImportKind::TouchLayout)),
        Some(Action::ImportFile(ImportKind::TouchLayout))
    );
    assert!(l.moving());
    l.file_transfer_finished(Some(Ok("Imported Pojav layout".into())));
    assert!(!l.moving());

    assert!(reveal_setting(&mut l, size, ButtonId::CycleExportWorld));
    click_button(&mut l, size, ButtonId::CycleExportWorld);
    assert!(reveal_setting(&mut l, size, ButtonId::ExportWorld));
    assert_eq!(
        click_button(&mut l, size, ButtonId::ExportWorld),
        Some(Action::ExportWorld("Creative".into()))
    );
    l.file_transfer_finished(Some(Ok("Exported Creative".into())));
    assert_hits_fit_without_overlap(&l, size, "settings-files-tab-scrolled");
}

/// Mods' Add from file picks a mod for the profile on screen, even when Play uses another.
#[test]
fn add_mod_from_file_goes_to_the_profile_on_screen() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [856, 384];
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::OpenNewProfile);
    l.typed("One\n");
    // Play goes back to Vanilla; the Mods page still shows One.
    click_button(&mut l, size, ButtonId::GoHome);
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::SelectProfile(0));
    assert_eq!(l.backend().selected_profile(), VANILLA);
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    click_button(&mut l, size, ButtonId::ModManagerPickProfile(1));
    assert_hits_fit_without_overlap(&l, size, "mods-add-from-file");
    assert_eq!(
        click_button(&mut l, size, ButtonId::ImportFile(ImportKind::Mod)),
        Some(Action::ImportFile(ImportKind::Mod))
    );
    assert_eq!(l.import_profile(ImportKind::Mod), "profile-1");
    assert_eq!(l.import_profile(ImportKind::ResourcePack), VANILLA);
}

#[test]
fn offline_entry_keeps_same_layout_when_keyboard_opens() {
    for size in [[914, 411], [914, 213], [914, 200]] {
        let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
        click_button(&mut l, size, ButtonId::OpenOfflineEntry);
        assert_hits_fit_without_overlap(&l, size, "offline-unified");
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let find = |id: ButtonId| {
                hits.iter()
                    .find(|h| h.id == id)
                    .unwrap_or_else(|| panic!("missing {id:?} at {size:?}"))
            };
            let input = find(ButtonId::FocusOfflineName);
            let confirm = find(ButtonId::ConfirmOffline);
            let cancel = find(ButtonId::CancelOffline);
            assert!(
                input.y + input.h <= confirm.y + 0.5,
                "at {size:?}: input ({}, {}) should sit above confirm ({})",
                input.y,
                input.h,
                confirm.y
            );
            assert!(cancel.x + cancel.w <= input.x && cancel.h >= 44.0);
            assert_eq!(confirm.w, input.w);
        });
    }
}

#[test]
fn short_auth_view_keeps_focus_visible_and_scrolls_to_actions() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    launcher.auth_form = Some(AuthForm::Ely);
    launcher.ely_field = super::ElyField::Otp;
    with_ui([914, 411], (0.0, 0.0), |ui| {
        let mut hits = Vec::new();
        launcher.draw_ely_entry(&mut Canvas::Hit(ui), &mut hits, 100.0, 40.0, 500.0, 76.0, 0);
        let otp = hits
            .iter()
            .find(|hit| hit.id == ButtonId::FocusElyOtp)
            .unwrap();
        assert_eq!(otp.h, 42.0);
        assert!(
            hits.iter()
                .all(|hit| hit.y >= 40.0 && hit.y + hit.h <= 116.0)
        );
        launcher.scroll(0.0, -500.0);
        hits.clear();
        launcher.draw_ely_entry(&mut Canvas::Hit(ui), &mut hits, 100.0, 40.0, 500.0, 76.0, 0);
        let confirm = hits
            .iter()
            .find(|hit| hit.id == ButtonId::ConfirmEly)
            .unwrap();
        assert_eq!(confirm.h, 42.0);
        assert!(
            hits.iter()
                .all(|hit| hit.y >= 40.0 && hit.y + hit.h <= 116.0)
        );
    });
}

#[test]
fn log_search_and_copy_are_ordered_and_field_survives_keyboard_height() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Player".into(),
        }],
        active: Some(0),
        log: vec![
            "[INFO] Renderer ready".into(),
            "[WARN] Another message".into(),
        ],
        ..StubBackend::default()
    }));
    let wide = [914, 411];
    click_button(&mut launcher, wide, ButtonId::OpenLog);
    with_ui(wide, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        let x = |id| hits.iter().find(|hit| hit.id == id).unwrap().x;
        assert!(x(ButtonId::ToggleLogSearch) < x(ButtonId::CopyLog));
        assert!(x(ButtonId::CopyLog) < x(ButtonId::LogLevel(0)));
    });
    click_button(&mut launcher, wide, ButtonId::ToggleLogSearch);
    let keyboard_open = [914, 172];
    assert!(shown(&launcher, keyboard_open).contains(&ButtonId::FocusLogSearch));
    launcher.typed("renderer");
    assert!(shown(&launcher, keyboard_open).contains(&ButtonId::FocusLogSearch));
    launcher.typed("\n");
    assert_eq!(
        click_button(&mut launcher, wide, ButtonId::CopyLog),
        Some(Action::CopyText("[INFO] Renderer ready".into()))
    );
    // A filter that shows nothing leaves nothing to copy.
    click_button(&mut launcher, wide, ButtonId::FocusLogSearch);
    launcher.typed("zzz");
    assert!(!shown(&launcher, wide).contains(&ButtonId::CopyLog));
}

#[test]
fn microsoft_skins_can_equip_and_clear_an_owned_cape() {
    let mut launcher = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Microsoft {
            name: "Player".into(),
        }],
        active: Some(0),
        capes: vec![Cape {
            id: "migrator".into(),
            name: "Migrator".into(),
            url: None,
            active: false,
        }],
        ..StubBackend::default()
    }));
    let size = [914, 411];
    click_button(&mut launcher, size, ButtonId::OpenSkins);
    click_button(&mut launcher, size, ButtonId::OpenCapes);
    click_button(&mut launcher, size, ButtonId::UseCape(Some(0)));
    assert!(matches!(launcher.backend.capes(), CapeState::Ready(capes) if !capes[0].active));
    click_button(&mut launcher, size, ButtonId::ApplyPhoneCape);
    assert!(matches!(launcher.backend.capes(), CapeState::Ready(capes) if capes[0].active));
    assert!(!launcher.cape_modal_open);
    click_button(&mut launcher, size, ButtonId::OpenCapes);
    click_button(&mut launcher, size, ButtonId::UseCape(None));
    assert!(matches!(launcher.backend.capes(), CapeState::Ready(capes) if capes[0].active));
    click_button(&mut launcher, size, ButtonId::ApplyPhoneCape);
    assert!(matches!(launcher.backend.capes(), CapeState::Ready(capes) if !capes[0].active));
    assert!(!launcher.cape_modal_open);
}

#[test]
fn swiping_the_cape_strip_reveals_capes_without_turning_the_model() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Microsoft {
            name: "Player".into(),
        }],
        active: Some(0),
        capes: (0..12)
            .map(|n| Cape {
                id: format!("cape-{n}"),
                name: format!("Cape {n}"),
                url: None,
                active: false,
            })
            .collect(),
        ..StubBackend::default()
    }));
    let size = [914, 411];
    click_button(&mut l, size, ButtonId::OpenSkins);
    let initial = shown(&l, size);
    assert!(initial.contains(&ButtonId::UseCape(None)));
    assert!(!initial.contains(&ButtonId::UseCape(Some(11))));
    let ((x, y, w, h), max) = l.cape_strip_bounds.get().unwrap();
    let yaw = l.skin_yaw;
    l.drag_from((x + w * 0.5, y + h * 0.5));
    l.scroll(-10_000.0, 0.0);
    assert_eq!(l.cape_scroll.get(), max);
    assert_eq!(l.skin_yaw, yaw);
    assert!(shown(&l, size).contains(&ButtonId::UseCape(Some(11))));
    click_button(&mut l, size, ButtonId::UseCape(Some(11)));
    assert!(l.cape_modal_open);
    assert!(matches!(l.backend.capes(), CapeState::Ready(capes) if !capes[11].active));
    click_button(&mut l, size, ButtonId::ApplyPhoneCape);
    assert!(matches!(l.backend.capes(), CapeState::Ready(capes) if capes[11].active));
    assert_hits_fit_without_overlap(&l, size, "cape-strip");
}

#[test]
fn signin_progress_starting_and_code_fit_and_copy_code() {
    for size in [[914, 411], [2400, 1080]] {
        let mut starting = MobileLauncher::new(Box::new(StubBackend {
            sign_in: SignIn::Starting,
            ..StubBackend::default()
        }));
        assert_hits_fit_without_overlap(&starting, size, "signin-starting");
        click_button(&mut starting, size, ButtonId::CancelSignIn);
        assert_eq!(starting.backend().sign_in(), SignIn::Idle);

        let mut code_screen = MobileLauncher::new(Box::new(StubBackend {
            sign_in: SignIn::Code {
                url: "https://www.microsoft.com/link".into(),
                code: "TESTCODE".into(),
            },
            ..StubBackend::default()
        }));
        assert_hits_fit_without_overlap(&code_screen, size, "signin-code");
        assert!(!code_screen.code_copied);
        assert_eq!(
            click_button(&mut code_screen, size, ButtonId::CopySignInCode),
            Some(Action::CopyText("TESTCODE".into()))
        );
        assert!(code_screen.code_copied && code_screen.auth_code_hint.is_some());
        assert!(code_screen.status_note.is_none(), "sign-in feedback must never render on Home");
        assert!(code_screen.escape());
        assert_eq!(code_screen.backend().sign_in(), SignIn::Idle);
        assert!(!code_screen.code_copied);
        assert!(shown(&code_screen, size).contains(&ButtonId::SignInMicrosoft));
    }
}

#[test]
fn runtime_health_modal_opens_exports_diagnostics_and_closes() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        reclaim: 500_000_000,
        ..StubBackend::default()
    }));
    let size = [914, 411];
    click_button(&mut l, size, ButtonId::OpenSettings);
    assert!(!l.health_modal_open);
    with_ui(size, (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui));
    });
    l.scroll(0.0, -10_000.0);

    click_button(&mut l, size, ButtonId::OpenHealthModal);
    assert!(l.health_modal_open);
    for s in [[856, 384], [914, 411], [1040, 700]] {
        assert_hits_fit_without_overlap(&l, s, "runtime-health-modal");
    }

    assert_eq!(
        click_button(&mut l, size, ButtonId::ExportDiagnostics),
        Some(Action::ExportDiagnostics)
    );
    assert!(l.health_modal_open);
    assert!(l.moving());

    l.diagnostics_saved(Ok("meridian-diagnostics-health.zip".into()));
    assert!(!l.moving());
    assert_hits_fit_without_overlap(&l, size, "runtime-health-modal-after-export");

    click_button(&mut l, size, ButtonId::CloseHealthModal);
    assert!(!l.health_modal_open);
}

#[test]
fn pixel_font_toggle_switches_theme_and_draws_pixelated_logo_cleanly() {
    crate::ui_theme::set_pixel_font(false);
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [914, 411];
    assert!(!crate::ui_theme::pixel_font());

    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::ToggleLauncherFont);
    assert!(crate::ui_theme::pixel_font());

    // Draw both signed-in shell and onboarding bar with the pixelated North Star logo across viewports.
    let onboarding = MobileLauncher::new(Box::new(StubBackend::default()));
    for s in [[856, 384], [914, 411], [1040, 700], [2400, 1080]] {
        assert_hits_fit_without_overlap(&l, s, "pixel-font-settings");
        with_ui(s, (0.0, 0.0), |ui| {
            l.draw(ui);
            assert!(!ui.batch.vertices.is_empty());
        });
        assert_hits_fit_without_overlap(&onboarding, s, "pixel-font-onboarding");
        with_ui(s, (0.0, 0.0), |ui| {
            onboarding.draw(ui);
            assert!(!ui.batch.vertices.is_empty());
        });
    }

    click_button(&mut l, size, ButtonId::GoHome);
    assert_hits_fit_without_overlap(&l, size, "pixel-font-home");
    with_ui(size, (0.0, 0.0), |ui| {
        l.draw(ui);
        assert!(!ui.batch.vertices.is_empty());
    });

    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::ToggleLauncherFont);
    assert!(!crate::ui_theme::pixel_font());
    crate::ui_theme::set_pixel_font(false);
}

#[test]
fn settings_drag_moves_partial_rows_and_clamps_each_tab() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [856, 300];
    click_button(&mut l, size, ButtonId::OpenSettings);
    for (tab, id) in [
        (SettingsTab::Launcher, ButtonId::ToggleLanguagePicker),
        (SettingsTab::Game, ButtonId::ToggleGameOption(1)),
        (
            SettingsTab::Files,
            ButtonId::ImportFile(ImportKind::ResourcePack),
        ),
    ] {
        click_button(&mut l, size, ButtonId::SelectSettingsTab(tab));
        // Launcher's row starts under the top edge, where it is clipped rather than moved: follow
        // its bottom. The other rows are clipped from below: follow their top.
        let y = |l: &MobileLauncher| {
            with_ui(size, (0.0, 0.0), |ui| {
                l.layout(&mut Canvas::Hit(ui))
                    .into_iter()
                    .find(|h| h.id == id)
                    .map(|h| if tab == SettingsTab::Launcher { h.y + h.h } else { h.y })
                    .unwrap()
            })
        };
        let before = y(&l);
        assert!(l.settings_scroll_max.get() > 10.0);
        l.scroll(0.0, -10.0);
        assert!((before - y(&l) - 10.0).abs() < 0.01);
        l.scroll(0.0, -10_000.0);
        shown(&l, size);
        assert_eq!(l.settings_scroll, l.settings_scroll_max.get());
        assert_hits_fit_without_overlap(&l, size, "settings-clipped-bottom");
        if tab == SettingsTab::Launcher {
            with_ui(size, (0.0, 0.0), |ui| {
                let hits = l.layout(&mut Canvas::Hit(ui));
                for id in [ButtonId::OpenHealthModal, ButtonId::ExportDiagnostics] {
                    let hit = hits.iter().find(|hit| hit.id == id).unwrap();
                    assert_eq!(hit.h, 44.0, "the last settings row must be fully tappable");
                }
            });
        }
        l.scroll(0.0, 10_000.0);
        assert_eq!(l.settings_scroll, 0.0);
    }
}

#[test]
fn mod_import_status_busy_and_pending_open_render_without_overlap() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let size = [856, 384];
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    click_button(&mut l, size, ButtonId::OpenNewProfile);
    l.typed("Modded\n");
    click_button(&mut l, size, ButtonId::OpenNewProfile);
    l.typed("Second\n");

    // Clicking Add from file marks file_busy and hides the Add from file hit rect until done.
    assert_eq!(
        click_button(&mut l, size, ButtonId::ImportFile(ImportKind::Mod)),
        Some(Action::ImportFile(ImportKind::Mod))
    );
    assert!(l.moving());
    assert!(!shown(&l, size).contains(&ButtonId::ImportFile(ImportKind::Mod)));
    for s in [[856, 384], [914, 411], [914, 213]] {
        assert_hits_fit_without_overlap(&l, s, "mods-importing-busy");
    }

    // Error and success import statuses render cleanly on Profiles -> Mods.
    l.file_transfer_finished(Some(Err(
        "Native mods (.hnmod) aren't supported on Android — they require desktop Rust compilation. Use a WebAssembly or content .hmod instead.".into(),
    )));
    assert!(!l.moving());
    assert!(shown(&l, size).contains(&ButtonId::ImportFile(ImportKind::Mod)));
    for s in [[856, 384], [914, 411], [914, 213]] {
        assert_hits_fit_without_overlap(&l, s, "mods-import-error");
        with_ui(s, (0.0, 0.0), |ui| {
            l.draw(ui);
            assert!(!ui.batch.vertices.is_empty());
        });
    }

    l.file_transfer_finished(Some(Ok("Imported mod: Demo Mod".into())));
    for s in [[856, 384], [914, 411], [914, 213]] {
        assert_hits_fit_without_overlap(&l, s, "mods-import-ok");
    }

    // Switching profile tabs clears file_status.
    click_button(&mut l, size, ButtonId::ModManagerPickProfile(1));
    assert!(l.file_status.is_none());

    // Error import status renders cleanly on Home as well.
    click_button(&mut l, size, ButtonId::GoHome);
    l.file_transfer_finished(Some(Err(
        "Native-code mods aren't supported on Android — they require desktop Rust compilation."
            .into(),
    )));
    for s in [[856, 384], [914, 411], [914, 213]] {
        assert_hits_fit_without_overlap(&l, s, "home-import-error");
        with_ui(s, (0.0, 0.0), |ui| {
            l.draw(ui);
            assert!(!ui.batch.vertices.is_empty());
        });
    }
    // A short Home panel still paints the import error itself.
    let error_color = 0xff_01_91_b0;
    with_ui([914, 213], (0.0, 0.0), |ui| {
        l.draw_home(
            &mut Canvas::Draw(ui),
            &mut Vec::new(),
            0.0,
            0.0,
            400.0,
            95.0,
            None,
            &Setup::Ready,
            &[],
            0xff_00_aa_00,
            error_color,
        );
        assert!(
            ui.batch
                .vertices
                .iter()
                .any(|vertex| vertex.color == error_color)
        );
    });

    // PendingOpenPrompt with ImportKind::Mod targets import_profile(ImportKind::Mod) without overlap.
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::SelectProfile(0));
    assert_eq!(l.backend().selected_profile(), VANILLA);
    // Browse the modded target without switching the active game away from Vanilla.
    open_content_view(&mut l, size);
    click_button(&mut l, size, ButtonId::ModManagerPickProfile(1));
    assert_eq!(l.import_profile(ImportKind::Mod), "profile-1");
    l.set_pending_open(super::PendingOpenPrompt {
        recipe: None,
        kind: ImportKind::Mod,
        display_name: "demo.hmod".into(),
        detail: "Demo Mod 1.0.0".into(),
        replaces: false,
    });
    for s in [[856, 384], [914, 411], [914, 213]] {
        assert_hits_fit_without_overlap(&l, s, "pending-open-mod");
        with_ui(s, (0.0, 0.0), |ui| {
            l.draw(ui);
            assert!(!ui.batch.vertices.is_empty());
        });
    }
}

#[test]
fn pack_files_follow_the_viewed_profile_and_kind() {
    let root = tempfile::tempdir().unwrap();
    let vanilla = root.path().join("resourcepacks");
    let shader = root.path().join("profiles/example/shaderpacks");
    std::fs::create_dir_all(&vanilla).unwrap();
    std::fs::create_dir_all(&shader).unwrap();
    std::fs::write(vanilla.join("vanilla.zip"), []).unwrap();
    std::fs::write(vanilla.join("ignore.hshader"), []).unwrap();
    std::fs::write(shader.join("shader.zip"), []).unwrap();
    std::fs::write(shader.join("native.HSHADER"), []).unwrap();
    let mut screen = MobileLauncher::new(Box::new(StubBackend::default()));
    screen.pack_root = Some(root.path().to_owned());
    screen.pack_view = Some((VANILLA.into(), ProfileContent::Packs));
    screen.refresh_profile_pack_files();
    assert_eq!(screen.profile_pack_files, ["vanilla.zip"]);
    screen.pack_view = Some(("example".into(), ProfileContent::Shaders));
    screen.refresh_profile_pack_files();
    assert_eq!(screen.profile_pack_files, ["native.HSHADER", "shader.zip"]);
}

#[test]
fn pack_view_follows_new_profile_and_fits_small_landscape() {
    use horizon_client_render::pack_browser::{Browser, ProjectType};

    let root = tempfile::tempdir().unwrap();
    let vanilla = root.path().join("resourcepacks");
    let profile_packs = root.path().join("profiles/profile-1/resourcepacks");
    let profile_shaders = root.path().join("profiles/profile-1/shaderpacks");
    std::fs::create_dir_all(&vanilla).unwrap();
    std::fs::create_dir_all(&profile_packs).unwrap();
    std::fs::create_dir_all(&profile_shaders).unwrap();
    std::fs::write(vanilla.join("vanilla.zip"), []).unwrap();
    std::fs::write(profile_packs.join("pack.zip"), []).unwrap();
    std::fs::write(profile_shaders.join("glow.hshader"), []).unwrap();

    let mut screen = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    screen.pack_root = Some(root.path().to_owned());

    let mut fg_browser = Browser::for_project(ProjectType::ResourcePack);
    assert!(!screen.pack_download_busy());
    fg_browser.installing = Some(0);
    screen.profile_pack_browser = Some(fg_browser);
    assert!(screen.pack_download_busy());
    if let Some(browser) = &mut screen.profile_pack_browser {
        browser.installing = None;
    }
    assert!(!screen.pack_download_busy());

    let mut bg_browser = Browser::for_project(ProjectType::Shader);
    bg_browser.installing = Some(0);
    screen.background_pack_browsers.push((bg_browser, None));
    assert!(screen.pack_download_busy());
    screen.background_pack_browsers.clear();
    assert!(!screen.pack_download_busy());

    let phone = [914, 411];
    open_content_view(&mut screen, phone);
    click_button(
        &mut screen,
        phone,
        ButtonId::SelectProfileContent(ProfileContent::Packs),
    );
    assert_eq!(
        screen.pack_view,
        Some((VANILLA.into(), ProfileContent::Packs))
    );
    assert_eq!(screen.profile_pack_files, ["vanilla.zip"]);

    click_button(&mut screen, phone, ButtonId::OpenNewProfile);
    assert_eq!(
        screen.pack_view,
        Some(("profile-1".into(), ProfileContent::Packs))
    );
    assert_eq!(screen.profile_pack_files, ["pack.zip"]);
    assert_hits_fit_without_overlap(&screen, phone, "packs-new-profile");

    click_button(&mut screen, phone, ButtonId::SaveRenameProfile);
    screen.profile_pack_browser = Some(Browser::for_project(ProjectType::Shader));
    click_button(
        &mut screen,
        phone,
        ButtonId::SelectProfileContent(ProfileContent::Shaders),
    );
    assert_eq!(
        screen.pack_view,
        Some(("profile-1".into(), ProfileContent::Shaders))
    );
    assert_eq!(screen.profile_pack_files, ["glow.hshader"]);
    assert_hits_fit_without_overlap(&screen, [800, 360], "shaders-small-landscape");
    // The new profile is a row of the Profiles list too.
    click_button(&mut screen, phone, ButtonId::OpenMods);
    assert!(shown(&screen, phone).contains(&ButtonId::SelectProfile(1)));
    assert_hits_fit_without_overlap(&screen, phone, "profiles-list-new-profile");
}

/// R1: on a PC the pages sit in a left sidebar with Settings at its bottom, the account at the top
/// right, and Play beside the profile picker on Home's card (where PC launchers put them). The
/// profile list drops down from the picker and Esc closes it. Nothing overlaps on any page.
#[test]
fn desktop_panels_toggle_independently_and_restore_dragged_widths() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Player".into() }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    let size = [1920, 1080];
    l.library.widths = [Some(310.0), Some(335.0)];
    for (id, widths) in [
        (ButtonId::ToggleLibrary, (72.0, 335.0)),
        (ButtonId::ToggleWardrobe, (72.0, 0.0)),
        (ButtonId::ToggleLibrary, (310.0, 0.0)),
        (ButtonId::ToggleWardrobe, (310.0, 335.0)),
    ] {
        click_button(&mut l, size, id);
        shown(&l, size);
        let d = l.library.layout.get().unwrap();
        assert_eq!((d.library, d.right), widths);
        assert_hits_fit_without_overlap(&l, size, "desktop panel toggle");
    }
}

#[test]
fn desktop_shell_puts_things_where_pc_launchers_do() {
    // The PC's page size: 1024x576 dp (a 1280x720 window at 1.25).
    let size = [1024, 576];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    let hit = |l: &MobileLauncher, id: ButtonId| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .into_iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("{id:?} missing"))
        })
    };
    for id in [ButtonId::ToggleLibrary, ButtonId::OpenLog] {
        let row = hit(&l, id);
        let shell = l.library.layout.get().unwrap();
        assert!(
            row.x >= shell.left && row.x + row.w <= shell.left + shell.library,
            "{id:?} in the sidebar"
        );
    }
    let settings = hit(&l, ButtonId::OpenSettings);
    assert!(
        settings.x < 200.0 && settings.y > 480.0,
        "Settings at the sidebar's bottom"
    );
    let account = hit(&l, ButtonId::Desktop(DesktopCommand::Account));
    assert!(account.y < 60.0, "the account in the header");
    let (picker, play) = (
        hit(&l, ButtonId::Desktop(DesktopCommand::ProfileOptions)),
        hit(&l, ButtonId::PlaySelected),
    );
    assert!(
        play.x + play.w <= picker.x
            && (picker.y + picker.h * 0.5 - play.y - play.h * 0.5).abs() < 1.0,
        "Play sits left of the picker"
    );
    assert!(
        hit(&l, ButtonId::SearchLibrary).y < 80.0,
        "library search in the header"
    );
    assert!(
        hit(&l, ButtonId::ReleaseNotes).x > 700.0,
        "release notes in the wardrobe pane"
    );
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        assert!(
            hits.iter()
                .any(|h| h.id == ButtonId::Desktop(DesktopCommand::ExpandWardrobe) && h.x > picker.x),
            "skin pane on the right"
        );
    });
    assert_hits_fit_without_overlap(&l, size, "desktop home");
    assert_eq!(l.profile_content, ProfileContent::Packs);
    let xs = [ProfileContent::Packs, ProfileContent::Shaders, ProfileContent::Mods, ProfileContent::Imported]
        .map(|kind| hit(&l, ButtonId::SelectProfileContent(kind)).x);
    assert!(xs.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(play.w, play.h);
    for kind in [
        ProfileContent::Packs,
        ProfileContent::Shaders,
        ProfileContent::Imported,
        ProfileContent::Mods,
    ] {
        click_button(&mut l, size, ButtonId::SelectProfileContent(kind));
        assert_eq!(l.route, Route::Home);
        assert_eq!(l.profile_content, kind);
        assert_hits_fit_without_overlap(&l, size, "installed content tabs");
    }
    for (id, label) in [
        (ButtonId::OpenMods, "desktop profiles"),
        (ButtonId::OpenSkins, "desktop skins"),
        (ButtonId::OpenSettings, "desktop settings"),
        (ButtonId::OpenAccountSwitcher, "desktop accounts"),
        (ButtonId::GoHome, "desktop home again"),
    ] {
        click_button(&mut l, size, id);
        assert_hits_fit_without_overlap(&l, size, label);
    }
    click_button(&mut l, size, ButtonId::SelectProfile(0));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::ProfileOptions));
    assert!(!l.profile_popup_open, "options do not open the old profile picker");
    let row = hit(&l, ButtonId::Desktop(DesktopCommand::NewProfile));
    assert!(row.x >= picker.x - 278.0 && row.y >= 0.0, "menu anchored to the ellipsis");
    assert!(l.escape(), "Esc closes the profile menu");
    assert!(l.library.menu.is_none());
    assert!(l.escape(), "Esc returns from profile detail to the feed");
    assert_eq!(l.route, Route::Home);
    assert!(l.desktop_feed);
    assert!(!l.escape(), "nothing left to close on the feed");
}

#[test]
fn escape_returns_regular_routes_home_and_closes_log_first() {
    let size = [914, 411];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    for (button, route) in [
        (ButtonId::OpenMods, Route::Mods),
        (ButtonId::OpenSkins, Route::Skins),
        (ButtonId::OpenSettings, Route::Settings),
        (ButtonId::OpenAccountSwitcher, Route::AccountSwitcher),
    ] {
        click_button(&mut l, size, button);
        assert_eq!(l.route, route);
        assert!(l.escape());
        assert_eq!(l.route, Route::Home);
    }
    click_button(&mut l, size, ButtonId::OpenLog);
    assert!(shown(&l, size).contains(&ButtonId::CloseLog));
    assert!(l.escape());
    assert!(!shown(&l, size).contains(&ButtonId::CloseLog));
    assert_eq!(l.route, Route::Home);
    assert!(!l.escape());
}

#[test]
fn vanilla_imported_offers_packs_and_shaders_but_not_mods() {
    let size = [914, 411];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    open_content_view(&mut l, size);
    click_button(
        &mut l,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Imported),
    );
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::ImportFile(ImportKind::ResourcePack)));
    assert!(ids.contains(&ButtonId::ImportFile(ImportKind::ShaderPack)));
    assert!(!ids.contains(&ButtonId::ImportFile(ImportKind::Mod)));
    assert_hits_fit_without_overlap(&l, size, "vanilla imported");
}

/// Profiles > Packs, Profiles > Shaders and Settings > Files fit the PC page; Android-only
/// Native Build and Import Touch Layout are absent.
#[test]
fn desktop_pack_shader_and_file_pages_fit_without_overlap() {
    let root = tempfile::tempdir().unwrap();
    let packs = root.path().join("resourcepacks");
    let shaders = root.path().join("profiles/profile-1/shaderpacks");
    std::fs::create_dir_all(&packs).unwrap();
    std::fs::create_dir_all(&shaders).unwrap();
    for i in 0..12 {
        std::fs::write(packs.join(format!("pack-{i}.zip")), []).unwrap();
        std::fs::write(shaders.join(format!("glow-{i}.hshader")), []).unwrap();
    }
    let size = [1024, 576];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    l.pack_root = Some(root.path().to_owned());
    l.set_desktop(true);
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(
        &mut l,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Packs),
    );
    assert_eq!(l.profile_pack_files.len(), 12);
    assert_hits_fit_without_overlap(&l, size, "desktop packs");
    click_button(
        &mut l,
        size,
        ButtonId::SelectProfileContent(ProfileContent::Shaders),
    );
    assert_hits_fit_without_overlap(&l, size, "desktop shaders");

    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(
        &mut l,
        size,
        ButtonId::SelectSettingsTab(SettingsTab::Files),
    );
    assert_hits_fit_without_overlap(&l, size, "desktop settings files");
    let ids: Vec<_> = with_ui(size, (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui))
            .into_iter()
            .map(|h| h.id)
            .collect()
    });
    assert!(ids.contains(&ButtonId::ImportFile(ImportKind::ResourcePack)));
    assert!(
        !ids.contains(&ButtonId::ImportFile(ImportKind::NativeBundle)),
        "no Native Build row on a PC"
    );
    assert!(
        !ids.contains(&ButtonId::ImportFile(ImportKind::TouchLayout)),
        "no Import Touch Layout row on a PC"
    );
}

#[cfg(not(target_os = "android"))]
#[test]
fn shader_empty_labels_name_shader_packs() {
    assert_eq!(
        super::mods::empty_pack_installed_label(ProfileContent::Shaders),
        "No shader packs installed."
    );
    assert_eq!(
        super::mods::empty_pack_installed_label(ProfileContent::Packs),
        "No packs installed."
    );
    assert_eq!(
        super::mods::empty_pack_installed_label(ProfileContent::Mods),
        "No packs installed."
    );

    assert_eq!(
        super::mods::empty_pack_matched_label(ProfileContent::Shaders),
        "No shader packs matched."
    );
    assert_eq!(
        super::mods::empty_pack_matched_label(ProfileContent::Packs),
        "No packs matched."
    );
    assert_eq!(
        super::mods::empty_pack_matched_label(ProfileContent::Mods),
        "No packs matched."
    );
}

#[test]
fn desktop_game_settings_hides_android_refresh_rate() {
    let size = [1024, 576];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::SelectSettingsTab(SettingsTab::Game));
    let ids = |l: &MobileLauncher| -> Vec<ButtonId> {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .into_iter()
                .map(|h| h.id)
                .collect()
        })
    };
    // The value rows sit below the switches: scroll to each.
    assert!(reveal_setting(&mut l, size, ButtonId::ToggleGameOption(6)));
    assert!(reveal_setting(&mut l, size, ButtonId::ToggleGameOption(7)));

    l.set_desktop(true);
    assert_hits_fit_without_overlap(&l, size, "desktop settings game");
    // One layout first: it sets the desktop list's scroll range, then scroll to its end.
    l.scroll(0.0, -10_000.0);
    ids(&l);
    l.scroll(0.0, -10_000.0);
    let desktop_ids = ids(&l);
    assert!(desktop_ids.contains(&ButtonId::ToggleGameOption(6)));
    assert!(
        !desktop_ids.contains(&ButtonId::ToggleGameOption(7)),
        "Android Refresh Rate row must stay hidden on desktop"
    );
}

#[test]
fn desktop_copy_avoids_phone_and_android_wording() {
    assert!(super::settings::game_option_description(2, true).contains("one-click"));
    assert!(!super::settings::game_option_description(2, true).contains("tap"));
    assert!(super::settings::game_option_description(2, false).contains("one-tap"));

    assert!(!super::settings::game_option_description(6, true).contains("battery"));
    assert!(super::settings::game_option_description(6, false).contains("battery"));

    assert_eq!(
        super::settings::diagnostics_status_for(&Ok("diag.zip".into()), true),
        ("Saved diag.zip".into(), true)
    );
    assert_eq!(
        super::settings::diagnostics_status_for(&Ok("diag.zip".into()), false),
        ("Shared diag.zip".into(), true)
    );

    assert!(!super::updates::no_release_message(true).contains("Android"));
    assert!(super::updates::no_release_message(false).contains("Android"));
}

#[test]
fn profiles_tab_bar_keeps_active_tools_visible_on_shrink_and_avoids_squished_selector() {
    let profiles: Vec<Profile> = std::iter::once(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: VANILLA.into(),
        name: "Vanilla".into(),
        description: String::new(),
        mods: 0,
        size: 0,
        worlds: 0,
        state: ProfileState::Installed,
    })
    .chain((1..=5).map(|n| Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: format!("profile-{n}"),
        name: format!("Profile {n}"),
        description: String::new(),
        mods: 0,
        size: 0,
        worlds: 0,
        state: ProfileState::Installed,
    }))
    .collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        selected_profile: "profile-5".into(),
        ..StubBackend::default()
    }));
    l.set_desktop(true);

    let wide = [1400, 720];
    click_button(&mut l, wide, ButtonId::OpenMods);
    shown(&l, wide);

    let narrow = [819, 460];
    assert_hits_fit_without_overlap(&l, narrow, "desktop profiles shrunk");
    let hits = with_ui(narrow, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
    let del = hits
        .iter()
        .find(|h| h.id == ButtonId::DeleteTabProfile)
        .expect("active profile Delete button must remain visible when shrunk");
    assert!(
        del.w >= 29.0,
        "Delete button should not be clipped off after window shrink (got w={})",
        del.w
    );

    let tab = |kind| hits.iter().find(|h| h.id == ButtonId::SelectProfileContent(kind)).unwrap();
    let first = tab(ProfileContent::Packs);
    let last = tab(ProfileContent::Imported);
    assert!(
        last.x + last.w - first.x >= 170.0,
        "content selector should wrap to full width"
    );
}

#[test]
fn desktop_density_tracks_the_display_without_magnifying_wide_windows() {
    assert_eq!(super::desktop_density(1280, 720, 1.0), 1.0);
    assert_eq!(super::desktop_density(1920, 1080, 1.25), 1.25);
    assert_eq!(super::desktop_density(3840, 2160, 2.0), 2.0);
    assert_eq!(super::desktop_density(1024, 576, 2.0), 1.0);
}

#[test]
fn desktop_drag_rotates_skin_and_scrolls_cape_strip_and_profile_tabs() {
    let profiles: Vec<Profile> = std::iter::once(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: VANILLA.into(),
        name: "Vanilla".into(),
        description: String::new(),
        mods: 0,
        size: 0,
        worlds: 0,
        state: ProfileState::Installed,
    })
    .chain((1..=20).map(|n| Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: format!("profile-{n}"),
        name: format!("Long Profile Name {n}"),
        description: String::new(),
        mods: 0,
        size: 0,
        worlds: 0,
        state: ProfileState::Installed,
    }))
    .collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Microsoft {
            name: "Player".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        capes: (0..12)
            .map(|n| Cape {
                id: format!("cape-{n}"),
                name: format!("Cape {n}"),
                url: None,
                active: false,
            })
            .collect(),
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    let size = [1280, 720];

    click_button(&mut l, size, ButtonId::OpenSkins);
    shown(&l, size);
    let (sx, sy, sw, sh) = l.skin_drag_bounds.get().unwrap();
    let yaw0 = l.skin_yaw;
    let pitch0 = l.skin_pitch;
    l.drag_from((sx + sw * 0.5, sy + sh * 0.5));
    l.scroll(60.0, 20.0);
    assert!(l.skin_yaw > yaw0);
    assert!(l.skin_pitch > pitch0);

    let ((cx, cy, cw, ch), cape_max) = l.cape_strip_bounds.get().unwrap();
    assert!(cape_max > 0.0);
    let yaw1 = l.skin_yaw;
    l.drag_from((cx + cw * 0.5, cy + ch * 0.5));
    l.scroll(-80.0, 0.0);
    assert!(l.cape_scroll.get() > 0.0);
    assert_eq!(l.skin_yaw, yaw1);

    click_button(&mut l, size, ButtonId::OpenMods);
    let tab_pt = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let tab = hits
            .iter()
            .find(|h| h.id == ButtonId::ModManagerPickProfile(0))
            .unwrap();
        (tab.x + tab.w * 0.5, tab.y + tab.h * 0.5)
    });
    assert!(l.scroll_max.get() > 0);
    l.drag_from(tab_pt);
    l.scroll(-80.0, 0.0);
    assert!(l.tab_scroll.get() > 0.0);
}

#[test]
fn desktop_pagination_shows_prev_next_arrows_and_wheel_pages_accounts() {
    let info = |i: usize| ModInfo {
        id: format!("mod-{i}"),
        name: format!("Mod {i}"),
        description: String::new(),
        version: "1.0.0".into(),
        size: 1_000,
    };
    let mut profiles = StubBackend::default().profiles;
    profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "Pack".into(),
        description: String::new(),
        mods: 25,
        size: 1_000_000,
        worlds: 0,
        state: ProfileState::Installed,
    });
    let accounts: Vec<Account> = (0..20)
        .map(|i| Account::Offline {
            name: format!("Player{i}"),
        })
        .collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts,
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        selected_profile: "pack".into(),
        mods: (100..125)
            .map(|i| ProfileMod {
                info: info(i),
                enabled: true,
                local: false,
                builtin: false,
            })
            .collect(),
        search: ModSearch::Done((0..25).map(info).collect()),
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    let size = [1280, 720];

    click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
    let account_ids = |l: &MobileLauncher| -> Vec<usize> {
        shown(l, size)
            .into_iter()
            .filter_map(|id| match id {
                ButtonId::RemoveAccount(i) => Some(i),
                _ => None,
            })
            .collect()
    };
    let first_page = account_ids(&l);
    assert!(!first_page.is_empty());
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::AccountsNext));
    assert!(!ids.contains(&ButtonId::AccountsPrev));
    assert_hits_fit_without_overlap(&l, size, "desktop accounts page 0");

    let list_top = l.account_list_top.get().unwrap();
    l.wheel((640.0, 20.0), -40.0);
    assert_eq!(account_ids(&l), first_page);
    l.wheel((640.0, list_top + 20.0), -40.0);
    assert_ne!(account_ids(&l), first_page);
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::AccountsPrev));
    assert_hits_fit_without_overlap(&l, size, "desktop accounts page 1");
    while shown(&l, size).contains(&ButtonId::AccountsNext) {
        click_button(&mut l, size, ButtonId::AccountsNext);
    }
    assert!(shown(&l, size).contains(&ButtonId::AccountsPrev));
    l.wheel((640.0, list_top + 20.0), -40.0);
    assert!(!shown(&l, size).contains(&ButtonId::AccountsNext));
    while shown(&l, size).contains(&ButtonId::AccountsPrev) {
        l.wheel((640.0, list_top + 20.0), 40.0);
    }
    assert_eq!(account_ids(&l), first_page);

    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::ProfileModsNext) && ids.contains(&ButtonId::RegistryModsNext));
    assert!(
        !ids.contains(&ButtonId::ProfileModsPrev) && !ids.contains(&ButtonId::RegistryModsPrev)
    );
    assert_hits_fit_without_overlap(&l, size, "desktop mods page 0");

    click_button(&mut l, size, ButtonId::ProfileModsNext);
    click_button(&mut l, size, ButtonId::RegistryModsNext);
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::ProfileModsPrev) && ids.contains(&ButtonId::RegistryModsPrev));
    assert_hits_fit_without_overlap(&l, size, "desktop mods page 1");
    click_button(&mut l, size, ButtonId::ProfileModsPrev);
    click_button(&mut l, size, ButtonId::RegistryModsPrev);
    let ids = shown(&l, size);
    assert!(
        !ids.contains(&ButtonId::ProfileModsPrev) && !ids.contains(&ButtonId::RegistryModsPrev)
    );
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_pack_and_shader_panes_align_with_mods_headings() {
    assert_eq!(
        super::mods::pack_pane_headings(ProfileContent::Packs),
        ("Resource Packs", "Pack Catalogue")
    );
    assert_eq!(
        super::mods::pack_pane_headings(ProfileContent::Shaders),
        ("Shader Packs", "Shader Catalogue")
    );

    let mut profiles = StubBackend::default().profiles;
    profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "Pack".into(),
        description: String::new(),
        mods: 0,
        size: 0,
        worlds: 0,
        state: ProfileState::Installed,
    });
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        selected_profile: "pack".into(),
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    click_button(&mut l, [1280, 720], ButtonId::OpenMods);

    for size in [[1280, 720], [1024, 576]] {
        click_button(
            &mut l,
            size,
            ButtonId::SelectProfileContent(ProfileContent::Mods),
        );
        let (mod_import, mod_search_y) = with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let imp = *hits
                .iter()
                .find(|h| h.id == ButtonId::ImportFile(ImportKind::Mod))
                .unwrap();
            let search = hits
                .iter()
                .find(|h| h.id == ButtonId::FocusModSearch)
                .unwrap();
            (imp, search.y)
        });

        for (content, kind, tag) in [
            (
                ProfileContent::Packs,
                ImportKind::ResourcePack,
                "desktop packs headings",
            ),
            (
                ProfileContent::Shaders,
                ImportKind::ShaderPack,
                "desktop shaders headings",
            ),
        ] {
            click_button(&mut l, size, ButtonId::SelectProfileContent(content));
            assert_hits_fit_without_overlap(&l, size, tag);
            let (imp, search) = with_ui(size, (0.0, 0.0), |ui| {
                let hits = l.layout(&mut Canvas::Hit(ui));
                (
                    *hits
                        .iter()
                        .find(|h| h.id == ButtonId::ImportFile(kind))
                        .unwrap(),
                    *hits
                        .iter()
                        .find(|h| h.id == ButtonId::FocusModSearch)
                        .unwrap(),
                )
            });
            assert_eq!(imp.x, mod_import.x);
            assert_eq!(imp.y, mod_import.y);
            assert_eq!(search.y, mod_search_y);
            // The narrower window stacks the catalogue under the installed list.
            if size[0] >= 1280 {
                assert!(imp.x + imp.w < search.x && imp.y < search.y + search.h && search.y < imp.y + imp.h);
            } else {
                assert!(imp.y + imp.h < search.y && search.x < imp.x);
            }
        }
    }
}

#[test]
fn desktop_settings_column_centers_within_704_dp() {
    assert_eq!(super::settings::column(220.0, 780.0), (258.0, 704.0));
    assert_eq!(super::settings::column(220.0, 852.0), (294.0, 704.0));
    assert_eq!(super::settings::column(220.0, 600.0), (232.0, 576.0));

    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    click_button(&mut l, [1280, 720], ButtonId::OpenSettings);

    for size in [[1024, 576], [1280, 720], [1920, 1009]] {
        assert_hits_fit_without_overlap(&l, size, "desktop settings column");
        let (tab_x, col_x) = with_ui(size, (0.0, 0.0), |ui| {
            let (fx, _, fw, _) = super::shell::Desktop::new(ui.w, ui.h, false).page();
            let (col_x, _) = super::settings::column(fx, fw);
            let hits = l.layout(&mut Canvas::Hit(ui));
            let tab = hits
                .iter()
                .find(|h| h.id == ButtonId::SelectSettingsTab(SettingsTab::Launcher))
                .unwrap();
            (tab.x, col_x)
        });
        assert_eq!(tab_x, col_x);
    }
}

#[test]
fn home_log_scrollbar_thumb_tracks_bottom_anchored_scroll() {
    use super::home::log_scrollbar_thumb;
    assert_eq!(log_scrollbar_thumb(100.0, 120.0, 120.0, 0.0), None);
    assert_eq!(log_scrollbar_thumb(100.0, 20.0, 200.0, 0.0), None);

    let (y_bottom, h_bottom) = log_scrollbar_thumb(100.0, 120.0, 240.0, 0.0).unwrap();
    assert_eq!(h_bottom, 60.0);
    assert_eq!(y_bottom, 160.0);

    let (y_mid, h_mid) = log_scrollbar_thumb(100.0, 120.0, 240.0, 60.0).unwrap();
    assert_eq!(h_mid, 60.0);
    assert_eq!(y_mid, 130.0);

    let (y_top, h_top) = log_scrollbar_thumb(100.0, 120.0, 240.0, 120.0).unwrap();
    assert_eq!(h_top, 60.0);
    assert_eq!(y_top, 100.0);

    let (y_tiny, h_tiny) = log_scrollbar_thumb(50.0, 100.0, 4_000.0, 0.0).unwrap();
    assert_eq!(h_tiny, 20.0);
    assert_eq!(y_tiny, 130.0);
}

#[test]
fn desktop_cursor_kind_distinguishes_text_inputs_buttons_and_empty_space() {
    use super::CursorKind;
    let info = |i: usize| ModInfo {
        id: format!("mod-{i}"),
        name: format!("Mod {i}"),
        description: String::new(),
        version: "1.0.0".into(),
        size: 1_000,
    };
    let mut profiles = StubBackend::default().profiles;
    profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "Pack".into(),
        description: String::new(),
        mods: 15,
        size: 1_000_000,
        worlds: 0,
        state: ProfileState::Installed,
    });
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        selected_profile: "pack".into(),
        mods: (100..115)
            .map(|i| ProfileMod {
                info: info(i),
                enabled: true,
                local: false,
                builtin: false,
            })
            .collect(),
        search: ModSearch::Done((0..15).map(info).collect()),
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    let size = [1280, 720];

    assert_eq!(
        with_ui(size, (2.0, 2.0), |ui| l.cursor_kind(ui)),
        CursorKind::Default
    );
    click_button(&mut l, size, ButtonId::OpenLog);
    click_button(&mut l, size, ButtonId::ToggleLogSearch);
    let log_search_pt = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let h = hits
            .iter()
            .find(|h| h.id == ButtonId::FocusLogSearch)
            .unwrap();
        (h.x + h.w * 0.5, h.y + h.h * 0.5)
    });
    assert_eq!(
        with_ui(size, log_search_pt, |ui| l.cursor_kind(ui)),
        CursorKind::Text
    );

    click_button(&mut l, size, ButtonId::CloseLog);
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    let (search_pt, row_pt, next_pt) = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let search = hits
            .iter()
            .find(|h| h.id == ButtonId::FocusModSearch)
            .unwrap();
        let row = hits
            .iter()
            .find(|h| h.id == ButtonId::OpenRegistryModDetails(0))
            .unwrap();
        let next = hits
            .iter()
            .find(|h| h.id == ButtonId::RegistryModsNext)
            .unwrap();
        (
            (search.x + search.w * 0.5, search.y + search.h * 0.5),
            (row.x + row.w * 0.5, row.y + row.h * 0.5),
            (next.x + next.w * 0.5, next.y + next.h * 0.5),
        )
    });
    assert_eq!(
        with_ui(size, search_pt, |ui| l.cursor_kind(ui)),
        CursorKind::Text
    );
    assert_eq!(
        with_ui(size, row_pt, |ui| l.cursor_kind(ui)),
        CursorKind::Pointer
    );
    assert_eq!(
        with_ui(size, next_pt, |ui| l.cursor_kind(ui)),
        CursorKind::Pointer
    );
    assert!(with_ui(size, next_pt, |ui| l.hovering(ui)));

    click_button(&mut l, size, ButtonId::OpenSettings);
    let args_pt = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let args = hits
            .iter()
            .find(|h| h.id == ButtonId::FocusGameArgs)
            .unwrap();
        (args.x + args.w * 0.5, args.y + args.h * 0.5)
    });
    assert_eq!(
        with_ui(size, args_pt, |ui| l.cursor_kind(ui)),
        CursorKind::Text
    );
}

#[test]
fn desktop_shell_polish_hides_quit_adds_accounts_back_and_escapes_args_and_auth() {
    let mut mobile = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    let mobile_size = [914, 411];
    click_button(&mut mobile, mobile_size, ButtonId::OpenSettings);
    shown(&mobile, mobile_size);
    mobile.scroll(0.0, -10_000.0);
    assert!(shown(&mobile, mobile_size).contains(&ButtonId::Quit));

    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Microsoft {
            name: "Player".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    let size = [1280, 720];

    click_button(&mut l, size, ButtonId::OpenSettings);
    shown(&l, size);
    l.scroll(0.0, -10_000.0);
    let ids = shown(&l, size);
    assert!(!ids.contains(&ButtonId::Quit));
    assert!(ids.contains(&ButtonId::ExportDiagnostics));

    click_button(&mut l, size, ButtonId::FocusGameArgs);
    assert!(l.game_args_focused);
    assert!(l.escape());
    assert!(!l.game_args_focused);

    click_button(&mut l, size, ButtonId::OpenSkins);
    for s in [[1024, 576], [1280, 720]] {
        assert_hits_fit_without_overlap(&l, s, "desktop skins drop hint");
    }

    click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
    assert_hits_fit_without_overlap(&l, size, "desktop accounts back");
    let back_hit = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        *hits
            .iter()
            .find(|h| h.id == ButtonId::SettingsBack)
            .unwrap()
    });
    with_ui(
        size,
        (back_hit.x + back_hit.w * 0.5, back_hit.y + back_hit.h * 0.5),
        |ui| {
            l.click(ui);
        },
    );
    assert_eq!(l.route, Route::Skins);

    click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
    click_button(&mut l, size, ButtonId::AddAccount);
    assert!(l.adding_account);
    click_button(&mut l, size, ButtonId::OpenOfflineEntry);
    assert_eq!(l.auth_form, Some(super::AuthForm::Offline));
    assert!(l.escape());
    assert!(l.auth_form.is_none());
    assert!(l.adding_account);
    assert!(l.escape());
    assert!(!l.adding_account);
    assert_eq!(l.route, Route::AccountSwitcher);
    assert!(l.escape());
    assert_eq!(l.route, Route::Skins);
    assert!(l.escape());
    assert!(l.desktop_feed);
    assert!(!l.escape());
    assert_eq!(l.route, Route::Home);
}

#[test]
fn launcher_themes_match_preview_and_back_restores_the_previous_page() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Alex".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    assert_eq!(l.theme, 0);
    l.handle_button(ButtonId::OpenSkins);
    l.handle_button(ButtonId::OpenSettings);
    for (i, rgb) in [0xbb9aff, 0x1ed760, 0x6fc5ff, 0xff90bd, 0xffbd60, 0xff7369]
        .into_iter()
        .enumerate()
    {
        click_button(&mut l, [390, 844], ButtonId::SelectTheme(i));
        shown(&l, [390, 844]);
        assert_eq!(
            super::palette::accent(),
            crate::ui_theme::color::hex(rgb, 255)
        );
    }
    l.handle_button(ButtonId::SelectTheme(999));
    assert_eq!(l.theme, 5);
    // The phone's Settings header is a 44 dp back circle, which returns to the previous page.
    let back = with_ui([390, 844], (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui))
            .into_iter()
            .find(|h| h.id == ButtonId::SettingsBack)
            .expect("Settings has a back circle")
    });
    assert_eq!((back.w, back.h), (44.0, 44.0));
    click_button(&mut l, [390, 844], ButtonId::SettingsBack);
    assert_eq!(l.route, Route::Skins);
    l.handle_button(ButtonId::OpenSettings);
    assert!(l.escape());
    assert_eq!(l.route, Route::Skins);
}

#[test]
fn desktop_history_restores_the_feed_and_drops_forward_pages_on_a_new_path() {
    let size = [1024, 576];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Alex".into() }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    click_button(&mut l, size, ButtonId::GoHome);
    click_button(&mut l, size, ButtonId::OpenSettings);
    assert!(shown(&l, size).contains(&ButtonId::PlaySelected));
    assert_hits_fit_without_overlap(&l, size, "settings with mini bar");
    assert!(l.escape());
    assert!(shown(&l, size).contains(&ButtonId::DesktopHistory(true)));
    assert!(l.desktop_feed && l.route == Route::Home);
    click_button(&mut l, size, ButtonId::DesktopHistory(false));
    assert!(!l.desktop_feed && l.route == Route::Home);
    click_button(&mut l, size, ButtonId::DesktopHistory(true));
    assert!(l.desktop_feed && l.route == Route::Home);
    click_button(&mut l, size, ButtonId::OpenSkins);
    assert!(!shown(&l, size).contains(&ButtonId::DesktopHistory(true)));
    assert_hits_fit_without_overlap(&l, size, "skins with mini bar");
}

#[test]
fn desktop_home_paints_and_keeps_controls_inside_scaled_windows() {
    for [w, h] in [
        [819, 460],
        [1024, 576],
        [1280, 720],
        [1920, 1080],
        [3440, 1440],
        [3840, 2160],
    ] {
        let mut l = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Alex".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            ..StubBackend::default()
        }));
        l.set_desktop(true);
        let scale = super::desktop_density(w, h, if w >= 3000 { 2.0 } else { 1.0 });
        let size = [
            (w as f32 / scale).round() as u32,
            (h as f32 / scale).round() as u32,
        ];
        assert_hits_fit_without_overlap(&l, size, "desktop home at display scale");
        with_ui(size, (0.0, 0.0), |ui| {
            l.draw(ui);
            let hits = l.layout(&mut Canvas::Hit(ui));
            assert!(hits.iter().any(|r| r.id == ButtonId::PlaySelected));
            assert!(hits.iter().any(|r| r.id == ButtonId::OpenLog));
            assert_eq!(
                hits.iter().any(|r| r.id == ButtonId::ReleaseNotes),
                w >= 1024
            );
        });
        click_button(&mut l, size, ButtonId::OpenLog);
        assert_hits_fit_without_overlap(&l, size, "desktop log");
        assert!(!shown(&l, size).contains(&ButtonId::PlaySelected));
        click_button(&mut l, size, ButtonId::CloseLog);
        click_button(&mut l, size, ButtonId::SearchLibrary);
        assert!(l.wants_text());
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let mut fields = hits.iter().filter(|h| h.id == ButtonId::FocusModSearch);
            assert!(fields.next().unwrap().y < super::shell::HEADER);
            assert!(fields.next().is_none(), "duplicate search field");
        });
        assert_hits_fit_without_overlap(&l, size, "desktop search header");
        assert!(l.escape());
        assert_eq!(l.route, Route::Mods);
        assert!(l.escape());
        assert_eq!(l.route, Route::Home);
    }
}

#[test]
fn recent_profile_back_and_desktop_discover_close() {
    for size in [[390, 844], [914, 411]] {
        let mut launcher = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Alex".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            ..StubBackend::default()
        }));
        assert_hits_fit_without_overlap(&launcher, size, "mobile recent profiles");
        click_button(&mut launcher, size, ButtonId::SelectProfile(0));
        assert_eq!(launcher.route, Route::Home);
        assert!(launcher.profile_detail);
        assert_hits_fit_without_overlap(&launcher, size, "mobile profile detail");
        assert!(launcher.escape());
        assert_eq!(launcher.route, Route::Home);
        assert!(!launcher.profile_detail);
        assert_hits_fit_without_overlap(&launcher, size, "mobile home after back");
    }
    for size in [[1024, 576], [1275, 720], [1600, 900]] {
        let mut launcher = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Alex".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            ..StubBackend::default()
        }));
        launcher.set_desktop(true);
        // The detail's "Add content" opens the profile's current content kind (Packs by default).
        let content = launcher.profile_content;
        click_button(&mut launcher, size, ButtonId::Discover(content));
        assert_eq!(launcher.route, Route::Mods);
        assert!(launcher.catalog_open);
        assert_hits_fit_without_overlap(&launcher, size, "desktop discover dialog");
        click_button(&mut launcher, size, ButtonId::GoHome);
        assert_eq!(launcher.route, Route::Home);
        assert!(!launcher.catalog_open);
        assert_hits_fit_without_overlap(&launcher, size, "desktop home after discover");
    }
}

#[test]
fn profiles_page_lists_filters_and_rows_and_a_row_opens_detail() {
    let mut profiles = StubBackend::default().profiles;
    for n in 1..=3 {
        profiles.push(Profile {
            game: crate::launcher_backend::engines::MAIN.into(),
            id: format!("pack-{n}"),
            name: format!("Pack {n}"),
            description: String::new(),
            mods: n,
            size: 1_000_000,
            worlds: 0,
            state: ProfileState::Installed,
        });
    }
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Steve".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        ..StubBackend::default()
    }));
    let size = [384, 856];
    l.set_safe_insets(SafeInsets {
        top: 24.0,
        bottom: 34.0,
        ..SafeInsets::default()
    });
    click_button(&mut l, size, ButtonId::OpenMods);
    assert_eq!(l.route, Route::Mods);
    let ids = shown(&l, size);
    for i in 0..4 {
        assert!(ids.contains(&ButtonId::FilterProfiles(i)), "filter {i}");
    }
    assert!(ids.contains(&ButtonId::SelectProfile(2)));
    // The header's circles: search and a new profile. The old tab strip is gone.
    assert!(ids.contains(&ButtonId::ToggleProfileSearch) && ids.contains(&ButtonId::OpenNewProfile));
    assert!(!ids.contains(&ButtonId::RenameTabProfile));
    assert_hits_fit_without_overlap(&l, size, "profiles list");

    // A filter narrows the rows: Vanilla alone.
    click_button(&mut l, size, ButtonId::FilterProfiles(3));
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::SelectProfile(0)) && !ids.contains(&ButtonId::SelectProfile(1)));
    click_button(&mut l, size, ButtonId::FilterProfiles(0));

    // A row selects the profile and opens its Detail, with a back circle in the top bar's place.
    click_button(&mut l, size, ButtonId::SelectProfile(2));
    assert_eq!(l.backend().selected_profile(), "pack-2");
    assert!(l.profile_detail && l.route == Route::Home);
    assert_hits_fit_without_overlap(&l, size, "profile detail from the list");
    let back = with_ui(size, (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui))
            .iter()
            .find(|h| h.id == ButtonId::OpenMods && h.y < 100.0)
            .map(|h| (h.x, h.w, h.h))
    });
    let (bx, bw, bh) = back.expect("a back circle above the dock");
    assert!(bx >= 0.0 && bw >= 44.0 && bh >= 44.0);

    // Android Back returns to the list, not Home.
    assert!(l.escape());
    assert_eq!(l.route, Route::Mods);
    assert!(!l.profile_detail);
    assert!(shown(&l, size).contains(&ButtonId::SelectProfile(2)));
}

#[test]
fn detail_add_content_reaches_the_content_view_tools() {
    let mut profiles = StubBackend::default().profiles;
    profiles.push(Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: "pack".into(),
        name: "Pack".into(),
        description: String::new(),
        mods: 1,
        size: 1_000_000,
        worlds: 0,
        state: ProfileState::Installed,
    });
    for size in [[384, 856], [914, 411], [856, 384]] {
        let mut l = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Steve".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            profiles: profiles.clone(),
            selected_profile: "pack".into(),
            ..StubBackend::default()
        }));
        click_button(&mut l, size, ButtonId::OpenMods);
        click_button(&mut l, size, ButtonId::SelectProfile(1));
        assert!(l.profile_detail, "{size:?}");
        let content = l.profile_content;
        click_button(&mut l, size, ButtonId::Discover(content));
        click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
        // Rename, delete, files and the catalogue search live in the content view only.
        let ids = shown(&l, size);
        for id in [
            ButtonId::RenameTabProfile,
            ButtonId::DeleteTabProfile,
            ButtonId::ImportFile(ImportKind::Mod),
            ButtonId::FocusModSearch,
        ] {
            assert!(ids.contains(&id), "{size:?}: {id:?}");
        }
        assert_hits_fit_without_overlap(&l, size, "content view from Detail");
        // The dock's Profiles is the list again.
        click_button(&mut l, size, ButtonId::OpenMods);
        assert!(!shown(&l, size).contains(&ButtonId::RenameTabProfile), "{size:?}");
        assert!(shown(&l, size).contains(&ButtonId::FilterProfiles(0)), "{size:?}");
    }
}

#[test]
fn android_portrait_uses_reported_top_without_losing_the_cutout_or_fallback() {
    let no_insets = SafeInsets::default();
    let bars = SafeInsets { top: 31.0, bottom: 17.0, ..no_insets };
    let measured = SafeInsets::android_window(411.0, 914.0, bars, false);
    assert_eq!((measured.top, measured.bottom), (31.0, 17.0));
    let immersive = SafeInsets { bottom: 0.0, ..bars };
    assert_eq!(SafeInsets::android_window(411.0, 914.0, immersive, false).bottom, 10.0);
    let mandatory_gesture = SafeInsets { bottom: 24.0, ..bars };
    assert_eq!(SafeInsets::android_window(411.0, 914.0, mandatory_gesture, false).bottom, 24.0);
    let three_button = SafeInsets { bottom: 48.0, ..bars };
    assert_eq!(SafeInsets::android_window(411.0, 914.0, three_button, false).bottom, 48.0);
    assert_eq!(SafeInsets::android_window(411.0, 914.0, no_insets, false).bottom, 34.0);
    assert_eq!(SafeInsets::android_window(411.0, 884.0, no_insets, true).bottom, 10.0);
    let deep_cutout = SafeInsets { top: 80.0, ..bars };
    assert_eq!(SafeInsets::android_window(411.0, 914.0, deep_cutout, false).top, 80.0);
    assert_eq!(SafeInsets::android_window(411.0, 914.0, no_insets, false).top, 68.0);
    assert_eq!(SafeInsets::android_window(411.0, 884.0, no_insets, true).top, 28.0);
    assert_eq!(
        SafeInsets::android_window(914.0, 411.0, no_insets, false),
        SafeInsets::minimum(914.0, 411.0)
    );
}

#[test]
fn minimum_launcher_insets_follow_phone_orientation_and_tablet_size() {
    for (size, expected) in [
        (
            [420.0, 912.0],
            SafeInsets {
                top: 68.0,
                bottom: 34.0,
                left: 0.0,
                right: 0.0,
            },
        ),
        (
            [390.0, 844.0],
            SafeInsets {
                top: 59.0,
                bottom: 34.0,
                left: 0.0,
                right: 0.0,
            },
        ),
        (
            [912.0, 420.0],
            SafeInsets {
                top: 20.0,
                bottom: 29.0,
                left: 68.0,
                right: 68.0,
            },
        ),
        (
            [1194.0, 834.0],
            SafeInsets {
                top: 24.0,
                bottom: 20.0,
                left: 0.0,
                right: 0.0,
            },
        ),
        (
            [834.0, 1194.0],
            SafeInsets {
                top: 24.0,
                bottom: 20.0,
                left: 0.0,
                right: 0.0,
            },
        ),
    ] {
        assert_eq!(SafeInsets::minimum(size[0], size[1]), expected, "{size:?}");
    }
}

#[test]
fn android_discover_mods_rail_preserves_every_project_and_exact_details() {
    let size = [416, 924];
    let mods = (0..22).map(|i| ModInfo {
        id: format!("fixture-{i}"),
        name: format!("Fixture {i}"),
        description: String::new(),
        version: "1".into(),
        size: 0,
    }).collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Alex".into() }],
        active: Some(0),
        setup: Setup::Ready,
        search: ModSearch::Done(mods),
        ..StubBackend::default()
    }));
    l.test_android_add_sheet = true;
    l.set_safe_insets(SafeInsets::minimum(416.0, 924.0));
    l.handle_button(ButtonId::FeedFilter(Some(ProfileContent::Mods)));
    let shown_start = shown(&l, size);
    assert!(shown_start.contains(&ButtonId::Discover(ProfileContent::Mods)));
    assert!(shown_start.contains(&ButtonId::OpenRegistryModDetails(0)));
    assert!(!shown_start.contains(&ButtonId::OpenRegistryModDetails(21)));
    let (base, groups) = super::home_genres::groups(ProfileContent::Mods);
    let slot = base + groups.len() - 1;
    let [x, y, _, _, _] = l.phone_shelves[slot].bounds.get().expect("More mods rail can swipe");
    l.drag_from((x + 8.0, y + 12.0));
    l.scroll(-10_000.0, 0.0);
    assert!(shown(&l, size).contains(&ButtonId::OpenRegistryModDetails(21)));
    assert_eq!(l.feed_scroll.get(), 0.0);
    l.drag_from((x + 8.0, y + 12.0));
    l.scroll(10_000.0, 0.0);
    let before = shown(&l, size);
    assert!(before.contains(&ButtonId::OpenRegistryModDetails(0)));
    click_button(&mut l, size, ButtonId::OpenRegistryModDetails(0));
    assert!(l.mod_details.is_some());
    assert!(l.escape());
    assert!(!l.legacy_mods && l.route == Route::Home);
    assert_eq!(l.feed_filter, Some(ProfileContent::Mods));
    assert_eq!(shown(&l, size), before);
}

#[test]
fn phone_home_filter_pills_change_and_reset_the_feed_with_safe_insets() {
    let size = [390, 844];
    let mut launcher = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Alex".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    }));
    launcher.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    assert_hits_fit_without_overlap(&launcher, size, "phone home filters");
    assert_eq!(launcher.feed_filter, None);
    click_button(
        &mut launcher,
        size,
        ButtonId::FeedFilter(Some(ProfileContent::Packs)),
    );
    assert_eq!(launcher.feed_filter, Some(ProfileContent::Packs));
    assert_hits_fit_without_overlap(&launcher, size, "phone packs feed");
    click_button(&mut launcher, size, ButtonId::FeedFilter(Some(ProfileContent::Packs)));
    assert_eq!(launcher.feed_filter, Some(ProfileContent::Packs), "active pill is idempotent");
    click_button(&mut launcher, size, ButtonId::FeedFilter(None));
    assert_eq!(launcher.feed_filter, None);
    assert_hits_fit_without_overlap(&launcher, size, "phone all feed");
}

#[test]
fn desktop_home_and_profile_navigation_fit_each_viewport() {
    for size in [[1024, 576], [1366, 800], [1920, 1080], [2560, 1440]] {
        let mut launcher = MobileLauncher::new(Box::new(StubBackend {
            accounts: vec![Account::Offline {
                name: "Alex".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            ..StubBackend::default()
        }));
        launcher.set_desktop(true);
        assert!(!launcher.desktop_feed, "desktop starts at profile detail");
        assert_hits_fit_without_overlap(&launcher, size, "desktop profile detail");
        click_button(&mut launcher, size, ButtonId::GoHome);
        assert!(launcher.desktop_feed);
        assert!(shown(&launcher, size).contains(&ButtonId::PlaySelected));
        assert_hits_fit_without_overlap(&launcher, size, "desktop discovery home");
        click_button(&mut launcher, size, ButtonId::SelectProfile(0));
        assert!(!launcher.desktop_feed);
        assert_eq!(launcher.route, Route::Home);
        assert_hits_fit_without_overlap(&launcher, size, "desktop selected profile");
    }
}

#[test]
fn android_announcement_sheet_owns_taps_and_preserves_home() {
    let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
    l.backend.sign_in_offline("Fixture").unwrap();
    l.test_android_add_sheet = true;
    l.motion.on.set(false); // A sheet takes no taps while it slides in.
    let size = [416, 924];
    l.set_safe_insets(SafeInsets::minimum(416.0, 924.0));
    let original = shown(&l, size);
    l.handle_button(ButtonId::OpenAnnouncementMenu);
    let visible = shown(&l, size);
    assert_eq!(visible.len(), 2);
    assert!(visible.contains(&ButtonId::ReleaseNotes));
    assert!(visible.contains(&ButtonId::PhoneUpdates(phone_updates::Command::Open)));
    let (x, y, w, _) = l.announcement_sheet_bounds.get().unwrap();
    with_ui(size, (x + w * 0.5, y + 44.0), |ui| assert!(l.click(ui).is_none()));
    assert!(l.announcement_menu_open, "header taps must be inert");
    l.drag_from((x + w * 0.5, y + 12.0));
    l.scroll(60.0, 3.0);
    l.scroll(0.0, 80.0);
    assert!(l.announcement_menu_open, "horizontal pull must not dismiss");
    l.drag_from((x + w * 0.5, y + 12.0));
    l.scroll(0.0, 50.0);
    assert_eq!(shown(&l, size), original);
    l.handle_button(ButtonId::OpenAnnouncementMenu);
    with_ui(size, (200.0, 450.0), |ui| assert!(l.click(ui).is_none()));
    assert_eq!(shown(&l, size), original);
    l.handle_button(ButtonId::OpenAnnouncementMenu);
    assert!(click_button(&mut l, size, ButtonId::PhoneUpdates(phone_updates::Command::Open)).is_none());
    assert!(l.phone_updates.is_open());
    assert!(l.escape());
    assert_eq!(shown(&l, size), original);
}

#[test]
fn mobile_announcement_details_only_open_a_link_on_explicit_selection() {
    let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
    l.backend.sign_in_offline("Fixture").unwrap();
    let size = [390, 844];
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    with_ui(size, (0.0, 0.0), |ui| {
        let mut hits = Vec::new();
        l.news_card(&mut Canvas::Hit(ui), &mut hits, 12.0, 100.0, 330.0, 240.0);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, ButtonId::OpenAnnouncementMenu);
    });
    assert!(l.handle_button(ButtonId::OpenAnnouncementMenu).is_none());
    assert!(l.announcement_menu_open);
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::ReleaseNotes));
    assert!(ids.contains(&ButtonId::CloseAnnouncementMenu));
    assert!(!ids.contains(&ButtonId::OpenAnnouncementMenu));
    assert!(l.escape());
    assert!(!l.announcement_menu_open);
    assert!(l.handle_button(ButtonId::OpenAnnouncementMenu).is_none());
    assert!(matches!(l.handle_button(ButtonId::ReleaseNotes), Some(Action::OpenUrl(url)) if url.ends_with("/releases/latest")));
    assert!(!l.announcement_menu_open);
}

#[test]
fn offline_qa_skin_png_previews_cancels_and_saves_only_the_chosen_slot() {
    use crate::launcher_backend::decode_picked_skin;

    let png = include_bytes!("offline_qa_sample_skin.png").to_vec();
    assert_eq!(decode_picked_skin(png.clone()).unwrap().skin.len(), 64 * 64 * 4);
    assert!(decode_picked_skin(png[..32].to_vec()).unwrap_err().contains("PNG"));
    assert!(decode_picked_skin(vec![0; 1024 * 1024 + 1]).unwrap_err().contains("big"));
    let transparent = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 64, 0, 0, 0, 64, 8, 6, 0, 0, 0, 170, 105, 113, 222, 0, 0, 0, 39, 73, 68, 65, 84, 120, 218, 237, 193, 1, 13, 0, 0, 0, 194, 160, 247, 79, 109, 14, 55, 160, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 119, 3, 64, 64, 0, 1, 175, 122, 14, 232, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130];
    assert!(decode_picked_skin(transparent).unwrap_err().contains("transparent"));

    for size in [[411, 914], [914, 411]] {
        let mut launcher = MobileLauncher::new_offline_qa();
        let owner = launcher.backend.account().unwrap();
        launcher.set_desktop(false);
        click_button(&mut launcher, size, ButtonId::OpenSkins);

        assert_eq!(click_button(&mut launcher, size, ButtonId::SkinSlot(1)), Some(Action::PickSkin));
        launcher.receive_offline_qa_skin();
        assert!(launcher.wardrobe_open && launcher.skin_pick.is_some());
        assert!(launcher.backend.skin_slots(&owner)[1].is_none());
        click_button(&mut launcher, size, ButtonId::CloseWardrobe);
        assert!(!launcher.wardrobe_open && launcher.skin_pick.is_none());
        assert!(launcher.backend.skin_slots(&owner)[1].is_none());
        // Even a delayed picker callback after the modal closes must not restore a draft.
        launcher.receive_offline_qa_skin();
        assert!(launcher.skin_pick.is_none());

        assert_eq!(click_button(&mut launcher, size, ButtonId::SkinSlot(1)), Some(Action::PickSkin));
        launcher.receive_offline_qa_skin();
        click_button(&mut launcher, size, ButtonId::SkinArms(true));
        click_button(&mut launcher, size, ButtonId::UseSkin);
        launcher.poll();
        let slots = launcher.backend.skin_slots(&owner);
        let saved = slots[1].as_ref().unwrap();
        assert_eq!(saved.png, png);
        assert!(saved.worn && saved.slim);
        assert!(!slots[0].as_ref().unwrap().worn);
        assert!(slots[2].is_none());
        assert!(launcher.skin_pick.is_none() && !launcher.skin_uploading);
        click_button(&mut launcher, size, ButtonId::CloseWardrobe);
        assert!(launcher.backend.skin_slots(&owner)[1].is_some());
    }
}

#[test]
fn android_portrait_dock_keeps_touch_targets_above_measured_bottom() {
    for size in [[384, 856], [411, 884], [412, 915]] {
        let mut launcher = phone_player_fixture(size, Setup::Ready);
        let w = size[0] as f32;
        let h = size[1] as f32;
        for (bars, qa, bottom) in [(0.0, true, 10.0), (17.0, false, 17.0), (48.0, false, 48.0)] {
            let safe = SafeInsets::android_window(
                w, h, SafeInsets { top: 30.0, bottom: bars, ..SafeInsets::default() }, qa,
            );
            assert_eq!(safe.bottom, bottom);
            launcher.set_safe_insets(safe);
            let hits = with_ui(size, (0.0, 0.0), |ui| launcher.layout(&mut Canvas::Hit(ui)));
            let play = hits.iter().find(|hit| hit.id == ButtonId::PlaySelected).unwrap();
            for id in [ButtonId::GoHome, ButtonId::SearchLibrary, ButtonId::OpenMods, ButtonId::OpenSkins] {
                let tab = hits.iter().find(|hit| hit.id == id).unwrap();
                assert!(tab.w >= 48.0 && tab.h >= 48.0, "{size:?} {id:?}");
                assert!(play.y + play.h <= tab.y, "{size:?} {id:?}");
                assert!(tab.y + tab.h <= h - bottom, "{size:?} {id:?}");
            }
        }
    }
}

#[test]
fn phone_search_field_shares_geometry_with_its_content_and_hit_targets() {
    for (size, leading) in [
        ([384, 856], ButtonId::ClosePhoneBrowseSearch),
        ([411, 914], ButtonId::ClosePhoneBrowseSearch),
        ([844, 390], ButtonId::SubmitModSearch),
    ] {
        let mut launcher = phone_player_fixture(size, Setup::Ready);
        launcher.test_android_add_sheet = true;
        click_button(&mut launcher, size, ButtonId::SearchLibrary);
        click_button(&mut launcher, size, ButtonId::FocusModSearch);
        launcher.typed("Cherry");
        let hits = with_ui(size, (0.0, 0.0), |ui| launcher.layout(&mut Canvas::Hit(ui)));
        let get = |id| hits.iter().find(|h| h.id == id).unwrap();
        let (lead, entry, clear) = (get(leading), get(ButtonId::FocusModSearch), get(ButtonId::ClearPhoneSearch));
        assert_eq!((lead.h, entry.h, clear.h), (44.0, 44.0, 44.0), "{size:?}");
        assert_eq!((lead.w, clear.w), (44.0, 44.0));
        assert_eq!((lead.y, entry.y), (clear.y, clear.y));
        assert!(lead.x + lead.w <= entry.x && entry.x + entry.w <= clear.x + 0.01);
        if leading == ButtonId::ClosePhoneBrowseSearch {
            assert!(!hits.iter().any(|h| matches!(h.id, ButtonId::SubmitModSearch | ButtonId::GoHome)));
            assert!(lead.y >= launcher.safe.top);
        }
        let filters = get(ButtonId::FilterPhoneSearch(None));
        assert!(filters.y >= entry.y + entry.h);
        click_button(&mut launcher, size, ButtonId::ClearPhoneSearch);
        assert!(launcher.phone_search_query.is_empty());
    }
}

fn android_add_fixture(size: [u32; 2]) -> MobileLauncher {
    let mut backend = StubBackend {
        accounts: vec![Account::Offline { name: "Fixture".into() }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    backend.profiles.push(Profile {
        id: "orchard".into(),
        name: "Cherry Grove".into(),
        ..backend.profiles[0].clone()
    });
    backend.selected_profile = "orchard".into();
    let mut launcher = MobileLauncher::new(Box::new(backend));
    launcher.test_android_add_sheet = true;
    launcher.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    launcher
}

#[test]
fn a_message_shows_above_the_card_on_every_page_until_it_is_tapped() {
    let size = [384, 856];
    let mut l = android_add_fixture(size);
    l.motion.on.set(false);
    assert!(!shown(&l, size).contains(&ButtonId::DismissNote));
    l.note("Could not start the game: the profile's folder is missing. Prepare the profile again and press Play.");
    for page in [ButtonId::GoHome, ButtonId::SearchLibrary] {
        click_button(&mut l, size, page);
        l.note("Could not start the game: the profile's folder is missing. Prepare the profile again and press Play.");
        let hits = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
        let find = |id| *hits.iter().find(|h| h.id == id).unwrap();
        let (note, card) = (find(ButtonId::DismissNote), find(ButtonId::OpenActiveProfile));
        assert!(note.y + note.h <= card.y && note.y >= l.safe.top && note.h > 48.0, "{page:?}");
        assert!(note.x >= 0.0 && note.x + note.w <= size[0] as f32);
        // Drawn last, so a tap on it never reaches the row behind.
        assert_eq!(hits.last().map(|h| h.id), Some(ButtonId::DismissNote));
    }
    click_button(&mut l, size, ButtonId::DismissNote);
    assert!(l.status_note.is_none() && !shown(&l, size).contains(&ButtonId::DismissNote));
}

#[test]
fn an_opened_link_or_file_says_how_it_ended_on_every_page() {
    let size = [384, 856];
    let mut l = android_add_fixture(size);
    l.motion.on.set(false);
    let check = |l: &mut MobileLauncher, page: &str| {
        for result in [Ok("Profile copied."), Err("This profile needs another version.")] {
            l.file_transfer_finished(Some(result.map(Into::into).map_err(Into::into)));
            assert_eq!(l.status_note.as_deref(), Some(result.unwrap_or_else(|e| e)), "{page}");
            assert!(l.file_status.is_none() && shown(l, size).contains(&ButtonId::DismissNote), "{page}");
            click_button(l, size, ButtonId::DismissNote);
            assert!(l.status_note.is_none(), "{page}");
        }
    };
    for page in [ButtonId::GoHome, ButtonId::SearchLibrary, ButtonId::OpenSkins, ButtonId::OpenMods] {
        click_button(&mut l, size, page);
        check(&mut l, &format!("{page:?}"));
    }
    let row = l.backend.profiles().iter().position(|p| p.id == "orchard").unwrap();
    l.handle_button(ButtonId::SelectProfile(row));
    check(&mut l, "profile");
    click_button(&mut l, size, ButtonId::PhoneImported(super::phone_imported::Command::Open));
    assert!(l.phone_imported.is_some());
    check(&mut l, "Imported");
    l.escape();
    l.handle_button(ButtonId::OpenSettings);
    shown(&l, size);
    check(&mut l, "Settings");
    click_button(&mut l, size, ButtonId::OpenPhoneSettingsTab(SettingsTab::Game));
    check(&mut l, "Settings, Game");
    // Settings' Files page has a place of its own for it.
    l.escape();
    click_button(&mut l, size, ButtonId::OpenPhoneSettingsTab(SettingsTab::Files));
    l.file_transfer_finished(Some(Ok("Imported.".into())));
    assert!(l.status_note.is_none() && matches!(&l.file_status, Some(Ok(text)) if text == "Imported."));
}

#[test]
fn deleting_a_profile_goes_back_to_the_list_and_its_message_leaves_by_itself() {
    let size = [384, 856];
    let mut l = android_add_fixture(size);
    l.motion.on.set(false);
    click_button(&mut l, size, ButtonId::OpenMods);
    let row = l.backend.profiles().iter().position(|p| p.id == "orchard").unwrap();
    l.handle_button(ButtonId::SelectProfile(row));
    assert!(l.profile_detail && l.detail_from_list);
    l.confirm_remove_profile = Some(("orchard".into(), "Cherry Grove".into()));
    l.handle_button(ButtonId::ConfirmRemoveProfile);
    assert!(l.profiles_page() && !l.profile_detail);
    assert!(shown(&l, size).contains(&ButtonId::DismissNote));
    let start = std::time::Instant::now();
    let after = |secs| start + std::time::Duration::from_secs(secs);
    assert!(!l.expire_phone_note(after(3)));
    assert!(l.expire_phone_note(after(20)) && l.status_note.is_none());
    // Why a game didn't start stays until it was read.
    l.note("Could not start the game.");
    assert!(shown(&l, size).contains(&ButtonId::DismissNote));
    assert!(!l.expire_phone_note(after(60)) && l.status_note.is_some());
}

#[test]
fn android_detail_search_pull_requires_eligible_origin_and_vertical_intent() {
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.motion.on.set(false);
    l.open_player_detail();
    let owner = l.backend.selected_profile();
    assert!(!shown(&l, size).contains(&ButtonId::OpenPhoneInstalled));
    let (x, y, w, h) = l.phone_installed_reveal.bounds.get().unwrap();
    let at = (x + w * 0.5, y + h * 0.5);

    l.drag_from(at);
    l.scroll(52.0, 15.0);
    l.scroll(0.0, 72.0);
    assert!(!l.phone_installed_revealed(&owner));
    l.drag_from(at);
    l.scroll(0.0, 25.0);
    l.finish_phone_detail_pull(false);
    l.scroll(0.0, 40.0);
    assert!(!l.phone_installed_revealed(&owner));

    l.feed_scroll.set(60.0);
    l.drag_from(at);
    l.scroll(0.0, 1000.0);
    l.scroll(0.0, 100.0);
    assert!(!l.phone_installed_revealed(&owner), "reaching top mid-swipe cannot reveal");
    l.feed_scroll.set(0.0);
    shown(&l, size);
    l.drag_from((x - 6.0, y - 6.0));
    l.scroll(0.0, 80.0);
    assert!(!l.phone_installed_revealed(&owner), "chrome is not a pull origin");
    l.drag_from(at);
    l.scroll(2.0, 26.0);
    assert!(!l.phone_installed_revealed(&owner));
    assert!((l.phone_installed_reveal_fraction(&owner) - 0.25).abs() < 0.01);
    l.scroll(0.0, 28.0);
    assert!(!l.phone_installed_revealed(&owner));
    assert!(l.phone_installed_reveal_fraction(&owner) > 0.50);
    l.finish_phone_detail_pull(false);
    assert_eq!(l.phone_installed_reveal_fraction(&owner), 0.0);
    shown(&l, size);
    l.drag_from(at);
    l.scroll(2.0, 54.0);
    l.finish_phone_detail_pull(true);
    assert!(l.phone_installed_revealed(&owner));
    assert!(l.phone_installed.is_none() && !l.wants_text());
    assert!(shown(&l, size).contains(&ButtonId::OpenPhoneInstalled));
    let (find_bar, art) = with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let find = |id| *hits.iter().find(|hit| hit.id == id).unwrap();
        (find(ButtonId::OpenPhoneInstalled), find(ButtonId::EditIcon))
    });
    assert!(find_bar.y + find_bar.h <= art.y, "lifting resting artwork must not cover the open search field");
    assert_hits_fit_without_overlap(&l, size, "revealed installed search entry");
    assert_eq!(click_button(&mut l, size, ButtonId::OpenPhoneInstalled), None);
    assert!(l.wants_text());
    assert_eq!(l.phone_installed_alpha(), 1.0, "reduced motion draws full opacity");
    assert!(l.release_android_installed_search_ime());
    assert!(l.phone_installed.is_some() && l.phone_installed_revealed(&owner));
    assert!(l.escape());
    assert!(!l.phone_installed_revealed(&owner) && l.profile_detail);
    assert_eq!(l.phone_installed_reveal_fraction(&owner), 0.0);
    assert!(!shown(&l, size).contains(&ButtonId::OpenPhoneInstalled));
    l.drag_from(at);
    l.scroll(0.0, 54.0);
    l.finish_phone_detail_pull(true);
    assert!(shown(&l, size).contains(&ButtonId::OpenPhoneInstalled));
    l.drag_from(at);
    l.scroll(0.0, -48.0);
    assert!(!l.phone_installed_revealed(&owner), "the entry slid behind fixed chrome");
    assert_eq!(l.feed_scroll.get(), 0.0, "album snaps to collapsed rest");
    l.scroll(0.0, -16.0);
    assert_eq!(l.feed_scroll.get(), 0.0, "same finger cannot move the snapped album again");
    l.finish_phone_detail_pull(true);
    assert!(!shown(&l, size).contains(&ButtonId::OpenPhoneInstalled));
    click_button(&mut l, size, ButtonId::SearchLibrary);
    l.drag_from(at);
    l.scroll(0.0, 80.0);
    assert!(!l.phone_installed_revealed(&owner), "other routes cannot reveal detail chrome");
}

#[test]
fn android_installed_search_owns_keyboard_and_restores_detail_without_crossing_routes() {
    use super::phone_mod_actions::Command;
    let size = [411, 914];
    let mut backend = StubBackend {
        accounts: vec![Account::Offline { name: "Fixture".into() }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    backend.profiles.push(Profile {
        id: "orchard".into(),
        name: "Cherry Grove".into(),
        ..backend.profiles[0].clone()
    });
    backend.selected_profile = "orchard".into();
    backend.mods[0].info.name = "Fixture mod".into();
    let duplicate = backend.mods[0].clone();
    backend.mods.push(duplicate);
    let mut l = MobileLauncher::new(Box::new(backend));
    l.test_android_add_sheet = true;
    l.set_safe_insets(SafeInsets::minimum(411.0, 914.0));
    l.open_player_detail();
    let root = tempfile::tempdir().unwrap();
    for (profile, path) in [
        ("orchard", "resourcepacks/Fixture pack.zip"),
        ("orchard", "shaderpacks/Fixture shader.hshader"),
        ("orchard", "resourcepacks/not-installed.txt"),
        ("another", "resourcepacks/Other profile.zip"),
    ] {
        let file = crate::launcher_backend::profile_dir(root.path(), profile).join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, []).unwrap();
    }
    // Isolated fixture only. Don't call set_pack_root: it primes registry discovery.
    l.pack_root = Some(root.path().to_path_buf());
    l.profile_content = ProfileContent::Packs;
    l.installed_order = super::InstalledOrder::Name;
    l.feed_scroll.set(0.0);
    l.motion.on.set(false);
    assert!(!shown(&l, size).contains(&ButtonId::OpenPhoneInstalled));
    assert_eq!(click_button(&mut l, size, ButtonId::OpenPhoneInstalledFromToolbar), None);
    assert!(l.phone_installed.is_some() && l.wants_text());
    assert!(!l.phone_installed_revealed("orchard"), "toolbar must bypass the pull entry");
    let files = l.installed_pack_inventory("orchard");
    assert_eq!(files[0], ["Fixture pack.zip"]);
    assert_eq!(files[1], ["Fixture shader.hshader"]);
    assert!(l.android_installed_search_ime_ticket().is_some());
    let field = |l: &MobileLauncher, surface| with_ui(surface, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let field = hits.iter().find(|h| h.id == ButtonId::FocusInstalledSearch).unwrap();
        (field.x, field.y, field.w, field.h)
    });
    assert_eq!(field(&l, size), field(&l, [411, 470]));
    let ids = shown(&l, size);
    assert_eq!(ids.iter().filter(|id| matches!(id, ButtonId::PhoneModAction(Command::OpenDetails(_)))).count(), 1);
    assert!(!ids.contains(&ButtonId::GoHome) && !ids.contains(&ButtonId::OpenPhoneInstalled));
    assert_hits_fit_without_overlap(&l, size, "installed search with IME");
    l.typed("not present");
    assert!(!shown(&l, size).iter().any(|id| matches!(id, ButtonId::PhoneModAction(_))));
    assert!(l.escape(), "hardware Back gives the IME first refusal");
    assert!(l.phone_installed.is_some() && l.profile_detail && !l.wants_text());
    assert_eq!(l.installed_search.as_deref(), Some("not present"));
    assert_eq!(field(&l, size).1, l.safe.top + 6.0);
    assert!(shown(&l, size).contains(&ButtonId::GoHome));
    assert!(l.escape());
    assert!(l.phone_installed.is_none() && l.profile_detail);
    assert_eq!(l.profile_content, ProfileContent::Packs);
    assert_eq!(l.installed_order, super::InstalledOrder::Name);
    assert_eq!(l.feed_scroll.get(), 0.0);
    assert!(!l.file_busy && !l.install_modal_open);
}


#[test]
fn installed_find_removal_updates_shared_album_inventory_without_resetting_query() {
    removal_updates_the_inventory("orchard");
    removal_updates_the_inventory(VANILLA);
}

fn removal_updates_the_inventory(selected: &str) {
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.backend.select_profile(selected).unwrap();
    l.motion.on.set(false);
    l.open_player_detail();
    let owner = l.backend.selected_profile();
    let root = tempfile::tempdir().unwrap();
    l.pack_root = Some(root.path().to_path_buf());
    let profile = crate::launcher_backend::profile_dir(root.path(), &owner);
    let other = crate::launcher_backend::profile_dir(root.path(), "another");
    for dir in [&profile, &other] {
        for file in ["resourcepacks/Fixture pack.zip", "shaderpacks/Fixture shader.hshader"] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"archive").unwrap();
        }
    }
    let menus = |l: &MobileLauncher| shown(l, size).into_iter()
        .filter(|id| matches!(id, ButtonId::OpenInstalledPackMenu(_)))
        .collect::<Vec<_>>();
    // Warm Album before opening Find: both must see the same invalidation.
    assert_eq!(l.detail_all_inventory(&owner).0[0], ["Fixture pack.zip"]);
    click_button(&mut l, size, ButtonId::OpenPhoneInstalledFromToolbar);
    l.typed("Fixture");
    assert_eq!(menus(&l).len(), 2);
    let first = menus(&l)[0];
    click_button(&mut l, size, first);
    click_button(&mut l, size, ButtonId::AskRemoveInstalledPack);
    click_button(&mut l, size, ButtonId::CancelInstalledPackMenu);
    assert_eq!(shown(&l, size), [ButtonId::AskRemoveInstalledPack]);
    assert!(l.escape());
    assert!(profile.join("resourcepacks/Fixture pack.zip").is_file());
    assert_eq!(menus(&l).len(), 2);
    for (kind, file, group) in [
        (ProfileContent::Packs, "resourcepacks/Fixture pack.zip", 0),
        (ProfileContent::Shaders, "shaderpacks/Fixture shader.hshader", 1),
    ] {
        let id = menus(&l)[0];
        click_button(&mut l, size, id);
        click_button(&mut l, size, ButtonId::AskRemoveInstalledPack);
        click_button(&mut l, size, ButtonId::ConfirmRemoveInstalledPack);
        assert!(!profile.join(file).exists());
        assert!(other.join(file).is_file());
        assert_eq!(l.installed_search.as_deref(), Some("Fixture"));
        assert!(l.phone_installed.is_some());
        assert!(l.detail_all_inventory(&owner).0[group].is_empty());
        assert_eq!(menus(&l).len(), 1 - group);
        assert_eq!(l.pack_count(&owner, kind), Some(0));
    }
    assert!(l.leave_phone_installed());
    click_button(&mut l, size, ButtonId::OpenPhoneInstalledFromToolbar);
    assert!(menus(&l).is_empty());
    let other_inventory = l.installed_pack_inventory("another");
    assert_eq!(other_inventory[0], ["Fixture pack.zip"]);
    assert_eq!(other_inventory[1], ["Fixture shader.hshader"]);
    assert!(l.installed_pack_inventory(&owner).iter().all(Vec::is_empty));
}

#[test]
fn installed_pack_sheet_uses_mod_geometry_and_preserves_album_and_find_underlay() {
    use horizon_client_render::pack_browser::{ProjectType, display_path};
    for size in [[320, 680], [411, 914], [540, 900]] {
        for (kind, project, file, title) in [
            (ProfileContent::Packs, ProjectType::ResourcePack, "resourcepacks/oldpack.zip", "Fresh Animations"),
            (ProfileContent::Shaders, ProjectType::Shader, "shaderpacks/daybreak.hshader", "Daybreak"),
        ] {
            for find in [false, true] {
                let mut l = android_add_fixture(size);
                l.motion.on.set(false);
                l.open_player_detail();
                let root = tempfile::tempdir().unwrap();
                l.pack_root = Some(root.path().to_path_buf());
                let owner = l.backend.selected_profile();
                let path = crate::launcher_backend::profile_dir(root.path(), &owner).join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, b"archive").unwrap();
                let modified = std::fs::metadata(&path).unwrap().modified().unwrap()
                    .duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
                let record = format!(r#"{{"project":"fixture","title":"{title}","version":"1.2.3","file_size":7,"modified_ms":{modified}}}"#);
                std::fs::write(display_path(&path), record).unwrap();
                assert!(l.discovery_art.receive(project, "fixture".into(), include_bytes!("offline_qa_sample_skin.png")));
                l.with_installed_pack_display(&owner, kind, path.file_name().unwrap().to_str().unwrap(), |name, meta, art| {
                    assert_eq!(name, title, "catalogue spelling, not legacy filename");
                    assert!(meta.starts_with("1.2.3"));
                    assert!(std::ptr::eq(art.unwrap(), l.discovery_art.get(project, "fixture").unwrap()));
                });
                if find {
                    l.enter_phone_installed(false);
                    l.typed(title);
                    assert!(l.release_android_installed_search_ime());
                } else {
                    shown(&l, size);
                    l.feed_scroll.set(l.feed_limit.get());
                }
                let dots = |l: &MobileLauncher| shown(l, size).into_iter()
                    .find(|id| matches!(id, ButtonId::OpenInstalledPackMenu(_))).unwrap();
                let underlay = account_route_vertices(&l, size);
                let query = l.installed_search.clone();
                let index = dots(&l);
                click_button(&mut l, size, index);
                let after = account_route_vertices(&l, size);
                assert!(after.len() > underlay.len());
                assert_eq!(&after[..underlay.len()], &underlay[..], "native background must remain behind sheet");
                let controls = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
                assert_eq!(controls.len(), 1);
                let row = controls[0];
                assert_eq!(row.id, ButtonId::AskRemoveInstalledPack);
                assert_eq!(row.h, 56.0);
                assert!(row.x >= l.safe.left + 14.0 && row.y + row.h <= size[1] as f32 - l.safe.bottom);
                assert!(!l.wants_text());
                l.typed("should not reach Find");
                assert_eq!(l.installed_search, query);
                click_button(&mut l, size, ButtonId::AskRemoveInstalledPack);
                let confirmation = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
                assert_eq!(confirmation.len(), 2);
                assert!(confirmation.iter().all(|h| h.h == 48.0));
                assert!(confirmation.iter().any(|h| h.id == ButtonId::ConfirmRemoveInstalledPack));
                click_button(&mut l, size, ButtonId::CancelInstalledPackMenu);
                assert_eq!(shown(&l, size), [ButtonId::AskRemoveInstalledPack]);
                // The shared grip dismisses the same sheet; its row begins 97dp below the grip.
                l.drag_from((size[0] as f32 * 0.5, row.y - 86.0));
                l.scroll(0.0, 55.0);
                assert!(!l.phone_installed_actions_open());
                assert!(path.is_file());
                let index = dots(&l);
                click_button(&mut l, size, index);
                assert!(l.escape());
                assert!(path.is_file());
                assert_eq!(l.installed_search, query);
                let index = dots(&l);
                click_button(&mut l, size, index);
                click_button(&mut l, size, ButtonId::AskRemoveInstalledPack);
                click_button(&mut l, size, ButtonId::ConfirmRemoveInstalledPack);
                assert!(!path.exists());
                assert!(!l.phone_installed_actions_open());
            }
        }
    }
}

#[test]
fn portrait_profile_toolbar_search_app_back_preserves_both_detail_origins() {
    let size = [411, 914];
    for source in [Route::Home, Route::Mods] {
        let mut l = android_add_fixture(size);
        l.motion.on.set(false);
        if source == Route::Mods {
            click_button(&mut l, size, ButtonId::OpenMods);
        }
        l.navigate(ButtonId::SelectProfile(1));
        assert!(l.profile_detail && l.route == Route::Home);
        let before_back = l.mobile_detail_back();
        let before_profile = l.backend.selected_profile();
        shown(&l, size);
        let scroll = 35.0_f32.min(l.feed_limit.get());
        l.feed_scroll.set(scroll);

        click_button(&mut l, size, ButtonId::OpenPhoneInstalledFromToolbar);
        assert!(l.phone_installed.is_some() && l.android_installed_search_ime_ticket().is_some());
        let ids = shown(&l, size);
        assert!(ids.contains(&ButtonId::BackPhoneInstalled));
        assert!(!ids.contains(&ButtonId::ProfileOptions));
        assert!(!ids.contains(&ButtonId::OpenPhoneInstalledFromToolbar));
        l.typed("texture");
        click_button(&mut l, size, ButtonId::BackPhoneInstalled);
        assert!(!l.wants_text() && l.phone_installed.is_none());
        assert!(l.profile_detail && l.route == Route::Home);
        assert_eq!(l.mobile_detail_back(), before_back);
        assert_eq!(l.backend.selected_profile(), before_profile);
        assert_eq!(l.feed_scroll.get(), scroll);
    }
}

#[test]
fn android_add_sheet_uses_its_own_input_and_returns_to_the_open_detail() {
    use super::phone_add::AddCommand;
    use ProfileContent::{Mods, Packs, Shaders};
    let size = [411, 914];
    let mut launcher = android_add_fixture(size);

    assert_eq!(click_button(&mut launcher, size, ButtonId::SearchLibrary), None);
    launcher.phone_search_query = "cherry".into();
    // Search is its own focused view, without the mini player: the result opens the profile.
    assert!(!shown(&launcher, size).contains(&ButtonId::OpenActiveProfile));
    assert_eq!(click_button(&mut launcher, size, ButtonId::SelectProfile(1)), None);
    assert!(launcher.profile_detail && launcher.player_origin.is_some());
    launcher.installed_search = Some("enabled pack".into());
    launcher.installed_order = super::InstalledOrder::Name;
    launcher.feed_scroll.set(6.0);

    let open = ButtonId::DetailAdd(AddCommand::Open(Packs));
    assert_eq!(click_button(&mut launcher, size, open), None);
    assert!(!launcher.wants_text(), "opening the sheet does not summon the keyboard");
    assert_eq!(launcher.detail_add.as_ref().unwrap().profile_id, "orchard");
    assert_eq!(launcher.route, Route::Home);
    assert!(!launcher.legacy_mods && launcher.player_origin.is_some());

    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Focus)), None);
    assert!(launcher.wants_text());
    launcher.typed("loom");
    launcher.backspace();
    assert_eq!(launcher.detail_add.as_ref().unwrap().query, "loo");
    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Select(Shaders))), None);
    assert_eq!(launcher.detail_add.as_ref().unwrap().kind, Shaders);
    assert!(launcher.detail_add.as_ref().unwrap().query.is_empty());
    assert!(launcher.wants_text());
    launcher.typed("daybreak");
    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Clear)), None);
    assert_eq!(launcher.detail_add.as_ref().unwrap().query, "");
    launcher.typed("daybreak\nignored");
    assert_eq!(launcher.detail_add.as_ref().unwrap().query, "daybreak");
    assert!(!launcher.wants_text(), "Enter dismisses the sheet keyboard without routing");
    assert!(launcher.add_pack_search.busy(), "Enter explicitly submits to the hostless transport");

    // Back delivered by the launcher dismisses only the sheet; a subsequent
    // Detail Back is still the existing path to the Search query that opened it.
    assert!(launcher.escape());
    assert!(launcher.detail_add.is_none() && launcher.profile_detail);
    assert!(!launcher.wants_text(), "dismissal must not summon the installed keyboard");
    assert_eq!(launcher.profile_content, Packs);
    assert_eq!(launcher.installed_search.as_deref(), Some("enabled pack"));
    assert_eq!(launcher.installed_order, super::InstalledOrder::Name);
    assert_eq!(launcher.feed_scroll.get(), 6.0);
    assert_eq!(launcher.phone_search_query, "cherry");
    assert_eq!(click_button(&mut launcher, size, open), None);
    assert_eq!(launcher.detail_add.as_ref().unwrap().kind, Packs);
    assert!(launcher.detail_add.as_ref().unwrap().query.is_empty());
    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Close)), None);
    assert_eq!(launcher.installed_search.as_deref(), Some("enabled pack"));
    assert_eq!(click_button(&mut launcher, size, ButtonId::BackFromPlayer), None);
    assert!(launcher.phone_browsing());
    assert_eq!(launcher.phone_search_query, "cherry");

    // Browse must not open Imported, even if dispatched directly.
    assert_eq!(click_button(&mut launcher, size, ButtonId::SelectProfile(1)), None);
    assert_eq!(click_button(&mut launcher, size, ButtonId::SelectProfileContent(Mods)), None);
    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Open(Mods))), None);
    assert!(!shown(&launcher, size).contains(&ButtonId::DetailAdd(AddCommand::Select(ProfileContent::Imported))));
    assert_eq!(launcher.handle_detail_add(AddCommand::Select(ProfileContent::Imported)), None);
    assert_eq!(launcher.detail_add.as_ref().unwrap().kind, Mods);
    assert_eq!(launcher.profile_content, Mods);
    assert!(!launcher.file_busy && !launcher.installed_import_open);
}

#[test]
fn android_add_sheet_shields_hits_in_portrait_landscape_and_short_keyboard_view() {
    use super::phone_add::AddCommand;
    for size in [[320, 680], [384, 856], [411, 914], [844, 390], [856, 384]] {
        let mut launcher = android_add_fixture(size);
        launcher.open_player_detail();
        let open = ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs));
        assert_eq!(click_button(&mut launcher, size, open), None);
        assert_hits_fit_without_overlap(&launcher, size, "Android add sheet");
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            assert!(hits.iter().all(|h| matches!(h.id, ButtonId::DetailAdd(_))));
            assert!(hits.iter().all(|h| h.w >= 44.0 && h.h >= 44.0));
        });
        let underlying = launcher.feed_scroll.get();
        launcher.drag_from((2.0, 2.0));
        launcher.scroll(0.0, -250.0);
        assert_eq!(launcher.feed_scroll.get(), underlying);
        assert_eq!(with_ui(size, (2.0, 2.0), |ui| launcher.click(ui)), None);
        assert!(launcher.detail_add.is_none() && launcher.profile_detail,
            "backdrop must consume, not follow the hero's Back or Play");
        assert_eq!(click_button(&mut launcher, size, open), None);
        assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Focus)), None);
        launcher.typed("filter");
        let short = [size[0], if size[0] > size[1] { 218 } else { 251 }];
        launcher.set_safe_insets(SafeInsets::minimum(short[0] as f32, short[1] as f32));
        assert_hits_fit_without_overlap(&launcher, short, "Android add sheet + keyboard");
        with_ui(short, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            assert!(hits.iter().all(|h| matches!(h.id, ButtonId::DetailAdd(_))));
            for command in [AddCommand::Focus, AddCommand::Submit, AddCommand::Close] {
                let hit = hits.iter().find(|h| h.id == ButtonId::DetailAdd(command)).unwrap();
                assert!(hit.w >= 44.0 && hit.h >= 44.0, "{command:?} at {short:?}");
            }
            assert!(!launcher.legacy_mods, "compact query stays inside Add");
        });
        assert!(launcher.escape());
        assert!(launcher.detail_add.is_none() && launcher.profile_detail);
    }
}

#[test]
fn android_add_sheet_has_no_stale_owner_or_vanilla_mods_handoff() {
    use super::phone_add::AddCommand;
    use ProfileContent::{Imported, Mods, Packs, Shaders};
    let size = [411, 914];
    let mut launcher = android_add_fixture(size);
    launcher.open_player_detail();
    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Open(Packs))), None);
    launcher.backend.select_profile(VANILLA).unwrap();
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        assert_eq!(hits.len(), 1, "stale sheet may only expose Close");
        assert_eq!(hits[0].id, ButtonId::DetailAdd(AddCommand::Close));
    });
    for command in [AddCommand::AddMod(0), AddCommand::Select(Imported)] {
        assert_eq!(launcher.handle_button(ButtonId::DetailAdd(command)), None);
        assert_eq!(launcher.route, Route::Home);
        assert_eq!(launcher.profile_content, Packs);
        assert!(launcher.detail_add.is_some());
    }
    assert!(launcher.escape());

    launcher.mods_profile_id = Some("orchard".into());
    assert_eq!(click_button(&mut launcher, size, ButtonId::SelectProfileContent(Mods)), None);
    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Open(Mods))), None);
    assert_eq!(launcher.detail_add.as_ref().unwrap().profile_id, VANILLA);
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        assert!(!hits.iter().any(|h| h.id == ButtonId::DetailAdd(AddCommand::AddMod(0))));
        assert!(!hits.iter().any(|h| h.id == ButtonId::DetailAdd(AddCommand::Select(Imported))));
    });
    assert_eq!(launcher.handle_button(ButtonId::DetailAdd(AddCommand::AddMod(0))), None);
    assert_eq!(launcher.handle_button(ButtonId::DetailAdd(AddCommand::Select(Imported))), None);
    assert_eq!(launcher.route, Route::Home);
    assert_eq!(launcher.profile_content, Mods);
    assert!(launcher.detail_add.is_some());
    assert!(!launcher.file_busy);

    assert_eq!(click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Select(Shaders))), None);
    assert!(!shown(&launcher, size).contains(&ButtonId::DetailAdd(AddCommand::AddMod(0))));
    assert!(launcher.detail_add.is_some() && launcher.route == Route::Home);
    assert!(launcher.escape() && launcher.profile_detail);
    assert_eq!(launcher.backend.selected_profile(), VANILLA);
}

#[test]
fn android_add_sheet_preview_filters_existing_cache_without_requesting_mutation() {
    use horizon_client_render::pack_browser::{Browser, Hit, ProjectType};
    use ProfileContent::{Mods, Packs, Shaders};
    let mut launcher = android_add_fixture([411, 914]);
    let mut packs = Browser::for_project(ProjectType::ResourcePack);
    packs.hits.push(Hit {
        id: "mock-pack".into(),
        title: "Grove Greens".into(),
        author: "QA Artist".into(),
        description: String::new(),
        downloads: 0,
        icon_url: String::new(),
    });
    launcher.discovery.push(packs);
    assert_eq!(launcher.add_catalogue_preview(Packs, " qa artist ", &ModSearch::Idle),
        (true, vec![("Grove Greens", "QA Artist")]));
    assert_eq!(launcher.add_catalogue_preview(Packs, "not cached", &ModSearch::Idle),
        (true, Vec::new()));
    assert_eq!(launcher.add_catalogue_preview(Shaders, "not cached", &ModSearch::Idle),
        (false, Vec::new()));
    assert_eq!(launcher.add_catalogue_preview(Mods, "not cached", &ModSearch::Idle),
        (false, Vec::new()));
    assert!(launcher.profile_pack_browser.is_none() && launcher.pack_view.is_none());
    assert!(launcher.discovery.iter().all(|browser| !browser.busy && browser.installing.is_none()));
}

#[test]
fn android_add_sheet_query_rises_when_the_keyboard_overlays_a_full_height_window() {
    use super::phone_add::AddCommand;
    for size in [[320, 680], [411, 914], [844, 390]] {
        let mut launcher = android_add_fixture(size);
        launcher.open_player_detail();
        click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs)));
        let input_bounds = |launcher: &MobileLauncher| {
            with_ui(size, (0.0, 0.0), |ui| {
                let hits = launcher.layout(&mut Canvas::Hit(ui));
                let find = |command| hits.iter().find(|hit| hit.id == ButtonId::DetailAdd(command)).unwrap();
                let field = find(AddCommand::Focus);
                let submit = find(AddCommand::Submit);
                assert_eq!(field.y, submit.y, "{size:?}");
                assert!(submit.w >= 44.0 && submit.h >= 44.0);
                (field.y, field.w, field.h)
            })
        };
        let (rest, _, _) = input_bounds(&launcher);
        click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Focus));
        launcher.typed("Zoom");
        // Model an overlay keyboard: Android reports the same dimensions as before focus.
        let (raised, width, height) = input_bounds(&launcher);
        assert!(raised < rest, "{size:?}: {raised} should be above {rest}");
        assert!(raised + height < size[1] as f32 * 0.5, "{size:?}");
        assert!(width >= 44.0 && height >= 44.0);
        assert!(launcher.wants_text());
        assert!(launcher.escape());
        assert!(launcher.profile_detail && launcher.detail_add.is_none());
    }
}

fn synthetic_add_search_hit(title: &str) -> horizon_client_render::pack_browser::Hit {
    horizon_client_render::pack_browser::Hit {
        id: title.into(), title: title.into(), author: "Fixture".into(),
        description: String::new(), downloads: 0, icon_url: String::new(),
    }
}

#[test]
fn android_add_pack_search_requires_submit_and_keeps_provider_results_in_place() {
    use super::{phone_add::AddCommand as Cmd, phone_add_search::{SearchReply, SearchView}};
    use horizon_client_render::pack_browser::ProjectType;
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.open_player_detail();
    l.phone_search_query = "global".into();
    l.installed_search = Some("installed only".into());
    l.installed_order = super::InstalledOrder::Name;
    l.feed_scroll.set(5.0);
    let pack_view = l.pack_view.clone();
    let open = ButtonId::DetailAdd(Cmd::Open(ProfileContent::Packs));
    let submit = ButtonId::DetailAdd(Cmd::Submit);
    click_button(&mut l, size, open);
    click_button(&mut l, size, submit);
    assert!(!l.add_pack_search.busy(), "blank is not a request");
    click_button(&mut l, size, ButtonId::DetailAdd(Cmd::Focus));
    l.typed("  🌿grove  ");
    assert!(!l.add_pack_search.busy(), "typing only filters the preview");
    assert_eq!(click_button(&mut l, size, submit), None);
    let key = l.add_pack_search.pending().unwrap().clone();
    let s = l.detail_add.as_ref().unwrap();
    assert!(key.matches(s.session, "orchard", ProjectType::ResourcePack, "🌿grove"));
    assert!(matches!(s.search, SearchView::Loading(_)));
    assert!(l.moving(), "the host keeps polling while a request is actually running");
    click_button(&mut l, size, submit);
    assert_eq!(l.add_pack_search.pending(), Some(&key), "a second tap cannot start a second worker");
    assert!(!l.poll_detail_add_search(), "hostless transport does not do I/O");
    let (key, reply) = l.add_pack_search.complete(&key, SearchReply::Hits(vec![
        synthetic_add_search_hit("Fuzzy provider match"), synthetic_add_search_hit("Second result"),
    ])).unwrap();
    l.receive_detail_add_search(key, reply);
    let SearchView::Results(rows) = &l.detail_add.as_ref().unwrap().search else { panic!("expected results") };
    assert_eq!(rows.iter().map(|hit| hit.title.as_str()).collect::<Vec<_>>(),
        ["Fuzzy provider match", "Second result"]);
    click_button(&mut l, size, submit);
    assert!(!l.add_pack_search.busy(), "reuse the same completed query within the sheet");
    click_button(&mut l, size, ButtonId::DetailAdd(Cmd::Close));
    assert!(l.profile_detail && l.route == Route::Home && l.player_origin.is_some());
    assert_eq!(l.backend.selected_profile(), "orchard");
    assert_eq!(l.profile_content, ProfileContent::Packs);
    assert_eq!(l.pack_view, pack_view);
    assert_eq!(l.phone_search_query, "global");
    assert_eq!(l.installed_search.as_deref(), Some("installed only"));
    assert_eq!(l.installed_order, super::InstalledOrder::Name);
    assert_eq!(l.feed_scroll.get(), 5.0);
    assert!(!l.file_busy && !l.install_modal_open);
}

#[test]
fn android_add_pack_search_discards_old_jobs_across_edit_switch_reopen_and_owner() {
    use super::{phone_add::AddCommand as Cmd, phone_add_search::{SearchReply, SearchView}};
    use horizon_client_render::pack_browser::ProjectType;
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.open_player_detail();
    let submit = ButtonId::DetailAdd(Cmd::Submit);
    let focus = ButtonId::DetailAdd(Cmd::Focus);
    let packs = ButtonId::DetailAdd(Cmd::Open(ProfileContent::Packs));
    click_button(&mut l, size, packs);
    click_button(&mut l, size, focus);
    l.typed("same\n");
    let a = l.add_pack_search.pending().unwrap().clone();
    click_button(&mut l, size, focus);
    l.backspace();
    l.typed("e");
    assert!(matches!(l.detail_add.as_ref().unwrap().search, SearchView::Preview));
    assert!(l.escape() && l.profile_detail);
    click_button(&mut l, size, packs);
    click_button(&mut l, size, focus);
    l.typed("same");
    click_button(&mut l, size, submit);
    assert!(matches!(l.detail_add.as_ref().unwrap().search, SearchView::Waiting));
    assert_eq!(l.add_pack_search.pending(), Some(&a));
    let (key, reply) = l.add_pack_search.complete(&a, SearchReply::Hits(vec![synthetic_add_search_hit("stale")])).unwrap();
    l.receive_detail_add_search(key, reply);
    assert!(matches!(l.detail_add.as_ref().unwrap().search, SearchView::Waiting));
    assert!(!l.add_pack_search.busy());
    click_button(&mut l, size, submit);
    let b = l.add_pack_search.pending().unwrap().clone();
    assert_ne!(a, b);
    assert!(l.add_pack_search.complete(&a, SearchReply::Failed).is_none(), "duplicate old message cannot drain the new slot");
    click_button(&mut l, size, ButtonId::DetailAdd(Cmd::Select(ProfileContent::Shaders)));
    assert!(l.detail_add.as_ref().unwrap().query.is_empty());
    click_button(&mut l, size, focus);
    l.typed("daybreak");
    assert_eq!(l.add_pack_search.pending(), Some(&b), "tabs and typing do not start jobs");
    let (key, reply) = l.add_pack_search.complete(&b, SearchReply::Failed).unwrap();
    l.receive_detail_add_search(key, reply);
    assert!(matches!(l.detail_add.as_ref().unwrap().search, SearchView::Preview));
    click_button(&mut l, size, submit);
    let c = l.add_pack_search.pending().unwrap().clone();
    assert!(c.matches(l.detail_add.as_ref().unwrap().session, "orchard", ProjectType::Shader, "daybreak"));
    l.backend.select_profile(VANILLA).unwrap();
    let (key, reply) = l.add_pack_search.complete(&c, SearchReply::Hits(vec![synthetic_add_search_hit("stale owner")])).unwrap();
    l.receive_detail_add_search(key, reply);
    assert!(matches!(l.detail_add.as_ref().unwrap().search, SearchView::Preview));
    assert_eq!(l.backend.selected_profile(), VANILLA);
    assert!(!l.file_busy && !l.add_pack_search.busy());
}

#[test]
fn android_add_pack_search_distinguishes_failure_retry_empty_and_preview_only_mods() {
    use super::{phone_add::AddCommand as Cmd, phone_add_search::{SearchReply, SearchView}};
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.test_android_add_pages = true; // As on Android, where Add is a page with its own Find step.
    l.open_player_detail();
    let submit = ButtonId::DetailAdd(Cmd::Submit);
    let focus = ButtonId::DetailAdd(Cmd::Focus);
    click_button(&mut l, size, ButtonId::DetailAdd(Cmd::Open(ProfileContent::Packs)));
    click_button(&mut l, size, focus);
    l.typed("failure");
    click_button(&mut l, size, submit);
    let a = l.add_pack_search.pending().unwrap().clone();
    let (key, reply) = l.add_pack_search.complete(&a, SearchReply::Failed).unwrap();
    l.receive_detail_add_search(key, reply);
    assert!(matches!(l.detail_add.as_ref().unwrap().search, SearchView::Failed));
    click_button(&mut l, size, submit);
    let b = l.add_pack_search.pending().unwrap().clone();
    assert_ne!(a, b, "retry has a fresh request identifier");
    let (key, reply) = l.add_pack_search.complete(&b, SearchReply::Hits(vec![])).unwrap();
    l.receive_detail_add_search(key, reply);
    assert!(matches!(&l.detail_add.as_ref().unwrap().search, SearchView::Results(hits) if hits.is_empty()));
    // Back leaves the Find step for the page with the content tabs.
    assert!(l.escape() && l.detail_add.is_some());
    click_button(&mut l, size, ButtonId::DetailAdd(Cmd::Select(ProfileContent::Mods)));
    assert!(l.detail_add.is_some() && !l.legacy_mods && l.profile_detail);
    click_button(&mut l, size, focus);
    l.typed("zoom\n");
    assert!(matches!(l.detail_add.as_ref().unwrap().search, SearchView::Preview));
    assert!(!l.add_pack_search.busy(), "Mods uses the registry rather than pack search");
    let ids = shown(&l, size);
    assert!(ids.contains(&submit));
    assert!(!l.legacy_mods);
    assert!(l.escape() && l.detail_add.is_some());
    assert_hits_fit_without_overlap(&l, size, "unqueried Mods");
    assert!(l.escape() && l.profile_detail && !l.legacy_mods);
    assert_eq!(l.backend.selected_profile(), "orchard");
}

#[test]
fn android_home_show_all_opens_scoped_mods_and_leaves_home_feed_untouched() {
    let size = [416, 924];
    let mut launcher = android_add_fixture(size);
    launcher.test_android_add_pages = true;
    launcher.feed_scroll.set(f32::MAX);
    let original = shown(&launcher, size);
    let target = ButtonId::Discover(ProfileContent::Mods);
    assert!(original.contains(&target));
    click_button(&mut launcher, size, target);
    let sheet = launcher.detail_add.as_ref().unwrap();
    assert_eq!(sheet.profile_id, "orchard");
    assert_eq!(sheet.kind, ProfileContent::Mods);
    assert!(!launcher.legacy_mods);
    assert!(launcher.escape());
    assert_eq!(shown(&launcher, size), original);
    assert!(!launcher.legacy_mods && launcher.route == Route::Home);
}

#[test]
fn android_add_uses_global_search_for_packs_and_shaders_catalogues() {
    use super::phone_add::AddCommand as Cmd;
    for (size, kind) in [
        ([320, 680], ProfileContent::Packs),
        ([411, 914], ProfileContent::Shaders),
        ([844, 390], ProfileContent::Packs),
    ] {
        let mut launcher = android_add_fixture(size);
        launcher.open_player_detail();
        click_button(&mut launcher, size, ButtonId::SelectProfileContent(kind));
        click_button(&mut launcher, size, ButtonId::DetailAdd(Cmd::Open(kind)));
        assert!(!shown(&launcher, size).contains(&ButtonId::DetailAdd(Cmd::AddMod(0))),
            "{size:?}: packs and shaders do not expose registry mod actions");
        assert!(launcher.escape() && launcher.profile_detail);
        click_button(&mut launcher, size, ButtonId::SearchLibrary);
        assert!(launcher.phone_browsing() && launcher.phone_search_query.is_empty());
        click_button(&mut launcher, size, ButtonId::Discover(kind));
        let sheet = launcher.detail_add.as_ref().expect("Android Search opens scoped Add/Browse in both layouts");
        assert_eq!(sheet.kind, kind);
        assert_eq!(sheet.profile_id, "orchard");
        assert!(launcher.phone_browsing() && !launcher.legacy_mods && !launcher.file_busy);
        assert!(launcher.escape() && launcher.phone_browsing());
        click_button(&mut launcher, size, ButtonId::GoHome);
        launcher.handle_button(ButtonId::FeedFilter(Some(kind)));
        click_button(&mut launcher, size, ButtonId::Discover(kind));
        let sheet = launcher.detail_add.as_ref().expect("Android Home also opens scoped Add/Browse");
        assert_eq!(sheet.kind, kind);
        assert_eq!(sheet.profile_id, "orchard");
        assert!(!launcher.legacy_mods && !launcher.file_busy);
        assert!(launcher.escape());
        assert_eq!(launcher.route, Route::Home);
        assert_eq!(launcher.feed_filter, Some(kind));
    }
}

#[test]
fn android_portrait_album_backdrop_is_one_opaque_untextured_gradient() {
    use super::widgets::palette;
    use crate::ui_theme::color;
    for [w, h] in [[260, 760], [320, 680], [411, 914]] {
        with_ui([w, h], (0.0, 0.0), |ui| {
            let tint = color::hex(0x31695e, 255);
            let page = color::hex(0x121212, 255);
            let width = ui.w;
            let start = ui.batch.vertices.len();
            super::home::phone_album_backdrop(ui, width, 0.0, 250.0, tint);
            let verts = &ui.batch.vertices[start..];
            assert_eq!(verts.len(), 6, "a single quad; no stars, stripes or textured art");
            assert!(verts.iter().all(|v| v.uv == verts[0].uv && v.color >> 24 == 255));
            assert_eq!(verts[0].color, palette::mix(tint, page, 0.76));
            assert_ne!(verts[0].color, page);
            assert_eq!(verts[2].color, page);
            assert!(verts.iter().all(|v| {
                v.color == if v.pos[1] == verts[0].pos[1] { verts[0].color } else { page }
            }), "colour changes only vertically");
        });
    }
}

#[test]
fn android_add_ime_measured_overlap_and_hide_keep_field_height_and_draft() {
    use super::phone_add::AddCommand;
    let full = [411, 914];
    let above_keyboard = [411, 664];
    let focus = ButtonId::DetailAdd(AddCommand::Focus);
    let mut launcher = android_add_fixture(full);
    launcher.open_player_detail();
    click_button(&mut launcher, full, ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs)));
    let bounds = |launcher: &MobileLauncher, size| {
        with_ui(size, (0.0, 0.0), |ui| {
            launcher.layout(&mut Canvas::Hit(ui)).iter()
                .find(|hit| hit.id == focus).map(|hit| (hit.y, hit.h)).unwrap()
        })
    };
    let rest = bounds(&launcher, full);
    // Hidden/no-overlap was sampled before the user taps the field.
    assert!(launcher.set_offline_qa_add_ime_measured(true));
    click_button(&mut launcher, full, focus);
    launcher.typed("Zoom");
    assert_eq!(bounds(&launcher, full), rest, "measurement avoids the top fallback jump");

    let lifted = bounds(&launcher, above_keyboard);
    assert_eq!(lifted.1, rest.1);
    assert!((rest.0 - lifted.0 - 250.0).abs() < 0.01,
        "field moves by the measured loss of visible height only: {rest:?}, {lifted:?}");
    // Android's own Back hid the keyboard; it did not dismiss the sheet or consume the draft.
    assert_eq!(bounds(&launcher, full), rest);
    assert_eq!(launcher.detail_add.as_ref().unwrap().query, "Zoom");
    assert!(launcher.profile_detail);
    assert!(launcher.escape());
    assert!(launcher.detail_add.is_none() && launcher.profile_detail);
}

#[test]
fn android_add_ime_lifts_only_the_sheet_for_small_and_large_keyboards() {
    use super::phone_add::AddCommand;
    let size = [411, 914];
    let focus = ButtonId::DetailAdd(AddCommand::Focus);
    let mut launcher = android_add_fixture(size);
    launcher.motion.on.set(false);
    launcher.open_player_detail();
    click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs)));
    launcher.set_offline_qa_add_ime_measured(true);
    click_button(&mut launcher, size, focus);
    launcher.typed("Zoom");
    let paint_underlay = |launcher: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            launcher.draw(ui);
            let blur_at = ui.batch.blur_at as usize;
            assert!(blur_at > 0, "background renders before the Add overlay");
            ui.batch.vertices[..blur_at].iter()
                .map(|v| (v.pos.map(f32::to_bits), v.color))
                .collect::<Vec<_>>()
        })
    };
    let control = |launcher: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            let density = ui.density;
            let controls = launcher.layout(&mut Canvas::Hit(ui));
            let hit = controls.iter().find(|hit| hit.id == focus).expect("Add query is visible");
            assert!(controls.iter().all(|hit| matches!(hit.id, ButtonId::DetailAdd(_))));
            (density, hit.y, hit.h)
        })
    };
    let underlay = paint_underlay(&launcher);
    let (density, rest, field_height) = control(&launcher);
    for px in [104, 215, 320] {
        assert!(launcher.set_android_add_ime_occlusion(px));
        assert_eq!(paint_underlay(&launcher), underlay, "keyboard cannot move the route behind Add");
        let (_, lifted, height) = control(&launcher);
        assert_eq!(height, field_height);
        let expected = (px as f32 / density - launcher.safe.bottom).max(0.0);
        assert!((rest - lifted - expected).abs() < 0.05, "{px}: expected {expected}, got {}", rest - lifted);
        assert!(launcher.set_android_add_ime_occlusion(0));
        assert_eq!(control(&launcher), (density, rest, field_height));
        assert_eq!(launcher.detail_add.as_ref().unwrap().query, "Zoom");
    }
}

#[test]
fn android_portrait_detail_all_is_default_and_scopes_typed_inventory() {
    use super::phone_mod_actions::Command;
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.open_player_detail();
    assert!(l.phone_detail_all.selected);
    let root = tempfile::tempdir().unwrap();
    for (profile, file) in [
        ("orchard", "resourcepacks/Local pack.zip"),
        ("orchard", "shaderpacks/Local shader.hshader"),
        ("orchard", "resourcepacks/Not a pack.txt"),
        ("another", "resourcepacks/Wrong profile.zip"),
    ] {
        let path = crate::launcher_backend::profile_dir(root.path(), profile).join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, []).unwrap();
    }
    l.pack_root = Some(root.path().to_path_buf());
    let (files, mods) = l.detail_all_inventory("orchard");
    assert_eq!(files[0], ["Local pack.zip"]);
    assert_eq!(files[1], ["Local shader.hshader"]);
    assert!(!mods.is_empty());
    assert_eq!(mods.iter().map(|m| &m.info.id).collect::<std::collections::HashSet<_>>().len(), mods.len());
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let ordered = [
            ButtonId::DetailAllContent,
            ButtonId::SelectProfileContent(ProfileContent::Packs),
            ButtonId::SelectProfileContent(ProfileContent::Shaders),
            ButtonId::SelectProfileContent(ProfileContent::Mods),
            ButtonId::SortContents,
        ];
        let xs = ordered.map(|id| hits.iter().find(|h| h.id == id).unwrap().x);
        assert!(xs.windows(2).all(|x| x[0] < x[1]));
        assert!(!hits.iter().any(|h| h.id == ButtonId::SelectProfileContent(ProfileContent::Imported)),
            "the chips have no Imported tab");
        let imported = ButtonId::PhoneImported(super::phone_imported::Command::Open);
        assert_eq!(hits.iter().filter(|h| h.id == imported).count(), 1,
            "only the toolbar action owns Imported");
    });
    l.feed_scroll.set(10_000.0);
    assert!(shown(&l, size).iter().any(|id| matches!(id, ButtonId::PhoneModAction(Command::OpenDetails(_)))));
    assert_hits_fit_without_overlap(&l, size, "All installed rows");
    l.feed_scroll.set(0.0);
    // Exercise the local state dispatcher; a category change in the real app keeps its usual catalog behavior.
    l.pack_root = None;
    assert_eq!(click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Packs)), None);
    assert!(!l.phone_detail_all.selected);
    click_button(&mut l, size, ButtonId::DetailAllContent);
    assert!(l.phone_detail_all.selected && l.profile_detail && l.route == Route::Home);
    assert!(!l.file_busy && !l.wants_text());
}


#[test]
fn android_portrait_detail_tools_keep_local_actions_and_image_share() {
    use super::{phone_add::AddCommand, phone_detail::Command as DetailCommand};
    let packs = ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs));
    use super::phone_imported::Command as ImportCommand;
    let imported = ButtonId::PhoneImported(ImportCommand::Open);
    for size in [[260, 760], [320, 680], [384, 856], [411, 914]] {
        let mut launcher = android_add_fixture(size);
        launcher.open_player_detail();
        launcher.handle_button(ButtonId::SelectProfileContent(ProfileContent::Packs));
        assert_hits_fit_without_overlap(&launcher, size, "Android portrait Detail controls");
        let (plus, import, share, discovery, more) = with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            let find = |id| *hits.iter().find(|hit| hit.id == id).unwrap();
            let plus = find(packs);
            let import = find(imported);
            let more = find(ButtonId::ProfileOptions);
            let back = find(launcher.mobile_detail_back());
            assert_eq!(hits.iter().filter(|hit| hit.id == ButtonId::ProfileOptions).count(), 1);
            assert_eq!(more.y, back.y);
            assert_eq!(more.w, back.w);
            assert!(more.x + more.w + back.x <= ui.w + 0.02,
                "{size:?}: the trailing target stays on the safe rail");
            assert!(more.x + more.w <= ui.w - launcher.safe.right + 0.02);
            let cover = find(ButtonId::EditIcon);
            assert!(!cover.contains((more.x + 22.0, more.y + 22.0)));
            let search = find(ButtonId::OpenPhoneInstalledFromToolbar);
            assert!(!hits.iter().any(|h| h.id == ButtonId::OpenPhoneInstalled));
            assert!(!hits.iter().any(|h| h.id == ButtonId::SearchInstalled));
            let sort = find(ButtonId::SortContents);
            // Which Play/Install id the fixture exposes depends on its installed state.
            let play = *hits.iter().find(|hit| {
                matches!(hit.id, ButtonId::PlaySelected | ButtonId::InstallSelected) && hit.w == 51.0
            }).expect("portrait toolbar retains its primary action on narrow screens");
            // The Add in the tools and the empty tab's own Discover button.
            let adds = hits.iter().filter(|hit| hit.id == packs).count();
            assert_eq!(adds, 2, "{size:?}: a full Discover button fits above the mini player");
            let discovery = *hits.iter().filter(|hit| hit.id == packs).last().unwrap();
            let share = find(ButtonId::PhoneDetail(DetailCommand::ToolbarShare));
            assert_eq!(plus.w, 44.0, "circular control must replace the former wide pill");
            assert_eq!(import.y, plus.y);
            assert!(plus.x + plus.w <= import.x);
            assert!(more.y + more.h <= plus.y, "More left the action strip");
            assert_eq!(share.y, plus.y);
            assert!(share.x >= import.x + import.w && share.w >= 44.0 && share.h >= 44.0);
            assert!(search.x + search.w <= play.x && sort.y >= search.y + search.h);
            if size[0] == 260 {
                assert!(search.y >= plus.y + plus.h, "narrow row wraps rather than truncating the tools");
            }
            for hit in [plus, import, more, search, sort, play, discovery] {
                assert!(hit.w >= 44.0 && hit.h >= 44.0, "{size:?} {:?}", hit.id);
            }
            let tab = find(ButtonId::SelectProfileContent(ProfileContent::Packs));
            assert!(discovery.y > tab.y + tab.h && discovery.x >= tab.x);
            (plus, import, share, discovery, more)
        });

        let more_center = (more.x + 22.0, more.y + 22.0);
        assert_eq!(with_ui(size, more_center, |ui| launcher.click(ui)), None);
        assert!(matches!(&launcher.library.menu, Some(DesktopMenu::PhoneDetail(sheet))
            if sheet.profile_id == "orchard"));
        assert!(!launcher.profile_popup_open, "More must not open the profile chooser");
        assert!(launcher.escape());
        assert_eq!(with_ui(size, (share.x + 22.0, share.y + 22.0), |ui| launcher.click(ui)), None);
        // Inspect resting state, rather than input shielding during the opening transition.
        launcher.motion.on.set(false);
        let visible = shown(&launcher, size);
        for command in [super::phone_share::Command::CopyImage, super::phone_share::Command::Discord,
                        super::phone_share::Command::More] {
            assert!(visible.contains(&ButtonId::PhoneDetail(DetailCommand::Poster(command))));
        }
        assert!(launcher.profile_detail && launcher.detail_add.is_none() && !launcher.file_busy);
        assert!(launcher.escape());
        assert_eq!(with_ui(size, (plus.x + 22.0, plus.y + 22.0), |ui| launcher.click(ui)), None);
        assert_eq!(launcher.detail_add.as_ref().unwrap().profile_id, "orchard");
        assert!(launcher.escape());
        assert_eq!(with_ui(size, (discovery.x + 22.0, discovery.y + 22.0), |ui| launcher.click(ui)), None);
        assert_eq!(launcher.detail_add.as_ref().unwrap().kind, ProfileContent::Packs);
        assert!(launcher.escape());

        assert_eq!(with_ui(size, (import.x + 22.0, import.y + 22.0), |ui| launcher.click(ui)), None);
        assert!(launcher.profile_detail && launcher.route == Route::Home);
        assert_eq!(launcher.profile_content, ProfileContent::Packs, "manager preserves the album tab");
        assert!(launcher.phone_imported.is_some());
        assert!(!shown(&launcher, size).contains(&ButtonId::PhoneImported(ImportCommand::Select)));
        assert_eq!(launcher.backend.selected_profile(), "orchard");
        assert!(!launcher.installed_import_open && !launcher.file_busy,
            "the manager shortcut never opens a picker");
        assert_eq!(click_button(&mut launcher, size, ButtonId::PhoneImported(ImportCommand::Import)), None);
        assert!(launcher.installed_import_open, "the existing explicit Import remains reachable");
        assert!(launcher.escape());
        assert!(launcher.phone_imported.is_some());
        assert!(launcher.escape());
        assert!(launcher.phone_imported.is_none() && launcher.profile_content == ProfileContent::Packs);
    }
}

#[test]
fn android_portrait_import_shortcut_is_not_added_to_vanilla_or_landscape() {
    use super::phone_add::AddCommand;
    let imported = ButtonId::SelectProfileContent(ProfileContent::Imported);
    for (size, vanilla) in [([411, 914], true), ([844, 390], false)] {
        let mut launcher = android_add_fixture(size);
        if vanilla {
            launcher.backend.select_profile(VANILLA).unwrap();
        }
        launcher.open_player_detail();
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            // Vanilla upright has the filter chips, landscape keeps its tabs.
            assert_eq!(hits.iter().filter(|hit| hit.id == imported).count(), usize::from(!vanilla),
                "{size:?}: only the existing Imported tab may be present");
            assert!(!hits.iter().any(|hit| hit.id ==
                ButtonId::PhoneImported(super::phone_imported::Command::Open)));
            let add = hits.iter().find(|hit| hit.id ==
                ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs))).unwrap();
            if vanilla {
                assert_eq!(add.w, 44.0, "Android portrait retains the compact Plus");
            } else {
                assert!(add.w >= 88.0, "landscape retains its old pill");
            }
        });
    }
}

#[test]
fn android_portrait_profile_menu_stays_scoped_to_detail_and_preserves_its_commands() {
    use super::phone_detail::Command;
    let command = ButtonId::PhoneDetail;
    for size in [[260, 760], [411, 914]] {
        let mut launcher = android_add_fixture(size);
        launcher.motion.on.set(false); // A sheet takes no taps while it slides in.
        launcher.open_player_detail();
        let origin = launcher.profile_content;
        assert_eq!(click_button(&mut launcher, size, ButtonId::ProfileOptions), None);
        assert!(matches!(&launcher.library.menu, Some(DesktopMenu::PhoneDetail(sheet)) if sheet.profile_id == "orchard"));
        assert_hits_fit_without_overlap(&launcher, size, "Android portrait Profile Options");
        let dismiss_at = with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            let (x, y, w, h) = launcher.library.menu_bounds.get().unwrap();
            assert_eq!((x, w), (0.0, ui.w), "sheet is full width");
            assert!((y + h - ui.h).abs() < 0.01, "sheet reaches the window bottom");
            assert_eq!(
                hits.iter().map(|hit| hit.id).collect::<Vec<_>>(),
                [Command::Share, Command::AddContent, Command::Pin, Command::Name, Command::Cover, Command::Delete].map(command),
                "pin immediately follows Add; the destructive action is last",
            );
            for hit in &hits {
                assert!(hit.y > y && hit.y + hit.h <= ui.h - launcher.safe.bottom);
                assert!(hit.w >= 44.0 && hit.h >= 44.0);
            }
            (ui.w * 0.5, y - 12.0)
        });
        assert_eq!(with_ui(size, dismiss_at, |ui| launcher.click(ui)), None);
        assert!(launcher.library.menu.is_none() && launcher.profile_detail);
        assert_eq!(launcher.profile_content, origin);
        assert!(!launcher.file_busy && !launcher.install_modal_open);

        click_button(&mut launcher, size, ButtonId::ProfileOptions);
        assert!(launcher.escape(), "Back dismisses only the sheet");
        assert!(launcher.library.menu.is_none() && launcher.profile_detail);

        click_button(&mut launcher, size, ButtonId::ProfileOptions);
        let pin = command(Command::Pin);
        let was_pinned = launcher.pinned("orchard");
        assert_eq!(click_button(&mut launcher, size, pin), None);
        assert_eq!(launcher.pinned("orchard"), !was_pinned);
        assert!(launcher.library.menu.is_none() && launcher.profile_detail);

        click_button(&mut launcher, size, ButtonId::ProfileOptions);
        assert_eq!(click_button(&mut launcher, size, command(Command::Name)), None);
        assert!(matches!(launcher.library.menu.as_ref(), Some(DesktopMenu::ProfileForm { id: Some(id), .. }) if id == "orchard"));
        assert!(launcher.escape());

        click_button(&mut launcher, size, ButtonId::ProfileOptions);
        let before_delete = launcher.backend.profiles();
        assert_eq!(click_button(&mut launcher, size, command(Command::Delete)), None);
        assert_eq!(launcher.confirm_remove_profile.as_ref().map(|v| v.0.as_str()), Some("orchard"));
        assert_eq!(launcher.backend.profiles(), before_delete, "Delete still needs confirmation");
        click_button(&mut launcher, size, ButtonId::CancelRemoveProfile);
        assert!(launcher.confirm_remove_profile.is_none() && launcher.profile_detail);

        click_button(&mut launcher, size, ButtonId::ProfileOptions);
        launcher.backend.select_profile(VANILLA).unwrap();
        with_ui(size, (0.0, 0.0), |ui| {
            assert!(launcher.layout(&mut Canvas::Hit(ui)).is_empty(), "stale sheet has no commands");
        });
        assert!(launcher.escape());
    }
}

#[test]
fn android_portrait_vanilla_sheet_keeps_only_vanilla_commands() {
    let size = [411, 914];
    let mut launcher = android_add_fixture(size);
    launcher.motion.on.set(false); // A sheet takes no taps while it slides in.
    launcher.backend.select_profile(VANILLA).unwrap();
    launcher.open_player_detail();
    click_button(&mut launcher, size, ButtonId::ProfileOptions);
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        use super::phone_detail::Command;
        assert_eq!(
            hits.iter().map(|hit| hit.id).collect::<Vec<_>>(),
            [Command::Share, Command::AddContent, Command::Pin].map(ButtonId::PhoneDetail),
        );
        assert!(hits.iter().all(|h| h.h >= 44.0));
    });
}

#[test]
fn android_vanilla_context_rejects_legacy_create_and_profiles_toolbar_still_opens() {
    use super::phone_detail::Command::CreateProfile;
    use super::phone_profile_create::Command::{Modded, Open, Vanilla};
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.motion.on.set(false);
    l.test_android_profile_create = true;
    l.backend.select_profile(VANILLA).unwrap();
    l.open_player_detail();
    click_button(&mut l, size, ButtonId::ProfileOptions);
    assert!(!shown(&l, size).contains(&ButtonId::PhoneDetail(CreateProfile)));
    l.handle_phone_detail(CreateProfile, (411.0, 914.0));
    assert!(l.phone_profile_create.is_none(), "stale action must not open a chooser");
    assert!(l.escape());
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::PhoneProfileCreate(Open));
    assert_eq!(shown(&l, size), [Modded, Vanilla].map(ButtonId::PhoneProfileCreate));
}


const ANDROID_DRAWER_ACTIONS: [ButtonId; 8] = [
    ButtonId::TogglePhoneAccountShelf,
    ButtonId::SwitchAccount(1),
    ButtonId::AddAccount,
    ButtonId::OpenMeridianDiscord,
    ButtonId::OpenHealthModal,
    ButtonId::OpenLog,
    ButtonId::PhoneUpdates(super::phone_updates::Command::Open),
    ButtonId::OpenSettings,
];

fn android_account_fixture() -> MobileLauncher {
    android_shelf_fixture(2, 0)
}

fn android_shelf_fixture(count: usize, active: usize) -> MobileLauncher {
    let profiles = (0..22).map(|i| Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: if i == 0 { VANILLA.into() } else { format!("profile-{i}") },
        name: format!("Fixture {i:02}"),
        description: String::new(),
        mods: i,
        size: 11_200_000,
        worlds: 2,
        state: ProfileState::Installed,
    }).collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: (0..count).map(|i| Account::Offline { name: format!("Fixture{i}") }).collect(),
        active: Some(active),
        setup: Setup::Ready,
        profiles,
        ..StubBackend::default()
    }));
    l.motion.on.set(false);
    l.test_android_account_drawer = true;
    l.set_safe_insets(SafeInsets { top: 24.0, bottom: 28.0, left: 0.0, right: 0.0 });
    l
}

fn account_route_vertices(
    launcher: &MobileLauncher,
    size: [u32; 2],
) -> Vec<([u32; 2], [u32; 2], u32, u32, [u32; 2], u32)> {
    with_ui(size, (0.0, 0.0), |ui| {
        launcher.layout(&mut Canvas::Draw(ui));
        ui.batch.vertices.iter().map(|v| (
            v.pos.map(f32::to_bits), v.uv.map(f32::to_bits), v.color, v.depth.to_bits(),
            v.glint_uv.map(f32::to_bits), v.text,
        )).collect()
    })
}

#[test]
fn a_held_button_is_drawn_pressed_and_nothing_else_changes() {
    let size = [411, 914];
    let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
    l.backend.sign_in_offline("Fixture").unwrap();
    l.test_android_add_sheet = true;
    l.motion.on.set(false);
    let draw = |l: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
        l.draw(ui);
        ui.batch.vertices.iter().map(|v| (v.pos.map(f32::to_bits), v.color)).collect::<Vec<_>>()
    });
    let rest = draw(&l);
    let hit = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui))).into_iter()
        .find(|hit| hit.id == ButtonId::OpenMods).unwrap();
    l.press((hit.x + hit.w * 0.5, hit.y + hit.h * 0.5));
    let held = draw(&l);
    assert_eq!(held.len(), rest.len());
    let changed = held.iter().zip(&rest).filter(|(held, rest)| held != rest).count();
    assert!(changed > 0 && changed < rest.len() / 4, "{changed} of {}", rest.len());
    // Lifted without a tap: as before at once.
    l.release(false);
    assert_eq!(draw(&l), rest);
}

#[test]
fn android_portrait_account_drawer_keeps_every_background_vertex_and_route() {
    for (size, density) in [([360, 800], 1.0), ([411, 914], 1.0), ([1080, 2400], 2.625), ([800, 1200], 1.0)] {
        crate::ui_theme::set_min_density(density);
        for destination in [ButtonId::GoHome, ButtonId::SearchLibrary, ButtonId::OpenMods, ButtonId::OpenSkins] {
            let mut l = android_account_fixture();
            click_button(&mut l, size, destination);
            match destination {
                ButtonId::GoHome => {
                    l.feed_filter = Some(ProfileContent::Packs);
                }
                ButtonId::SearchLibrary => {
                    click_button(&mut l, size, ButtonId::FocusModSearch);
                    l.typed("Fixture");
                    l.phone_search_filter = Some(super::PhoneSearchGroup::Profiles);
                }
                ButtonId::OpenMods => {
                    // The wide portrait layout offers its inline avatar but has no Profiles
                    // header search control; do not manufacture one in a production route test.
                    if shown(&l, size).contains(&ButtonId::ToggleProfileSearch) {
                        click_button(&mut l, size, ButtonId::ToggleProfileSearch);
                        l.typed("Fixture");
                    }
                }
                _ => l.skin_yaw = 1.4,
            }
            shown(&l, size);
            l.feed_scroll.set(l.feed_limit.get().min(83.0));
            let before = account_route_vertices(&l, size);
            assert!(!before.is_empty());
            let origin = l.route;
            let routes = (
                l.browsing, l.profile_detail, l.mod_search_focused, l.library.search_open,
                l.library.search_focused, l.feed_filter, l.phone_search_filter,
            );
            let scroll = l.feed_scroll.get();
            let search = (l.phone_search_query.clone(), l.library.query.clone());
            let selected = (l.backend.active_account(), l.backend.selected_profile());

            let avatar_ids = shown(&l, size);
            assert!(avatar_ids.contains(&ButtonId::OpenPhoneAccountDrawer), "{size:?} {destination:?}: {avatar_ids:?}");
            let home = with_ui(size, (0.0, 0.0), |ui| {
                let hits = l.layout(&mut Canvas::Hit(ui));
                let hit = hits.iter().find(|h| h.id == ButtonId::GoHome).unwrap();
                (hit.x + 16.0, hit.y + hit.h * 0.5)
            });
            click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
            let ids = shown(&l, size);
            assert_eq!(ids, ANDROID_DRAWER_ACTIONS, "{size:?}");
            let open = account_route_vertices(&l, size);
            assert!(open.len() > before.len());
            let (geometry, height) = l.phone_accounts_bounds.get().unwrap();
            let dx = with_ui(size, (0.0, 0.0), |ui| {
                assert!(ui.w - geometry.revealed() >= 44.0);
                (geometry.revealed() * ui.density).round() / ui.batch.scale
            });
            assert!(dx > 0.0);
            for (i, (&original, actual)) in before.iter().zip(&open).enumerate() {
                // Exactly one uniform horizontal translation. No Y, UV, color, depth,
                // text, dock or header changes are allowed under the scrim.
                let mut pushed = original;
                pushed.0[0] = (f32::from_bits(original.0[0]) + dx).to_bits();
                assert_eq!(*actual, pushed, "{size:?} {destination:?} at vertex {i}");
            }
            assert_eq!(l.route, origin);
            assert!(!l.wants_text());

            // Search, profile scroll and the Skins model may not move behind an open drawer.
            l.typed("unintended\n");
            l.backspace();
            l.drag_from((l.phone_accounts_bounds.get().unwrap().0.w + 2.0, 200.0));
            l.scroll(-300.0, -300.0);
            l.wheel((25.0, 200.0), -300.0);
            assert_eq!(l.feed_scroll.get(), scroll);
            if destination == ButtonId::OpenSkins {
                assert_eq!(l.skin_yaw, 1.4);
            }

            // Neither empty panel space nor the visible slice of the pushed Home
            // button may pass a tap through to the dock.
            with_ui(size, (25.0, home.1), |ui| assert!(l.click(ui).is_none()));
            assert!(l.phone_accounts_block_input());
            if destination == ButtonId::GoHome || destination == ButtonId::OpenMods {
                let at = (geometry.revealed() + home.0, home.1);
                assert!(!geometry.contains(at, height));
                with_ui(size, at, |ui| {
                    assert!(at.0 < ui.w);
                    assert!(l.click(ui).is_none());
                });
            } else {
                assert!(l.escape());
            }
            assert_eq!(l.route, origin);
            assert_eq!((
                l.browsing, l.profile_detail, l.mod_search_focused, l.library.search_open,
                l.library.search_focused, l.feed_filter, l.phone_search_filter,
            ), routes);
            assert_eq!((l.phone_search_query.clone(), l.library.query.clone()), search);
            assert_eq!((l.backend.active_account(), l.backend.selected_profile()), selected);
            assert_eq!(account_route_vertices(&l, size), before);
        }
    }
    crate::ui_theme::set_min_density(1.0);
}

#[test]
fn android_portrait_inline_shelf_and_settings_preserve_their_origin() {
    let size = [411, 914];
    let mut l = android_account_fixture();
    click_button(&mut l, size, ButtonId::SearchLibrary);
    click_button(&mut l, size, ButtonId::FocusModSearch);
    l.typed("Fixture");
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    assert_eq!(shown(&l, size), ANDROID_DRAWER_ACTIONS);
    click_button(&mut l, size, ButtonId::TogglePhoneAccountShelf);
    assert_eq!(l.route, Route::Mods);
    assert!(l.browsing);
    let collapsed = shown(&l, size);
    assert_eq!(collapsed[0], ButtonId::TogglePhoneAccountShelf);
    assert_eq!(&collapsed[1..], &ANDROID_DRAWER_ACTIONS[3..]);
    assert_hits_fit_without_overlap(&l, size, "collapsed account drawer");
    click_button(&mut l, size, ButtonId::TogglePhoneAccountShelf);
    assert_eq!(shown(&l, size), ANDROID_DRAWER_ACTIONS);
    assert_eq!(l.backend.active_account(), Some(0));
    click_button(&mut l, size, ButtonId::OpenSettings);
    assert_eq!(l.route, Route::Settings);
    assert!(!l.phone_accounts_block_input());
    assert!(l.escape());
    assert_eq!(l.route, Route::Mods);
    assert!(l.browsing);
    assert_eq!(l.phone_search_query, "Fixture");
}

#[test]
fn android_portrait_account_drawer_and_header_use_the_same_offline_skin() {
    let size = [411, 914];
    let mut l = MobileLauncher::new_offline_qa();
    l.test_android_account_drawer = true;
    l.motion.on.set(false);
    let player = l.backend.account().unwrap();
    assert!(l.backend.player_head(&player).is_none());
    let face = l.backend.cached_player_head(&player).unwrap();
    let sample = (4 * 8 + 4) * 4;
    let [r, g, b, a] = face[sample..sample + 4].try_into().unwrap();
    let ink = crate::ui_theme::color::hex(
        (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b), a,
    );
    let before = account_route_vertices(&l, size);
    assert!(before.iter().any(|v| v.2 == ink));
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    let open = account_route_vertices(&l, size);
    assert!(open[before.len()..].iter().any(|v| v.2 == ink));
    click_button(&mut l, size, ButtonId::TogglePhoneAccountShelf);
    let collapsed = account_route_vertices(&l, size);
    assert!(collapsed[before.len()..].iter().any(|v| v.2 == ink));
    assert!(!shown(&l, size).contains(&ButtonId::AddAccount));
}

#[test]
fn android_portrait_account_card_direct_add_returns_to_drawer_without_auto_signin() {
    for size in [[320, 640], [384, 856], [411, 914]] {
        let mut l = android_account_fixture();
        click_button(&mut l, size, ButtonId::OpenSkins);
        let before = account_route_vertices(&l, size);
        click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
        assert_hits_fit_without_overlap(&l, size, "portrait drawer");
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let g = l.phone_accounts_bounds.get().unwrap().0;
            assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), ANDROID_DRAWER_ACTIONS);
            let (header, alternate, add) = (hits[0], hits[1], hits[2]);
            assert_eq!((header.x, header.y, header.w, header.h), (g.content_x, g.content_y + 4.0, g.content_w, 64.0));
            assert_eq!((alternate.x, alternate.y), (header.x, header.y + header.h));
            assert_eq!((add.x, add.y), (alternate.x + alternate.w, alternate.y));
            assert_eq!((alternate.h, add.h), (72.0, 72.0));
            assert!(hits.iter().all(|h| h.h >= 44.0 && h.w >= 44.0));
            for (i, hit) in hits[3..].iter().enumerate() {
                assert_eq!((hit.x, hit.w), (g.content_x, g.content_w));
                assert_eq!(hit.y, g.content_y + 140.0 + 48.0 * i as f32);
                assert_eq!(hit.h, 48.0);
            }
            // Host layers preceding this draw must not move with the app.
            ui.rounded(7.0, 8.0, 10.0, 10.0, 0.0, 0xffffffff);
            let marker = ui.batch.vertices[0].pos;
            l.layout(&mut Canvas::Draw(ui));
            assert_eq!(ui.batch.vertices[0].pos, marker);
            // The filled Discord silhouette remains centered on the first utility.
            let discord = hits[3];
            let mut extent = (f32::MAX, f32::MIN);
            for v in &ui.batch.vertices {
                let [x, y] = v.pos.map(|p| p * ui.batch.scale / ui.density);
                if v.color == super::widgets::palette::text()
                    && (x - discord.x - 20.0).abs() <= 15.0
                    && (y - discord.y - discord.h * 0.5).abs() <= 14.0
                {
                    extent = (extent.0.min(x), extent.1.max(x));
                }
            }
            assert!(extent.1 - extent.0 >= 22.0, "incomplete Discord glyph");
            assert!(((extent.1 + extent.0) * 0.5 - discord.x - 20.0).abs() <= 1.0);
        });
        let g = l.phone_accounts_bounds.get().unwrap().0;
        with_ui(size, (g.content_x + 34.0, g.content_y + 35.0), |ui| {
            assert!(l.click(ui).is_none()); // Fold the shelf, never launch auth.
        });
        assert!(!shown(&l, size).contains(&ButtonId::AddAccount));
        click_button(&mut l, size, ButtonId::TogglePhoneAccountShelf);
        assert_eq!(l.route, Route::Skins);
        assert!(!l.adding_account);
        assert_eq!(shown(&l, size), ANDROID_DRAWER_ACTIONS);
        for via_back in [false, true] {
            assert!(click_button(&mut l, size, ButtonId::AddAccount).is_none());
            assert!(l.adding_account);
            assert!(!l.phone_accounts_block_input());
            assert!(matches!(l.backend.sign_in(), SignIn::Idle));
            assert!(shown(&l, size).contains(&ButtonId::SignInMicrosoft));
            if via_back {
                assert!(l.escape());
            } else {
                click_button(&mut l, size, ButtonId::CancelAddAccount);
            }
            assert_eq!(l.route, Route::Skins);
            assert!(!l.adding_account);
            assert!(l.phone_accounts_add_origin.is_none());
            assert_eq!(shown(&l, size), ANDROID_DRAWER_ACTIONS);
            assert_eq!(l.backend.active_account(), Some(0));
        }
        assert!(l.escape());
        assert_eq!(account_route_vertices(&l, size), before);
    }
}

#[test]
fn android_portrait_shelf_places_add_after_alternates_and_caps_at_five() {
    for size in [[260, 760], [320, 640], [411, 914]] {
        for count in 1..=5 {
            for active in 0..count {
                let mut l = android_shelf_fixture(count, active);
                click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
                let mut expected = vec![ButtonId::TogglePhoneAccountShelf];
                expected.extend((0..count).filter(|&i| i != active).map(ButtonId::SwitchAccount));
                if count < 5 { expected.push(ButtonId::AddAccount); }
                expected.extend_from_slice(&ANDROID_DRAWER_ACTIONS[3..]);
                assert_eq!(shown(&l, size), expected, "{size:?} {count} active={active}");
                assert_hits_fit_without_overlap(&l, size, "inline shelf");
                with_ui(size, (0.0, 0.0), |ui| {
                    let hits = l.layout(&mut Canvas::Hit(ui));
                    let header = hits[0];
                    let menu_start = hits.len() - 5;
                    let shelf = &hits[1..menu_start];
                    if count == 1 {
                        let add = shelf[0];
                        assert_eq!((add.x, add.w, add.h), (header.x, header.w, 50.0));
                        assert_eq!(hits[menu_start].y, add.y + add.h);
                        assert!(add.contains((add.x + add.w - 1.0, add.y + 25.0)));
                    } else {
                        assert!(shelf.iter().all(|hit| hit.h == 72.0));
                        assert_eq!(hits[menu_start].y, l.phone_accounts_bounds.get().unwrap().0.content_y + 140.0);
                    }
                    assert!(hits[menu_start..].iter().all(|hit| hit.h == 48.0));
                    let mut x = header.x;
                    for hit in shelf {
                        assert_eq!((hit.x, hit.y), (x, hits[0].y + hits[0].h));
                        assert!(hit.w >= 44.0 && hit.h >= 44.0 && hit.x + hit.w <= hits[0].x + hits[0].w);
                        x += hit.w;
                    }
                });
                if count == 5 {
                    assert!(l.click_phone_accounts(Some(ButtonId::AddAccount), (0.0, 0.0)).is_none());
                    assert!(l.handle_button(ButtonId::AddAccount).is_none());
                    assert!(l.phone_accounts_block_input() && !l.adding_account);
                }
                if count > 1 {
                    let target = (active + 1) % count;
                    let before = l.backend.accounts();
                    click_button(&mut l, size, ButtonId::SwitchAccount(target));
                    assert_eq!(l.backend.active_account(), Some(target));
                    assert_eq!(l.backend.accounts(), before);
                    assert!(!l.phone_accounts_block_input() && !l.adding_account);
                    assert_eq!(l.route, Route::Home);
                }
            }
        }
    }
}

#[test]
fn android_portrait_legacy_shelves_keep_every_account_reachable_inline() {
    let size = [320, 640];
    for count in [6, 12] {
        let mut l = android_shelf_fixture(count, 3);
        let before = l.backend.accounts();
        click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
        let initial = shown(&l, size);
        let g = l.phone_accounts_bounds.get().unwrap().0;
        let shelf = (g.content_x + 32.0, g.content_y + 95.0);
        l.drag_from((g.w + 1.0, shelf.1));
        l.scroll(-100.0, 0.0);
        assert_eq!(shown(&l, size), initial);
        l.drag_from(shelf);
        l.scroll(-100.0, 0.0);
        assert_ne!(shown(&l, size), initial);
        l.wheel(shelf, 48.0);
        assert_eq!(shown(&l, size), initial);
        let mut indices = Vec::new();
        for _ in 0..(count - 1).div_ceil(3) {
            let ids = shown(&l, size);
            assert!(ids.contains(&ButtonId::AccountsNext) && ids.contains(&ButtonId::OpenMeridianDiscord));
            assert!(!ids.iter().any(|id| matches!(id, ButtonId::RemoveAccount(_) | ButtonId::AddAccount)));
            indices.extend(ids.into_iter().filter_map(|id| match id {
                ButtonId::SwitchAccount(index) => Some(index),
                _ => None,
            }));
            assert_hits_fit_without_overlap(&l, size, "legacy inline shelf");
            click_button(&mut l, size, ButtonId::AccountsNext);
        }
        assert_eq!(indices, (0..count).filter(|&i| i != 3).collect::<Vec<_>>());
        assert_eq!(shown(&l, size), initial);
        assert_eq!(l.backend.accounts(), before);
        assert_eq!(l.backend.active_account(), Some(3));
        assert!(l.escape() && !l.phone_accounts_block_input());
        click_button(&mut l, [856, 384], ButtonId::OpenAccountSwitcher);
        assert!(!shown(&l, [856, 384]).contains(&ButtonId::AddAccount));
    }
}

#[test]
fn android_portrait_single_account_menu_waits_for_compact_row_repaint() {
    let size = [411, 914];
    let mut l = android_account_fixture();
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    account_route_vertices(&l, size);
    let g = l.phone_accounts_bounds.get().unwrap().0;
    let at = (g.content_x + 32.0, g.content_y + 123.0);
    with_ui(size, at, |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        assert!(hits.iter().any(|h| h.id == ButtonId::SwitchAccount(1) && h.contains(at)));
    });
    l.backend.remove_account(1).unwrap(); // Stub: the previous tile now overlaps the first menu row.
    with_ui(size, at, |ui| assert!(l.click(ui).is_none()));
    assert!(l.phone_accounts_block_input() && !l.adding_account);
    account_route_vertices(&l, size);
    with_ui(size, at, |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        assert!(hits.iter().any(|h| h.id == ButtonId::OpenMeridianDiscord && h.contains(at)));
    });
}

#[test]
fn android_portrait_shelf_rejects_changed_identity_until_repaint() {
    let size = [411, 914];
    let mut l = android_shelf_fixture(4, 1);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    account_route_vertices(&l, size);
    l.backend.remove_account(0).unwrap(); // Stub only: indices and active identity shifted.
    assert_eq!(l.backend.active_account(), Some(0));
    click_button(&mut l, size, ButtonId::SwitchAccount(1));
    assert_eq!(l.backend.active_account(), Some(0));
    assert!(l.phone_accounts_block_input());
    click_button(&mut l, size, ButtonId::AddAccount);
    assert!(!l.adding_account && l.phone_accounts_block_input());
    account_route_vertices(&l, size);
    click_button(&mut l, size, ButtonId::SwitchAccount(1));
    assert_eq!(l.backend.active_account(), Some(1));
    assert!(!l.phone_accounts_block_input());
}

#[test]
fn android_add_waits_for_explicit_provider_completion_not_shelf_growth_or_restore() {
    let size = [411, 914];
    let owner = Account::Microsoft { name: "Owner".into() };
    let existing = Account::Microsoft { name: "Existing".into() };
    let backend = |active, state| Box::new(StubBackend {
        accounts: vec![owner.clone(), existing.clone()],
        active: Some(active),
        sign_in: state,
        setup: Setup::Ready,
        ..StubBackend::default()
    });
    let mut l = android_account_fixture();
    l.backend = backend(0, SignIn::Done(owner.clone()));
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    click_button(&mut l, size, ButtonId::AddAccount);
    l.poll();
    assert!(l.adding_account && l.phone_add_pending.is_none());
    assert!(shown(&l, size).contains(&ButtonId::SignInMicrosoft));
    let mut unrelated = l.backend.accounts();
    unrelated.push(Account::Offline { name: "Unrelated".into() });
    assert!(l.is_onboarding(&unrelated), "shelf growth is not auth completion");

    click_button(&mut l, size, ButtonId::SignInMicrosoft);
    assert_eq!(l.phone_add_pending, Some(super::SignInProvider::Microsoft));
    l.backend = backend(0, SignIn::Failed("Fixture refusal".into()));
    l.poll();
    assert!(l.adding_account && l.phone_add_pending.is_none());
    l.handle_button(ButtonId::RetrySignIn);
    assert_eq!(l.phone_add_pending, Some(super::SignInProvider::Microsoft));
    l.backend = backend(1, SignIn::Done(existing.clone()));
    l.poll();
    assert_eq!(l.backend.accounts().len(), 2, "refresh reuses a slot");
    assert_eq!(l.backend.account(), Some(existing));
    assert!(!l.adding_account && l.phone_add_pending.is_none());
    assert!(l.phone_accounts_add_origin.is_none() && l.auth_form.is_none());
    assert_eq!(l.route, Route::Home);
    assert!(!shown(&l, size).contains(&ButtonId::SignInMicrosoft));
}

#[test]
fn android_add_rejects_unbound_terminal_states_and_cancel_returns_to_origin() {
    let size = [411, 914];
    let owner = Account::Microsoft { name: "Owner".into() };
    let backend = |state| Box::new(StubBackend {
        accounts: vec![owner.clone()],
        active: Some(0),
        sign_in: state,
        setup: Setup::Ready,
        ..StubBackend::default()
    });
    for terminal in [
        SignIn::Idle,
        SignIn::Done(Account::Ely { name: "Owner".into() }),
        SignIn::Done(Account::Microsoft { name: "SomebodyElse".into() }),
        SignIn::Failed("Refused".into()),
    ] {
        let mut l = android_account_fixture();
        l.backend = backend(SignIn::Idle);
        click_button(&mut l, size, ButtonId::OpenSkins);
        click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
        click_button(&mut l, size, ButtonId::AddAccount);
        click_button(&mut l, size, ButtonId::SignInMicrosoft);
        l.backend = backend(terminal);
        l.poll();
        assert!(l.adding_account && l.phone_add_pending.is_none());
        l.backend = backend(SignIn::Done(owner.clone()));
        l.poll();
        assert!(l.adding_account, "a later background restore cannot consume a failed Add");
        click_button(&mut l, size, ButtonId::SignInMicrosoft);
        assert!(l.escape()); // Cancel the provider only.
        assert!(l.adding_account && l.phone_add_pending.is_none());
        assert!(l.escape()); // Return to the same drawer, not an Accounts subpage.
        assert!(!l.adding_account && l.phone_accounts_block_input());
        assert_eq!(l.route, Route::Skins);
        assert_eq!(l.backend.account(), Some(owner.clone()));
    }
}

#[test]
fn android_add_ely_refusal_preserves_active_and_retry_requires_explicit_submission() {
    let size = [411, 914];
    let mut l = android_account_fixture();
    let before = l.backend.account();
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    click_button(&mut l, size, ButtonId::AddAccount);
    click_button(&mut l, size, ButtonId::OpenElyEntry);
    l.ely_username = "FixtureEly".into();
    l.ely_password = "badpass".into(); // Stub's simulated rejection, never sent.
    l.submit_ely();
    assert!(l.adding_account && l.phone_add_pending.is_none());
    assert_eq!(l.backend.account(), before);
    l.handle_button(ButtonId::RetrySignIn);
    assert!(l.adding_account && l.phone_add_pending.is_none());
    assert_eq!(l.auth_form, Some(AuthForm::Ely));
    l.ely_password = "fixture".into();
    l.submit_ely();
    assert!(!l.adding_account && l.phone_add_pending.is_none());
    assert_eq!(l.backend.account(), Some(Account::Ely { name: "FixtureEly".into() }));
    assert!(l.ely_password.is_empty() && l.ely_otp.is_empty());
}

#[test]
fn android_add_never_adopts_an_existing_restore_or_its_device_code() {
    let size = [411, 914];
    for status in [SignIn::Starting, SignIn::Code { url: "fixture".into(), code: "fixture".into() }] {
        let owner = Account::Microsoft { name: "Owner".into() };
        let mut l = android_account_fixture();
        l.backend = Box::new(StubBackend {
            accounts: vec![owner.clone()], active: Some(0), sign_in: status.clone(),
            setup: Setup::Ready, ..StubBackend::default()
        });
        click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
        click_button(&mut l, size, ButtonId::AddAccount);
        let ids = shown(&l, size);
        assert!(ids.contains(&ButtonId::SignInMicrosoft) && ids.contains(&ButtonId::CancelAddAccount));
        assert!(!ids.contains(&ButtonId::CancelSignIn));
        assert_eq!(l.handle_button(ButtonId::OpenBrowserUrl), None);
        assert_eq!(l.handle_button(ButtonId::CopySignInCode), None);
        assert_eq!(l.handle_button(ButtonId::CancelSignIn), None);
        assert_eq!(l.handle_button(ButtonId::RetrySignIn), None);
        assert!(l.escape() && l.phone_accounts_block_input() && !l.adding_account);
        assert_eq!(l.backend.sign_in(), status, "Back preserves the restoration worker");
        assert_eq!(l.backend.account(), Some(owner));
    }
}

#[test]
fn android_first_login_still_shows_progress_and_add_only_shows_its_own_failures() {
    let size = [411, 914];
    let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
    l.test_android_account_drawer = true;
    l.motion.on.set(false);
    click_button(&mut l, size, ButtonId::SignInMicrosoft);
    assert!(shown(&l, size).contains(&ButtonId::CancelSignIn));
    assert!(l.escape() && l.backend.sign_in() == SignIn::Idle);

    let backend = |state| Box::new(StubBackend {
        accounts: vec![Account::Microsoft { name: "Owner".into() }], active: Some(0),
        sign_in: state, setup: Setup::Ready, ..StubBackend::default()
    });
    let mut l = android_account_fixture();
    l.backend = backend(SignIn::Starting);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    click_button(&mut l, size, ButtonId::AddAccount);
    l.backend = backend(SignIn::Failed("Background restore".into()));
    l.poll();
    assert!(!shown(&l, size).contains(&ButtonId::RetrySignIn));
    click_button(&mut l, size, ButtonId::SignInMicrosoft);
    assert!(shown(&l, size).contains(&ButtonId::CancelSignIn));
    l.backend = backend(SignIn::Failed("Explicit Add".into()));
    l.poll();
    assert!(l.phone_add_pending.is_none() && shown(&l, size).contains(&ButtonId::RetrySignIn));
    click_button(&mut l, size, ButtonId::RetrySignIn);
    assert!(l.phone_add_pending.is_some() && !l.phone_add_failed);
}

#[test]
fn android_account_drawer_does_not_replace_onboarding_landscape_or_desktop() {
    let mut l = android_account_fixture();
    for size in [[856, 384], [914, 411]] {
        assert!(!shown(&l, size).contains(&ButtonId::OpenPhoneAccountDrawer));
        click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
        assert_eq!(l.route, Route::AccountSwitcher);
        assert!(!l.phone_accounts_block_input());
        assert!(l.escape());
        assert_eq!(l.route, Route::Home);
    }
    l.set_desktop(true);
    assert!(!shown(&l, [411, 914]).contains(&ButtonId::OpenPhoneAccountDrawer));
    let mut welcome = MobileLauncher::new(Box::new(StubBackend::default()));
    welcome.test_android_account_drawer = true;
    assert!(!shown(&welcome, [411, 914]).contains(&ButtonId::OpenPhoneAccountDrawer));
    assert!(shown(&welcome, [411, 914]).contains(&ButtonId::SignInMicrosoft));
}

#[path = "profile_views_tests.rs"]
mod profile_views_tests;
#[path = "profile_create_tests.rs"]
mod profile_create_tests;

#[path = "phone_updates_tests.rs"]
mod phone_updates_tests;

#[path = "phone_detail_tests.rs"]
mod phone_detail_tests;

#[test]
fn android_portrait_detail_rhythm_adjusts_regular_proportions_and_preserves_compact_targets() {
    use super::{
        phone_add::AddCommand,
        widgets::palette,
    };
    use crate::ui_theme::Face;
    let add = ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs));
    let mut observed = Vec::new();
    for (size, full) in [([320, 680], false), ([384, 800], false), ([411, 914], true)] {
        let mut l = android_add_fixture(size);
        l.motion.on.set(false);
        l.test_android_profile_create = true;
        l.open_player_detail();
        assert_hits_fit_without_overlap(&l, size, "portrait Detail rhythm");
        let extras = with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Draw(ui));
            let find = |id| *hits.iter().find(|hit| hit.id == id).unwrap();
            let cover = find(ButtonId::EditIcon);
            let back = find(l.mobile_detail_back());
            let more = find(ButtonId::ProfileOptions);
            let base_y = l.safe.top + 10.0;
            assert_eq!(back.y, more.y);
            assert!((base_y - 4.01..=base_y - 0.99).contains(&back.y) && back.y >= l.safe.top);
            assert!((base_y..=base_y + 8.51).contains(&cover.y));
            assert_eq!((back.w, back.h, more.w, more.h), (44.0, 44.0, 44.0, 44.0));
            assert!(cover.x + 0.02 >= back.x + back.w + 7.0 && cover.x + cover.w + 7.0 <= more.x + 0.02);
            assert!(back.x >= 6.0 && more.x + more.w <= ui.w - 6.0);
            let optical = ((cover.y - base_y) / 8.5).clamp(0.0, 1.0);
            let bottom = cover.y - 7.5 * optical
                + cover.h * (1.0 - 0.02 * optical) / (1.0 - 0.01 * optical);
            let action = find(add);
            let packs = find(ButtonId::SelectProfileContent(ProfileContent::Packs));
            // The page opens on All, which lists what is installed: one Add, above the tabs.
            assert_eq!(hits.iter().filter(|h| h.id == add).count(), 1);
            assert!(action.y + action.h <= packs.y);
            let delta = action.y - bottom - 102.0 - 3.0 * optical;
            assert!((-0.01..=42.01).contains(&delta), "{size:?} {delta}");
            if full {
                assert!((delta - 42.0).abs() < 0.01);
                // The old cap was the smaller of the width and 40% of the
                // viewport ending 14dp above the mini-player's body hit.
                // The hit itself sits 7dp lower than the line the layout measures from.
                let available = find(ButtonId::OpenActiveProfile).y - 7.0 - 14.0 - base_y;
                let baseline = (ui.w * 0.65).min(available * 0.40);
                assert!((cover.w - baseline * 0.99).abs() < 0.01,
                    "cover stays one percent inside the width/height cap: {} vs {baseline}", cover.w);
                assert!((cover.y - base_y - 8.5).abs() < 0.01);
                assert!((back.x - 14.25).abs() < 0.01 && (ui.w - more.x - more.w - 14.25).abs() < 0.01);
                assert!((back.y - base_y + 4.0).abs() < 0.01);
            }
            if size == [320, 680] {
                assert!(delta.abs() < 0.01, "keep a full Discover hit");
                assert_eq!((cover.y, back.y), (base_y, base_y - 1.0));
            }

            // Verify the actual text emitted at the title, byline and version coordinates,
            // not only the planned layout struct or the independently-sampled toolbar hit.
            let x = if size[0] >= 360 { 16.0 } else { 12.0 };
            let ink0 = palette::text();
            let ink1 = palette::body();
            let meta = format!("Minecraft {} · {}", horizon_core::VANILLA_VERSION, "No playtime recorded");
            let before = ui.batch.vertices.len();
            let bottom = bottom + 4.75 * optical;
            for (face, px, h, tx, y, ink, text) in [
                (Face::SemiBold, 24.0, 30.0, x, bottom + 18.0 + delta * 12.0 / 42.0, ink0, "Cherry Grove"),
                (Face::SemiBold, 14.0, 24.0, x + 27.0, bottom + 47.0 + delta * 22.0 / 42.0, ink0, "Fixture"),
                (Face::Regular, 13.0, 20.0, x, bottom + 72.0 + delta * 32.0 / 42.0, ink1, meta.as_str()),
            ] {
                let start = ui.batch.vertices.len();
                ui.text_line(face, px, h, tx, y, ink, text);
                let compare = |a: &crate::hud::HudVertex, b: &crate::hud::HudVertex| {
                    a.pos.iter().zip(b.pos).all(|(x, y)| (*x - y).abs() < 0.02)
                        && a.uv == b.uv && a.color == b.color
                };
                let line = &ui.batch.vertices[start..];
                assert!(!line.is_empty() && ui.batch.vertices[..before].windows(line.len())
                    .any(|probe| probe.iter().zip(line).all(|(a, b)| compare(a, b))),
                    "{size:?}: the expected visible text row was not painted at y={y} for {text}");
            }
            delta
        });
        observed.push(extras);
        println!("{size:?}: Detail toolbar added {extras:.2} dp");
        click_button(&mut l, size, ButtonId::ProfileOptions);
        assert!(matches!(l.library.menu, Some(DesktopMenu::PhoneDetail(_))) && l.escape());
        // An empty tab offers Discover under the tabs.
        click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Packs));
        let discover = with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let tab = *hits.iter().find(|h| h.id == ButtonId::SelectProfileContent(ProfileContent::Packs)).unwrap();
            let adds: Vec<_> = hits.iter().filter(|h| h.id == add).copied().collect();
            assert_eq!(adds.len(), 2, "{size:?}: a full Discover button fits above the mini player");
            assert!(adds[1].y > tab.y + tab.h && adds[1].h >= 44.0 && adds[1].w >= 44.0);
            adds[1]
        });
        let p = (discover.x + discover.w * 0.5, discover.y + discover.h * 0.5);
        assert!(with_ui(size, p, |ui| l.click(ui)).is_none());
        assert!(l.detail_add.as_ref().is_some_and(|sheet| sheet.kind == ProfileContent::Packs));
        assert!(l.escape());
        click_button(&mut l, size, ButtonId::BackFromPlayer);
        assert!(!l.profile_detail, "actual Back still dismisses Detail");
    }
    assert!(observed.windows(2).all(|p| p[0] < p[1]), "intermediate viewport compresses continuously: {observed:?}");
}

#[test]
fn android_portrait_home_announcement_matches_width_height_heading_and_metadata() {
    use super::{home, widgets::palette};
    use crate::ui_theme::{Face, color};
    for size in [[320, 720], [384, 856], [411, 914], [416, 924]] {
        let mut l = MobileLauncher::new_offline_qa();
        l.motion.on.set(false);
        l.set_safe_insets(SafeInsets { top: 30.0, bottom: 24.0, left: 0.0, right: 0.0 });
        let hit = |launcher: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            let cards = hits.iter().filter(|h| h.id == ButtonId::OpenAnnouncementMenu).collect::<Vec<_>>();
            assert_eq!(cards.len(), 1, "a single genuine announcement, not a second menu hit");
            let recent = hits.iter().find(|h| matches!(h.id, ButtonId::SelectProfile(_))).unwrap();
            (*cards[0], recent.y + recent.h)
        });
        let (legacy, legacy_recents_bottom) = hit(&l);
        l.test_android_add_sheet = true;
        let (current, recents_bottom) = hit(&l);
        let width = (size[0] as f32 * 0.85).min(348.0);
        let photo = width * 9.0 / 16.0;
        let meta = current.y + photo + 8.0;
        assert_eq!(current.x, legacy.x);
        assert!((current.w - width).abs() < 0.02);
        assert!((current.h - photo - 56.0).abs() < 0.02);
        // The Android Home header is 8dp tighter than the old one, so everything below moves up.
        assert!((legacy_recents_bottom - recents_bottom - 8.0).abs() < 0.02);
        assert!((current.y - recents_bottom - (22.0 + 41.0)).abs() < 0.02);
        assert!((current.y - legacy.y - (16.0 - 5.0 - 8.0)).abs() < 0.02);
        if size == [411, 914] {
            assert!((current.w - legacy.w - 16.0).abs() < 0.02);
            assert!((photo - (legacy.h - 52.0) - 7.0).abs() < 0.02);
        }

        // Compare expected geometry against actual Home paint, including the rounded
        // image atlas bands, unchanged GitHub mark and circular backing, and row glyphs.
        with_ui(size, (0.0, 0.0), |ui| {
            crate::ui_theme::reset_atlas();
            l.layout(&mut Canvas::Draw(ui));
            let original = ui.batch.vertices.len();
            let x = current.x;
            let y = current.y;
            let check = |ui: &mut Ui, label: &str, paint: &dyn Fn(&mut Ui)| {
                let start = ui.batch.vertices.len();
                paint(ui);
                let expected = &ui.batch.vertices[start..];
                let matches = |a: &crate::hud::HudVertex, b: &crate::hud::HudVertex| {
                    // The feed's quad clip can recompute UV endpoints by a few ulps.
                    a.color == b.color && a.uv.iter().zip(b.uv).all(|(m, n)| (*m - n).abs() < 0.000001)
                        && a.pos.iter().zip(b.pos).all(|(m, n)| (*m - n).abs() < 0.02)
                };
                assert!(!expected.is_empty() && ui.batch.vertices[..original].windows(expected.len())
                    .any(|actual| actual.iter().zip(expected).all(|(a,b)| matches(a,b))), "{size:?} {label}");
            };
            check(ui, "heading to image lead", &|p| {
                p.text_line(Face::SemiBold, 20.0, 40.0, x, y - 41.0, palette::text(), "Announcements");
            });
            check(ui, "16:9 photo is the actual painted asset", &|p| p.launcher_photo_rounded(x, y, width, photo, 10.0));
            check(ui, "44dp fully circular source avatar", &|p| p.rounded(x, meta, 44.0, 44.0, 22.0, color::hex(0x26262b, 255)));
            check(ui, "same GitHub shape optically centered", &|p| home::news_github_mark(p, x + 10.0, meta + 10.0, 24.0, palette::text()));
            check(ui, "14dp title", &|p| {
                p.text_line(Face::SemiBold, 14.0, 19.0, x + 53.0, meta + 1.0, palette::text(), &home::release_announcement_title());
            });
            check(ui, "secondary line at tightened spacing", &|p| {
                p.text_line(Face::Regular, 13.0, 18.0, x + 53.0, meta + 20.0, palette::value(), &home::release_announcement_metadata());
            });
            check(ui, "three dots inset 13 and spaced 8dp", &|p| {
                for y in [meta + 14.0, meta + 22.0, meta + 30.0] {
                    p.rounded(x + width - 14.5, y - 1.5, 3.0, 3.0, 1.5, palette::value());
                }
            });
        });
        for at in [
            (current.x + current.w * 0.5, current.y + photo * 0.5),
            (current.x + current.w - 13.0, meta + 22.0),
        ] {
            assert_eq!(with_ui(size, at, |ui| l.click(ui)), None);
            assert!(l.announcement_menu_open && shown(&l, size).contains(&ButtonId::ReleaseNotes));
            assert!(l.escape());
        }
        assert_eq!(l.route, Route::Home);
        println!("{size:?}: {width:.2} x {photo:.2}dp art, 22dp Recents break, 41dp heading band, 44dp source avatar");
    }
}

#[test]
fn android_portrait_home_paints_feed_under_the_dock_without_more_taps() {
    use super::{HitRect, color};
    use horizon_client_render::pack_browser::{Browser, Hit, ProjectType};
    use ProfileContent::Packs;
    let tile_name = "Footer test pack";
    let hash = tile_name.bytes().fold(0usize, |s, b| s.wrapping_mul(31).wrapping_add(b as usize));
    let tile_ink = color::hex([0x734068, 0x3c466d, 0x6e492c, 0x266258, 0x634682, 0x345879][hash % 6], 255);
    crate::ui_theme::set_min_density(1.0);
    for size @ [w, h] in [[320, 680], [384, 856], [411, 914]] {
        let mut l = android_add_fixture(size);
        l.motion.on.set(false);
        l.test_android_account_drawer = true;
        l.set_safe_insets(SafeInsets { top: 24.0, bottom: 28.0, ..SafeInsets::default() });
        l.feed_filter = Some(Packs);
        let mut packs = Browser::for_project(ProjectType::ResourcePack);
        packs.hits = (0..18).map(|i| Hit {
            id: format!("pack-{i}"),
            title: tile_name.into(),
            author: "QA Artist".into(),
            description: ["world textures", "chat interface", "fixture"][i / 6].into(),
            downloads: 0,
            icon_url: String::new(),
        }).collect();
        l.discovery.push(packs);
        let (first, play, log, nav) = with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let find = |id| *hits.iter().find(|hit| hit.id == id).unwrap_or_else(|| panic!("{size:?}: missing {id:?}"));
            let play = *hits.iter().find(|hit| matches!(hit.id, ButtonId::InstallSelected | ButtonId::PlaySelected))
                .expect("the mini-player keeps a real launch/setup target");
            (find(ButtonId::FindProject(Packs, 0)), play,
                find(ButtonId::OpenLog), find(ButtonId::GoHome))
        });
        let legacy_limit = l.feed_limit.get();
        let bottom = h as f32 - 28.0;
        let dock_y = bottom - 69.0;
        let touch_bottom = play.y - 14.0; // 2dp player ink inset + old 12dp page clearance.
        let shelf_pitch = first.w + 61.0 + 46.0;
        let last_art_bottom = first.y + shelf_pitch * 2.0 + first.w;
        let scroll = (last_art_bottom - (dock_y + 34.0)).clamp(0.0, (legacy_limit - 1.0).max(0.0));
        assert!(scroll > 0.0 && scroll < legacy_limit);
        l.feed_scroll.set(scroll);
        let packed_hits = |hits: Vec<HitRect>| {
            hits.into_iter().map(|v| (v.id, v.x, v.y, v.w, v.h)).collect::<Vec<_>>()
        };
        let frame = with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            let covered = hits.iter().filter(|s| matches!(s.id, ButtonId::FindProject(Packs, _)));
            assert!(covered.clone().all(|s| s.y + s.h <= touch_bottom + 0.02));
            assert!(!covered.clone().any(|s| s.contains((first.x + 12.0, dock_y + 8.0))));
            assert!(!covered.clone().any(|s| s.contains((nav.x + nav.w * 0.5, nav.y + nav.h * 0.5))));
            assert!(play.h >= 44.0 && nav.w >= 48.0 && nav.h >= 48.0);
            assert_eq!(packed_hits(l.layout(&mut Canvas::Draw(ui))), packed_hits(hits));
            assert_eq!(l.feed_limit.get(), legacy_limit);
            assert_eq!(l.feed_scroll.get(), scroll);
            let k = ui.batch.scale / ui.density;
            let scrim_rgb = super::palette::bg_outer() & 0x00ff_ffff;
            let feed = ui.batch.vertices.iter().enumerate().filter(|(_, v)| {
                v.color == tile_ink && v.pos[1] * k > dock_y + 22.0
            }).map(|(i, v)| {
                assert!(v.pos[1] * k <= bottom + 0.51, "{size:?}: feed crossed safe bottom");
                i
            }).last().expect("a real cached Discover tile paints behind the nav icons");
            let scrim = ui.batch.vertices.iter().enumerate().find(|(i, v)| {
                *i > feed && v.color & 0x00ff_ffff == scrim_rgb && (180..245).contains(&(v.color >> 24))
                    && (dock_y..bottom).contains(&(v.pos[1] * k))
            }).expect("translucent dock fades over, rather than beneath, actual feed");
            assert!(ui.batch.vertices[scrim.0 + 1..].iter().any(|v|
                v.color == super::palette::text() && (nav.x..nav.x + nav.w).contains(&(v.pos[0] * k))
                    && (nav.y..nav.y + nav.h).contains(&(v.pos[1] * k))),
                "{size:?}: nav ink stays above the scrim");
            assert!((ui.w - w as f32).abs() < 1.0);
            account_route_vertices(&l, size)
        });

        with_ui(size, (first.x + 12.0, dock_y + 8.0), |ui| assert!(l.click(ui).is_none()));
        assert_eq!(l.route, Route::Home);
        assert!(!l.catalog_open && !l.profile_detail && !l.log_open);
        with_ui(size, (log.x + 22.0, log.y + 22.0), |ui| assert!(l.click(ui).is_none()));
        assert!(l.log_open, "the exact old mini-player action still works");
        // The game log is a bottom sheet: it dims the completed shell and leaves it sharp.
        let blur = with_ui(size, (0.0, 0.0), |ui| {
            l.draw(ui);
            ui.batch.blur_at as usize
        });
        assert_eq!(blur, 0, "{size:?}: a sheet does not blur the shell");
        let modal = account_route_vertices(&l, size);
        assert!(modal.len() > frame.len());
        assert_eq!(&modal[..frame.len()], &frame, "{size:?}: the shell under the sheet is unchanged");
        assert!(l.escape());
        assert_eq!(account_route_vertices(&l, size), frame);
        click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
        let drawer = account_route_vertices(&l, size);
        let dx = with_ui(size, (0.0, 0.0), |ui| {
            let (geometry, _) = l.phone_accounts_bounds.get().unwrap();
            (geometry.revealed() * ui.density).round() / ui.batch.scale
        });
        assert!(drawer.len() > frame.len());
        assert!(frame.iter().zip(&drawer).all(|(a, b)| {
            let mut pushed = *a;
            pushed.0[0] = (f32::from_bits(a.0[0]) + dx).to_bits();
            pushed == *b
        }), "{size:?}: account drawer shifts the composited underlay rigidly");
        assert!(l.escape());
        assert_eq!(account_route_vertices(&l, size), frame);
    }
}

#[test]
fn android_album_chips_keep_search_next_to_play_and_sort_scoped() {
    use super::ProfileContent::*;
    for size in [[260, 760], [320, 680], [411, 914]] {
        let mut l = android_add_fixture(size);
        l.motion.on.set(false);
        l.open_player_detail();
        for (kind, choices) in [(Packs, 2), (Shaders, 2), (Mods, 4)] {
            click_button(&mut l, size, ButtonId::SelectProfileContent(kind));
            let search_before = l.installed_search.clone();
            let profile = l.backend.selected_profile();
            click_button(&mut l, size, ButtonId::SortContents);
            assert!(l.installed_sort_open && l.profile_detail);
            let hits = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
            assert_eq!(hits.len(), choices);
            assert!(hits.iter().all(|h| h.h >= 44.0 && h.w >= 44.0
                && matches!(h.id, ButtonId::SetInstalledOrder(_) | ButtonId::ToggleInstalledEnabled)));
            click_button(&mut l, size, ButtonId::SetInstalledOrder(InstalledOrder::Name));
            assert!(!l.installed_sort_open && l.profile_detail && l.profile_content == kind);
            assert_eq!(l.backend.selected_profile(), profile);
            assert_eq!(l.installed_search, search_before);
        }
        // Imported has no chip: the toolbar's download button opens its own page.
        assert!(!shown(&l, size).contains(&ButtonId::SelectProfileContent(Imported)));
        click_button(&mut l, size, ButtonId::PhoneImported(super::phone_imported::Command::Open));
        assert!(l.phone_imported.is_some() && l.profile_content == Mods);
        assert!(l.escape() && l.phone_imported.is_none() && l.profile_detail);
    }
}


#[test]
fn android_portrait_add_browse_find_keeps_the_profile_and_keyboard_draft() {
    use super::phone_add::AddCommand;
    let size = [411, 914];
    let focus = ButtonId::DetailAdd(AddCommand::Focus);
    let mut l = android_add_fixture(size);
    l.test_android_add_pages = true;
    l.open_player_detail();
    click_button(&mut l, size, ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs)));
    let bounds = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            let h = ui.h;
            let density = ui.density;
            let hits = l.layout(&mut Canvas::Hit(ui));
            assert!(hits.iter().all(|hit| matches!(hit.id, ButtonId::DetailAdd(_))));
            let chips: Vec<_> = hits.iter().filter_map(|hit| match hit.id {
                ButtonId::DetailAdd(AddCommand::Select(kind)) => Some((kind, hit)),
                _ => None,
            }).collect();
            let tabs = !chips.is_empty();
            if tabs {
                assert_eq!(chips.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
                    [ProfileContent::Packs, ProfileContent::Shaders, ProfileContent::Mods]);
                assert!(chips.iter().all(|(_, hit)| hit.w >= 44.0 && hit.h >= 50.0));
                assert!(chips.windows(2).all(|pair| pair[1].1.x - (pair[0].1.x + pair[0].1.w) >= 9.9));
            }
            let field = hits.iter().find(|hit| hit.id == focus).unwrap();
            assert_eq!(field.h, 50.0);
            (h, density, field.y + field.h, tabs)
        })
    };
    click_button(&mut l, size, ButtonId::DetailAdd(AddCommand::Select(ProfileContent::Shaders)));
    let session = l.detail_add.as_ref().unwrap().session;
    let rest = bounds(&l);
    // The field rests 8 dp above the fixture's 34 dp bottom inset.
    assert!(rest.3 && (rest.0 - rest.2 - 42.0).abs() < 0.01, "{}", rest.0 - rest.2);
    assert!(!l.wants_text(), "Browse never opens the keyboard");
    l.set_offline_qa_add_ime_measured(true);
    click_button(&mut l, size, focus);
    assert!(l.wants_text(), "only tapping the pill focuses catalogue input");
    let first_focus = l.android_add_find_ime_ticket().unwrap();
    l.typed("Zoom");
    for keyboard in [110, 255, 336] {
        l.set_android_add_ime_occlusion(keyboard);
        let lifted = bounds(&l);
        assert!(!lifted.3);
        assert!((lifted.0 - keyboard as f32 / lifted.1 - lifted.2 - 16.0).abs() < 0.1);
    }
    assert!(l.release_android_detail_add_ime());
    assert_eq!(l.android_add_find_ime_ticket(), None);
    l.set_android_add_ime_occlusion(0);
    assert!(!bounds(&l).3);
    assert_eq!(l.detail_add.as_ref().unwrap().query, "Zoom");
    assert!(l.escape()); // Find -> Browse, keeps the same Add session.
    assert!(bounds(&l).3 && !l.wants_text());
    let browse = l.detail_add.as_ref().unwrap();
    assert_eq!(browse.session, session);
    assert_eq!(browse.kind, ProfileContent::Shaders);
    click_button(&mut l, size, focus);
    assert_ne!(l.android_add_find_ime_ticket().unwrap(), first_focus);
    assert_eq!(l.detail_add.as_ref().unwrap().query, "Zoom");
    // The real app has no measured flag, only the keyboard's height: closed, the field goes back.
    l.set_offline_qa_add_ime_measured(false);
    l.set_android_add_ime_occlusion(336);
    l.set_android_add_ime_occlusion(0);
    assert!(l.android_add_keyboard_closed() && !l.wants_text());
    let closed = bounds(&l);
    assert!((closed.0 - closed.2 - 42.0).abs() < 0.01, "{closed:?}");
    let back = ButtonId::DetailAdd(AddCommand::PageBack);
    click_button(&mut l, size, back);
    assert!(bounds(&l).3);
    click_button(&mut l, size, back);
    assert!(l.detail_add.is_none() && l.profile_detail);
    assert_eq!(click_button(&mut l, size, ButtonId::PhoneImported(super::phone_imported::Command::Open)), None);
    assert!(l.phone_imported.is_some() && l.detail_add.is_none());
    assert!(!l.installed_import_open && !l.file_busy);
}

#[test]
fn android_landscape_mods_stays_in_scoped_add_with_local_rows() {
    use super::phone_add::AddCommand as Cmd;
    let size = [844, 390];
    let mut launcher = android_add_fixture(size);
    launcher.test_android_add_pages = true;
    launcher.motion.on.set(false);
    click_button(&mut launcher, size, ButtonId::SearchLibrary);
    click_button(&mut launcher, size, ButtonId::Discover(ProfileContent::Mods));
    let sheet = launcher.detail_add.as_ref().unwrap();
    assert_eq!(sheet.profile_id, "orchard");
    assert_eq!(sheet.kind, ProfileContent::Mods);
    let ids = shown(&launcher, size);
    assert!(ids.contains(&ButtonId::DetailAdd(Cmd::Submit)));
    assert!(ids.iter().all(|id| matches!(id, ButtonId::DetailAdd(_))));
    assert!(launcher.phone_browsing() && !launcher.legacy_mods);
    assert_hits_fit_without_overlap(&launcher, size, "landscape inline mod catalogue");
    assert!(launcher.escape() && launcher.phone_browsing() && launcher.detail_add.is_none());
}

#[test]
fn android_typed_mod_result_tap_matches_keyboard_and_preserves_search() {
    for size in [[411, 914], [844, 390]] {
        let mut launcher = android_add_fixture(size);
        launcher.motion.on.set(false);
        click_button(&mut launcher, size, ButtonId::SearchLibrary);
        click_button(&mut launcher, size, ButtonId::FocusModSearch);
        let search = launcher.backend.mod_search();
        let ModSearch::Done(rows) = &search else { panic!("missing offline fixture"); };
        let title = &rows[0].name;
        launcher.typed(title);
        click_button(&mut launcher, size, ButtonId::FilterPhoneSearch(Some(super::PhoneSearchGroup::Mods)));
        let owner = launcher.backend.selected_profile();
        assert_eq!(launcher.phone_search_target(), Some(ButtonId::OpenRegistryModDetails(0)));

        assert_eq!(click_button(&mut launcher, size, ButtonId::FindProject(ProfileContent::Mods, 0)), None);
        assert!(launcher.phone_browsing() && !launcher.legacy_mods && !launcher.mod_search_focused);
        assert!(launcher.mod_details.as_ref().is_some_and(|detail| detail.id == rows[0].id));
        assert_eq!(launcher.phone_search_query, *title);
        assert_eq!(launcher.backend.mod_search(), search);
        assert_eq!(launcher.backend.selected_profile(), owner);
        assert!(launcher.escape());
        assert!(launcher.phone_browsing() && launcher.mod_details.is_none());
        assert_eq!(launcher.phone_search_filter, Some(super::PhoneSearchGroup::Mods));
        assert_eq!(launcher.phone_search_query, *title);
        assert!(shown(&launcher, size).contains(&ButtonId::FindProject(ProfileContent::Mods, 0)));
    }
}

#[test]
fn android_global_search_focus_replaces_browse_and_dock_then_back_restores_them() {
    let full = [411, 914];
    for focused in [[411, 914], [411, 530], [411, 280]] {
        let mut l = android_add_fixture(full);
        l.motion.on.set(false);
        click_button(&mut l, full, ButtonId::SearchLibrary);
        assert!(shown(&l, full).contains(&ButtonId::Discover(ProfileContent::Packs)));
        click_button(&mut l, full, ButtonId::FocusModSearch);
        let hits = shown(&l, focused);
        assert!(hits.contains(&ButtonId::ClosePhoneBrowseSearch));
        assert!(hits.contains(&ButtonId::FocusModSearch));
        assert!(!hits.contains(&ButtonId::Discover(ProfileContent::Packs)));
        assert!(!hits.contains(&ButtonId::GoHome));
        assert!(hits.iter().any(|id| matches!(id, ButtonId::SelectProfile(_))));
        l.typed("vanilla");
        assert!(shown(&l, focused).contains(&ButtonId::ClearPhoneSearch));
        // Putting the keyboard away brings the tabs back under the results, not Browse's header.
        l.set_keyboard_open(true);
        assert!(!shown(&l, focused).contains(&ButtonId::GoHome));
        l.set_keyboard_open(false);
        let hits = shown(&l, full);
        assert!(hits.contains(&ButtonId::GoHome) && hits.contains(&ButtonId::ClosePhoneBrowseSearch));
        assert!(!hits.contains(&ButtonId::OpenAccountSwitcher));
        l.mod_search_focused = false; // platform keyboard gone, results still open
        assert!(shown(&l, full).contains(&ButtonId::ClosePhoneBrowseSearch));
        assert!(l.escape());
        assert!(l.phone_browsing() && l.phone_search_query.is_empty());
        assert!(shown(&l, full).contains(&ButtonId::Discover(ProfileContent::Packs)));
        click_button(&mut l, full, ButtonId::FocusModSearch);
        click_button(&mut l, focused, ButtonId::ClosePhoneBrowseSearch);
        assert!(l.phone_browsing() && !l.mod_search_focused);
    }
}

#[test]
fn android_portrait_search_tabs_and_profile_back_track_visible_pages() {
    use super::motion::PortraitPage::{Home, Other, ProfileDetail, Profiles, Search};

    let size = [411, 914];
    let state = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| l.draw(ui));
        let (now, before, _) = l.portrait_page_motion.get().unwrap();
        (now, before)
    };
    for (dest, page) in [(ButtonId::GoHome, Home), (ButtonId::OpenMods, Profiles), (ButtonId::OpenSkins, Other(Route::Skins))] {
        let mut l = android_add_fixture(size);
        l.motion.on.set(true);
        assert_eq!(state(&l), (Home, Home));
        click_button(&mut l, size, ButtonId::SearchLibrary);
        shown(&l, size);
        assert_eq!(l.portrait_page_motion.get().unwrap().0, Home, "hit-only layout cannot consume the animation");
        assert_eq!(state(&l), (Search, Home));
        click_button(&mut l, size, dest);
        assert_eq!(state(&l), (page, Search));
        if dest == ButtonId::OpenMods {
            assert_eq!(l.route, Route::Mods, "Search and Profiles share the base route");
            click_button(&mut l, size, ButtonId::SearchLibrary);
            assert_eq!(state(&l), (Search, Profiles));
        }
    }

    for system_back in [false, true] {
        let mut l = android_add_fixture(size);
        state(&l);
        l.navigate(ButtonId::SelectProfile(1));
        assert_eq!(state(&l), (ProfileDetail, Home));
        assert_eq!(l.route, Route::Home);
        if system_back {
            assert!(l.escape());
        } else {
            let back = l.mobile_detail_back();
            click_button(&mut l, size, back);
        }
        assert_eq!(l.route, Route::Home, "the Home back path keeps the base route");
        assert_eq!(state(&l), (Home, ProfileDetail));
    }
}

#[test]
fn android_portrait_add_browse_chips_and_back_rearm_paint_motion() {
    use super::motion::PortraitPage::{Add, ProfileDetail};
    use ProfileContent::{Mods, Packs, Shaders};
    let size = [411, 914];
    let mut launcher = android_add_fixture(size);
    launcher.motion.on.set(true);
    use super::phone_add::AddCommand;
    launcher.test_android_add_pages = true;
    launcher.backend.select_profile(VANILLA).unwrap();
    launcher.open_player_detail();
    let paint = |l: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| l.draw(ui));
    paint(&launcher);

    click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Open(Packs)));
    paint(&launcher);
    assert_eq!(launcher.portrait_page_motion.get().unwrap().0, Add);
    assert!(launcher.animating());
    for kind in [Shaders, Mods, Packs] {
        click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::Select(kind)));
        assert_eq!(launcher.detail_add.as_ref().unwrap().kind, kind);
        assert!(launcher.animating());
        paint(&launcher);
    }

    click_button(&mut launcher, size, ButtonId::DetailAdd(AddCommand::PageBack));
    assert!(launcher.detail_add.is_none());
    shown(&launcher, size);
    assert_eq!(launcher.portrait_page_motion.get().unwrap().0, Add);
    paint(&launcher);
    let (current, previous, _) = launcher.portrait_page_motion.get().unwrap();
    assert_eq!((current, previous), (ProfileDetail, Add));
    assert!(launcher.animating());
}

#[test]
fn mods_presentation_prefers_search_and_fences_the_android_catalogue() {
    let mut l = android_add_fixture([411, 914]);
    l.route = Route::Mods;
    for desktop in [false, true] {
        for legacy in [false, true] {
            for focused in [false, true] {
                l.desktop = desktop;
                l.legacy_mods = legacy;
                l.mod_search_focused = focused;
                l.catalog_open = true;
                l.browsing = true;
                assert_eq!(l.mods_presentation(), ModsPresentation::Search);
                assert!(!l.profiles_page());
                l.browsing = false;
                #[cfg(target_os = "android")]
                {
                    assert_eq!(l.mods_presentation(), ModsPresentation::Profiles);
                    assert!(l.profiles_page());
                    assert!(!l.desktop_catalogue_visible());
                }
                #[cfg(not(target_os = "android"))]
                {
                    let profiles = !desktop && !legacy && !focused;
                    assert_eq!(l.mods_presentation(), if profiles {
                        ModsPresentation::Profiles
                    } else {
                        ModsPresentation::LegacyCatalogue
                    });
                    assert_eq!(l.profiles_page(), profiles);
                    assert_eq!(l.desktop_catalogue_visible(), desktop);
                }
            }
        }
    }
    l.route = Route::Home;
    assert!(!l.profiles_page() && !l.desktop_catalogue_visible());
}

#[test]
fn stale_catalogue_renderer_and_both_callers_have_android_target_guards() {
    let dispatch = include_str!("mod.rs").replace("\r\n", "\n");
    let catalogue = include_str!("mods.rs").replace("\r\n", "\n");
    let gate = r#"#[cfg(not(target_os = "android"))]"#;
    assert!(catalogue.contains(&format!(
        "{gate}\nimpl MobileLauncher {{\n    #[allow(clippy::too_many_arguments)]\n    pub(super) fn draw_mods_view("
    )));
    assert!(dispatch.contains(&format!("}} else if catalog {{\n            {gate}\n            {{")));
    assert!(dispatch.contains(&format!(
        "{gate}\n                ModsPresentation::LegacyCatalogue => self.draw_mods_view("
    )));
    assert_eq!(dispatch.matches("self.draw_mods_view(").count(), 2);
}

#[test]
fn android_home_mod_cards_open_read_only_details_in_portrait_and_landscape() {
    for size in [[411, 914], [844, 390]] {
        let requests: Arc<Mutex<Vec<String>>> = Arc::default();
        let backend = StubBackend {
            accounts: vec![Account::Offline { name: "Fixture".into() }],
            active: Some(0),
            setup: Setup::Ready,
            search_requests: Some(Arc::clone(&requests)),
            ..StubBackend::default()
        };
        let mut l = MobileLauncher::new(Box::new(backend));
        l.motion.on.set(false);
        l.test_android_add_sheet = true;
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        l.handle_button(ButtonId::FeedFilter(Some(ProfileContent::Mods)));
        l.feed_scroll.set(3.0);
        let before = shown(&l, size);
        let scroll = l.feed_scroll.get();
        let selected = l.backend.selected_profile();
        let raw = ButtonId::FindProject(ProfileContent::Mods, 0);
        let card = ButtonId::OpenRegistryModDetails(0);
        assert!(before.contains(&card), "{size:?}: the Home card must expose details");
        assert!(!before.contains(&raw), "{size:?}: the Home card must not expose legacy FindProject");

        assert_eq!(click_button(&mut l, size, card), None);
        assert!(l.mod_details.as_ref().is_some_and(|m| m.id == "faster-chunks"));
        assert!(l.escape());
        assert_eq!(shown(&l, size), before);
        assert_eq!(l.feed_scroll.get(), scroll);
        assert_eq!(l.feed_filter, Some(ProfileContent::Mods));
        assert!(l.route == Route::Home && !l.legacy_mods && !l.browsing);
        assert_eq!(l.backend.selected_profile(), selected);
        assert!(requests.lock().unwrap().is_empty());

        // A queued old target or stale result index also cannot submit a search.
        assert_eq!(l.handle_button(raw), None);
        assert!(l.mod_details.as_ref().is_some_and(|m| m.id == "faster-chunks"));
        assert_eq!(l.handle_button(ButtonId::CloseModDetails), None);
        assert_eq!(l.handle_button(ButtonId::FindProject(ProfileContent::Mods, usize::MAX)), None);
        assert!(l.mod_details.is_none() && !l.legacy_mods && l.route == Route::Home);
        assert!(requests.lock().unwrap().is_empty());

        l.test_android_add_sheet = false;
        assert!(shown(&l, size).contains(&raw), "non-Android Home keeps its prior command");
    }
}

#[test]
fn offline_qa_pack_and_shader_fixtures_open_exact_add_rows_without_install_controls() {
    use super::phone_add::AddCommand;
    use super::phone_pack_install::Status;
    use horizon_client_render::pack_browser::ProjectType;

    let fixtures = [
        (ProfileContent::Packs, ProjectType::ResourcePack, "Birch", "qa-birch-pack"),
        (ProfileContent::Shaders, ProjectType::Shader, "Lantern", "qa-lantern-shader"),
    ];
    for size in [[411, 914], [844, 390]] {
        let mut l = MobileLauncher::new_offline_qa();
        l.test_android_add_sheet = true;
        l.test_android_add_pages = true;
        l.motion.on.set(false);
        l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
        assert!(l.pack_root.is_none() && l.prefs_dir.is_none());
        assert!(l.discovery_art.is_empty() && l.profile_pack_browser.is_none());
        assert_eq!(l.discovery.len(), 2);
        let owner = l.backend.selected_profile();
        for (i, (kind, project, query, identity)) in fixtures.into_iter().enumerate() {
            let browser = &l.discovery[i];
            assert_eq!(browser.project_type, project);
            assert_eq!(browser.hits.len(), 1);
            assert_eq!(browser.hits[0].id, identity);
            assert!(browser.hits[0].icon_url.is_empty());
            assert!(browser.query.is_empty() && !browser.busy && browser.installing.is_none());
            assert!(l.phone_pack_owner(&owner).is_none());
            assert_eq!(l.phone_pack_status(None, kind, identity), Status::Unavailable);
            for search in [false, true] {
                // The focused Search view has no dock: close it before the next round.
                if shown(&l, size).contains(&ButtonId::ClosePhoneBrowseSearch) {
                    click_button(&mut l, size, ButtonId::ClosePhoneBrowseSearch);
                }
                click_button(&mut l, size, if search { ButtonId::SearchLibrary } else { ButtonId::GoHome });
                if search {
                    click_button(&mut l, size, ButtonId::FocusModSearch);
                    if !l.phone_search_query.is_empty() {
                        click_button(&mut l, size, ButtonId::ClearPhoneSearch);
                    }
                    l.typed(query);
                    // Enter/search icon must neither open an installer nor submit a remote query.
                    l.typed("\n");
                    assert!(l.phone_browsing() && l.detail_add.is_none());
                    assert_eq!(l.phone_search_query, query);
                    assert!(!l.add_pack_search.busy());
                    // The Android host hides the OS keyboard first; compare with that resting layout.
                    l.mod_search_focused = false;
                } else {
                    l.handle_button(ButtonId::FeedFilter(Some(kind)));
                }
                let target = ButtonId::FindProject(kind, 0);
                let before = shown(&l, size);
                assert!(before.contains(&target), "{size:?} {kind:?}: cached card is reachable");
                // Going Home readies an idle pack list; the preview itself must not.
                assert!(l.profile_pack_browser.as_ref().is_none_or(|b| !b.busy && b.query.is_empty()));
                (l.profile_pack_browser, l.pack_view) = (None, None);
                assert_eq!(click_button(&mut l, size, target), None);
                let sheet = l.detail_add.as_ref().unwrap();
                assert_eq!(sheet.profile_id, owner);
                assert_eq!(sheet.kind, kind);
                assert_eq!(sheet.featured_pack_id(), Some(identity));
                let hits = shown(&l, size);
                assert!(hits.contains(&ButtonId::DetailAdd(AddCommand::Focus)));
                assert!(!hits.iter().any(|id| matches!(id,
                    ButtonId::DetailAdd(AddCommand::InstallPack(_)) | ButtonId::InstallProfilePack(_))));
                assert!(l.escape() && l.detail_add.is_none());
                assert_eq!(shown(&l, size), before);
                assert!(!l.add_pack_search.busy() && !l.pack_download_busy());
                assert!(l.pack_root.is_none() && l.profile_pack_browser.is_none());
            }
        }
    }
}

#[test]
fn global_search_resolves_the_same_typed_art_as_home_and_add() {
    use horizon_client_render::pack_browser::{Browser, Hit, ProjectType};
    let mut l = android_add_fixture([411, 914]);
    let hit = |id: &str| Hit {
        id: id.into(), title: "Same title".into(), author: "Fixture".into(),
        description: String::new(), downloads: 0, icon_url: String::new(),
    };
    // Provider order and identical display names must not exchange artwork.
    l.discovery = vec![Browser::for_project(ProjectType::Shader), Browser::for_project(ProjectType::ResourcePack)];
    l.discovery[0].hits = vec![hit("same-id")];
    l.discovery[1].hits = vec![hit("same-id"), hit("other-id"), hit("missing")];
    let sample = include_bytes!("offline_qa_sample_skin.png");
    for (kind, id) in [(ProjectType::Shader, "same-id"), (ProjectType::ResourcePack, "same-id"),
        (ProjectType::ResourcePack, "other-id")]
    {
        assert!(l.discovery_art.receive(kind, id.into(), sample));
    }
    assert!(l.discovery_art.receive_registry("same-id".into(), sample));
    let source = ModSearch::Done(vec![ModInfo {
        id: "same-id".into(), name: "Same title".into(), description: String::new(),
        version: "1".into(), size: 0,
    }]);
    let hits = l.browse_results(&[], &source, "same title");
    assert_eq!(hits.len(), 5);
    for (button, project, expected) in [
        (ButtonId::FindProject(ProfileContent::Packs, 0), ProjectType::ResourcePack, "same-id"),
        (ButtonId::FindProject(ProfileContent::Packs, 1), ProjectType::ResourcePack, "other-id"),
        (ButtonId::FindProject(ProfileContent::Shaders, 0), ProjectType::Shader, "same-id"),
    ] {
        assert!(hits.iter().any(|r| r.2 == button));
        let resolved = l.catalogue_result_art(button, &source).art().unwrap();
        let direct = l.discovery_art.get(project, expected).unwrap();
        assert!(std::ptr::eq(resolved, direct));
    }
    assert!(l.catalogue_result_art(ButtonId::FindProject(ProfileContent::Packs, 2), &source).art().is_none());
    let mod_art = l.catalogue_result_art(ButtonId::FindProject(ProfileContent::Mods, 0), &source).art().unwrap();
    assert!(std::ptr::eq(mod_art, l.registry_art("same-id").art().unwrap()));
    assert!(!std::ptr::eq(mod_art, l.discovery_art.get(ProjectType::ResourcePack, "same-id").unwrap()));
}

#[test]
fn android_cached_pack_rows_open_exact_modern_hit_and_refuse_test_install() {
    use super::phone_add::AddCommand;
    use horizon_client_render::pack_browser::{Browser, Hit, ProjectType};

    for size in [[411, 914], [844, 390]] {
        let mut l = android_add_fixture(size);
        l.test_android_add_pages = true;
        l.motion.on.set(false);
        // Detach read-only synthetic data from any real directory; building the
        // preview never calls set_pack_root or starts provider work.
        l.pack_root = Some(PathBuf::from("offline-test-virtual-pack-root"));
        l.discovery = vec![Browser::for_project(ProjectType::ResourcePack), Browser::for_project(ProjectType::Shader)];
        for (idx, (kind, group)) in [
            (ProfileContent::Packs, PhoneSearchGroup::Packs),
            (ProfileContent::Shaders, PhoneSearchGroup::Shaders),
        ].into_iter().enumerate() {
            l.discovery[idx].hits = ["id-0", "id-1"].into_iter().map(|id| Hit {
                id: id.into(), title: "Same title".into(), author: "Fixture".into(), description: String::new(),
                downloads: 0, icon_url: String::new(),
            }).collect();
            for search in [false, true] {
                // The focused Search view has no dock: close it before the next round.
                if shown(&l, size).contains(&ButtonId::ClosePhoneBrowseSearch) {
                    click_button(&mut l, size, ButtonId::ClosePhoneBrowseSearch);
                }
                click_button(&mut l, size, if search { ButtonId::SearchLibrary } else { ButtonId::GoHome });
                if search {
                    click_button(&mut l, size, ButtonId::FocusModSearch);
                    if !l.phone_search_query.is_empty() {
                        click_button(&mut l, size, ButtonId::ClearPhoneSearch);
                    }
                    l.typed("Same title");
                    click_button(&mut l, size, ButtonId::FilterPhoneSearch(Some(group)));
                    assert_eq!(l.phone_search_target(), None, "IME submit must not start pack work");
                } else {
                    l.handle_button(ButtonId::FeedFilter(Some(kind)));
                }
                let id = ButtonId::FindProject(kind, 1);
                // Drop what navigating built, so a search started by the preview would show.
                (l.profile_pack_browser, l.pack_view) = (None, None);
                assert_eq!(click_button(&mut l, size, id), None);
                let sheet = l.detail_add.as_ref().unwrap();
                assert_eq!(sheet.kind, kind);
                assert_eq!(sheet.featured_pack_id(), Some("id-1"));
                assert_eq!(sheet.profile_id, "orchard");
                assert!(!l.legacy_mods && !l.add_pack_search.busy() && !l.pack_download_busy());
                assert!(l.profile_pack_browser.is_none(), "a preview must not start a legacy search");
                let hits = shown(&l, size);
                let install: Vec<_> = hits.into_iter().filter(|hit|
                    matches!(hit, ButtonId::DetailAdd(AddCommand::InstallPack(_)))).collect();
                assert_eq!(install.len(), 1, "one exact cached hit, not every item with the same title");
                click_button(&mut l, size, install[0]);
                assert!(!l.pack_download_busy(), "tests cannot start the provider");
                assert!(l.escape() && l.detail_add.is_none());
                if search {
                    assert!(l.phone_browsing());
                    assert_eq!(l.phone_search_query, "Same title");
                    assert_eq!(l.phone_search_filter, Some(group));
                } else {
                    assert_eq!(l.route, Route::Home);
                    assert_eq!(l.feed_filter, Some(kind));
                }
            }
        }
    }
}

#[test]
fn android_global_search_tiles_open_modern_browse_and_files_directly() {
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.motion.on.set(false);
    l.test_android_add_pages = true;
    click_button(&mut l, size, ButtonId::SearchLibrary);
    let search = shown(&l, size);
    let profile = l.backend.selected_profile();
    for kind in [ProfileContent::Mods, ProfileContent::Packs, ProfileContent::Shaders] {
        click_button(&mut l, size, ButtonId::Discover(kind));
        let hits = shown(&l, size);
        assert!(l.phone_browsing() && !l.legacy_mods);
        assert_eq!(l.detail_add.as_ref().unwrap().kind, kind);
        assert!(hits.contains(&ButtonId::DetailAdd(phone_add::AddCommand::Focus)));
        assert!(!hits.contains(&ButtonId::SelectProfileContent(ProfileContent::Imported)));
        assert!(l.escape() && l.detail_add.is_none());
        assert_eq!(shown(&l, size), search);
        assert_eq!(l.backend.selected_profile(), profile);
    }
    click_button(&mut l, size, ButtonId::BrowseFiles);
    let files = shown(&l, size);
    assert_eq!(l.route, Route::Settings);
    assert!(l.phone_settings.section && l.phone_settings.files_shortcut);
    assert_eq!(l.settings_tab, SettingsTab::Files);
    assert!(files.contains(&ButtonId::ImportFile(crate::launcher_backend::ImportKind::World)));
    assert!(l.escape() && l.phone_browsing());
    assert_eq!(shown(&l, size), search);
    click_button(&mut l, size, ButtonId::BrowseFiles);
    click_button(&mut l, size, ButtonId::SettingsBack);
    assert!(l.phone_browsing());
    assert_eq!(shown(&l, size), search);
}

#[test]
fn android_profile_can_play_with_warm_base_after_another_profile_failed() {
    let size = [411, 914];
    for error in ["Setup canceled", "Mod registry unavailable"] {
        for warm in [false, true] {
            let mut backend = StubBackend {
                accounts: vec![Account::Offline { name: "Fixture".into() }],
                active: Some(0),
                setup: Setup::Failed { stage: Stage::Download, error: error.into() },
                android_warm_base: warm,
                ..StubBackend::default()
            };
            backend.profiles[0].state = if warm { ProfileState::Installed } else { ProfileState::Available };
            let mut failed = backend.profiles[0].clone();
            failed.id = "failed-qa".into();
            failed.name = "Failed QA".into();
            failed.state = ProfileState::Failed(error.into());
            backend.profiles.push(failed);
            let mut healthy = backend.profiles[0].clone();
            healthy.id = "healthy-qa".into();
            healthy.name = "Healthy QA".into();
            backend.profiles.push(healthy);
            let mut launcher = MobileLauncher::new(Box::new(backend));
            launcher.test_android_add_sheet = true;
            launcher.motion.on.set(false);
            launcher.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));

            for id in [VANILLA, "healthy-qa"] {
                launcher.backend.select_profile(id).expect("fixture is selectable");
                let hits = shown(&launcher, size);
                assert_eq!(hits.contains(&ButtonId::PlaySelected), warm);
                if warm {
                    assert!(matches!(click_button(&mut launcher, size, ButtonId::PlaySelected), Some(Action::Play)));
                    assert!(launcher.first_download.is_none());
                    assert_eq!(launcher.handle_button(ButtonId::InstallSelected), None);
                    assert!(launcher.first_download.is_none(), "stale install command must be ignored");
                } else {
                    assert_eq!(launcher.handle_button(ButtonId::PlaySelected), None);
                }
                assert!(matches!(launcher.backend.setup(), Setup::Failed { .. }));
            }
            launcher.backend.select_profile("failed-qa").expect("fixture is selectable");
            assert_eq!(launcher.handle_button(ButtonId::PlaySelected), None);
            assert!(shown(&launcher, size).contains(&ButtonId::InstallSelected));
        }
    }
}

#[test]
fn android_add_from_home_owns_portrait_paint_and_never_blurs_hidden_home() {
    use super::phone_add::AddCommand;
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.backend.select_profile(VANILLA).unwrap();
    l.test_android_add_pages = true;
    l.motion.on.set(true);
    assert_eq!(l.route, Route::Home);
    l.handle_detail_add(AddCommand::FromMiniPlayer);
    assert!(l.home_add_replaces_underlay(411.0, 914.0));
    assert!(!l.home_add_replaces_underlay(914.0, 411.0));
    with_ui(size, (-1.0, -1.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        assert_eq!(ui.batch.blur_at, 0);
        assert!(hits.iter().any(|h| h.id == ButtonId::DetailAdd(AddCommand::PageBack)));
        assert!(hits.iter().all(|h| matches!(h.id, ButtonId::DetailAdd(_))));
        assert_eq!(l.portrait_page_motion.get().unwrap().0, super::motion::PortraitPage::Add);
    });
    assert!(l.escape());
    assert!(l.detail_add.is_none());
    assert_eq!(l.route, Route::Home);
}

#[test]
fn android_add_browse_opening_fades_without_moving_hits_or_replaying_on_find_back() {
    use super::phone_add::AddCommand;
    let size = [411, 914];
    let mut l = android_add_fixture(size);
    l.backend.select_profile(VANILLA).unwrap();
    l.test_android_add_pages = true;
    l.motion.on.set(true);
    l.open_player_detail();
    click_button(&mut l, size, ButtonId::DetailAdd(AddCommand::Open(ProfileContent::Packs)));
    let frame = |l: &MobileLauncher| with_ui(size, (-1.0, -1.0), |ui| {
        let hits: Vec<_> = l.layout(&mut Canvas::Draw(ui)).into_iter().map(|h| {
            assert!(matches!(h.id, ButtonId::DetailAdd(_)));
            (h.id, h.x, h.y, h.w, h.h)
        }).collect();
        // Add's full-page surface is the first primitive after the recorded underlay.
        let alphas: Vec<u32> = ui.batch.vertices[ui.batch.blur_at as usize..].iter()
            .map(|v| v.color >> 24).collect();
        (hits, alphas)
    });
    let (first, entering) = frame(&l);
    l.motion.on.set(false);
    let settled = frame(&l);
    assert_eq!(settled.0, first, "reduced motion keeps exact hits");
    assert_eq!(entering.len(), settled.1.len());
    // The page covers Detail at once; what is on it starts at 30% and fades in.
    let surface = entering.iter().zip(&settled.1).take_while(|(a, b)| a == b && **b == 255).count();
    assert!(surface > 0 && surface < entering.len() / 4, "{surface} of {}", entering.len());
    assert!(entering[surface..].iter().zip(&settled.1[surface..])
        .all(|(a, b)| (*a as f32 - *b as f32 * 0.30).abs() <= 1.0), "the first painted frame starts translucent");
    l.motion.on.set(true);

    click_button(&mut l, size, ButtonId::DetailAdd(AddCommand::Focus));
    assert!(l.detail_add.as_ref().unwrap().focused);
    assert_eq!(frame(&l).1[surface..].iter().max(), Some(&255), "Find is not an entry fade or an IME transition");
    assert!(l.escape());
    assert!(l.escape());
    assert_eq!(frame(&l), settled, "Back restores already-open Browse");
}


/// Opened from a page that filled the picture memory, the first download still shows its cover.
#[test]
fn first_download_keeps_its_cover_after_a_page_that_filled_the_atlas() {
    use super::phone_first_download::FirstDownload;
    use crate::ui_theme::{AndroidLauncherFrameScope, fill_page, recycle_full_page, reset_atlas};
    let _scope = AndroidLauncherFrameScope::enter();
    reset_atlas();
    let atlas = HudAtlas::launcher();
    let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
    l.test_android_add_sheet = true;
    l.backend.sign_in_offline("Steve").unwrap();
    l.backend.start_setup();
    l.first_download = Some(FirstDownload::new(VANILLA.into(), std::time::Instant::now()));
    l.install_modal_open = true;
    l.motion.on.set(false);
    assert!(l.phone_first_download_active());
    for filled in [0, 1724] {
        reset_atlas();
        fill_page(&atlas, filled);
        // As `mobile_launcher_host` draws a frame: once more, on an empty page, if it ran full.
        let mut batch = HudBatch::scratch([1080, 2408]);
        for last in [false, true] {
            let mut ui = Ui::new(&atlas, &mut batch, (-1.0, -1.0));
            l.draw(&mut ui);
            let full = recycle_full_page(&atlas);
            assert!(!(last && full), "the screen doesn't fit in the atlas");
            if !full {
                ui.finish();
                break;
            }
            batch = HudBatch::scratch([1080, 2408]);
        }
        assert!(batch.patches.iter().any(|p| (p.width, p.height) == (512, 512)), "no cover");
    }
    reset_atlas();
}

/// Home's pictures leave room for a question over it: its button once had no round ends.
#[test]
fn a_question_over_a_full_home_is_drawn_whole() {
    use crate::ui_theme::{AndroidLauncherFrameScope, recycle_full_page, reset_atlas, set_min_density, used_rows};
    use horizon_client_render::pack_browser::{Browser, Hit, ProjectType};
    let _scope = AndroidLauncherFrameScope::enter();
    let mut l = android_add_fixture([384, 856]);
    l.motion.on.set(false);
    let sample = include_bytes!("offline_qa_sample_skin.png");
    for kind in [ProjectType::ResourcePack, ProjectType::Shader] {
        let mut shelf = Browser::for_project(kind);
        for i in 0..6 {
            let id = format!("pack-{i}");
            assert!(l.discovery_art.receive(kind, id.clone(), sample));
            shelf.hits.push(Hit {
                id, title: format!("Pack {i}"), author: "Fixture".into(),
                description: String::new(), downloads: 0, icon_url: String::new(),
            });
        }
        l.discovery.push(shelf);
    }
    for i in 0..6 {
        l.backend.create_profile(&format!("Profile {i}"), None, &[], "26.3").unwrap();
    }
    l.set_pending_open(super::PendingOpenPrompt {
        recipe: None, kind: ImportKind::Mod, display_name: "demo.hmod".into(),
        detail: "Demo Mod 1.0.0".into(), replaces: false,
    });
    reset_atlas();
    let atlas = HudAtlas::launcher();
    let mut batch = HudBatch::scratch([1080, 2408]);
    set_min_density(2.8125);
    let mut ui = Ui::new(&atlas, &mut batch, (-1.0, -1.0));
    l.draw(&mut ui);
    set_min_density(1.0);
    let rows = used_rows(&atlas);
    assert!(!recycle_full_page(&atlas), "Home and a question don't fit in the atlas");
    assert!(rows < 1700, "{rows} of 2048 rows: little room is left");
    reset_atlas();
}

/// The real setup page scrolls its controls with the content and restores them on return.
#[test]
fn first_download_scrolls_header_and_controls_and_freezes_under_sheet() {
    use super::phone_first_download::Command;
    use crate::launcher_backend::SetupDownload;
    // Restore the thread-local density even if an assertion fails.
    struct ResetDensity;
    impl Drop for ResetDensity {
        fn drop(&mut self) { crate::ui_theme::set_min_density(1.0); }
    }
    let _reset = ResetDensity;
    for (size, density) in [([240, 480], 1.0), ([1080, 2408], 2.8125)] {
        crate::ui_theme::set_min_density(density);
        let mut backend = StubBackend::default();
        backend.setup_download_state = Some(SetupDownload::Downloading);
        let mut l = MobileLauncher::new(Box::new(backend));
        l.test_android_add_sheet = true;
        let top = if density > 1.0 { 42.0 } else { 30.0 };
        l.set_safe_insets(SafeInsets { top, bottom: 24.0, ..SafeInsets::default() });
        l.android_static_top = Some(30.0);
        l.backend.sign_in_offline("Steve").unwrap();
        l.motion.on.set(false);
        l.handle_button(ButtonId::InstallSelected);
        assert!(l.install_modal_open && l.phone_first_download_active());
        let rects = |l: &MobileLauncher, command| with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui)).into_iter()
                .filter(|h| h.id == ButtonId::FirstDownload(command))
                .map(|h| (h.x, h.y, h.w, h.h)).collect::<Vec<_>>()
        });
        let initial_header = rects(&l, Command::Minimize);
        let initial_more = rects(&l, Command::More);
        let initial_pause = rects(&l, Command::PauseResume);
        assert_eq!(initial_header.len(), 1);
        assert_eq!(initial_more.len(), 1);
        assert_eq!(initial_pause.len(), 1);
        assert!((initial_header[0].1 - ((top - 9.0).max(30.0) + 5.3)).abs() < 0.01);
        // Compare the unclipped bottom edge of the header and the transfer target
        // at a known intermediate drag. The top edge can be clipped by the status bar.
        l.drag_from((initial_pause[0].0, initial_pause[0].1));
        l.drag(0.0, -12.0, std::time::Instant::now());
        let header = rects(&l, Command::Minimize)[0];
        let pause = rects(&l, Command::PauseResume)[0];
        assert_eq!(header.1, 30.0);
        assert!((initial_header[0].1 + initial_header[0].3 - header.1 - header.3 - 12.0).abs() < 0.01);
        assert!((initial_pause[0].1 - pause.1 - 12.0).abs() < 0.01);
        l.drag(0.0, -10000.0, std::time::Instant::now());
        l.let_go(std::time::Instant::now());
        l.finish_phone_detail_pull_with_offset(true, 0.0, 0.0);
        l.release(false);
        l.handle_button(ButtonId::RetrySetup); // A stale Retry cannot restart a running job.
        assert!(rects(&l, Command::Minimize).is_empty());
        assert!(rects(&l, Command::More).is_empty());
        let scrolled_pause = rects(&l, Command::PauseResume);
        assert!(scrolled_pause.len() <= 1);
        if let Some(rect) = scrolled_pause.first() {
            assert!((rect.0 + rect.2 * 0.5 - initial_pause[0].0 - initial_pause[0].2 * 0.5).abs() < 0.01,
                "transfer stays centered instead of sticking in the corner");
            assert!(rect.1 + rect.3 <= initial_pause[0].1 + initial_pause[0].3 * 0.5,
                "the old transfer coordinate is no longer actionable");
        }
        l.scroll(0.0, 10000.0);
        assert_eq!(rects(&l, Command::Minimize), initial_header);
        assert_eq!(rects(&l, Command::More), initial_more);
        assert_eq!(rects(&l, Command::PauseResume), initial_pause);
        click_button(&mut l, size, ButtonId::FirstDownload(Command::More));
        let before = l.first_download.as_ref().unwrap().scrolled();
        l.scroll(0.0, -1000.0);
        assert_eq!(l.first_download.as_ref().unwrap().scrolled(), before);
        assert!(rects(&l, Command::Minimize).is_empty());
        click_button(&mut l, size, ButtonId::FirstDownload(Command::CloseSheet));
        assert_eq!(rects(&l, Command::More), initial_more);
        click_button(&mut l, size, ButtonId::FirstDownload(Command::PauseResume));
        assert_eq!(l.backend.setup_download(), Some(SetupDownload::Paused));
        click_button(&mut l, size, ButtonId::FirstDownload(Command::PauseResume));
        assert_eq!(l.backend.setup_download(), Some(SetupDownload::Downloading));
        click_button(&mut l, size, ButtonId::FirstDownload(Command::Minimize));
        assert!(!l.install_modal_open);
        if !super::phone_dock::mini_fits(size[0] as f32 / density, size[1] as f32 / density - top - 24.0) {
            continue;
        }
        assert!(shown(&l, size).contains(&ButtonId::ViewInstallScreen));
        click_button(&mut l, size, ButtonId::ViewInstallScreen);
        assert!(l.install_modal_open);
        assert_eq!(rects(&l, Command::Minimize), initial_header);
    }
}

/// The setup page's "Installed" card: a mod that ships with Meridian isn't the player's, so plain
/// Vanilla has no card and no list; a pack of their own brings both.
#[test]
fn setup_lists_only_what_the_player_added() {
    use super::phone_first_download::{Command, FirstDownload};
    let root = std::env::temp_dir().join(format!("meridian-added-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut backend = StubBackend::default();
    backend.mods.clear();
    for (id, builtin) in [("smooth-zoom", true), ("zoom", false)] {
        backend.add_mod("work", id).unwrap();
        backend.mods.last_mut().unwrap().builtin = builtin;
    }
    let mut l = MobileLauncher::new(Box::new(backend));
    l.test_android_add_sheet = true;
    l.pack_root = Some(root.clone());
    l.backend.sign_in_offline("Steve").unwrap();
    l.backend.start_setup();
    l.install_modal_open = true;
    l.motion.on.set(false);
    assert_eq!(l.added_items(VANILLA), (vec![], 0));
    assert_eq!(l.added_items("work"), (vec![("Zoom".into(), "1.0.0".into(), None)], 1));

    let list = |l: &mut MobileLauncher| {
        let items = l.added_items(VANILLA);
        l.first_download = Some(FirstDownload::with_profile(VANILLA.into(), "Vanilla".into(), items, std::time::Instant::now()));
        shown(l, [384, 856]).contains(&ButtonId::FirstDownload(Command::Mods))
    };
    assert!(!list(&mut l));
    let packs = crate::launcher_backend::profile_dir(&root, VANILLA).join("resourcepacks");
    std::fs::create_dir_all(&packs).unwrap();
    std::fs::write(packs.join("Faithful 64x.zip"), b"").unwrap();
    assert_eq!(l.added_items(VANILLA).0[0].0, "Faithful 64x");
    assert!(list(&mut l));
    std::fs::remove_dir_all(&root).unwrap();
}
