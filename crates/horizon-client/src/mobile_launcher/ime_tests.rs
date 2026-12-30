use super::*;

#[test]
fn offline_name_and_continue_fit_with_safe_insets_above_keyboard() {
    for size in [[914, 200], [856, 185]] {
        let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
        launcher.set_safe_insets(SafeInsets {
            top: 24.0,
            right: 59.0,
            bottom: 21.0,
            left: 59.0,
        });
        launcher.handle_button(ButtonId::OpenOfflineEntry);
        assert_hits_fit_without_overlap(&launcher, size, "offline keyboard safe area");
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            let field = hits
                .iter()
                .find(|h| h.id == ButtonId::FocusOfflineName)
                .unwrap();
            let submit = hits
                .iter()
                .find(|h| h.id == ButtonId::ConfirmOffline)
                .unwrap();
            let back = hits
                .iter()
                .find(|h| h.id == ButtonId::CancelOffline)
                .unwrap();
            assert!(field.h >= 30.0 && submit.h >= 30.0 && back.h >= 30.0);
            assert!(field.y + field.h <= submit.y);
            assert!(field.y >= 24.0 && submit.y + submit.h <= ui.h - 21.0);
        });
        launcher.offline_error = Some("Invalid name".into());
        assert_hits_fit_without_overlap(&launcher, size, "offline keyboard validation error");
    }
}

#[test]
fn offline_name_scrolls_when_keyboard_leaves_very_little_room() {
    let size = [856, 160];
    let mut launcher = MobileLauncher::new(Box::new(StubBackend::default()));
    launcher.set_safe_insets(SafeInsets {
        top: 24.0,
        right: 59.0,
        bottom: 21.0,
        left: 59.0,
    });
    launcher.handle_button(ButtonId::OpenOfflineEntry);
    with_ui(size, (0.0, 0.0), |ui| {
        launcher.layout(&mut Canvas::Hit(ui));
    });
    assert!(launcher.auth_scroll_max.get() > 0.0);
    launcher.auth_scroll.set(launcher.auth_scroll_max.get());
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = launcher.layout(&mut Canvas::Hit(ui));
        assert!(
            hits.iter()
                .any(|h| h.id == ButtonId::ConfirmOffline && h.h >= 30.0)
        );
    });
}
