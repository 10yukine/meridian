use std::time::Instant;

pub(super) const TRAVEL: f32 = 104.0;
const OPEN_THRESHOLD: f32 = 52.0;
const OVERPULL: f32 = 14.0;
const OMEGA: f32 = 25.0;
pub(super) const SPRING_SECS: f32 = 0.34;
const MAX_SPEED: f32 = 360.0;

fn displacement(raw: f32) -> f32 {
    if raw <= TRAVEL { return raw.max(0.0); }
    let excess = raw - TRAVEL;
    TRAVEL + OVERPULL * (1.0 - OVERPULL / (OVERPULL + excess))
}

fn undisplace(position: f32) -> f32 {
    let extra = (position - TRAVEL).clamp(0.0, OVERPULL - 0.05);
    if extra == 0.0 { return position.max(0.0); }
    TRAVEL + OVERPULL * extra / (OVERPULL - extra)
}

pub(super) struct Pull {
    raw: f32,
    origin: f32,
    speed: f32,
    last: Instant,
}

impl Pull {
    pub(super) fn grab(painted: f32, now: Instant) -> Self {
        let raw = undisplace(painted);
        Self { raw, origin: raw, speed: 0.0, last: now }
    }

    pub(super) fn position(&self) -> f32 { displacement(self.raw) }

    pub(super) fn advance(&mut self, dy: f32, now: Instant) {
        if !dy.is_finite() || dy == 0.0 { return; }
        let old = self.position();
        // Rebase at the floor so upward travel never creates invisibly owed distance.
        self.raw = (self.raw + dy).max(0.0);
        self.origin = self.origin.min(self.raw);
        let dt = now.saturating_duration_since(self.last).as_secs_f32();
        // Do not trust a fierce first sample or a displacement accumulated during a hold.
        let v = if (0.004..=0.095).contains(&dt) {
            ((self.position() - old) / dt).clamp(-MAX_SPEED, MAX_SPEED)
        } else if dt > 0.095 { 0.0 } else { self.speed };
        self.speed = v;
        self.last = now;
    }

    pub(super) fn opens(&self, released: bool) -> bool {
        released && self.raw - self.origin >= OPEN_THRESHOLD
    }

    pub(super) fn speed_at(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.last).as_secs_f32();
        self.speed * (1.0 - t / 0.10).clamp(0.0, 1.0)
    }
}

pub(super) fn settle_spring(start: f32, target: f32, velocity: f32, elapsed: f32) -> f32 {
    if elapsed >= SPRING_SECS || start == target { return target; }
    let d = start - target;
    // A critical spring can still cross with an excessive initial impulse. Project the
    // impulse toward the selected endpoint, bounded by omega * remaining distance.
    let toward = -d.signum();
    let v = toward * (velocity * toward).clamp(0.0, (OMEGA * d.abs()).min(MAX_SPEED));
    let t = elapsed.max(0.0);
    target + (d + (v + OMEGA * d) * t) * (-OMEGA * t).exp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn ms(at: Instant, value: u64) -> Instant { at + Duration::from_millis(value) }

    #[test]
    fn exact_tracking_and_soft_bounded_ceiling() {
        for y in 0..=104 { assert_eq!(displacement(y as f32), y as f32); }
        assert!(displacement(105.0) > 104.9);
        assert!(displacement(132.0) < 114.0);
        assert!(displacement(2500.0) < 118.0);
        for y in 1..400 { assert!(displacement(y as f32) > displacement(y as f32 - 1.0)); }
    }

    #[test]
    fn floor_reversal_never_requires_repaying_upward_drag() {
        let t=Instant::now();
        let mut p=Pull::grab(0.0,t);
        p.advance(40.0,ms(t,16)); p.advance(-100.0,ms(t,32)); p.advance(20.0,ms(t,48));
        assert_eq!(p.position(),20.0);
        assert!(!p.opens(true));
    }

    #[test]
    fn activation_still_uses_distance_not_peak_or_speed() {
        let t=Instant::now();
        let mut p=Pull::grab(0.0,t);
        p.advance(51.0,ms(t,16)); assert!(!p.opens(true));
        p.advance(1.0,ms(t,32)); assert!(p.opens(true));
        p.advance(90.0,ms(t,48)); assert!(!p.opens(false));
        p.advance(-97.0,ms(t,64)); assert!(!p.opens(true));
    }

    #[test]
    fn interrupted_pull_uses_painted_position_without_inheriting_threshold() {
        let t=Instant::now();
        for initial in [40.0, 90.0, 112.0] {
            let mut p=Pull::grab(initial,t);
            assert!((p.position()-initial).abs()<0.01);
            p.advance(1.0,ms(t,16)); assert!(!p.opens(true));
            assert!(p.position()>initial);
        }
    }

    #[test]
    fn held_or_invalid_samples_do_not_create_fling() {
        let t=Instant::now();
        let mut p=Pull::grab(0.0,t);
        p.advance(25.0,ms(t,16)); assert!(p.speed_at(ms(t,16))>0.0);
        p.advance(f32::NAN,ms(t,25)); assert_eq!(p.position(),25.0);
        assert_eq!(p.speed_at(ms(t,180)),0.0);
        p.advance(2.0,ms(t,250)); assert_eq!(p.speed_at(ms(t,250)),0.0);
    }

    #[test]
    fn spring_is_continuous_bounded_and_monotone_with_exact_rest() {
        for (start,end) in [(51.0,0.0),(52.0,104.0),(115.0,104.0),(0.0,0.0)] {
            for v in [-4000.0,-150.0,0.0,150.0,4000.0] {
                let mut prev=start;
                assert_eq!(settle_spring(start,end,v,0.0),start);
                for i in 1..=600 {
                    let p=settle_spring(start,end,v,i as f32/1000.0);
                    assert!(p>=start.min(end)-0.0001 && p<=start.max(end)+0.0001);
                    assert!((p-end).abs() <= (prev-end).abs()+0.0001);
                    prev=p;
                }
                assert_eq!(prev,end);
            }
        }
    }
}