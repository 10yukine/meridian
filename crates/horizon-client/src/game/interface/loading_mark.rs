// game-module-cfg: feature = "horizon-extras"
//! Meridian's mark on the branded loading overlay, where vanilla draws Mojang's logo.

use horizon_client::level_loading::{Ink, LogoFill, logo_layout, north_star};
use mod_api::LoadingOverlayStyle;

/// The launcher's page color, as ARGB; the mark's colors are the launcher's too, with its
/// default accent.
const BACKGROUND: u32 = 0xFF0A_0A0C;

/// Put the launcher's page color behind the overlay (black stays when the Monochrome Logo option
/// is on), and return the North Star centered on a GUI `w` x `h`.
pub(in crate::game) fn brand(
    style: &mut LoadingOverlayStyle,
    dark: bool,
    w: f32,
    h: f32,
) -> Vec<LogoFill> {
    if !dark {
        style.background = BACKGROUND;
    }
    let (_, _, _, logo_height) = logo_layout(w, h);
    let size = logo_height as f32 * 1.25;
    let (left, top) = ((w - size) / 2.0, (h - size) / 2.0);
    let mut fills = Vec::new();
    north_star(|corners, ink| {
        let color = match ink {
            Ink::White => 0xFFFA_FAFA,
            Ink::Accent => 0xFFBB_9AFF,
            Ink::Gray => 0xFF71_717A,
            Ink::Star => 0xFFCE_B6FF,
        };
        fills.push((corners.map(|[x, y]| [left + x * size, top + y * size]), color));
    });
    fills
}
