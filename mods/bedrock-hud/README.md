# Meridian Bedrock HUD

This client-side WASM mod requires a Meridian APK that includes its `customize_chat_panel` and `customize_bottom_hud` engine hooks. It will not load on the earlier APK. Coordinates are on by default; they follow the camera entity and show block coordinates rounded down. The activity paper doll is off by default; enable it in **Options > Mods > Meridian Bedrock HUD > Config**. It uses the local player's model and appears while sprinting, crouching, underwater, swimming, fall flying, flying, or using an item, and for two seconds afterwards. It is hidden while sleeping.

Chat is placed near the upper left by default; turn off **Move chat up** in the mod's settings to restore the usual position. The game still owns message wrapping and fading, focused chat, message clicks, history, keyboard and IME input. The panel hook aligns the focused and unfocused message layout and hit testing; the existing input box stays in the game's usual position. Other mods can also move the chat, so their placement hooks may affect the result.

The hotbar is raised four GUI pixels with its item rendering, status elements, touch targets, and docked inventory button. The XP label retains Meridian's style and follows the four-pixel lift; this mod does not reproduce every detail of the original mods. Tapping selects a slot and holding drops one item; there is no swipe. Disable the mod to restore the game's normal placement.

Build with `cargo horizon-mod build --wasm` using the matching Meridian checkout and toolchain. The packager writes `mod.wasm` and the package manifest's WASM metadata. Install the resulting `.hmod` in the instance's `horizon-mods/` folder and enable it in Mods. Runtime behavior and artwork need verification on a device.
