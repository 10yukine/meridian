//! A flicked list goes on for a moment after the finger lifts, as lists do everywhere on Android.
use super::{MobileLauncher, home_genres::SHELF_COUNT};
use std::time::Instant;

/// A flick loses 63 % of its speed in this many seconds.
const FADE_SECS: f32 = 0.4;
/// Speeds in dp a second: the slowest that goes on, the one it ends at, and the fastest.
const START: f32 = 90.0;
const END: f32 = 12.0;
const FASTEST: f32 = 5000.0;

#[derive(Default)]
pub(super) struct Glide {
    speed: [f32; 2],
    /// What the finger moved since `at`, when the speed was last measured.
    moved: [f32; 2],
    at: Option<Instant>,
    /// The last move scrolled a list (not a page of cards, a sheet's grip or the skin).
    scrolls: bool,
    running: bool,
}

impl Glide {
    fn sample(&mut self, moved: [f32; 2], now: Instant) {
        for (sum, d) in self.moved.iter_mut().zip(moved) { *sum += d; }
        let Some(at) = self.at else {
            (self.at, self.moved, self.speed) = (Some(now), [0.0; 2], [0.0; 2]);
            return;
        };
        let dt = now.saturating_duration_since(at).as_secs_f32();
        // Moves that arrive together count as one.
        if dt < 0.004 { return; }
        for (speed, moved) in self.speed.iter_mut().zip(self.moved) {
            let new = (moved / dt).clamp(-FASTEST, FASTEST);
            *speed = if dt > 0.1 { new } else { *speed * 0.3 + new * 0.7 };
        }
        (self.at, self.moved) = (Some(now), [0.0; 2]);
    }

    fn let_go(&mut self, now: Instant) {
        let held = self.at.is_none_or(|at| now.saturating_duration_since(at).as_secs_f32() > 0.06);
        // Along one axis only.
        let across = usize::from(self.speed[0].abs() > self.speed[1].abs());
        self.speed[across] = 0.0;
        self.running = self.scrolls && !held && self.speed[1 - across].abs() >= START;
        self.at = Some(now);
    }

    /// How far it goes until `now`.
    fn step(&mut self, now: Instant) -> [f32; 2] {
        let dt = self.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f32().min(0.1));
        self.at = Some(now);
        let left = (-dt / FADE_SECS).exp();
        let way = self.speed.map(|speed| speed * FADE_SECS * (1.0 - left));
        self.speed = self.speed.map(|speed| speed * left);
        self.running = self.speed.iter().any(|speed| speed.abs() >= END);
        way
    }
}

impl MobileLauncher {
    /// A finger moves by (`dx`, `dy`) dp: [`Self::scroll`], and what goes on when it lifts.
    pub fn drag(&mut self, dx: f32, dy: f32, now: Instant) {
        let was = self.scrolled_to();
        self.scroll(dx, dy);
        self.glide.scrolls = self.scrolled_to() != was;
        self.glide.sample([dx, dy], now);
    }

    /// A finger comes down: what still glides stops. Whether it did, so that this is no tap.
    pub fn catch_glide(&mut self) -> bool {
        std::mem::take(&mut self.glide).running
    }

    /// The finger lifts after a drag.
    pub fn let_go(&mut self, now: Instant) {
        self.glide.let_go(now);
        self.glide.running &= self.motion.on.get();
    }

    pub(super) fn gliding(&self) -> bool { self.glide.running }

    pub(super) fn step_glide(&mut self, now: Instant) -> bool {
        if !self.glide.running || self.glide.at.is_some_and(|at| at >= now) { return false; }
        let was = self.scrolled_to();
        let [dx, dy] = self.glide.step(now);
        self.scroll(dx, dy);
        // At its end, or another page came up.
        let moved = self.scrolled_to() != was;
        self.glide.running &= moved;
        moved
    }

    /// Where every list that scrolls freely stands.
    fn scrolled_to(&self) -> [f32; 5 + SHELF_COUNT] {
        let mut at = [0.0; 5 + SHELF_COUNT];
        at[0] = self.feed_scroll.get();
        at[1] = self.settings_scroll;
        at[2] = self.first_download.as_ref().map_or(0.0, |job| job.scrolled());
        at[3] = self.phone_installed.as_ref().map_or(0.0, |list| list.scroll.get());
        at[4] = self.detail_add.as_ref().map_or(0.0, |page| page.scroll);
        for (at, shelf) in at[5..].iter_mut().zip(&self.phone_shelves) { *at = shelf.offset.get(); }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn flick(speed: f32, wait: u64) -> (Glide, Instant) {
        let start = Instant::now();
        let mut glide = Glide { scrolls: true, ..Glide::default() };
        for i in 0..=5 {
            glide.sample([1.0, speed * 0.016], start + Duration::from_millis(16 * i));
        }
        let end = start + Duration::from_millis(80 + wait);
        glide.let_go(end);
        (glide, end)
    }

    #[test]
    fn a_flick_goes_on_slows_down_and_ends() {
        let (mut glide, end) = flick(-1500.0, 8);
        assert!(glide.running);
        let mut ways = Vec::new();
        for i in 1..400 {
            if !glide.running { break; }
            let [x, y] = glide.step(end + Duration::from_millis(16 * i));
            assert_eq!(x, 0.0, "along one axis only");
            ways.push(y);
        }
        assert!(!glide.running);
        assert!(ways.windows(2).all(|w| w[0] < w[1] && w[1] < 0.0), "always slower, the same way");
        let way: f32 = ways.iter().sum();
        assert!((-620.0..-540.0).contains(&way), "{way}");
    }

    #[test]
    fn a_slow_or_held_finger_leaves_the_list_where_it_is() {
        assert!(!flick(40.0, 8).0.running);
        assert!(!flick(-1500.0, 120).0.running);
        let (mut glide, _) = flick(-1500.0, 8);
        glide.scrolls = false;
        glide.let_go(Instant::now());
        assert!(!glide.running);
    }
}
