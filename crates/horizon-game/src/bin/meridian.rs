//! Meridian: the launcher and the game in one executable on a PC (`horizon_game::meridian_main`).
//! A window, no console: the game's own output goes to `logs/game-output.log` in Meridian's folder.
#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

/// Identifies this executable as the game for launcher imports (as `main.rs` does).
static GAME_IDENTITY: [u8; horizon_mod_package::game_identity::MARK.len()] =
    horizon_mod_package::game_identity::MARK;

fn main() {
    horizon_guest_stack::run_main(|| {
        std::hint::black_box(&GAME_IDENTITY);
        horizon_game::meridian_main();
    });
}
