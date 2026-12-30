use super::*;
use crate::mobile_launcher::phone_settings_sheet::Kind;

fn fixture(size: [u32; 2]) -> MobileLauncher {
    let mut l = android_add_fixture(size);
    l.test_android_account_drawer = true;
    l.motion.on.set(false);
    l
}

#[test]
fn android_runtime_health_is_sharp_bottom_anchored_from_settings_and_drawer() {
    for (size, in_settings) in [([411, 914], true), ([320, 465], true), ([411, 914], false)] {
        let mut l = fixture(size);
        if in_settings {
            l.handle_button(ButtonId::OpenSettings);
        } else {
            click_button(&mut l, size, ButtonId::OpenSkins);
        }
        let route = l.route;
        account_route_vertices(&l, size);
        let origin = account_route_vertices(&l, size);
        let scroll = l.settings_scroll;
        if in_settings {
            l.handle_button(ButtonId::OpenHealthModal);
        } else {
            click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
            click_button(&mut l, size, ButtonId::OpenHealthModal);
        }
        assert_eq!(l.route, route);
        assert_eq!(
            shown(&l, size),
            [ButtonId::CloseHealthModal, ButtonId::ExportDiagnostics]
        );
        assert_hits_fit_without_overlap(&l, size, "Runtime Health bottom sheet");
        let frame = l.phone_settings_sheet.frame().unwrap();
        assert_eq!(frame.kind, Kind::Health);
        let g = frame.layout;
        assert!(g.top() >= l.safe.top);
        assert_eq!(g.footer.bottom(), g.window.1 - l.safe.bottom);
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            assert!(hits.iter().all(|h| h.y >= g.top()
                && h.y + h.h <= g.footer.bottom()
                && h.h >= 48.0
                && h.w >= 48.0));
            l.layout(&mut Canvas::Draw(ui));
            assert_eq!(ui.batch.blur_at, 0, "the originating screen stays sharp");
        });
        assert!(account_route_vertices(&l, size).len() > origin.len());
        let back = (g.window.0 * 0.5, g.top() - 5.0);
        assert_eq!(with_ui(size, back, |ui| l.click(ui)), None);
        assert!(!l.health_modal_open && l.phone_settings_sheet.frame().is_none());
        assert_eq!(l.route, route);
        assert_eq!(l.settings_scroll, scroll);
        let restored = account_route_vertices(&l, size);
        assert_eq!(restored.len(), origin.len());
        for (a, b) in origin.iter().zip(restored) {
            // New text can populate the shared atlas, so compare the actual positions/paint.
            assert_eq!((a.0, a.2, a.3), (b.0, b.2, b.3));
        }
    }
}

#[test]
fn android_runtime_health_short_form_scroll_does_not_move_done_or_export() {
    let size = [260, 290];
    let mut l = fixture(size);
    l.handle_button(ButtonId::OpenSettings);
    l.handle_button(ButtonId::OpenHealthModal);
    let actions = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
                .into_iter()
                .map(|h| (h.id, h.x, h.y, h.w, h.h))
                .collect::<Vec<_>>()
        })
    };
    let before = actions(&l);
    assert_eq!(before.len(), 2);
    let frame = l.phone_settings_sheet.frame().unwrap();
    let body = frame.layout.body;
    let limit = l.phone_settings_sheet_scroll_limit(frame);
    assert!(limit > 0.0);
    let at = (body.x + 6.0, body.y + 6.0);
    let old_scroll = l.settings_scroll;
    l.drag_from((at.0, frame.layout.top() - 2.0));
    l.scroll(0.0, -999.0);
    assert_eq!(l.phone_settings_sheet.offset(limit), 0.0);
    l.drag_from(at);
    l.scroll(0.0, -999.0);
    assert_eq!(l.phone_settings_sheet.offset(limit), limit);
    assert_eq!(actions(&l), before);
    assert_eq!(l.settings_scroll, old_scroll);
    assert_eq!(
        click_button(&mut l, size, ButtonId::ExportDiagnostics),
        Some(Action::ExportDiagnostics)
    );
    assert!(l.diagnostics_exporting && l.health_modal_open);
    assert_eq!(
        shown(&l, size),
        [ButtonId::CloseHealthModal],
        "reject a duplicate export"
    );
    l.diagnostics_saved(Ok("fixture-only.zip".into())); // No host or file IO.
    assert!(shown(&l, size).contains(&ButtonId::ExportDiagnostics));
    click_button(&mut l, size, ButtonId::CloseHealthModal);
    assert!(!l.health_modal_open && l.route == Route::Settings);
}

#[test]
fn android_runtime_health_back_and_grip_dismiss_only_the_sheet() {
    let size = [411, 914];
    let mut l = fixture(size);
    l.handle_button(ButtonId::OpenSettings);
    l.handle_button(ButtonId::OpenHealthModal);
    shown(&l, size);
    let y = l.phone_settings_sheet.frame().unwrap().layout.top() + 12.0;
    l.drag_from((130.0, y));
    l.scroll(55.0, 4.0);
    l.scroll(0.0, 120.0);
    assert!(l.health_modal_open, "horizontal gesture cannot dismiss");
    l.drag_from((130.0, y));
    l.scroll(0.0, 48.0);
    assert!(!l.health_modal_open && l.route == Route::Settings);
    l.handle_button(ButtonId::OpenHealthModal);
    shown(&l, size);
    assert!(l.escape() && !l.health_modal_open && l.route == Route::Settings);
}

#[test]
fn android_signed_in_language_uses_native_rows_and_returns_to_launcher_subpage() {
    let size = [411, 914];
    let mut l = fixture(size);
    l.handle_button(ButtonId::OpenSettings);
    click_button(
        &mut l,
        size,
        ButtonId::OpenPhoneSettingsTab(SettingsTab::Launcher),
    );
    click_button(&mut l, size, ButtonId::ToggleLanguagePicker);

    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        assert_eq!(ui.batch.blur_at, 0);
        assert!(hits.iter().all(|h| matches!(
            h.id,
            ButtonId::CloseLanguagePicker | ButtonId::SelectLanguage(_)
        ) && h.h >= 48.0
            && h.w >= 48.0));
        assert!(
            hits.iter()
                .any(|h| h.id == ButtonId::SelectLanguage(Language::French.index()))
        );
    });
    let frame = l.phone_settings_sheet.frame().unwrap();
    assert_eq!(frame.kind, Kind::Language);
    let r = frame.layout.body;
    l.drag_from((r.x + 6.0, r.y + 6.0));
    l.scroll(0.0, -9999.0);
    assert_eq!(l.language_scroll, l.scroll_max.get());
    assert!(shown(&l, size).contains(&ButtonId::SelectLanguage(Language::Venetian.index())));
    l.wheel((r.x + 6.0, r.y + 6.0), 9999.0);
    assert_eq!(l.language_scroll, 0);
    click_button(
        &mut l,
        size,
        ButtonId::SelectLanguage(Language::French.index()),
    );
    assert_eq!(l.backend.language(), Language::French);
    assert!(
        !l.language_popup_open
            && l.route == Route::Settings
            && l.settings_tab == SettingsTab::Launcher
    );
    assert!(l.phone_settings.section);
}

#[test]
fn android_sheet_treatment_does_not_replace_landscape_or_destructive_dialogs() {
    let size = [411, 914];
    let landscape = [856, 384];
    let mut l = fixture(size);
    l.handle_button(ButtonId::OpenSettings);
    l.handle_button(ButtonId::OpenHealthModal);
    shown(&l, size);
    assert!(l.phone_settings_sheet.frame().is_some());
    with_ui(landscape, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        assert!(l.phone_settings_sheet.frame().is_none() && ui.batch.blur_at > 0);
        assert!(hits.iter().any(|h| h.id == ButtonId::CloseHealthModal));
    });
    click_button(&mut l, landscape, ButtonId::CloseHealthModal);
    l.handle_button(ButtonId::FreeSpace);
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        assert!(l.phone_settings_sheet.frame().is_none() && ui.batch.blur_at > 0);
        assert!(hits.iter().any(|h| h.id == ButtonId::ConfirmFreeSpace));
    });
    assert!(l.escape() && !l.confirm_free_space && l.freed.is_none());
}

fn log_fixture(size: [u32; 2], log: Vec<String>) -> MobileLauncher {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Fixture".into() }],
        active: Some(0),
        setup: Setup::Ready,
        log,
        ..StubBackend::default()
    }));
    l.test_android_add_sheet = true;
    l.test_android_account_drawer = true;
    l.motion.on.set(false);
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    l
}

#[test]
fn android_game_log_retains_severity_and_folds_search_before_closing() {
    let size = [411, 914];
    let mut l = log_fixture(size, vec![
        "[1] [main/INFO]: Synthetic fixture only.".into(),
        "[2] [main/WARN]: Offline QA; no game ran.".into(),
    ]);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    click_button(&mut l, size, ButtonId::OpenLog);
    let route = l.route;
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        assert_eq!(ui.batch.blur_at, 0);
        assert!(hits.iter().all(|h| h.h >= 48.0 && h.w >= 48.0));
        assert!(hits.iter().all(|h| matches!(
            h.id, ButtonId::CloseLog | ButtonId::LogLevel(_)
                | ButtonId::ToggleLogSearch | ButtonId::CopyLog
        )));
    });
    assert_eq!(l.phone_settings_sheet.frame().unwrap().kind, Kind::GameLog);
    assert_hits_fit_without_overlap(&l, size, "Android Game Logs");
    click_button(&mut l, size, ButtonId::LogLevel(2));
    assert!(!shown(&l, size).contains(&ButtonId::CopyLog));
    click_button(&mut l, size, ButtonId::LogLevel(1));
    assert!(shown(&l, size).contains(&ButtonId::CopyLog));
    click_button(&mut l, size, ButtonId::CloseLog);
    assert!(!l.log_open && l.route == route);
    click_button(&mut l, size, ButtonId::OpenLog);
    assert_eq!(l.log_level, 1);
    click_button(&mut l, size, ButtonId::LogLevel(0));
    click_button(&mut l, size, ButtonId::ToggleLogSearch);
    l.typed("Offline");
    assert!(l.wants_text());
    assert!(shown(&l, [411, 542]).contains(&ButtonId::FocusLogSearch));
    assert_eq!(l.log_query, "Offline");
    assert_hits_fit_without_overlap(&l, [411, 542], "log filter above keyboard");
    let lines = l.backend.game_log(&l.backend.selected_profile());
    assert_eq!(l.filtered_game_log(&lines).len(), 1);
    // Only hardware Back events delivered to the launcher, after IME dismissal.
    assert!(l.escape() && !l.log_search_open && !l.wants_text());
    assert!(l.log_open && l.log_query.is_empty());
    assert_eq!(l.filtered_game_log(&lines).len(), 2);
    assert!(l.escape() && !l.log_open && l.route == route);
}

#[test]
fn android_game_log_owns_tail_scroll_and_dismisses_without_touching_home() {
    let size = [411, 914];
    let mut l = log_fixture(size, (0..100).map(|i| format!("[{i}] [main/INFO]: line {i}")).collect());
    click_button(&mut l, size, ButtonId::OpenLog);
    shown(&l, size);
    let g = l.phone_settings_sheet.frame().unwrap().layout;
    let at = (g.body.x + 10.0, g.body.y + 20.0);
    let limit = l.log_scroll_max.get();
    assert!(limit > 32.0);
    let origin = l.feed_scroll.get();
    l.drag_from((at.0, g.header.y + 4.0));
    l.scroll(0.0, 65.0);
    assert!(l.log_open && l.log_scroll == 0.0);
    l.drag_from(at);
    l.scroll(0.0, 32.0);
    assert_eq!(l.log_scroll, 32.0);
    l.wheel(at, 9999.0);
    assert_eq!(l.log_scroll, limit);
    l.wheel(at, -9999.0);
    assert_eq!(l.log_scroll, 0.0);
    assert_eq!(with_ui(size, at, |ui| l.click(ui)), None);
    assert!(l.log_open);
    l.drag_from((at.0, g.top() + 8.0));
    l.scroll(0.0, 52.0);
    assert!(!l.log_open && l.feed_scroll.get() == origin);
    click_button(&mut l, size, ButtonId::OpenLog);
    click_button(&mut l, size, ButtonId::ToggleLogSearch);
    l.typed("test");
    with_ui(size, (at.0, g.top() - 4.0), |ui| l.click(ui));
    assert!(!l.log_open && !l.log_search_open && !l.wants_text() && l.log_query.is_empty());
    assert_eq!(l.feed_scroll.get(), origin);
}

#[test]
fn game_log_only_replaces_the_signed_in_android_portrait_dialog() {
    let size = [411, 914];
    let mut l = log_fixture(size, vec![]);
    l.handle_button(ButtonId::OpenLog);
    assert!(!shown(&l, size).contains(&ButtonId::CopyLog));
    assert_eq!(l.phone_settings_sheet.frame().unwrap().kind, Kind::GameLog);
    assert!(shown(&l, [914, 411]).contains(&ButtonId::CloseLog));
    assert!(l.phone_settings_sheet.frame().is_none());
    shown(&l, size);
    l.set_game_running(Some(std::time::Instant::now()));
    assert!(l.log_open && l.phone_settings_sheet.frame().is_none());
    assert!(shown(&l, size).contains(&ButtonId::CloseLog));
    assert!(l.phone_settings_sheet.frame().is_none());
}
