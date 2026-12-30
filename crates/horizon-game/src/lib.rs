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

mod look;

/// Identifies an executable as the game for launcher imports, without an API version or build id.
pub const GAME_IDENTITY: [u8; horizon_mod_package::game_identity::MARK.len()] =
    horizon_mod_package::game_identity::MARK;

/// Gives the windows an icon (a PNG). Call it before [`main`]; without it the windows keep the
/// system's default icon. The icon is branding, so the executable gives it, not the platform.
pub fn set_icon_png(png: &'static [u8]) {
    horizon_client::window::set_icon_png(png);
}

/// Gives the page where a player gets the newest launcher, named when the game refuses a folder
/// the launcher never registered. Call it before [`main`]; without it the refusal names no site.
/// The address is the product's, so the executable gives it, not the platform.
pub fn set_launcher_download(page: &'static str) {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    horizon_mod_package::holder::set_launcher_download(page);
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let _ = page;
}

/// Gives the menus the platform's look (tokens and fonts of `horizon-theme`). [`main`] calls it;
/// an executable that starts the game another way (the launcher's native-mod build) calls it
/// before. A second call keeps the first look.
pub fn give_menu_look() {
    look::give_menus();
}

/// Runs the game with the hooks registered so far, and returns when it ends. Register hooks
/// (`horizon_platform::hooks::register`) before calling it. The menus get the platform's look
/// first ([`give_menu_look`]); the engine alone draws vanilla's neutral one.
pub fn main() {
    give_menu_look();
    #[cfg(feature = "controllers")]
    horizon_gamecontroller::register();
    horizon_guest_stack::prepare_main();
    horizon_mod_host::exit_if_compile_child();
    play();
}

/// The game, after the process's own start-up (`prepare_main`, `exit_if_compile_child`).
fn play() {
    horizon_mod_host::register_platform();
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
/// when anything is given on the command line. A version's own program beside the launcher also
/// prepares that version (`MERIDIAN_ENGINE_PREPARE`), and started by hand opens the main
/// program's launcher. Everything else about starting is [`main`]'s.
pub fn meridian_main() {
    horizon_guest_stack::prepare_main();
    horizon_mod_host::exit_if_compile_child();
    #[cfg(windows)]
    if let Some(kind) = std::env::var_os("MERIDIAN_ENGINE_PREPARE") {
        std::process::exit(desktop_hooks::prepare(&kind));
    }
    #[cfg(windows)]
    horizon_client_input::window::set_icon_png(include_bytes!("../../../packaging/icons/meridian-64.png"));
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    horizon_mod_package::holder::enter();
    // Meridian's mark in the game's windows (the launcher's window takes the executable's own
    // icon resource), and the menus' look: the launcher draws with it too, so before it starts.
    set_icon_png(include_bytes!("../icons/meridian-64.png"));
    give_menu_look();
    #[cfg(windows)]
    if std::env::args_os().len() <= 1 && std::env::var_os("HORIZON_RESOURCES").is_none() {
        use horizon_client::launcher_backend::engines::{BUILT, MAIN};
        if BUILT != MAIN {
            return desktop_hooks::open_main_program();
        }
        return desktop_hooks::launcher();
    }
    #[cfg(windows)]
    {
        use horizon_client::launcher_backend::engines::{BUILT, MAIN};
        if BUILT != MAIN {
            // The companion has its own executable path (and thus a separate Shell taskbar
            // group). Load the same native Meridian icon resource as the launcher, rather than
            // relying on the dynamically decoded PNG for that group's visible icon.
            horizon_client_input::window::set_native_icon_resource(1);
        }
    }
    play();
}

#[cfg(windows)]
mod desktop_hooks;

/// A built-in mod compiled into the executable, registered before [`main`].
pub use horizon_mod_host::BuiltinMod;
/// Registers a built-in mod before [`main`] starts the game.
pub use horizon_mod_host::register_builtin as register_builtin_mod;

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
    give_menu_look();
    horizon_guest_stack::prepare_main();
    horizon_mod_host::exit_if_compile_child();
    horizon_mod_host::register_platform();
    let startup = horizon_client::entry::prepare();
    horizon_mod_host::main_with_android_built_mods(mods, slots, built, startup);
}
