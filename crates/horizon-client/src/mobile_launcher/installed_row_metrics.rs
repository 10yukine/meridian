/// Common optical layout for installed packs, shaders, and portrait mods.
/// Each caller owns the available text edge and any interactive hit rectangles.
pub(super) struct InstalledRowMetrics {
    pub(super) center_y: f32,
    pub(super) art_size: f32,
    pub(super) art_y: f32,
    pub(super) text_x: f32,
    pub(super) title_y: f32,
    pub(super) subtitle_y: f32,
}

impl InstalledRowMetrics {
    pub(super) fn new(x: f32, y: f32, height: f32) -> Self {
        let center_y = y + height * 0.5;
        let art_size = (height - 12.0).min(52.0);
        Self {
            center_y,
            art_size,
            art_y: center_y - art_size * 0.5,
            text_x: x + art_size + 12.0,
            title_y: center_y - 24.0,
            subtitle_y: center_y + 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::InstalledRowMetrics;

    #[test]
    fn preserves_art_and_type_anchors_at_compact_and_tall_heights() {
        for (height, art, top, name, meta) in [
            (48.0, 36.0, 26.5, 20.5, 45.5),
            (56.0, 44.0, 26.5, 24.5, 49.5),
            (64.0, 52.0, 26.5, 28.5, 53.5),
            (72.0, 52.0, 30.5, 32.5, 57.5),
        ] {
            let row = InstalledRowMetrics::new(16.25, 20.5, height);
            assert_eq!(row.art_size, art);
            assert_eq!(row.art_y, top);
            assert_eq!(row.center_y, 20.5 + height * 0.5);
            assert_eq!(row.text_x, 28.25 + art);
            assert_eq!(row.title_y, name);
            assert_eq!(row.subtitle_y, meta);
        }
    }

    #[test]
    fn preserves_each_lane_and_clamps_narrow_mod_details() {
        let x = 15.125;
        let row = InstalledRowMetrics::new(x, 27.875, 72.0);
        for width in [132.0, 133.125, 156.0, 320.875, 384.0, 411.0] {
            let prior_x = x + 52.0 + 12.0;
            let pack_lane = (x + width - row.text_x - 8.0).max(1.0);
            let details_w = width - 48.0 - 42.0;
            let mod_edge = x + details_w - 4.0;
            assert_eq!(pack_lane, (x + width - prior_x - 8.0_f32).max(1.0));
            assert_eq!(
                (mod_edge - row.text_x).max(1.0),
                (x + details_w - 4.0 - prior_x).max(1.0)
            );
        }
        assert_eq!((x + (132.0 - 48.0 - 42.0) - 4.0 - row.text_x).max(1.0), 1.0);
    }
}
