//! Shared portrait toolbar geometry and paint for Settings, Add and Imported.
//! Callers retain their own safe top, navigation, and IME behavior.

use super::ButtonId;
use super::widgets::{HitRect, palette, tabler, truncate_to_fit};
use crate::ui_theme::{Face, Ui, color};

pub(super) const HEIGHT: f32 = 54.0;
pub(super) const INSET: f32 = 6.0;
pub(super) const INK_RAISE: f32 = 4.0;
pub(super) const TAP: f32 = 44.0;

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) x: f32,
    top: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) ink_raise: f32,
}

impl Frame {
    pub(super) fn content(left: f32, top: f32, safe_width: f32) -> Self {
        Self {
            x: left + INSET,
            top,
            width: safe_width - 2.0 * INSET,
            height: HEIGHT,
            ink_raise: INK_RAISE,
        }
    }

    pub(super) fn bottom(self) -> f32 {
        self.top + self.height
    }

    pub(super) fn hit_y(self) -> f32 {
        self.top + (self.height - TAP) * 0.5
    }

    pub(super) fn ink_y(self) -> f32 {
        self.hit_y() - self.ink_raise
    }

    pub(super) fn back(self, id: ButtonId) -> HitRect {
        HitRect {
            id,
            x: self.x,
            y: self.hit_y(),
            w: TAP,
            h: TAP,
        }
    }

    pub(super) fn paint(self, p: &mut Ui, window_w: f32, title: &str) {
        let ink_y = self.ink_y();
        p.rounded(
            0.0,
            0.0,
            window_w,
            self.bottom(),
            0.0,
            color::hex(0x282828, 255),
        );
        let room = (self.width - 2.0 * TAP - 12.0).max(0.0);
        let label = if p.measure(Face::SemiBold, 17.0, ".") <= room {
            truncate_to_fit(p, Face::SemiBold, 17.0, title, room)
        } else {
            String::new()
        };
        let tw = p.measure(Face::SemiBold, 17.0, &label);
        p.text_line(
            Face::SemiBold,
            17.0,
            TAP,
            self.x + (self.width - tw) * 0.5,
            ink_y,
            palette::text(),
            &label,
        );
        tabler(
            p,
            self.x + TAP * 0.5,
            ink_y + TAP * 0.5,
            30.0,
            &["M5 12h14 M5 12l7 -7 M5 12l7 7"],
            palette::text(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_preserves_safe_inset_geometry_and_full_back_target() {
        for (left, top, width) in [(0.0, 8.0, 320.0), (9.0, 26.0, 384.0), (4.5, 37.0, 411.0)] {
            let frame = Frame::content(left, top, width);
            let back = frame.back(ButtonId::SettingsBack);
            assert_eq!(
                (back.x, back.y, back.w, back.h),
                (left + 6.0, top + 5.0, 44.0, 44.0)
            );
            assert_eq!(frame.width, width - 12.0);
            assert_eq!(frame.ink_y(), top + 1.0);
            assert_eq!(frame.bottom(), top + 54.0);
            assert!(back.y >= top && back.y + back.h <= frame.bottom());
        }
    }

    #[test]
    fn compact_settings_override_does_not_move_content_pages() {
        let content = Frame::content(8.0, 24.0, 384.0);
        let settings = Frame {
            height: 56.0,
            ink_raise: 0.0,
            ..content
        };
        assert_eq!(settings.hit_y(), 30.0);
        assert_eq!(settings.ink_y(), 30.0);
        assert_eq!(settings.bottom(), 80.0);
        assert_eq!(content.hit_y(), 29.0);
        assert_eq!(content.ink_y(), 25.0);
        assert_eq!(content.bottom(), 78.0);
    }
}
