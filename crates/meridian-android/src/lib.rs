//! Meridian's Android entry (`libmeridian.so`). NativeActivity calls [`android_main`], which runs
//! the game with the app's private folder as its game folder and home: saves, options and logs,
//! and the prepared resources at `.local/horizon-client/<version>`, where horizon-prepare writes
//! them on a PC. android-activity sends stdout and stderr to logcat (tag `RustStdoutStderr`).
#![cfg(target_os = "android")]

use horizon_client::launcher_backend::{
    launch::{self, Launch},
    profile_dir,
};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use winit::platform::android::activity::AndroidApp;

mod activity;
mod input;
mod generated_native_mods;
mod native_mods;
mod perf;

/// The guest stack Horizon's main thread needs (`horizon_guest_stack`), as `RUST_MIN_STACK` reads it.
const MAIN_STACK: &str = "142606336";
const _: () = assert!(
    horizon_guest_stack::GUEST_STACK_BYTES + horizon_guest_stack::HOST_HEADROOM == 142_606_336
);

/// Runs when Android loads the library, before NativeActivity starts the thread that calls
/// [`android_main`]: android-activity spawns it with std's default stack, so the default becomes
/// the guest stack. The game must run on that thread (its looper is the app's).
// ponytail: every std thread spawned without a stack size now reserves 136 MiB of address space
// (not memory); give android_main its own sized thread if android-activity ever allows it.
#[used]
#[unsafe(link_section = ".init_array")]
static MAIN_STACK_AT_LOAD: extern "C" fn() = {
    extern "C" fn set_main_stack() {
        // SAFETY: runs while the library loads, before any thread of this library exists.
        unsafe { std::env::set_var("RUST_MIN_STACK", MAIN_STACK) };
    }
    set_main_stack
};

/// The game's wasm std member, built with this library (`build.rs`); empty when none was supplied.
const WASM_STD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/horizon-wasm-std.wasm"));
/// Built-in Logical Zoom mod package, built with this library (`build.rs`); empty when none was supplied.
const BUILTIN_LOGICAL_ZOOM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/logical_zoom.hmod"));
/// Precompiled original Horizon exporter classes (`build.rs`); empty when skipped in dev builds.
const PRECOMPILED_EXPORTERS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/exporters.zip"));
/// Built-in hidden Bedrock HUD mod package, built with this library (`build.rs`); empty when none was supplied.
const BUILTIN_BEDROCK_HUD: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/meridian_bedrock_hud.hmod"));

fn carry_file(path: &Path, bytes: &[u8]) -> Option<std::path::PathBuf> {
    if bytes.is_empty() {
        return None;
    }
    if std::fs::read(path).is_ok_and(|current| current == bytes) {
        return Some(path.to_path_buf());
    }
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        eprintln!("Meridian: cannot create {}: {error}", parent.display());
        return None;
    }
    let part = path.with_file_name(format!(
        "{}.part",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    match std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path)) {
        Ok(()) => Some(path.to_path_buf()),
        Err(error) => {
            eprintln!("Meridian: cannot write {}: {error}", path.display());
            None
        }
    }
}

/// Writes [`WASM_STD`] into `home` when that folder's copy differs, and returns its path.
/// `horizon-mod-wasm` reads it there: on Android there is no file beside the executable.
fn carry_wasm_std(home: &Path) -> Option<std::path::PathBuf> {
    let path = home.join("horizon-wasm-std.wasm");
    if WASM_STD.is_empty() && std::env::var_os("MERIDIAN_GAME_LIBRARY").is_some() {
        return path.is_file().then_some(path);
    }
    carry_file(&path, WASM_STD)
}

/// Writes built-in mod packages into `<home>/builtin-mods` when missing or updated.
fn carry_builtin_mods(home: &Path) {
    carry_file(
        &home.join(launch::BUILTIN_MODS_DIR).join("logical_zoom.hmod"),
        BUILTIN_LOGICAL_ZOOM,
    );
    carry_file(
        &home
            .join(launch::BUILTIN_MODS_DIR)
            .join("meridian_bedrock_hud.hmod"),
        BUILTIN_BEDROCK_HUD,
    );
}

/// Unpacks bundled precompiled Horizon exporters into `<home>/exporters` when missing or stale,
/// so first install skips compiling `.java` files with `javac` on the phone.
fn carry_exporters(home: &Path) {
    if PRECOMPILED_EXPORTERS.is_empty() {
        return;
    }
    let mut archive = match zip::ZipArchive::new(std::io::Cursor::new(PRECOMPILED_EXPORTERS)) {
        Ok(archive) => archive,
        Err(error) => {
            eprintln!("Meridian: precompiled exporters archive invalid: {error}");
            return;
        }
    };
    let manifest_bytes = {
        let mut entry = match archive.by_name("manifest.json") {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!("Meridian: precompiled exporters lack manifest.json: {error}");
                return;
            }
        };
        let mut bytes = Vec::new();
        if let Err(error) = std::io::Read::read_to_end(&mut entry, &mut bytes) {
            eprintln!("Meridian: cannot read precompiled exporter manifest: {error}");
            return;
        }
        bytes
    };
    let dest = home.join("exporters");
    if std::fs::read(dest.join("manifest.json")).is_ok_and(|current| current == manifest_bytes)
        && dest.join("server").is_dir()
    {
        return;
    }
    let staging = home.join("exporters.part");
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!("Meridian: cannot read exporter entry {index}: {error}");
                let _ = std::fs::remove_dir_all(&staging);
                return;
            }
        };
        let name = match entry.name() {
            Ok(name) => name.into_owned(),
            Err(error) => {
                eprintln!("Meridian: invalid exporter entry name {index}: {error}");
                let _ = std::fs::remove_dir_all(&staging);
                return;
            }
        };
        if entry.is_dir() {
            continue;
        }
        let valid_name = !name.contains("..")
            && !name.contains('\\')
            && (name == "manifest.json"
                || ((name.starts_with("server/dev/horizonlab/parity/")
                    || name.starts_with("client/dev/horizonlab/parity/"))
                    && name.ends_with(".class")));
        if !valid_name {
            eprintln!("Meridian: refused unexpected exporter entry {name:?}");
            let _ = std::fs::remove_dir_all(&staging);
            return;
        }
        let target = staging.join(&name);
        if let Some(parent) = target.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            eprintln!("Meridian: cannot create {}: {error}", parent.display());
            let _ = std::fs::remove_dir_all(&staging);
            return;
        }
        let mut out = match std::fs::File::create(&target) {
            Ok(file) => file,
            Err(error) => {
                eprintln!("Meridian: cannot create {}: {error}", target.display());
                let _ = std::fs::remove_dir_all(&staging);
                return;
            }
        };
        if let Err(error) = std::io::copy(&mut entry, &mut out) {
            eprintln!("Meridian: cannot unpack {}: {error}", target.display());
            let _ = std::fs::remove_dir_all(&staging);
            return;
        }
    }
    if dest.exists()
        && let Err(error) = std::fs::remove_dir_all(&dest)
    {
        eprintln!("Meridian: cannot replace old {}: {error}", dest.display());
        let _ = std::fs::remove_dir_all(&staging);
        return;
    }
    if let Err(error) = std::fs::rename(&staging, &dest) {
        eprintln!("Meridian: cannot publish {}: {error}", dest.display());
        let _ = std::fs::remove_dir_all(&staging);
    }
}

/// The game runs in this process: an exit before it returns is a crash (the crash handler and the
/// game's errors end the process with `std::process::exit`).
static GAME_RUNNING: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
    fn _exit(status: std::ffi::c_int) -> !;
}

/// Flushes Rust stdio and terminates the process directly without running `__cxa_finalize` / C++
/// destructors against live Android UI or ART JIT threads during launcher/game hand-off.
fn exit_process_now() -> ! {
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let _ = std::io::Write::flush(&mut std::io::stderr());
    unsafe { _exit(0) }
}

/// Back to the launcher when the game ends the process itself (a crash); the launcher says so
/// (`launch::closed_unexpectedly`).
extern "C" fn back_to_launcher() {
    if GAME_RUNNING.load(Relaxed) {
        activity::restart();
    }
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    eprintln!("Meridian: android_main");
    let Some(home) = app.internal_data_path() else {
        eprintln!("Meridian: Android gave the app no internal data folder");
        return;
    };
    let tmp = home.join("tmp");
    if let Err(error) = std::fs::create_dir_all(&tmp).and_then(|()| std::env::set_current_dir(&home)) {
        eprintln!("Meridian: cannot use {}: {error}", home.display());
        return;
    }
    // SAFETY: no thread of ours reads the environment yet: the game has not started.
    // Android's /data/local/tmp is not the app's to write.
    unsafe {
        std::env::set_var("HORIZON_HOME", &home);
        std::env::set_var("TMPDIR", &tmp);
        // The driver's compiled pipelines, kept for the next process (the vendored wgpu-hal's
        // disk cache): each switch between launcher and game skips compiling them again.
        std::env::set_var("HORIZON_VK_PIPELINE_CACHE", home.join("vk-pipeline-cache.bin"));
        if let Some(member) = carry_wasm_std(&home) {
            std::env::set_var("HORIZON_WASM_STD", member);
        }
    }
    if horizon_client::ANDROID_APP.set(app).is_err() {
        // winit makes one event loop per process; a fresh process gets a fresh one.
        eprintln!("Meridian: activity started again in a running process; exiting for a fresh one");
        exit_process_now();
    }
    // Controllers and mice reach the game through this hook, not as winit's fake touches.
    winit::platform::android::set_input_hook(input::hook);
    horizon_client_render::android_runtime::set_pointer_capture(activity::capture_pointer);
    horizon_client_render::android_runtime::set_open_link(activity::open_link);
    horizon_client_render::android_runtime::set_pick_file(activity::pick_skin);
    horizon_client_render::android_runtime::set_pick_import(activity::pick_import);
    horizon_client_render::android_runtime::set_save_screenshot(activity::save_screenshot);
    horizon_client_render::android_runtime::set_copy_text(activity::copy_text);
    horizon_client_render::android_runtime::set_ime_height(activity::ime_height);
    horizon_client_render::android_runtime::set_safe_insets(activity::safe_insets);
    horizon_client_render::android_runtime::set_share_file(activity::share_file);
    horizon_client_render::android_runtime::set_exit_reasons(activity::exit_reasons);
    horizon_client_render::android_runtime::set_vibrate(activity::vibrate);
    horizon_client_render::android_runtime::set_tick(activity::tick);
    horizon_client_render::android_runtime::set_multicast(activity::multicast);
    horizon_client_render::android_runtime::set_gyroscope(activity::gyroscope, activity::take_gyro);
    horizon_protocol::set_name_servers(activity::dns_servers);
    horizon_client_render::android_runtime::set_perf_hooks(
        perf::frame_hint,
        perf::suspend_frame_hint,
        perf::thermal_status,
        perf::thermal_headroom,
        activity::max_refresh_rate,
        perf::set_window_frame_rate,
    );
    horizon_client_render::android_runtime::set_mod_compiler(
        horizon_mod_wasm::installed_needs_compile,
        horizon_mod_wasm::precompile_installed,
    );
    carry_builtin_mods(&home);
    carry_exporters(&home);
    // The launcher and the game each run in a process of their own (winit makes one event loop
    // per process); `launch.json` says which this one is (docs/launcher-spec.md, "Hand-off").
    let launch = launch::take(&home);
    trace_startup(&home, if launch.is_some() { "game" } else { "launcher" });
    match launch {
        None => match horizon_client::game::mobile_launcher_host::run(&home) {
            Ok(true) => activity::restart(),
            Ok(false) => {}
            Err(error) => eprintln!("Meridian: the launcher stopped: {error}"),
        },
        Some(launch) => {
            if enter(&home, &launch) {
                let _ = launch::game_started(&home);
                GAME_RUNNING.store(true, Relaxed);
                // SAFETY: registers a plain function, which libc calls as the process exits.
                unsafe { atexit(back_to_launcher) };
                generated_native_mods::start();
                GAME_RUNNING.store(false, Relaxed);
                launch::game_ended(&home);
            }
            // Back to the launcher once the game ends.
            activity::restart();
        }
    }
    // Ending the process when the game ends keeps Android from reusing it for the next launch.
    exit_process_now();
}

/// A developer's switch: with `files/startup-trace` present, this start writes its timeline
/// (`HORIZON_STARTUP_TRACE`, Chrome trace events) to `files/startup-trace-<which>.json`.
fn trace_startup(home: &Path, which: &str) {
    if home.join("startup-trace").exists() {
        // SAFETY: no thread of ours reads the environment yet: nothing has started.
        unsafe {
            std::env::set_var(
                "HORIZON_STARTUP_TRACE",
                home.join(format!("startup-trace-{which}.json")),
            );
        }
    }
}

/// The game folder and account the launcher chose, as `--game-dir` and `--session-file` give
/// them on a computer: the profile's folder, the resources every profile shares, the account.
fn enter(home: &Path, launch: &Launch) -> bool {
    let dir = profile_dir(home, &launch.profile);
    if let Err(error) = std::fs::create_dir_all(&dir).and_then(|()| std::env::set_current_dir(&dir))
    {
        eprintln!("Meridian: cannot use profile {}: {error}", launch.profile);
        return false;
    }
    // A new profile plays the way Vanilla does (options, graphics, touch layout).
    if let Err(error) = launch::inherit_settings(home, &dir) {
        eprintln!("Meridian: profile {} keeps the default settings: {error}", launch.profile);
    }
    launch::seed_builtin_mods(home, &dir);
    // SAFETY: no thread of ours reads the environment yet: the game has not started.
    unsafe {
        std::env::set_var("HORIZON_RESOURCES", launch::resources_dir(home));
        if launch.session {
            std::env::set_var("HORIZON_SESSION_FILE", launch::session_file(home));
        }
        if let Some(name) = &launch.name {
            std::env::set_var("HORIZON_PLAYER_NAME", name);
            // The skin this offline name chose on the launcher's Skins page, as a desktop
            // launcher hands one over.
            if let Some((skin, slim)) = launch::offline_skin(home, name) {
                std::env::set_var("HORIZON_OFFLINE_SKIN", skin);
                std::env::set_var(
                    "HORIZON_OFFLINE_SKIN_MODEL",
                    if slim { "slim" } else { "classic" },
                );
            }
        }
        // The game's arguments from Settings: Android starts the app without any.
        let args = launch::game_args(home);
        if !args.is_empty() {
            std::env::set_var("HORIZON_EXTRA_ARGS", args.join("\n"));
        }
        let native_dir = dir.join("native-libs");
        if native_dir.join("native-mods.json").is_file() {
            std::env::set_var("HORIZON_NATIVE_MODS_DIR", &native_dir);
        }
    }
    true
}
