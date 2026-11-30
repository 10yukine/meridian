//! The game as the platform runs it, for an executable to start (docs/layers.md, "How a Horizon
//! crate plugs in"). The official executable (`horizon-official`, Horizon layer) registers its
//! hooks (`horizon_platform::hooks`) and then calls [`main`]; it never names an engine crate.
//!
//! An executable built on it:
//!
//! ```ignore
//! static GAME_IDENTITY: [u8; horizon_game::GAME_IDENTITY.len()] = horizon_game::GAME_IDENTITY;
//!
//! fn main() {
//!     horizon_game::run_main(|| {
//!         std::hint::black_box(&GAME_IDENTITY);
//!         my_crate::register();
//!         horizon_game::main();
//!     });
//! }
//! ```
//!
//! The platform's own parts register here, in [`main`], as they leave the engine (layer plan M6).
#![forbid(unsafe_code)]

/// Identifies an executable as the game for launcher imports, without an API version or build id.
pub const GAME_IDENTITY: [u8; horizon_mod_package::game_identity::MARK.len()] =
    horizon_mod_package::game_identity::MARK;

/// Runs the game with the hooks registered so far, and returns when it ends. Register hooks
/// (`horizon_platform::hooks::register`) before calling it.
pub fn main() {
    horizon_guest_stack::prepare_main();
    horizon_mod_host::exit_if_compile_child();
    play();
}

/// The game, after the process's own start-up (`prepare_main`, `exit_if_compile_child`).
fn play() {
    let startup = horizon_client::entry::prepare();
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    std::hint::black_box(&horizon_mod_package::holder::CAPABILITY);
    if let Some(dir) = std::env::var_os("HORIZON_NATIVE_MODS_DIR").map(std::path::PathBuf::from)
        && dir.join("native-mods.json").is_file()
    {
        horizon_mod_host::run_with_native_dir(&dir, startup);
    } else {
        horizon_mod_host::main_with(Vec::new(), &[], &[], startup);
    }
}

/// Meridian's executable on a PC: the launcher when started by hand (no arguments, no
/// `HORIZON_RESOURCES`), the game when the launcher starts it again (Play sets that variable) or
/// when anything is given on the command line. Everything else about starting is [`main`]'s.
pub fn meridian_main() {
    horizon_guest_stack::prepare_main();
    horizon_mod_host::exit_if_compile_child();
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    horizon_mod_package::holder::enter();
    #[cfg(windows)]
    if std::env::args_os().len() <= 1 && std::env::var_os("HORIZON_RESOURCES").is_none() {
        return desktop_hooks::launcher();
    }
    play();
}

#[cfg(windows)]
mod desktop_hooks;

/// Establish the executable main thread stack before initialization.
pub use horizon_guest_stack::prepare_main as prepare_main_stack;
/// Run an executable's whole `main` on a main thread stack the guest fits on.
pub use horizon_guest_stack::run_main;

/// Types used by the generated Android native-mod entry point.
#[cfg(target_os = "android")]
pub use horizon_mod_host::{BuiltMod, ModEntry, SlotListener};

/// Start an Android game with the native inventory embedded in its custom library.
#[cfg(target_os = "android")]
pub fn main_with_android_built_mods(
    mods: Vec<ModEntry>,
    slots: &[SlotListener],
    built: &'static [BuiltMod],
) {
    horizon_guest_stack::prepare_main();
    horizon_mod_host::exit_if_compile_child();
    let startup = horizon_client::entry::prepare();
    horizon_mod_host::main_with_android_built_mods(mods, slots, built, startup);
}
