use super::{android_add_fixture, click_button, with_ui};
use super::super::{
    ButtonId,
    widgets::{self, Canvas, HitRect, RailIcon},
};

type Point = [f32; 2];

const NAV: (f32, f32, f32, f32) = (40.0, 75.0, 90.0, 50.0);

fn bounds(points: &[Point]) -> (Point, Point) {
    points.iter().fold(
        ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
        |(lo, hi), p| {
            ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
        },
    )
}

fn hit_bounds(hit: HitRect) -> (f32, f32, f32, f32) {
    (hit.x, hit.y, hit.w, hit.h)
}

// Draw the real widget into a scratch batch, independent of its HUD texture and device.
fn dock_ink(icon: RailIcon, active: bool, portrait: bool) -> (HitRect, Vec<Point>) {
    with_ui([411, 914], (0.0, 0.0), |ui| {
        let mut hits = Vec::new();
        let (x, y, w, h) = NAV;
        widgets::draw_nav_item(&mut Canvas::Draw(ui), &mut hits, ButtonId::SearchLibrary,
            x, y, w, h, active, icon, "", portrait);
        let k = ui.batch.scale / ui.density;
        let points = ui.batch.vertices.iter().map(|v| v.pos.map(|p| p * k)).collect();
        assert_eq!(hits.len(), 1);
        (hits[0], points)
    })
}

fn covers(points: &[Point], target: Point) -> bool {
    let cross = |a: Point, b: Point, p: Point| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    points.chunks_exact(3).any(|tri| {
        let [a, b, c] = [tri[0], tri[1], tri[2]];
        if cross(a, b, c).abs() < 0.0001 {
            return false;
        }
        let slopes = [cross(a, b, target), cross(b, c, target), cross(c, a, target)];
        slopes.iter().all(|&s| s >= 0.0) || slopes.iter().all(|&s| s <= 0.0)
    })
}

#[test]
fn android_portrait_dock_search_adds_a_distinct_core_without_moving_hits() {
    let (old, legacy) = dock_ink(RailIcon::Search, true, false);
    let (idle_hit, idle) = dock_ink(RailIcon::Search, false, true);
    let (active_hit, active) = dock_ink(RailIcon::Search, true, true);
    for hit in [old, idle_hit, active_hit] {
        assert_eq!(hit_bounds(hit), NAV);
    }
    let (x, y, w, h) = NAV;
    let (cx, cy) = (x + w * 0.5, y + h * 0.5 - 9.0);
    let lens = [cx - 2.4, cy - 2.4];
    assert!(!covers(&legacy, lens) && !covers(&idle, lens));
    assert!(covers(&active, lens), "selected adds shape, not only brighter ink");
    for pts in [&idle, &active] {
        assert!(!covers(pts, [lens[0] - 5.6, lens[1]]), "leave a transparent halo");
        assert!(covers(pts, [lens[0] - 8.4, lens[1]]));
        assert!(covers(pts, [cx + 9.0, cy + 9.0]), "keep the recognizable handle");
        let (lo, hi) = bounds(pts);
        assert!((22.0..=25.0).contains(&(hi[0] - lo[0])));
        assert!(hi[1] < y + h * 0.5 + 4.0, "ink does not reach the unchanged label box");
    }
}

#[test]
fn android_portrait_dock_other_glyphs_scale_without_moving_labels_or_targets() {
    for icon in [RailIcon::Home, RailIcon::Mods, RailIcon::Skins] {
        for selected in [false, true] {
            let (old, previous) = dock_ink(icon, selected, false);
            let (same, portrait) = dock_ink(icon, selected, true);
            let (plo, phi) = bounds(&previous);
            let (lo, hi) = bounds(&portrait);
            assert_eq!(hit_bounds(old), hit_bounds(same));
            assert!(hi[0] - lo[0] > phi[0] - plo[0] + 1.0, "{icon:?} {selected}");
            assert!(hi[1] < NAV.1 + NAV.3 * 0.5 + 4.0, "glyph leaves the label area free");
        }
    }
}

#[test]
fn android_portrait_profiles_header_uses_44dp_targets_and_unboxed_white_glyphs() {
    for id in [ButtonId::ToggleProfileSearch, ButtonId::OpenNewProfile] {
        // Check with the cursor inside the hit too: Android must not latch a dark pill.
        with_ui([411, 914], (52.0, 62.0), |ui| {
            let mut hits = Vec::new();
            widgets::draw_portrait_profile_tool(&mut Canvas::Draw(ui), &mut hits, id, 30.0, 40.0, 44.0);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, id);
            assert_eq!(hit_bounds(hits[0]), (30.0, 40.0, 44.0, 44.0));
            let k = ui.batch.scale / ui.density;
            let points: Vec<_> = ui.batch.vertices.iter().map(|v| v.pos.map(|p| p * k)).collect();
            let (lo, hi) = bounds(&points);
            assert!((22.0..=25.0).contains(&(hi[0] - lo[0])));
            assert!((22.0..=25.0).contains(&(hi[1] - lo[1])));
            assert!(ui.batch.vertices.iter().all(|v| v.color == widgets::palette::text()),
                "only the bright glyph is painted");
        });
    }

    for size in [[320, 680], [411, 914]] {
        let mut launcher = android_add_fixture(size);
        launcher.test_android_profiles_views = true; // On Android this is on with the rest.
        click_button(&mut launcher, size, ButtonId::SearchLibrary);
        assert!(launcher.phone_browsing());
        click_button(&mut launcher, size, ButtonId::OpenMods);
        assert!(launcher.profiles_page());
        with_ui(size, (0.0, 0.0), |ui| {
            let hits = launcher.layout(&mut Canvas::Hit(ui));
            let get = |id| *hits.iter().find(|hit| hit.id == id).unwrap();
            let search = get(ButtonId::ToggleProfileSearch);
            let plus = get(ButtonId::OpenNewProfile);
            assert_eq!((search.w, search.h, plus.w, plus.h), (44.0, 44.0, 44.0, 44.0));
            assert_eq!(plus.x - (search.x + search.w), 4.0);
            assert!(plus.x + plus.w <= size[0] as f32 - 2.0);
        });
        assert_eq!(click_button(&mut launcher, size, ButtonId::ToggleProfileSearch), None);
        assert!(launcher.library.search_open);
        click_button(&mut launcher, size, ButtonId::ToggleProfileSearch);
        assert!(!launcher.library.search_open);
        let before = launcher.backend.profiles().len();
        click_button(&mut launcher, size, ButtonId::OpenNewProfile);
        assert_eq!(launcher.backend.profiles().len(), before + 1);
    }
}


#[test]
fn portrait_detail_play_moves_only_the_triangle_left_to_optical_center() {
    let sample = |portrait_detail| {
        with_ui([411, 914], (0.0, 0.0), |ui| {
            let mut hits = Vec::new();
            widgets::draw_play_button(
                &mut Canvas::Draw(ui), &mut hits, ButtonId::PlaySelected,
                30.0, 40.0, 51.0, 51.0, "Play", true, portrait_detail,
            );
            let k = ui.batch.scale / ui.density;
            let triangle: Vec<_> = ui.batch.vertices.iter()
                .filter(|v| v.color == widgets::palette::bg_outer())
                .map(|v| v.pos.map(|v| v * k))
                .collect();
            assert_eq!(hits.len(), 1);
            (hit_bounds(hits[0]), bounds(&triangle))
        })
    };
    let (legacy_hit, (legacy_lo, legacy_hi)) = sample(false);
    let (phone_hit, (phone_lo, phone_hi)) = sample(true);
    assert_eq!(legacy_hit, phone_hit);
    assert_eq!(phone_hit, (30.0, 40.0, 51.0, 51.0));
    assert!(((legacy_lo[0] - phone_lo[0]) - 1.989).abs() < 0.01);
    assert!(((legacy_hi[0] - phone_hi[0]) - 1.989).abs() < 0.01);
    assert_eq!((legacy_lo[1], legacy_hi[1]), (phone_lo[1], phone_hi[1]));
}
