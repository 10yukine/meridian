//! Real launcher layout, click, keyboard and scroll paths, with local fixture profiles.
use super::*;
use super::super::desktop_menu::LibraryOrder;

fn library(size: [u32; 2]) -> MobileLauncher {
    let mut stub = StubBackend {
        accounts: vec![Account::Offline { name: "QA_Player".into() }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    for i in 1..26 {
        stub.profiles.push(Profile {
            game: crate::launcher_backend::engines::MAIN.into(),
            id: format!("id-{i}"),
            name: match i {
                2 => "Cherry Valley".into(),
                17 => "Cherry Grove".into(),
                21 => "Árbol Verde".into(),
                _ => format!("Pack {i:02}"),
            },
            description: String::new(),
            mods: i,
            size: 1_000_000,
            worlds: 1,
            state: ProfileState::Installed,
        });
    }
    let mut launcher = MobileLauncher::new(Box::new(stub));
    launcher.motion.on.set(false);
    launcher.test_android_profile_search = true;
    launcher.set_safe_insets(SafeInsets { top: 24.0, bottom: 28.0, ..SafeInsets::default() });
    click_button(&mut launcher, size, ButtonId::OpenMods);
    launcher
}

fn search_ids(l: &MobileLauncher, size: [u32; 2]) -> Vec<ButtonId> {
    with_ui(size, (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui)).into_iter().filter_map(|h| {
            matches!(h.id, ButtonId::ToggleProfileSearch | ButtonId::FocusProfileSearch
                | ButtonId::ClearProfileSearch | ButtonId::SelectProfile(_)).then_some(h.id)
        }).collect()
    })
}

#[test]
fn android_profiles_search_replaces_the_header_and_centres_a_compact_field() {
    for size in [[414, 920], [411, 914], [384, 856], [320, 650]] {
        let mut l = library(size);
        click_button(&mut l, size, ButtonId::ToggleProfileSearch);
        assert!(l.wants_text());
        assert_eq!(search_ids(&l, size), [ButtonId::ToggleProfileSearch, ButtonId::FocusProfileSearch]);
        assert_hits_fit_without_overlap(&l, size, "Profiles search empty");
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Draw(ui));
            let find = |id| hits.iter().find(|h| h.id == id).unwrap();
            let (back, input) = (find(ButtonId::ToggleProfileSearch), find(ButtonId::FocusProfileSearch));
            assert_eq!((back.x + 22.0, back.y + 22.0, back.w, back.h), (35.0, 52.0, 44.0, 44.0));
            assert_eq!((input.x, input.y, input.x + input.w, input.h), (68.0, 30.0, ui.w - 16.0, 44.0));
            // The actual painted rectangle is 32 dp tall, not its 44 dp touch region.
            let field = crate::ui_theme::color::hex(0x2a2a2a, 255);
            let mut ys = ui.batch.vertices.iter().filter(|v| v.color == field)
                .map(|v| v.pos[1] * ui.batch.scale / ui.density).collect::<Vec<_>>();
            ys.sort_by(f32::total_cmp);
            assert_eq!((ys.first(), ys.last()), (Some(&36.0), Some(&68.0)));
        });
        l.typed("  ");
        assert!(!shown(&l, size).iter().any(|id| matches!(id, ButtonId::SelectProfile(_))));
        l.typed("not there");
        assert_eq!(search_ids(&l, size), [ButtonId::ToggleProfileSearch, ButtonId::FocusProfileSearch, ButtonId::ClearProfileSearch]);
        assert_eq!(l.feed_limit.get(), 0.0);
        assert_eq!(l.backend.selected_profile(), VANILLA);
        assert!(l.escape());
        assert!(l.profiles_page() && !l.wants_text());
        assert!(shown(&l, size).contains(&ButtonId::LibrarySort));
    }
}

#[test]
fn android_profiles_search_maps_sorted_matches_and_restores_the_query_after_detail() {
    let size = [411, 914];
    let mut l = library(size);
    click_button(&mut l, size, ButtonId::FilterProfiles(3));
    l.library.order = LibraryOrder::Name;
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    l.typed("  cHeRRy ");
    let results = shown(&l, size).into_iter().filter(|id| matches!(id, ButtonId::SelectProfile(_))).collect::<Vec<_>>();
    assert_eq!(results, [ButtonId::SelectProfile(17), ButtonId::SelectProfile(2)]);
    assert_eq!(l.backend.selected_profile(), VANILLA);
    assert!(click_button(&mut l, size, ButtonId::SelectProfile(17)).is_none());
    assert!(l.profile_detail && l.route == Route::Home && !l.wants_text());
    assert_eq!(l.backend.selected_profile(), "id-17");
    assert!(!shown(&l, size).contains(&ButtonId::FocusProfileSearch));
    click_button(&mut l, size, ButtonId::BackFromPlayer);
    assert!(l.profiles_page() && !l.wants_text());
    assert_eq!(l.phone_profile_search.as_ref().unwrap().query, "  cHeRRy ");
    assert!(shown(&l, size).contains(&ButtonId::SelectProfile(2)));
    click_button(&mut l, size, ButtonId::ClearProfileSearch);
    assert!(l.wants_text());
    assert_eq!(search_ids(&l, size).len(), 2);
    l.typed("ÁRBOL");
    assert!(shown(&l, size).contains(&ButtonId::SelectProfile(21)));
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    assert!(l.phone_profile_search.is_none());
    assert_eq!((l.library.filter, l.library.order), (3, LibraryOrder::Name));
    assert_eq!(l.backend.selected_profile(), "id-17");
    assert!(shown(&l, size).contains(&ButtonId::SelectProfile(0)));
    assert!(!shown(&l, size).contains(&ButtonId::SelectProfile(17)));
}

#[test]
fn android_profiles_search_retains_scroll_and_never_puts_the_field_behind_the_keyboard() {
    let size = [411, 914];
    let mut l = library(size);
    click_button(&mut l, size, ButtonId::FilterProfiles(2));
    shown(&l, size);
    l.scroll(0.0, -173.5);
    let before = shown(&l, size);
    assert_eq!(l.feed_scroll.get(), 173.5);
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    l.typed("Pack");
    for visible in [[411, 593], [411, 344], [411, 175]] {
        assert_hits_fit_without_overlap(&l, visible, "Profiles search with IME");
        with_ui(visible, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Draw(ui));
            assert!(hits.iter().all(|h| h.y >= 24.0 && h.y + h.h <= ui.h - 28.0));
            assert!(hits.iter().any(|h| h.id == ButtonId::FocusProfileSearch));
            assert!(hits.iter().any(|h| matches!(h.id, ButtonId::SelectProfile(_))));
        });
    }
    l.typed("\n");
    assert!(!l.wants_text() && l.profiles_page());
    shown(&l, size);
    l.scroll(0.0, -99.0);
    assert_eq!(l.feed_scroll.get(), 99.0);
    click_button(&mut l, size, ButtonId::SelectProfile(5));
    assert!(l.escape());
    assert_eq!(l.feed_scroll.get(), 99.0);
    click_button(&mut l, size, ButtonId::FocusProfileSearch);
    l.backspace();
    assert_eq!(l.feed_scroll.get(), 0.0);
    l.typed(&"ū".repeat(90));
    assert_eq!(l.phone_profile_search.as_ref().unwrap().query.chars().count(), 64);
    with_ui([320, 300], (0.0, 0.0), |ui| { l.layout(&mut Canvas::Draw(ui)); });
    assert!(l.escape());
    assert_eq!(l.feed_scroll.get(), 173.5);
    assert_eq!(before, shown(&l, size));
    assert_eq!(l.library.filter, 2);
    assert!(l.phone_profile_search.is_none() && !l.wants_text());
}

#[test]
fn android_profiles_search_does_not_replace_other_targets_or_global_search() {
    for (size, android) in [([914, 411], true), ([411, 914], false)] {
        let mut l = library(size);
        l.test_android_profile_search = android;
        click_button(&mut l, size, ButtonId::ToggleProfileSearch);
        assert!(l.library.search_open && l.phone_profile_search.is_none());
        assert!(shown(&l, size).contains(&ButtonId::FilterProfiles(2)));
        assert!(l.escape());
    }
    let size = [411, 914];
    let mut l = library(size);
    l.phone_search_query = "Keep global".into();
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    l.typed("Cherry");
    click_button(&mut l, size, ButtonId::ClearProfileSearch);
    assert_eq!(l.phone_search_query, "Keep global");
    assert!(l.library.query.is_empty() && !l.library.search_open);
    l.set_game_running(Some(std::time::Instant::now()));
    assert!(l.phone_profile_search.is_none() && !l.wants_text());
}

#[test]
fn android_profiles_search_reuses_the_library_chrome_and_hides_it_only_when_reduced() {
    for (size, visible, density) in [
        ([320, 680], [320, 360], 1.0),
        ([414, 920], [414, 669], 1.0),
        ([1080, 2400], [1080, 1530], 2.625),
    ] {
        crate::ui_theme::set_min_density(density);
        let mut l = library(size);
        let chrome = |l: &MobileLauncher, size| with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui)).into_iter().filter_map(|h| {
                matches!(h.id, ButtonId::GoHome | ButtonId::SearchLibrary | ButtonId::OpenMods
                    | ButtonId::OpenSkins | ButtonId::OpenActiveProfile | ButtonId::OpenLog
                    | ButtonId::PlaySelected).then_some((h.id, [h.x, h.y, h.w, h.h]))
            }).collect::<Vec<_>>()
        });
        let normal = chrome(&l, size);
        assert!(normal.len() >= 8);
        click_button(&mut l, size, ButtonId::ToggleProfileSearch);
        let id = l.android_profile_search_ime_ticket().unwrap();
        assert!(l.wants_text());
        assert_eq!(chrome(&l, size), normal, "focus and the OS keyboard are not the same");
        assert!(chrome(&l, visible).is_empty());
        l.typed("pack");
        for dims in [size, visible] {
            assert_hits_fit_without_overlap(&l, dims, "profiles body vs existing dock");
            assert!(search_ids(&l, dims).len() >= 5);
            assert!(!shown(&l, dims).iter().any(|h| matches!(h, ButtonId::FilterProfiles(_) | ButtonId::LibrarySort)));
        }
        assert!(l.release_android_profile_search_ime());
        assert_eq!(l.android_profile_search_ime_ticket(), Some(id));
        assert_eq!(chrome(&l, size), normal);
        assert!(l.escape() && l.profiles_page());
        click_button(&mut l, size, ButtonId::ToggleProfileSearch);
        assert_ne!(l.android_profile_search_ime_ticket(), Some(id));
        assert!(l.escape());
    }
    crate::ui_theme::set_min_density(1.0);
}

#[test]
fn android_profiles_search_miniplayer_and_dock_keep_their_actual_destinations() {
    let size = [411, 914];
    let mut l = library(size);
    l.test_android_profiles_views = true;
    click_button(&mut l, size, ButtonId::FilterProfiles(2));
    click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
    shown(&l, size);
    l.scroll(0.0, -100.0);
    assert_eq!(l.feed_scroll.get(), 100.0);
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    l.typed("Cherry");
    assert!(click_button(&mut l, size, ButtonId::OpenActiveProfile).is_none());
    assert_eq!(l.backend.selected_profile(), VANILLA);
    assert!(l.profile_detail && l.player_origin.is_some());
    click_button(&mut l, size, ButtonId::BackFromPlayer);
    assert_eq!(l.phone_profile_search.as_ref().unwrap().query, "Cherry");
    assert!(l.profiles_page() && !l.wants_text());
    click_button(&mut l, size, ButtonId::OpenLog);
    assert!(l.phone_profile_search.is_some() && l.log_open);
    assert!(!shown(&l, size).contains(&ButtonId::FocusProfileSearch));
    assert!(l.escape());
    assert!(!l.log_open && l.phone_profile_search.is_some());
    click_button(&mut l, size, ButtonId::OpenMods);
    assert!(l.phone_profile_search.is_none() && l.phone_profiles_mode.grid);
    assert_eq!(l.feed_scroll.get(), 100.0);
    assert_eq!(l.library.filter, 2);

    for dest in [ButtonId::GoHome, ButtonId::SearchLibrary, ButtonId::OpenSkins] {
        if !l.profiles_page() { click_button(&mut l, size, ButtonId::OpenMods); }
        click_button(&mut l, size, ButtonId::ToggleProfileSearch);
        l.typed("Grove");
        let action = click_button(&mut l, size, dest);
        assert!(action.is_none() && l.phone_profile_search.is_none());
        match dest {
            ButtonId::GoHome => assert_eq!(l.route, Route::Home),
            ButtonId::SearchLibrary => assert!(l.phone_browsing() && l.phone_search_query.is_empty()),
            ButtonId::OpenSkins => assert_eq!(l.route, Route::Skins),
            _ => unreachable!(),
        }
    }
}
