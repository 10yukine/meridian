//! Meridian's Android entry (`libmeridian.so`). NativeActivity calls [`android_main`], which runs
//! the game with the app's private folder as its game folder and home: saves, options and logs,
//! and the prepared resources at `.local/horizon-client/<version>`, where horizon-prepare writes
//! them on a PC. android-activity sends stdout and stderr to logcat (tag `RustStdoutStderr`).
#![cfg(target_os = "android")]

use horizon_client::launcher_backend::launch::{self, Launch};
use horizon_client::launcher_backend::engines;
#[cfg(not(feature = "offline-qa"))]
use horizon_client::launcher_backend::engines::EngineReport;
#[cfg(not(feature = "offline-qa"))]
use std::ffi::{CStr, CString, OsStr, c_char, c_int, c_void};
#[cfg(not(feature = "offline-qa"))]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use winit::platform::android::activity::AndroidApp;

// Build-Apk.ps1 checks the precompiled ELF's defined dynamic export, not the caller's
// assertion that the Cargo invocation had the gate. This is not a Java or game entry point.
#[cfg(all(meridian_profile_links_build, not(feature = "offline-qa")))]
const _: () = assert!(horizon_client::launcher_backend::profile_recipe::android_links_enabled());

#[cfg(all(meridian_profile_links_build, not(feature = "offline-qa")))]
#[unsafe(no_mangle)]
pub extern "C" fn meridian_profile_links_build_v1() -> u32 {
    1
}

mod activity;
#[cfg(feature = "offline-qa")]
mod offline_qa_ime;
mod input;
mod generated_native_mods;
#[cfg(not(feature = "offline-qa"))]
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
#[cfg(not(feature = "offline-qa"))]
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

/// The launcher, which runs from the main library, calls this in the other engine's one
/// (`dlopen`) to prepare that engine's base files (`later` 1: its music and languages), and
/// gets JSON progress through `report`, whose answer pauses or cancels. 0 when done.
///
/// # Safety
///
/// `home` is the app's folder, NUL-terminated; `report` accepts `ctx` until this returns.
#[cfg(not(feature = "offline-qa"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn meridian_engine_prepare_v1(
    home: *const c_char,
    later: c_int,
    report: EngineReport,
    ctx: *mut c_void,
) -> c_int {
    if home.is_null() {
        return 1;
    }
    // SAFETY: the caller's contract, above.
    let home = unsafe { CStr::from_ptr(home) };
    // A panic must not unwind into the other library.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let home = Path::new(OsStr::from_bytes(home.to_bytes()));
        if later == 0 {
            let engine = engines::root(home, engines::BUILT);
            carry_builtin_mods(&engine);
            carry_exporters(&engine);
        }
        horizon_client::launcher_backend::engine_prepare(home, later != 0, &mut |text| {
            CString::new(text).map_or(0, |text| report(ctx, text.as_ptr()))
        })
    }))
    .unwrap_or(1)
}

// This dynamic symbol is required by the QA package gate and rejected by production packaging.
#[cfg(feature = "offline-qa")]
#[unsafe(no_mangle)]
pub extern "C" fn meridian_offline_qa_build_v1() -> u32 {
    1
}

#[cfg(feature = "offline-qa")]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    if horizon_client::ANDROID_APP.set(app).is_err() {
        return;
    }
    // Only bundled theme tokens and fonts, before the first QA frame. No game startup.
    horizon_game::give_menu_look();
    // No production bootstrap, root, library forwarding, platform hooks or hand-off.
    // Only the stock NativeActivity's own window geometry is read for the QA Add sheet.
    if let Err(error) =
        horizon_client::game::mobile_launcher_host::run_offline_qa(offline_qa_ime::read)
    {
        eprintln!("Meridian Offline QA stopped: {error}");
    }
}

#[cfg(not(feature = "offline-qa"))]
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
    // Where this library's own carried files live: the home itself for the main engine.
    let engine = engines::root(&home, engines::BUILT);
    // Each engine keeps its own pipelines.
    let pipelines = if engines::BUILT == engines::MAIN {
        "vk-pipeline-cache.bin".to_owned()
    } else {
        format!("vk-pipeline-cache-{}.bin", engines::BUILT)
    };
    // SAFETY: no thread of ours reads the environment yet: the game has not started.
    // Android's /data/local/tmp is not the app's to write.
    unsafe {
        std::env::set_var("HORIZON_HOME", &home);
        std::env::set_var("TMPDIR", &tmp);
        // The driver's compiled pipelines, kept for the next process (the vendored wgpu-hal's
        // disk cache): each switch between launcher and game skips compiling them again.
        std::env::set_var("HORIZON_VK_PIPELINE_CACHE", home.join(pipelines));
        if let Some(member) = carry_wasm_std(&engine) {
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
    horizon_client_render::android_runtime::set_launcher_ime_height(activity::launcher_ime_height);
    horizon_client_render::android_runtime::set_safe_insets(activity::safe_insets);
    horizon_client_render::android_runtime::set_launcher_insets(activity::launcher_insets);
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
    carry_builtin_mods(&engine);
    carry_exporters(&engine);
    // The menus' look (colours, sizes, built-in Geist fonts) before the launcher draws its first
    // frame; the game's own start (`horizon_game::main*`) asks again and keeps this one.
    horizon_game::give_menu_look();
    // The launcher and the game each run in a process of their own (winit makes one event loop
    // per process); `launch.json` says which this one is (docs/launcher-spec.md, "Hand-off").
    let launch = launch::take(&home);
    trace_startup(&home, if launch.is_some() { "game" } else { "launcher" });
    horizon_client_render::gfx::safe_start::count_starts(
        &home,
        horizon_client::launcher_backend::VERSION,
        launch.is_some(),
    );
    match launch {
        // The launcher runs only from the main library: the other one was handed a launch it
        // can't read, which is gone now.
        None if engines::BUILT != engines::MAIN => activity::restart(),
        None => {
            horizon_client_render::android_runtime::launcher_text::register(activity::launcher_text);
            horizon_client_render::android_runtime::set_share_profile_card(activity::share_profile_card, activity::profile_card_status);
            horizon_client_render::android_runtime::set_profile_links(activity::share_profile_link, activity::take_profile_link);
            activity::launcher_orientation();
            match horizon_client::game::mobile_launcher_host::run(&home) {
                Ok(true) => activity::restart(),
                Ok(false) => {}
                Err(error) => eprintln!("Meridian: the launcher stopped: {error}"),
            }
        }
        Some(launch) => {
            activity::game_orientation();
            if enter(&home, &launch) {
                let _ = launch::game_started(&home);
                GAME_RUNNING.store(true, Relaxed);
                // SAFETY: registers a plain function, which libc calls as the process exits.
                unsafe { atexit(back_to_launcher) };
                horizon_client::launcher_backend::playtime::bind_game(&home, &launch.profile);
                generated_native_mods::start();
                horizon_client::launcher_backend::playtime::finish_game();
                GAME_RUNNING.store(false, Relaxed);
                launch::game_ended(&home);
            }
            // Back to the launcher once the game ends.
            activity::restart();
        }
    }
    activity::finish_export();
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
    // MeridianActivity didn't load that game's library, or this app has none.
    if launch.game != engines::BUILT {
        eprintln!("Meridian: this library plays {}, not {}", engines::BUILT, launch.game);
        let reason = format!("Minecraft {} could not start. Reinstall Meridian.", launch.game);
        if let Err(error) = launch::refuse(home, &reason) {
            eprintln!("Meridian: {error}");
        }
        return false;
    }
    let engine = engines::root(home, engines::BUILT);
    let args = launch::game_args(home);
    let vanilla_only = launch.vanilla_only
        || launch::stored_named_vanilla(home, &launch.profile).unwrap_or(false);
    if vanilla_only {
        if std::env::var_os("MERIDIAN_GAME_LIBRARY").is_some() {
            eprintln!("Meridian: named Vanilla cannot start a custom game library");
            return false;
        }
        // This library's own built-in mods may be newer than the profile's, after an update.
        launch::renew_named_vanilla_mods(home, &launch.profile, engines::BUILT);
        if let Err(error) = launch::check_named_vanilla_launch(home, &launch.profile, &args) {
            eprintln!("Meridian: named Vanilla launch refused: {error}");
            return false;
        }
    }
    let env = launch::game_env_with_args(home, launch, &args);
    let dir = env.dir;
    if let Err(error) = std::fs::create_dir_all(&dir).and_then(|()| std::env::set_current_dir(&dir))
    {
        eprintln!("Meridian: cannot use profile {}: {error}", launch.profile);
        return false;
    }
    // A new profile plays the way Vanilla does (options, graphics, touch layout).
    if let Err(error) = launch::inherit_settings(home, &dir) {
        eprintln!("Meridian: profile {} keeps the default settings: {error}", launch.profile);
    }
    if vanilla_only {
        launch::seed_named_vanilla_mods(&engine, &dir);
    } else {
        launch::seed_builtin_mods(&engine, &dir);
        #[cfg(not(feature = "offline-qa"))]
        register_inventory_mod(&dir);
    }
    // SAFETY: no thread of ours reads the environment yet: the game has not started.
    unsafe {
        for (key, value) in env.vars {
            std::env::set_var(key, value);
        }
        let native_dir = dir.join("native-libs");
        // Custom native builds are made for the main engine.
        if vanilla_only || engines::BUILT != engines::MAIN {
            std::env::remove_var("HORIZON_NATIVE_MODS_DIR");
        } else if native_dir.join("native-mods.json").is_file() {
            std::env::set_var("HORIZON_NATIVE_MODS_DIR", &native_dir);
        }
    }
    true
}

/// Inventory sorting moved from Extras to this built-in upstream. Keep it for normal Android
/// profiles without changing named Vanilla or the offline UI fixture.
#[cfg(not(feature = "offline-qa"))]
fn register_inventory_mod(dir: &Path) {
    use horizon_client_render::mod_list::ModList;
    let id = horizon_inventory::settings::MOD_ID;
    // Existing preferences migrate through the built-in's own legacy reader. A truly new
    // player gets Meridian's previous sorting default; never override an explicit choice.
    if !dir.join("options.txt").exists() && !dir.join("horizon-extras.txt").exists() {
        let mut list = ModList::load(dir);
        if !list.disabled.contains(id) && list.enabled.insert(id.to_owned()) {
            list.save(dir);
        }
    }
    horizon_game::register_builtin_mod(horizon_game::BuiltinMod {
        built: horizon_inventory::BUILT,
        manifest_toml: horizon_inventory::MANIFEST_TOML,
        entry: horizon_inventory::entry,
        legacy_preferences: horizon_inventory::settings::legacy_preferences,
    });
}
