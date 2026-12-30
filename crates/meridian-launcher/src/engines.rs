//! The game engines an app can carry. Horizon compiles one Minecraft version into its library,
//! so each version has its own library, its own base files and its own prepared resources.
use crate::{
    Progress, Setup, Stage,
    download_gate::{DownloadGate, Permit, State},
};
use std::{
    ffi::{c_char, c_int, c_void},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

/// What the launcher answers each report of `meridian_engine_prepare_v1`.
pub(crate) const GO_ON: c_int = 0;
pub(crate) const CANCEL: c_int = 1;
pub(crate) const PAUSE: c_int = 2;
pub(crate) const RESUME: c_int = 3;

/// `meridian_engine_prepare_v1`'s callback: `text` is JSON, valid only during the call.
pub type EngineReport = extern "C" fn(ctx: *mut c_void, text: *const c_char) -> c_int;

const STAGES: [(Stage, &str); 4] = [
    (Stage::Check, "check"),
    (Stage::Download, "download"),
    (Stage::Verify, "verify"),
    (Stage::Prepare, "prepare"),
];

pub struct Engine {
    pub game: &'static str,
    /// `horizon_prepare::OUTPUT_VERSION` in that engine's library.
    pub output_version: u32,
    /// Its file name among the app's native libraries.
    pub library: &'static str,
}

/// Newest first: the order New profile offers them in.
pub const ENGINES: [Engine; 2] = [
    Engine { game: "26.4.1", output_version: 6, library: "libmeridian_264.so" },
    Engine { game: "26.3", output_version: 5, library: "libmeridian.so" },
];

/// The engine the launcher runs from, and what a profile, launch or recipe that names no game
/// plays. A literal on Android, where this same code is built into the other engine's library;
/// a desktop or iOS app is its one engine.
pub const MAIN: &str = if cfg!(target_os = "android") {
    "26.3"
} else {
    horizon_core::VANILLA_VERSION
};

/// The game this library was built for.
pub const BUILT: &str = horizon_core::VANILLA_VERSION;

/// serde's default for a saved `game`.
pub(crate) fn main_game() -> String {
    MAIN.into()
}

/// The main game is left out of saved files, so older Meridian releases read them unchanged.
pub(crate) fn is_main(game: &str) -> bool {
    game == MAIN
}

fn find(game: &str) -> Option<&'static Engine> {
    ENGINES.iter().find(|engine| engine.game == game)
}

/// Where everything belonging to `game`'s engine lives, laid out as the main one's is under
/// `home`. `game` comes from saved files and links: only the table's names become paths.
pub fn root(home: &Path, game: &str) -> PathBuf {
    if game == MAIN {
        return home.to_path_buf();
    }
    let name = find(game).map_or("unavailable", |engine| engine.game);
    home.join(".local/engines").join(name)
}

/// The prepared resources `game`'s profiles play with.
pub fn resources_dir(home: &Path, game: &str) -> PathBuf {
    horizon_prepare::resources_dir(&root(home, game), game, None)
}

/// Whether `game`'s base files are complete and current.
pub fn ready(home: &Path, game: &str) -> bool {
    let resources = resources_dir(home, game);
    // This library's own engine: exactly what its preparer checks.
    if game == horizon_core::VANILLA_VERSION {
        return horizon_prepare::check(&root(home, game), &resources)
            .is_ok_and(|missing| missing.is_empty());
    }
    let read = |name: &str| -> Option<serde_json::Value> {
        serde_json::from_slice(&std::fs::read(resources.join(name)).ok()?).ok()
    };
    find(game).is_some_and(|engine| {
        read("horizon-resources.json").is_some_and(|manifest| manifest["minecraft"] == game)
            && read(horizon_prepare::STAMP)
                .is_some_and(|stamp| stamp["output_version"] == engine.output_version)
    })
}

/// The music and languages of `game`'s engine arrived; until then its downloads stay.
pub fn later_done(home: &Path, game: &str) -> bool {
    resources_dir(home, game).join("later-assets.done").is_file()
}

/// The games this app can play, newest first.
pub fn offered() -> Vec<&'static str> {
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    {
        let libraries = crate::real::native_dir().ok();
        ENGINES
            .iter()
            .filter(|engine| {
                engine.game == MAIN
                    || libraries.as_ref().is_some_and(|dir| dir.join(engine.library).is_file())
            })
            .map(|engine| engine.game)
            .collect()
    }
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    {
        vec![horizon_core::VANILLA_VERSION]
    }
}

/// Why a profile of a game this app doesn't have can't be installed or played.
pub fn unavailable(game: &str) -> String {
    format!("This profile needs Minecraft {game}, which this app doesn't include.")
}

fn snapshot(state: &Mutex<Setup>, gate: &DownloadGate) -> String {
    let progress = match &*state.lock().unwrap_or_else(PoisonError::into_inner) {
        Setup::Running(progress) => progress.clone(),
        _ => Progress { stage: Stage::Check, done: 0, total: 0, bytes_per_second: 0, note: None },
    };
    let stage = STAGES.iter().find(|(stage, _)| *stage == progress.stage).map(|(_, name)| name);
    serde_json::json!({
        "stage": stage,
        "done": progress.done,
        "total": progress.total,
        "speed": progress.bytes_per_second,
        "note": progress.note,
        "paused": gate.state() == State::Paused,
    })
    .to_string()
}

/// The engine library's side: runs `work` on a thread of its own, and from the calling thread
/// reports `state` about every 100 ms and applies the answer. `stop` ends what `cancel` and
/// `gate` don't reach. Returns 0, or 1 after reporting `{"error": ...}`.
pub(crate) fn run_reported(
    state: &Mutex<Setup>,
    cancel: &AtomicBool,
    gate: &DownloadGate,
    stop: &dyn Fn(),
    work: impl FnOnce() -> Result<(), String> + Send,
    report: &mut dyn FnMut(&str) -> c_int,
) -> c_int {
    let result = std::thread::scope(|scope| -> Result<(), String> {
        let worker = std::thread::Builder::new()
            .name("engine-prepare".into())
            .spawn_scoped(scope, work)
            .map_err(|e| e.to_string())?;
        loop {
            let finished = worker.is_finished();
            match report(&snapshot(state, gate)) {
                CANCEL => {
                    cancel.store(true, Relaxed);
                    gate.cancel();
                    stop();
                }
                PAUSE => {
                    gate.pause();
                }
                RESUME => {
                    gate.resume();
                }
                _ => {}
            }
            if finished {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        worker
            .join()
            .unwrap_or_else(|_| Err("Preparing Minecraft stopped unexpectedly.".into()))
    });
    match result {
        Ok(()) => 0,
        Err(error) => {
            report(&serde_json::json!({ "error": error }).to_string());
            1
        }
    }
}

/// The launcher's side: writes the engine's progress into `state` (none for the later
/// downloads) and answers from `cancel` and `gate`.
pub(crate) struct Relay<'a> {
    state: Option<&'a Mutex<Setup>>,
    cancel: &'a AtomicBool,
    gate: &'a DownloadGate,
    /// Held until the engine says it paused, so this gate shows Pausing until then.
    permit: Option<Permit<'a>>,
    paused: bool,
    pub(crate) error: Option<String>,
}

impl<'a> Relay<'a> {
    pub(crate) fn new(
        state: Option<&'a Mutex<Setup>>,
        cancel: &'a AtomicBool,
        gate: &'a DownloadGate,
    ) -> Self {
        Self { state, cancel, gate, permit: gate.admit().ok(), paused: false, error: None }
    }

    pub(crate) fn report(&mut self, text: &str) -> c_int {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(text) else {
            return GO_ON;
        };
        if let Some(error) = message["error"].as_str() {
            self.error = Some(error.into());
            return GO_ON;
        }
        if let Some(state) = self.state {
            let number = |key: &str| message[key].as_u64().unwrap_or(0);
            *state.lock().unwrap() = Setup::Running(Progress {
                stage: STAGES
                    .iter()
                    .find(|(_, name)| message["stage"] == *name)
                    .map_or(Stage::Check, |(stage, _)| *stage),
                done: number("done"),
                total: number("total"),
                bytes_per_second: number("speed"),
                note: message["note"].as_str().map(str::to_owned),
            });
        }
        if self.cancel.load(Relaxed) {
            return CANCEL;
        }
        match self.gate.state() {
            State::Cancelled => CANCEL,
            State::Pausing | State::Paused => {
                self.paused = true;
                if message["paused"] == true {
                    self.permit = None;
                }
                PAUSE
            }
            State::Running | State::Complete => {
                if self.permit.is_none() {
                    self.permit = self.gate.admit().ok();
                }
                if std::mem::take(&mut self.paused) { RESUME } else { GO_ON }
            }
        }
    }
}

/// Has `game`'s engine library prepare its base files (`later`: its music and languages),
/// opening it first. Blocks until it is done.
pub(crate) fn prepare_other(
    home: &Path,
    game: &str,
    later: bool,
    mut relay: Relay<'_>,
) -> Result<(), String> {
    let status = call(home, game, later, &mut |text| relay.report(text))?;
    match (status, relay.error.take()) {
        (0, _) if later || ready(home, game) => Ok(()),
        (0, _) => Err(format!("Minecraft {game}'s prepared files are incomplete.")),
        (_, Some(error)) => Err(error),
        _ => Err(format!("Preparing Minecraft {game} failed.")),
    }
}

#[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
fn call(
    _home: &Path,
    game: &str,
    _later: bool,
    _report: &mut dyn FnMut(&str) -> c_int,
) -> Result<c_int, String> {
    Err(unavailable(game))
}

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
fn call(
    home: &Path,
    game: &str,
    later: bool,
    report: &mut dyn FnMut(&str) -> c_int,
) -> Result<c_int, String> {
    use std::{ffi::{CStr, CString}, os::unix::ffi::OsStrExt};
    type Prepare =
        unsafe extern "C" fn(*const c_char, c_int, EngineReport, *mut c_void) -> c_int;

    extern "C" fn relayed(ctx: *mut c_void, text: *const c_char) -> c_int {
        // SAFETY: `ctx` is the `report` below, which outlives the call, and `text` is a string.
        let (report, text) = unsafe {
            (&mut *ctx.cast::<&mut dyn FnMut(&str) -> c_int>(), CStr::from_ptr(text))
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| report(&text.to_string_lossy())))
            .unwrap_or(CANCEL)
    }

    let engine = find(game).ok_or_else(|| unavailable(game))?;
    let failed = || format!("Minecraft {game} could not be loaded. Reinstall Meridian.");
    let cstring = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(|_| failed());
    let library = cstring(&crate::real::native_dir()?.join(engine.library))?;
    let home = cstring(home)?;
    // SAFETY: a library of this APK. It is never closed (its threads and statics live on), and
    // opening it again only counts a reference.
    let handle = unsafe { libc::dlopen(library.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        // SAFETY: `dlerror` returns this thread's last error or null.
        let error = unsafe { libc::dlerror() };
        if !error.is_null() {
            // SAFETY: a non-null `dlerror` result is a string.
            eprintln!("Meridian: {}", unsafe { CStr::from_ptr(error) }.to_string_lossy());
        }
        return Err(failed());
    }
    // SAFETY: `handle` is open and the name is NUL-terminated.
    let symbol = unsafe { libc::dlsym(handle, c"meridian_engine_prepare_v1".as_ptr()) };
    if symbol.is_null() {
        return Err(failed());
    }
    // SAFETY: the export of that name has this signature (meridian-android).
    let prepare: Prepare = unsafe { std::mem::transmute(symbol) };
    let mut report = report;
    // SAFETY: the strings and `report` outlive the call, which reports only before it returns.
    Ok(unsafe {
        prepare(home.as_ptr(), c_int::from(later), relayed, std::ptr::from_mut(&mut report).cast())
    })
}

#[cfg(test)]
pub(crate) fn other() -> &'static Engine {
    ENGINES.iter().find(|engine| engine.game != MAIN).expect("two engines")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_librarys_engine_matches_its_preparer() {
        let engine = find(horizon_core::VANILLA_VERSION).expect("the built game has an engine");
        assert_eq!(engine.output_version, horizon_prepare::OUTPUT_VERSION);
    }

    #[test]
    fn roots_keep_the_main_engine_in_place_and_never_join_an_unknown_name() {
        let home = Path::new("home");
        assert_eq!(root(home, MAIN), home);
        assert_eq!(root(home, other().game), home.join(".local/engines").join(other().game));
        for hostile in ["..", "../..", "/etc", "", "26.3/.."] {
            assert_eq!(root(home, hostile), home.join(".local/engines/unavailable"), "{hostile}");
        }
    }

    #[test]
    fn the_other_engine_is_ready_by_its_manifest_and_stamp() {
        let (game, output) = (other().game, other().output_version);
        let home = crate::launch::NamedVanillaTestRoot::new();
        let home = home.path();
        let resources = resources_dir(home, game);
        assert!(!ready(home, game));
        std::fs::create_dir_all(&resources).unwrap();
        let file = |name: &str, text: String| std::fs::write(resources.join(name), text).unwrap();
        let stamp = |version: u32| format!(r#"{{"output_version":{version}}}"#);
        file("horizon-resources.json", format!(r#"{{"minecraft":"{game}"}}"#));
        assert!(!ready(home, game), "no stamp yet");
        file(horizon_prepare::STAMP, stamp(output - 1));
        assert!(!ready(home, game), "another preparer made it");
        file(horizon_prepare::STAMP, stamp(output));
        assert!(ready(home, game));
        file("horizon-resources.json", format!(r#"{{"minecraft":"{MAIN}"}}"#));
        assert!(!ready(home, game), "another game's files");
    }

    /// The engine's side and the launcher's joined, `work` standing in for a preparation.
    fn joined(
        state: &Mutex<Setup>,
        cancel: &AtomicBool,
        gate: &DownloadGate,
        work: impl FnOnce(&Mutex<Setup>, &AtomicBool, &DownloadGate) -> Result<(), String> + Send,
    ) -> (c_int, Option<String>) {
        let (engine_state, engine_cancel, engine_gate) =
            (Mutex::new(Setup::Needed), AtomicBool::new(false), DownloadGate::default());
        let mut relay = Relay::new(Some(state), cancel, gate);
        let status = run_reported(
            &engine_state,
            &engine_cancel,
            &engine_gate,
            &|| {},
            || work(&engine_state, &engine_cancel, &engine_gate),
            &mut |text| relay.report(text),
        );
        (status, relay.error.take())
    }

    fn until(done: impl Fn() -> bool) {
        let started = std::time::Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(10), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn progress_and_errors_cross_the_callback() {
        let (state, cancel, gate) =
            (Mutex::new(Setup::Needed), AtomicBool::new(false), DownloadGate::default());
        let progress = Progress {
            stage: Stage::Download,
            done: 3,
            total: 9,
            bytes_per_second: 2,
            note: Some("Downloading".into()),
        };
        let sent = progress.clone();
        let got = joined(&state, &cancel, &gate, |engine, _, _| {
            *engine.lock().unwrap() = Setup::Running(sent);
            Err("No space left".into())
        });
        assert_eq!(got, (1, Some("No space left".into())));
        assert_eq!(*state.lock().unwrap(), Setup::Running(progress));
        assert_eq!(joined(&state, &cancel, &gate, |_, _, _| Ok(())), (0, None));
        let panicked = joined(&state, &cancel, &gate, |_, _, _| panic!("engine"));
        assert!(panicked.0 == 1 && panicked.1.is_some());
    }

    #[test]
    fn a_pause_shows_only_once_the_engine_has_paused() {
        let (cancel, gate) = (AtomicBool::new(false), DownloadGate::default());
        let mut relay = Relay::new(None, &cancel, &gate);
        assert!(gate.pause());
        assert_eq!(relay.report(r#"{"paused":false}"#), PAUSE);
        assert_eq!(gate.state(), State::Pausing);
        assert_eq!(relay.report(r#"{"paused":true}"#), PAUSE);
        assert_eq!(gate.state(), State::Paused);
        assert!(gate.resume());
        assert_eq!(relay.report(r#"{"paused":true}"#), RESUME);
        assert_eq!(relay.report(r#"{"paused":false}"#), GO_ON);
        cancel.store(true, Relaxed);
        assert_eq!(relay.report("{}"), CANCEL);
    }

    #[test]
    fn pause_resume_and_cancel_reach_the_engine() {
        let (state, cancel, gate) =
            (Mutex::new(Setup::Needed), AtomicBool::new(false), DownloadGate::default());
        let (started, resumed) = (AtomicBool::new(false), AtomicBool::new(false));
        let got = std::thread::scope(|scope| {
            // The player: pauses, sees it paused, resumes, then cancels.
            scope.spawn(|| {
                until(|| started.load(Relaxed));
                assert!(gate.pause());
                until(|| gate.state() == State::Paused);
                assert!(gate.resume());
                until(|| resumed.load(Relaxed));
                cancel.store(true, Relaxed);
            });
            joined(&state, &cancel, &gate, |_, engine_cancel, engine_gate| {
                started.store(true, Relaxed);
                until(|| engine_gate.state() == State::Paused);
                until(|| engine_gate.state() == State::Running);
                resumed.store(true, Relaxed);
                until(|| engine_cancel.load(Relaxed));
                Err("Setup cancelled. Retry to continue.".into())
            })
        });
        assert_eq!(got, (1, Some("Setup cancelled. Retry to continue.".into())));
    }
}
