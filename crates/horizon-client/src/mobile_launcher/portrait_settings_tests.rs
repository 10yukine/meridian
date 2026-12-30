use super::{android_add_fixture, click_button, shown, with_ui};
use super::super::{ButtonId, MobileLauncher, Route, SafeInsets, SettingsTab, widgets::Canvas};

fn fixture(size: [u32; 2]) -> MobileLauncher {
    let mut launcher = android_add_fixture(size);
    launcher.test_android_account_drawer = true;
    launcher.motion.on.set(false);
    launcher
}

fn open_settings(launcher: &mut MobileLauncher, size: [u32; 2]) {
    click_button(launcher, size, ButtonId::OpenPhoneAccountDrawer);
    if !shown(launcher, size).contains(&ButtonId::OpenSettings) {
        // The compact drawer fits its identity card and visible utilities;
        // the Settings row comes into view by scrolling that list, not Home.
        let g = launcher.phone_accounts_bounds.get().unwrap().0;
        launcher.drag_from((g.content_x + 32.0, g.content_y + 154.0));
        launcher.scroll(0.0, -512.0);
    }
    click_button(launcher, size, ButtonId::OpenSettings);
    assert_eq!(launcher.route, Route::Settings);
}

#[test]
fn android_portrait_settings_categories_keep_existing_subpages_and_origin() {
    let size = [411, 914];
    let mut launcher = fixture(size);
    // Search has no account drawer, so Settings is entered from a page that does.
    click_button(&mut launcher, size, ButtonId::OpenSkins);
    open_settings(&mut launcher, size);
    let back = ButtonId::SettingsBack;
    assert!(launcher.phone_settings.landing());
    for (tab, existing) in [
        (SettingsTab::Launcher, ButtonId::ToggleLanguagePicker),
        (SettingsTab::Game, ButtonId::ToggleGameOption(0)),
        (SettingsTab::Files, ButtonId::ImportFile(crate::launcher_backend::ImportKind::World)),
    ] {
        assert!(shown(&launcher, size).contains(&ButtonId::OpenPhoneSettingsTab(tab)));
        click_button(&mut launcher, size, ButtonId::OpenPhoneSettingsTab(tab));
        assert!(launcher.phone_settings.section && launcher.settings_tab == tab);
        assert!(shown(&launcher, size).contains(&existing));
        assert_eq!(launcher.backend.selected_profile(), "orchard");
        click_button(&mut launcher, size, back);
        assert!(launcher.phone_settings.landing() && launcher.route == Route::Settings);
    }
    let on = launcher.motion.on.get();
    click_button(&mut launcher, size, ButtonId::ToggleAnimations);
    assert_ne!(launcher.motion.on.get(), on, "real existing reversible launcher setting");
    launcher.motion.on.set(false);
    let ids = shown(&launcher, size);
    assert!(!ids.iter().any(|id| matches!(id, ButtonId::OpenPhoneAccountDrawer
        | ButtonId::OpenAccountSwitcher | ButtonId::SwitchAccount(_) | ButtonId::RemoveAccount(_))));
    assert!(ids.contains(&ButtonId::PhoneSettingsLogout));
    assert!(!launcher.phone_accounts_block_input());
    click_button(&mut launcher, size, back);
    assert_eq!(launcher.route, Route::Skins);
}

#[test]
fn android_portrait_settings_cards_toggle_in_place_without_changing_other_game_options() {
    let size = [411, 914];
    let mut l = fixture(size);
    open_settings(&mut l, size);
    let profile = l.backend.selected_profile();
    let before = l.backend.game_options(&profile);
    let mut expected = before;
    expected.dynamic_lights = !before.dynamic_lights;
    assert_eq!(click_button(&mut l, size, ButtonId::ToggleGameOption(0)), None);
    assert_eq!(l.backend.game_options(&profile), expected);
    assert_eq!(l.backend.selected_profile(), profile);
    assert!(l.game_options_error.is_none());
    assert!(l.phone_settings.landing());
    click_button(&mut l, size, ButtonId::ToggleGameOption(0));
    assert_eq!(l.backend.game_options(&profile), before);

    let pixel = crate::ui_theme::pixel_font();
    click_button(&mut l, size, ButtonId::ToggleLauncherFont);
    let toggled = crate::ui_theme::pixel_font();
    click_button(&mut l, size, ButtonId::ToggleLauncherFont);
    assert_eq!(toggled, !pixel);
    assert_eq!(crate::ui_theme::pixel_font(), pixel);
    assert!(l.phone_settings.landing());
}

#[test]
fn android_portrait_settings_search_is_local_and_stays_visible_with_keyboard() {
    let full = [411, 914];
    let short = [411, 250];
    let mut launcher = fixture(full);
    open_settings(&mut launcher, full);
    let filter = ButtonId::TogglePhoneSettingsFilter;
    let focus = ButtonId::FocusSettingsFilter;
    click_button(&mut launcher, full, filter);
    assert!(launcher.wants_text() && launcher.phone_settings.filter_open);
    launcher.typed("touch");
    let ids = shown(&launcher, full);
    assert!(ids.contains(&ButtonId::OpenPhoneSettingsTab(SettingsTab::Files)));
    assert!(!ids.contains(&ButtonId::OpenPhoneSettingsTab(SettingsTab::Game)));
    assert!(!ids.iter().any(|id| matches!(
        id,
        ButtonId::ToggleAnimations | ButtonId::ToggleLauncherFont | ButtonId::ToggleGameOption(0)
    )), "cards do not compete with filter results");

    let landscape = [844, 390];
    launcher.set_safe_insets(SafeInsets::minimum(landscape[0] as f32, landscape[1] as f32));
    let ids = shown(&launcher, landscape);
    assert!(ids.contains(&ButtonId::SelectSettingsTab(SettingsTab::Launcher)));
    assert!(ids.contains(&ButtonId::ToggleLanguagePicker), "a hidden local filter must not hide legacy rows");
    assert!(!launcher.wants_text(), "wide landscape has no active portrait filter field");

    launcher.set_safe_insets(SafeInsets::minimum(short[0] as f32, short[1] as f32));
    with_ui(short, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        let get = |id| *hits.iter().find(|hit| hit.id == id).unwrap();
        let (back, input) = (get(ButtonId::SettingsBack), get(focus));
        // The field takes the title's place beside Back; Back is what closes it.
        assert!(!hits.iter().any(|hit| hit.id == filter));
        assert!(launcher.phone_settings.landing(), "keyboard resize is not orientation change");
        assert_eq!((back.h, input.h), (44.0, 44.0));
        assert_eq!(input.y, back.y);
        assert!(input.x >= back.x + back.w && input.x + input.w <= short[0] as f32);
        assert!(input.w >= 150.0 && input.y + input.h < short[1] as f32);
    });
    launcher.typed("invalid");
    assert!(!shown(&launcher, short).iter().any(|id| matches!(id, ButtonId::OpenPhoneSettingsTab(_))));
    assert!(launcher.escape());
    assert!(!launcher.phone_settings.filter_open && launcher.settings_filter.is_empty());
    assert_eq!(launcher.route, Route::Settings);
    launcher.set_safe_insets(SafeInsets::minimum(full[0] as f32, full[1] as f32));
    assert!(shown(&launcher, full).contains(&ButtonId::OpenPhoneSettingsTab(SettingsTab::Files)));
}

#[test]
fn android_portrait_settings_header_stays_pinned_and_rows_keep_full_tap_targets() {
    let size = [320, 465];
    let mut launcher = fixture(size);
    open_settings(&mut launcher, size);
    let back_bounds = |launcher: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        let back = hits.iter().find(|h| h.id == ButtonId::SettingsBack).unwrap();
        assert_eq!((back.w, back.h), (44.0, 44.0));
        for hit in hits.iter().filter(|h| matches!(h.id, ButtonId::OpenPhoneSettingsTab(_)
            | ButtonId::ToggleAnimations))
        {
            assert!(hit.w >= 44.0 && hit.h >= 44.0 && hit.y >= back.y + back.h);
        }
        (back.x, back.y)
    });
    let start = back_bounds(&launcher);
    assert!(launcher.settings_scroll_max.get() > 0.0);
    launcher.drag_from((40.0, 200.0));
    launcher.scroll(0.0, -1024.0);
    assert_eq!(launcher.settings_scroll, launcher.settings_scroll_max.get());
    assert_eq!(back_bounds(&launcher), start, "the bar never moves with the list");
    let last = ButtonId::OpenPhoneSettingsTab(SettingsTab::Files);
    click_button(&mut launcher, size, last);
    assert!(launcher.phone_settings.section);
    click_button(&mut launcher, size, ButtonId::SettingsBack);
    assert!(launcher.phone_settings.landing() && launcher.settings_scroll > 0.0);

    let landscape = [844, 390];
    launcher.set_safe_insets(SafeInsets::minimum(844.0, 390.0));
    let ids = shown(&launcher, landscape);
    assert!(!ids.contains(&ButtonId::TogglePhoneSettingsFilter));
    assert!(ids.contains(&ButtonId::SelectSettingsTab(SettingsTab::Game)));
    assert!(ids.contains(&ButtonId::SelectSettingsTab(SettingsTab::Files)));
}

#[test]
fn android_settings_share_the_status_safe_top_across_landing_and_sections() {
    let size = [411, 914];
    let mut l = fixture(size);
    l.set_safe_insets(SafeInsets { top: 44.0, ..SafeInsets::minimum(411.0, 914.0) });
    l.android_static_top = Some(30.0);
    open_settings(&mut l, size);
    let back = |l: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let h = hits.iter().find(|h| h.id == ButtonId::SettingsBack).unwrap();
        (h.x, h.y, h.w, h.h)
    });
    let landing = back(&l);
    // 411 dp is 1/28 of the way into the compact ramp, which makes the bar that much taller.
    assert!((landing.1 - (35.0 + 1.0 / 28.0)).abs() < 0.001, "{}", landing.1);
    assert_eq!((landing.2, landing.3), (44.0, 44.0));
    for tab in [SettingsTab::Launcher, SettingsTab::Game, SettingsTab::Files] {
        click_button(&mut l, size, ButtonId::OpenPhoneSettingsTab(tab));
        assert_eq!(back(&l), landing);
        click_button(&mut l, size, ButtonId::SettingsBack);
    }
}

#[test]
fn android_portrait_settings_logout_sits_at_the_real_scroll_end() {
    let size = [320, 465];
    let mut l = fixture(size);
    open_settings(&mut l, size);
    let log_out = ButtonId::PhoneSettingsLogout;
    assert!(!shown(&l, size).contains(&log_out), "don't float Log out above compact content");
    l.drag_from((50.0, 200.0));
    l.scroll(0.0, -999.0);
    assert!(l.settings_scroll_max.get() > 0.0);
    assert_eq!(l.settings_scroll, l.settings_scroll_max.get());
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let get = |id| *hits.iter().find(|h| h.id == id).unwrap();
        let log = get(log_out);
        let nav = get(ButtonId::GoHome);
        let health = get(ButtonId::OpenHealthModal);
        assert!(log.w >= 44.0 && log.h >= 44.0);
        assert!((log.x + log.w * 0.5 - ui.w * 0.5).abs() < 0.01);
        assert!(health.y + health.h <= log.y && log.y + log.h < nav.y);
    });
    click_button(&mut l, size, ButtonId::OpenHealthModal);
    assert!(l.health_modal_open);
    assert!(l.escape() && l.phone_settings.landing());
    let previous = l.settings_scroll;
    click_button(&mut l, size, log_out);
    // One tap, no confirmation sheet; tests stand in for offline QA, which signs nothing out.
    assert!(l.library.menu.is_none() && l.phone_settings.landing());
    assert_eq!(l.status_note.as_deref(), Some("Offline QA: no account was signed out."));
    assert_eq!(l.backend.active_account(), Some(0));
    assert_eq!(l.settings_scroll, previous);
}

#[test]
fn android_settings_logout_is_one_tap_with_no_qa_account_mutation() {
    use super::super::desktop_menu::Command::ConfirmSignOut;
    let size = [411, 914];
    let mut l = fixture(size);
    open_settings(&mut l, size);
    let accounts = l.backend.accounts();
    let logout = ButtonId::PhoneSettingsLogout;
    click_button(&mut l, size, logout);
    assert!(l.library.menu.is_none() && l.phone_settings.landing());
    assert!(!shown(&l, size).contains(&ButtonId::Desktop(ConfirmSignOut)));
    assert_eq!(l.backend.accounts(), accounts);
    assert_eq!(l.backend.active_account(), Some(0));
    assert_eq!(l.status_note.as_deref(), Some("Offline QA: no account was signed out."));
    l.status_note = None;

    click_button(&mut l, size, ButtonId::TogglePhoneSettingsFilter);
    assert!(!shown(&l, size).contains(&logout));
    l.handle_button(logout);
    assert!(l.library.menu.is_none() && l.status_note.is_none());
    assert_eq!(l.backend.accounts(), accounts);
}

#[test]
fn android_settings_logout_removes_only_the_active_account_in_stub() {
    let size = [411, 914];
    let mut l = super::android_account_fixture();
    l.test_android_add_sheet = true;
    open_settings(&mut l, size);
    let mut expected = l.backend.accounts();
    l.backend.switch_account(1).unwrap(); // Test fixture only.
    expected.remove(1);
    l.phone_settings_logout(false);
    assert!(l.library.menu.is_none());
    assert_eq!(l.backend.accounts(), expected);
    assert_eq!(l.backend.active_account(), Some(0));

    let mut only = fixture(size);
    open_settings(&mut only, size);
    only.phone_settings_logout(false);
    assert!(only.library.menu.is_none() && only.backend.accounts().is_empty());
    assert_eq!(only.route, Route::Home, "last account returns to the sign-in route");
}

#[test]
fn android_signed_in_settings_sections_have_no_tabs_and_keep_same_dock() {
    let size = [411, 914];
    let mut l = fixture(size);
    open_settings(&mut l, size);
    let shell = |l: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        [ButtonId::SettingsBack, ButtonId::GoHome, ButtonId::OpenLog].map(|id| {
            let h = hits.iter().find(|h| h.id == id).unwrap();
            (h.x, h.y, h.w, h.h)
        })
    });
    let landing = shell(&l);
    for (tab, action) in [
        (SettingsTab::Launcher, ButtonId::ToggleLanguagePicker),
        (SettingsTab::Game, ButtonId::ToggleGameOption(0)),
        (SettingsTab::Files, ButtonId::ImportFile(crate::launcher_backend::ImportKind::World)),
    ] {
        click_button(&mut l, size, ButtonId::OpenPhoneSettingsTab(tab));
        let ids = shown(&l, size);
        assert!(ids.contains(&action));
        assert!(!ids.iter().any(|id| matches!(id,
            ButtonId::SelectSettingsTab(_) | ButtonId::OpenPhoneSettingsTab(_)
            | ButtonId::TogglePhoneSettingsFilter)));
        assert_eq!(shell(&l), landing);
        assert!(l.escape());
        assert!(l.phone_settings.landing());
    }
}

#[test]
fn android_signed_in_settings_section_back_restores_search_query_without_ime() {
    let size = [411, 914];
    let mut l = fixture(size);
    open_settings(&mut l, size);
    click_button(&mut l, size, ButtonId::TogglePhoneSettingsFilter);
    l.typed("touch");
    let result = ButtonId::OpenPhoneSettingsTab(SettingsTab::Files);
    click_button(&mut l, size, result);
    assert!(l.phone_settings.section && !l.wants_text());
    assert_eq!(l.settings_filter, "touch");
    click_button(&mut l, size, ButtonId::SettingsBack);
    assert!(l.phone_settings.filter_open && !l.wants_text());
    assert_eq!(l.settings_filter, "touch");
    assert!(shown(&l, size).contains(&result));
    assert!(!shown(&l, size).contains(&ButtonId::OpenPhoneSettingsTab(SettingsTab::Game)));
    assert!(l.escape());
    assert!(!l.phone_settings.filter_open && l.phone_settings.landing());
}

#[test]
fn android_signed_in_files_handoffs_keep_existing_busy_and_world_selection() {
    use super::super::Action;
    use crate::launcher_backend::{Account, ImportKind, Setup};
    let size = [411, 914];
    let mut l = MobileLauncher::new(Box::new(super::StubBackend {
        accounts: vec![Account::Offline { name: "Fixture".into() }],
        active: Some(0),
        setup: Setup::Ready,
        worlds: vec!["First".into(), "Second".into()],
        ..super::StubBackend::default()
    }));
    l.test_android_add_sheet = true;
    l.test_android_account_drawer = true;
    l.motion.on.set(false);
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    open_settings(&mut l, size);
    click_button(&mut l, size, ButtonId::OpenPhoneSettingsTab(SettingsTab::Files));
    assert!(matches!(
        click_button(&mut l, size, ButtonId::ImportFile(ImportKind::World)),
        Some(Action::ImportFile(ImportKind::World))
    ));
    assert!(!shown(&l, size).iter().any(|id| matches!(
        id, ButtonId::ImportFile(_) | ButtonId::CycleExportWorld | ButtonId::ExportWorld)));
    l.file_transfer_finished(Some(Ok("Fixture complete.".into())));
    click_button(&mut l, size, ButtonId::CycleExportWorld);
    assert!(matches!(
        click_button(&mut l, size, ButtonId::ExportWorld),
        Some(Action::ExportWorld(world)) if world == "Second"
    ));
    l.file_transfer_finished(None);
    assert!(l.backend.account().is_some());
}

#[test]
fn android_signed_in_launcher_arguments_get_only_editor_while_ime_is_short() {
    let full = [411, 914];
    let short = [411, 250];
    let mut l = fixture(full);
    open_settings(&mut l, full);
    click_button(&mut l, full, ButtonId::OpenPhoneSettingsTab(SettingsTab::Launcher));
    assert!(super::reveal_setting(&mut l, full, ButtonId::FocusGameArgs));
    click_button(&mut l, full, ButtonId::FocusGameArgs);
    l.typed("--render-distance 8");
    l.set_safe_insets(SafeInsets::minimum(short[0] as f32, short[1] as f32));
    let hits = shown(&l, short);
    assert!(l.phone_settings.section && l.phone_settings.portrait.get());
    assert!(hits.contains(&ButtonId::FocusGameArgs) && hits.contains(&ButtonId::SettingsBack));
    assert!(!hits.contains(&ButtonId::GoHome));
    assert!(!hits.contains(&ButtonId::SelectSettingsTab(SettingsTab::Game)));
    assert!(l.escape());
    assert!(l.phone_settings.section && l.route == Route::Settings);
    assert_eq!(l.backend.game_args(), "--render-distance 8");
    l.set_safe_insets(SafeInsets::minimum(full[0] as f32, full[1] as f32));
    assert!(shown(&l, full).contains(&ButtonId::GoHome));
    assert!(l.escape());
    assert!(l.phone_settings.landing());
}

fn account_details_fixture(size: [u32; 2]) -> MobileLauncher {
    use crate::launcher_backend::{Account, Setup};
    let mut l = MobileLauncher::new(Box::new(super::StubBackend {
        accounts: vec![
            Account::Offline { name: "Steve".into() },
            Account::Microsoft { name: "not-a-player@example.invalid".into() },
        ],
        active: Some(0),
        setup: Setup::Ready,
        ..super::StubBackend::default()
    }));
    l.test_android_account_drawer = true;
    l.test_android_add_sheet = true;
    l.motion.on.set(false);
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    l
}

#[test]
fn android_settings_account_details_are_read_only_and_keep_same_dock() {
    use super::super::Action;
    use crate::launcher_backend::LoginMethod;
    let size = [411, 914];
    let mut l = account_details_fixture(size);
    open_settings(&mut l, size);
    assert_eq!(l.handle_button(ButtonId::CopyPhoneAccountUuid), None);
    let shell = |l: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        [ButtonId::SettingsBack, ButtonId::GoHome, ButtonId::OpenLog].map(|id| {
            let h = hits.iter().find(|h| h.id == id).unwrap();
            (h.x, h.y, h.w, h.h)
        })
    });
    let landing = shell(&l);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDetails);
    assert_eq!(l.route, Route::Settings);
    assert!(l.phone_settings.section && l.phone_settings.account_page.is_some());
    let snapshot = l.active_phone_account_details().unwrap();
    assert_eq!(snapshot.login_method, LoginMethod::Offline);
    assert_eq!(snapshot.player_name.as_deref(), Some("Steve"));
    assert_eq!(snapshot.uuid.as_deref(), Some("5627dd98-e6be-3c21-b8a8-e92344183641"));
    assert_eq!(shell(&l), landing);
    let ids = shown(&l, size);
    assert!(!ids.iter().any(|id| matches!(id,
        ButtonId::PhoneSettingsLogout | ButtonId::TogglePhoneSettingsFilter
            | ButtonId::OpenPhoneAccountDrawer | ButtonId::OpenAccountSwitcher
            | ButtonId::AddAccount | ButtonId::SwitchAccount(_) | ButtonId::RemoveAccount(_))));
    assert!(matches!(click_button(&mut l, size, ButtonId::CopyPhoneAccountUuid),
        Some(Action::CopyText(uuid)) if snapshot.uuid.as_deref() == Some(uuid.as_str())));
    assert!(l.phone_settings.account_page.is_some(), "copy stays on Account");
    assert!(l.escape());
    assert!(l.phone_settings.landing() && l.phone_settings.account_page.is_none());
}

#[test]
fn android_settings_account_details_never_copy_stale_or_absent_uuid() {
    use crate::launcher_backend::LoginMethod;
    let size = [411, 914];
    let mut l = account_details_fixture(size);
    open_settings(&mut l, size);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDetails);
    assert!(shown(&l, size).contains(&ButtonId::CopyPhoneAccountUuid));
    assert!(l.backend.switch_account(1).is_ok()); // local stub; model an out-of-band identity change
    assert!(l.active_phone_account_details().is_none());
    assert!(!shown(&l, size).contains(&ButtonId::CopyPhoneAccountUuid));
    assert_eq!(l.handle_button(ButtonId::CopyPhoneAccountUuid), None);
    click_button(&mut l, size, ButtonId::SettingsBack);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDetails);
    let snapshot = l.active_phone_account_details().unwrap();
    assert_eq!(snapshot.login_method, LoginMethod::Microsoft);
    assert_eq!((snapshot.player_name, snapshot.uuid), (None, None));
    assert!(!shown(&l, size).contains(&ButtonId::CopyPhoneAccountUuid));
}

#[test]
fn android_settings_account_details_returns_to_search_without_opening_ime() {
    let size = [411, 914];
    let mut l = account_details_fixture(size);
    open_settings(&mut l, size);
    click_button(&mut l, size, ButtonId::TogglePhoneSettingsFilter);
    l.typed("account details");
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDetails);
    assert!(!l.wants_text() && !l.phone_settings.filter_open);
    assert!(!shown(&l, size).contains(&ButtonId::TogglePhoneSettingsFilter));
    click_button(&mut l, size, ButtonId::SettingsBack);
    assert!(l.phone_settings.filter_open && l.phone_settings.account_page.is_none());
    assert_eq!(l.settings_filter, "account details");
    assert!(!l.wants_text());
    assert!(shown(&l, size).contains(&ButtonId::OpenPhoneAccountDetails));
    let landscape = [844, 390];
    l.set_safe_insets(SafeInsets::minimum(landscape[0] as f32, landscape[1] as f32));
    assert!(!shown(&l, landscape).contains(&ButtonId::OpenPhoneAccountDetails));
    assert_eq!(l.handle_button(ButtonId::CopyPhoneAccountUuid), None);
}
