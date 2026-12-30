//! Meridian's launcher on Windows (R1): where it lives, and the platform parts it asks for
//! (`horizon_client_render::android_runtime`, which every platform fills in its own way).
use horizon_client::launcher_backend::{carry, engines, one_launcher};
use horizon_client_render::android_runtime as platform;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Meridian's folder, which the pickers stage their files in.
static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Runs the launcher in `%APPDATA%\Meridian` (never Horizon's own folder) and returns when its
/// window closes.
pub fn launcher() {
    let root = horizon_mod_package::selection::data_dir_with(|k| std::env::var_os(k)).join("Meridian");
    if let Err(error) = std::fs::create_dir_all(&root).and_then(|()| std::env::set_current_dir(&root)) {
        eprintln!("Meridian: cannot use {}: {error}", root.display());
        return;
    }
    // One at a time, before anything of the player's is touched. Games don't take the lock.
    let mut lock = one_launcher::lock(&root);
    // One without a window is closing, which takes it up to 5 s while it prepares a version.
    for _ in 0..40 {
        if lock.is_ok() || one_launcher::show_running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        lock = one_launcher::lock(&root);
    }
    let Ok(_lock) = lock else { return };
    horizon_client::logging::set_game_home(root.clone());
    // Every version's files, each into its folder, at each start: an update brings new ones, and
    // Play seeds its profiles from there.
    for game in engines::offered() {
        carry_files(&root, game);
    }
    install(&root);
    if let Err(error) = horizon_client::game::mobile_launcher_host::run(&root) {
        eprintln!("Meridian: the launcher stopped: {error}");
        // No console to read it in: keep it where the player can send it.
        let logs = root.join("logs");
        let _ = std::fs::create_dir_all(&logs);
        let _ = std::fs::write(logs.join("launcher-error.log"), format!("{error}\n"));
    }
    // A preparation still running stops with the launcher.
    engines::stop_programs();
}

/// The built-in mods and exporters beside `game`'s program go to its folder under `home`.
fn carry_files(home: &Path, game: &str) {
    if let Some(from) = engines::program(game).as_deref().and_then(Path::parent) {
        carry::beside_program(from, &engines::root(home, game));
    }
}

/// This program preparing its version for the launcher, which started it with
/// `MERIDIAN_ENGINE_PREPARE` (`base`, or `later` for the music and languages) and
/// `MERIDIAN_ENGINE_HOME`, and reads its reports on the output. The exit status.
pub fn prepare(kind: &OsStr) -> i32 {
    let later = match kind.to_str() {
        Some("base") => false,
        Some("later") => true,
        _ => return 1,
    };
    let Some(home) = std::env::var_os("MERIDIAN_ENGINE_HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute() && home.is_dir())
    else {
        eprintln!("Meridian: no folder to prepare in");
        return 1;
    };
    if let Err(error) = std::env::set_current_dir(&home) {
        eprintln!("Meridian: cannot use {}: {error}", home.display());
        return 1;
    }
    horizon_client::logging::set_game_home(home.clone());
    if !later {
        carry_files(&home, engines::BUILT);
    }
    let mut report = engines::piped_report(std::io::stdin().lock(), std::io::stdout());
    horizon_client::launcher_backend::engine_prepare(&home, later, &mut report)
}

/// A version's own program started by hand: the launcher is the main one, two folders up from
/// `engines\<version>`. This one never opens its own, older launcher on the player's files.
pub fn open_main_program() {
    let main = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.parent()?.join("Meridian.exe")));
    if let Some(main) = main
        && let Err(error) = std::process::Command::new(&main).spawn()
    {
        eprintln!("Meridian: cannot start {}: {error}", main.display());
    }
}

fn install(root: &Path) {
    let _ = ROOT.set(root.to_owned());
    platform::set_open_link(|url| horizon_client::desktop::open_uri(url).is_ok());
    platform::set_copy_text(|text| horizon_client_input::clipboard::SystemClipboard::default().set_text(text));
    // "Share" on a PC shows the file in its folder.
    platform::set_share_file(|path| {
        Path::new(path)
            .parent()
            .is_some_and(|folder| horizon_client::desktop::open_path(folder).is_ok())
    });
    platform::set_pick_file(|| {
        ROOT.get()
            .is_some_and(|root| horizon_client::launcher_backend::desktop_picker::pick_skin(root.clone()))
    });
    platform::set_pick_import(|_mime, dest, max_bytes| {
        ROOT.get().is_some_and(|root| {
            horizon_client::launcher_backend::desktop_picker::pick_import(
                root.clone(),
                dest.to_owned(),
                max_bytes,
            )
        })
    });
    // No mod compiler: Windows has no wasm module cache to warm (horizon-mod-wasm's `module_cache`
    // keeps it off until Windows folder trust is verified), so precompiling would only delay Play.
}
