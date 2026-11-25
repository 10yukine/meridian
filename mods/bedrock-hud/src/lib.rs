use mod_api::{
    ClientHost, Corner, CustomizeBottomHudEvent, CustomizeChatPanelEvent, GuiEntity, GuiEntityLook,
    GuiEntityView, Hooks, Registrar, RegistrationContext, RenderGuiPostEvent, SettingSpec, Text,
};
use std::sync::Mutex;

mod layout;
use layout::{chat_top, in_tail};

const COORDINATES: &str = "coordinates";
const DOLL: &str = "paper_doll";
const CHAT: &str = "chat_layout";
#[derive(Default)]
pub struct Mod {
    activity: Mutex<Activity>,
    overlay_bottom: Mutex<i32>,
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

    fn customize_chat_panel(
        &self,
        host: &mut dyn ClientHost,
        event: &mut CustomizeChatPanelEvent<'_>,
    ) {
        if (!event.focused && !host.playing()) || !host.setting_bool(CHAT).unwrap_or(true) {
            return;
        }
        let coordinates = host.setting_bool(COORDINATES).unwrap_or(true);
        let doll = host.setting_bool(DOLL).unwrap_or(false);
        let overlay_bottom = if event.focused {
            0
        } else {
            *self
                .overlay_bottom
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        };
        *event.top = Some(chat_top(
            event.gui_height,
            coordinates,
            doll,
            overlay_bottom,
        ));
    }

    fn customize_bottom_hud(&self, _: &mut dyn ClientHost, event: &mut CustomizeBottomHudEvent) {
        event.lift = 4;
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        *self
            .overlay_bottom
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = 0;
        if !host.playing() {
            *self.activity.lock().unwrap_or_else(|e| e.into_inner()) = Activity::default();
            return;
        }
        let Some(player) = host.local_player() else {
            *self.activity.lock().unwrap_or_else(|e| e.into_inner()) = Activity::default();
            return;
        };
        let entity = player.entity();
        if !host.native_corner_shown(Corner::TopLeft) {
            return;
        }
        let mut overlay_bottom = 0;
        if host.setting_bool(COORDINATES).unwrap_or(true) {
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
                    let (x, y) = event.corners.place(Corner::TopLeft, width + 4.0, 12.0);
                    event.draw.fill([x, y, width + 4.0, 12.0], 0x78000000);
                    event.draw.text(&text, [x + 2.0, y + 2.0], 0xffffffff, true);
                    overlay_bottom = (y + 14.0).ceil() as i32;
                }
            }
        }
        if host.setting_bool(DOLL).unwrap_or(false) {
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
                let (x, y) = event.corners.place(Corner::TopLeft, 28.0, 40.0);
                let view = GuiEntityView::new(
                    [x, y, x + 28.0, y + 40.0],
                    20.0,
                    0.0,
                    GuiEntityLook::Turned {
                        yaw: -35.0,
                        pitch: 0.0,
                    },
                );
                if event
                    .draw
                    .entity(&GuiEntity::existing(entity), view)
                    .is_ok()
                {
                    overlay_bottom = overlay_bottom.max((y + 42.0).ceil() as i32);
                }
            }
        } else {
            *self.activity.lock().unwrap_or_else(|e| e.into_inner()) = Activity::default();
        }
        *self
            .overlay_bottom
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = overlay_bottom;
    }
}
