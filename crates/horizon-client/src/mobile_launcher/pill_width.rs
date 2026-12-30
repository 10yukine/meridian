//! Width-only support for fixed-height filter strips.

/// Preserve each minimum hit width; allocate remaining room to label needs before
/// restoring optional padding. The caller guarantees room for all minimum spans.
pub(super) fn fit_label_row<const N: usize>(
    preferred: [f32; N],
    needed: [f32; N],
    room: f32,
    min: f32,
) -> [f32; N] {
    let min_total = N as f32 * min;
    debug_assert!(room >= min_total);
    let needed = needed.map(|w| w.ceil().max(min));
    let total = needed.iter().sum::<f32>();
    if total > room {
        let scale = (room - min_total) / (total - min_total);
        return needed.map(|w| (min + (w - min) * scale).floor());
    }
    let slack = std::array::from_fn::<_, N, _>(|i| (preferred[i] - needed[i]).max(0.0));
    let want = slack.iter().sum::<f32>();
    let scale = if want == 0.0 {
        0.0
    } else {
        ((room - total) / want).min(1.0)
    };
    std::array::from_fn(|i| (needed[i] + slack[i] * scale).floor())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_label_lends_width_before_a_long_label_is_cut() {
        assert_eq!(
            fit_label_row(
                [46.0, 63.0, 60.0, 63.0],
                [24.0, 43.0, 76.0, 40.0],
                232.0,
                44.0
            ),
            [45.0, 55.0, 76.0, 55.0],
        );
        let narrow = fit_label_row([60.0; 4], [22.0, 99.0, 104.0, 92.0], 183.0, 44.0);
        assert!(narrow.iter().all(|w| *w >= 44.0));
        assert!(narrow.iter().sum::<f32>() <= 183.0);
        assert!(narrow[2] > narrow[0]);
    }
}
