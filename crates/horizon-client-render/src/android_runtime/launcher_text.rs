//! Android's own typesetter, only for launcher text that the bundled Latin faces cannot
//! draw before game assets exist. The callback is installed for launcher processes only.
//! Logical Unicode goes to Android unchanged so shaping, direction and script fallback agree
//! for measurement and painting. No device service, disk file, or network connection is used.
use std::sync::OnceLock;

pub struct Line {
    pub advance: f32,
    pub width: u32,
    pub height: u32,
    /// Android StaticLayout's first baseline, measured from the top of the alpha mask.
    pub baseline: i32,
    pub alpha: Vec<u8>,
}
type Shape = fn(&str, &str, u16, u8, bool) -> Option<Line>;
static SHAPE: OnceLock<Shape> = OnceLock::new();
pub fn register(shape: Shape) { let _ = SHAPE.set(shape); }
pub fn available() -> bool { SHAPE.get().is_some() }
pub fn shape(text: &str, locale: &str, quarter_px: u16, face: u8, pixels: bool) -> Option<Line> {
    if text.len() > 8_192 || quarter_px == 0 || quarter_px > 768 || face > 3 { return None; }
    SHAPE.get()?(text, locale, quarter_px, face, pixels)
}
