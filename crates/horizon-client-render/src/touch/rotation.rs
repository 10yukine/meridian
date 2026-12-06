// SPDX-License-Identifier: LGPL-3.0-or-later
// Copyright (C) 2026 fifth_light
// Adapted from TouchController (https://github.com/TouchController/TouchController, commit
// 24a4b41bf3fe), `util/crosshair/CrosshairTargetHelper.kt` (`calculatePlayerRotation`), translated
// from Kotlin to Rust.

//! The yaw and pitch a server is told a tapped use aims along. In the tap schemes the player aims
//! at the finger, not at the middle of the screen, and a server's items (buckets, boats, spawn
//! eggs, the ender eye) act along the rotation `UseItem` carries.

/// The `[yaw, pitch]` in degrees of the unit `direction` (the game's view vectors: yaw 0 looks
/// along +z, positive yaw turns right; pitch -90 looks up). The inverse of `view_vector`.
pub fn ray_rotation(direction: [f64; 3]) -> [f32; 2] {
    let [x, y, z] = direction;
    // A unit vector's pitch is within +-90 degrees, so TouchController's wrap past the poles has
    // nothing to do here; the clamp only keeps rounding past 1.0 from turning into NaN.
    [
        (-x).atan2(z).to_degrees() as f32,
        (-y).clamp(-1.0, 1.0).asin().to_degrees() as f32,
    ]
}

/// What a tapped use sends the server as its rotation: the finger's, in the tap schemes
/// (`crosshair` false) while a world finger aims at `point`, with `ray` the direction through it.
/// `None` is the camera's own: the crosshair schemes, no finger, or a finger at the middle of the
/// screen (a projectile's aim), where nothing needs turning.
pub fn use_rotation(crosshair: bool, point: Option<[f32; 2]>, ray: [f64; 3]) -> Option<[f32; 2]> {
    (!crosshair && point.is_some_and(|p| p != [0.5, 0.5])).then(|| ray_rotation(ray))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::touch::screen_direction;

    /// `Entity.calculateViewVector`, as the game's `view_vector`.
    fn view_vector(yaw: f32, pitch: f32) -> [f64; 3] {
        let (y, p) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
        [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
    }

    #[test]
    fn the_rotation_of_a_view_vector_is_its_own() {
        for (yaw, pitch) in [
            (0.0, 0.0),
            (45.0, 10.0),
            (-170.0, -60.0),
            (170.0, 89.0),
            (90.0, -89.0),
        ] {
            let [y, p] = ray_rotation(view_vector(yaw, pitch));
            assert!(
                (y - yaw).abs() < 1e-3 && (p - pitch).abs() < 1e-3,
                "{yaw} {pitch}"
            );
        }
    }

    #[test]
    fn a_tapped_use_aims_at_the_finger_only_in_the_tap_schemes() {
        // Looking along +z; a quarter of the width right of the middle, at a 90 degree fov and 2:1, is
        // 45 degrees to the right.
        let (yaw, pitch) = (0.0, 0.0);
        let forward = view_vector(yaw, pitch);
        let up = view_vector(yaw, pitch - 90.0);
        let ray = |point| screen_direction(forward, up, point, 2.0, 90.0);
        let right = [0.75, 0.5];
        let [turned, level] = use_rotation(false, Some(right), ray(right)).unwrap();
        assert!(
            (turned - 45.0).abs() < 1e-3 && level.abs() < 1e-3,
            "{turned} {level}"
        );
        // Above the middle looks up (negative pitch).
        let above = [0.5, 0.25];
        assert!(use_rotation(false, Some(above), ray(above)).unwrap()[1] < -20.0);
        // The crosshair schemes, no finger and the middle of the screen keep the camera's.
        assert_eq!(use_rotation(true, Some(right), ray(right)), None);
        assert_eq!(use_rotation(false, None, forward), None);
        assert_eq!(use_rotation(false, Some([0.5, 0.5]), forward), None);
    }
}
