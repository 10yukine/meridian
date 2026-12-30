//! Drive the real shell hit map with an offline, in-memory backend only.
use super::super::desktop_menu::{LibraryOrder, Menu};
use crate::mobile_launcher::{Place, Shortcut};
use super::*;

#[test]
fn player_account_hero_uses_gradient_without_stars_or_skyline() {
    use super::super::{artwork, desktop, desktop_player, shell::{CORNER, INSET}, widgets::{draw_avatar, palette}};
    let size = [1440, 900];
    let (left, top, w, hero, avatar) = (16.0, 64.0, 920.0, 320.0, 216.0);
    let mut head = [0u8; 8 * 8 * 4];
    for pixel in head.chunks_exact_mut(4) { pixel.copy_from_slice(&[96, 58, 35, 255]); }
    for scroll in [0.0, 80.0] {
        let expected = with_ui(size, AWAY, |p| {
            let seam = desktop::hero_gradient(p, left, top, w, hero, artwork::page_tint(&head), CORNER, palette::page(), scroll);
            desktop::fade(p, left, top + hero, w, 227.0, 0.0, seam, palette::page(), false);
            let (x, ay) = (left + INSET, top + hero - 24.0 - avatar);
            p.shadow(x, ay + 4.0, avatar, avatar, avatar * 0.5, 48.0, 128);
            draw_avatar(p, x, ay, avatar, Some(&head), "Fixture");
            p.batch.vertices.iter().map(|v| (v.pos.map(f32::to_bits), v.color)).collect::<Vec<_>>()
        });
        let actual = with_ui(size, AWAY, |p| {
            desktop_player::player_header(p, (left, top, w), (hero, avatar, 48.0), scroll, Some(&head),
                ("Player", "Fixture", "2 profiles"));
            p.batch.vertices.iter().map(|v| (v.pos.map(f32::to_bits), v.color)).collect::<Vec<_>>()
        });
        assert!(actual.len() > expected.len());
        assert_eq!(&actual[..expected.len()], expected.as_slice());
    }
}

fn fixture() -> MobileLauncher {
    // The sizes below are then what they say; without it a large window enlarges the page.
    crate::ui_theme::set_max_density(1.0);
    let mut backend = StubBackend {
        accounts: vec![Account::Offline {
            name: "Player".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    for (name, mods) in [("Zebra", 9), ("Alpine", 3), ("Azure", 4)] {
        let mut p = backend.profiles[0].clone();
        p.name = name.to_owned();
        p.id = name.to_lowercase();
        p.mods = mods;
        backend.profiles.push(p);
    }
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    l
}

#[test]
fn home_search_reversals_do_not_reconstruct_or_translate_the_previous_desktop_page() {
    let mut l = fixture();
    let size = [1280, 720];
    click_button(&mut l, size, ButtonId::GoHome);
    for _ in 0..3 {
        let previous = l.page_shown();
        click_button(&mut l, size, ButtonId::SearchLibrary);
        let search = l.page_shown();
        assert!(super::super::desktop::direct_navigation(true, previous, search));
        click_button(&mut l, size, ButtonId::GoHome);
        assert!(super::super::desktop::direct_navigation(true, search, l.page_shown()));
        assert!(!super::super::desktop::direct_navigation(false, search, l.page_shown()));
    }
}

#[test]
fn desktop_library_collapse_is_hover_or_keyboard_only_but_remains_reachable() {
    use super::super::{desktop, shell::{HEADER, RAIL}, widgets::palette};
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let size = [1440, 900];
    let toggle = ButtonId::ToggleLibrary;
    let max = ButtonId::Desktop(DesktopCommand::MaximizeLibrary);
    for maximized in [false, true] {
        let mut l = fixture();
        l.motion.on.set(false);
        l.library.collapsed = false;
        l.library.maximized = maximized;
        l.library.widths = [Some(382.0), Some(284.0)];
        let targets = |l: &MobileLauncher, cursor| with_ui(size, cursor, |ui| l.layout(&mut Canvas::Hit(ui)));
        let idle_hits = targets(&l, AWAY);
        let at = *idle_hits.iter().find(|h| h.id == toggle).unwrap();
        let maximize = *idle_hits.iter().find(|h| h.id == max).unwrap();
        assert!(l.library.layout.get().unwrap().library > RAIL);
        let row_hover = (at.x + 12.0, at.y + 180.0);
        let paints = |l: &MobileLauncher, cursor| with_ui(size, cursor, |ui| {
            l.draw(ui);
            let before = ui.batch.vertices.len();
            // Re-request the same icon raster on the exact paint atlas. Its
            // texture coordinates, geometry and ink must have been emitted.
            desktop::icon(ui, toggle, at.x + 16.0, HEADER + 34.0, 16.0, palette::value());
            let (frame, icon) = ui.batch.vertices.split_at(before);
            assert_eq!(icon.len(), 6);
            frame.chunks_exact(6).any(|quad| quad.iter().zip(icon).all(|(a, b)|
                a.pos.map(f32::to_bits) == b.pos.map(f32::to_bits) &&
                a.uv.map(f32::to_bits) == b.uv.map(f32::to_bits) && a.color == b.color))
        });
        assert!(!paints(&l, AWAY), "idle collapse glyph must not paint");
        assert!(paints(&l, row_hover), "hovering anywhere in Profiles reveals collapse");
        assert!(!paints(&l, AWAY), "leaving Profiles hides collapse again");
        let hovered_hits = targets(&l, row_hover);
        let other = hovered_hits.iter().find(|h| h.id == max).unwrap();
        assert_eq!((other.x, other.y, other.w, other.h), (maximize.x, maximize.y, maximize.w, maximize.h));
        assert_eq!(hovered_hits.iter().filter(|h| h.id == toggle).count(), 1);
        // Tab can reach the visually hidden control, which then paints and
        // keeps its actual pointer/keyboard hit target.
        with_ui(size, AWAY, |ui| {
            for _ in 0..100 {
                l.shortcut(Shortcut::Next(true), ui);
                if l.library.focus.is_some_and(|(id, _)| id == toggle) { break; }
            }
        });
        assert_eq!(l.library.focus, Some((toggle, 0)));
        assert!(paints(&l, AWAY), "keyboard focus reveals collapse");
        let key_point = with_ui(size, AWAY, |ui| l.focused_point(ui)).unwrap();
        assert!(at.contains(key_point));
        let hits = targets(&l, key_point);
        assert_eq!(hits.iter().rev().find(|h| h.contains(key_point)).unwrap().id, toggle);
        with_ui(size, key_point, |ui| { l.click(ui); });
        assert!(l.library.collapsed && !l.library.maximized);
        assert!(shown(&l, size).contains(&toggle), "collapsed rail keeps its expand affordance");
        click_button(&mut l, size, toggle);
        assert!(!l.library.collapsed, "pointer can reopen the rail");
        l.library.focus = None;
        assert!(!paints(&l, AWAY));
    }
}

#[test]
fn compact_create_feedback_has_no_idle_or_open_menu_tooltip() {
    use super::super::desktop::profile_create_feedback;
    assert_eq!(profile_create_feedback(false, false, false, false), (false, false, false));
    assert_eq!(profile_create_feedback(false, true, false, false), (true, true, true));
    assert_eq!(profile_create_feedback(false, false, true, false), (true, true, true));
    assert_eq!(profile_create_feedback(false, true, false, true), (true, true, false));
    assert_eq!(profile_create_feedback(true, false, false, false), (false, true, false));
    assert_eq!(profile_create_feedback(true, true, false, false), (true, true, false));
}

#[test]
fn compact_create_glyph_brightens_without_changing_its_target() {
    use super::super::{desktop, widgets::palette};
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let size = [1440, 900];
    let create = ButtonId::Desktop(DesktopCommand::Create);
    let glyph = ButtonId::Desktop(DesktopCommand::NewProfile);
    for collapsed in [false, true] {
        let mut l = fixture();
        l.motion.on.set(false);
        l.library.collapsed = collapsed;
        l.library.widths = [Some(280.0), Some(284.0)];
        let target = |l: &MobileLauncher, cursor| with_ui(size, cursor, |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            assert_eq!(hits.iter().filter(|h| h.id == create).count(), 1);
            *hits.iter().find(|h| h.id == create).unwrap()
        });
        let idle = target(&l, AWAY);
        assert_eq!((idle.w, idle.h), (35.0, 35.0));
        let center = (idle.x + idle.w * 0.5, idle.y + idle.h * 0.5);
        let at = target(&l, center);
        assert_eq!((at.x, at.y, at.w, at.h), (idle.x, idle.y, idle.w, idle.h));
        let paints = |l: &MobileLauncher, cursor, ink| with_ui(size, cursor, |ui| {
            l.draw(ui);
            let before = ui.batch.vertices.len();
            desktop::icon(ui, glyph, center.0, center.1, 16.0, ink);
            let (frame, expected) = ui.batch.vertices.split_at(before);
            assert_eq!(expected.len(), 6);
            frame.chunks_exact(6).any(|quad| quad.iter().zip(expected).all(|(a, b)|
                a.pos.map(f32::to_bits) == b.pos.map(f32::to_bits) &&
                a.uv.map(f32::to_bits) == b.uv.map(f32::to_bits) && a.color == b.color))
        });
        assert!(paints(&l, AWAY, palette::value()), "idle compact plus must stay muted");
        assert!(paints(&l, center, palette::text()), "hovered compact plus must brighten");
        assert!(!paints(&l, center, palette::value()), "hover must replace the muted glyph");
        l.library.focus = Some((create, 0));
        assert!(paints(&l, AWAY, palette::text()), "keyboard focus uses the same visual feedback");
        l.library.focus = None;
        assert!(paints(&l, AWAY, palette::value()), "leaving the control restores idle ink");
        click_button(&mut l, size, create);
        assert!(matches!(l.library.menu, Some(Menu::Create)), "Create still opens exactly the same menu");
    }
}

#[test]
fn desktop_library_width_transition_keeps_toggle_and_reverses_from_current_frame() {
    use super::super::shell::{HEADER, RAIL};
    use std::time::{Duration, Instant};
    let mut l = fixture();
    let size = [1440, 900];
    l.motion.on.set(true);
    l.library.collapsed = false;
    l.library.widths = [Some(382.0), Some(284.0)];
    let toggle = ButtonId::ToggleLibrary;
    let layout = |l: &MobileLauncher| with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
    layout(&l);
    let expanded = l.library.layout.get().unwrap();
    l.handle_button(toggle);
    assert!(l.library.collapsed);
    let (from, _) = l.library.width_slide.get().expect("initial close transition");
    assert!(l.animating(), "first frame must schedule before a draw has armed Motion::ease");
    assert_eq!(from.library, expanded.library);
    l.library.width_slide.set(Some((from, Instant::now() - Duration::from_millis(100))));
    let hits = layout(&l);
    let middle = l.library.layout.get().unwrap();
    assert!(middle.library > RAIL && middle.library < expanded.library);
    assert!(middle.page().0 < expanded.page().0);
    let target = *hits.iter().find(|h| h.id == toggle).unwrap();
    assert_eq!(hits.iter().filter(|h| h.id == toggle).count(), 1);
    assert!(target.x >= middle.left && target.x + target.w <= middle.left + middle.library);
    assert!(target.y >= HEADER);
    assert_eq!(middle.divider((middle.left + middle.library + 4.0, HEADER + 20.0)), Some(0));
    l.handle_button(toggle);
    assert!(!l.library.collapsed, "toggle reverses the requested state");
    let (reverse_from, _) = l.library.width_slide.get().unwrap();
    assert_eq!(reverse_from.library, middle.library, "never jump to the old endpoint");
    l.library.width_slide.set(Some((reverse_from, Instant::now() - Duration::from_millis(300))));
    assert!(l.animating(), "the exact endpoint still needs one more redraw");
    layout(&l);
    assert_eq!(l.library.layout.get().unwrap().library, expanded.library);
    assert!(l.library.width_slide.get().is_none(), "finished transition clears pending frame");
    l.handle_button(toggle);
    l.motion.on.set(false);
    layout(&l);
    assert_eq!(l.library.layout.get().unwrap().library, RAIL);
    assert!(l.library.width_slide.get().is_none(), "reduced motion snaps");
}

#[test]
fn maximizing_profiles_opens_cover_grid_and_can_restore_the_saved_sidebar() {
    let mut l = fixture();
    let size = [1440, 900];
    let max = ButtonId::Desktop(DesktopCommand::MaximizeLibrary);
    l.library.widths = [Some(382.0), Some(284.0)];
    click_button(&mut l, size, max);
    let cards = |l: &MobileLauncher| with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)))
        .into_iter().filter(|h| matches!(h.id, ButtonId::SelectProfile(_)) && h.y > 180.0 && h.y < 650.0)
        .collect::<Vec<_>>();
    let grid = cards(&l);
    assert!(grid.len() >= 2 && grid[0].y == grid[1].y && grid[0].x < grid[1].x);
    let full = l.library.layout.get().unwrap();
    assert!(full.library > 382.0 && full.detail == 0.0 && full.right == 284.0);
    click_button(&mut l, size, ButtonId::ToggleProfilesGrid);
    let rows = cards(&l);
    assert!(rows.len() >= 2 && rows[0].x == rows[1].x && rows[0].y < rows[1].y);
    click_button(&mut l, size, max);
    cards(&l);
    let restored = l.library.layout.get().unwrap();
    assert_eq!((restored.library, restored.right), (382.0, 284.0));
}

#[test]
fn downloading_has_a_central_stop_and_separate_details_without_switching_profiles() {
    let mut l = fixture();
    l.backend.start_setup();
    let size = [1280, 720];
    let stop = ButtonId::Desktop(DesktopCommand::StopDownload);
    // Use the actual rendered logical viewport, including fractional/odd widths.
    // Every stop target shares its exact center, while the independent details
    // target stays below it and previous/next remain disabled during preparation.
    for view in [[800, 600], [1280, 720], [1281, 721], [1440, 900], [1920, 1033]] {
        let (hits, midpoint) = with_ui(view, AWAY, |ui| {
            let midpoint = ui.w * 0.5;
            (l.layout(&mut Canvas::Hit(ui)), midpoint)
        });
        let center = hits.iter().find(|h| h.id == stop).unwrap();
        assert!((center.x + center.w * 0.5 - midpoint).abs() < 0.001, "{view:?}");
        assert_eq!((center.w, center.h), (36.0, 36.0));
        assert!(hits.iter().any(|h| h.id == ButtonId::ViewInstallScreen && h.y > center.y + center.h));
        assert!(!hits.iter().any(|h| matches!(h.id, ButtonId::Desktop(DesktopCommand::StepProfile(_)))));
    }
    click_button(&mut l, size, ButtonId::ViewInstallScreen);
    assert!(l.install_modal_open);
    shown(&l, size);
    assert!(l.library.layout.get().is_none());
    l.scroll(0.0, -300.0);
    assert!(l.library.preparation_scroll.get() > 0.0);
    click_button(&mut l, size, ButtonId::CloseInstallModal);
    assert!(!l.install_modal_open && matches!(l.backend.setup(), Setup::Running(_)));
    let selection = l.backend.selected_profile();
    l.handle_button(ButtonId::Desktop(DesktopCommand::StepProfile(true)));
    assert_eq!(l.backend.selected_profile(), selection);
    click_button(&mut l, size, stop);
    assert!(!matches!(l.backend.setup(), Setup::Running(_)));
    assert!(l.play_when_ready.is_none() && !l.install_modal_open);
    l.handle_button(stop);
    assert!(!l.install_modal_open);
}

#[test]
fn full_studio_restores_maximized_library_and_origin() {
    let mut l = fixture();
    let size = [1440, 900];
    l.library.widths = [Some(382.0), Some(284.0)];
    l.library.maximized = true;
    l.feed_scroll.set(32.0);
    l.navigate(ButtonId::Desktop(DesktopCommand::ExpandWardrobe));
    let hits = shown(&l, size);
    assert!(hits.contains(&ButtonId::Desktop(DesktopCommand::CloseStudio)));
    assert!(!hits.contains(&ButtonId::ToggleLibrary));
    assert!(l.library.layout.get().is_none() && l.panel_model.get().is_some());
    l.navigate(ButtonId::Desktop(DesktopCommand::CloseStudio));
    assert!(l.library.maximized && l.route == Route::Home);
    assert_eq!(l.library.widths, [Some(382.0), Some(284.0)]);
    assert_eq!(l.feed_scroll.get(), 32.0);
}

#[test]
fn only_one_profile_has_no_transport_step_targets() {
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline { name: "Player".into() }], active: Some(0),
        setup: Setup::Ready, ..StubBackend::default()
    }));
    l.set_desktop(true);
    for size in [[800, 600], [1440, 900]] {
        let hits = shown(&l, size);
        assert!(!hits.contains(&ButtonId::Desktop(DesktopCommand::StepProfile(true))));
        assert!(!hits.contains(&ButtonId::Desktop(DesktopCommand::StepProfile(false))));
    }
}

fn studio_two_saved_skins() -> MobileLauncher {
    let account = Account::Microsoft { name: "Fixture".into() };
    let mut backend = StubBackend { accounts: vec![account], active: Some(0),
        setup: Setup::Ready, ..StubBackend::default() };
    // Make slot 0 the current appearance; a later slot 3 click must change it.
    backend.save_skin_slot(3, vec![3], true);
    backend.save_skin_slot(0, vec![0], false);
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    l.handle_button(ButtonId::OpenSkins);
    l
}

fn visible_studio_slots(l: &MobileLauncher, size: [u32; 2]) -> Vec<usize> {
    shown(l, size).into_iter().filter_map(|id| match id { ButtonId::SkinSlot(i) => Some(i), _ => None }).collect()
}

#[test]
fn desktop_scrolled_skin_slot_and_sticky_restore_are_independently_clickable() {
    let close = ButtonId::Desktop(DesktopCommand::CloseStudio);
    let row_id = ButtonId::SkinSlot(1);
    for (size, density) in [([1280, 720], 1.0), ([1440, 900], 1.3)] {
        crate::ui_theme::set_min_density(density);
        crate::ui_theme::set_max_density(density);
        let owner = Account::Microsoft { name: "Fixture".into() };
        let mut backend = StubBackend { accounts: vec![owner.clone()], active: Some(0),
            setup: Setup::Ready, capes: (0..36).map(|i| Cape {
                id: format!("cape-{i}"), name: format!("Cape {i}"), url: None, active: false,
            }).collect(), ..StubBackend::default() };
        backend.save_skin_slot(1, vec![1], true);
        backend.save_skin_slot(0, vec![0], false);
        let mut l = MobileLauncher::new(Box::new(backend));
        l.set_desktop(true);
        let origin = l.route;
        l.handle_button(ButtonId::OpenSkins);
        let targets = |l: &MobileLauncher| with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
        let before = targets(&l);
        let restore = *before.iter().find(|h| h.id == close).unwrap();
        let row = *before.iter().find(|h| h.id == row_id).unwrap();
        // Force the actual saved row across the sticky target vertically.
        // Both viewports fit the inspector against the right side.
        assert!(row.x < restore.x && row.x + row.w > restore.x, "{size:?} @ {density}");
        let scroll = row.y - restore.y + 4.0;
        assert!(scroll > 0.0 && l.feed_limit.get() >= scroll);
        l.feed_scroll.set(scroll);
        assert_hits_fit_without_overlap(&l, size, "studio scrolled under restore");
        let after = targets(&l);
        let fixed = *after.iter().find(|h| h.id == close).unwrap();
        let exposed = *after.iter().find(|h| h.id == row_id).unwrap();
        assert_eq!((fixed.x, fixed.y, fixed.w, fixed.h), (restore.x, restore.y, restore.w, restore.h));
        assert!(exposed.w > row.w * 0.90 && exposed.x + exposed.w <= fixed.x);
        assert_eq!(after.iter().filter(|h| h.id == row_id).count(), 1);
        assert_eq!(after.iter().filter(|h| h.id == close).count(), 1);
        click_button(&mut l, size, row_id);
        assert_eq!(l.route, Route::Skins);
        assert_eq!(l.skin_slot, 1);
        assert!(l.backend.skin_slots(&owner)[1].as_ref().unwrap().worn);
        click_button(&mut l, size, close);
        assert_eq!(l.route, origin, "restore must not activate the row under it");
    }
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
}

#[test]
fn desktop_studio_idle_swap_paints_the_android_opposing_arrow_mask() {
    use super::super::widgets::{outline, palette};
    use crate::ui_theme::Shape;
    let id = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
    for (size, density) in [([1280, 720], 1.0), ([1440, 900], 1.3)] {
        crate::ui_theme::set_min_density(density);
        crate::ui_theme::set_max_density(density);
        let l = studio_two_saved_skins();
        l.motion.on.set(false);
        // Take the real studio's switch position, not a hard-coded pixel crop.
        let swap = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)))
            .into_iter().find(|hit| hit.id == id).unwrap();
        with_ui(size, AWAY, |ui| {
            l.draw(ui); // actual desktop fine-rendering pass, mouse away
            assert!(ui.fine.get());
            let before = ui.batch.vertices.len();
            // Independently request Android's actual opposing-arrow path from
            // the same raster atlas. Both the exact physical quad and mask UV
            // must have already been emitted in the real idle studio frame.
            let d = ui.density;
            let k = 23.0 / 24.0;
            let [x, y] = [swap.x + swap.w * 0.5, swap.y + swap.h * 0.5]
                .map(|mid| ((mid - 23.0 * 0.5) * d).round() / d);
            let shapes: Vec<_> = outline(
                "M4 8 H20 M16 4 L20 8 L16 12 M20 16 H4 M8 12 L4 16 L8 20", 3)
                .into_iter().map(|(points, closed)| Shape {
                    points: points.iter().map(|at| [x + at[0] * k, y + at[1] * k]).collect(),
                    closed, width: 2.0 * k,
                }).collect();
            assert_eq!(shapes.len(), 4);
            ui.mask(&shapes, palette::value());
            let (frame, reference) = ui.batch.vertices.split_at(before);
            assert_eq!(reference.len(), 6, "reference arrow mask must paint a quad");
            assert!(frame.chunks_exact(6).any(|quad| quad.iter().zip(reference).all(|(a, b)|
                a.pos.map(f32::to_bits) == b.pos.map(f32::to_bits) &&
                a.uv.map(f32::to_bits) == b.uv.map(f32::to_bits) &&
                a.color == b.color)), "idle swap glyph is invisible or not the Android mask: {size:?} @ {density}");
        });
    }
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
}

#[test]
fn studio_has_exact_three_slot_groups_without_duplicate_add_and_selects_saved_skin() {
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let mut l = studio_two_saved_skins();
    let size = [1440, 900];
    let swap = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
    let owner = l.backend.account().unwrap();
    let before = l.backend.skin_slots(&owner);
    for want in [vec![0, 1, 2], vec![3, 4, 5], vec![0, 1, 2], vec![3, 4, 5]] {
        assert_eq!(visible_studio_slots(&l, size), want);
        let hits = shown(&l, size);
        assert_eq!(hits.iter().filter(|&&id| id == swap).count(), 1);
        assert!(!hits.contains(&ButtonId::PickSkin)); // each empty row is its own exact picker
        assert_eq!(l.skin_slot, 0);
        assert_eq!(l.backend.skin_slots(&owner), before); // browsing is not equipping
        click_button(&mut l, size, swap);
    }
    click_button(&mut l, size, swap);
    assert_eq!(visible_studio_slots(&l, size), vec![3, 4, 5]);
    click_button(&mut l, size, ButtonId::SkinSlot(3));
    assert_eq!(l.skin_slot, 3);
    assert!(l.skin_slim);
    assert!(l.backend.skin_slots(&owner)[3].as_ref().unwrap().worn);
    // A local save is now pending: stale swap input cannot move the page.
    assert!(!shown(&l, size).contains(&swap));
    let anchor = l.library.studio_skin_anchor;
    l.handle_button(swap);
    assert_eq!(l.library.studio_skin_anchor, anchor);
    assert_eq!(l.skin_slot, 3);
}

#[test]
fn studio_slot_rows_and_hero_do_not_move_with_zero_one_two_three_or_six_skins() {
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let size = [1440, 900];
    let mut reference = None;
    for count in [0, 1, 2, 3, 6] {
        let owner = Account::Microsoft { name: "Fixed slots".into() };
        let mut backend = StubBackend { accounts: vec![owner.clone()], active: Some(0),
            setup: Setup::Ready, ..StubBackend::default() };
        for i in (0..count).rev() { backend.save_skin_slot(i, vec![i as u8], i % 2 == 1); }
        let mut l = MobileLauncher::new(Box::new(backend));
        l.set_desktop(true);
        l.handle_button(ButtonId::OpenSkins);
        for page in 0..2 {
            let hits = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
            assert_eq!(visible_studio_slots(&l, size), (page * 3..page * 3 + 3).collect::<Vec<_>>());
            let geometry = hits.iter().filter(|h| matches!(h.id, ButtonId::SkinSlot(_) | ButtonId::SkinArms(_) | ButtonId::EditSkin | ButtonId::ResetSkinView | ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles)))
                .map(|h| (h.x, h.y, h.w, h.h)).collect::<Vec<_>>();
            let signature = (geometry, l.panel_model.get());
            if let Some(reference) = &reference { assert_eq!(&signature, reference, "count={count}, page={page}"); }
            else { reference = Some(signature); }
            assert_eq!(hits.iter().filter(|h| h.id == ButtonId::PickSkin).count(), usize::from(count == 6));
            assert_eq!(l.backend.skin_slots(&owner).iter().flatten().count(), count);
            assert_hits_fit_without_overlap(&l, size, "fixed skin groups");
            if page == 0 { click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles)); }
        }
    }
}

#[test]
fn responsive_studio_keeps_every_exact_slot_reachable_at_real_dpi() {
    for (size, density) in [([800, 600], 1.0), ([1040, 700], 1.0), ([1200, 760], 1.0), ([1280, 720], 1.0), ([1440, 900], 1.3), ([1920, 1033], 1.5)] {
        crate::ui_theme::set_min_density(density);
        crate::ui_theme::set_max_density(density);
        let mut l = studio_two_saved_skins();
        let swap = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
        let owner = l.backend.account().unwrap();
        let saved = l.backend.skin_slots(&owner);
        let _ = visible_studio_slots(&l, size);
        let rows = l.library.studio_skin_rows.get();
        let mut seen = Vec::new();
        for page in 0..SKIN_SLOTS / rows {
            let ids = visible_studio_slots(&l, size);
            assert_eq!(ids.len(), rows, "{size:?} @ {density}");
            assert_eq!(ids, (page * rows..page * rows + rows).collect::<Vec<_>>());
            assert_eq!(l.skin_slot, 0);
            assert_eq!(l.backend.skin_slots(&owner), saved);
            seen.extend(ids);
            assert_hits_fit_without_overlap(&l, size, "responsive skin group");
            assert_eq!(shown(&l, size).into_iter().filter(|&id| id == swap).count(), 1);
            click_button(&mut l, size, swap);
        }
        assert_eq!(seen, (0..SKIN_SLOTS).collect::<Vec<_>>(), "{size:?}");
        assert_eq!(visible_studio_slots(&l, size)[0], 0);
        assert_eq!(l.skin_slot, 0);
    }
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    // Resize while browsing the last group: the next swap must wrap to the
    // first visible group, rather than acting on a stale page ordinal.
    let mut l = studio_two_saved_skins();
    let swap = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
    assert_eq!(visible_studio_slots(&l, [800, 600]), vec![0, 1]);
    click_button(&mut l, [800, 600], swap);
    click_button(&mut l, [800, 600], swap);
    assert_eq!(visible_studio_slots(&l, [800, 600]), vec![4, 5]);
    assert_eq!(visible_studio_slots(&l, [1440, 900]), vec![3, 4, 5]);
    click_button(&mut l, [1440, 900], swap);
    assert_eq!(visible_studio_slots(&l, [1440, 900]), vec![0, 1, 2]);
}

#[test]
fn studio_emerald_paints_its_own_surface_hues_and_restores_violet() {
    use super::super::desktop_skins::studio_color;
    use crate::ui_theme::color;
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let size = [1440, 900];
    let mut l = studio_two_saved_skins();
    l.motion.on.set(false);
    let cursor = point(&l, size, ButtonId::SkinSlot(1));
    let paint = |l: &MobileLauncher| with_ui(size, cursor, |ui| {
        l.draw(ui);
        ui.batch.vertices.iter().map(|v| (v.pos.map(f32::to_bits), v.color)).collect::<Vec<_>>()
    });
    paint(&l); // warm the actual atlas before comparing complete vertex geometry
    let violet = paint(&l);
    l.handle_button(ButtonId::SelectTheme(1));
    let emerald = paint(&l);
    assert!(violet.len() == emerald.len());
    // The actual card, selected row, hovered row, inactive tile and their
    // edges all need to change at the SAME geometry, not merely the accent icon.
    for original in [0x24212a, 0x3a3441, 0x362d43, 0x2d2934, 0x2b2832, 0x3a3541] {
        let old = color::hex(original, 255);
        let new = studio_color(1, original);
        assert_ne!(old, new);
        assert!(violet.iter().zip(&emerald).any(|(a, b)| a.0 == b.0 && a.1 == old && b.1 == new), "missing actual surface {original:06x}");
    }
    l.handle_button(ButtonId::SelectTheme(0));
    assert!(paint(&l) == violet, "returning to default must restore exact painted studio geometry and colours");
}

#[test]
fn studio_reset_and_edit_are_below_inspector_in_that_order_and_clickable() {
    for (size, density) in [([800, 600], 1.0), ([1040, 700], 1.0), ([1200, 760], 1.0), ([1440, 900], 1.3), ([1920, 1033], 1.5)] {
        crate::ui_theme::set_min_density(density);
        crate::ui_theme::set_max_density(density);
        let mut l = studio_two_saved_skins();
        l.motion.on.set(false);
        let hits = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
        let hit = |id| hits.iter().find(|h| h.id == id).unwrap();
        let reset = hit(ButtonId::ResetSkinView);
        let edit = hit(ButtonId::EditSkin);
        let classic = hit(ButtonId::SkinArms(false));
        let slim = hit(ButtonId::SkinArms(true));
        let (x, y, w, h) = l.panel_model.get().unwrap();
        assert!(reset.x >= x + w && reset.x >= classic.x && edit.x + edit.w <= slim.x + slim.w + 0.01, "{size:?} @ {density}");
        assert_eq!(reset.y, edit.y);
        assert!(reset.x + reset.w + 11.9 <= edit.x && reset.h == 32.0 && edit.h == 32.0);
        assert!(((reset.x + edit.x + edit.w) * 0.5 - (classic.x + slim.x + slim.w) * 0.5).abs() <= 1.0);
        assert!(hits.iter().filter(|h| matches!(h.id, ButtonId::SkinSlot(_))).all(|slot| slot.y + slot.h < reset.y));
        assert_hits_fit_without_overlap(&l, size, "studio inspector actions");
        let before = l.skin_yaw;
        l.drag_from((x + w * 0.5, y + h * 0.5));
        l.scroll(75.0, 0.0);
        assert_ne!(l.skin_yaw, before);
        click_button(&mut l, size, ButtonId::ResetSkinView);
        assert_eq!((l.skin_yaw, l.skin_pitch), (-0.44, 0.15));
        click_button(&mut l, size, ButtonId::EditSkin);
        assert!(l.wardrobe_open);
        click_button(&mut l, size, ButtonId::CloseWardrobe);
        assert_eq!(l.route, Route::Skins);
    }
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
}

#[test]
fn empty_studio_row_cancel_and_accept_write_the_exact_slot_not_first_empty() {
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let owner = Account::Microsoft { name: "Exact picker".into() };
    let mut backend = StubBackend { accounts: vec![owner.clone()], active: Some(0),
        setup: Setup::Ready, ..StubBackend::default() };
    backend.save_skin_slot(3, vec![3], true);
    backend.save_skin_slot(0, vec![0], false);
    let skins = backend.skins.clone();
    { let mut state = skins.lock().unwrap(); state.status = SkinUpload::Done; state.uploads.clear(); }
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    l.handle_button(ButtonId::OpenSkins);
    let size = [1440, 900];
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles));
    assert_eq!(visible_studio_slots(&l, size), vec![3, 4, 5]);
    let before = l.backend.skin_slots(&owner);
    assert_eq!(click_button(&mut l, size, ButtonId::SkinSlot(5)), Some(Action::PickSkin));
    assert_eq!(l.desktop_skin_picker, Some((Some(owner.clone()), 5, false)));
    assert_eq!(l.skin_slot, 0);
    let swap = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
    let anchor = l.library.studio_skin_anchor;
    assert!(!shown(&l, size).contains(&swap));
    l.handle_button(swap);
    assert_eq!(l.library.studio_skin_anchor, anchor);
    assert_eq!(l.desktop_skin_picker, Some((Some(owner.clone()), 5, false)));
    skins.lock().unwrap().desktop_picked = Some(Ok(None));
    l.poll();
    assert_eq!(l.skin_slot, 0);
    assert_eq!(l.backend.skin_slots(&owner), before);
    assert!(skins.lock().unwrap().uploads.is_empty());
    assert!(l.desktop_skin_picker.is_none());
    assert!(shown(&l, size).contains(&swap));
    assert_eq!(visible_studio_slots(&l, size), vec![3, 4, 5]);

    assert_eq!(click_button(&mut l, size, ButtonId::SkinSlot(4)), Some(Action::PickSkin));
    assert_eq!(l.desktop_skin_picker, Some((Some(owner.clone()), 4, false)));
    // Resizing before the asynchronous result must not retarget it.
    assert_eq!(visible_studio_slots(&l, [800, 600]), vec![2, 3]);
    skins.lock().unwrap().desktop_picked = Some(Ok(Some(PickedSkin {
        png: vec![42], face: [42; 8 * 8 * 4], skin: vec![42; 64 * 64 * 4].into(),
    })));
    l.poll();
    assert_eq!(l.skin_slot, 4);
    let after = l.backend.skin_slots(&owner);
    assert_eq!(after[4].as_ref().unwrap().png, vec![42]);
    assert!(after[4].as_ref().unwrap().worn);
    assert!(!after[0].as_ref().unwrap().worn);
    for i in [0, 3] { assert_eq!(after[i].as_ref().unwrap().png, before[i].as_ref().unwrap().png); }
    for i in [1, 2, 5] { assert!(after[i].is_none()); }
    assert_eq!(skins.lock().unwrap().uploads, vec![(vec![42], false)]);
    assert_eq!(skins.lock().unwrap().sync_requests, 0);
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    assert_eq!(visible_studio_slots(&l, [800, 600]), vec![4, 5]);
    assert_eq!(visible_studio_slots(&l, size), vec![3, 4, 5]);
    assert!(shown(&l, size).contains(&swap));
    click_button(&mut l, size, swap);
    assert_eq!(visible_studio_slots(&l, size), vec![0, 1, 2]);
    assert_eq!(l.skin_slot, 4); // browse after completion, not select
    assert_eq!(l.backend.skin_slots(&owner), after);
}

#[test]
fn full_studio_replace_uses_selected_slot_and_preserves_other_five() {
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let owner = Account::Microsoft { name: "Full picker".into() };
    let mut backend = StubBackend { accounts: vec![owner.clone()], active: Some(0),
        setup: Setup::Ready, ..StubBackend::default() };
    for i in (0..SKIN_SLOTS).rev() { backend.save_skin_slot(i, vec![i as u8], i % 2 == 1); }
    let skins = backend.skins.clone();
    { let mut state = skins.lock().unwrap(); state.status = SkinUpload::Done; state.uploads.clear(); }
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    l.handle_button(ButtonId::OpenSkins);
    let size = [1440, 900];
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles));
    click_button(&mut l, size, ButtonId::SkinSlot(5));
    skins.lock().unwrap().status = SkinUpload::Done;
    l.poll();
    let before = l.backend.skin_slots(&owner);
    assert_eq!(l.skin_slot, 5);
    assert_eq!(click_button(&mut l, size, ButtonId::PickSkin), Some(Action::PickSkin));
    assert_eq!(l.desktop_skin_picker, Some((Some(owner.clone()), 5, true)));
    skins.lock().unwrap().desktop_picked = Some(Ok(Some(PickedSkin {
        png: vec![52], face: [52; 8 * 8 * 4], skin: vec![52; 64 * 64 * 4].into(),
    })));
    l.poll();
    let after = l.backend.skin_slots(&owner);
    for i in 0..5 { assert_eq!(after[i], before[i]); }
    assert_eq!(after[5].as_ref().unwrap().png, vec![52]);
    assert!(after[5].as_ref().unwrap().worn && after[5].as_ref().unwrap().slim);
    assert_eq!(skins.lock().unwrap().sync_requests, 0);
}

#[test]
fn studio_swap_is_not_a_target_for_external_skin_accounts_or_other_pages() {
    let mut l = MobileLauncher::new(Box::new(StubBackend { accounts: vec![Account::Ely { name: "External".into() }],
        active: Some(0), setup: Setup::Ready, ..StubBackend::default() }));
    l.set_desktop(true);
    let size = [1440, 900];
    l.handle_button(ButtonId::OpenSkins);
    let swap = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
    assert!(!shown(&l, size).contains(&swap));
    let anchor = l.library.studio_skin_anchor;
    l.handle_button(swap);
    assert_eq!(l.library.studio_skin_anchor, anchor);
    l.handle_button(ButtonId::GoHome);
    assert!(!shown(&l, size).contains(&swap));
    l.handle_button(swap);
    assert_eq!(l.library.studio_skin_anchor, anchor);
}

#[test]
fn compact_studio_pages_all_six_real_skins_while_capes_stay_in_collection() {
    let mut backend = StubBackend { accounts: vec![Account::Microsoft { name: "Fixture".into() }],
        active: Some(0), setup: Setup::Ready,
        capes: vec![Cape { id: "cape".into(), name: "Owned cape".into(), url: None, active: true }],
        ..StubBackend::default() };
    for i in 0..SKIN_SLOTS { backend.save_skin_slot(i, vec![i as u8], false); }
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    l.handle_button(ButtonId::OpenSkins);
    let size = [800, 600];
    let swap = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
    let initial = visible_studio_slots(&l, size);
    let rows = l.library.studio_skin_rows.get();
    let mut seen = Vec::new();
    for _ in 0..SKIN_SLOTS / rows {
        seen.extend(visible_studio_slots(&l, size));
        assert!(shown(&l, size).contains(&swap));
        click_button(&mut l, size, swap);
    }
    assert_eq!(visible_studio_slots(&l, size), initial);
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen, (0..SKIN_SLOTS).collect::<Vec<_>>());
    l.scroll(0.0, -1000.0);
    assert!(shown(&l, size).contains(&ButtonId::UseCape(Some(0))));
}

fn point(l: &MobileLauncher, size: [u32; 2], id: ButtonId) -> (f32, f32) {
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let h = hits
            .iter()
            .find(|h| h.id == id)
            .unwrap_or_else(|| panic!("missing {id:?}"));
        (h.x + h.w * 0.5, h.y + h.h * 0.5)
    })
}

/// The sidebar's profiles; the bar at the bottom also leads to the active one.
fn rows(l: &MobileLauncher, size: [u32; 2]) -> Vec<usize> {
    // The list itself: not Home's shortcuts beside it and not the bar below.
    with_ui(size, (0.0, 0.0), |ui| {
        let bar = ui.h * 0.8;
        l.layout(&mut Canvas::Hit(ui)).into_iter().filter(move |hit| hit.x < 200.0 && hit.y < bar).collect::<Vec<_>>()
    })
    .into_iter()
    .filter_map(|hit| match hit.id {
        ButtonId::SelectProfile(i) => Some(i),
        _ => None,
    })
    .collect()
}

#[test]
fn installed_popovers_swallow_background_hits_and_picker_cancel_returns_in_place() {
    for size in [[1024, 576], [1366, 800], [1440, 900], [1920, 1080]] {
        let mut l = fixture();
        click_button(&mut l, size, ButtonId::SelectProfile(1));
        let selected = l.backend.selected_profile();
        let search = point(&l, size, ButtonId::SearchInstalled);
        click_button(&mut l, size, ButtonId::SortContents);
        assert_hits_fit_without_overlap(&l, size, "installed sort menu");
        assert!(l.panel_model.get().is_none() && l.library.layout.get().is_none());
        l.search_shortcut();
        assert!(l.installed_sort_open && !l.browsing);
        assert!(with_ui(size, search, |ui| l.click(ui)).is_none());
        assert!(!l.installed_sort_open && l.installed_search.is_none());
        assert_eq!(l.route, Route::Home);
        assert_eq!(l.backend.selected_profile(), selected);
        click_button(&mut l, size, ButtonId::SortContents);
        click_button(
            &mut l,
            size,
            ButtonId::SetInstalledOrder(InstalledOrder::Name),
        );
        assert_eq!(l.installed_order, InstalledOrder::Name);
        assert!(!l.installed_sort_open);

        click_button(
            &mut l,
            size,
            ButtonId::SelectProfileContent(ProfileContent::Imported),
        );
        let account = point(&l, size, ButtonId::Desktop(DesktopCommand::Account));
        click_button(&mut l, size, ButtonId::OpenInstalledImport);
        assert_hits_fit_without_overlap(&l, size, "import file chooser");
        assert!(l.panel_model.get().is_none() && l.library.layout.get().is_none());
        l.search_shortcut();
        assert!(l.installed_import_open && !l.browsing);
        assert!(with_ui(size, account, |ui| l.click(ui)).is_none());
        assert!(!l.installed_import_open && l.library.menu.is_none());
        assert_eq!(l.route, Route::Home);
        assert_eq!(l.backend.selected_profile(), selected);
        click_button(&mut l, size, ButtonId::OpenInstalledImport);
        assert!(matches!(
            click_button(&mut l, size, ButtonId::ImportFile(ImportKind::Mod)),
            Some(Action::ImportFile(ImportKind::Mod))
        ));
        assert!(l.file_busy && !l.installed_import_open);
        l.file_transfer_finished(None);
        assert!(!l.file_busy && l.installed_import_open);
        assert_eq!(l.profile_content, ProfileContent::Imported);
        assert_eq!(l.backend.selected_profile(), selected);
        click_button(&mut l, size, ButtonId::CloseInstalledImport);
        assert!(!l.installed_import_open && !l.desktop_feed);
        assert_eq!(l.route, Route::Home);
    }
}

#[test]
fn log_search_and_wheel_are_modal_from_settings_and_escape_closes_one_layer() {
    let size = [1366, 800];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Player".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        log: (0..100)
            .map(|i| format!("[{i}] [main/INFO]: line {i}"))
            .collect(),
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::OpenLog);
    assert_hits_fit_without_overlap(&l, size, "settings game log");
    let before = l.settings_scroll;
    l.wheel((670.0, 440.0), 35.0);
    assert!(l.log_scroll > 0.0);
    assert_eq!(l.settings_scroll, before);
    click_button(&mut l, size, ButtonId::FocusLogSearch);
    assert!(l.wants_text());
    l.typed("line 9\n");
    assert_eq!(l.log_query, "line 9");
    assert!(!l.wants_text());
    assert!(l.escape());
    assert!(l.log_open && !l.log_search_open && l.log_query.is_empty());
    assert!(l.escape());
    assert_eq!(l.route, Route::Settings);
    assert!(!l.log_open);
}

#[test]
fn header_sign_out_cancel_returns_to_accounts_then_restores_the_origin() {
    let mut l = fixture();
    let size = [1366, 800];
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Account));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SignOut));
    assert_hits_fit_without_overlap(&l, size, "sign out from header");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Dismiss));
    assert_eq!(l.route, Route::AccountSwitcher);
    assert_eq!(l.backend.accounts().len(), 1);
    l.search_shortcut();
    assert_eq!(l.route, Route::AccountSwitcher);
    assert!(!l.browsing);
    click_button(&mut l, size, ButtonId::SettingsBack);
    assert_eq!(l.route, Route::Settings);
}

#[test]
fn account_menu_consumes_outside_clicks_keeps_routes_and_requires_confirmation() {
    use DesktopCommand::*;
    for size in [[1024, 576], [1366, 800], [1440, 900], [1920, 1080]] {
        let mut l = fixture();
        click_button(&mut l, size, ButtonId::Desktop(Account));
        let ids = shown(&l, size);
        for id in [
            ButtonId::Desktop(Profile),
            ButtonId::OpenAccountSwitcher,
            ButtonId::OpenHealthModal,
            ButtonId::OpenLog,
            ButtonId::OpenSettings,
            ButtonId::Desktop(Discord),
            ButtonId::OpenSourceCode,
            ButtonId::Desktop(SignOut),
        ] {
            assert!(ids.contains(&id), "{id:?} missing at {size:?}");
        }
        assert!(!ids.contains(&ButtonId::PlaySelected));
        assert_hits_fit_without_overlap(&l, size, "desktop account menu");
        assert!(with_ui(size, (2.0, 2.0), |ui| l.click(ui)).is_none());
        assert!(l.library.menu.is_none());
        assert_eq!(l.route, Route::Home);
        click_button(&mut l, size, ButtonId::Desktop(Account));
        click_button(&mut l, size, ButtonId::Desktop(Profile));
        assert!(l.library.profile_overview);
        assert_hits_fit_without_overlap(&l, size, "desktop profile");
        click_button(&mut l, size, ButtonId::EditSkin);
        assert!(l.wardrobe_open && l.library.profile_overview);
        assert!(l.escape());
        assert!(l.library.profile_overview && !l.wardrobe_open);
        click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
        assert_hits_fit_without_overlap(&l, size, "accounts modal");
        click_button(&mut l, size, ButtonId::RemoveAccount(0));
        assert_eq!(l.backend.accounts().len(), 1);
        assert_hits_fit_without_overlap(&l, size, "sign out confirmation");
        assert!(l.escape());
        assert_eq!(l.route, Route::AccountSwitcher);
        click_button(&mut l, size, ButtonId::SettingsBack);
        assert_eq!(l.route, Route::Skins);
        click_button(&mut l, size, ButtonId::Desktop(Account));
        click_button(&mut l, size, ButtonId::Desktop(SignOut));
        assert_eq!(l.backend.accounts().len(), 1);
        click_button(&mut l, size, ButtonId::Desktop(ConfirmSignOut));
        assert!(l.backend.accounts().is_empty());
    }
}

#[test]
fn play_is_out_of_reach_only_while_it_waits() {
    let size = [1200, 760];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::SelectProfile(1));
    let play = |l: &MobileLauncher| {
        with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)))
            .into_iter()
            .filter(|hit| matches!(hit.id, ButtonId::PlaySelected | ButtonId::InstallSelected))
            .count()
    };
    let ready = play(&l);
    assert!(ready > 0);
    let files = crate::launcher_backend::i18n::tr("Finishing game files…");
    l.note(files);
    assert_eq!(play(&l), 0, "the click would be lost");
    l.drop_note(files);
    assert_eq!(play(&l), ready);
}

#[test]
fn profile_search_never_navigates_and_all_three_orders_keep_pins_first() {
    let size = [1440, 900];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    assert!(l.wants_text());
    l.typed("aZ");
    assert_eq!(rows(&l, size), vec![3]);
    assert!(!l.browsing && l.route == Route::Home);
    l.backspace();
    assert_eq!(rows(&l, size), vec![0, 1, 2, 3]);
    l.typed("lp");
    assert_eq!(rows(&l, size), vec![2]);
    click_button(&mut l, size, ButtonId::SelectProfile(2));
    assert!(!l.wants_text() && l.library.query.is_empty());
    // The pin shows on the row under the mouse; here it isn't over one.
    l.handle_button(ButtonId::PinProfile(0));
    for (order, expected) in [
        (LibraryOrder::Name, vec![0, 2, 3, 1]),
        (LibraryOrder::ModCount, vec![0, 1, 3, 2]),
        (LibraryOrder::Recents, vec![0, 1, 2, 3]),
    ] {
        click_button(&mut l, size, ButtonId::LibrarySort);
        assert_hits_fit_without_overlap(&l, size, "profile sort");
        click_button(&mut l, size, ButtonId::ChooseLibrarySort(order));
        assert_eq!(rows(&l, size), expected);
    }
    l.set_game_running(Some(std::time::Instant::now()));
    l.set_game_running(None);
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Detail));
    assert_eq!(rows(&l, size), vec![0, 2, 1, 3]);
}

#[test]
fn menu_create_cancel_edit_and_delete_target_only_the_chosen_profile() {
    let size = [1366, 800];
    let mut l = fixture();
    let button = |cmd| ButtonId::Desktop(cmd);
    click_button(&mut l, size, button(DesktopCommand::Create));
    click_button(&mut l, size, button(DesktopCommand::NewProfile));
    l.typed("Unsaved");
    assert_hits_fit_without_overlap(&l, size, "new profile");
    assert_eq!(l.backend.profiles().len(), 4);
    assert!(l.escape());
    assert_eq!(l.backend.profiles().len(), 4);
    click_button(&mut l, size, button(DesktopCommand::Create));
    click_button(&mut l, size, button(DesktopCommand::NewProfile));
    l.typed("New pack\n");
    assert_eq!(l.backend.profiles().len(), 5);
    assert!(l.library.menu.is_none());
    assert_eq!(l.route, Route::Home);
    shown(&l, size);
    let model = l.panel_model.get().unwrap();
    assert!(!with_ui(size, (model.0 + 5.0, model.1 + 5.0), |ui| l
        .desktop_profile_context(ui)));
    let zebra = point(&l, size, ButtonId::SelectProfile(1));
    assert!(with_ui(size, zebra, |ui| l.desktop_profile_context(ui)));
    assert_eq!(l.backend.selected_profile(), "zebra");
    assert_hits_fit_without_overlap(&l, size, "modded profile menu");
    click_button(&mut l, size, button(DesktopCommand::EditProfile));
    l.typed(" II\n");
    assert_eq!(l.backend.profiles()[1].name, "Zebra II");
    click_button(&mut l, size, button(DesktopCommand::ProfileOptions));
    click_button(&mut l, size, ButtonId::DeleteTabProfile);
    assert_eq!(l.confirm_remove_profile.as_ref().unwrap().0, "zebra");
    assert_eq!(l.backend.profiles().len(), 5);
    click_button(&mut l, size, ButtonId::CancelRemoveProfile);
    assert_eq!(l.backend.profiles().len(), 5);
}

fn synthetic_profile_cover_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&[
            241, 23, 30, 255, 2, 189, 44, 255, 10, 20, 255, 255, 80, 90, 100, 255,
        ]).unwrap();
    }
    bytes
}

#[test]
fn desktop_create_cover_uses_direct_picker_stages_only_until_create_and_keeps_premades() {
    use crate::launcher_backend::profile_art::{self, Choice, PICKED_FILE};
    let size = [1366, 800];
    let mut l = fixture();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    l.pack_root = Some(root.to_path_buf());
    let button = ButtonId::Desktop;
    let open = |l: &mut MobileLauncher| {
        click_button(l, size, button(DesktopCommand::Create));
        click_button(l, size, button(DesktopCommand::NewProfile));
        assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { id: None, draft_cover: None, .. })));
    };
    let pick = |l: &mut MobileLauncher| {
        assert_eq!(click_button(l, size, button(DesktopCommand::FormCover)), Some(Action::PickProfileIcon));
        assert!(l.desktop_form_cover_picking() && l.icon_editor.is_none());
        assert!(!shown(l, size).contains(&button(DesktopCommand::SaveProfile)));
        l.handle_button(button(DesktopCommand::SaveProfile)); // stale action cannot create
        assert!(l.escape() && l.desktop_form_cover_picking());
    };
    let bytes = synthetic_profile_cover_png();
    let expected = profile_art::decode(&bytes).unwrap();
    let receive = |l: &mut MobileLauncher| {
        std::fs::write(root.join(PICKED_FILE), &bytes).unwrap();
        assert!(l.poll_icon());
        assert!(!l.desktop_form_cover_picking());
        assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { draft_cover: Some(art), .. }) if art.key == expected.key));
    };
    open(&mut l);
    l.typed("Cancelled draft");
    pick(&mut l);
    receive(&mut l);
    assert!(!root.join("profile-art").exists());
    assert_eq!(l.backend.profiles().len(), 4);
    assert!(l.escape());
    assert!(!root.join("profile-art").exists());
    assert_eq!(l.backend.profiles().len(), 4);
    assert!(!root.join(PICKED_FILE).exists());

    open(&mut l);
    pick(&mut l);
    std::fs::write(root.join(format!("{PICKED_FILE}.cancelled")), b"").unwrap();
    assert!(l.poll_icon());
    assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { draft_cover: None, error: None, .. })));
    l.typed("Premade");
    click_button(&mut l, size, button(DesktopCommand::SaveProfile));
    let premade = l.backend.selected_profile();
    assert_eq!(profile_art::read_choice(root, &premade), Choice::for_profile(&premade));
    assert!(!root.join("profile-art").exists());
    assert_eq!(l.backend.profiles().len(), 5);

    open(&mut l);
    pick(&mut l);
    receive(&mut l);
    pick(&mut l);
    std::fs::write(root.join(format!("{PICKED_FILE}.cancelled")), b"").unwrap();
    assert!(l.poll_icon());
    assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { draft_cover: Some(art), .. }) if art.key == expected.key));
    pick(&mut l);
    std::fs::write(root.join(PICKED_FILE), b"not an image").unwrap();
    assert!(l.poll_icon());
    assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { draft_cover: Some(art), error: Some(_), .. }) if art.key == expected.key));
    pick(&mut l);
    std::fs::write(root.join(format!("{PICKED_FILE}.error")), b"Image must be no larger than 2 MiB.").unwrap();
    assert!(l.poll_icon());
    assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { draft_cover: Some(art), error: Some(_), .. }) if art.key == expected.key));
    click_button(&mut l, size, button(DesktopCommand::SaveProfile)); // missing name
    assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { draft_cover: Some(art), error: Some(_), .. }) if art.key == expected.key));
    assert!(!root.join("profile-art").exists());
    l.typed("Uploaded");
    click_button(&mut l, size, button(DesktopCommand::SaveProfile));
    let saved = l.backend.selected_profile();
    assert_ne!(saved, premade);
    let choice = profile_art::read_choice(root, &saved);
    assert_eq!(choice.builtin, None);
    assert_eq!(choice.custom.as_deref(), Some(expected.key.as_str()));
    assert_eq!(profile_art::load_custom(root, &saved, &expected.key).unwrap().rgba, expected.rgba);
    assert_eq!(profile_art::read_choice(root, &premade), Choice::for_profile(&premade));
    assert_eq!(l.backend.profiles().len(), 6);
    assert!(l.library.menu.is_none());
}

#[test]
fn desktop_builtin_vanilla_edit_locks_name_but_cover_and_share_are_available() {
    use crate::launcher_backend::profile_art::{self, PICKED_FILE};
    let size = [1366, 800];
    let scratch = tempfile::tempdir().unwrap();
    let mut l = fixture();
    l.pack_root = Some(scratch.path().to_path_buf());
    l.backend.select_profile(VANILLA).unwrap();
    let original = l.backend.profiles().into_iter().find(|p| p.id == VANILLA).unwrap();
    l.handle_button(ButtonId::Desktop(DesktopCommand::Detail));
    let button = ButtonId::Desktop;
    click_button(&mut l, size, button(DesktopCommand::ProfileOptions));
    let menu = shown(&l, size);
    assert!(menu.contains(&button(DesktopCommand::EditProfile)));
    assert!(menu.contains(&button(DesktopCommand::ShareProfile)));
    assert!(!menu.contains(&button(DesktopCommand::NewProfile)));
    assert!(!menu.contains(&ButtonId::DeleteTabProfile));
    click_button(&mut l, size, button(DesktopCommand::EditProfile));
    let form = shown(&l, size);
    assert!(form.contains(&button(DesktopCommand::FormCover)));
    assert!(!form.contains(&button(DesktopCommand::FocusName)));
    assert!(!form.contains(&button(DesktopCommand::FormVanilla(false))));
    l.handle_button(button(DesktopCommand::FocusName)); // stale focus
    l.typed("Should not rename");
    l.backspace();
    assert!(!l.wants_text());
    assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { id: Some(owner), name, .. })
        if owner == VANILLA && name == &original.name));
    assert_hits_fit_without_overlap(&l, size, "locked Vanilla form");
    click_button(&mut l, size, button(DesktopCommand::FormCover));
    assert!(l.icon_editor.is_some());
    assert_eq!(click_button(&mut l, size, ButtonId::UploadIcon), Some(Action::PickProfileIcon));
    let bytes = synthetic_profile_cover_png();
    std::fs::write(scratch.path().join(PICKED_FILE), &bytes).unwrap();
    assert!(l.poll_icon());
    click_button(&mut l, size, ButtonId::SaveIcon);
    l.poll(); // restore the still-locked form from the artwork editor
    assert!(matches!(&l.library.menu, Some(Menu::ProfileForm { id: Some(owner), .. }) if owner == VANILLA));
    click_button(&mut l, size, button(DesktopCommand::SaveProfile));
    let after = l.backend.profiles().into_iter().find(|p| p.id == VANILLA).unwrap();
    assert_eq!((after.id, after.name, after.game), (original.id, original.name, original.game));
    let choice = profile_art::read_choice(scratch.path(), VANILLA);
    assert_eq!(choice.custom.as_deref(), Some(profile_art::decode(&bytes).unwrap().key.as_str()));
    assert_eq!(l.backend.profiles().len(), 4);

    // The modded menu also offers the actual shared Share command.
    click_button(&mut l, size, ButtonId::SelectProfile(1));
    click_button(&mut l, size, button(DesktopCommand::ProfileOptions));
    let menu = shown(&l, size);
    assert!(menu.contains(&button(DesktopCommand::ShareProfile)));
    assert!(menu.contains(&button(DesktopCommand::EditProfile)));
    assert!(menu.contains(&ButtonId::DeleteTabProfile));
}

#[test]
fn first_run_preview_rotates_but_never_becomes_a_skin_slot() {
    use super::super::{desktop::preview_mannequin, widgets::skin_quads};
    let model = preview_mannequin();
    assert!(std::ptr::eq(model, preview_mannequin()));
    let front = skin_quads(model, false, 0.0, 0.0, None);
    let back = skin_quads(model, false, std::f32::consts::PI, 0.0, None);
    assert!(!front.is_empty() && !back.is_empty());
    let color = |q: &([[f32; 2]; 4], f32, u32)| q.2;
    let mut front_colors = front.iter().map(color).collect::<Vec<_>>();
    let mut back_colors = back.iter().map(color).collect::<Vec<_>>();
    front_colors.sort_unstable();
    back_colors.sort_unstable();
    assert_ne!(
        front_colors, back_colors,
        "front and back need visible orientation cues"
    );
    for size in [[1024, 576], [1366, 800], [1440, 900], [1920, 1080]] {
        let mut l = fixture();
        let account = l.backend.account().unwrap();
        assert!(l.backend.player_skin(&account).is_none());
        let ids = shown(&l, size);
        assert!(!ids.iter().any(|id| matches!(id, ButtonId::CycleSkin(_))));
        let (x, y, w, h) = l.panel_model.get().unwrap();
        let original = l.skin_yaw;
        l.drag_from((x + w * 0.5, y + h * 0.5));
        l.scroll(75.0, 43.0);
        assert_ne!(l.skin_yaw, original);
        click_button(&mut l, size, ButtonId::EditSkin);
        let ids = shown(&l, size);
        assert!(ids.contains(&ButtonId::PickSkin));
        assert!(!ids.contains(&ButtonId::UseSkin));
        assert!(!ids.iter().any(|id| matches!(id, ButtonId::CycleSkin(_))));
        assert_hits_fit_without_overlap(&l, size, "first-run preview");
        click_button(&mut l, size, ButtonId::SkinArms(true));
        assert!(!shown(&l, size).contains(&ButtonId::UseSkin));
        click_button(&mut l, size, ButtonId::ResetSkinView);
        assert_eq!((l.skin_yaw, l.skin_pitch), (-0.44, 0.15));
        click_button(&mut l, size, ButtonId::CloseWardrobe);
        assert!(l.backend.skin_slots(&account).iter().all(Option::is_none));
        assert!(l.skin_pick.is_none() && !l.skin_uploading);
        assert_eq!(l.route, Route::Home);
    }
}

#[test]
fn wardrobe_autosaves_local_choices_without_syncing_until_play() {
    let owner = Account::Microsoft { name: "Local appearance".into() };
    let other = Account::Offline { name: "Different player".into() };
    let mut backend = StubBackend {
        accounts: vec![owner.clone(), other.clone()],
        active: Some(0), setup: Setup::Ready,
        capes: vec![Cape { id: "cape".into(), name: "Cape".into(), url: None, active: false }],
        ..StubBackend::default()
    };
    backend.save_skin_slot(3, vec![3], false);
    backend.save_skin_slot(0, vec![0], false);
    let skins = backend.skins.clone();
    {
        let mut state = skins.lock().unwrap();
        state.status = SkinUpload::Done;
        state.uploads.clear();
    }
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    let size = [1280, 720];
    let png = |n| Some(Ok(Some(PickedSkin { png: vec![n], face: [n; 8 * 8 * 4], skin: vec![n; 64 * 64 * 4].into() })));
    let finish = |l: &mut MobileLauncher| {
        skins.lock().unwrap().status = SkinUpload::Done;
        l.poll();
    };
    click_button(&mut l, size, ButtonId::OpenSkins);
    click_button(&mut l, size, ButtonId::EditSkin);
    assert!(!shown(&l, size).contains(&ButtonId::UseSkin), "no manual save for worn skin");
    assert_eq!(click_button(&mut l, size, ButtonId::PickSkin), Some(Action::PickSkin));
    skins.lock().unwrap().desktop_picked = Some(Ok(None));
    l.poll();
    assert!(l.desktop_skin_picker.is_none());
    assert!(skins.lock().unwrap().uploads.is_empty());

    assert_eq!(click_button(&mut l, size, ButtonId::PickSkin), Some(Action::PickSkin));
    skins.lock().unwrap().desktop_picked = png(8);
    l.poll();
    assert_eq!(l.backend.skin_slots(&owner)[0].as_ref().unwrap().png, vec![8]);
    assert!(l.skin_uploading);
    l.handle_button(ButtonId::CloseWardrobe);
    assert!(l.wardrobe_open, "Done cannot lose an in-flight import");
    finish(&mut l);
    assert!(!shown(&l, size).contains(&ButtonId::UseSkin));
    click_button(&mut l, size, ButtonId::SkinArms(true));
    finish(&mut l);
    assert!(l.backend.skin_slots(&owner)[0].as_ref().unwrap().slim);

    click_button(&mut l, size, ButtonId::CycleSkin(true));
    assert_eq!(l.skin_slot, 3);
    assert!(l.backend.skin_slots(&owner)[0].as_ref().unwrap().worn, "preview only");
    click_button(&mut l, size, ButtonId::SkinArms(true));
    let slots = l.backend.skin_slots(&owner);
    assert!(slots[0].as_ref().unwrap().worn && slots[3].as_ref().unwrap().slim);
    assert_eq!(skins.lock().unwrap().uploads.len(), 2, "unworn model edit must not equip");
    click_button(&mut l, size, ButtonId::UseSkin);
    finish(&mut l);
    assert!(l.backend.skin_slots(&owner)[3].as_ref().unwrap().worn);
    click_button(&mut l, size, ButtonId::UseCape(Some(0)));
    assert!(matches!(l.backend.capes(), CapeState::Ready(capes) if capes[0].active));
    click_button(&mut l, size, ButtonId::CloseWardrobe);
    click_button(&mut l, size, ButtonId::EditSkin);
    assert_eq!(l.skin_slot, 3);
    assert!(l.skin_slim);

    // The stub has stored the slot even though the local appearance record failed.
    assert_eq!(click_button(&mut l, size, ButtonId::PickSkin), Some(Action::PickSkin));
    skins.lock().unwrap().desktop_picked = png(9);
    l.poll();
    skins.lock().unwrap().status = SkinUpload::Failed("Disk is full.".into());
    l.poll();
    assert!(l.skin_retry && l.skin_pick.is_some());
    assert!(l.escape() && l.wardrobe_open, "failed local save must not silently disappear");
    click_button(&mut l, size, ButtonId::UseSkin);
    assert_eq!(skins.lock().unwrap().uploads.last(), Some(&(vec![9], true)));
    finish(&mut l);
    click_button(&mut l, size, ButtonId::CloseWardrobe);
    assert_eq!(l.backend.skin_slots(&owner)[3].as_ref().unwrap().png, vec![9]);
    assert_eq!(skins.lock().unwrap().sync_requests, 0);
    l.start_play_appearance_sync();
    assert_eq!(skins.lock().unwrap().sync_requests, 1, "only the Play gate starts account sync");

    // Cancelled empty-slot selection doesn't move the preview or equip anything.
    assert_eq!(click_button(&mut l, size, ButtonId::SkinSlot(1)), Some(Action::PickSkin));
    skins.lock().unwrap().desktop_picked = Some(Ok(None));
    l.poll();
    assert_eq!(l.skin_slot, 3);
    assert!(l.backend.skin_slots(&owner)[1].is_none());
    click_button(&mut l, size, ButtonId::EditSkin);
    assert_eq!(click_button(&mut l, size, ButtonId::PickSkin), Some(Action::PickSkin));
    click_button(&mut l, size, ButtonId::CloseWardrobe);
    l.backend.switch_account(1).unwrap();
    l.sync_skin_account();
    let writes = skins.lock().unwrap().uploads.len();
    skins.lock().unwrap().desktop_picked = png(10);
    l.poll();
    assert_eq!(skins.lock().unwrap().uploads.len(), writes);
    assert!(l.backend.skin_slots(&other).iter().all(Option::is_none));
}

#[test]
fn model_keyboard_requires_focus_and_expand_preserves_the_current_page() {
    let mut l = fixture();
    let size = [1024, 576];
    assert!(!l.rotate_focused_preview(true));
    shown(&l, size);
    let (x, y, w, h) = l.panel_model.get().unwrap();
    l.drag_from((x + w * 0.5, y + h * 0.5));
    l.scroll(75.0, 43.0);
    assert!((l.skin_yaw - 0.91).abs() < 0.0001 && (l.skin_pitch - 0.58).abs() < 0.0001);
    assert!(l.rotate_focused_preview(false));
    assert!((l.skin_yaw - 0.66).abs() < 0.0001);
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    assert!(!l.rotate_focused_preview(true));
    l.typed("V");
    assert_eq!(l.library.query, "V");
    assert!(l.escape());
    click_button(
        &mut l,
        size,
        ButtonId::Desktop(DesktopCommand::ExpandWardrobe),
    );
    assert!(!l.wardrobe_open && l.route == Route::Skins);
    shown(&l, size);
    assert!(l.library.layout.get().is_none());
    assert!(l.escape());
    assert!(!l.wardrobe_open && l.route == Route::Home && !l.desktop_feed);
    let site = click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Website));
    assert_eq!(site, Some(Action::OpenUrl("https://playmeridian.dev/".into())));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::News));
    assert_hits_fit_without_overlap(&l, size, "news menu");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Release));
    assert!(matches!(l.library.menu, Some(Menu::Release)));
    assert!(l.escape());
}

#[test]
fn phone_active_profile_menu_keeps_selection_and_rename_survives_the_keyboard() {
    for full in [[390, 844], [844, 390], [856, 384]] {
        let mut l = fixture();
        l.set_desktop(false);
        l.handle_button(ButtonId::SelectProfile(1));
        let old = l.backend.selected_profile();
        let start = (l.route, l.profile_content, l.profile_detail);
        l.library.menu_anchor = (full[0] as f32 - 24.0, 60.0);
        l.handle_button(ButtonId::ProfileOptions);
        assert_hits_fit_without_overlap(&l, full, "phone selected profile menu");
        assert_eq!(l.backend.selected_profile(), old);
        click_button(&mut l, full, ButtonId::Desktop(DesktopCommand::EditProfile));
        assert!(l.wants_text());
        for keyboard in [[390, 304], [844, 190], [856, 142], [856, 98]] {
            assert_hits_fit_without_overlap(&l, keyboard, "phone selected profile edit");
        }
        l.typed(" 2\n");
        assert_eq!(l.backend.profiles()[1].name, "Zebra 2");
        assert_eq!(l.backend.selected_profile(), old);
        assert_eq!((l.route, l.profile_content, l.profile_detail), start);
        l.handle_button(ButtonId::ProfileOptions);
        click_button(&mut l, full, ButtonId::DeleteTabProfile);
        assert_eq!(l.confirm_remove_profile.as_ref().unwrap().0, old);
        click_button(&mut l, full, ButtonId::CancelRemoveProfile);
        assert_eq!(l.backend.profiles().len(), 4);
    }
}

const AWAY: (f32, f32) = (-1.0, -1.0);

#[test]
fn tab_goes_round_every_control_and_back() {
    let size = [1200, 760];
    let mut l = fixture();
    let mut seen = Vec::new();
    with_ui(size, AWAY, |ui| {
        while seen.len() < 500 {
            l.shortcut(Shortcut::Next(true), ui);
            let focus = l.library.focus.expect("Tab chooses a control");
            if seen.contains(&focus) {
                break;
            }
            seen.push(focus);
        }
        assert_eq!(l.library.focus, seen.first().copied(), "it starts again");
        l.shortcut(Shortcut::Next(false), ui);
        assert_eq!(l.library.focus, seen.last().copied(), "Shift goes the other way");
    });
    for id in [
        ButtonId::GoHome,
        ButtonId::OpenSettings,
        ButtonId::SelectProfile(2),
        ButtonId::Desktop(DesktopCommand::Create),
    ] {
        assert!(seen.iter().any(|focus| focus.0 == id), "{id:?} can't be reached with Tab");
    }
}

#[test]
fn the_ringed_control_is_what_a_key_presses() {
    let size = [1200, 760];
    let mut l = fixture();
    with_ui(size, AWAY, |ui| {
        while l.library.focus.is_none_or(|focus| focus.0 != ButtonId::SelectProfile(2)) {
            l.shortcut(Shortcut::Next(true), ui);
        }
    });
    let at = with_ui(size, AWAY, |ui| l.focused_point(ui)).expect("a point to press");
    let hits = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
    assert_eq!(hits.iter().rev().find(|hit| hit.contains(at)).unwrap().id, ButtonId::SelectProfile(2));
}

#[test]
fn home_has_the_announcement_on_top_until_it_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let open = || {
        let mut l = fixture();
        l.set_desktop(false);
        l.prefs_dir = Some(dir.path().to_owned());
        l.set_desktop(true);
        l
    };
    for (size, room) in [([1440, 900], 200.0), ([1024, 768], 180.0), ([800, 600], 250.0)] {
        let filters = |l: &MobileLauncher| point(l, size, ButtonId::FeedFilter(None)).1;
        let mut l = open();
        l.library.news_read = false;
        let before = filters(&l);
        let news = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui))).into_iter().find(|h| h.id == ButtonId::ReleaseNotes).unwrap();
        assert!(news.y + news.h < before, "{size:?}");
        click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::CloseNews));
        assert!(filters(&l) < before - room, "{size:?}");
        assert!(open().library.news_read);
    }
}

#[test]
fn compact_wardrobe_reserves_a_whole_announcement_without_squeezing_controls() {
    for (size, expected) in [([819, 460], false), ([1024, 576], true), ([1280, 720], true)] {
        let mut l = fixture();
        l.motion.on.set(false);
        l.desktop_feed = false;
        l.library.news_read = false;
        let draw = |l: &MobileLauncher| with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
        let hits = draw(&l);
        let layout = l.library.layout.get().unwrap();
        let (_, sy, _, sh) = l.panel_model.get().unwrap();
        let edit = hits.iter().find(|h| h.id == ButtonId::EditSkin && h.x >= layout.right_x()).unwrap();
        assert!(sh >= 132.0 && edit.y >= sy + sh + 16.0, "{size:?}");
        let news = hits.iter().find(|h| h.id == ButtonId::ReleaseNotes);
        assert_eq!(news.is_some(), expected, "{size:?}");
        if let Some(news) = news {
            assert!(news.x >= layout.right_x() + 16.0 && news.h >= 72.0, "{size:?}");
            assert!(news.y >= edit.y + edit.h + 44.0, "{size:?}");
            assert!(news.y + news.h <= super::super::shell::HEADER + layout.height - 12.0 + 0.01, "{size:?}");
        }
        if expected {
            // Unread Home has the hero instead. Dismissing it restores the sidebar
            // card, without duplicating news or sacrificing the model/controls.
            l.handle_button(ButtonId::GoHome);
            let hits = draw(&l);
            let right = l.library.layout.get().unwrap().right_x();
            let news: Vec<_> = hits.iter().filter(|h| h.id == ButtonId::ReleaseNotes).collect();
            assert_eq!(news.len(), 1, "{size:?}");
            assert!(news[0].x < right);
            l.handle_button(ButtonId::Desktop(DesktopCommand::CloseNews));
            let hits = draw(&l);
            assert!(hits.iter().any(|h| h.id == ButtonId::ReleaseNotes && h.x >= right), "{size:?}");
        }
    }

    // Normal Microsoft account with an owned cape: the same compact height must
    // prioritize the actionable wardrobe rows when a whole announcement won't fit.
    let size = [1024, 576];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Microsoft { name: "Compact player".into() }],
        active: Some(0), setup: Setup::Ready,
        capes: vec![Cape { id: "cape".into(), name: "Owned cape".into(), url: None, active: true }],
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    l.motion.on.set(false);
    l.handle_button(ButtonId::OpenSkins);
    let hits = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
    assert!(l.library.layout.get().is_none());
    let (_, sy, _, sh) = l.panel_model.get().unwrap();
    let edit = hits.iter().find(|h| h.id == ButtonId::EditSkin).unwrap();
    let arms = hits.iter().find(|h| h.id == ButtonId::SkinArms(false)).unwrap();
    assert!(sh >= 132.0 && edit.y >= sy + sh && arms.x > 500.0);
    l.scroll(0.0, -2000.0);
    assert!(shown(&l, size).contains(&ButtonId::UseCape(Some(0))));
    assert_hits_fit_without_overlap(&l, size, "compact Microsoft wardrobe with cape");
}

#[test]
fn the_bar_steps_through_the_profiles_and_stop_replaces_play() {
    let size = [1200, 760];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::GoHome);
    let step = |l: &mut MobileLauncher, next| {
        click_button(l, size, ButtonId::Desktop(DesktopCommand::StepProfile(next)));
        l.backend.selected_profile()
    };
    let first = l.backend.selected_profile();
    let second = step(&mut l, true);
    assert!(second != first && l.desktop_feed && l.route == Route::Home);
    assert_eq!(step(&mut l, false), first);
    // Its button closes the panel on the right and opens it again.
    let panel = |l: &mut MobileLauncher| {
        for _ in 0..2 {
            let hits = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
            let bar = hits.iter().find(|hit| hit.id == ButtonId::ToggleWardrobe && hit.y > 672.0).expect("the panel's button");
            let open = !l.library.hidden;
            with_ui(size, (bar.x + 16.0, bar.y + 16.0), |ui| l.click(ui));
            assert_eq!(l.library.hidden, open);
        }
    };
    panel(&mut l);

    let stops = |l: &MobileLauncher| {
        with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui))).iter().filter(|hit| hit.id == ButtonId::StopGame).count()
    };
    click_button(&mut l, size, ButtonId::SelectProfile(0));
    l.set_game_running(Some(std::time::Instant::now()));
    assert_eq!(stops(&l), 2, "the bar and the profile's page");
    panel(&mut l);
    click_button(&mut l, size, ButtonId::SelectProfile(1));
    assert_eq!(stops(&l), 1, "another profile's page keeps Play");
    click_button(&mut l, size, ButtonId::SelectProfile(0));
    click_button(&mut l, size, ButtonId::StopGame);
    assert!(l.stop_sent && stops(&l) == 0);
}

#[test]
fn a_running_game_leaves_the_menus_the_search_and_the_panels_as_they_are() {
    use DesktopCommand::{Account, News, ProfileOptions, StepProfile};
    let size = [1200, 760];
    let playing = |on: bool| {
        let mut l = fixture();
        click_button(&mut l, size, ButtonId::SelectProfile(1));
        l.set_game_running(on.then(std::time::Instant::now));
        l
    };
    for id in [ButtonId::Desktop(Account), ButtonId::Desktop(News), ButtonId::LibrarySort, ButtonId::SortContents, ButtonId::SearchLibrary] {
        let ids = |on| {
            let mut l = playing(on);
            click_button(&mut l, size, id);
            shown(&l, size)
        };
        let beside_a_game = ids(true);
        for wanted in ids(false) {
            let waits = matches!(wanted, ButtonId::PlaySelected | ButtonId::InstallSelected | ButtonId::Desktop(StepProfile(_)));
            assert!(waits || beside_a_game.contains(&wanted), "{id:?} without {wanted:?}");
        }
    }
    // The figure turns, and the list gets wider.
    let mut l = playing(true);
    shown(&l, size);
    let (x, y, w, h) = l.panel_model.get().unwrap();
    let (yaw, shell) = (l.skin_yaw, l.library.layout.get().unwrap());
    l.drag_from((x + w * 0.5, y + h * 0.5));
    l.scroll(40.0, 0.0);
    assert!(l.skin_yaw > yaw);
    l.drag_from((shell.left + shell.library + 4.0, 300.0));
    l.scroll(40.0, 0.0);
    shown(&l, size);
    assert!(l.library.layout.get().unwrap().library > shell.library);
    // What changes the game's files waits, and the bar says so.
    for id in [ButtonId::Desktop(ProfileOptions), ButtonId::Desktop(DesktopCommand::Create)] {
        l.held_by_game = None;
        click_button(&mut l, size, id);
        assert!(l.library.menu.is_none() && l.held_by_game.is_some(), "{id:?}");
    }
}

const PAGES: [fn(&mut MobileLauncher); 6] = [
    |l| drop(l.handle_button(ButtonId::GoHome)),
    |l| drop(l.handle_button(ButtonId::SelectProfile(1))),
    |l| { l.handle_button(ButtonId::SearchLibrary); l.typed("er"); },
    |l| drop(l.handle_button(ButtonId::Desktop(DesktopCommand::Profile))),
    |l| drop(l.handle_button(ButtonId::OpenSkins)),
    |l| drop(l.handle_button(ButtonId::OpenSettings)),
];

#[test]
fn the_accounts_window_leaves_the_page_behind_it_as_it_is() {
    for (reach, size) in PAGES.into_iter().flat_map(|reach| [(reach, [1200, 760]), (reach, [800, 600])]) {
        let mut l = fixture();
        l.motion.on.set(false);
        reach(&mut l);
        l.mod_search_focused = false; // a click on the account also closes the suggestions
        let page = |l: &MobileLauncher| with_ui(size, AWAY, |ui| {
            l.draw(ui);
            let end = match ui.batch.blur_at as usize { 0 => ui.batch.vertices.len(), under => under };
            ui.batch.vertices[..end].iter().map(|v| (v.pos.map(f32::to_bits), v.color)).collect::<Vec<_>>()
        });
        page(&l); // makes room for all of its pictures
        let before = page(&l);
        l.handle_button(ButtonId::OpenAccountSwitcher);
        assert_eq!(l.route, Route::AccountSwitcher);
        let after = page(&l);
        let first = after.iter().zip(&before).position(|(a, b)| a != b);
        let show = |v: &([u32; 2], u32)| (v.0.map(f32::from_bits), v.1);
        assert!(after == before, "{:?} {size:?}: {} corners instead of {}, first {first:?} {:?}", l.account_origin, after.len(), before.len(),
            first.map(|i| (show(&after[i]), show(&before[i]))));
    }
}

#[test]
fn the_accounts_window_keeps_the_studio_swap_visible_but_not_interactive() {
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
    let swap = ButtonId::Desktop(DesktopCommand::SwitchSkinProfiles);
    for size in [[1200, 760], [800, 600]] {
        let mut l = studio_two_saved_skins();
        l.motion.on.set(false);
        assert!(l.can_switch_studio_slots());
        let initial = l.library.studio_skin_anchor;
        assert!(shown(&l, size).contains(&swap));
        l.handle_button(ButtonId::OpenAccountSwitcher);
        assert_eq!(l.route, Route::AccountSwitcher);
        assert!(!l.can_switch_studio_slots());
        assert!(!shown(&l, size).contains(&swap));
        l.handle_button(swap); // A stale dispatched command cannot change the backdrop.
        assert_eq!(l.library.studio_skin_anchor, initial);
        assert_eq!(l.route, Route::AccountSwitcher);
        click_button(&mut l, size, ButtonId::SettingsBack);
        assert_eq!(l.route, Route::Skins);
        assert!(shown(&l, size).contains(&swap));
        click_button(&mut l, size, swap);
        assert_ne!(l.library.studio_skin_anchor, initial);
    }
}

#[test]
fn another_profile_from_the_bar_leaves_the_page_as_it_is() {
    let size = [1200, 760];
    for reach in PAGES {
        let mut l = fixture();
        reach(&mut l);
        let page = |l: &MobileLauncher| (l.desktop_page(), l.mod_search_query.clone(), l.profile_content);
        let (before, first) = (page(&l), l.backend.selected_profile());
        click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::StepProfile(true)));
        assert_ne!(l.backend.selected_profile(), first, "{before:?}");
        assert_eq!(page(&l), before);
    }
    // Add content goes on for the profile that is active now.
    let mut l = fixture();
    l.handle_button(ButtonId::SelectProfile(1));
    l.open_add_panel(ProfileContent::Packs, true);
    l.typed("er");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::StepProfile(true)));
    l.poll_add_panel();
    let sheet = l.library.add.as_ref().expect("Add content stays open");
    assert_eq!((&sheet.profile_id, sheet.query.as_str()), (&l.backend.selected_profile(), "er"));
}

#[test]
fn the_bar_says_what_went_wrong_instead_of_ready() {
    let bar = |setup: Setup, state: ProfileState| {
        let mut p = StubBackend::default().profiles[0].clone();
        (p.id, p.state) = ("work".into(), state);
        let mut l = fixture();
        l.backend = Box::new(StubBackend { setup: setup.clone(), ..StubBackend::default() });
        l.bar_status(&setup, Some(&p))
    };
    let lost = || Setup::Failed { stage: Stage::Download, error: "The connection was lost.".into() };
    assert_eq!(bar(Setup::Ready, ProfileState::Installed), "Ready");
    assert_eq!(bar(Setup::Ready, ProfileState::Available), "Not installed");
    assert_eq!(bar(Setup::Needed, ProfileState::Available), "Not installed");
    assert_eq!(bar(lost(), ProfileState::Available), "The connection was lost.");
    assert_eq!(bar(Setup::Ready, ProfileState::Failed("No room left.".into())), "No room left.");
}

#[test]
fn a_photo_of_the_players_own_colours_its_page() {
    use crate::launcher_backend::profile_art::{Art, Choice, save_custom, write_choice};
    let dir = tempfile::tempdir().unwrap();
    let mut l = fixture();
    l.pack_root = Some(dir.path().to_owned());
    let mut tint = |rgba: [u8; 4]| {
        let art = Art { width: 64, height: 64, rgba: rgba.repeat(64 * 64), key: String::new() };
        let custom = Some(save_custom(dir.path(), "zebra", &art).unwrap());
        write_choice(dir.path(), "zebra", &Choice { builtin: None, custom, ..Choice::default() }).unwrap();
        l.artwork = Default::default();
        l.cover_tint("zebra").to_le_bytes()
    };
    let (red, blue) = (tint([200, 40, 40, 255]), tint([40, 40, 200, 255]));
    assert!(red[0] > 2 * red[2] && blue[2] > 2 * blue[0], "{red:?} {blue:?}");
}

#[test]
fn a_scroll_bar_shows_under_the_mouse_and_moves_its_page() {
    let size = [1200, 760];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::GoHome);
    let bars = |l: &MobileLauncher, at| {
        with_ui(size, at, |ui| l.layout(&mut Canvas::Hit(ui)))
            .into_iter()
            .filter(|hit| hit.id == ButtonId::Desktop(DesktopCommand::ScrollBar))
            .collect::<Vec<_>>()
    };
    assert!(bars(&l, AWAY).is_empty());
    let bar = bars(&l, (600.0, 500.0)).pop().expect("Home is longer than this window");
    let at = (bar.x + bar.w - 4.0, bar.y + bar.h * 0.5);
    assert!(l.draggable(at) && !l.draggable((600.0, 500.0)));
    assert!(l.hold_scroll_bar(at));
    l.drag_scroll_bar(1, 5000.0);
    let limit = l.feed_limit.get();
    assert!(limit > 0.0);
    assert_eq!(l.feed_scroll.get(), limit);
    l.drag_scroll_bar(1, -5000.0);
    assert_eq!(l.feed_scroll.get(), 0.0);
}

#[test]
fn the_window_and_its_panels_come_back_as_they_were_left() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place { x: -40, y: 25, w: 1312, h: 799, full: true };
    let mut l = fixture();
    l.prefs_dir = Some(dir.path().to_owned());
    l.library.widths = [Some(333.0), None];
    (l.library.collapsed, l.library.hidden) = (true, true);
    l.keep_window(Some(place));
    let mut next = fixture();
    next.prefs_dir = Some(dir.path().to_owned());
    next.load_window();
    assert_eq!(next.library.widths, [Some(333.0), None]);
    assert!(next.library.collapsed && next.library.hidden);
    assert_eq!(next.window_place(), Some(place));

    let screen = || [(0, 0, 1920, 1080)].into_iter();
    assert!(place.reachable(screen()));
    assert!(!Place { x: 1930, ..place }.reachable(screen()), "that screen is gone");
}

#[test]
fn the_search_lists_profiles_under_its_field_and_opens_one() {
    let size = [1200, 760];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::SearchLibrary);
    l.typed("zeb");
    assert!(l.search_drops());
    let hits = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui)));
    let row = hits.iter().rfind(|hit| hit.id == ButtonId::SelectProfile(1)).expect("the match is listed");
    let at = (row.x + row.w * 0.5, row.y + row.h * 0.5);
    assert_eq!(hits.iter().rev().find(|hit| hit.contains(at)).unwrap().id, row.id, "nothing covers it");
    l.navigate(row.id);
    assert_eq!(l.backend.selected_profile(), "zebra");
    assert!(!l.search_drops());
    assert_eq!(l.route, Route::Home);
}

/// Microsoft refuses a link that holds the code, so it is copied for its plain page.
#[test]
fn the_sign_in_card_copies_the_code_and_asks_for_one_each_time_it_opens() {
    let mut l = MobileLauncher::new(Box::new(StubBackend { accounts: Vec::new(), active: None, ..StubBackend::default() }));
    l.set_desktop(true);
    l.poll();
    assert_eq!(l.backend.sign_in(), SignIn::Idle, "only the real program asks by itself");
    let dir = std::env::temp_dir().join(format!("meridian-sign-in-{}", std::process::id()));
    l.prefs_dir = Some(dir);
    l.poll();
    let SignIn::Code { url, code } = l.backend.sign_in() else { panic!("no code") };
    let size = [1200, 760];
    let opened = click_button(&mut l, size, ButtonId::OpenBrowserUrl);
    assert_eq!(opened, Some(Action::OpenSignIn { url, code }));
    assert!(l.code_copied);
    click_button(&mut l, size, ButtonId::OpenOfflineEntry);
    assert_eq!(l.backend.sign_in(), SignIn::Idle, "the form lets the code go");
    l.poll();
    assert!(l.escape());
    l.poll();
    assert!(matches!(l.backend.sign_in(), SignIn::Code { .. }), "back on the card, a fresh code");
}

/// Deleting the open profile leaves Vanilla's page, with Vanilla's own packs in its list.
#[test]
fn a_deleted_profile_makes_room_for_vanillas_own_lists() {
    let mut l = fixture();
    let size = [1200, 760];
    click_button(&mut l, size, ButtonId::SelectProfile(1));
    let (id, name) = (l.backend.selected_profile(), String::new());
    assert_ne!(id, VANILLA);
    l.confirm_remove_profile = Some((id, name));
    l.handle_button(ButtonId::ConfirmRemoveProfile);
    assert_eq!(l.pack_view, Some((VANILLA.into(), l.profile_content)));
}

#[test]
fn desktop_profile_share_menu_paints_the_real_three_node_glyph() {
    use super::super::widgets::{outline, palette};
    use crate::ui_theme::Shape;
    let share = ButtonId::Desktop(DesktopCommand::ShareProfile);
    for (size, density) in [([1280, 720], 1.0), ([1440, 900], 1.3)] {
        let mut l = fixture();
        crate::ui_theme::set_min_density(density);
        crate::ui_theme::set_max_density(density);
        l.motion.on.set(false);
        click_button(&mut l, size, ButtonId::SelectProfile(1));
        click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::ProfileOptions));
        let row = with_ui(size, AWAY, |ui| l.layout(&mut Canvas::Hit(ui))).into_iter().find(|h| h.id == share).unwrap();
        with_ui(size, AWAY, |ui| {
            l.draw(ui);
            assert!(ui.fine.get());
            let before = ui.batch.vertices.len();
            let d = ui.density;
            let k = 16.0 / 24.0;
            let [x, y] = [row.x + 20.0, row.y + row.h * 0.5]
                .map(|mid| ((mid - 8.0) * d).round() / d);
            let shapes: Vec<_> = outline("M15.05 5.2 A2.65 2.65 0 1 0 20.35 5.2 A2.65 2.65 0 1 0 15.05 5.2 M3 12.05 A2.65 2.65 0 1 0 8.3 12.05 A2.65 2.65 0 1 0 3 12.05 M15.05 18.8 A2.65 2.65 0 1 0 20.35 18.8 A2.65 2.65 0 1 0 15.05 18.8 M8 10.7 L15.35 6.5 M8 13.4 L15.35 17.5", 3)
                .into_iter().map(|(points, closed)| Shape {
                    points: points.iter().map(|at| [x + at[0] * k, y + at[1] * k]).collect(),
                    closed, width: 2.0 * k,
                }).collect();
            assert_eq!(shapes.len(), 5); // three rings and both connecting lines
            ui.mask(&shapes, palette::text());
            let (frame, reference) = ui.batch.vertices.split_at(before);
            assert_eq!(reference.len(), 6);
            assert!(frame.chunks_exact(6).any(|quad| quad.iter().zip(reference).all(|(a,b)|
                a.pos.map(f32::to_bits) == b.pos.map(f32::to_bits) && a.uv.map(f32::to_bits) == b.uv.map(f32::to_bits) && a.color == b.color)),
                "share row must contain the real atlas glyph, not just a clickable label");
        });
    }
    crate::ui_theme::set_min_density(1.0);
    crate::ui_theme::set_max_density(1.0);
}

#[test]
fn desktop_share_click_copies_canonical_menu_owner_without_dialog() {
    use crate::launcher_backend::profile_recipe::{self, ProfileRecipe};
    let share = ButtonId::Desktop(DesktopCommand::ShareProfile);
    for size in [[800,600], [1440,900]] {
        let mut l = fixture();
        l.motion.on.set(false);
        click_button(&mut l,size,ButtonId::SelectProfile(1));
        let selected = l.backend.selected_profile();
        click_button(&mut l,size,ButtonId::Desktop(DesktopCommand::ProfileOptions));
        assert!(shown(&l,size).contains(&share));
        let action = click_button(&mut l,size,share);
        if !cfg!(feature = "offline-qa") && profile_recipe::desktop_links_enabled() {
            let Some(Action::CopyDesktopProfileLink(url)) = action else { panic!("missing direct link action"); };
            let recipe = ProfileRecipe::from_share_url(&url).unwrap();
            assert_eq!(recipe.name(), l.backend.profiles().iter().find(|p| p.id == selected).unwrap().name);
        } else {
            assert!(action.is_none());
            assert_eq!(l.status_note.as_deref(),Some("Profile links are unavailable in this build."));
        }
        assert!(l.library.menu.is_none(), "Share must close menu without opening a poster");
        assert_eq!(l.backend.selected_profile(),selected);
        // Exercise the same scoped URL creation after simulated verification, not a system clipboard or live host.
        let Some(Action::CopyDesktopProfileLink(url)) = l.desktop_profile_link_action("alpine", true) else { panic!("verified scoped link"); };
        let recipe = ProfileRecipe::from_share_url(&url).unwrap();
        assert_eq!(recipe.name(), "Alpine");
        assert_eq!(recipe.share_url().unwrap(), url);
        assert!(!url.contains("/share/c/"));
        // Simulate the actual native clipboard acknowledgement, not a system
        // write: only a true result shows copied, a refusal shows failure.
        l.finish_desktop_profile_link_copy(true);
        assert_eq!(l.status_note.as_deref(), Some("Profile link copied."));
        l.finish_desktop_profile_link_copy(false);
        assert_eq!(l.status_note.as_deref(), Some("Could not copy profile link."));
        assert_eq!(l.backend.selected_profile(),selected);
        assert!(l.desktop_profile_link_action("missing", true).is_none());
        assert!(l.desktop_profile_link_action("alpine", false).is_none());
        assert!(l.library.menu.is_none());
    }
}
