//! Android portrait footer geometry shared by the whole launcher.
type Rect = (f32, f32, f32, f32);

/// Use the artwork tint itself rather than applying a second dark veil to it.
/// Only darken bright covers enough for the existing translucent subtitle.
pub(super) const MINI_META_ALPHA: u8 = 205;
pub(super) fn mini_player_backdrop(tint: u32) -> u32 {
    use super::palette;
    use crate::ui_theme::color;

    let plate = palette::mix(tint, color::hex(0x151515, 255), 0.98);
    if mini_metadata_has_contrast(plate) {
        return plate;
    }
    // Scale all channels equally. Keep the brightest passing quantized value.
    let black = color::hex(0, 255);
    let (mut low, mut high) = (0.0, 1.0);
    let mut best = black;
    for _ in 0..8 {
        let weight = (low + high) * 0.5;
        let candidate = palette::mix(plate, black, weight);
        if mini_metadata_has_contrast(candidate) {
            best = candidate;
            low = weight;
        } else {
            high = weight;
        }
    }
    best
}

fn mini_metadata_has_contrast(plate: u32) -> bool {
    use super::palette;
    use crate::ui_theme::color;

    let meta = palette::mix(color::hex(0xffffff, 255), plate, f32::from(MINI_META_ALPHA) / 255.0);
    (mini_luminance(meta) + 0.05) / (mini_luminance(plate) + 0.05) >= 4.5
}

fn mini_luminance(ink: u32) -> f32 {
    let linear = |shift: u32| {
        let n = ((ink >> shift) & 255) as f32 / 255.0;
        if n <= 0.04045 { n / 12.92 } else { ((n + 0.055) / 1.055).powf(2.4) }
    };
    // hud_colour packs red in the low byte, then green, then blue.
    0.2126 * linear(0) + 0.7152 * linear(8) + 0.0722 * linear(16)
}

/// Use a small gutter when Android hides system navigation. A measured
/// navigation bar or cutout always takes precedence; unknown stays conservative.
pub(super) fn android_dock_edge(height: f32, fallback_edge: f32, occupied_bottom: Option<f32>) -> f32 {
    occupied_bottom.map_or(fallback_edge, |bottom| (height - bottom.max(6.0)).max(0.0))
}

pub(super) fn resting_dock_height(height: f32) -> f32 {
    if height < 380.0 { 54.0 } else if height < 580.0 { 58.0 } else { 69.0 }
}

pub(super) const MINI_STRIP_HEIGHT: f32 = 56.0;

pub(super) fn mini_fits(safe_width: f32, safe_height: f32) -> bool {
    safe_width < 580.0 && safe_height >= 460.0
}

pub(super) fn android_header_top(fallback_top: f32, occupied_top: Option<f32>) -> f32 {
    occupied_top.unwrap_or(fallback_top)
}

pub(super) fn nav_ink_offsets(h: f32) -> (f32, f32) {
    if h >= 48.0 { (-9.5, 8.0) } else { (-9.0, 7.5) }
}

pub(super) struct MiniPlayer {
    pub plate: Rect,
    pub radius: f32,
    pub cover: (f32, f32, f32),
    pub text_x: f32,
    pub text_w: f32,
    pub title_y: f32,
    pub meta_y: f32,
}

/// Shift the painted mini-player ink, not its existing 44 dp controls.
pub(super) const MINI_INK_SHIFT: f32 = 0.5;
pub(super) const MINI_ADD_INK_SHIFT: f32 = 3.0;

/// 14.25 by 16.25 dp ink; the A14 reference is right and slightly high
/// relative to the touch target. Keep the target itself unchanged.
pub(super) fn mini_play_triangle(cx: f32, cy: f32) -> [[f32; 2]; 4] {
    let (cx, cy) = (cx + 4.625, cy - 1.25);
    let (half_w, half_h) = (7.125, 8.125);
    [
        [cx - half_w, cy - half_h],
        [cx + half_w, cy],
        [cx - half_w, cy + half_h],
        [cx - half_w, cy - half_h],
    ]
}

/// Move the complete portrait control row with the plate, without reducing its tap targets.
pub(super) fn portrait_mini_controls_top(picker_y: f32) -> f32 {
    picker_y + 5.0
}

/// Spacing below the shared static portrait Search header.
pub(super) const PORTRAIT_SEARCH_FIELD_GAP: f32 = 14.0;

/// A 59 dp bar with 6 dp corners and real 42 dp art. Keep the heading and
/// metadata inside the profile button, away from the log/add/play targets.
pub(super) fn mini_player(px: f32, by: f32, width: f32, controls_h: f32, profile_w: f32) -> MiniPlayer {
    let center = by + controls_h * 0.5 + MINI_INK_SHIFT;
    let cover = 42.0;
    let text_offset = 57.0;
    let height = controls_h + 15.0;
    MiniPlayer {
        plate: (px - 7.0, center - height * 0.5, width + 16.0, height),
        radius: 6.0,
        cover: (px + 2.0, center - cover * 0.5, cover),
        text_x: px + text_offset,
        text_w: (profile_w - text_offset - 4.0).max(0.0),
        title_y: center - 19.0,
        meta_y: center + 1.0,
    }
}

/// Shade the real feed behind the portrait Home dock. The icon field is
/// dark enough even over white artwork; the measured system area stays solid.
pub(super) fn draw_home_scrim(p: &mut crate::ui_theme::Ui<'_>, dock_top: f32, safe_bottom: f32) {
    use super::{desktop, palette};
    use crate::ui_theme::color;
    let dark = palette::bg_outer();
    let (start, icons, labels) = (dock_top - 6.0, dock_top + 16.0, safe_bottom - 10.0);
    let stops = [(start, 0.0), (icons, 0.82), (labels, 0.92), (safe_bottom, 1.0)];
    for pair in stops.windows(2) {
        let [(y, a), (end, b)] = [pair[0], pair[1]];
        desktop::fade(p, 0.0, y, p.w, end - y, 0.0,
            color::with_alpha(dark, a), color::with_alpha(dark, b), false);
    }
    p.rounded(0.0, safe_bottom, p.w, (p.h - safe_bottom).max(0.0), 0.0, dark);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_player_backdrop_keeps_the_a14_gold_in_range() {
        use super::super::palette;
        use crate::ui_theme::color;

        // The original plate transform maps this tint to the measured A14 Build 27 plate.
        let tint = color::hex(0x7e6015, 255);
        let previous = palette::mix(palette::mix(tint, color::hex(0x151515, 255), 0.82),
                                    color::hex(0, 255), 0.76);
        assert_eq!(previous, color::hex(0x513f10, 255));
        let plate = mini_player_backdrop(tint);
        let reference = color::hex(0x7c5c10, 255);
        assert!(mini_luminance(plate) > mini_luminance(previous));
        assert!((mini_luminance(plate) - mini_luminance(reference)).abs() < 0.017);
    }

    #[test]
    fn mini_player_backdrop_preserves_hue_and_metadata_contrast() {
        use super::super::palette;
        use crate::ui_theme::color;

        for r in [0, 24, 80, 128, 185, 224, 255] {
            for g in [0, 24, 80, 128, 185, 224, 255] {
                for b in [0, 24, 80, 128, 185, 224, 255] {
                    let tint = color::hex((r << 16) | (g << 8) | b, 255);
                    let plate = mini_player_backdrop(tint);
                    assert_eq!(plate >> 24, 255);
                    assert!(mini_metadata_has_contrast(plate));
                    let input = palette::mix(tint, color::hex(0x151515, 255), 0.98);
                    let ch = |rgb: u32, shift: u32| ((rgb >> shift) & 255) as f32;
                    let darkest = [0, 8, 16].into_iter().fold(255.0_f32, |v, s| v.min(ch(input, s)));
                    let lightest = [0, 8, 16].into_iter().fold(0.0_f32, |v, s| v.max(ch(input, s)));
                    assert!((mini_luminance(plate) - mini_luminance(input)).abs() < 1e-6
                        || !mini_metadata_has_contrast(input));
                    if lightest > 0.0 {
                        let peak = [0, 8, 16].into_iter().fold(0.0_f32, |v, s| v.max(ch(plate, s)));
                        let min = [0, 8, 16].into_iter().fold(255.0_f32, |v, s| v.min(ch(plate, s)));
                        assert!((min - darkest * peak / lightest).abs() <= 1.0);
                    }
                }
            }
        }
        assert!(mini_luminance(color::hex(0xff0000, 255)) >
            mini_luminance(color::hex(0x0000ff, 255)));
    }

    #[test]
    fn portrait_mini_player_surface_centres_the_controls_and_preserves_dock_clearance() {
        for screen in (250..580).map(|w| w as f32) {
            for dock_y in [360.0, 530.0, 785.0] {
                let picker_y = dock_y - 56.0;
                let by = portrait_mini_controls_top(picker_y);
                let start = 16.0;
                let end = screen - 18.0;
                let w = (end - start).min(512.0);
                let px = start + (end - start - w) * 0.5;
                let add = w - 44.0 >= 208.0;
                let profile_w = w - 44.0 - if add { 98.0 } else { 52.0 };
                let m = mini_player(px, by, w, 44.0, profile_w);
                let (x, y, width, height) = m.plate;
                assert_eq!(m.radius, 6.0);
                assert_eq!(height, 59.0);
                assert_eq!(y, dock_y - 58.0);
                assert_eq!(y + height, dock_y + 1.0);
                assert_eq!(x, screen - (x + width), "symmetric outer margins");
                assert!(m.cover.0 >= px && m.cover.0 + m.cover.2 < m.text_x);
                assert_eq!(m.cover.2, 42.0);
                assert_eq!(m.cover.0 - x, 9.0);
                assert_eq!(m.cover.1 - y, 8.5);
                assert_eq!(m.text_x - x, 64.0);
                assert_eq!(m.cover.1 + m.cover.2 * 0.5, by + 22.0 + MINI_INK_SHIFT);
                let points = mini_play_triangle(20.0, by + 22.0 + MINI_INK_SHIFT);
                assert_eq!(points[1][0] - points[0][0], 14.25);
                assert_eq!((points[1][0] + points[0][0]) * 0.5, 24.625);
                assert!(points.iter().all(|point| (0.0..=44.0).contains(&point[0])));
                assert_eq!(points[2][1] - points[0][1], 16.25);
                assert!(points.iter().all(|p| p[1] >= by && p[1] <= by + 44.0));
                assert!(MINI_ADD_INK_SHIFT + super::super::widgets::PHONE_ADD_RING_DP * 0.5 <= 22.0);
                assert!(m.text_x + m.text_w <= px + profile_w - 4.0);
                assert!(m.meta_y + 18.0 <= by + 44.0);
                assert!(x >= 0.0 && x + width <= screen);
                // Normal and short dock geometry; minimum actual mini viewport is 460 dp.
                for nav_h in [58.0, 69.0] {
                    let tab_y = dock_y + if nav_h >= 69.0 { 12.0 } else { (nav_h - 50.0) * 0.5 };
                    assert!(y + height < tab_y);
                }
            }
        }
    }

    #[test]
    fn immersive_footer_moves_without_invading_visible_system_navigation() {
        assert_eq!(android_dock_edge(856.0, 822.0, Some(0.0)), 850.0);
        assert_eq!(android_dock_edge(856.0, 822.0, Some(17.0)), 839.0);
        assert_eq!(android_dock_edge(856.0, 822.0, Some(48.0)), 808.0);
        assert_eq!(android_dock_edge(856.0, 822.0, None), 822.0);
    }

    #[test]
    fn portrait_ink_moves_apart_without_leaving_the_existing_hit() {
        for h in [44.0, 46.0, 50.0] {
            let (icon, label) = nav_ink_offsets(h);
            assert!(icon <= -9.0 && label >= 7.5);
            assert!(h * 0.5 + label + 14.0 <= h, "full label stays in the old hit");
        }
    }
}
