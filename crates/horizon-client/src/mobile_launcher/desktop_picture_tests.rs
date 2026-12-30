//! Pictures of the PC launcher to look at, with the content the phone's pictures have. Each state is
//! also checked for controls that hide each other or leave the window.
use super::super::desktop_menu::Command;
use super::super::phone_mod_actions::Command as ModAction;
use super::phone_picture_tests::{Phone, World, launcher, pack_files, picture_at, running};
use super::*;
use crate::mobile_launcher::{HitRect, Shortcut};

/// The smallest window, the first size, a common laptop and a full HD screen.
const SIZES: [[u32; 2]; 4] = [[800, 600], [1200, 760], [1600, 900], [1920, 1080]];

struct Pc {
    l: MobileLauncher,
    size: [u32; 2],
    cursor: (f32, f32),
}

impl Pc {
    fn lay(&self) -> Vec<HitRect> {
        with_ui(self.size, self.cursor, |ui| {
            (ui.w, ui.h) = (self.size[0] as f32 / ui.density, self.size[1] as f32 / ui.density);
            self.l.layout(&mut Canvas::Hit(ui))
        })
    }
    fn press(&mut self, id: ButtonId) -> &mut Self {
        click_button(&mut self.l, self.size, id);
        self.lay();
        self
    }
    fn hover(&mut self, id: ButtonId) -> &mut Self {
        let hit = self.lay().into_iter().find(|hit| hit.id == id).unwrap_or_else(|| panic!("{id:?} missing"));
        self.cursor = (hit.x + hit.w * 0.5, hit.y + hit.h * 0.5);
        self
    }
    /// The mouse on the first of Home's shortcuts for this profile.
    fn shortcut(&mut self, i: usize) -> &mut Self {
        let left = self.l.library.layout.get().map_or(0.0, |layout| layout.left + layout.library);
        let hit = self.lay().into_iter().find(|hit| hit.id == ButtonId::SelectProfile(i) && hit.x > left);
        let hit = hit.expect("a shortcut on Home");
        self.cursor = (hit.x + hit.w * 0.5, hit.y + hit.h * 0.5);
        self
    }
    fn at(&mut self, u: f32, v: f32) -> &mut Self {
        self.cursor = (self.size[0] as f32 * u, self.size[1] as f32 * v);
        self
    }
    fn scroll(&mut self, by: f32) -> &mut Self {
        self.lay();
        self.l.wheel((self.size[0] as f32 * 0.5, self.size[1] as f32 * 0.5), -by);
        self
    }
    fn typed(&mut self, text: &str) -> &mut Self {
        self.l.typed(text);
        self
    }
    fn cherry(&mut self, content: ProfileContent) -> &mut Self {
        self.press(ButtonId::SelectProfile(1)).press(ButtonId::SelectProfileContent(content))
    }
}

type State = (&'static str, fn() -> World, fn(&mut Pc));

fn stopped() -> World {
    let error = "The connection was lost.".into();
    World { setup: Some(Setup::Failed { stage: Stage::Download, error }), ..World::default() }
}

fn states() -> Vec<State> {
    use ProfileContent::{Imported, Mods, Packs, Shaders};
    let own = World::default;
    let capes = || World { drawn_capes: true, ..World::default() };
    let three_skins = || World { drawn_capes: true,
        studio_skin_seed: Some(&[(2, true), (1, false), (0, false)]), ..World::default() };
    vec![
        ("home", own, |pc| { pc.press(ButtonId::GoHome); }),
        ("home-hover", own, |pc| { pc.press(ButtonId::GoHome).press(ButtonId::Desktop(Command::CloseNews)).shortcut(4); }),
        ("library-row-hover", own, |pc| {
            pc.press(ButtonId::GoHome);
            if pc.l.library.layout.get().unwrap().library == super::super::shell::RAIL {
                pc.press(ButtonId::ToggleLibrary);
            }
            pc.hover(ButtonId::SelectProfile(1));
        }),
        ("discover-shelf-hover", own, |pc| {
            pc.press(ButtonId::GoHome).press(ButtonId::Desktop(Command::CloseNews)).scroll(200.0);
            pc.hover(ButtonId::FindProject(Packs, 0));
        }),
        ("discover-shelf-keyboard", own, |pc| {
            pc.press(ButtonId::GoHome).press(ButtonId::Desktop(Command::CloseNews)).scroll(200.0);
            pc.lay().iter().find(|h| h.id == ButtonId::FindProject(Packs, 0)).expect("first shelf card");
            pc.l.library.focus = Some((ButtonId::FindProject(Packs, 0), 0));
        }),
        ("discover-show-all", own, |pc| {
            pc.press(ButtonId::GoHome).press(ButtonId::Desktop(Command::CloseNews)).scroll(200.0);
            pc.press(ButtonId::Discover(Packs));
        }),
        ("home-next", own, |pc| { pc.press(ButtonId::GoHome).hover(ButtonId::Desktop(Command::StepProfile(true))); }),
        ("home-transport-hover", own, |pc| { pc.press(ButtonId::GoHome).hover(ButtonId::PlaySelected); }),
        ("profiles-expanded", capes, |pc| {
            // The minimum window may have only a rail before the resize. Seed
            // the expanded state as though it were retained from a wider window.
            if pc.lay().iter().any(|h| h.id == ButtonId::Desktop(Command::MaximizeLibrary)) {
                pc.press(ButtonId::Desktop(Command::MaximizeLibrary));
            } else {
                pc.l.handle_button(ButtonId::Desktop(Command::MaximizeLibrary));
            }
        }),
        ("wardrobe-edge-peek", capes, |pc| {
            pc.l.library.hidden = true;
            let hit = pc.lay().into_iter().find(|h| h.id == ButtonId::ToggleWardrobe && h.y == super::super::shell::HEADER).unwrap();
            pc.cursor = (hit.x + 8.0, hit.y + hit.h * 0.5);
        }),
        ("wardrobe-peek-opened", capes, |pc| {
            pc.l.library.hidden = true;
            let hit = pc.lay().into_iter().find(|h| h.id == ButtonId::ToggleWardrobe && h.y == super::super::shell::HEADER).unwrap();
            pc.cursor = (hit.x + 8.0, hit.y + hit.h * 0.5);
            pc.press(ButtonId::ToggleWardrobe);
        }),
        ("home-down", own, |pc| { pc.press(ButtonId::GoHome).scroll(420.0).at(0.5, 0.5); }),
        ("home-packs", own, |pc| { pc.press(ButtonId::GoHome).press(ButtonId::FeedFilter(Some(Packs))); }),
        ("profile-green", own, |pc| { pc.press(ButtonId::SelectProfile(0)); }),
        ("profile-violet", own, |pc| { pc.press(ButtonId::SelectProfile(4)); }),
        ("profile-mods", own, |pc| { pc.cherry(Mods).hover(ButtonId::OpenProfileModDetails(1)); }),
        ("profile-packs", own, |pc| { pc.cherry(Packs); }),
        ("profile-shaders-down", own, |pc| { pc.cherry(Shaders).scroll(400.0); }),
        ("profile-imported", own, |pc| { pc.cherry(Imported); }),
        ("profile-empty", || World { no_mods: true, ..World::default() }, |pc| { pc.press(ButtonId::SelectProfile(2)); }),
        ("profile-menu", own, |pc| { pc.cherry(Mods).press(ButtonId::Desktop(Command::ProfileOptions)); }),
        ("profile-share", own, |pc| {
            pc.cherry(Mods).press(ButtonId::Desktop(Command::ProfileOptions)).press(ButtonId::Desktop(Command::ShareProfile));
        }),
        ("profile-edit", own, |pc| {
            pc.cherry(Mods).press(ButtonId::Desktop(Command::ProfileOptions)).press(ButtonId::Desktop(Command::EditProfile));
        }),
        ("vanilla-profile-menu", own, |pc| {
            pc.press(ButtonId::SelectProfile(0)).press(ButtonId::Desktop(Command::ProfileOptions));
        }),
        ("vanilla-profile-edit", own, |pc| {
            pc.press(ButtonId::SelectProfile(0)).press(ButtonId::Desktop(Command::ProfileOptions))
                .press(ButtonId::Desktop(Command::EditProfile));
        }),
        ("profile-delete", own, |pc| {
            pc.cherry(Mods).press(ButtonId::Desktop(Command::ProfileOptions)).press(ButtonId::DeleteTabProfile);
        }),
        ("mod-menu", own, |pc| { pc.cherry(Mods).press(ButtonId::PhoneModAction(ModAction::Open(0))); }),
        ("pack-menu", own, |pc| { pc.cherry(Packs).press(ButtonId::OpenInstalledPackMenu(0)); }),
        ("create-hover", own, |pc| { pc.press(ButtonId::GoHome).hover(ButtonId::Desktop(Command::Create)); }),
        ("create", own, |pc| { pc.press(ButtonId::Desktop(Command::Create)); }),
        ("create-form", own, |pc| {
            pc.press(ButtonId::Desktop(Command::Create)).press(ButtonId::Desktop(Command::NewProfile)).typed("Cherry");
        }),
        ("create-form-upload", own, |pc| {
            pc.press(ButtonId::Desktop(Command::Create)).press(ButtonId::Desktop(Command::NewProfile))
                .typed("Cherry").press(ButtonId::Desktop(Command::FormCover));
            let root = pc.l.pack_root.as_deref().unwrap();
            std::fs::write(root.join(crate::launcher_backend::profile_art::PICKED_FILE),
                include_bytes!("art/profile-0.webp")).unwrap();
            assert!(pc.l.poll_icon());
        }),
        ("sort", own, |pc| {
            if !pc.lay().iter().any(|h| h.id == ButtonId::LibrarySort) { pc.press(ButtonId::ToggleLibrary); }
            pc.press(ButtonId::LibrarySort);
        }),
        ("list-search", own, |pc| {
            if !pc.lay().iter().any(|h| h.id == ButtonId::ToggleProfileSearch) { pc.press(ButtonId::ToggleLibrary); }
            pc.press(ButtonId::ToggleProfileSearch).typed("wor");
        }),
        ("search", own, |pc| { pc.press(ButtonId::SearchLibrary); }),
        ("search-typed", own, |pc| { pc.press(ButtonId::SearchLibrary).typed("er"); }),
        ("search-results", own, |pc| { pc.press(ButtonId::SearchLibrary).typed("er"); pc.l.mod_search_focused = false; }),
        ("browse", own, |pc| { pc.press(ButtonId::SearchLibrary); pc.l.mod_search_focused = false; }),
        ("add-mods", own, |pc| { pc.press(ButtonId::SelectProfile(1)); pc.l.handle_button(ButtonId::Discover(Mods)); }),
        ("add-packs", own, |pc| { pc.press(ButtonId::SelectProfile(1)); pc.l.handle_button(ButtonId::Discover(Packs)); pc.typed("fix"); }),
        ("add-nothing", || World { offline: true, ..World::default() }, |pc| { pc.l.handle_button(ButtonId::Discover(Shaders)); }),
        ("settings", own, |pc| { pc.press(ButtonId::OpenSettings); }),
        ("settings-down", own, |pc| { pc.press(ButtonId::OpenSettings).scroll(5000.0).at(0.5, 0.6); }),
        ("settings-export-world", own, |pc| {
            pc.press(ButtonId::OpenSettings).press(ButtonId::FocusSettingsFilter).typed("Export World");
        }),
        ("log", own, |pc| { pc.press(ButtonId::OpenLog); }),
        ("account-menu", own, |pc| { pc.press(ButtonId::Desktop(Command::Account)); }),
        ("player", own, |pc| { pc.press(ButtonId::Desktop(Command::Account)).press(ButtonId::Desktop(Command::Profile)); }),
        ("accounts", own, |pc| { pc.press(ButtonId::GoHome).press(ButtonId::Desktop(Command::Account)).press(ButtonId::OpenAccountSwitcher); }),
        ("news", own, |pc| { pc.press(ButtonId::Desktop(Command::News)); }),
        ("skins", capes, |pc| { pc.l.handle_button(ButtonId::OpenSkins); }),
        ("skins-down", capes, |pc| { pc.l.handle_button(ButtonId::OpenSkins); pc.scroll(5000.0).hover(ButtonId::UseCape(Some(4))); }),
        ("skins-alone", capes, |pc| { pc.l.handle_button(ButtonId::OpenSkins); pc.l.library.hidden = true; }),
        ("skin-editor", own, |pc| { pc.l.handle_button(ButtonId::EditSkin); }),
        ("panels-closed", own, |pc| { pc.press(ButtonId::ToggleLibrary); pc.l.library.hidden = true; }),
        ("home-closed", own, |pc| { pc.press(ButtonId::GoHome).press(ButtonId::ToggleLibrary); pc.l.library.hidden = true; pc.l.library.news_read = true; }),
        ("home-read", own, |pc| { pc.press(ButtonId::GoHome).press(ButtonId::Desktop(Command::CloseNews)); }),
        ("home-rail", own, |pc| { pc.press(ButtonId::GoHome); pc.l.library.collapsed = true; pc.l.library.widths[1] = Some(284.0); }),
        ("tab-key", own, |pc| {
            for _ in 0..6 {
                with_ui(pc.size, pc.cursor, |ui| pc.l.shortcut(Shortcut::Next(true), ui));
            }
        }),
        ("setting-up", running, |_| {}),
        ("now-preparing", running, |pc| { pc.l.handle_button(ButtonId::ViewInstallScreen); }),
        ("now-preparing-scrolled", running, |pc| { pc.l.handle_button(ButtonId::ViewInstallScreen); pc.scroll(5000.0); }),
        ("wardrobe-full-width", capes, |pc| { pc.l.handle_button(ButtonId::OpenSkins); }),
        ("wardrobe-slots-first-group", three_skins, |pc| { pc.l.handle_button(ButtonId::OpenSkins); }),
        ("wardrobe-emerald", three_skins, |pc| {
            // Seed the chosen theme locally without writing a shared fixture preference.
            pc.l.theme = 1;
            pc.l.handle_button(ButtonId::OpenSkins);
            pc.hover(ButtonId::SkinSlot(1));
        }),
        ("wardrobe-slots-empty-group", three_skins, |pc| {
            pc.l.handle_button(ButtonId::OpenSkins);
            pc.lay();
            let swap = ButtonId::Desktop(Command::SwitchSkinProfiles);
            for _ in 1..super::super::SKIN_SLOTS / pc.l.library.studio_skin_rows.get().clamp(1, 3) {
                pc.press(swap);
            }
        }),
        ("wardrobe-full-width-collection", capes, |pc| { pc.l.handle_button(ButtonId::OpenSkins); pc.scroll(5000.0); }),
        ("setup-failed", stopped, |_| {}),
        ("setup-failed-question", stopped, |pc| { pc.l.install_modal_open = true; }),
        ("welcome", || World { signed_out: true, ..World::default() }, |_| {}),
        ("welcome-published", || World { signed_out: true, published: true, ..World::default() }, |_| {}),
        ("sign-in-code", || World { signed_out: true, ..World::default() }, |pc| { pc.press(ButtonId::SignInMicrosoft); }),
        ("sign-in-opened", || World { signed_out: true, ..World::default() }, |pc| {
            pc.press(ButtonId::SignInMicrosoft).press(ButtonId::OpenBrowserUrl).press(ButtonId::CopySignInCode);
        }),
        ("sign-in-failed", || World { signed_out: true, ..World::default() }, |pc| {
            pc.l.backend.sign_in_ely("fixture", "badpass", "").unwrap();
        }),
        ("sign-in-offline", || World { signed_out: true, ..World::default() }, |pc| {
            pc.press(ButtonId::OpenOfflineEntry).typed("PictureSteve");
        }),
        ("sign-in-ely", || World { signed_out: true, ..World::default() }, |pc| { pc.press(ButtonId::OpenElyEntry); }),
        ("add-account", own, |pc| { pc.press(ButtonId::OpenAccountSwitcher).press(ButtonId::AddAccount); }),
        ("play-waits", own, |pc| { pc.press(ButtonId::SelectProfile(1)); pc.l.note(crate::launcher_backend::i18n::tr("Finishing game files…")); }),
        // A game plays the first profile while the page shows another; Create had to wait.
        ("playing", own, |pc| {
            pc.press(ButtonId::SelectProfile(0)).l.set_game_running(Some(std::time::Instant::now()));
            pc.press(ButtonId::SelectProfile(1)).press(ButtonId::Desktop(Command::Create));
        }),
        ("profile-playing", own, |pc| {
            pc.press(ButtonId::SelectProfile(1)).l.set_game_running(Some(std::time::Instant::now()));
            pc.hover(ButtonId::SelectProfile(1)).hover(ButtonId::StopGame);
        }),
        ("playing-menu", own, |pc| {
            pc.press(ButtonId::SelectProfile(0)).l.set_game_running(Some(std::time::Instant::now()));
            pc.press(ButtonId::Desktop(Command::Account));
        }),
        ("import", own, |pc| { pc.press(ButtonId::Desktop(Command::Create)).press(ButtonId::OpenInstalledImport); }),
        ("welcome-settings", || World { signed_out: true, ..World::default() }, |pc| { pc.press(ButtonId::OpenSettings); }),
    ]
}

#[test]
fn compact_chrome_expands_in_place_without_changing_the_actions_or_panels() {
    const AWAY: (f32, f32) = (-1.0, -1.0);
    crate::ui_theme::set_max_density(1.0);
    let root = tempfile::tempdir().unwrap();
    let size = [800, 600];
    let mut l = launcher(Phone { name: "pc", size, density: 1.0 }, root.path(), World::default());
    l.set_safe_insets(SafeInsets::default());
    (l.android_static_top, l.android_dock_bottom) = (None, None);
    l.set_desktop(true);
    l.motion.on.set(false);
    let mut pc = Pc { l, size, cursor: AWAY };
    pc.press(ButtonId::GoHome);
    let first = |pc: &Pc, id| pc.lay().into_iter().find(|h| h.id == id).unwrap();
    let center = |h: HitRect| (h.x + h.w * 0.5, h.y + h.h * 0.5);
    let play = ButtonId::PlaySelected;
    let prev = ButtonId::Desktop(Command::StepProfile(false));
    let next = ButtonId::Desktop(Command::StepProfile(true));
    let idle = first(&pc, play);
    assert_eq!((idle.w, idle.h), (32.0, 32.0));
    assert_eq!(center(idle), (400.0, 544.0));
    let neighbour = center(first(&pc, prev));
    assert_eq!(center(first(&pc, next)), (448.0, 544.0));
    pc.cursor = center(idle);
    let hover = first(&pc, play);
    assert_eq!((hover.w, hover.h), (114.0, 36.0));
    assert_eq!(center(hover), center(idle));
    assert_eq!(neighbour, (352.0, 544.0));
    assert_eq!(center(first(&pc, prev)), (311.0, 544.0));
    assert_eq!(center(first(&pc, next)), (489.0, 544.0));
    // Both arrows are not only symmetric at rest and at full hover but follow
    // the same Play width throughout the interpolation, leaving a 16dp hit gap.
    for step in 0..=16 {
        let width = 32.0 + (114.0 - 32.0) * step as f32 / 16.0;
        let offset = super::super::desktop::transport_arrow_offset(width);
        assert!((offset - width * 0.5 - 16.0 - 16.0).abs() < 0.001);
        assert!(400.0 - offset - 16.0 > 0.0 && 400.0 + offset + 16.0 < 800.0);
    }
    pc.cursor = AWAY;
    assert_eq!(first(&pc, play).w, 32.0);
    pc.l.library.focus = Some((play, 0));
    assert_eq!(first(&pc, play).w, 114.0);
    pc.l.library.focus = None;
    assert_eq!(first(&pc, ButtonId::SearchLibrary).w, 48.0);
    pc.size = [840, 620];
    assert!(first(&pc, ButtonId::SearchLibrary).w > 200.0);
    pc.size = [1440, 900];
    pc.l.library.widths[0] = Some(280.0);
    let create = ButtonId::Desktop(Command::Create);
    assert_eq!(first(&pc, create).w, 35.0);
    pc.l.library.widths[0] = Some(382.0);
    assert!(first(&pc, create).w > 80.0);

    pc.l.library.hidden = true;
    let edge = |pc: &Pc| pc.lay().into_iter()
        .find(|h| h.id == ButtonId::ToggleWardrobe && h.y == super::super::shell::HEADER).unwrap();
    let closed = edge(&pc);
    let layout = pc.l.library.layout.get().unwrap();
    pc.cursor = center(closed);
    let peek = edge(&pc);
    assert_eq!((closed.w, peek.w), (38.0, 56.0));
    assert_eq!(pc.l.library.layout.get().unwrap().detail, layout.detail);
    assert!(pc.l.library.hidden);
    pc.cursor = AWAY;
    assert_eq!(edge(&pc).w, closed.w);
    pc.l.library.focus = Some((ButtonId::ToggleWardrobe, 0));
    assert_eq!(edge(&pc).w, peek.w);
    assert!(pc.l.library.hidden);
    pc.l.library.focus = None;

    pc.cherry(ProfileContent::Imported);
    let add = first(&pc, ButtonId::Discover(ProfileContent::Mods));
    let import = first(&pc, ButtonId::OpenInstalledImport);
    assert_eq!((add.w, add.h, import.w, import.h), (40.0, 40.0, 40.0, 40.0));
    assert!(add.x + add.w < import.x);
    pc.press(ButtonId::OpenInstalledImport);
    assert!(pc.l.installed_import_open && pc.l.library.add.is_none());
}

#[test]
fn settings_export_keeps_full_selected_world_and_keyboard_actions_at_minimum_width() {
    crate::ui_theme::set_max_density(1.0);
    let root = tempfile::tempdir().unwrap();
    let size = [800, 600];
    let mut l = launcher(Phone { name: "pc", size, density: 1.0 }, root.path(), World::default());
    l.set_safe_insets(SafeInsets::default());
    (l.android_static_top, l.android_dock_bottom) = (None, None);
    l.set_desktop(true);
    l.motion.on.set(false);
    let mut pc = Pc { l, size, cursor: (-1.0, -1.0) };
    pc.press(ButtonId::OpenSettings).press(ButtonId::FocusSettingsFilter).typed("Export World");
    let check = |pc: &mut Pc, name: &str| {
        let hits = pc.lay();
        let next = hits.iter().find(|h| h.id == ButtonId::CycleExportWorld).expect("next world");
        let export = hits.iter().find(|h| h.id == ButtonId::ExportWorld).expect("export world");
        assert!(next.x + next.w < export.x && next.y == export.y);
        let (_, top, width, page_h) = pc.l.library.layout.get().unwrap().page();
        let (lines, row_h) = with_ui(size, (-1.0, -1.0), |ui| pc.l.desktop_export_world_layout(ui, width));
        assert_eq!(lines, [name], "the selected world is painted whole underneath the row");
        assert!(row_h >= 60.0 && next.y + next.h + 20.0 <= top + page_h);
        for id in [ButtonId::CycleExportWorld, ButtonId::ExportWorld] {
            pc.l.library.focus = Some((id, 0));
            let point = with_ui(size, (-1.0, -1.0), |ui| pc.l.focused_point(ui)).expect("keyboard activation point");
            assert_eq!(hits.iter().rev().find(|h| h.contains(point)).map(|h| h.id), Some(id));
        }
        pc.l.library.focus = None;
        pc.l.library.keyed = false;
    };
    check(&mut pc, "New World");
    pc.press(ButtonId::CycleExportWorld);
    check(&mut pc, "Creative Flat");
}

#[test]
fn installed_row_menus_fit_above_transport_at_minimum_window() {
    crate::ui_theme::set_max_density(1.0);
    let root = tempfile::tempdir().unwrap();
    pack_files(root.path());
    let size = [800, 600];
    let footer = size[1] as f32 - super::super::shell::bar_height(size[1] as f32);
    for (content, open, action) in [
        (ProfileContent::Mods, ButtonId::PhoneModAction(ModAction::Open(0)), ButtonId::PhoneModAction(ModAction::Details)),
        (ProfileContent::Packs, ButtonId::OpenInstalledPackMenu(0), ButtonId::AskRemoveInstalledPack),
    ] {
        let mut l = launcher(Phone { name: "pc", size, density: 1.0 }, root.path(), World::default());
        l.set_safe_insets(SafeInsets::default());
        (l.android_static_top, l.android_dock_bottom) = (None, None);
        l.set_desktop(true);
        l.motion.on.set(false);
        let mut pc = Pc { l, size, cursor: (-1.0, -1.0) };
        pc.cherry(content).press(open);
        let hits = pc.lay();
        let (x, y, w, h) = pc.l.library.menu_bounds.get().expect("installed menu bounds");
        assert!(y >= super::super::shell::HEADER + 8.0 && y + h <= footer - 8.0);
        if content == ProfileContent::Mods {
            assert!(pc.l.library.menu_anchor.1 + h > footer - 8.0, "fixture exercises a genuine flip");
            assert!(y + h <= pc.l.library.menu_anchor.1 - 32.0);
        }
        let hit = hits.iter().find(|h| h.id == action).expect("menu action still reachable");
        assert!(hit.x >= x && hit.x + hit.w <= x + w && hit.y >= y && hit.y + hit.h <= y + h);
        let center = (hit.x + hit.w * 0.5, hit.y + hit.h * 0.5);
        assert_eq!(hits.iter().rev().find(|h| h.contains(center)).map(|h| h.id), Some(action));
    }
}

#[test]
fn narrow_home_shortcut_hover_keeps_title_room_by_overlaying_cover() {
    crate::ui_theme::set_max_density(1.0);
    let root = tempfile::tempdir().unwrap();
    let size = [800, 600];
    let mut l = launcher(Phone { name: "pc", size, density: 1.0 }, root.path(), World::default());
    l.set_safe_insets(SafeInsets::default());
    (l.android_static_top, l.android_dock_bottom) = (None, None);
    l.set_desktop(true);
    l.motion.on.set(false);
    let mut pc = Pc { l, size, cursor: (-1.0, -1.0) };
    pc.press(ButtonId::GoHome).press(ButtonId::Desktop(Command::CloseNews));
    let lib = pc.l.library.layout.get().unwrap();
    let tile = *pc.lay().iter().find(|h| h.id == ButtonId::SelectProfile(4) && h.x > lib.left + lib.library).unwrap();
    pc.cursor = (tile.x + tile.w * 0.5, tile.y + tile.h * 0.5);
    let hits = pc.lay();
    let play = hits.iter().find(|h| h.id == ButtonId::PlayProfile(4) && h.y >= tile.y && h.y < tile.y + tile.h).unwrap();
    assert!(play.x >= tile.x && play.x + play.w <= tile.x + tile.h);
    let target = |point| hits.iter().rev().find(|h| h.contains(point)).unwrap().id;
    assert_eq!(target((play.x + play.w * 0.5, play.y + play.h * 0.5)), ButtonId::PlayProfile(4));
    assert_eq!(target((tile.x + tile.h + 12.0, tile.y + tile.h * 0.5)), tile.id);
    let same_tile = hits.iter().find(|h| h.id == tile.id && h.x == tile.x && h.y == tile.y).unwrap();
    assert_eq!((same_tile.w, same_tile.h), (tile.w, tile.h));
}

#[test]
fn narrow_library_expands_for_sort_and_search_then_collapses_to_the_rail() {
    use super::super::shell::{HEADER, RAIL};
    crate::ui_theme::set_max_density(1.0);
    let root = tempfile::tempdir().unwrap();
    for size in [[800, 600], [840, 620]] {
        let mut l = launcher(Phone { name: "pc", size, density: 1.0 }, root.path(), World::default());
        l.set_safe_insets(SafeInsets::default());
        (l.android_static_top, l.android_dock_bottom) = (None, None);
        l.set_desktop(true);
        l.motion.on.set(false);
        let mut pc = Pc { l, size, cursor: (-1.0, -1.0) };
        assert!(!pc.lay().iter().any(|h| h.id == ButtonId::LibrarySort));
        assert_eq!(pc.l.library.layout.get().unwrap().library, RAIL);
        pc.press(ButtonId::ToggleLibrary);
        let hits = pc.lay();
        let find = |id| hits.iter().find(|h| h.id == id).unwrap();
        let create = find(ButtonId::Desktop(Command::Create));
        let collapse = find(ButtonId::ToggleLibrary);
        let expand = find(ButtonId::Desktop(Command::MaximizeLibrary));
        assert!(collapse.x + collapse.w < create.x && create.x + create.w < expand.x && expand.y >= HEADER);
        assert!(pc.l.library.layout.get().unwrap().library > RAIL);
        assert!(pc.l.library.hidden);
        assert!(find(ButtonId::LibrarySort).w > 0.0);
        pc.press(ButtonId::LibrarySort);
        pc.press(ButtonId::ChooseLibrarySort(super::super::desktop_menu::LibraryOrder::Name));
        pc.press(ButtonId::ToggleProfileSearch).typed("wor");
        assert_eq!(pc.l.library.query, "wor");
        pc.press(ButtonId::ToggleLibrary);
        assert_eq!(pc.l.library.layout.get().unwrap().library, RAIL);
        assert!(!pc.l.library.search_open);
    }
}

#[test]
fn wardrobe_preview_reflows_profile_and_keeps_editor_actions_spaced() {
    use super::super::shell::HEADER;
    crate::ui_theme::set_max_density(1.0);
    let root = tempfile::tempdir().unwrap();
    for size in [[800, 600], [1200, 760]] {
        let mut l = launcher(Phone { name: "pc", size, density: 1.0 }, root.path(), World { drawn_capes: true, ..World::default() });
        l.set_safe_insets(SafeInsets::default());
        (l.android_static_top, l.android_dock_bottom) = (None, None);
        l.set_desktop(true);
        l.motion.on.set(false);
        let mut pc = Pc { l, size, cursor: (-1.0, -1.0) };
        pc.l.handle_button(ButtonId::OpenSkins);
        let hits = pc.lay();
        let (sx, sy, sw, sh) = pc.l.panel_model.get().unwrap();
        assert!(pc.l.library.layout.get().is_none());
        let edit = hits.iter().find(|h| h.id == ButtonId::EditSkin).unwrap();
        let reset = hits.iter().find(|h| h.id == ButtonId::ResetSkinView).unwrap();
        let arms = hits.iter().find(|h| h.id == ButtonId::SkinArms(false)).unwrap();
        let slim = hits.iter().find(|h| h.id == ButtonId::SkinArms(true)).unwrap();
        assert!(arms.x > size[0] as f32 * 0.5 && edit.y >= sy + sh);
        assert_eq!(edit.y, reset.y);
        assert!(reset.x + reset.w + 11.9 <= edit.x);
        assert!(((reset.x + edit.x + edit.w) * 0.5 - (arms.x + slim.x + slim.w) * 0.5).abs() <= 1.0);
        assert!(reset.x >= arms.x && edit.x + edit.w <= slim.x + slim.w + 0.01);
        assert!(reset.y > arms.y + arms.h);
        assert!(reset.x >= sx + sw); // inspector, not the model
        assert!((arms.x + arms.w - slim.x).abs() <= 0.01); // one continuous segmented control
        pc.l.handle_button(ButtonId::EditSkin);
        let hits = pc.lay();
        let (_, sy, _, sh) = pc.l.panel_model.get().unwrap();
        let row = |id| *hits.iter().find(|h| h.id == id).unwrap();
        let reset = row(ButtonId::ResetSkinView);
        let arms = row(ButtonId::SkinArms(false));
        let capes = row(ButtonId::OpenCapes);
        assert!(reset.y >= sy + sh + 15.0);
        assert!(arms.y >= reset.y + reset.h + 11.0);
        assert!(capes.y >= arms.y + arms.h + 15.0);
        let ((_, strip_y, _, strip_h), _) = pc.l.cape_strip_bounds.get().unwrap();
        let upload = row(ButtonId::PickSkin);
        assert!(strip_y + strip_h + 16.0 <= upload.y);
        assert!(upload.y + upload.h <= size[1] as f32);
        pc.l.handle_button(ButtonId::CloseWardrobe);
        pc.cherry(ProfileContent::Imported);
        pc.l.library.hidden = true;
        let hits = pc.lay();
        let edge = *hits.iter().find(|h| h.id == ButtonId::ToggleWardrobe && h.y == HEADER).unwrap();
        let sort = *hits.iter().find(|h| h.id == ButtonId::SortContents).unwrap();
        pc.cursor = (edge.x + 8.0, edge.y + edge.h * 0.5);
        let hits = pc.lay();
        let peek = *hits.iter().find(|h| h.id == ButtonId::ToggleWardrobe && h.y == HEADER).unwrap();
        let moved = *hits.iter().find(|h| h.id == ButtonId::SortContents).unwrap();
        assert!(peek.w > edge.w && moved.x == sort.x && moved.x + moved.w <= peek.x - 24.0);
        assert_eq!(pc.l.library.layout.get().unwrap().right, 0.0);
    }
}

/// `MERIDIAN_DESKTOP_PICTURES` names a fresh folder; without a software Vulkan adapter only the
/// controls are checked. `MERIDIAN_ONLY` picks the states whose names hold it, `MERIDIAN_SIZES`
/// (`1920x1033,1280x800`) other window sizes, and `MERIDIAN_PART=2/6` every sixth picture from the
/// third on, for six programs side by side.
#[test]
#[ignore = "pictures of the PC launcher; needs a software Vulkan adapter"]
fn desktop_picture_proof() {
    let dir = PathBuf::from(std::env::var_os("MERIDIAN_DESKTOP_PICTURES").expect("set a fresh pictures folder"));
    std::fs::create_dir(&dir).expect("never overwrite earlier pictures");
    let only = std::env::var("MERIDIAN_ONLY").unwrap_or_default();
    let sizes = std::env::var("MERIDIAN_SIZES").unwrap_or_default();
    let sizes = sizes.split(',').filter_map(|size| size.split_once('x'));
    let mut sizes: Vec<[u32; 2]> = sizes.map(|(w, h)| [w.parse().unwrap(), h.parse().unwrap()]).collect();
    if sizes.is_empty() {
        sizes.extend(SIZES);
    }
    let part = std::env::var("MERIDIAN_PART").unwrap_or_else(|_| "0/1".into());
    let (part, parts) = part.split_once('/').expect("a part like 2/6");
    let (part, parts): (usize, usize) = (part.parse().unwrap(), parts.parse().unwrap());
    let mut count = 0;
    let root = tempfile::tempdir().unwrap();
    pack_files(root.path());
    let mut failed = Vec::new();
    // As in the program: at the display's own scale, so that a larger window shows more.
    crate::ui_theme::set_max_density(1.0);
    for size in sizes {
        for (name, world, reach) in states().into_iter().filter(|state| state.0.contains(&only)) {
            count += 1;
            if count % parts != part {
                continue;
            }
            let name = format!("{name}-{}", size[0]);
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut l = launcher(Phone { name: "pc", size, density: 1.0 }, root.path(), world());
                l.set_safe_insets(SafeInsets::default());
                (l.android_static_top, l.android_dock_bottom) = (None, None);
                l.set_desktop(true);
                let mut pc = Pc { l, size, cursor: (-1.0, -1.0) };
                pc.lay();
                reach(&mut pc);
                // The picture takes the mouse in the game's own pixels.
                let scale = HudBatch::scratch(size).scale;
                (picture_at(&pc.l, size, (pc.cursor.0 / scale, pc.cursor.1 / scale)), pc)
            }));
            let Ok((rgba, pc)) = drawn else {
                failed.push(format!("{name}: could not be reached"));
                continue;
            };
            let file = std::fs::File::create_new(dir.join(format!("{name}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, size[0], size[1]);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
            let fits = std::panic::AssertUnwindSafe(|| assert_hits_fit_without_overlap(&pc.l, size, &name));
            if let Err(why) = std::panic::catch_unwind(fits) {
                failed.push(why.downcast_ref::<String>().cloned().unwrap_or(name));
            }
        }
    }
    assert!(failed.is_empty(), "{} state(s):\n{}", failed.len(), failed.join("\n"));
}
