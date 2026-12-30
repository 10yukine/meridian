//! Real click, paint, text and backend-fixture checks for the Android profile creation layer.
use super::*;
use super::super::phone_profile_create::{Command, Flow, NameLayout};
use super::super::widgets::HitRect;

fn launcher() -> MobileLauncher { launcher_offering(vec![crate::launcher_backend::engines::MAIN]) }

fn launcher_offering(games: Vec<&'static str>) -> MobileLauncher {
    let profiles = (0..24).map(|i| Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: if i == 0 { VANILLA.into() } else { format!("test-{i}") },
        name: if i == 0 { "Vanilla".into() } else if i == 1 { "Cherry Grove".into() }
            else { format!("Test Profile {i}") },
        description: String::new(),
        mods: i,
        size: 500_000,
        worlds: 0,
        state: ProfileState::Installed,
    }).collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "LocalQA".into() }],
        active: Some(0),
        selected_profile: "test-1".into(),
        setup: Setup::Ready,
        profiles,
        games,
        ..StubBackend::default()
    }));
    l.set_safe_insets(SafeInsets { top: 24.0, right: 0.0, bottom: 28.0, left: 0.0 });
    l.motion.on.set(false);
    l.test_android_profile_create = true;
    l
}

fn id(command: Command) -> ButtonId { ButtonId::PhoneProfileCreate(command) }
fn hits(l: &MobileLauncher, size: [u32; 2]) -> Vec<HitRect> {
    with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)))
}
fn center(hit: &HitRect) -> (f32, f32) { (hit.x + hit.w * 0.5, hit.y + hit.h * 0.5) }
fn naming(l: &mut MobileLauncher, size: [u32; 2]) {
    click_button(l, size, id(Command::Open));
    click_button(l, size, id(Command::Modded));
    assert!(l.wants_text());
}

#[test]
fn android_profile_create_choices_preserve_the_entire_library_and_shield_the_scrim() {
    let size = [411, 914];
    let mut l = launcher();
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::FilterProfiles(2));
    l.handle_button(ButtonId::ChooseLibrarySort(super::super::desktop_menu::LibraryOrder::Name));
    hits(&l, size);
    l.scroll(0.0, -155.0);
    let scroll = l.feed_scroll.get();
    assert!(scroll >= 100.0);
    let before = account_route_vertices(&l, size);
    assert!(!before.is_empty());
    let starter = hits(&l, size).into_iter().find(|h| h.id == id(Command::Open)).unwrap();
    assert_eq!((starter.w, starter.h), (44.0, 44.0));
    let head = center(&starter);
    assert_eq!(l.backend.profiles().len(), 24);

    click_button(&mut l, size, id(Command::Open));
    assert!(!l.wants_text());
    assert_eq!(l.route, Route::Mods);
    assert_eq!(shown(&l, size), [id(Command::Modded), id(Command::Vanilla)]);
    let overlay = account_route_vertices(&l, size);
    assert!(overlay.len() > before.len() && overlay.starts_with(&before));
    assert!(!shown(&l, size).contains(&ButtonId::BrowseFiles));
    let choices = hits(&l, size);
    let last = center(choices.iter().find(|h| h.id == id(Command::Vanilla)).unwrap());
    let below = (last.0, last.1 + 40.0); // the sheet itself, under its last row
    with_ui(size, below, |ui| assert!(l.click(ui).is_none()));
    assert!(matches!(l.phone_profile_create, Some(Flow::Choices(_))));
    l.drag_from((40.0, 350.0));
    l.scroll(0.0, -900.0);
    l.wheel((40.0, 350.0), -900.0);
    l.typed("text should not reach a background field");
    l.backspace();
    assert_eq!(l.feed_scroll.get(), scroll);

    with_ui(size, head, |ui| assert!(l.click(ui).is_none()));
    assert!(l.phone_profile_create.is_none());
    assert_eq!(l.route, Route::Mods);
    assert_eq!(l.feed_scroll.get(), scroll);
    assert_eq!(l.library.filter, 2);
    assert_eq!(l.library.order, super::super::desktop_menu::LibraryOrder::Name);
    assert_eq!(l.backend.selected_profile(), "test-1");
    assert_eq!(l.backend.profiles().len(), 24);
    assert_eq!(account_route_vertices(&l, size), before);
}

#[test]
fn android_profile_create_only_explicit_enabled_create_appends_and_opens_detail() {
    let size = [411, 914];
    let mut l = launcher();
    click_button(&mut l, size, ButtonId::OpenMods);
    naming(&mut l, size);
    assert!(!shown(&l, size).contains(&id(Command::Confirm)));
    for invalid in ["  ", "vAnIlLa", "cherry GROVE"] {
        l.typed(invalid);
        assert!(!shown(&l, size).contains(&id(Command::Confirm)));
        assert_eq!(l.backend.profiles().len(), 24);
        assert!(l.escape());
        naming(&mut l, size);
    }
    l.typed("  Moon Lab  \n");
    assert!(!l.wants_text());
    assert!(shown(&l, size).contains(&id(Command::Confirm)));
    assert_eq!(l.backend.profiles().len(), 24); // typing and Enter are inert
    assert_eq!(l.backend.selected_profile(), "test-1");
    click_button(&mut l, size, id(Command::Confirm));
    assert!(l.phone_profile_create.is_none());
    assert_eq!(l.backend.profiles().len(), 25);
    assert_eq!(l.backend.selected_profile(), "moon-lab");
    assert_eq!(l.backend.profiles().last().unwrap().name, "Moon Lab");
    assert_eq!(l.route, Route::Home);
    assert!(l.detail_from_list && l.profile_detail);
    assert!(l.handle_phone_profile_create(Command::Confirm).is_none());
    assert_eq!(l.backend.profiles().len(), 25);
}

#[test]
fn android_profile_create_cancel_vanilla_and_offline_qa_cannot_create() {
    let size = [411, 914];
    let mut l = launcher();
    click_button(&mut l, size, ButtonId::OpenMods);
    naming(&mut l, size);
    l.typed("Discard me");
    click_button(&mut l, size, id(Command::Close));
    assert_eq!(l.route, Route::Mods);
    assert_eq!(l.backend.profiles().len(), 24);
    assert_eq!(l.backend.selected_profile(), "test-1");
    naming(&mut l, size);
    l.typed("Back discards me");
    assert!(l.escape());
    assert_eq!(l.backend.profiles().len(), 24);

    l.test_offline_qa_profile_create = true;
    naming(&mut l, size);
    l.typed("Never written from QA");
    click_button(&mut l, size, id(Command::Confirm));
    assert!(matches!(l.phone_profile_create, Some(Flow::Naming(_))));
    assert_eq!(l.route, Route::Mods);
    assert_eq!(l.backend.profiles().len(), 24);
    assert_eq!(l.backend.selected_profile(), "test-1");
    assert!(l.escape());
    click_button(&mut l, size, id(Command::Open));
    click_button(&mut l, size, id(Command::Vanilla));
    assert!(l.wants_text());
    assert_eq!(l.backend.selected_profile(), "test-1");
    l.typed("QA Vanilla");
    click_button(&mut l, size, id(Command::Confirm));
    assert_eq!(l.backend.profiles().len(), 24);
    assert!(l.escape());
    l.test_offline_qa_profile_create = false;
    click_button(&mut l, size, id(Command::Open));
    click_button(&mut l, size, id(Command::Vanilla));
    l.typed("Quiet Vanilla\n");
    assert_eq!(l.backend.profiles().len(), 24);
    click_button(&mut l, size, id(Command::Confirm));
    assert_eq!(l.backend.selected_profile(), "quiet-vanilla");
    assert!(l.backend.profile_is_named_vanilla("quiet-vanilla"));
    assert_eq!(l.backend.profiles().len(), 25);
    assert_eq!(l.backend.profiles().iter().filter(|p| p.id == VANILLA).count(), 1);
    assert_eq!(l.route, Route::Home);
    assert!(l.profile_detail);
    assert_eq!(l.import_profile(ImportKind::Mod), "quiet-vanilla");
    for kind in [ImportKind::World, ImportKind::ResourcePack, ImportKind::ShaderPack] {
        assert_eq!(l.import_profile(kind), "quiet-vanilla");
        assert!(!l.blocked_named_vanilla_import(kind, "quiet-vanilla"));
    }
    assert!(l.blocked_named_vanilla_import(ImportKind::Mod, "quiet-vanilla"));
    assert!(l.blocked_named_vanilla_import(ImportKind::NativeBundle, "quiet-vanilla"));
    l.handle_button(ButtonId::SelectProfileContent(ProfileContent::Imported));
    click_button(&mut l, size, ButtonId::OpenInstalledImport);
    assert!(!shown(&l, size).contains(&ButtonId::ImportFile(ImportKind::Mod)));
    assert!(shown(&l, size).contains(&ButtonId::ImportFile(ImportKind::ResourcePack)));
    assert!(l.escape());
    assert!(l.escape());
    click_button(&mut l, size, ButtonId::FilterProfiles(3));
    let ids = shown(&l, size);
    assert!(ids.contains(&ButtonId::SelectProfile(0)));
    assert!(ids.contains(&ButtonId::SelectProfile(24)));
    assert!(!ids.contains(&ButtonId::SelectProfile(1)));
}

#[test]
fn android_profile_create_keyboard_uses_visible_viewport_without_reflowing_library_state() {
    let size = [411, 914];
    let mut l = launcher();
    click_button(&mut l, size, ButtonId::OpenMods);
    hits(&l, size);
    l.scroll(0.0, -133.0);
    let origin_scroll = l.feed_scroll.get();
    let before = account_route_vertices(&l, size);
    naming(&mut l, size);
    let field = |l: &MobileLauncher, size| {
        hits(l, size).into_iter().find(|h| h.id == id(Command::FocusName)).unwrap()
    };
    let fallback = field(&l, size);
    assert!(fallback.y + fallback.h < 282.0);
    assert_eq!(l.feed_scroll.get(), origin_scroll);
    assert!(l.set_offline_qa_profile_create_ime_measured(true));
    let rest = field(&l, size);
    l.typed("Viewport proof");
    for keyboard in [[411, 552], [411, 402], [411, 242]] {
        let above = field(&l, keyboard);
        assert!(above.y < rest.y);
        let measured = hits(&l, keyboard);
        assert!(measured.iter().all(|h| h.y + h.h <= keyboard[1] as f32 - l.safe.bottom));
        assert!(measured.iter().all(|h| h.h >= 44.0));
        assert!(!measured.iter().any(|h| h.id == ButtonId::OpenMods));
        assert!(measured.iter().any(|h| h.id == id(Command::Confirm)));
        assert_eq!(l.feed_scroll.get(), origin_scroll);
    }
    crate::ui_theme::set_min_density(2.625);
    let real = hits(&l, [1080, 1320]); // raw A32-like renderer after the existing measured overlap
    assert!(real.iter().all(|h| h.y + h.h <= 1320.0 / 2.625 - l.safe.bottom));
    crate::ui_theme::set_min_density(1.0);
    let ticket = l.android_profile_create_ime_ticket().unwrap();
    l.release_offline_qa_profile_create_ime(); // Android Back with a visible or still-unmeasured IME
    assert!(!l.wants_text());
    assert_eq!(l.android_profile_create_ime_ticket(), Some(ticket));
    assert!(shown(&l, size).contains(&id(Command::Confirm)));
    assert!((field(&l, size).y - rest.y).abs() < 0.5);
    assert!(l.escape());
    assert_eq!(account_route_vertices(&l, size), before);
    assert_eq!(l.feed_scroll.get(), origin_scroll);
    assert_eq!(l.backend.profiles().len(), 24);
    naming(&mut l, size);
    assert_ne!(l.android_profile_create_ime_ticket(), Some(ticket)); // late replies cannot attach
    assert!(l.escape());
}

#[test]
fn android_profile_create_geometry_preserves_minimum_hits_on_short_and_rotated_forms() {
    for width in [220.0, 320.0, 411.0, 430.0, 844.0] {
        for height in [85.0, 110.0, 150.0, 178.0, 205.0, 238.0, 360.0, 510.0, 914.0] {
            for (waiting, versions) in [(false, false), (true, false), (false, true), (true, true)] {
                let safe = SafeInsets { top: 18.0, right: 9.0, bottom: 17.0, left: 13.0 };
                let plan = NameLayout::new(width, height, safe, waiting, versions);
                let actions: Vec<_> =
                    [plan.field, plan.version, plan.cancel, plan.create].into_iter().flatten().collect();
                for (i, a) in actions.iter().enumerate() {
                    assert!(a.w >= 44.0 && a.h >= 44.0);
                    assert!(a.x >= safe.left && a.y >= safe.top);
                    assert!(a.x + a.w <= width - safe.right && a.y + a.h <= height - safe.bottom);
                    for b in &actions[i + 1..] {
                        assert!((a.x + a.w <= b.x + 0.01) || (b.x + b.w <= a.x + 0.01)
                            || (a.y + a.h <= b.y + 0.01) || (b.y + b.h <= a.y + 0.01));
                    }
                }
                if plan.create.is_some() { assert!(plan.field.is_some() && plan.cancel.is_some()); }
                // No profile is made without showing which version it gets.
                assert_eq!(plan.version.is_some(), versions && plan.create.is_some());
            }
        }
    }
    let mut l = launcher();
    click_button(&mut l, [856, 384], ButtonId::OpenMods);
    let ids = shown(&l, [856, 384]);
    assert!(!ids.contains(&ButtonId::OpenNewProfile));
    assert!(ids.contains(&id(Command::Open)));
    click_button(&mut l, [856, 384], id(Command::Open));
    click_button(&mut l, [856, 384], id(Command::Vanilla));
    assert!(shown(&l, [856, 384]).contains(&id(Command::FocusName)));
    assert!(l.escape());
    click_button(&mut l, [411, 914], ButtonId::GoHome);
    assert!(!shown(&l, [411, 914]).contains(&id(Command::Open)));
}


#[test]
fn android_named_vanilla_cover_and_name_remain_editable_without_mutating_builtin_owner() {
    use crate::launcher_backend::profile_art;
    let scratch = tempfile::tempdir().unwrap();
    let size = [411, 914];
    let mut l = launcher();
    l.pack_root = Some(scratch.path().to_path_buf());
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::SelectProfile(0));
    assert_eq!(l.backend.selected_profile(), VANILLA);
    assert!(!shown(&l, size).contains(&ButtonId::EditIcon));
    assert!(l.edit_icon(ButtonId::EditIcon).is_none());
    assert!(l.icon_editor.is_none());
    assert!(l.edit_icon(ButtonId::UploadIcon).is_none());
    assert!(!scratch.path().join("profile-art").join(VANILLA).exists());

    assert!(l.escape());
    click_button(&mut l, size, id(Command::Open));
    click_button(&mut l, size, id(Command::Vanilla));
    l.typed("Editable Vanilla");
    click_button(&mut l, size, id(Command::Confirm));
    assert_eq!(l.backend.selected_profile(), "editable-vanilla");

    click_button(&mut l, size, ButtonId::EditIcon);
    assert!(matches!(click_button(&mut l, size, ButtonId::UploadIcon), Some(Action::PickProfileIcon)));
    // A synthetic local PNG receipt exercises the real decoder without opening Android Files.
    let mut bytes = Vec::new();
    {
        let mut encode = png::Encoder::new(&mut bytes, 2, 2);
        encode.set_color(png::ColorType::Rgba);
        encode.set_depth(png::BitDepth::Eight);
        let mut png = encode.write_header().unwrap();
        png.write_image_data(&[245, 0, 100, 255, 0, 200, 25, 255, 4, 5, 255, 255, 1, 2, 3, 255]).unwrap();
    }
    std::fs::write(scratch.path().join(profile_art::PICKED_FILE), bytes).unwrap();
    assert!(l.poll_icon());
    click_button(&mut l, size, ButtonId::IconCircle(true));
    click_button(&mut l, size, ButtonId::SaveIcon);
    let cover = profile_art::read_choice(scratch.path(), "editable-vanilla");
    assert!(cover.circle && cover.builtin.is_none());
    assert!(profile_art::load_custom(scratch.path(), "editable-vanilla", cover.custom.as_deref().unwrap()).is_ok());
    assert!(!scratch.path().join("profile-art").join(VANILLA).exists());
    click_button(&mut l, size, ButtonId::ProfileOptions);
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::EditProfile));
    // The Native form retains the stable owner, regardless of the visible title.
    assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { id: Some(id), .. }) if id == "editable-vanilla"));
    while let Some(DesktopMenu::ProfileForm { name, .. }) = &l.library.menu {
        if name.is_empty() { break; }
        l.backspace();
    }
    l.typed("Renamed Vanilla");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SaveProfile));
    assert_eq!(l.backend.selected_profile(), "editable-vanilla");
    assert!(l.backend.profile_is_named_vanilla("editable-vanilla"));
    assert!(l.backend.profiles().iter().any(|p| p.id == "editable-vanilla" && p.name == "Renamed Vanilla"));
    assert_eq!(profile_art::read_choice(scratch.path(), "editable-vanilla"), cover);
}

#[test]
fn android_create_grip_owns_the_whole_swipe_and_restores_both_origins() {
    let size = [411, 914];
    for from_vanilla_detail in [false, true] {
        let mut l = launcher(); // Reduced motion: no async settle in this dispatch check.
        l.test_android_add_sheet = true;
        if from_vanilla_detail {
            l.backend.select_profile(VANILLA).unwrap();
            l.open_player_detail();
        } else {
            click_button(&mut l, size, ButtonId::OpenMods);
            hits(&l, size);
            l.scroll(0.0, -155.0);
        }
        let before = account_route_vertices(&l, size);
        let origin = (l.route, l.profile_detail, l.backend.selected_profile(), l.feed_scroll.get());
        let saved = l.backend.profiles();
        let open_choices = |l: &mut MobileLauncher| {
            if from_vanilla_detail {
                // Exercise the chooser's origin invariants directly; Vanilla's
                // contextual menu intentionally no longer offers creation.
                l.handle_phone_profile_create(Command::Open);
            } else {
                click_button(l, size, id(Command::Open));
            }
            assert_eq!(shown(l, size), [id(Command::Modded), id(Command::Vanilla)]);
            assert!(!l.wants_text());
        };
        open_choices(&mut l);
        let row = hits(&l, size).into_iter().find(|hit| hit.id == id(Command::Modded)).unwrap();
        // The regular sheet starts rows at +66 and centers the painted grip at +13.
        let handle = (center(&row).0, row.y - 53.0);

        for at in [center(&row), (handle.0, handle.1 - 60.0)] {
            l.drag_from(at);
            l.scroll(0.0, 130.0);
            l.finish_phone_detail_pull_with_offset(true, 0.0, 30.0);
            assert_eq!(shown(&l, size), [id(Command::Modded), id(Command::Vanilla)]);
        }
        l.drag_from(handle);
        l.scroll(0.0, 80.0);
        l.finish_phone_detail_pull(false);
        assert_eq!(shown(&l, size), [id(Command::Modded), id(Command::Vanilla)]);
        l.drag_from(handle);
        l.scroll(0.0, 48.0);
        l.scroll(0.0, -1.0); // Passing the threshold does not commit mid-gesture.
        l.finish_phone_detail_pull_with_offset(true, 0.0, 0.9);
        assert_eq!(shown(&l, size), [id(Command::Modded), id(Command::Vanilla)]);

        l.drag_from(handle);
        l.scroll(0.0, 25.0);
        l.scroll(0.0, 22.0);
        assert!(shown(&l, size).is_empty(), "a held grip has no enabled row targets");
        assert_eq!(l.feed_scroll.get(), origin.3, "no motion leaked to the underlay");
        l.finish_phone_detail_pull_with_offset(true, 0.0, 1.0); // Release supplies the last dp.
        assert!(l.phone_profile_create.is_none() && !l.wants_text());
        assert_eq!((l.route, l.profile_detail, l.backend.selected_profile(), l.feed_scroll.get()), origin);
        assert_eq!(l.backend.profiles(), saved);
        assert!(!l.file_busy && l.pending_open.is_none());
        assert_eq!(account_route_vertices(&l, size), before);

        open_choices(&mut l);
        l.drag_from(handle);
        l.scroll(0.0, 14.0);
        assert!(l.escape());
        assert!(l.phone_profile_create.is_some(), "Back must not release a still-held touch");
        l.scroll(0.0, 90.0);
        l.finish_phone_detail_pull_with_offset(true, 0.0, 20.0);
        assert!(l.phone_profile_create.is_none());
        assert_eq!(l.feed_scroll.get(), origin.3);
        assert_eq!(account_route_vertices(&l, size), before);
    }
}

#[test]
fn android_raw_create_entries_do_not_write_and_restore_picker_or_album() {
    let size = [411, 914];
    let mut l = launcher();
    l.test_android_add_sheet = true;
    l.test_android_profile_create = true;
    l.test_offline_qa_profile_create = true;
    let before = l.backend.profiles();
    // The rendered picker + must not trigger legacy automatic "Profile 1".
    l.profile_popup_open = true;
    click_button(&mut l, size, id(Command::Open));
    assert!(l.profile_popup_open);
    assert!(matches!(l.phone_profile_create, Some(Flow::Choices(_))));
    click_button(&mut l, size, id(Command::Modded));
    l.typed("QA Picker Draft");
    assert!(l.escape());
    assert!(l.profile_popup_open);
    assert_eq!(l.backend.profiles(), before);
    assert!(l.escape());
    assert!(!l.profile_popup_open);

    l.backend.select_profile(VANILLA).unwrap();
    l.open_player_detail();
    l.handle_button(ButtonId::SelectProfileContent(ProfileContent::Mods));
    // Vanilla's own page offers no create; the profiles list does.
    assert!(!shown(&l, size).contains(&id(Command::Open)));
    assert!(l.escape());
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, id(Command::Open));
    assert!(matches!(l.phone_profile_create, Some(Flow::Choices(_))));
    click_button(&mut l, size, id(Command::Modded));
    l.typed("QA Album Draft");
    click_button(&mut l, size, id(Command::Confirm));
    assert_eq!(l.backend.profiles(), before, "Offline QA Confirm is also non-writing");
    assert!(l.escape());
    assert!(l.profiles_page() && l.phone_profile_create.is_none());
    assert_eq!(l.backend.selected_profile(), VANILLA);
    // A stale raw command from an unrelated route cannot auto-create.
    l.route = Route::Skins;
    l.handle_button(ButtonId::OpenNewProfile);
    assert!(l.phone_profile_create.is_none());
    assert_eq!(l.backend.profiles(), before);
}

#[test]
fn a_new_profile_offers_the_versions_the_app_carries_and_keeps_the_chosen_one() {
    let size = [411, 914];
    let mut l = launcher();
    click_button(&mut l, size, ButtonId::OpenMods);
    naming(&mut l, size);
    assert!(!shown(&l, size).iter().any(|hit| matches!(hit, ButtonId::PhoneProfileCreate(Command::Game(_)))));
    assert!(l.escape());

    for (tap, made) in [(None, "26.4.1"), (Some("26.3"), "26.3")] {
        let mut l = launcher_offering(vec!["26.4.1", "26.3"]);
        click_button(&mut l, size, ButtonId::OpenMods);
        naming(&mut l, size);
        for game in ["26.4.1", "26.3"] {
            assert!(shown(&l, size).contains(&id(Command::Game(game))));
        }
        if let Some(game) = tap { click_button(&mut l, size, id(Command::Game(game))); }
        assert!(l.wants_text(), "choosing a version keeps the keyboard");
        l.typed("Snapshot House");
        click_button(&mut l, size, id(Command::Confirm));
        let profiles = l.backend.profiles();
        assert_eq!(profiles.iter().find(|p| p.name == "Snapshot House").unwrap().game, made);
    }
}
