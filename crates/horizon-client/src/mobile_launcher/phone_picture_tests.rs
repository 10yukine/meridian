//! Pictures of the phone launcher, to compare two commits pixel for pixel: real launcher paint
//! through software Vulkan, a made-up backend, no window. Android's launcher shares its code with
//! the other systems, so a change there must not move a phone pixel it didn't mean to.
//!
//! It draws what the test build draws with every `test_android_*` switch on. It can't see code
//! behind `cfg(target_os = "android")` alone, or Android's own text shaping.

use super::*;
use super::super::phone_add::AddCommand as Add;
use super::super::phone_add_search::SearchReply;
use super::super::phone_detail::Command as Detail;
use super::super::phone_first_download::{Command as Download, FirstDownload};
use super::super::phone_imported::Command as Imported;
use super::super::phone_mod_actions::Command as ModAction;
use super::super::phone_profile_create::Command as Create;
use super::super::phone_updates::Command as Updates;
use crate::ui_theme::{AndroidLauncherFrameScope, recycle_full_page, reset_atlas, set_min_density};
use horizon_client_render::pack_browser::{Browser, Hit, ProjectType};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const V263: &str = "26.3";
const V264: &str = "26.4.1";

#[derive(Clone, Copy)]
pub(super) struct Phone {
    pub name: &'static str,
    pub size: [u32; 2],
    pub density: f32,
}

/// Galaxy A14 5G (450 dpi) and Galaxy A32 (420 dpi). The launcher's activity is portrait.
const PORTRAIT: [Phone; 2] = [
    Phone { name: "a14", size: [1080, 2408], density: 2.8125 },
    Phone { name: "a32", size: [1080, 2400], density: 2.625 },
];
const LANDSCAPE: Phone = Phone { name: "a14land", size: [2408, 1080], density: 2.8125 };
/// What Android reports with its bars hidden: the status band above, no navigation bar.
const STATUS: f32 = 30.0;

/// What a state's launcher starts from.
#[derive(Default)]
pub(super) struct World {
    pub signed_out: bool,
    /// A program as players get it, which wants a Microsoft account first.
    pub published: bool,
    /// Capes with their picture, not only a name.
    pub drawn_capes: bool,
    /// Desktop-only picture override; the default phone fixture is unchanged.
    pub studio_skin_seed: Option<&'static [(usize, bool)]>,
    pub no_mods: bool,
    pub offline: bool,
    pub setup: Option<Setup>,
}

pub(super) fn launcher(phone: Phone, root: &std::path::Path, world: World) -> MobileLauncher {
    let profile = |id: &str, name: &str, game: &str, mods, state| Profile {
        game: game.into(),
        id: id.into(),
        name: name.into(),
        description: "Fixture".into(),
        mods,
        size: 672_000_000,
        worlds: 2,
        state,
    };
    let mut backend = StubBackend {
        accounts: vec![
            Account::Microsoft { name: "PictureSteve".into() },
            Account::Offline { name: "PictureAlex".into() },
        ],
        active: Some(0),
        allowed: !(world.published && world.signed_out),
        setup: world.setup.unwrap_or(Setup::Ready),
        profiles: vec![
            profile(VANILLA, "Vanilla", V263, 0, ProfileState::Installed),
            profile("orchard", "Cherry Grove", V263, 3, ProfileState::Installed),
            profile("winter", "Winter Lab", V264, 0, ProfileState::Available),
            profile("quiet", "Quiet World", V264, 0, ProfileState::Installed),
            profile("redstone", "Redstone Works", V263, 7, ProfileState::Installed),
        ],
        selected_profile: "orchard".into(),
        named_vanilla: ["quiet".to_owned()].into(),
        games: vec![V263, V264],
        reclaim: 512_000_000,
        worlds: vec!["New World".into(), "Creative Flat".into()],
        log: [
            "[12:00:00] [Render thread/INFO]: Setting user: PictureSteve",
            "[12:00:01] [Render thread/WARN]: Missing sound for event: fixture",
            "[12:00:02] [Server thread/ERROR]: Could not save the fixture chunk",
        ]
        .map(String::from)
        .to_vec(),
        capes: (0..6)
            .map(|n| Cape { id: if world.drawn_capes { format!("qa-cape-{:02}", 3 * n + 3) } else { format!("cape-{n}") }, name: format!("Cape {n}"), url: None, active: n == 1 })
            .collect(),
        ..StubBackend::default()
    };
    let mod_of = |id: &str, name: &str, local: bool, builtin: bool| ProfileMod {
        info: ModInfo {
            id: id.into(),
            name: name.into(),
            description: "Does one thing for the fixture.".into(),
            version: "1.0.0".into(),
            size: 2_400_000,
        },
        enabled: !local,
        local,
        builtin,
    };
    backend.mods = if world.no_mods {
        Vec::new()
    } else {
        vec![
            mod_of("faster-chunks", "Faster Chunks", false, false),
            mod_of("my-import", "My Imported Mod", true, false),
            mod_of("smooth-zoom", "Smooth Zoom", false, true),
        ]
    };
    if world.offline {
        backend.search = ModSearch::Failed("No connection".into());
    }
    let skin = crate::launcher_backend::decode_picked_skin(
        include_bytes!("offline_qa_sample_skin.png").to_vec(),
    )
    .unwrap()
    .skin;
    for &(slot, slim) in world.studio_skin_seed.unwrap_or(&[(3, true), (0, false)]) {
        backend.save_skin_slot(slot, vec![slot as u8], slim);
    }
    {
        let mut skins = backend.skins.lock().unwrap();
        for slot in skins.slots.values_mut().flatten().flatten() {
            slot.skin = skin.clone();
        }
        skins.status = SkinUpload::Idle;
    }
    if world.signed_out {
        backend.accounts.clear();
        backend.active = None;
    }

    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(false);
    l.motion.on.set(false);
    l.test_android_account_drawer = true;
    l.test_android_profiles_views = true;
    l.test_android_profile_create = true;
    l.test_android_profile_search = true;
    l.test_android_add_sheet = true;
    l.test_android_add_pages = true;
    l.pack_root = Some(root.to_owned());
    let [w, h] = phone.size.map(|px| px as f32 / phone.density);
    let landscape = w > h;
    let measured = if landscape {
        SafeInsets { left: STATUS, ..SafeInsets::default() }
    } else {
        SafeInsets { top: STATUS, ..SafeInsets::default() }
    };
    l.set_safe_insets(SafeInsets::android_window(w, h, measured, false));
    l.android_static_top = Some(if landscape { 0.0 } else { STATUS });
    l.android_dock_bottom = Some(0.0);
    if !world.offline {
        for kind in [ProjectType::ResourcePack, ProjectType::Shader] {
            let mut shelf = Browser::for_project(kind);
            for i in 0..6 {
                let id = format!("fixture-{i}");
                assert!(l.discovery_art.receive(kind, id.clone(), include_bytes!("offline_qa_sample_skin.png")));
                shelf.hits.push(hit_of(id, format!("Fixture {kind:?} {i}")));
            }
            l.discovery.push(shelf);
        }
    }
    l
}

fn hit_of(id: String, title: String) -> Hit {
    Hit { id, title, author: "Fixture".into(), description: "A catalogue entry.".into(), downloads: 1200, icon_url: String::new() }
}

/// Installed packs and shaders of "Cherry Grove"; the other profiles have none.
pub(super) fn pack_files(root: &std::path::Path) {
    for (folder, names) in [
        ("resourcepacks", ["FreshAnimations_v1.11.zip", "Classic Faithful.zip"]),
        ("shaderpacks", ["ComplementaryReimagined_r5.zip", "Daybreak.hshader"]),
    ] {
        let dir = crate::launcher_backend::profile_dir(root, "orchard").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        for name in names {
            std::fs::write(dir.join(name), b"fixture").unwrap();
        }
    }
}

struct Scene {
    l: MobileLauncher,
    phone: Phone,
}

impl Scene {
    fn tap(&mut self, id: ButtonId) {
        click_button(&mut self.l, self.phone.size, id);
    }
    fn press(&mut self, id: ButtonId) {
        self.l.handle_button(id);
    }
    /// A layout measures what the next action needs (scroll limits, rows, sheet bounds).
    fn lay(&self) {
        shown(&self.l, self.phone.size);
    }
    fn detail(&mut self, profile: &str, content: ProfileContent) {
        self.l.backend.select_profile(profile).unwrap();
        self.l.open_player_detail();
        self.lay();
        self.press(ButtonId::SelectProfileContent(content));
        self.lay();
    }
    fn orchard(&mut self, content: ProfileContent) {
        self.detail("orchard", content);
    }
    fn menu(&mut self, command: Detail) {
        self.orchard(ProfileContent::Packs);
        self.tap(ButtonId::ProfileOptions);
        self.tap(ButtonId::PhoneDetail(command));
    }
    fn add(&mut self, content: ProfileContent) {
        self.orchard(content);
        self.press(ButtonId::DetailAdd(Add::Open(content)));
        self.lay();
    }
    fn find_packs(&mut self) {
        self.add(ProfileContent::Packs);
        self.press(ButtonId::DetailAdd(Add::Focus));
        self.l.typed("fresh");
        self.press(ButtonId::DetailAdd(Add::Submit));
        self.lay();
    }
    fn answer(&mut self, reply: SearchReply) {
        let key = self.l.add_pack_search.pending().cloned().expect("a search is under way");
        let (key, reply) = self.l.add_pack_search.complete(&key, reply).unwrap();
        self.l.receive_detail_add_search(key, reply);
    }
    fn imported(&mut self) {
        self.orchard(ProfileContent::Mods);
        self.tap(ButtonId::PhoneImported(Imported::Open));
    }
    fn mod_sheet(&mut self) {
        self.orchard(ProfileContent::Mods);
        self.tap(ButtonId::PhoneModAction(ModAction::Open(0)));
    }
    fn pack_sheet(&mut self, content: ProfileContent) {
        self.orchard(content);
        self.tap(ButtonId::OpenInstalledPackMenu(0));
    }
    /// The announcements page, then the first control on it that `then` accepts.
    fn whats_new(&mut self, then: Option<fn(Updates) -> bool>) {
        self.press(ButtonId::OpenAnnouncementMenu);
        self.tap(ButtonId::PhoneUpdates(Updates::Open));
        if let Some(wanted) = then {
            let id = shown(&self.l, self.phone.size).into_iter()
                .find(|id| matches!(id, ButtonId::PhoneUpdates(c) if wanted(*c)))
                .expect("a control on the announcements page");
            self.tap(id);
        }
    }
    fn settings(&mut self, tab: Option<SettingsTab>) {
        self.tap(ButtonId::OpenSkins);
        self.press(ButtonId::OpenSettings);
        self.lay();
        if let Some(tab) = tab {
            self.tap(ButtonId::OpenPhoneSettingsTab(tab));
        }
    }
    fn search(&mut self, query: &str) {
        self.tap(ButtonId::SearchLibrary);
        self.tap(ButtonId::FocusModSearch);
        self.l.typed(query);
    }
    fn setup_page(&mut self) {
        let items = self.l.added_items("orchard");
        // A start in the future reads 0:00 elapsed however long the drawing takes.
        self.l.first_download = Some(FirstDownload::with_profile(
            "orchard".into(),
            "Cherry Grove".into(),
            items,
            Instant::now() + Duration::from_secs(3600),
        ));
        self.l.install_modal_open = true;
        self.lay();
    }
    fn setup_sheet(&mut self, commands: &[Download]) {
        self.setup_page();
        for &command in commands {
            self.press(ButtonId::FirstDownload(command));
            self.lay();
        }
    }
}

struct State {
    name: &'static str,
    world: fn() -> World,
    reach: fn(&mut Scene),
    landscape: bool,
}

pub(super) fn running() -> World {
    World {
        setup: Some(Setup::Running(Progress {
            stage: Stage::Download,
            done: 268_800_000,
            total: 672_000_000,
            bytes_per_second: 6_720_000,
            note: None,
        })),
        ..World::default()
    }
}

fn states() -> Vec<State> {
    let mut states = Vec::new();
    macro_rules! state {
        ($name:literal, $world:expr, |$s:ident| $reach:expr) => {
            states.push(State { name: $name, world: $world, reach: |$s| { $reach; }, landscape: false })
        };
        ($name:literal, |$s:ident| $reach:expr) => {
            state!($name, World::default, |$s| $reach)
        };
        (both $name:literal, $world:expr, |$s:ident| $reach:expr) => {
            states.push(State { name: $name, world: $world, reach: |$s| { $reach; }, landscape: true })
        };
    }
    let signed_out = || World { signed_out: true, ..World::default() };
    let no_mods = || World { no_mods: true, ..World::default() };
    let offline = || World { offline: true, ..World::default() };
    let failed = || World {
        setup: Some(Setup::Failed { stage: Stage::Download, error: "The connection was lost.".into() }),
        ..World::default()
    };

    state!(both "home", World::default, |_s| ());
    state!("home-lower", |s| {
        s.lay();
        s.l.feed_scroll.set(s.l.feed_limit.get().min(420.0))
    });
    state!("home-packs-filter", |s| s.press(ButtonId::FeedFilter(Some(ProfileContent::Packs))));
    state!("home-no-connection", offline, |_s| ());
    state!("announcement-menu", |s| s.press(ButtonId::OpenAnnouncementMenu));
    state!("whats-new", |s| s.whats_new(None));
    state!("whats-new-menu", |s| s.whats_new(Some(|c| matches!(c, Updates::AllMenu))));
    state!("whats-new-release-menu", |s| s.whats_new(Some(|c| matches!(c, Updates::ItemMenu(_)))));
    state!("whats-new-release", |s| s.whats_new(Some(|c| matches!(c, Updates::Details(_)))));
    state!("search-empty", |s| s.tap(ButtonId::SearchLibrary));
    state!(both "search-results", World::default, |s| s.search("fixture"));
    state!("search-nothing", |s| s.search("zzzz"));
    state!(both "profiles-list", World::default, |s| s.tap(ButtonId::OpenMods));
    state!("profiles-grid", |s| {
        s.tap(ButtonId::OpenMods);
        s.tap(ButtonId::ToggleProfilesGrid)
    });
    state!("profiles-sort", |s| {
        s.tap(ButtonId::OpenMods);
        s.tap(ButtonId::LibrarySort)
    });
    state!("profiles-search", |s| {
        s.tap(ButtonId::OpenMods);
        s.tap(ButtonId::ToggleProfileSearch);
        s.l.typed("cher")
    });
    state!("create-choices", |s| {
        s.tap(ButtonId::OpenMods);
        s.tap(ButtonId::PhoneProfileCreate(Create::Open))
    });
    state!("create-modded", |s| {
        s.tap(ButtonId::OpenMods);
        s.tap(ButtonId::PhoneProfileCreate(Create::Open));
        s.tap(ButtonId::PhoneProfileCreate(Create::Modded))
    });
    state!("create-vanilla", |s| {
        s.tap(ButtonId::OpenMods);
        s.tap(ButtonId::PhoneProfileCreate(Create::Open));
        s.tap(ButtonId::PhoneProfileCreate(Create::Vanilla))
    });
    state!("create-modded-26.4.1", |s| {
        s.tap(ButtonId::OpenMods);
        s.tap(ButtonId::PhoneProfileCreate(Create::Open));
        s.tap(ButtonId::PhoneProfileCreate(Create::Modded));
        s.tap(ButtonId::PhoneProfileCreate(Create::Game(V264)))
    });
    state!("profile-mods", |s| s.orchard(ProfileContent::Mods));
    state!("profile-mods-empty", no_mods, |s| s.orchard(ProfileContent::Mods));
    state!(both "profile-packs", World::default, |s| s.orchard(ProfileContent::Packs));
    state!("profile-packs-empty", |s| s.detail("winter", ProfileContent::Packs));
    state!("profile-shaders", |s| s.orchard(ProfileContent::Shaders));
    state!("profile-shaders-empty", |s| s.detail("winter", ProfileContent::Shaders));
    state!("profile-vanilla", |s| s.detail(VANILLA, ProfileContent::Packs));
    state!("profile-named-vanilla", |s| s.detail("quiet", ProfileContent::Packs));
    state!("profile-all", |s| {
        s.orchard(ProfileContent::Mods);
        s.tap(ButtonId::DetailAllContent)
    });
    state!("profile-installed-search", |s| {
        s.orchard(ProfileContent::Packs);
        s.tap(ButtonId::OpenPhoneInstalledFromToolbar);
        s.l.typed("fresh")
    });
    state!("imported", |s| s.imported());
    state!("imported-options", |s| {
        s.imported();
        s.tap(ButtonId::PhoneImported(Imported::Options(0)))
    });
    state!("imported-select", |s| {
        s.imported();
        s.tap(ButtonId::PhoneImported(Imported::Select));
        s.tap(ButtonId::PhoneImported(Imported::Toggle(0)))
    });
    state!("imported-remove-question", |s| {
        s.imported();
        s.tap(ButtonId::PhoneImported(Imported::Select));
        s.tap(ButtonId::PhoneImported(Imported::Toggle(0)));
        s.tap(ButtonId::PhoneImported(Imported::AskRemove))
    });
    state!("add-mods", |s| s.add(ProfileContent::Mods));
    state!("add-mods-no-connection", offline, |s| s.add(ProfileContent::Mods));
    state!("add-packs", |s| s.add(ProfileContent::Packs));
    state!("add-shaders", |s| s.add(ProfileContent::Shaders));
    state!("add-searching", |s| s.find_packs());
    state!("add-results", |s| {
        s.find_packs();
        s.answer(SearchReply::Hits(
            (0..4).map(|i| hit_of(format!("found-{i}"), format!("Fresh Fixture {i}"))).collect(),
        ))
    });
    state!("add-search-no-connection", |s| {
        s.find_packs();
        s.answer(SearchReply::Failed)
    });
    state!("mod-sheet", |s| s.mod_sheet());
    state!("mod-details", |s| {
        s.mod_sheet();
        s.tap(ButtonId::PhoneModAction(ModAction::Details))
    });
    state!("mod-remove-question", |s| {
        s.mod_sheet();
        s.tap(ButtonId::PhoneModAction(ModAction::AskRemove))
    });
    state!("pack-sheet", |s| s.pack_sheet(ProfileContent::Packs));
    state!("pack-remove-question", |s| {
        s.pack_sheet(ProfileContent::Packs);
        s.tap(ButtonId::AskRemoveInstalledPack)
    });
    state!("shader-sheet", |s| s.pack_sheet(ProfileContent::Shaders));
    state!("share-profile", |s| {
        s.orchard(ProfileContent::Packs);
        s.tap(ButtonId::PhoneDetail(Detail::ToolbarShare))
    });
    state!("profile-options", |s| {
        s.orchard(ProfileContent::Packs);
        s.tap(ButtonId::ProfileOptions)
    });
    state!("profile-delete-question", |s| s.menu(Detail::Delete));
    state!("profile-rename", |s| s.menu(Detail::Name));
    state!("profile-cover", |s| s.menu(Detail::Cover));
    state!("import-question", |s| s.l.set_pending_open(super::super::PendingOpenPrompt {
        recipe: None,
        kind: ImportKind::Mod,
        display_name: "demo.hmod".into(),
        detail: "Demo Mod 1.0.0".into(),
        replaces: false,
    }));
    state!(both "settings", World::default, |s| s.settings(None));
    state!("settings-launcher", |s| s.settings(Some(SettingsTab::Launcher)));
    state!("settings-game", |s| s.settings(Some(SettingsTab::Game)));
    state!("settings-files", |s| s.settings(Some(SettingsTab::Files)));
    state!("settings-language", |s| {
        s.settings(Some(SettingsTab::Launcher));
        s.press(ButtonId::ToggleLanguagePicker)
    });
    state!("settings-health", |s| {
        s.settings(None);
        s.press(ButtonId::OpenHealthModal)
    });
    state!("settings-game-log", |s| {
        s.settings(None);
        s.press(ButtonId::OpenLog)
    });
    state!("settings-free-space-question", |s| {
        s.settings(Some(SettingsTab::Launcher));
        s.press(ButtonId::FreeSpace)
    });
    state!("settings-account-details", |s| {
        s.settings(None);
        s.press(ButtonId::OpenPhoneAccountDetails)
    });
    state!("account-drawer", |s| {
        s.tap(ButtonId::OpenSkins);
        s.tap(ButtonId::OpenPhoneAccountDrawer)
    });
    state!(both "accounts", World::default, |s| s.press(ButtonId::OpenAccountSwitcher));
    state!("add-account", |s| {
        s.press(ButtonId::OpenAccountSwitcher);
        s.lay();
        s.press(ButtonId::AddAccount)
    });
    state!(both "welcome", signed_out, |_s| ());
    state!("offline-name", signed_out, |s| s.press(ButtonId::OpenOfflineEntry));
    state!("ely-sign-in", signed_out, |s| s.press(ButtonId::OpenElyEntry));
    state!("sign-in-code", signed_out, |s| s.press(ButtonId::SignInMicrosoft));
    state!("sign-in-failed", signed_out, |s| {
        s.l.backend.sign_in_ely("fixture", "badpass", "").unwrap()
    });
    state!("skins", |s| s.tap(ButtonId::OpenSkins));
    state!("skin-edit", |s| {
        s.tap(ButtonId::OpenSkins);
        s.tap(ButtonId::EditSkin)
    });
    state!("capes", |s| {
        s.tap(ButtonId::OpenSkins);
        s.press(ButtonId::OpenCapes)
    });
    state!(both "setup-running", running, |s| s.setup_page());
    state!("setup-added", running, |s| s.setup_sheet(&[Download::Mods]));
    state!("setup-more", running, |s| s.setup_sheet(&[Download::More]));
    state!("setup-cancel-question", running, |s| s.setup_sheet(&[Download::More, Download::AskCancel]));
    state!("setup-steps", running, |s| s.setup_sheet(&[Download::Steps]));
    state!("home-while-preparing", running, |_s| ());
    state!("setup-failed", failed, |s| s.l.install_modal_open = true);
    state!("note", |s| s.l.note("Could not start the game: the profile's folder is missing."));
    states
}

/// The frame the phone's host would present: drawn once to measure, then on a fresh glyph page.
fn picture(l: &MobileLauncher, size: [u32; 2]) -> Vec<u8> {
    picture_at(l, size, (-1.0, -1.0))
}

/// The launcher with the mouse at `cursor`.
pub(super) fn picture_at(l: &MobileLauncher, size: [u32; 2], cursor: (f32, f32)) -> Vec<u8> {
    let atlas = HudAtlas::launcher();
    let draw = || {
        let mut batch = HudBatch::scratch(size);
        let mut ui = Ui::new(&atlas, &mut batch, cursor);
        if l.desktop {
            // As the PC's window sets it.
            (ui.w, ui.h) = (size[0] as f32 / ui.density, size[1] as f32 / ui.density);
        }
        l.draw(&mut ui);
        let again = recycle_full_page(&atlas);
        if !again {
            ui.finish();
        }
        (batch, again)
    };
    // Installed packs' names are read on a worker thread.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        reset_atlas();
        draw();
        let mut cache = l.phone_detail_all.installed_display.borrow_mut();
        if !cache.busy() {
            break;
        }
        assert!(Instant::now() < deadline, "installed pack names never arrived");
        std::thread::sleep(Duration::from_millis(5));
        cache.poll();
    }
    reset_atlas();
    let (mut batch, again) = draw();
    if again {
        let (second, full) = draw();
        assert!(!full, "the glyph page can't hold one frame");
        batch = second;
    }
    horizon_client_render::gfx::entity_pixel_test::render_hud(&batch, &atlas, size)
        .expect("phone pictures need a software Vulkan adapter")
}

/// Opt-in only. `MERIDIAN_PHONE_PICTURES` must name a fresh folder. Writes a PNG for each state and
/// `hashes.txt`; two commits that draw the phone alike write the same file.
#[test]
#[ignore = "phone pictures; needs a software Vulkan adapter"]
fn phone_picture_proof() {
    let dir = PathBuf::from(
        std::env::var_os("MERIDIAN_PHONE_PICTURES").expect("set a fresh pictures folder"),
    );
    std::fs::create_dir(&dir).expect("never overwrite earlier pictures");
    let root = tempfile::tempdir().unwrap();
    pack_files(root.path());
    let _scope = AndroidLauncherFrameScope::enter();
    let (mut hashes, mut failed) = (String::new(), Vec::new());
    for phone in [PORTRAIT[0], PORTRAIT[1], LANDSCAPE] {
        let mut seen = BTreeMap::new();
        for state in states() {
            if phone.name == LANDSCAPE.name && !state.landscape {
                continue;
            }
            let name = format!("{}-{}", state.name, phone.name);
            set_min_density(phone.density);
            // One broken state shouldn't hide the others behind another build.
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let l = launcher(phone, root.path(), (state.world)());
                let mut stage = Scene { l, phone };
                (state.reach)(&mut stage);
                picture(&stage.l, phone.size)
            }));
            set_min_density(1.0);
            let Ok(rgba) = drawn else {
                failed.push(format!("{name}: could not be reached"));
                continue;
            };
            let mut encoder = png::Encoder::new(
                std::fs::File::create_new(dir.join(format!("{name}.png"))).unwrap(),
                phone.size[0],
                phone.size[1],
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
            let hash = Sha256::digest(&rgba).iter().map(|b| format!("{b:02x}")).collect::<String>();
            hashes.push_str(&format!("{hash} {name}\n"));
            // Two states with one picture mean one of them never opened.
            if let Some(first) = seen.insert(hash, name.clone()) {
                failed.push(format!("{name}: same picture as {first}"));
            }
        }
    }
    std::fs::write(dir.join("hashes.txt"), &hashes).unwrap();
    assert!(failed.is_empty(), "{} state(s):\n{}", failed.len(), failed.join("\n"));
}
