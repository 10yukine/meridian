//! Lets client mods adjust the shared bottom HUD and touch targets.

pub trait Hooks {
    /// Called each visible HUD frame with a zero lift in GUI pixels. The game
    /// clamps the result to 0..=16 and to the viewport height.
    #[hook(side = "client", contract = "listen", neoforge = "none")]
    fn customize_bottom_hud();
}
