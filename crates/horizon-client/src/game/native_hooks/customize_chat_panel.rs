use super::*;

impl Game<'_> {
    pub(in crate::game) fn native_customize_chat_panel(
        &mut self,
        call: mod_api::__private::CustomizeChatPanelCall<'_>,
    ) {
        self.fire_customize_chat_panel(call);
    }
}
