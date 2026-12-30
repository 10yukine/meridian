use super::{click_button, phone_player_fixture, with_ui};
use super::super::{
    ButtonId, Route,
    widgets::{Canvas, HitRect, RailIcon, draw_nav_item},
};
use super::super::phone_add::AddCommand;
use crate::launcher_backend::{Progress, Setup, Stage};

fn footer_hits(hits: &[HitRect]) -> Vec<(ButtonId, f32, f32, f32, f32)> {
    hits.iter().filter(|h| matches!(h.id,
        ButtonId::OpenActiveProfile | ButtonId::OpenLog | ButtonId::PlaySelected
        | ButtonId::InstallSelected | ButtonId::ViewInstallScreen | ButtonId::GoHome
        | ButtonId::DetailAdd(AddCommand::FromMiniPlayer) | ButtonId::SearchLibrary | ButtonId::OpenMods | ButtonId::OpenSkins
    )).map(|h| (if h.id == ButtonId::DetailAdd(AddCommand::FromMiniPlayer) { ButtonId::SearchLibrary } else { h.id }, h.x, h.y, h.w, h.h)).collect()
}

#[test]
fn android_portrait_mini_player_keeps_the_real_actions_and_compact_targets() {
    for size in [[250, 700], [320, 680], [411, 914], [844, 390]] {
        let mut l = phone_player_fixture(size, Setup::Ready);
        let hits = |l: &super::super::MobileLauncher| with_ui(size, (0.0, 0.0), |ui| {
            l.layout(&mut Canvas::Hit(ui))
        });
        let before = footer_hits(&hits(&l));
        l.test_android_add_sheet = true;
        let after = hits(&l);
        let mut expected = before;
        let nav_y = expected.iter().find(|(id, ..)| *id == ButtonId::GoHome).unwrap().2;
        if size[0] < size[1] {
            for (id, _, y, _, _) in &mut expected {
                if matches!(*id, ButtonId::OpenActiveProfile | ButtonId::OpenLog | ButtonId::PlaySelected)
                    || *id == ButtonId::SearchLibrary && *y < nav_y
                {
                    *y += 7.0;
                }
                // The tighter Home header lifts the Recents heading and its link by 8dp.
                if *id == ButtonId::OpenMods && *y < nav_y {
                    *y -= 8.0;
                }
            }
        }
        assert_eq!(expected, footer_hits(&after), "{size:?}: the compact plate and its controls travel together");

        if size[0] < size[1] {
            let get = |id| after.iter().find(|hit| hit.id == id).unwrap();
            let body = get(ButtonId::OpenActiveProfile);
            let log = get(ButtonId::OpenLog);
            let play = get(ButtonId::PlaySelected);
            let nav = get(ButtonId::GoHome);
            assert!(body.x + body.w <= log.x && log.x + log.w <= play.x);
            for hit in [body, log, play] {
                assert!(hit.w >= 44.0 && hit.h >= 44.0);
                assert!(hit.x >= 0.0 && hit.x + hit.w <= size[0] as f32);
                assert!(hit.y + hit.h <= nav.y);
            }
            let search_count = after.iter().filter(|hit| hit.id == ButtonId::SearchLibrary).count();
            assert_eq!(search_count, 1, "global Search lives only in navigation");
            let plus = ButtonId::DetailAdd(AddCommand::FromMiniPlayer);
            assert_eq!(after.iter().filter(|h| h.id == plus).count(), usize::from(size[0] >= 300));
            if size[0] >= 300 {
                let owner = l.backend.selected_profile();
                let route = l.route;
                assert_eq!(click_button(&mut l, size, plus), None);
                assert_eq!(l.detail_add.as_ref().map(|s| s.profile_id.as_str()), Some(owner.as_str()));
                assert_eq!(l.route, route);
                assert!(l.escape());
                assert_eq!(l.route, route);
            }
            assert_eq!(click_button(&mut l, size, ButtonId::OpenActiveProfile), None);
            assert!(l.profile_detail && l.route == Route::Home);
            assert!(l.escape());
            click_button(&mut l, size, ButtonId::GoHome);
            click_button(&mut l, size, ButtonId::SearchLibrary);
            assert!(l.phone_browsing());
        }
    }
}

#[test]
fn android_portrait_mini_player_keeps_the_existing_real_setup_status() {
    let size = [411, 914];
    let mut l = phone_player_fixture(size, Setup::Running(Progress {
        stage: Stage::Download, done: 25, total: 100, bytes_per_second: 10, note: None,
    }));
    l.test_android_add_sheet = true;
    l.install_modal_open = false;
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        let progress = hits.iter().find(|h| h.id == ButtonId::ViewInstallScreen).unwrap();
        assert!(progress.w >= 44.0 && progress.h >= 44.0);
        assert!(!hits.iter().any(|hit| hit.id == ButtonId::PlaySelected));
    });
}

#[test]
fn android_portrait_inactive_dock_glyph_never_latches_a_hover_plate() {
    let size = [411, 914];
    let get = |at, portrait| with_ui(size, at, |ui| {
        let mut hits = Vec::new();
        draw_nav_item(&mut Canvas::Draw(ui), &mut hits, ButtonId::SearchLibrary,
            50.0, 65.0, 90.0, 50.0, false, RailIcon::Search, "",
            portrait);
        assert_eq!((hits[0].x, hits[0].y, hits[0].w, hits[0].h), (50.0, 65.0, 90.0, 50.0));
        ui.batch.vertices.iter().map(|v| (v.pos, v.color)).collect::<Vec<_>>()
    });
    assert_eq!(get((0.0, 0.0), true), get((75.0, 80.0), true));
    assert_ne!(get((0.0, 0.0), false), get((75.0, 80.0), false), "leave legacy hover alone");
}
