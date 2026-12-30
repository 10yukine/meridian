//! Hostless tests using actual launcher layout, hits and existing profile selection.

use super::*;
use crate::mobile_launcher::desktop_menu::LibraryOrder;

fn fixture() -> MobileLauncher {
    let profiles = (0..28).map(|i| Profile {
        game: crate::launcher_backend::engines::MAIN.into(),
        id: if i == 0 { VANILLA.into() } else { format!("fixture-{i:02}") },
        name: format!("Fixture {:02} road through a long launcher title", 27 - i),
        description: String::new(),
        mods: i,
        size: 11_000_000,
        worlds: 1,
        state: ProfileState::Installed,
    }).collect();
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "FixtureQA".into() }],
        active: Some(0),
        setup: Setup::Ready,
        profiles,
        ..StubBackend::default()
    }));
    l.motion.on.set(false);
    l.test_android_profiles_views = true;
    l.set_safe_insets(SafeInsets { top: 26.0, bottom: 28.0, left: 0.0, right: 0.0 });
    l
}

fn hit_rects(l: &MobileLauncher, size: [u32; 2]) -> Vec<super::super::widgets::HitRect> {
    with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)))
}

fn displayed_ids(hits: &[super::super::widgets::HitRect]) -> Vec<usize> {
    hits.iter().filter_map(|h| {
        if let ButtonId::SelectProfile(i) = h.id { Some(i) } else { None }
    }).collect()
}

#[test]
fn android_profiles_static_chrome_uses_cutout_not_mandatory_gesture_band() {
    let size = [411, 914];
    let mut l = fixture();
    l.test_android_add_sheet = true;
    l.set_safe_insets(SafeInsets { top: 112.0 / 2.625, ..l.safe });
    click_button(&mut l, size, ButtonId::OpenMods);
    let old = hit_rects(&l, size);
    l.android_static_top = Some(80.0 / 2.625);
    let shifted = hit_rects(&l, size);
    let y = |hits: &[super::super::widgets::HitRect], id|
        hits.iter().find(|h| h.id == id).unwrap().y;
    for id in [ButtonId::ToggleProfileSearch, ButtonId::LibrarySort, ButtonId::ToggleProfilesGrid] {
        let shift = y(&old, id) - y(&shifted, id);
        assert!((shift - 32.0 / 2.625).abs() < 0.05);
        assert!(y(&shifted, id) >= 80.0 / 2.625);
    }
    assert_eq!(y(&old, ButtonId::GoHome), y(&shifted, ButtonId::GoHome));
}

#[test]
fn android_profiles_view_switch_matches_sort_and_grid_geometry() {
    for (size, density, cols) in [
        ([320, 640], 1.0, 2),
        ([360, 800], 1.0, 3),
        ([411, 914], 1.0, 3),
        ([1080, 2400], 2.625, 3),
        ([800, 1200], 1.0, 3),
    ] {
        crate::ui_theme::set_min_density(density);
        let mut l = fixture();
        click_button(&mut l, size, ButtonId::OpenMods);
        let list = hit_rects(&l, size);
        assert!(!l.phone_profiles_mode.grid);
        let toggle = list.iter().find(|h| h.id == ButtonId::ToggleProfilesGrid).unwrap();
        let sort = list.iter().find(|h| h.id == ButtonId::LibrarySort).unwrap();
        assert_eq!((toggle.w, toggle.h, sort.h), (44.0, 44.0, 44.0));
        assert_eq!(sort.y, toggle.y);
        assert!(sort.x + sort.w <= toggle.x);
        with_ui(size, (0.0, 0.0), |ui| assert!((ui.w - toggle.x - toggle.w).abs() < 0.01));
        let row = list.iter().find(|h| matches!(h.id, ButtonId::SelectProfile(_))).unwrap();
        assert!(row.h >= super::super::phone_profiles::LIST_ROW - 0.01);
        assert!(row.y >= sort.y + sort.h - 0.01);
        let initial = displayed_ids(&list);
        assert!(initial.len() >= cols);

        click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
        assert!(l.phone_profiles_mode.grid);
        let grid = hit_rects(&l, size);
        assert_eq!(displayed_ids(&grid)[..cols], initial[..cols]);
        let tiles: Vec<_> = grid.iter().filter(|h| matches!(h.id, ButtonId::SelectProfile(_))).collect();
        let measured = l.phone_profiles_mode.measured.get().unwrap();
        assert_eq!(measured.columns, cols);
        for (i, tile) in tiles[..cols].iter().enumerate() {
            assert!((tile.w - measured.art).abs() < 0.05);
            assert!((tile.h - measured.card_height()).abs() < 0.05);
            assert!((tile.y - tiles[0].y).abs() < 0.05);
            if i > 0 {
                let gap = tile.x - (tiles[i - 1].x + tiles[i - 1].w);
                assert!((gap - 16.0).abs() < 0.05);
            }
        }
        if size == [411, 914] {
            assert!((tiles[0].x - 12.0).abs() < 0.05);
            assert!((tiles[0].w - 118.333).abs() < 0.05);
        }
        assert!(tiles[cols].y > tiles[0].y + tiles[0].h);
        assert_hits_fit_without_overlap(&l, size, "android profiles artwork grid");

        // Toggle is a real two-way button in exactly the same touch area.
        let grid_toggle = grid.iter().find(|h| h.id == ButtonId::ToggleProfilesGrid).unwrap();
        assert_eq!((grid_toggle.x, grid_toggle.y, grid_toggle.w, grid_toggle.h),
            (toggle.x, toggle.y, toggle.w, toggle.h));
        click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
        assert!(!l.phone_profiles_mode.grid);
        assert_eq!(displayed_ids(&hit_rects(&l, size)), initial);
    }
    crate::ui_theme::set_min_density(1.0);
}

#[test]
fn android_profiles_grid_preserves_sort_filter_and_profile_detail_selection() {
    let size = [411, 914];
    let mut l = fixture();
    l.test_android_add_sheet = true;
    l.pin("fixture-07");
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::FilterProfiles(2));
    click_button(&mut l, size, ButtonId::LibrarySort);
    // A sheet from the bottom: nothing behind it takes taps, and Back closes it.
    assert!(l.installed_sort_open);
    assert_eq!(shown(&l, size), [LibraryOrder::Recents, LibraryOrder::Name, LibraryOrder::ModCount]
        .map(ButtonId::ChooseLibrarySort));
    assert!(l.escape() && !l.installed_sort_open);
    click_button(&mut l, size, ButtonId::LibrarySort);
    assert!(!shown(&l, size).contains(&ButtonId::ToggleProfilesGrid));
    click_button(&mut l, size, ButtonId::ChooseLibrarySort(LibraryOrder::Name));
    let list = displayed_ids(&hit_rects(&l, size));
    assert_eq!(list[..4], [7, 27, 26, 25]);
    click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
    assert_eq!(l.library.order, LibraryOrder::Name);
    assert_eq!(l.library.filter, 2);
    let grid = displayed_ids(&hit_rects(&l, size));
    assert_eq!(grid[..4], list[..4]);
    assert!(grid.iter().all(|i| *i != 0));
    assert!(l.pinned("fixture-07"));
    assert_eq!(l.backend.selected_profile(), VANILLA);
    click_button(&mut l, size, ButtonId::SelectProfile(26));
    assert_eq!(l.backend.selected_profile(), "fixture-26");
    assert_eq!(l.route, Route::Home);
    assert!(l.profile_detail);
    assert!(l.escape());
    assert_eq!(l.route, Route::Mods);
    assert!(l.profiles_page());
    assert!(l.phone_profiles_mode.grid);
    assert_eq!(l.library.order, LibraryOrder::Name);
    assert_eq!(l.library.filter, 2);
    assert!(l.pinned("fixture-07"));
    assert!(shown(&l, size).contains(&ButtonId::ToggleProfileSearch));
}

#[test]
fn android_profiles_grid_reaches_the_last_card_without_hitting_the_dock() {
    let size = [411, 914];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::OpenMods);
    let list = hit_rects(&l, size);
    let first_row_top = list.iter().find(|h| h.id == ButtonId::SelectProfile(0)).unwrap().y;
    l.drag_from((35.0, first_row_top + 20.0));
    l.scroll(0.0, -super::super::phone_profiles::LIST_ROW * 6.0);
    let before_toggle = displayed_ids(&hit_rects(&l, size));
    assert_eq!(before_toggle[0], 6);
    click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
    assert_eq!(displayed_ids(&hit_rects(&l, size))[0], 6);
    l.drag_from((35.0, first_row_top + 20.0));
    l.scroll(0.0, -10_000.0);
    let final_page = hit_rects(&l, size);
    assert!(!displayed_ids(&final_page).contains(&0));
    let last = final_page.iter().find(|h| h.id == ButtonId::SelectProfile(27)).unwrap();
    let dock = final_page.iter().find(|h| h.id == ButtonId::OpenMods).unwrap();
    assert!(last.h > 100.0);
    assert!(last.y + last.h <= dock.y);
    let end_scroll = l.feed_scroll.get();
    click_button(&mut l, size, ButtonId::SelectProfile(27));
    assert_eq!(l.backend.selected_profile(), "fixture-27");
    assert!(l.escape());
    assert_eq!(l.feed_scroll.get(), end_scroll);
    let after = hit_rects(&l, size);
    assert!(after.iter().any(|h| h.id == ButtonId::SelectProfile(27)));
    assert!(!displayed_ids(&after).contains(&0));
}

#[test]
fn android_profiles_views_stay_out_of_landscape_and_desktop() {
    let mut l = fixture();
    click_button(&mut l, [411, 914], ButtonId::OpenMods);
    click_button(&mut l, [411, 914], ButtonId::ToggleProfilesGrid);
    assert!(!shown(&l, [856, 384]).contains(&ButtonId::ToggleProfilesGrid));
    assert!(l.phone_profiles_mode.grid);
    assert!(shown(&l, [411, 914]).contains(&ButtonId::ToggleProfilesGrid));
    l.set_desktop(true);
    assert!(!shown(&l, [1280, 720]).contains(&ButtonId::ToggleProfilesGrid));
}

#[test]
fn android_profiles_selected_filter_uses_the_active_theme_accent() {
    use crate::{mobile_launcher::widgets::palette, ui_theme::color};
    let size = [411, 914];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::OpenMods);

    for (theme, &(_, rgb)) in palette::THEMES.iter().enumerate() {
        l.theme = theme;
        for selected in 0..4 {
            click_button(&mut l, size, ButtonId::FilterProfiles(selected));
            assert_eq!(l.library.filter, selected);
            with_ui(size, (0.0, 0.0), |ui| {
                let hits = l.layout(&mut Canvas::Draw(ui));
                let k = ui.density / ui.batch.scale;
                for index in 0..4 {
                    let hit = hits.iter().find(|h| h.id == ButtonId::FilterProfiles(index)).unwrap();
                    let matches_ink = |ink| ui.batch.vertices.iter().any(|v| {
                        let [x, y] = v.pos.map(|pos| pos / k);
                        x > hit.x + 1.0 && x < hit.x + hit.w - 1.0
                            && y > hit.y + 2.0 && y < hit.y + hit.h - 2.0 && v.color == ink
                    });
                    assert_eq!(matches_ink(color::hex(rgb, 255)), index == selected,
                        "only the selected pill takes the current theme color");
                    assert_eq!(matches_ink(palette::pill()), index != selected,
                        "unselected pills stay neutral");
                    assert!(hit.h >= 44.0);
                }
            });
        }
    }
}

#[test]
fn android_profiles_portrait_distributes_air_without_shrinking_tap_targets() {
    use super::super::widgets::palette;
    for (size, density) in [([320, 640], 1.0), ([411, 914], 1.0), ([1080, 2400], 2.625)] {
        crate::ui_theme::set_min_density(density);
        let mut l = fixture();
        l.pin("fixture-07");
        click_button(&mut l, size, ButtonId::OpenMods);
        click_button(&mut l, size, ButtonId::FilterProfiles(1));

        with_ui(size, (-1.0, -1.0), |ui| {
            let hits = l.layout(&mut Canvas::Draw(ui));
            let find = |id| hits.iter().find(|h| h.id == id).unwrap();
            let search = find(ButtonId::ToggleProfileSearch);
            let filter = find(ButtonId::FilterProfiles(1));
            let sort = find(ButtonId::LibrarySort);
            let grid = find(ButtonId::ToggleProfilesGrid);
            let profile = find(ButtonId::SelectProfile(7));
            let approx = |a: f32, b: f32| assert!((a - b).abs() < 0.15, "got {a}, expected {b}");
            approx(search.y, l.safe.top + 2.0);
            approx(filter.y, l.safe.top + 55.0);
            approx(sort.y - filter.y - filter.h, 4.0);
            approx(profile.y - sort.y - sort.h, 1.75);
            assert_eq!((search.h, filter.h, sort.h, grid.w, grid.h), (44.0, 44.0, 44.0, 44.0, 44.0));
            let px_to_dp = ui.batch.scale / ui.density;
            let painted: Vec<_> = ui.batch.vertices.iter().map(|v| (v.pos[0] * px_to_dp, v.pos[1] * px_to_dp, v.color)).collect();
            let sort_glyph: Vec<_> = painted.iter()
                .filter(|&&(x, y, color)| color == palette::text()
                    && (sort.x..sort.x + 27.0).contains(&x)
                    && (sort.y + 16.0..sort.y + 43.0).contains(&y))
                .map(|&(_, y, _)| y)
                .collect();
            let top = sort_glyph.iter().copied().fold(f32::INFINITY, f32::min);
            let bottom = sort_glyph.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            assert!(((top + bottom) * 0.5 - sort.y - 30.0).abs() <= 0.8, "Recents glyph moved but its target did not shrink");
            assert!(painted.iter().any(|&(x, y, col)| col == palette::accent()
                && (filter.x..filter.x + filter.w).contains(&x)
                && (filter.y..filter.y + filter.h).contains(&y)));
        });
        assert_hits_fit_without_overlap(&l, size, "roomier Pinned library");
        click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
        assert!(l.phone_profiles_mode.grid && l.library.filter == 1);
        assert!(shown(&l, size).contains(&ButtonId::SelectProfile(7)));
        assert_hits_fit_without_overlap(&l, size, "roomier Pinned grid");
    }
    crate::ui_theme::set_min_density(1.0);
}

#[test]
fn android_profiles_rhythm_leaves_short_library_and_dedicated_search_compact() {
    use super::super::desktop::LibraryList;
    let mut l = fixture();
    let view = [320,640];
    click_button(&mut l, view, ButtonId::OpenMods);
    with_ui(view, (-1.0,-1.0), |ui| {
        let mut hits = Vec::new();
        let profiles = l.backend.profiles();
        let list = LibraryList { phone: true, x: 12.0, top: 84.0, w: 296.0,
            bottom: 254.0, compact: false, filters: true, row_h: 77.0 };
        l.draw_library_list(&mut Canvas::Hit(ui), &mut hits, &profiles, list);
        let read = |id| hits.iter().find(|h| h.id == id).unwrap();
        assert_eq!(read(ButtonId::LibrarySort).y, 128.0);
        assert_eq!(read(ButtonId::SelectProfile(0)).y, 172.0);
    });
    l.test_android_profile_search = true;
    click_button(&mut l, view, ButtonId::ToggleProfileSearch);
    l.typed("fixture");
    with_ui(view, (-1.0,-1.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        assert!(!hits.iter().any(|h| matches!(h.id,ButtonId::FilterProfiles(_) | ButtonId::LibrarySort | ButtonId::ToggleProfilesGrid)));
        let field = hits.iter().find(|h| h.id == ButtonId::FocusProfileSearch).unwrap();
        assert_eq!((field.y, field.h), (32.0,44.0));
    });
}

#[test]
fn android_phone_library_rows_ignore_stale_cursor_without_losing_active_ink_or_tap() {
    use crate::{mobile_launcher::widgets::palette, ui_theme::color};
    let size = [411, 914];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::SelectProfile(1));
    assert!(l.escape());
    assert_eq!(l.backend.selected_profile(), "fixture-01");
    let hits = hit_rects(&l, size);
    let vanilla = hits.iter().find(|h| h.id == ButtonId::SelectProfile(0)).unwrap();
    let selected = hits.iter().find(|h| h.id == ButtonId::SelectProfile(1)).unwrap();
    assert_eq!(vanilla.h, super::super::phone_profiles::LIST_ROW);

    for row in [vanilla, selected] {
        with_ui(size, (row.x + row.w * 0.5, row.y + row.h * 0.5), |ui| {
            l.layout(&mut Canvas::Draw(ui));
            let k = ui.density / ui.batch.scale;
            assert!(!ui.batch.vertices.iter().any(|v| {
                let [x, y] = v.pos.map(|v| v / k);
                v.color == color::hex(0xffffff, 13)
                    && x > row.x + row.w * 0.5 && x <= row.x + row.w + 0.1
                    && y >= row.y && y <= row.y + row.h
            }));
            let active_ink = |left, right| ui.batch.vertices.iter().any(|v| {
                let [x, y] = v.pos.map(|v| v / k);
                v.color == palette::accent() && x > left && x < right
                    && y > selected.y + 8.0 && y < selected.y + selected.h - 8.0
            });
            assert!(active_ink(selected.x + 78.0, selected.x + 220.0), "name");
            assert!(active_ink(selected.x + selected.w - 20.0, selected.x + selected.w + 1.0), "check");
        });
    }
    click_button(&mut l, size, ButtonId::SelectProfile(0));
    assert!(l.profile_detail);
    assert_eq!(l.backend.selected_profile(), VANILLA);
}

#[test]
fn android_phone_library_press_flash_is_ordered_and_cancellable() {
    use std::time::{Duration, Instant};
    let size = [411, 914];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::OpenMods);
    let now = Instant::now();
    let start = |l: &mut MobileLauncher| {
        let hits = hit_rects(l, size);
        let row = hits.iter().find(|h| h.id == ButtonId::SelectProfile(1)).unwrap();
        with_ui(size, (row.x + 16.0, row.y + 16.0), |ui| l.start_android_profile_row_flash(ui, now))
    };
    assert_eq!(start(&mut l).as_deref(), Some("fixture-01"));
    assert_eq!(l.android_profile_row_flash_deadline(), Some(now + Duration::from_millis(85)));
    assert_eq!(l.backend.selected_profile(), VANILLA);
    assert!(l.stop_android_profile_row_flash());
    assert!(l.android_profile_row_flash_deadline().is_none());
    click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
    assert!(start(&mut l).is_none());
}

#[test]
fn android_phone_library_hold_opens_same_options_for_exact_owner_without_selecting() {
    use super::super::phone_detail::Command;
    let size = [411, 914];
    let mut l = fixture();
    l.test_android_add_sheet = true;
    click_button(&mut l, size, ButtonId::OpenMods);
    click_button(&mut l, size, ButtonId::FilterProfiles(2));
    click_button(&mut l, size, ButtonId::LibrarySort);
    click_button(&mut l, size, ButtonId::ChooseLibrarySort(LibraryOrder::Name));
    let hold = |l: &mut MobileLauncher, owner: &str| {
        let hits = hit_rects(l, size);
        let row = hits.iter().find(|h| h.id == ButtonId::SelectProfile(26)).unwrap();
        with_ui(size, (row.x + 16.0, row.y + 16.0), |ui| l.hold_android_profile_row(ui, owner))
    };
    let ink_before = account_route_vertices(&l, size);
    assert!(!hold(&mut l, "fixture-27"));
    assert!(l.library.menu.is_none());
    assert!(hold(&mut l, "fixture-26"));
    assert!(matches!(l.library.menu.as_ref(), Some(DesktopMenu::PhoneDetail(sheet))
        if sheet.profile_id == "fixture-26"));
    assert_eq!(l.route, Route::Mods);
    assert_eq!(l.backend.selected_profile(), VANILLA);
    assert!(!shown(&l, size).contains(&ButtonId::SelectProfile(26)));
    for action in [Command::Share, Command::AddContent, Command::Pin, Command::Name, Command::Cover, Command::Delete] {
        assert!(shown(&l, size).contains(&ButtonId::PhoneDetail(action)), "{action:?}");
    }
    assert!(l.escape());
    assert_eq!(account_route_vertices(&l, size), ink_before);
    assert_eq!(l.backend.selected_profile(), VANILLA);

    assert!(hold(&mut l, "fixture-26"));
    click_button(&mut l, size, ButtonId::PhoneDetail(Command::Delete));
    assert_eq!(l.confirm_remove_profile.as_ref().unwrap().0, "fixture-26");
    assert_eq!(l.backend.selected_profile(), VANILLA);
    click_button(&mut l, size, ButtonId::CancelRemoveProfile);
    assert!(l.backend.profiles().iter().any(|p| p.id == "fixture-26"));

    assert!(hold(&mut l, "fixture-26"));
    click_button(&mut l, size, ButtonId::PhoneDetail(Command::Name));
    assert_eq!(l.backend.selected_profile(), "fixture-26");
    assert!(l.profile_detail);
    assert!(l.android_profile_name_sheet_open());
    assert!(l.escape());
    assert!(l.escape());
    assert_eq!(l.route, Route::Mods);
    assert_eq!(l.library.filter, 2);
    assert_eq!(l.library.order, LibraryOrder::Name);
}
