use super::super::{
    AuthForm, ButtonId, MobileLauncher, Route, SafeInsets, login_settings::Picker, widgets::Canvas,
};
use super::{StubBackend, click_button, shown, with_ui};
use crate::launcher_backend::{Language, SignIn};
use crate::ui_theme;

const PHONE: [u32; 2] = [411, 914];

fn launcher(size: [u32; 2]) -> MobileLauncher {
    let mut l = MobileLauncher::new(Box::new(StubBackend::default()));
    l.test_android_add_sheet = true;
    l.motion.on.set(false);
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    l
}

#[test]
fn android_login_settings_replaces_welcome_with_preference_only_screen() {
    let mut l = launcher(PHONE);
    let welcome = shown(&l, PHONE);
    assert!(welcome.contains(&ButtonId::SignInMicrosoft));
    assert!(welcome.contains(&ButtonId::OpenElyEntry));
    assert!(welcome.contains(&ButtonId::OpenOfflineEntry));
    click_button(&mut l, PHONE, ButtonId::OpenSettings);
    assert_eq!(l.route, Route::Settings);
    assert_eq!(
        shown(&l, PHONE),
        [
            ButtonId::SettingsBack,
            ButtonId::ToggleLanguagePicker,
            ButtonId::OpenLoginSettingsPicker(Picker::Theme),
            ButtonId::OpenLoginSettingsPicker(Picker::Font),
            ButtonId::ToggleAnimations,
        ]
    );
    assert!(!l.wants_text());
    assert!(
        !l.phone_settings.landing(),
        "signed-in settings are not reused"
    );
    with_ui(PHONE, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let back = hits[0];
        assert_eq!((back.w, back.h), (48.0, 48.0));
        assert!(
            hits[1..]
                .iter()
                .all(|h| h.y >= back.y + back.h && h.h >= 48.0)
        );
        assert!(
            l.settings_scroll_max.get() <= f32::EPSILON,
            "no inner card scrolling"
        );
    });
    click_button(&mut l, PHONE, ButtonId::SettingsBack);
    assert_eq!(shown(&l, PHONE), welcome);
    assert!(l.backend.accounts().is_empty());
    assert!(matches!(l.backend.sign_in(), SignIn::Idle));
}

#[test]
fn android_login_settings_uses_real_preferences_and_backable_pickers() {
    let mut l = launcher(PHONE);
    click_button(&mut l, PHONE, ButtonId::OpenSettings);
    click_button(&mut l, PHONE, ButtonId::ToggleLanguagePicker);
    assert!(l.language_popup_open);
    assert!(shown(&l, PHONE).contains(&ButtonId::SelectLanguage(Language::English.index())));
    assert!(!shown(&l, PHONE).contains(&ButtonId::OpenLoginSettingsPicker(Picker::Font)));
    click_button(&mut l, PHONE, ButtonId::SettingsBack);
    assert!(!l.language_popup_open && l.route == Route::Settings);
    click_button(
        &mut l,
        PHONE,
        ButtonId::OpenLoginSettingsPicker(Picker::Theme),
    );
    for i in 0..6 {
        assert!(shown(&l, PHONE).contains(&ButtonId::SelectTheme(i)));
    }
    click_button(&mut l, PHONE, ButtonId::SelectTheme(4));
    assert_eq!(l.theme, 4);
    assert!(l.login_settings_picker.is_none());

    let before = ui_theme::pixel_font();
    click_button(
        &mut l,
        PHONE,
        ButtonId::OpenLoginSettingsPicker(Picker::Font),
    );
    assert_eq!(
        shown(&l, PHONE),
        [ButtonId::SettingsBack, ButtonId::ToggleLauncherFont]
    );
    click_button(&mut l, PHONE, ButtonId::ToggleLauncherFont);
    let after = ui_theme::pixel_font();
    ui_theme::set_pixel_font(before);
    assert_ne!(after, before);
    assert!(l.login_settings_picker.is_none());

    click_button(&mut l, PHONE, ButtonId::ToggleAnimations);
    assert!(l.motion.on.get());
    click_button(&mut l, PHONE, ButtonId::ToggleAnimations);
    assert!(!l.motion.on.get());

    for child in [
        ButtonId::ToggleLanguagePicker,
        ButtonId::OpenLoginSettingsPicker(Picker::Theme),
        ButtonId::OpenLoginSettingsPicker(Picker::Font),
    ] {
        click_button(&mut l, PHONE, child);
        assert!(!shown(&l, PHONE).contains(&ButtonId::ToggleAnimations));
        click_button(&mut l, PHONE, ButtonId::SettingsBack);
        assert_eq!(l.route, Route::Settings);
        assert!(shown(&l, PHONE).contains(&ButtonId::ToggleAnimations));
        click_button(&mut l, PHONE, child);
        assert!(l.escape());
        assert_eq!(l.route, Route::Settings);
        assert!(shown(&l, PHONE).contains(&ButtonId::ToggleAnimations));
    }
    assert!(l.escape());
    assert_eq!(l.route, Route::Home);
}

#[test]
fn android_login_settings_pins_back_and_preserves_existing_auth_draft() {
    let size = [360, 235];
    let mut l = launcher(PHONE);
    click_button(&mut l, PHONE, ButtonId::OpenOfflineEntry);
    l.typed("Draft");
    l.set_safe_insets(SafeInsets::minimum(size[0] as f32, size[1] as f32));
    assert_eq!(l.offline_name, "Draft");
    // Settings is normally entered from Welcome; simulate an existing form behind the
    // route to verify the system Back path cannot cancel or submit it.
    l.handle_button(ButtonId::OpenSettings);
    assert!(!l.wants_text());
    l.typed("Ignore\n");
    l.backspace();
    assert_eq!(l.offline_name, "Draft");
    assert!(l.backend.accounts().is_empty());

    let hits = |l: &MobileLauncher| with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
    let before = hits(&l);
    let back = before[0];
    assert!(l.settings_scroll_max.get() > 0.0);
    assert!(!before.iter().any(|h| h.id == ButtonId::ToggleAnimations));
    l.scroll(0.0, -1000.0);
    let after = hits(&l);
    assert!(after.iter().any(|h| h.id == ButtonId::ToggleAnimations));
    assert_eq!(
        (after[0].x, after[0].y, after[0].w, after[0].h),
        (back.x, back.y, back.w, back.h)
    );
    assert!(after.iter().all(|h| h.h >= 48.0));
    assert!(l.escape());
    assert_eq!(l.auth_form, Some(AuthForm::Offline));
    assert!(l.wants_text());
    assert_eq!(l.offline_name, "Draft");
    l.set_safe_insets(SafeInsets::minimum(PHONE[0] as f32, PHONE[1] as f32));
    assert!(shown(&l, PHONE).contains(&ButtonId::ConfirmOffline));
}
