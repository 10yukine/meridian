//! Measured, fixed-type filters for the height-limited phone Search results.

pub(super) const FONT: f32 = 13.0;
pub(super) const TAP: f32 = 48.0;
pub(super) const PILL: f32 = 32.0;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Slot {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
}

#[derive(Debug)]
pub(super) struct Layout {
    pub(super) slots: [Slot; 5],
    pub(super) advance: f32,
    pub(super) pad: f32,
    rows: usize,
}

pub(super) fn layout(
    available_width: f32,
    available_height: f32,
    measured: [f32; 5],
) -> Option<Layout> {
    if available_width < TAP || available_height < TAP {
        return None;
    }

    let pack = |pad: f32, gap: f32, cap: f32| {
        let mut x = 0.0;
        let mut row = 0;
        let slots = measured.map(|ink_width| {
            let width = (ink_width + 2.0 * pad).ceil().clamp(TAP, cap);
            if x > 0.0 && x + width > available_width {
                x = 0.0;
                row += 1;
            }
            let slot = Slot {
                x,
                y: row as f32 * (TAP + gap),
                width,
            };
            x += width + gap;
            slot
        });
        let height = (row + 1) as f32 * TAP + row as f32 * gap;
        (height <= available_height).then_some(Layout {
            slots,
            advance: (height + 8.0).min(available_height),
            pad,
            rows: row + 1,
        })
    };

    let comfortable = pack(14.0, 8.0, available_width);
    let compact = pack(8.0, 4.0, available_width);
    match (comfortable, compact) {
        (Some(full), Some(tight)) => {
            return Some(if full.rows <= tight.rows { full } else { tight });
        }
        (Some(fit), None) | (None, Some(fit)) => return Some(fit),
        (None, None) => {}
    }

    // A short IME viewport may not have room for another row. Keep every tap
    // target and reclaim padding/gutters before truncating labels at the same font.
    let mut gap = 4.0;
    let mut best = pack(4.0, gap, TAP);
    if best.is_none() {
        gap = 0.0;
        best = pack(4.0, gap, TAP);
    }
    let mut best = best?;
    let mut low = TAP;
    let mut high = available_width;
    // A shared cap leaves short labels at their measured width and gives the
    // remaining room to longer ones without enlarging tap rects past the viewport.
    while high - low > 1.0 {
        let cap = (low + high) * 0.5;
        if let Some(fit) = pack(4.0, gap, cap) {
            best = fit;
            low = cap;
        } else {
            high = cap;
        }
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_geometry(layout: &Layout, w: f32, h: f32) {
        assert!(layout.advance <= h);
        for (i, current) in layout.slots.iter().enumerate() {
            assert!(current.x >= 0.0 && current.x + current.width <= w);
            assert!(current.y >= 0.0 && current.y + TAP <= h);
            assert!(current.width >= TAP);
            for previous in &layout.slots[..i] {
                assert!(
                    previous.y + TAP <= current.y || previous.x + previous.width <= current.x,
                    "{previous:?}, {current:?}",
                );
            }
        }
    }

    #[test]
    fn phone_320_dp_prefers_one_natural_width_row_without_shrinking_type() {
        let measured = [17.0, 44.5, 34.0, 48.0, 33.0];
        let (w, h) = (320.0 - 32.0, 320.0);
        let fit = layout(w, h, measured).unwrap();
        assert_eq!(
            (fit.rows, fit.pad, FONT, TAP, PILL),
            (1, 8.0, 13.0, 48.0, 32.0)
        );
        assert_eq!(
            fit.slots.map(|slot| slot.width),
            [48.0, 61.0, 50.0, 64.0, 49.0]
        );
        assert_geometry(&fit, w, h);
    }

    #[test]
    fn translated_labels_wrap_at_full_font_when_height_allows() {
        let measured = [26.0, 88.0, 74.0, 97.0, 53.0];
        let (w, h) = (288.0, 180.0);
        let fit = layout(w, h, measured).unwrap();
        assert_eq!(fit.rows, 2);
        for (slot, ink) in fit.slots.iter().zip(measured) {
            assert!(slot.width >= ink + 2.0 * fit.pad);
        }
        assert_geometry(&fit, w, h);
    }

    #[test]
    fn short_ime_keeps_all_five_targets_and_only_caps_long_labels() {
        let measured = [12.0, 88.0, 74.0, 97.0, 38.0];
        let (w, h) = (288.0, 58.0);
        let fit = layout(w, h, measured).unwrap();
        assert_eq!(fit.rows, 1);
        assert_eq!(fit.slots[0].width, 48.0);
        assert!(fit.slots[1].width > fit.slots[0].width);
        assert!(fit.slots[1].width < measured[1] + 2.0 * fit.pad);
        assert_geometry(&fit, w, h);
    }

    #[test]
    fn pathological_viewport_only_omits_physically_unplaceable_targets() {
        let measured = [300.0; 5];
        let fit = layout(240.0, 48.0, measured).unwrap();
        assert_geometry(&fit, 240.0, 48.0);
        assert!(layout(239.0, 48.0, measured).is_none());
        assert!(layout(320.0, 47.0, measured).is_none());
    }
}
