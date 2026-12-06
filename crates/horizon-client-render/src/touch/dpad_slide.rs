// SPDX-License-Identifier: LGPL-3.0-or-later
// Copyright (C) 2026 fifth_light
// Adapted from TouchController (https://github.com/TouchController/TouchController, commit
// 24a4b41bf3fe), `control/widget/dpad/DPad.kt` (its `SwipeLocking` centre button: `lastDpadDirection`
// and `dpadJumping`), translated from Kotlin to Rust.

//! Sliding a finger from a D-pad arrow onto its centre: the player keeps walking the way the
//! arrow pointed and jumps once on arriving, so one thumb walks and hops without lifting.

/// What a D-pad finger remembers of its slide: the last arrow it was on, and whether it now rests
/// on the centre.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Slide {
    last: [f32; 2],
    centre: bool,
}

impl Slide {
    /// The finger reads `cell` (each axis -1, 0 or 1; `[0, 0]` is the centre). With `enabled`,
    /// returns whether it has just entered the centre from an arrow, which presses jump once;
    /// leaving the centre lets the next entry jump again.
    pub(super) fn update(&mut self, cell: [f32; 2], enabled: bool) -> bool {
        if cell != [0.0; 2] {
            self.last = cell;
            self.centre = false;
            return false;
        }
        let entered = enabled && self.last != [0.0; 2] && !self.centre;
        self.centre = enabled && self.last != [0.0; 2];
        entered
    }

    /// The cell the pad reads for the finger: on the centre, the arrow it came from.
    pub(super) fn walking(&self, cell: [f32; 2]) -> [f32; 2] {
        if self.centre && cell == [0.0; 2] {
            self.last
        } else {
            cell
        }
    }

    /// The finger lifted or landed afresh: nothing is remembered.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_centre_jumps_once_per_entry_and_keeps_the_last_arrow() {
        let mut slide = Slide::default();
        // Landing on the centre with no arrow behind it jumps nothing and walks nowhere.
        assert!(!slide.update([0.0; 2], true));
        assert_eq!(slide.walking([0.0; 2]), [0.0; 2]);
        assert!(!slide.update([0.0, 1.0], true));
        assert!(slide.update([0.0; 2], true));
        assert_eq!(slide.walking([0.0; 2]), [0.0, 1.0]);
        assert!(!slide.update([0.0; 2], true), "still on it");
        // Out to another arrow and back in: a second jump, now walking that arrow's way.
        assert!(!slide.update([1.0, 0.0], true));
        assert_eq!(slide.walking([1.0, 0.0]), [1.0, 0.0]);
        assert!(slide.update([0.0; 2], true));
        assert_eq!(slide.walking([0.0; 2]), [1.0, 0.0]);
        // Disabled (the centre isn't jump), it neither jumps nor walks on.
        slide.reset();
        assert!(!slide.update([0.0, 1.0], false));
        assert!(!slide.update([0.0; 2], false));
        assert_eq!(slide.walking([0.0; 2]), [0.0; 2]);
    }
}
