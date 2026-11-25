use super::*;

impl Game<'_> {
    pub(in crate::game) fn native_customize_chat_panel(
        &mut self,
        gui_width: i32,
        gui_height: i32,
        focused: bool,
        top: &mut Option<i32>,
    ) {
        self.fire_customize_chat_panel(gui_width, gui_height, focused, top);
    }
}
