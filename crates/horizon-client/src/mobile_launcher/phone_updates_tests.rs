use super::*;
use crate::mobile_launcher::phone_updates::{Command, ReleaseId};

const RELEASE: ReleaseId = ReleaseId(crate::launcher_backend::VERSION);
fn id(command: Command) -> ButtonId { ButtonId::PhoneUpdates(command) }

#[test]
fn android_drawer_utility_rows_use_real_scoped_routes() {
    let size = [411, 914];
    let mut l = android_account_fixture();
    click_button(&mut l, size, ButtonId::OpenSkins);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    assert_eq!(shown(&l, size), ANDROID_DRAWER_ACTIONS);
    assert_eq!(l.route, Route::Skins);
    assert!(!l.health_modal_open && !l.log_open && !l.phone_updates.is_open());
    assert_eq!(l.updates.state(), crate::launcher_backend::update::State::Idle);
    assert_eq!(
        click_button(&mut l, size, ButtonId::OpenMeridianDiscord),
        Some(Action::OpenUrl("https://discord.gg/x9ZyBZA8nW".into())),
    );
    assert!(l.phone_accounts_block_input() && l.route == Route::Skins);
    assert!(click_button(&mut l, size, ButtonId::OpenHealthModal).is_none());
    assert!(l.health_modal_open && !l.phone_accounts_block_input());
    assert!(shown(&l, size).contains(&ButtonId::CloseHealthModal));
    assert!(l.escape());
    assert!(l.route == Route::Skins && !l.health_modal_open);

    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    assert!(click_button(&mut l, size, ButtonId::OpenLog).is_none());
    assert!(l.log_open && l.route == Route::Skins);
    assert!(shown(&l, size).contains(&ButtonId::CloseLog));
    assert!(l.escape());
    assert!(!l.log_open && l.route == Route::Skins);

    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    click_button(&mut l, size, ButtonId::OpenSettings);
    assert_eq!(l.route, Route::Settings);
    assert!(l.escape());
    assert_eq!(l.route, Route::Skins);
}

#[test]
fn android_updates_buttons_fit_and_preserve_the_real_footer() {
    for (size, density) in [([320, 640], 1.0), ([384, 856], 1.0), ([411, 914], 1.0), ([1080, 2400], 2.625), ([800, 1200], 1.0)] {
        crate::ui_theme::set_min_density(density);
        let mut l = android_account_fixture();
        let footer = |launcher: &MobileLauncher| {
            with_ui(size, (0.0, 0.0), |ui| {
                launcher.layout(&mut Canvas::Hit(ui)).into_iter().filter(|hit| {
                    hit.y >= ui.h - launcher.safe.bottom - 140.0
                        && matches!(hit.id, ButtonId::GoHome | ButtonId::SearchLibrary
                            | ButtonId::OpenMods | ButtonId::OpenSkins | ButtonId::OpenActiveProfile
                            | ButtonId::OpenLog | ButtonId::PlaySelected)
                }).map(|hit| (hit.id, hit.x, hit.y, hit.w, hit.h)).collect::<Vec<_>>()
            })
        };
        let before = footer(&l);
        // A visit may repack the runtime atlas at high density. Compare source-page
        // vertices against the same fresh atlas layout, not incidental old UV slots.
        crate::ui_theme::reset_atlas();
        let origin = account_route_vertices(&l, size);
        click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
        assert_hits_fit_without_overlap(&l, size, "drawer tools");
        click_button(&mut l, size, id(Command::Open));
        assert_eq!(l.route, Route::Home);
        assert!(l.phone_updates.is_open() && l.phone_updates.unread());
        assert_eq!(footer(&l), before, "shared footer shifted or changed {size:?}");
        assert_hits_fit_without_overlap(&l, size, "Your Updates");
        let home = before.iter().find(|row| row.0 == ButtonId::GoHome).unwrap();
        let footer_y = home.2 + home.4 * 0.5;
        click_button(&mut l, size, id(Command::ItemMenu(RELEASE)));
        assert_eq!(shown(&l, size), [id(Command::MarkRead(RELEASE)), id(Command::Remove(RELEASE))]);
        assert_hits_fit_without_overlap(&l, size, "update actions");
        // An inert touch at the old footer height (in the panel gutter on phones) cannot
        // reach a footer action. On a wide viewport the gutter is the outside scrim.
        with_ui(size, (3.0, footer_y), |ui| assert!(l.click(ui).is_none()));
        assert_eq!(l.route, Route::Home);
        if !shown(&l, size).contains(&id(Command::Back)) {
            with_ui(size, (3.0, 35.0), |ui| assert!(l.click(ui).is_none()));
        }
        assert!(shown(&l, size).contains(&id(Command::Back)));
        assert!(l.phone_updates.is_open());
        assert!(l.escape());
        crate::ui_theme::reset_atlas();
        let after = account_route_vertices(&l, size);
        assert_eq!(after.len(), origin.len(), "{size:?}");
        assert!(after == origin, "return changed the source screen at {size:?}");
    }
    crate::ui_theme::set_min_density(1.0);
}

#[test]
fn android_updates_marks_only_notices_and_keeps_home_release_card() {
    let size = [411, 914];
    let prefs = tempfile::tempdir().unwrap();
    let mut l = android_account_fixture().with_prefs_dir(prefs.path().to_owned());
    let open = |l: &mut MobileLauncher| {
        click_button(l, size, ButtonId::OpenPhoneAccountDrawer);
        assert!(click_button(l, size, id(Command::Open)).is_none());
        assert!(l.phone_updates.is_open());
    };
    let home = account_route_vertices(&l, size);
    open(&mut l);
    assert_eq!(l.updates.state(), crate::launcher_backend::update::State::Idle);
    let available = shown(&l, size);
    assert!(available.contains(&id(Command::Back)));
    assert!(available.contains(&id(Command::AllMenu)));
    assert!(available.contains(&id(Command::Details(RELEASE))));
    assert!(!available.contains(&ButtonId::OpenAnnouncementMenu));
    assert!(!available.contains(&ButtonId::CheckUpdates));
    click_button(&mut l, size, id(Command::ItemMenu(RELEASE)));
    click_button(&mut l, size, id(Command::MarkRead(RELEASE)));
    assert!(!l.phone_updates.unread());
    assert!(!shown(&l, size).contains(&id(Command::AllMenu)));
    click_button(&mut l, size, id(Command::ItemMenu(RELEASE)));
    assert_eq!(shown(&l, size), [id(Command::Remove(RELEASE))]);
    click_button(&mut l, size, id(Command::Remove(RELEASE)));
    assert!(!l.phone_updates.unread());
    assert!(!shown(&l, size).iter().any(|hit| matches!(hit, ButtonId::PhoneUpdates(command) if *command != Command::Back)));
    click_button(&mut l, size, id(Command::Back));
    assert_eq!(account_route_vertices(&l, size), home);
    assert!(shown(&l, size).contains(&ButtonId::OpenAnnouncementMenu));
    open(&mut l);
    assert!(!shown(&l, size).contains(&id(Command::ItemMenu(RELEASE))));
    assert!(!prefs.path().join("horizon.txt").exists(), "hostless QA did not persist notification changes");
}

#[test]
fn android_updates_details_require_an_explicit_external_release_action() {
    let size = [411, 914];
    let mut l = android_account_fixture();
    click_button(&mut l, size, ButtonId::SearchLibrary);
    click_button(&mut l, size, ButtonId::FocusModSearch);
    l.typed("Fixture");
    let before = account_route_vertices(&l, size);
    let (scroll, filter) = (l.feed_scroll.get(), l.phone_search_filter);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    click_button(&mut l, size, id(Command::Open));
    assert!(!l.wants_text());
    l.typed("should not escape");
    l.backspace();
    assert_eq!(l.feed_scroll.get(), scroll);
    assert!(click_button(&mut l, size, id(Command::Details(RELEASE))).is_none());
    assert_eq!(shown(&l, size), [id(Command::OpenRelease(RELEASE))]);
    assert!(!l.phone_updates.unread());
    assert_eq!(
        click_button(&mut l, size, id(Command::OpenRelease(RELEASE))),
        Some(Action::OpenUrl("https://github.com/10yukine/Meridian/releases/latest".into())),
    );
    assert!(l.phone_updates.is_open());
    assert!(l.escape());
    assert_eq!(l.route, Route::Mods);
    assert!(l.browsing);
    assert_eq!(l.phone_search_query, "Fixture");
    assert_eq!(l.phone_search_filter, filter);
    assert_eq!(account_route_vertices(&l, size), before);
}

#[test]
fn android_updates_overflow_back_drag_and_bulk_read() {
    let size = [411, 914];
    let mut l = android_account_fixture();
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    click_button(&mut l, size, id(Command::Open));
    click_button(&mut l, size, id(Command::AllMenu));
    assert_eq!(shown(&l, size), [id(Command::MarkAll)]);
    assert!(l.escape());
    assert!(l.phone_updates.is_open() && l.phone_updates.unread());
    click_button(&mut l, size, id(Command::ItemMenu(RELEASE)));
    with_ui(size, (0.0, 0.0), |ui| {
        let hit = l.layout(&mut Canvas::Hit(ui))[0];
        l.drag_from((hit.x + 5.0, hit.y));
    });
    l.scroll(2.0, 56.0);
    assert!(shown(&l, size).contains(&id(Command::AllMenu)));
    click_button(&mut l, size, id(Command::AllMenu));
    click_button(&mut l, size, id(Command::MarkAll));
    assert!(!l.phone_updates.unread());
    assert!(shown(&l, size).contains(&id(Command::ItemMenu(RELEASE))));
    assert!(!shown(&l, size).contains(&id(Command::AllMenu)));
    click_button(&mut l, size, ButtonId::SearchLibrary);
    assert!(!l.phone_updates.is_open() && l.route == Route::Mods && l.browsing);
}

#[test]
fn android_drawer_scrolls_only_utilities_on_a_short_portrait_window() {
    let size = [320, 410];
    let mut l = android_account_fixture();
    let origin = account_route_vertices(&l, size);
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    let initial = shown(&l, size);
    assert!(initial.contains(&ButtonId::AddAccount));
    assert!(!initial.contains(&ButtonId::OpenSettings));
    let g = l.phone_accounts_bounds.get().unwrap().0;
    let list = (g.content_x + 20.0, g.content_y + 150.0);
    let outside = (g.revealed() + 8.0, list.1);
    l.drag_from(outside);
    l.scroll(0.0, -220.0);
    assert_eq!(shown(&l, size), initial);
    l.drag_from(list);
    l.scroll(0.0, -220.0);
    let after = shown(&l, size);
    assert!(after.contains(&ButtonId::AddAccount));
    assert!(after.contains(&ButtonId::OpenSettings));
    assert!(after.contains(&id(Command::Open)));
    assert_hits_fit_without_overlap(&l, size, "short portrait drawer");
    assert!(l.escape());
    assert_eq!(account_route_vertices(&l, size), origin);
}

#[test]
fn android_phone_drawer_identity_card_starts_just_below_the_status_safe_edge() {
    let size = [411, 914];
    let mut l = android_account_fixture();
    l.set_safe_insets(SafeInsets { top: 44.0, right: 0.0, bottom: 28.0, left: 0.0 });
    click_button(&mut l, size, ButtonId::OpenPhoneAccountDrawer);
    with_ui(size, (-1.0, -1.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        let card = hits.iter().find(|h| h.id == ButtonId::TogglePhoneAccountShelf).unwrap();
        assert_eq!(card.y, l.safe.top + 4.0);
        assert_eq!(card.h, super::super::phone_account::IDENTITY);
        let k = ui.density / ui.batch.scale;
        let card_top = ui.batch.vertices.iter()
            .filter(|v| v.color == crate::ui_theme::color::hex(0x292929, 255)
                && v.pos[0] / k >= card.x && v.pos[0] / k <= card.x + card.w)
            .map(|v| v.pos[1] / k)
            .fold(f32::INFINITY, f32::min);
        assert!((card_top - card.y).abs() < 1.1, "card paint must share its status-safe hit origin");
    });
    assert!(l.escape());
    assert!(!l.phone_accounts_block_input());
}
