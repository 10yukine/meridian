//! Non-crashing soft RAM & thermal governor for Android: sheds far terrain (LOD) and
//! temporarily trims streaming render distance when available memory or device thermal
//! headroom drops, restoring step by step once sustained headroom returns, without ever
//! mutating the player's saved `render_distance` on disk.

use std::time::{Duration, Instant};

pub const POLL_INTERVAL: Duration = Duration::from_secs(2);
pub const STEP_DOWN_COOLDOWN: Duration = Duration::from_secs(5);
pub const RECOVERY_HOLD: Duration = Duration::from_secs(30);
pub const STEP_UP_COOLDOWN: Duration = Duration::from_secs(10);
pub const MIN_RENDER_DISTANCE: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemReading {
    pub avail_mib: u64,
    pub total_mib: u64,
}

/// Parses `MemTotal` and `MemAvailable` (KiB -> MiB) from `/proc/meminfo` contents.
pub fn parse_meminfo(text: &str) -> Option<MemReading> {
    let mut total_kib = None;
    let mut avail_kib = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kib = rest
                .trim()
                .strip_suffix("kB")
                .and_then(|n| n.trim().parse::<u64>().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kib = rest
                .trim()
                .strip_suffix("kB")
                .and_then(|n| n.trim().parse::<u64>().ok());
        }
    }
    Some(MemReading {
        avail_mib: avail_kib? / 1024,
        total_mib: total_kib.unwrap_or(0) / 1024,
    })
}

/// Thermal status `>= 3` (`AThermalStatus::SEVERE`) or `< 350 MiB` / `< 12%` available RAM.
pub fn is_pressured(mem: Option<MemReading>, thermal_status: i32) -> bool {
    thermal_status >= 3
        || mem.is_some_and(|m| {
            m.avail_mib < 350 || (m.total_mib > 0 && m.avail_mib * 100 < m.total_mib * 12)
        })
}

/// Thermal status `<= 1` (`LIGHT`) and `>= 500 MiB` / `>= 18%` available RAM.
pub fn is_healthy(mem: Option<MemReading>, thermal_status: i32) -> bool {
    thermal_status <= 1
        && mem.is_none_or(|m| {
            m.avail_mib >= 500 && (m.total_mib == 0 || m.avail_mib * 100 >= m.total_mib * 18)
        })
}

#[derive(Debug, Default)]
pub struct GovernorState {
    last_poll: Option<Instant>,
    last_step_down: Option<Instant>,
    healthy_since: Option<Instant>,
    last_step_up: Option<Instant>,
    pub lod_suppressed: bool,
    pub distance_penalty: i32,
}

impl GovernorState {
    /// Returns the temporary effective render distance without altering saved `base_distance`.
    pub fn effective_distance(&self, base_distance: i32) -> i32 {
        if self.distance_penalty <= 0 || base_distance <= MIN_RENDER_DISTANCE {
            return base_distance;
        }
        (base_distance - self.distance_penalty)
            .max(MIN_RENDER_DISTANCE)
            .min(base_distance)
    }

    /// Whether `observe` would poll at `now`: callers skip their `/proc` and thermal reads until then.
    pub fn due(&self, now: Instant) -> bool {
        self.last_poll
            .is_none_or(|t| now.saturating_duration_since(t) >= POLL_INTERVAL)
    }

    /// Evaluates pressure/recovery on `POLL_INTERVAL`; returns `true` if effective limits changed.
    pub fn observe(
        &mut self,
        now: Instant,
        base_distance: i32,
        has_lod: bool,
        mem: Option<MemReading>,
        thermal_status: i32,
    ) -> bool {
        if !self.due(now) {
            return false;
        }
        self.last_poll = Some(now);

        if is_pressured(mem, thermal_status) {
            self.healthy_since = None;
            if self
                .last_step_down
                .is_some_and(|t| now.saturating_duration_since(t) < STEP_DOWN_COOLDOWN)
            {
                return false;
            }
            if has_lod && !self.lod_suppressed {
                self.lod_suppressed = true;
                self.last_step_down = Some(now);
                return true;
            }
            let current = self.effective_distance(base_distance);
            if current > MIN_RENDER_DISTANCE {
                self.distance_penalty += 1;
                self.last_step_down = Some(now);
                return true;
            }
            return false;
        }

        if !self.lod_suppressed && self.distance_penalty == 0 {
            self.healthy_since = None;
            return false;
        }

        if is_healthy(mem, thermal_status) {
            let since = *self.healthy_since.get_or_insert(now);
            if now.saturating_duration_since(since) < RECOVERY_HOLD {
                return false;
            }
            if self
                .last_step_up
                .is_some_and(|t| now.saturating_duration_since(t) < STEP_UP_COOLDOWN)
            {
                return false;
            }
            if self.distance_penalty > 0 {
                self.distance_penalty -= 1;
                self.last_step_up = Some(now);
                return true;
            }
            if self.lod_suppressed {
                self.lod_suppressed = false;
                self.last_step_up = Some(now);
                return true;
            }
        } else {
            self.healthy_since = None;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_meminfo_values() {
        let sample = "MemTotal:       5728944 kB\nMemFree:         204800 kB\nMemAvailable:   1048576 kB\n";
        assert_eq!(
            parse_meminfo(sample),
            Some(MemReading {
                avail_mib: 1024,
                total_mib: 5594,
            })
        );
        assert_eq!(parse_meminfo("MemTotal: 1000 kB\n"), None);
    }

    #[test]
    fn sheds_lod_before_radius_respects_floor_and_hysteresis() {
        let mut gov = GovernorState::default();
        let t0 = Instant::now();
        let low = Some(MemReading {
            avail_mib: 300,
            total_mib: 4096,
        });
        let high = Some(MemReading {
            avail_mib: 2048,
            total_mib: 4096,
        });

        // Step 1: suppress LOD first
        assert!(gov.observe(t0, 6, true, low, 0));
        assert!(gov.lod_suppressed);
        assert_eq!(gov.distance_penalty, 0);
        assert_eq!(gov.effective_distance(6), 6);

        // Cooldown (< 5 s): no change even if polled >= 2 s later
        assert!(!gov.observe(t0 + Duration::from_secs(2), 6, true, low, 0));
        assert_eq!(gov.effective_distance(6), 6);

        // Step 2 (5 s): trim radius 6 -> 5
        assert!(gov.observe(t0 + Duration::from_secs(5), 6, true, low, 0));
        assert_eq!(gov.effective_distance(6), 5);

        // Step 3 (10 s): trim radius 5 -> 4
        assert!(gov.observe(t0 + Duration::from_secs(10), 6, true, low, 0));
        assert_eq!(gov.effective_distance(6), 4);

        // Floor 4: never trims below MIN_RENDER_DISTANCE
        assert!(!gov.observe(t0 + Duration::from_secs(15), 6, true, low, 3));
        assert_eq!(gov.effective_distance(6), 4);

        // Healthy reading starts 30 s recovery timer without changing immediately
        assert!(!gov.observe(t0 + Duration::from_secs(20), 6, true, high, 0));
        assert!(!gov.observe(t0 + Duration::from_secs(48), 6, true, high, 0));
        assert_eq!(gov.effective_distance(6), 4);

        // After 30 s healthy: step up 4 -> 5
        assert!(gov.observe(t0 + Duration::from_secs(50), 6, true, high, 0));
        assert_eq!(gov.effective_distance(6), 5);

        // 10 s later: step up 5 -> 6
        assert!(gov.observe(t0 + Duration::from_secs(60), 6, true, high, 0));
        assert_eq!(gov.effective_distance(6), 6);
        assert!(gov.lod_suppressed);

        // 10 s later: restore LOD
        assert!(gov.observe(t0 + Duration::from_secs(70), 6, true, high, 0));
        assert!(!gov.lod_suppressed);
    }

    #[test]
    fn is_due_once_per_poll_interval() {
        let mut gov = GovernorState::default();
        let t0 = Instant::now();
        assert!(gov.due(t0));
        gov.observe(t0, 8, false, None, 0);
        assert!(!gov.due(t0 + Duration::from_secs(1)));
        assert!(gov.due(t0 + POLL_INTERVAL));
    }

    #[test]
    fn ignores_moderate_readings_without_changing_state() {
        let mut gov = GovernorState::default();
        let ok = Some(MemReading {
            avail_mib: 1200,
            total_mib: 4096,
        });
        assert!(!gov.observe(Instant::now(), 8, true, ok, 1));
        assert!(!gov.lod_suppressed);
        assert_eq!(gov.effective_distance(8), 8);
    }
}
