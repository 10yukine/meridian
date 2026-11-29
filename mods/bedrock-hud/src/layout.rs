const DOLL_TAIL_MS: u64 = 2_000;
const DOLL_W: f32 = 44.0;
const DOLL_H: f32 = 44.0;
const DOLL_SLOT_H: f32 = 46.0;
const POS_H: f32 = 12.0;

pub(crate) fn in_tail(last: Option<u64>, now: u64) -> bool {
    last.is_some_and(|last| now.checked_sub(last).is_some_and(|age| age < DOLL_TAIL_MS))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BedrockHudLayout {
    pub doll_rect: [f32; 4],
    pub position_x: f32,
    pub position_y: f32,
    pub chat_top: i32,
    pub chat_left: i32,
    pub unfocused_chat_max_width: i32,
}

impl BedrockHudLayout {
    pub(crate) fn top_left(insets: [f32; 4], doll_enabled: bool) -> ([f32; 4], f32, f32) {
        let safe_left = insets[0].max(0.0).floor();
        let top_y = if insets[1] > 0.0 {
            insets[1].floor()
        } else {
            2.0
        };
        let position_y = top_y + if doll_enabled { DOLL_SLOT_H } else { 0.0 };
        (
            [safe_left, top_y, safe_left + DOLL_W, top_y + DOLL_H],
            safe_left,
            position_y,
        )
    }

    pub(crate) fn compute(
        width: i32,
        height: i32,
        insets: [f32; 4],
        doll_enabled: bool,
        coordinates_enabled: bool,
    ) -> Self {
        let w = width.max(1) as f32;
        let h = height.max(1) as f32;
        let (doll_rect, position_x, position_y) = Self::top_left(insets, doll_enabled);
        let chat_top = ((position_y + if coordinates_enabled { POS_H } else { 0.0 }).round() as i32)
            .min(height.saturating_sub(1))
            .max(0);
        // Keep unfocused chat clear of the 6 centered top-row touch buttons (`Debug` at 0.375w).
        let buttons_left = 0.375 * w - 0.0335 * h;
        let unfocused_chat_max_width =
            ((buttons_left - 6.0 - position_x - 12.0).floor() as i32).clamp(96, 320);

        Self {
            doll_rect,
            position_x,
            position_y,
            chat_top,
            chat_left: position_x as i32,
            unfocused_chat_max_width,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BedrockChatLayout {
    pub header_rect: [f32; 4],
    pub back_rect: [f32; 4],
    pub back_visual_rect: [f32; 4],
    pub back_text_x: f32,
    pub bottom_bar: [f32; 4],
    pub send_rect: [f32; 4],
    pub input_frame: [f32; 4],
    pub input_text_rect: [i32; 4],
    pub focused_chat_left: i32,
    pub focused_chat_max_width: i32,
    pub bottom_margin: i32,
}

impl BedrockChatLayout {
    pub(crate) fn compute(width: i32, height: i32, insets: [f32; 4]) -> Self {
        let w = width.max(1) as f32;
        let h = height.max(1) as f32;
        let safe_left = insets[0].max(0.0).floor();
        let safe_right = insets[2].max(0.0).floor();
        let header_h = 20.0_f32.min(h);
        let back_w = 56.0_f32.min(w * 0.35);
        let back_text_x = (safe_left + 6.0).max(8.0);
        let bar_h = 24.0_f32.min(h);
        let bar_y = (h - bar_h).max(0.0);
        let send_w = 38.0_f32.min((w - safe_left - safe_right - 28.0).max(20.0));
        let send_x = (w - safe_right - send_w - 3.0)
            .max(safe_left + 24.0)
            .min((w - send_w).max(0.0));
        let send_y = (h - 22.0).max(0.0);
        let send_h = 20.0_f32.min(h);
        let input_x = safe_left.max(3.0);
        let input_w = (send_x - input_x - 3.0).max(20.0);
        let input_text_x = input_x as i32 + 5;
        let input_text_y = (send_y as i32 + 6).max(0);
        let input_text_w = (input_w as i32 - 10).max(10);
        let focused_chat_left = safe_left as i32;
        let focused_chat_max_width = ((w - safe_left - safe_right - 12.0).floor() as i32).max(100);
        Self {
            header_rect: [0.0, 0.0, w, header_h],
            back_rect: [0.0, 0.0, safe_left + back_w, header_h],
            back_visual_rect: [safe_left, 0.0, back_w, header_h],
            back_text_x,
            bottom_bar: [0.0, bar_y, w, bar_h],
            send_rect: [send_x, send_y, send_w, send_h],
            input_frame: [input_x, send_y, input_w, send_h],
            input_text_rect: [input_text_x, input_text_y, input_text_w, 12],
            focused_chat_left,
            focused_chat_max_width,
            bottom_margin: 26,
        }
    }

    pub(crate) fn hit_back(&self, x: f32, y: f32) -> bool {
        contains(self.back_rect, x, y)
    }

    pub(crate) fn hit_send(&self, x: f32, y: f32) -> bool {
        contains(self.send_rect, x, y)
    }
}

fn contains([rx, ry, rw, rh]: [f32; 4], x: f32, y: f32) -> bool {
    x >= rx && x < rx + rw && y >= ry && y < ry + rh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_tail_expires_and_rejects_clock_reversal() {
        assert!(!in_tail(None, 100));
        assert!(in_tail(Some(100), 2_099));
        assert!(!in_tail(Some(100), 2_100));
        assert!(!in_tail(Some(100), 99));
    }

    #[test]
    fn position_keeps_fixed_lowered_height_whenever_paper_doll_is_enabled() {
        let insets = [14.0, 4.0, 18.0, 0.0];
        let with_doll = BedrockHudLayout::compute(602, 270, insets, true, true);
        assert_eq!(with_doll.position_x, 14.0);
        assert_eq!(with_doll.position_y, 50.0);
        assert_eq!(with_doll.chat_top, 62);
        assert_eq!(with_doll.chat_left, 14);
        assert_eq!(with_doll.doll_rect, [14.0, 4.0, 58.0, 48.0]);

        let doll_coords_off = BedrockHudLayout::compute(602, 270, insets, true, false);
        assert_eq!(doll_coords_off.chat_top, 50);

        let no_doll = BedrockHudLayout::compute(602, 270, insets, false, true);
        assert_eq!(no_doll.position_y, 4.0);
        assert_eq!(no_doll.chat_top, 16);

        let desktop = BedrockHudLayout::compute(427, 240, [0.0; 4], false, true);
        assert_eq!(desktop.position_x, 0.0);
        assert_eq!(desktop.position_y, 2.0);
        assert_eq!(desktop.chat_top, 14);
        assert_eq!(desktop.chat_left, 0);

        let tiny = BedrockHudLayout::compute(180, 10, insets, false, true);
        assert_eq!(tiny.chat_top, 9);
        assert_eq!(BedrockHudLayout::compute(180, 0, insets, false, true).chat_top, 0);
    }

    #[test]
    fn unfocused_chat_stops_before_top_center_touch_buttons() {
        for (w, h) in [(602, 270), (600, 270), (427, 240)] {
            for insets in [[14.0, 4.0, 18.0, 0.0], [28.0, 4.0, 18.0, 0.0]] {
                let hud = BedrockHudLayout::compute(w, h, insets, false, true);
                let buttons_left = (0.375 * w as f32 - 0.0335 * h as f32) as i32;
                assert!(
                    hud.chat_left + hud.unfocused_chat_max_width + 12 <= buttons_left,
                    "unfocused chat overlaps top bar on {w}x{h} insets={insets:?}: {} > {buttons_left}",
                    hud.chat_left + hud.unfocused_chat_max_width + 12
                );
            }
        }
    }

    #[test]
    fn bedrock_chat_layout_stays_inside_safe_zone_across_viewports() {
        for (w, h) in [(602, 270), (600, 270), (427, 240), (180, 120)] {
            for insets in [[0.0; 4], [14.0, 4.0, 18.0, 0.0], [28.0, 4.0, 18.0, 0.0]] {
                let safe_left = insets[0];
                let safe_right = insets[2];
                let l = BedrockChatLayout::compute(w, h, insets);
                let [ix, iy, iw, ih] = l.input_frame;
                let [sx, sy, sw, sh] = l.send_rect;
                assert!(ix >= safe_left);
                assert!(ix + iw <= sx, "input frame stops before send on {w}x{h}");
                assert!(
                    sx + sw <= w as f32 - safe_right || w < 100,
                    "send clears safe_right on {w}x{h} insets={insets:?}"
                );
                assert_eq!(iy, sy);
                assert_eq!(ih, sh);

                let [tx, ty, tw, th] = l.input_text_rect;
                assert!(tx as f32 >= ix);
                assert!((tx + tw) as f32 <= ix + iw);
                assert!(ty as f32 >= iy);
                assert!((ty + th) as f32 <= iy + ih);

                assert_eq!(l.focused_chat_left, safe_left as i32);
                assert!(l.back_text_x >= safe_left + 6.0);
                assert!(l.hit_back(safe_left + 4.0, 10.0));
                assert!(!l.hit_back(safe_left + l.back_visual_rect[2] + 1.0, 10.0));
                assert!(l.hit_send(sx + 1.0, sy + 1.0));
                assert!(!l.hit_send(sx - 1.0, sy + 1.0));
                assert_eq!(l.bottom_margin, 26);
            }
        }
    }
}
