const DOLL_TAIL_MS: u64 = 2_000;

pub(crate) fn in_tail(last: Option<u64>, now: u64) -> bool {
    last.is_some_and(|last| now.checked_sub(last).is_some_and(|age| age < DOLL_TAIL_MS))
}

// Reserve the coordinate line and, when enabled, the doll even while it is idle.
pub(crate) fn chat_top(height: i32, coordinates: bool, doll: bool, overlay_bottom: i32) -> i32 {
    let reserved = 4 + if coordinates { 14 } else { 0 } + if doll { 42 } else { 0 };
    reserved
        .max(overlay_bottom)
        .min(height.saturating_sub(1))
        .max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_tail_expires_and_rejects_clock_reversal() {
        assert!(!in_tail(None, 100));
        assert!(in_tail(Some(100), 2_099));
        assert!(!in_tail(Some(100), 2_100));
        assert!(!in_tail(Some(100), 99));
    }

    #[test]
    fn chat_stays_on_screen_and_reserves_the_overlay() {
        assert_eq!(chat_top(240, true, true, 0), 60);
        assert_eq!(chat_top(240, true, false, 0), 18);
        assert_eq!(chat_top(240, false, false, 0), 4);
        assert_eq!(chat_top(240, true, false, 42), 42);
        assert_eq!(chat_top(20, true, true, 40), 19);
        assert_eq!(chat_top(0, true, true, 0), 0);
    }
}
