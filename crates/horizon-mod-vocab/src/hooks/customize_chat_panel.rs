//! The optional top anchor for the in-game chat panel.

pub trait Hooks {
    /// Set `top` to the panel's top edge in scaled GUI pixels. The engine places the
    /// visible wrapped lines there, and keeps focused history above the input box.
    /// `None` preserves the ordinary bottom-anchored layout. Called when chat draws.
    #[hook(side = "client", contract = "listen", cancellable = false)]
    fn customize_chat_panel();
}
