use mod_api::{
    ClientHost, ClientTickPreEvent, Corner, CustomizeBottomHudEvent, CustomizeChatPanelEvent,
    DrawContext, Flow, GuiEntity, GuiEntityLook, GuiEntityView, Hooks, Registrar,
    RegistrationContext, RenderGuiPostEvent, RenderGuiPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenRenderBackgroundEvent, SettingSpec, Text,
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

mod layout;
use layout::{BedrockChatLayout, BedrockHudLayout, in_tail};

const COORDINATES: &str = "coordinates";
const DOLL: &str = "paper_doll";
const CHAT: &str = "chat_layout";

#[derive(Default)]
pub struct Mod {
    activity: Mutex<Activity>,
    pending_close: AtomicBool,
    pending_submit: AtomicBool,
    top_left_bottom: AtomicU32,
}

#[derive(Default)]
struct Activity {
    player: Option<mod_api::EntityRef>,
    last_active: Option<u64>,
}

impl Activity {
    fn visible(&mut self, player: mod_api::EntityRef, now: u64, active: bool) -> bool {
        if self.player != Some(player) {
            self.player = Some(player);
            self.last_active = None;
        }
        if active {
            self.last_active = Some(now);
        }
        in_tail(self.last_active, now)
    }
}

fn chat_mode_enabled(host: &dyn ClientHost) -> bool {
    host.setting_bool(CHAT).unwrap_or(true)
}

// The engine's own coordinates HUD hides under reduced debug info (option, rule or server flag),
// so the mod does too; the host reports the effective value.
fn coordinates_shown(host: &dyn ClientHost) -> bool {
    host.setting_bool(COORDINATES).unwrap_or(true) && !host.gui_options().reduced_debug_info
}

fn chat_screen_open(host: &dyn ClientHost) -> bool {
    host.observed_screen_id().is_some_and(|s| s.id == "chat")
}

fn translated(host: &dyn ClientHost, key: &str, fallback: &str) -> String {
    match host.text_string(&Text::translate(key, Vec::new())) {
        Ok(s) if !s.is_empty() && s != key => s,
        _ => fallback.to_owned(),
    }
}

fn draw_send_icon(draw: &mut dyn DrawContext, [sx, sy, sw, sh]: [f32; 4]) {
    // Crisp 13x11 pixel-art speech bubble + right arrow centered in the Send button.
    let ox = (sx + (sw - 13.0) * 0.5).floor();
    let oy = (sy + (sh - 11.0) * 0.5).floor();
    let border = 0xFF2B2B2B;
    let fill = 0xFFFFFFFF;
    let arrow = 0xFF3F3F3F;

    // Outer bubble silhouette + bottom-left tail.
    draw.fill([ox + 1.0, oy, 11.0, 9.0], border);
    draw.fill([ox, oy + 1.0, 13.0, 7.0], border);
    draw.fill([ox + 2.0, oy + 9.0, 3.0, 1.0], border);
    draw.fill([ox + 2.0, oy + 10.0, 2.0, 1.0], border);

    // White bubble interior + tail pixel.
    draw.fill([ox + 1.0, oy + 1.0, 11.0, 7.0], fill);
    draw.fill([ox + 3.0, oy + 8.0, 1.0, 1.0], fill);

    // Right arrow (->) inside the bubble.
    draw.fill([ox + 3.0, oy + 4.0, 7.0, 1.0], arrow);
    draw.fill([ox + 7.0, oy + 2.0, 1.0, 5.0], arrow);
    draw.fill([ox + 8.0, oy + 3.0, 1.0, 3.0], arrow);
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        for (key, default) in [(COORDINATES, true), (DOLL, false), (CHAT, true)] {
            let _ = r.register_setting(SettingSpec::toggle(
                key,
                match key {
                    COORDINATES => "meridian_bedrock_hud.coordinates",
                    DOLL => "meridian_bedrock_hud.paper_doll",
                    _ => "meridian_bedrock_hud.chat_layout",
                },
                default,
            ));
        }
    }

    fn render_gui_pre(&self, host: &dyn ClientHost, _: &mut RenderGuiPreEvent) -> Flow {
        if chat_mode_enabled(host) && chat_screen_open(host) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn customize_chat_panel(
        &self,
        host: &mut dyn ClientHost,
        event: &mut CustomizeChatPanelEvent<'_>,
    ) {
        if !chat_mode_enabled(host) {
            return;
        }
        let insets = host.safe_insets();
        if event.focused {
            let layout = BedrockChatLayout::compute(event.gui_width, event.gui_height, insets);
            *event.top = None;
            *event.left = Some(layout.focused_chat_left);
            *event.max_width = Some(layout.focused_chat_max_width);
            *event.bottom_margin = Some(layout.bottom_margin);
            *event.input_rect = Some(layout.input_text_rect);
            return;
        }
        if !host.playing() {
            return;
        }
        let stack_bottom = f32::from_bits(self.top_left_bottom.load(Ordering::Relaxed));
        let coordinates = coordinates_shown(host);
        let doll = host.setting_bool(DOLL).unwrap_or(false);
        let hud = BedrockHudLayout::compute(
            event.gui_width,
            event.gui_height,
            insets,
            doll,
            coordinates,
        );
        *event.top = Some(BedrockHudLayout::chat_top_with_stack(
            hud.chat_top,
            stack_bottom,
            event.gui_height,
        ));
        *event.left = Some(hud.chat_left);
        *event.max_width = Some(hud.unfocused_chat_max_width);
        *event.bottom_margin = None;
        *event.input_rect = None;
    }

    fn customize_bottom_hud(&self, _: &mut dyn ClientHost, event: &mut CustomizeBottomHudEvent) {
        event.lift = 4;
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if chat_mode_enabled(host) && chat_screen_open(host) {
            self.top_left_bottom.store(0, Ordering::Relaxed);
            return;
        }
        if !host.playing() {
            *self.activity.lock().unwrap_or_else(|e| e.into_inner()) = Activity::default();
            self.top_left_bottom.store(0, Ordering::Relaxed);
            return;
        }
        let Some(player) = host.local_player() else {
            *self.activity.lock().unwrap_or_else(|e| e.into_inner()) = Activity::default();
            self.top_left_bottom.store(0, Ordering::Relaxed);
            return;
        };
        let entity = player.entity();
        if !host.native_corner_shown(Corner::TopLeft) {
            self.top_left_bottom.store(0, Ordering::Relaxed);
            return;
        }
        let doll_enabled = host.setting_bool(DOLL).unwrap_or(false);
        let coords_enabled = coordinates_shown(host);

        let coords_text = if coords_enabled {
            if let Some([x, y, z]) = host.camera_entity().unwrap_or(entity).position(host) {
                let text = Text::translate(
                    "meridian_bedrock_hud.position",
                    vec![
                        Text::literal(format!("{}", x.floor() as i64)),
                        Text::literal(format!("{}", y.floor() as i64)),
                        Text::literal(format!("{}", z.floor() as i64)),
                    ],
                );
                if let Ok(text) = host.text_string(&text) {
                    let width = event.draw.text_width(&text);
                    let box_w = width + 8.0;
                    Some((text, box_w))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let placement = BedrockHudLayout::place_top_left(
            host.safe_insets(),
            doll_enabled,
            coords_text.as_ref().map(|(_, w)| *w),
            |w, h| event.corners.place(Corner::TopLeft, w, h),
        );

        let stored_bottom = if doll_enabled || coords_text.is_some() {
            placement.bottom_y.to_bits()
        } else {
            0
        };
        self.top_left_bottom.store(stored_bottom, Ordering::Relaxed);

        if doll_enabled {
            let pose = entity.pose(host);
            let active = pose != Some("sleeping")
                && (entity.is_sprinting(host).unwrap_or(false)
                    || entity.is_shift_key_down(host).unwrap_or(false)
                    || matches!(pose, Some("swimming" | "fall_flying" | "spin_attack"))
                    || player.abilities(host).is_some_and(|a| a.flying)
                    || entity.eye_fluid(host).flatten().as_deref() == Some("minecraft:water")
                    || host.local_item_use().is_some());
            let now = host.millis();
            let visible = self
                .activity
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .visible(entity, now, active);
            if visible && pose != Some("sleeping") {
                let view = GuiEntityView::new(
                    placement.doll_rect,
                    20.0,
                    0.0625,
                    GuiEntityLook::Turned {
                        yaw: -20.0,
                        pitch: 0.0,
                    },
                );
                let _ = event.draw.entity(&GuiEntity::existing(entity), view);
            }
        } else {
            *self.activity.lock().unwrap_or_else(|e| e.into_inner()) = Activity::default();
        }
        if let Some((text, box_w)) = coords_text {
            event
                .draw
                .fill([placement.position_x, placement.position_y, box_w, 12.0], 0x90000000);
            event.draw.text(
                &text,
                [placement.position_x + 4.0, placement.position_y + 2.0],
                0xffffffff,
                true,
            );
        }
    }

    fn screen_render_background(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenRenderBackgroundEvent<'_>,
    ) {
        if event.screen.id != "chat" || !chat_mode_enabled(host) {
            return;
        }
        let [_, _, w, h] = event.screen.rect;
        let layout =
            BedrockChatLayout::compute(w.round() as i32, h.round() as i32, host.safe_insets());
        let [mx, my] = event.screen.mouse;

        // Dim the world behind the chat screen.
        event.draw.fill([0.0, 0.0, w, h], 0x80000000);

        // Bedrock light-gray top header bar (< Back | Chat).
        let [hx, hy, hw, hh] = layout.header_rect;
        event.draw.fill([hx, hy, hw, hh], 0xFFC6C6C6);
        event.draw.fill([hx, hy, hw, 1.0], 0xFFDFDFDF);
        if hh >= 2.0 {
            event.draw.fill([hx, hy + hh - 2.0, hw, 1.0], 0xFF6B6B6B);
        }
        if hh >= 1.0 {
            event.draw.fill([hx, hy + hh - 1.0, hw, 1.0], 0xFF2B2B2B);
        }
        if layout.hit_back(mx, my) {
            event.draw.fill(layout.back_visual_rect, 0x22000000);
        }
        let back_label = translated(host, "meridian_bedrock_hud.back", "< Back");
        event
            .draw
            .text(&back_label, [layout.back_text_x, 6.0], 0xFF3F3F3F, false);
        let title_label = translated(host, "meridian_bedrock_hud.chat_title", "Chat");
        let title_w = event.draw.text_width(&title_label);
        event
            .draw
            .text(&title_label, [(w - title_w) * 0.5, 6.0], 0xFF3F3F3F, false);

        // Bottom dark bar + white-bordered dark-gray input box.
        event.draw.fill(layout.bottom_bar, 0xCC000000);
        let [ix, iy, iw, ih] = layout.input_frame;
        event.draw.fill([ix, iy, iw, ih], 0xFFFFFFFF);
        if iw > 2.0 && ih > 2.0 {
            event
                .draw
                .fill([ix + 1.0, iy + 1.0, iw - 2.0, ih - 2.0], 0xFF565656);
        }

        // Raised MC-style Send button.
        let [sx, sy, sw, sh] = layout.send_rect;
        event.draw.fill([sx, sy, sw, sh], 0xFF1E1E1E);
        if sw > 2.0 && sh > 2.0 {
            let face = if layout.hit_send(mx, my) {
                0xFFD4D4D4
            } else {
                0xFFC6C6C6
            };
            event
                .draw
                .fill([sx + 1.0, sy + 1.0, sw - 2.0, sh - 2.0], face);
            event.draw.fill([sx + 1.0, sy + 1.0, sw - 2.0, 1.0], 0xFFFFFFFF);
            event.draw.fill([sx + 1.0, sy + 1.0, 1.0, sh - 2.0], 0xFFFFFFFF);
            event
                .draw
                .fill([sx + 1.0, sy + sh - 2.0, sw - 2.0, 1.0], 0xFF555555);
            event
                .draw
                .fill([sx + sw - 2.0, sy + 1.0, 1.0, sh - 2.0], 0xFF555555);
        }
        draw_send_icon(event.draw, layout.send_rect);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        if event.screen.id != "chat" || event.button != 0 || !chat_mode_enabled(host) {
            return Flow::Continue;
        }
        let [_, _, w, h] = event.screen.rect;
        let layout =
            BedrockChatLayout::compute(w.round() as i32, h.round() as i32, host.safe_insets());
        let [mx, my] = event.screen.mouse;
        if layout.hit_back(mx, my) {
            self.pending_close.store(true, Ordering::Relaxed);
            return Flow::Cancel;
        }
        if layout.hit_send(mx, my) {
            self.pending_submit.store(true, Ordering::Relaxed);
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        if self.pending_close.swap(false, Ordering::Relaxed) && chat_screen_open(host) {
            let _ = host.close_screen();
        }
        if self.pending_submit.swap(false, Ordering::Relaxed) && chat_screen_open(host) {
            let _ = host.submit_chat();
        }
    }
}
