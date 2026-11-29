//! The optional top anchor and focused input layout for the in-game chat panel.

pub trait Hooks {
    /// Set `top` to the panel's top edge in scaled GUI pixels. The engine places the
    /// visible wrapped lines there, and keeps focused history above the input box.
    /// `None` preserves the ordinary bottom-anchored layout.
    /// Set `left` to shift the panel's left edge in scaled GUI pixels (`None` keeps x = 0).
    /// Set `max_width` to override the chat wrapping width in GUI pixels before chat scale
    /// (`None` keeps vanilla chat width).
    /// Set `bottom_margin` to override the focused panel's bottom clearance in GUI pixels
    /// (`None` keeps vanilla's 40 GUI px margin).
    /// Set `input_rect` to `[x, y, width, height]` in GUI pixels to place the focused
    /// `ChatScreen` text-field box and suppress the vanilla full-width bottom fill strip
    /// so a mod can draw its own input chrome (`None` keeps vanilla's bottom bar).
    /// Called when chat draws.
    #[hook(side = "client", contract = "listen", cancellable = false)]
    fn customize_chat_panel(
        gui_width: i32,
        gui_height: i32,
        focused: bool,
        top: &mut Option<i32>,
        left: &mut Option<i32>,
        max_width: &mut Option<i32>,
        bottom_margin: &mut Option<i32>,
        input_rect: &mut Option<[i32; 4]>,
    );
}
