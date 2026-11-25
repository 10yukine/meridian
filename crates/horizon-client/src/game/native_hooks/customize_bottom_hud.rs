use super::*;

impl Game<'_> {
    pub(in crate::game) fn native_customize_bottom_hud(&mut self, lift: &mut i32) {
        self.fire_customize_bottom_hud(lift);
    }
}
