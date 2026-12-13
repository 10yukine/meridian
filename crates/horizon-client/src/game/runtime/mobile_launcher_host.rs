// game-module-cfg: any(target_os = "android", windows)
// game-module-visibility: pub
//! Meridian's launcher on Android and on Windows (`docs/launcher-spec.md`, "Hand-off"): the launcher screens
//! (`horizon_client::mobile_launcher`) in a process of their own, before any game starts. Play
//! writes the hand-off (`launcher_backend::launch`); the platform then starts the app again, and
//! that process plays. On Windows (R1) the same host runs in a window of its own: Play starts
//! the game as a child process of this same executable and the launcher steps aside until it ends.
use super::*;
use horizon_client::launcher_backend::{
    Account, AppearanceSync, ImportKind, Real, Setup, Stage, VANILLA, VERSION, controls_art,
    diagnostics, files,
    launch::{self, Launch},
    native_mods, profile_dir,
};
#[cfg(target_os = "android")]
use horizon_client::mobile_launcher::SafeInsets;
#[cfg(windows)]
use horizon_client::mobile_launcher::CursorKind;
use horizon_client::mobile_launcher::{Action, MobileLauncher, PendingOpenPrompt};
use horizon_client::ui_theme::Ui;
use horizon_client_render::android_runtime;
use horizon_client_render::gamepad::{Button, PadState};
use winit::event::{MouseButton, Touch, TouchPhase};

/// The game's arguments from Settings as the game reads them (`Options::validate`): one it
/// doesn't take stops Play here, with the reason, instead of the game closing as it starts.
fn check_game_args(args: &[String]) -> std::result::Result<(), String> {
    if args.is_empty() {
        return Ok(());
    }
    let mut command = std::process::Command::new("horizon");
    command.args(args);
    let launch = horizon_mod_package::selection::LaunchArguments::for_command(&command)
        .map_err(|e| e.to_string())?;
    crate::game::Options::validate(launch)
        .map(drop)
        .map_err(|e| e.to_string())
}

/// How fast a controller moves the pointer at full tilt, in window pixels a second.
const PAD_SPEED: f64 = 1100.0;
/// Stick tilt below this doesn't move the pointer.
const PAD_DEADZONE: f32 = 0.25;
/// How long Play waits for the control artwork and cache worker. The game reads the artwork once
/// at start, so a start before it lands keeps the plain labelled buttons for the whole session.
const MAX_FILE_WAIT: Duration = Duration::from_secs(10);
/// How long Play waits for a sign-in it restarted before it says why it can't start.
const PLAY_SIGN_IN_WAIT: Duration = Duration::from_secs(30);
/// How far a finger or mouse drag moves, in UI pixels, before it scrolls instead of tapping
/// (Android's touch slop is 8 dp).
const DRAG: f64 = 8.0;
/// Synthetic [`Finger::id`] used while dragging with the left mouse button on Windows.
#[cfg(windows)]
const MOUSE_DRAG_ID: u64 = u64::MAX;

/// The finger followed: where it went down and last was (physical pixels), and whether it has
/// started scrolling, so it doesn't tap where it lifts.
struct Finger {
    id: u64,
    down: (f64, f64),
    last: (f64, f64),
    dragging: bool,
}

enum GameFiles {
    Pending,
    Writing(std::thread::JoinHandle<()>),
    Done,
}

enum FileTransferOutcome {
    Message(String),
    ImportedMod {
        profile_id: String,
        mod_id: String,
        message: String,
    },
    ExportedWorld(String),
}

struct PendingImport {
    kind: ImportKind,
    dest: &'static str,
    profile_id: String,
    profile_dir: std::path::PathBuf,
}

struct FileTransferJob {
    job: std::thread::JoinHandle<std::result::Result<FileTransferOutcome, String>>,
}

struct Host {
    root: std::path::PathBuf,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    gui: UiResources,
    screen: MobileLauncher,
    /// The pointer (or finger) in physical pixels.
    pointer: (f64, f64),
    finger: Option<Finger>,
    /// The phone's keyboard is up for a text field.
    keyboard: bool,
    /// How far the keyboard covers the window, in pixels (polled: the window doesn't shrink).
    ime: u32,
    /// The display cutout's insets (left, top, right, bottom) in pixels, as last given to the
    /// launcher: the window reaches under a notch, the controls stay clear of it. `None` until
    /// the first frame gives them.
    #[cfg(target_os = "android")]
    cutout: Option<[u32; 4]>,
    /// The controller last time, and when the pointer last moved by it: its cursor shows while
    /// it's in use, a finger hides it.
    pad: PadState,
    pad_used: Option<Instant>,
    last_tick: Instant,
    /// Input (or a change) since the last frame: the next one draws at once.
    dirty: bool,
    /// When the next frame is due without input.
    next_frame: Instant,
    settings: Settings,
    /// Play was pressed and the hand-off written.
    play: bool,
    game_files: GameFiles,
    mod_compile: Option<std::thread::JoinHandle<()>>,
    mod_warmed_profile: Option<String>,
    /// The Play press already restarted the compile once after a finished one: a mod that can't
    /// compile (or a cache that can't be written) must not hold Play on "Compiling mods…" forever.
    play_compile_retried: bool,
    diagnostics_export:
        Option<std::thread::JoinHandle<std::result::Result<std::path::PathBuf, String>>>,
    pending_import: Option<PendingImport>,
    pending_open_probe: Option<
        std::thread::JoinHandle<
            std::result::Result<(files::StagedFile, std::path::PathBuf), String>,
        >,
    >,
    staged_open: Option<(files::StagedFile, std::path::PathBuf)>,
    file_transfer: Option<FileTransferJob>,
    play_requested_at: Option<Instant>,
    /// Play was pressed while the account's sign-in had failed (no network at launch): it was
    /// restarted, and Play goes on when it's ready.
    play_pending: Option<Instant>,
    /// The game, while it plays: the launcher's window is hidden until it ends (a PC).
    #[cfg(windows)]
    child: Option<std::process::Child>,
    /// Ctrl is held, without Alt (a PC's shortcuts).
    #[cfg(windows)]
    ctrl: bool,
    /// Last PC pointer icon applied to the window (`Default`, `Pointer`, or `Text`).
    #[cfg(windows)]
    cursor: CursorKind,
    started: Instant,
    shown: bool,
    runtime_warmed: bool,
    error: Option<Box<dyn std::error::Error>>,
}

/// Shows the launcher in `root` (the app's folder) until the player plays or leaves: true when
/// the hand-off for the game is written.
pub fn run(root: &std::path::Path) -> Result<bool> {
    let started = Instant::now();
    horizon_client::spans::startup::init(started);
    // Horizon's look, as the game's start gives it (`entry::start`): with it the design
    // system's fonts, built in, so the launcher's text shows before any game files exist.
    crate::entry::horizon_look::give();
    let settings = Settings::load(&Game::options_path());
    // The player's language, from the strings compiled in: there may be no prepared ones yet.
    horizon_client::lang::set(horizon_client::lang::Language::load(
        &[],
        &settings.language,
    ));
    let backend = Real::new(root.to_path_buf());
    eprintln!(
        "Meridian: launcher backend after {} ms",
        started.elapsed().as_millis()
    );
    let mut screen = MobileLauncher::new(Box::new(backend));
    screen.set_pack_root(root.to_path_buf());
    // A PC's shell: the sidebar, the account at the top right, Play on Home.
    #[cfg(windows)]
    screen.set_desktop(true);
    if launch::closed_unexpectedly(root) {
        screen.note(horizon_client::launcher_backend::i18n::tr(
            "The game closed unexpectedly last time.",
        ));
    }
    // Text and fills are all the launcher draws: no game textures, unless its pixel font or a
    // non-Geist language needs the prepared pack's font sheets (Unifont).
    let gui = UiResources {
        atlas: if screen.needs_full_atlas() {
            full_atlas(root).unwrap_or_else(|_| HudAtlas::launcher())
        } else {
            HudAtlas::launcher()
        },
        panorama: Arc::new(horizon_client::gfx::panorama::Faces::colour([0; 4])),
        splashes: Arc::from(""),
    };
    eprintln!(
        "Meridian: launcher atlas after {} ms",
        started.elapsed().as_millis()
    );
    let mut host = Host {
        root: root.to_path_buf(),
        window: None,
        renderer: None,
        gui,
        screen,
        pointer: (0.0, 0.0),
        finger: None,
        keyboard: false,
        ime: 0,
        #[cfg(target_os = "android")]
        cutout: None,
        pad: PadState::default(),
        pad_used: None,
        last_tick: Instant::now(),
        dirty: true,
        next_frame: Instant::now(),
        settings,
        play: false,
        game_files: GameFiles::Pending,
        mod_compile: None,
        mod_warmed_profile: None,
        play_compile_retried: false,
        diagnostics_export: None,
        pending_import: None,
        pending_open_probe: None,
        staged_open: None,
        file_transfer: None,
        play_requested_at: None,
        play_pending: None,
        #[cfg(windows)]
        child: None,
        #[cfg(windows)]
        ctrl: false,
        #[cfg(windows)]
        cursor: CursorKind::Default,
        started,
        shown: false,
        runtime_warmed: false,
        error: None,
    };
    let result = super::event_loop::new_event_loop()?.run_app(&mut host);
    // Do not let a normal launcher exit interrupt an import transaction.
    if let Some(transfer) = host.file_transfer.take() {
        let _ = transfer.job.join();
    }
    result?;
    host.error.map_or(Ok(host.play), Err)
}

/// A PC lays the launcher out at 1024x576 dp and scales it to the window (1024x576 is 1.0,
/// 1280x720 is 1.25, 1920x1080 is 1.875): the same page at any 16:9 size.
#[cfg(windows)]
fn desktop_density(size: winit::dpi::PhysicalSize<u32>) {
    if size.width == 0 || size.height == 0 {
        return;
    }
    let density = horizon_client::mobile_launcher::desktop_density(size.width, size.height);
    horizon_client::ui_theme::set_min_density(density);
    horizon_client::ui_theme::set_max_density(density);
}

/// The atlas of the prepared game files, the pack's font sheets in it.
fn full_atlas(root: &std::path::Path) -> Result<HudAtlas> {
    Ok(HudAtlas::build(
        &horizon_assets::resource_source::ResourceSource::directory(launch::resources_dir(root)),
    )?)
}

impl Host {
    fn size(&self) -> [u32; 2] {
        self.renderer
            .as_ref()
            .map_or([1280, 720], |r| [r.config.width, r.config.height])
    }

    /// A batch of the window's size; while the keyboard is up, the screens lay out above it.
    fn batch(&self) -> HudBatch {
        let size = self.size();
        let mut batch = HudBatch::new(size, self.settings.gui_scale_inputs());
        if self.ime > 0 {
            batch.height = (size[1].saturating_sub(self.ime) as f32 / batch.scale)
                .floor()
                .max(1.0);
        }
        batch
    }

    /// `f` over a Ui of the visible area, the cursor where the pointer is.
    fn with_ui<R>(&mut self, f: impl FnOnce(&mut MobileLauncher, &mut Ui) -> R) -> R {
        let mut batch = self.batch();
        let cursor = (
            self.pointer.0 as f32 / batch.scale,
            self.pointer.1 as f32 / batch.scale,
        );
        let mut ui = Ui::new(&self.gui.atlas, &mut batch, cursor);
        let result = f(&mut self.screen, &mut ui);
        ui.finish();
        result
    }

    fn draw(&mut self) {
        if self.renderer.is_none() {
            return;
        }
        let mut batch = self.batch();
        {
            let cursor = (
                self.pointer.0 as f32 / batch.scale,
                self.pointer.1 as f32 / batch.scale,
            );
            let mut ui = Ui::new(&self.gui.atlas, &mut batch, cursor);
            self.screen.draw(&mut ui);
            ui.finish();
        }
        if self.pad_used.is_some() {
            // The controller's pointer: a white square in a dark frame.
            let (x, y) = (
                self.pointer.0 as f32 / batch.scale,
                self.pointer.1 as f32 / batch.scale,
            );
            for (r, color) in [(4.0, 0xFF08_020F), (2.5, 0xFFFF_FFFF)] {
                batch.fill_quad(
                    &self.gui.atlas,
                    [
                        [x - r, y - r],
                        [x + r, y - r],
                        [x + r, y + r],
                        [x - r, y + r],
                    ],
                    color,
                );
            }
        }
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let mut frame = loading_frame(&batch);
        // A launcher pop-up blurs the page behind it (`MobileLauncher` marks where: `blur_at`), at
        // vanilla's default menu blur.
        if batch.blur_at > 0 {
            frame.menu_blur = Some(5.0);
        }
        match renderer.render(&frame) {
            Ok(true) => {
                if !std::mem::replace(&mut self.shown, true) {
                    eprintln!(
                        "Meridian: launcher shown after {} ms",
                        self.started.elapsed().as_millis()
                    );
                }
            }
            // Not shown (the first frame often isn't, nor one in the background): the glyphs
            // it rasterized never reached the atlas, so draw them again next frame.
            Ok(false) => horizon_client::ui_theme::reset_atlas(),
            Err(e) => eprintln!("Meridian: launcher frame failed: {e}"),
        }
    }

    fn click(&mut self, event_loop: &ActiveEventLoop) {
        if self.play_requested_at.is_some() {
            return;
        }
        // Any click means the player moved on from the wait for sign-in.
        self.play_pending = None;
        match self.with_ui(|screen, ui| screen.click(ui)) {
            Some(Action::Play) => {
                if self.file_transfer.is_some()
                    || self.pending_import.is_some()
                    || self.pending_open_probe.is_some()
                    || self.staged_open.is_some()
                {
                    self.screen.note("Finish the file import before playing.");
                    return;
                }
                if self.screen.pack_download_busy() {
                    self.screen
                        .note("Wait for the pack download to finish before playing.");
                    return;
                }
                if let Err(error) = check_game_args(&launch::game_args(&self.root)) {
                    self.screen.game_args_refused(error);
                    return;
                }
                self.screen.start_play_appearance_sync();
                self.play_compile_retried = false;
                let profile_dir = horizon_client::launcher_backend::profile_dir(
                    &self.root,
                    &self.screen.backend().selected_profile(),
                );
                launch::seed_builtin_mods(&self.root, &profile_dir);
                self.prepare_game_files();
                if self.mod_compile.is_some() {
                    self.screen.set_compiling_mods(true);
                    self.screen.note(horizon_client::launcher_backend::i18n::tr(
                        "Compiling mods…",
                    ));
                } else if android_runtime::mods_need_compile(&profile_dir) {
                    let compile_dir = profile_dir.clone();
                    match std::thread::Builder::new()
                        .name("Meridian mod compile".into())
                        .spawn(move || android_runtime::precompile_mods(&compile_dir))
                    {
                        Ok(job) => {
                            self.play_compile_retried = true;
                            self.mod_compile = Some(job);
                            self.screen.set_compiling_mods(true);
                            self.screen.note(horizon_client::launcher_backend::i18n::tr(
                                "Compiling mods…",
                            ));
                        }
                        Err(error) => {
                            eprintln!("Meridian: mod compile worker not started: {error}");
                        }
                    }
                }
                let writing_files =
                    matches!(&self.game_files, GameFiles::Writing(job) if !job.is_finished());
                let appearance_pending =
                    !matches!(self.screen.play_appearance_sync(), AppearanceSync::Idle);
                if self.mod_compile.is_some()
                    || writing_files
                    || appearance_pending
                    || self.diagnostics_export.is_some()
                    || self.file_transfer.is_some()
                {
                    self.play_requested_at.get_or_insert_with(Instant::now);
                    if self.mod_compile.is_none() && !appearance_pending {
                        self.screen.note(horizon_client::launcher_backend::i18n::tr(
                            "Finishing game files…",
                        ));
                    }
                } else {
                    self.hand_off(event_loop);
                }
            }
            Some(Action::OpenUrl(url)) => {
                if !android_runtime::open_link(&url) {
                    eprintln!("Meridian: no browser opened the sign-in page");
                }
            }
            Some(Action::CopyText(text)) => {
                if !android_runtime::copy_text(&text) {
                    eprintln!("Meridian: no clipboard to copy the game log to");
                }
            }
            Some(Action::ExportDiagnostics) => self.start_diagnostics_export(),
            Some(Action::PickSkin) => {
                if !android_runtime::pick_file() {
                    self.screen.no_file_picker();
                }
            }
            Some(Action::ImportFile(kind)) => self.start_import(kind),
            Some(Action::ConfirmPendingOpen) => self.confirm_pending_open(),
            Some(Action::CancelPendingOpen) => self.cancel_pending_open(),
            Some(Action::ExportWorld(world)) => self.start_world_export(world),
            Some(Action::Quit) => event_loop.exit(),
            None => {}
        }
        if self.screen.needs_full_atlas()
            && !horizon_client::ui_theme::pack_font_ready(&self.gui.atlas)
            && matches!(self.screen.backend().setup(), Setup::Ready)
        {
            self.use_full_atlas();
        }
        // A tap on a field brings the keyboard back even after Back put it away.
        self.sync_keyboard(true);
    }

    /// The pixel font turned on: the launcher's atlas has no font sheets, so the full one is
    /// built and a renderer made for it (about a second, once), as the loading screen swaps its
    /// atlas. Without one, the launcher's atlas stays, with its modern font.
    fn use_full_atlas(&mut self) {
        let (Ok(atlas), Some(window)) = (full_atlas(&self.root), self.window.clone()) else {
            return;
        };
        // A window takes one surface at a time (Android: ERROR_NATIVE_WINDOW_IN_USE_KHR).
        if let Some(renderer) = &mut self.renderer {
            renderer.release_surface();
        }
        match loading_renderer(
            window,
            false,
            Some(&atlas),
            Some(&self.gui.panorama),
            self.renderer.as_ref(),
            self.settings.horizon.api,
            false,
        ) {
            Ok(renderer) => {
                self.renderer = Some(renderer);
                self.gui.atlas = atlas;
                // The new atlas is where the old one was: its glyphs are drawn again.
                horizon_client::ui_theme::reset_atlas();
            }
            Err(error) => {
                eprintln!("Meridian: no renderer for the pixel font: {error}");
                if let Some(renderer) = &mut self.renderer
                    && let Err(error) = renderer.recreate_surface()
                {
                    eprintln!("Meridian: the launcher's surface did not come back: {error}");
                }
            }
        }
    }

    /// Check the Bedrock art first, since replacing it can invalidate the prepared data file.
    fn prepare_game_files(&mut self) {
        if !matches!(self.game_files, GameFiles::Pending)
            || !matches!(self.screen.backend().setup(), Setup::Ready)
        {
            return;
        }
        let root = self.root.clone();
        let resources = launch::resources_dir(&root);
        let job = std::thread::Builder::new()
            .name("Meridian game files".into())
            .spawn(move || {
                let art = match controls_art::fetch(&resources) {
                    Ok(count) => {
                        eprintln!("Meridian: control artwork: {count} files");
                        true
                    }
                    Err(error) => {
                        eprintln!("Meridian: control artwork: {error}");
                        false
                    }
                };
                horizon_threads::idle_current();
                // The data file only once the art is settled: replacing art invalidates it.
                if art {
                    let started = Instant::now();
                    match controls_art::write_prepared_cache(&resources) {
                        Ok(true) => eprintln!(
                            "Meridian: launcher wrote horizon-data.bin in {} ms",
                            started.elapsed().as_millis()
                        ),
                        Ok(false) => {}
                        Err(error) => eprintln!("Meridian: launcher cache not written: {error}"),
                    }
                }
                // ~340 MB that only preparing used, rebuilt locally if it runs again.
                launch::drop_prepare_scratch(&root);
            });
        self.game_files = match job {
            Ok(job) => GameFiles::Writing(job),
            Err(error) => {
                eprintln!("Meridian: game files worker not started: {error}");
                GameFiles::Done
            }
        };
    }

    /// Precompiles enabled wasm mods (including built-in Smooth Zoom) quietly in the background
    /// once the first launcher frame is on screen, so tapping Play doesn't wait to compile.
    fn warm_mods_in_background(&mut self) {
        if !self.shown
            || self.mod_compile.is_some()
            || self.screen.backend().runtime_busy()
            || matches!(
                self.screen.backend().setup(),
                Setup::Running(p) if p.stage == Stage::Prepare
            )
        {
            return;
        }
        let selected = self.screen.backend().selected_profile();
        if self.mod_warmed_profile.as_deref() == Some(selected.as_str()) {
            return;
        }
        self.mod_warmed_profile = Some(selected.clone());
        let dir = profile_dir(&self.root, &selected);
        launch::seed_builtin_mods(&self.root, &dir);
        if !android_runtime::mods_need_compile(&dir) {
            return;
        }
        let compile_dir = dir;
        match std::thread::Builder::new()
            .name("Meridian mod precompile".into())
            .spawn(move || {
                horizon_threads::idle_current();
                let started = Instant::now();
                android_runtime::precompile_mods(&compile_dir);
                eprintln!(
                    "Meridian: background mod precompile finished in {} ms",
                    started.elapsed().as_millis()
                );
            }) {
            Ok(job) => self.mod_compile = Some(job),
            Err(error) => {
                eprintln!("Meridian: background mod precompile not started: {error}");
            }
        }
    }

    /// Writes the redacted diagnostics ZIP off the UI thread so large crash reports don't drop
    /// frames. JNI calls (`exit_reasons`, `share_file`) stay on this thread so the short-lived
    /// worker never attaches permanently to the JVM.
    fn start_diagnostics_export(&mut self) {
        if self.diagnostics_export.is_some() {
            return;
        }
        let root = self.root.clone();
        let exits = android_runtime::exit_reasons();
        let backend = self.screen.backend();
        let players: Vec<String> = backend
            .accounts()
            .into_iter()
            .map(|a| match a {
                Account::Microsoft { name } | Account::Ely { name } | Account::Offline { name } => {
                    name
                }
            })
            .collect();
        let profiles: Vec<String> = backend
            .profiles()
            .into_iter()
            .filter(|p| p.id != VANILLA)
            .map(|p| p.name)
            .collect();
        // ponytail: mirrors `Real::export_diagnostics` so ZIP I/O runs off the UI thread without
        // locking `MobileLauncher`'s `Box<dyn Backend>`; unify if `Backend` gains an async export.
        let job = std::thread::Builder::new()
            .name("Meridian diagnostics".into())
            .spawn(move || {
                let extras = if exits.is_empty() {
                    Vec::new()
                } else {
                    vec![("android-exits.txt", exits)]
                };
                let hide = diagnostics::Hide {
                    players: &players,
                    profiles: &profiles,
                };
                diagnostics::export(&root, &extras, &hide)
            });
        match job {
            Ok(job) => self.diagnostics_export = Some(job),
            Err(error) => self
                .screen
                .diagnostics_saved(Err(format!("Could not start export: {error}"))),
        }
    }

    fn poll_diagnostics_export(&mut self) {
        if !self
            .diagnostics_export
            .as_ref()
            .is_some_and(|job| job.is_finished())
        {
            return;
        }
        let Some(job) = self.diagnostics_export.take() else {
            return;
        };
        let exported = job
            .join()
            .unwrap_or_else(|_| Err("Diagnostics export stopped unexpectedly.".into()));
        let outcome = match exported {
            Ok(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "diagnostics.zip".into());
                if path.to_str().is_some_and(android_runtime::share_file) {
                    Ok(name)
                } else {
                    Err(horizon_client::launcher_backend::i18n::tr(if cfg!(windows) {
                        "Couldn't open the folder"
                    } else {
                        "Couldn't open the share sheet"
                    })
                    .into())
                }
            }
            Err(error) => Err(error),
        };
        self.screen.diagnostics_saved(outcome);
        self.dirty = true;
    }

    fn start_import(&mut self, kind: ImportKind) {
        const DEST: &str = "picked-import.bin";
        if self.pending_import.is_some() || self.file_transfer.is_some() {
            return;
        }
        for suffix in ["", ".part", ".name", ".cancelled", ".error", ".error.part"] {
            let _ = std::fs::remove_file(self.root.join(format!("{DEST}{suffix}")));
        }
        let (mime, max_bytes) = match kind {
            ImportKind::World | ImportKind::ResourcePack => {
                ("application/zip", files::MAX_PACK_BYTES)
            }
            ImportKind::ShaderPack | ImportKind::Mod | ImportKind::NativeBundle => {
                ("*/*", files::MAX_PACK_BYTES)
            }
            ImportKind::TouchLayout => ("*/*", files::MAX_TOUCH_LAYOUT_BYTES),
        };
        if android_runtime::pick_import(mime, DEST, max_bytes) {
            let profile_id = self.screen.import_profile(kind);
            let profile_dir = profile_dir(&self.root, &profile_id);
            self.pending_import = Some(PendingImport {
                kind,
                dest: DEST,
                profile_id,
                profile_dir,
            });
        } else {
            self.screen.file_transfer_finished(Some(Err(
                "No file picker is available on this device.".into(),
            )));
        }
    }

    fn start_world_export(&mut self, world: String) {
        if self.pending_import.is_some() || self.file_transfer.is_some() {
            return;
        }
        let root = self.root.clone();
        let profile_home = profile_dir(&self.root, &self.screen.backend().selected_profile());
        let job = std::thread::Builder::new()
            .name("Meridian world export".into())
            .spawn(move || {
                files::export_world(&root, &profile_home, &world)
                    .map(|p| FileTransferOutcome::ExportedWorld(p.to_string_lossy().into_owned()))
            });
        match job {
            Ok(job) => {
                self.file_transfer = Some(FileTransferJob { job });
            }
            Err(error) => {
                self.screen
                    .file_transfer_finished(Some(Err(format!("Could not start export: {error}"))));
            }
        }
    }

    fn remove_pending_open_files(&self) {
        let _ = std::fs::remove_file(self.root.join("pending-open.bin"));
        let _ = std::fs::remove_file(self.root.join("pending-open.name"));
    }

    fn spawn_import_job(
        &mut self,
        kind: ImportKind,
        src: std::path::PathBuf,
        name_path: std::path::PathBuf,
        profile_id: String,
        profile_dir: std::path::PathBuf,
        display_name: String,
    ) {
        let mod_job = if kind == ImportKind::Mod {
            match self.screen.backend().import_mod_job(
                profile_id.clone(),
                src.clone(),
                display_name.clone(),
            ) {
                Ok(job) => Some(job),
                Err(error) => {
                    let _ = std::fs::remove_file(&src);
                    let _ = std::fs::remove_file(&name_path);
                    self.screen.file_transfer_finished(Some(Err(error)));
                    return;
                }
            }
        } else {
            None
        };
        let app_root = self.root.clone();
        let job = std::thread::Builder::new()
            .name("Meridian file import".into())
            .spawn(move || {
                let res = match kind {
                    ImportKind::World => files::import_world(&src, &profile_dir, &display_name)
                        .map(|folder| {
                            FileTransferOutcome::Message(format!("Imported world: {folder}"))
                        }),
                    ImportKind::ResourcePack => {
                        files::import_resource_pack(&src, &profile_dir, &display_name).map(|name| {
                            FileTransferOutcome::Message(format!("Imported resource pack: {name}"))
                        })
                    }
                    ImportKind::ShaderPack => {
                        files::import_shader_pack(&src, &profile_dir, &display_name).map(|name| {
                            FileTransferOutcome::Message(format!("Imported shader pack: {name}"))
                        })
                    }
                    ImportKind::Mod => mod_job.expect("mod import job")().map(|imported| {
                        FileTransferOutcome::ImportedMod {
                            profile_id,
                            mod_id: imported.id,
                            message: format!("Imported mod: {}", imported.name),
                        }
                    }),
                    ImportKind::NativeBundle => {
                        let apk_stamp = std::env::var("MERIDIAN_APK_STAMP").ok();
                        native_mods::import_native_bundle(
                            &src,
                            &app_root,
                            &profile_dir,
                            VERSION,
                            apk_stamp.as_deref(),
                        )
                        .map(|_| {
                            FileTransferOutcome::Message(
                                "Native build installed. Play this profile to use it.".into(),
                            )
                        })
                    }
                    ImportKind::TouchLayout => horizon_client_render::touch::pojav::import_file(
                        &src,
                        &profile_dir,
                        &display_name,
                    )
                    .map(FileTransferOutcome::Message),
                };
                let _ = std::fs::remove_file(&src);
                let _ = std::fs::remove_file(&name_path);
                res
            });
        match job {
            Ok(job) => {
                self.file_transfer = Some(FileTransferJob { job });
            }
            Err(error) => {
                self.screen
                    .file_transfer_finished(Some(Err(format!("Could not start import: {error}"))));
            }
        }
        self.dirty = true;
    }

    fn confirm_pending_open(&mut self) {
        let Some((staged, bin_path)) = self.staged_open.take() else {
            self.screen.file_transfer_finished(None);
            return;
        };
        let profile_id = self.screen.import_profile(staged.kind);
        let profile_dir = profile_dir(&self.root, &profile_id);
        let name_path = self.root.join("pending-open.name");
        self.spawn_import_job(
            staged.kind,
            bin_path,
            name_path,
            profile_id,
            profile_dir,
            staged.display_name,
        );
    }

    fn cancel_pending_open(&mut self) {
        self.staged_open = None;
        self.remove_pending_open_files();
        self.dirty = true;
    }

    fn poll_file_transfer(&mut self) {
        if let Some(pending) = &self.pending_import {
            let cancelled = self.root.join(format!("{}.cancelled", pending.dest));
            if cancelled.is_file() {
                let _ = std::fs::remove_file(&cancelled);
                self.pending_import = None;
                self.screen.file_transfer_finished(None);
                self.dirty = true;
                return;
            }
            let err_file = self.root.join(format!("{}.error", pending.dest));
            if err_file.is_file() {
                let msg = std::fs::read_to_string(&err_file)
                    .ok()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Could not read the selected file.".to_owned());
                let _ = std::fs::remove_file(&err_file);
                self.pending_import = None;
                self.screen.file_transfer_finished(Some(Err(msg)));
                self.dirty = true;
                return;
            }
            let picked = self.root.join(pending.dest);
            if picked.is_file() {
                let pending = self.pending_import.take().unwrap();
                let name_path = self.root.join(format!("{}.name", pending.dest));
                let display_name = files::read_staged_name(&name_path, "import");
                self.spawn_import_job(
                    pending.kind,
                    picked,
                    name_path,
                    pending.profile_id,
                    pending.profile_dir,
                    display_name,
                );
            }
        }
        if self
            .pending_open_probe
            .as_ref()
            .is_some_and(|job| job.is_finished())
            && let Some(job) = self.pending_open_probe.take()
        {
            match job
                .join()
                .unwrap_or_else(|_| Err("Could not inspect incoming file.".into()))
            {
                Ok((staged, bin_path)) => {
                    self.screen.set_pending_open(PendingOpenPrompt {
                        kind: staged.kind,
                        display_name: staged.display_name.clone(),
                        detail: staged.detail.clone(),
                        replaces: staged.replaces,
                    });
                    self.staged_open = Some((staged, bin_path));
                }
                Err(error) => {
                    self.remove_pending_open_files();
                    self.screen.file_transfer_finished(Some(Err(error)));
                }
            }
            self.dirty = true;
        } else if self.pending_import.is_none()
            && self.file_transfer.is_none()
            && self.pending_open_probe.is_none()
            && self.staged_open.is_none()
            && !self.screen.has_pending_open()
        {
            let bin = self.root.join("pending-open.bin");
            if bin.is_file() {
                let name_path = self.root.join("pending-open.name");
                let profile_home =
                    profile_dir(&self.root, &self.screen.import_profile(ImportKind::Mod));
                match std::thread::Builder::new()
                    .name("Meridian stage probe".into())
                    .spawn(move || {
                        let display_name = files::read_staged_name(&name_path, "incoming.zip");
                        files::classify_staged_file(&bin, &display_name, &profile_home)
                            .map(|s| (s, bin))
                    }) {
                    Ok(job) => self.pending_open_probe = Some(job),
                    Err(error) => {
                        self.remove_pending_open_files();
                        self.screen.file_transfer_finished(Some(Err(format!(
                            "Could not inspect incoming file: {error}"
                        ))));
                        self.dirty = true;
                    }
                }
            }
        }
        if !self
            .file_transfer
            .as_ref()
            .is_some_and(|ft| ft.job.is_finished())
        {
            return;
        }
        let Some(ft) = self.file_transfer.take() else {
            return;
        };
        let res = ft
            .job
            .join()
            .unwrap_or_else(|_| Err("File transfer stopped unexpectedly.".into()));
        let outcome = match res {
            Ok(FileTransferOutcome::Message(msg)) => Ok(msg),
            Ok(FileTransferOutcome::ImportedMod {
                profile_id,
                mod_id,
                message,
            }) => {
                self.screen.local_mod_imported(&profile_id, &mod_id);
                self.mod_warmed_profile = None;
                Ok(message)
            }
            Ok(FileTransferOutcome::ExportedWorld(path_str)) => {
                let name = std::path::Path::new(&path_str)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "world.zip".into());
                if android_runtime::share_file(&path_str) {
                    Ok(format!("Exported: {name}"))
                } else {
                    Err(horizon_client::launcher_backend::i18n::tr(if cfg!(windows) {
                        "Couldn't open the folder"
                    } else {
                        "Couldn't open the share sheet"
                    })
                    .into())
                }
            }
            Err(e) => Err(e),
        };
        self.screen.refresh_profile_pack_files();
        self.screen.file_transfer_finished(Some(outcome));
        self.dirty = true;
    }

    /// The selected profile with the account's session or offline name, for the next process.
    fn hand_off(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = check_game_args(&launch::game_args(&self.root)) {
            self.screen.game_args_refused(error);
            return;
        }
        let backend = self.screen.backend();
        let session = match backend.game_session() {
            Ok(session) => session,
            // The online account isn't ready: a failed start-up sign-in is restarted and Play
            // goes on when it's done (`poll_play_pending`); otherwise the note says why.
            Err(error) => {
                eprintln!("Meridian: not playing yet: {error}");
                let i18n = horizon_client::launcher_backend::i18n::tr;
                if self.screen.retry_sign_in() {
                    self.play_pending = Some(Instant::now());
                    self.screen.note(i18n("Signing in… Play starts when it's ready."));
                } else {
                    self.screen.note(i18n(&error));
                }
                self.dirty = true;
                return;
            }
        };
        let name = match backend.account() {
            Some(Account::Offline { name }) if session.is_none() => Some(name),
            _ => None,
        };
        let launch = Launch {
            profile: backend.selected_profile(),
            name,
            session: session.is_some(),
        };
        // A PC plays in a child process and the launcher stays: only the session is written.
        #[cfg(windows)]
        {
            let _ = event_loop;
            if let Err(error) = self.spawn_game(&launch, session.as_ref()) {
                eprintln!("Meridian: could not start the game: {error}");
                self.screen.note(format!("Could not start the game: {error}"));
            }
        }
        #[cfg(not(windows))]
        match launch::write(&self.root, &launch, session.as_ref()) {
            Ok(()) => {
                self.play = true;
                event_loop.exit();
            }
            Err(error) => eprintln!("Meridian: could not hand the game its profile: {error}"),
        }
    }

    /// Play waiting on a restarted sign-in: goes on once there is a session, and says why if the
    /// sign-in ends without one or takes over `PLAY_SIGN_IN_WAIT`.
    fn poll_play_pending(&mut self, event_loop: &ActiveEventLoop) {
        let Some(at) = self.play_pending else { return };
        let backend = self.screen.backend();
        let Err(error) = backend.game_session() else {
            self.play_pending = None;
            self.hand_off(event_loop);
            return;
        };
        let sign_in = backend.sign_in();
        let starting = matches!(sign_in, horizon_client::launcher_backend::SignIn::Starting);
        if starting && at.elapsed() < PLAY_SIGN_IN_WAIT {
            return;
        }
        self.play_pending = None;
        let reason = match sign_in {
            horizon_client::launcher_backend::SignIn::Failed(reason) => reason,
            _ => error,
        };
        self.screen
            .note(horizon_client::launcher_backend::i18n::tr(&reason));
        self.dirty = true;
    }

    /// Starts the game as this executable again (no arguments, `HORIZON_RESOURCES` set: it plays),
    /// in the profile's folder with its output in `logs/game-output.log`, and hides the launcher.
    #[cfg(windows)]
    fn spawn_game(
        &mut self,
        launch: &Launch,
        session: Option<&horizon_client::launcher_backend::GameSession>,
    ) -> std::io::Result<()> {
        launch::write_for_pc(&self.root, launch, session)?;
        let env = launch::game_env(&self.root, launch);
        std::fs::create_dir_all(&env.dir)?;
        // A new profile plays the way Vanilla does (options, graphics).
        if let Err(error) = launch::inherit_settings(&self.root, &env.dir) {
            eprintln!("Meridian: profile {} keeps the default settings: {error}", launch.profile);
        }
        launch::seed_builtin_mods(&self.root, &env.dir);
        let logs = self.root.join("logs");
        std::fs::create_dir_all(&logs)?;
        let output = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("game-output.log"))?;
        let child = std::process::Command::new(std::env::current_exe()?)
            .current_dir(&env.dir)
            .envs(env.vars)
            .stdin(std::process::Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()?;
        self.child = Some(child);
        if let Some(window) = &self.window {
            window.set_visible(false);
        }
        Ok(())
    }

    /// The launcher while the game plays: nothing drawn, the game looked at twice a second. When
    /// it ends the window comes back, with a note if it didn't end well. True while it plays.
    #[cfg(windows)]
    fn wait_for_game(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let Some(child) = &mut self.child else {
            return false;
        };
        let ended = match child.try_wait() {
            Ok(None) => {
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(500),
                ));
                return true;
            }
            Ok(Some(status)) => Some(status.success()),
            Err(error) => {
                eprintln!("Meridian: lost the game's process: {error}");
                None
            }
        };
        self.child = None;
        // What Play said ("Compiling mods…") is over with.
        self.screen.clear_note();
        if ended == Some(false) {
            self.screen.note(horizon_client::launcher_backend::i18n::tr(
                "The game closed unexpectedly last time.",
            ));
        }
        if let Some(window) = &self.window {
            window.set_visible(true);
            window.focus_window();
            window.request_redraw();
        }
        self.dirty = true;
        false
    }

    /// The phone's keyboard up while a text field has the focus (again on a tap, after Back put
    /// it away), away once none has.
    fn sync_keyboard(&mut self, tapped: bool) {
        let wanted = self.screen.wants_text();
        let Some(window) = &self.window else { return };
        if wanted && (tapped || !self.keyboard) || !wanted && self.keyboard {
            window.set_ime_allowed(wanted);
            self.keyboard = wanted;
        }
    }

    /// A finger or mouse drag past [`DRAG`] scrolls the page by as much as it moves; one that
    /// didn't clicks where it lifted. `clear_pointer` hides touch hover on lift while mouse release
    /// keeps cursor hover at the pointer.
    fn pointer_drag(
        &mut self,
        event_loop: &ActiveEventLoop,
        phase: TouchPhase,
        id: u64,
        at: (f64, f64),
        clear_pointer: bool,
    ) {
        // The page follows the finger in the launcher's own units (dp).
        let density = f64::from(self.with_ui(|_, ui| ui.density));
        match (phase, &mut self.finger) {
            (TouchPhase::Started, _) => {
                self.finger = Some(Finger {
                    id,
                    down: at,
                    last: at,
                    dragging: false,
                });
            }
            (TouchPhase::Moved, Some(finger)) if finger.id == id => {
                let moved = (at.0 - finger.down.0).hypot(at.1 - finger.down.1);
                if !finger.dragging && moved >= DRAG * density {
                    finger.dragging = true;
                    // Include the threshold-crossing motion in the first scroll update.
                    // Where it went down decides what it moves (on Mods: a list's pages or the tabs).
                    let down = (finger.down.0 / density, finger.down.1 / density);
                    self.screen.drag_from((down.0 as f32, down.1 as f32));
                }
                if finger.dragging {
                    self.screen.scroll(
                        ((at.0 - finger.last.0) / density) as f32,
                        ((at.1 - finger.last.1) / density) as f32,
                    );
                    finger.last = at;
                }
            }
            (TouchPhase::Ended, Some(finger)) if finger.id == id => {
                let tapped = !finger.dragging;
                self.finger = None;
                if tapped {
                    self.click(event_loop);
                }
                if clear_pointer {
                    // A lifted finger points at nothing, so nothing stays highlighted where it was.
                    self.pointer = (-1.0, -1.0);
                }
            }
            (TouchPhase::Cancelled, _) => {
                self.finger = None;
                if clear_pointer {
                    self.pointer = (-1.0, -1.0);
                }
            }
            _ => {}
        }
    }

    /// A controller moves the pointer (left stick, D-pad) and its A button taps where it is.
    fn pad_input(&mut self, event_loop: &ActiveEventLoop, seconds: f64) {
        let pad = android_runtime::pad_state();
        let tilt = |value: f32| {
            if value.abs() < PAD_DEADZONE {
                0.0
            } else {
                f64::from(value)
            }
        };
        let axis = |minus: Button, plus: Button, stick: f32| {
            f64::from(i8::from(pad.held(plus)) - i8::from(pad.held(minus))) + tilt(stick)
        };
        let dx = axis(Button::DPadLeft, Button::DPadRight, pad.left[0]).clamp(-1.0, 1.0);
        let dy = axis(Button::DPadUp, Button::DPadDown, pad.left[1]).clamp(-1.0, 1.0);
        let released = self.pad.held(Button::South) && !pad.held(Button::South);
        let pressed = pad.buttons & !self.pad.buttons != 0;
        self.pad = pad;
        if dx == 0.0 && dy == 0.0 && !pressed && !released {
            return;
        }
        let [w, h] = self.size();
        if self.pad_used.is_none() {
            // The pointer starts in the middle the first time a controller moves it.
            self.pointer = (f64::from(w) / 2.0, f64::from(h) / 2.0);
        }
        self.pad_used = Some(Instant::now());
        self.pointer = (
            (self.pointer.0 + dx * PAD_SPEED * seconds).clamp(0.0, f64::from(w)),
            (self.pointer.1 + dy * PAD_SPEED * seconds).clamp(0.0, f64::from(h)),
        );
        if released {
            self.click(event_loop);
        }
    }

    /// Keeps a PC's pointer icon in step with what sits under it, including when a click, Esc,
    /// wheel scroll or resize moves controls under a stationary mouse.
    #[cfg(windows)]
    fn sync_cursor(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let cursor = self.with_ui(|screen, ui| screen.cursor_kind(ui));
        if cursor != self.cursor {
            self.cursor = cursor;
            window.set_cursor(match cursor {
                CursorKind::Default => winit::window::CursorIcon::Default,
                CursorKind::Pointer => winit::window::CursorIcon::Pointer,
                CursorKind::Text => winit::window::CursorIcon::Text,
            });
        }
    }
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            // Back on screen after `suspended`: a new surface for the same window.
            let size = window.inner_size();
            if let Some(renderer) = &mut self.renderer
                && let Err(error) = renderer.resume(size.width, size.height)
            {
                eprintln!("Meridian: the launcher's surface did not come back: {error}");
            }
            return;
        }
        eprintln!(
            "Meridian: launcher window after {} ms",
            self.started.elapsed().as_millis()
        );
        let attributes = Window::default_attributes().with_title("Meridian");
        // A PC's window (R1): 1280x720, never smaller than 960x600, with Meridian's icon from the
        // embedded Windows resource (`packaging/windows/exe.rs`, ordinal 1).
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            let icon = winit::window::Icon::from_resource(1, None).ok();
            attributes
                .with_window_icon(icon.clone())
                .with_taskbar_icon(icon)
                .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
                .with_min_inner_size(winit::dpi::LogicalSize::new(960.0, 600.0))
                .with_resizable(true)
        };
        let made = event_loop
            .create_window(attributes)
            .map_err(Into::into)
            .and_then(|window| {
                let window = Arc::new(window);
                let renderer = loading_renderer(
                    window.clone(),
                    false,
                    Some(&self.gui.atlas),
                    Some(&self.gui.panorama),
                    None,
                    self.settings.horizon.api,
                    false,
                )?;
                Ok((window, renderer))
            });
        eprintln!(
            "Meridian: launcher renderer after {} ms",
            self.started.elapsed().as_millis()
        );
        match made {
            Ok((window, renderer)) => {
                // Android's density (420 dpi: 2.625), not the fit of a 1040x700 window (~1.5).
                #[cfg(not(windows))]
                horizon_client::ui_theme::set_min_density(window.scale_factor() as f32);
                #[cfg(windows)]
                desktop_density(window.inner_size());
                window.request_redraw();
                self.window = Some(window);
                self.renderer = Some(renderer);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(renderer) = &mut self.renderer {
            renderer.suspend();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone().filter(|w| w.id() == id) else {
            return;
        };
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.dirty = true;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
                #[cfg(windows)]
                {
                    desktop_density(size);
                    self.sync_cursor();
                }
                window.request_redraw();
            }
            #[cfg(windows)]
            WindowEvent::ScaleFactorChanged { .. } => {
                desktop_density(window.inner_size());
                self.sync_cursor();
                window.request_redraw();
            }
            #[cfg(windows)]
            WindowEvent::ModifiersChanged(modifiers) => {
                // AltGr is Ctrl and Alt: it types characters, it isn't a shortcut.
                let state = modifiers.state();
                self.ctrl = state.control_key() && !state.alt_key();
            }
            #[cfg(windows)]
            WindowEvent::MouseWheel { delta, .. } => {
                self.with_ui(|screen, ui| {
                    // UI pixels, positive when the wheel turns up.
                    let dy = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => y * 40.0,
                        winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / ui.density,
                    };
                    screen.wheel(ui.cursor, dy);
                });
                self.sync_cursor();
            }
            #[cfg(windows)]
            WindowEvent::DroppedFile(path) => {
                // Only the Skins page takes a dropped file, as its picked skin.
                if self.screen.showing_skins()
                    && let Err(error) =
                        horizon_client::launcher_backend::desktop_picker::stage_skin(&path, &self.root)
                {
                    eprintln!("Meridian: dropped skin not taken: {error}");
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x, position.y);
                #[cfg(windows)]
                {
                    if self
                        .finger
                        .as_ref()
                        .is_some_and(|f| f.id == MOUSE_DRAG_ID)
                    {
                        self.pointer_drag(
                            event_loop,
                            TouchPhase::Moved,
                            MOUSE_DRAG_ID,
                            self.pointer,
                            false,
                        );
                    }
                    // A PC's pointer is a hand over what takes a click.
                    self.sync_cursor();
                }
            }
            #[cfg(windows)]
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.pointer_drag(
                    event_loop,
                    TouchPhase::Started,
                    MOUSE_DRAG_ID,
                    self.pointer,
                    false,
                );
            }
            #[cfg(windows)]
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                if self
                    .finger
                    .as_ref()
                    .is_some_and(|f| f.id == MOUSE_DRAG_ID)
                {
                    self.pointer_drag(
                        event_loop,
                        TouchPhase::Ended,
                        MOUSE_DRAG_ID,
                        self.pointer,
                        false,
                    );
                } else {
                    self.click(event_loop);
                }
                self.sync_cursor();
            }
            #[cfg(not(windows))]
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                self.click(event_loop);
            }
            #[cfg(windows)]
            WindowEvent::Focused(false) => {
                if self
                    .finger
                    .as_ref()
                    .is_some_and(|f| f.id == MOUSE_DRAG_ID)
                {
                    self.pointer_drag(
                        event_loop,
                        TouchPhase::Cancelled,
                        MOUSE_DRAG_ID,
                        self.pointer,
                        false,
                    );
                }
            }
            // A finger is the pointer while it's down, and taps where it lifts unless it dragged.
            WindowEvent::Touch(Touch {
                phase,
                location,
                id,
                ..
            }) => {
                self.pad_used = None;
                self.pointer = (location.x, location.y);
                self.pointer_drag(event_loop, phase, id, (location.x, location.y), true);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                // A PC's shortcuts: Esc closes what is open, Ctrl+V pastes (one line); no
                // other Ctrl key types a character.
                #[cfg(windows)]
                if self.ctrl {
                    if event.physical_key == PhysicalKey::Code(KeyCode::KeyV)
                        && self.screen.wants_text()
                    {
                        let text =
                            horizon_client_input::clipboard::SystemClipboard::default().text();
                        let line: String = text
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .filter(|c| !c.is_control())
                            .collect();
                        self.screen.typed(&line);
                    }
                    return;
                }
                #[cfg(windows)]
                if event.physical_key == PhysicalKey::Code(KeyCode::Escape) {
                    self.screen.escape();
                    self.sync_cursor();
                    return;
                }
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::Backspace) => self.screen.backspace(),
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => {
                        self.screen.typed("\n")
                    }
                    _ => {
                        if let Some(text) = &event.text {
                            self.screen.typed(text);
                        }
                    }
                }
                self.sync_keyboard(false);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(windows)]
        if self.wait_for_game(event_loop) {
            return;
        }
        let now = Instant::now();
        let seconds = now.duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;
        let ime = android_runtime::ime_height();
        self.dirty |= ime != self.ime;
        self.ime = ime;
        // A PC has no display cutout or home bar: its safe area stays zero.
        #[cfg(target_os = "android")]
        let cutout = android_runtime::safe_insets();
        #[cfg(target_os = "android")]
        if self.cutout != Some(cutout) {
            self.cutout = Some(cutout);
            self.dirty = true;
            let density = self.with_ui(|_, ui| ui.density);
            let [left, top, right, bottom] = cutout.map(|pixels| pixels as f32 / density);
            let notch = SafeInsets {
                top,
                right,
                bottom,
                left,
            };
            // The iPhone's safe area on every phone (one look everywhere), the notch where deeper.
            self.screen.set_safe_insets(SafeInsets::PHONE.max(notch));
        }
        self.dirty |= self.screen.poll();
        self.poll_diagnostics_export();
        self.poll_file_transfer();
        self.poll_play_pending(event_loop);
        self.pad_input(event_loop, seconds);
        self.prepare_game_files();
        if self.shown && !self.runtime_warmed {
            self.runtime_warmed = true;
            self.screen.backend().warm_runtime();
        }
        self.warm_mods_in_background();
        if matches!(&self.game_files, GameFiles::Writing(job) if job.is_finished()) {
            self.game_files = GameFiles::Done;
        }
        if self
            .mod_compile
            .as_ref()
            .is_some_and(|job| job.is_finished())
        {
            if let Some(job) = self.mod_compile.take() {
                let _ = job.join();
            }
            // One restart at most: a mod that fails to compile never gets a `.cwasm`, so
            // `mods_need_compile` stays true; the game compiles or refuses it itself.
            if self.play_requested_at.is_some() && !self.play_compile_retried {
                let selected = self.screen.backend().selected_profile();
                let dir = profile_dir(&self.root, &selected);
                launch::seed_builtin_mods(&self.root, &dir);
                if android_runtime::mods_need_compile(&dir)
                    && let Ok(job) = std::thread::Builder::new()
                        .name("Meridian mod compile".into())
                        .spawn(move || android_runtime::precompile_mods(&dir))
                {
                    self.play_compile_retried = true;
                    self.mod_compile = Some(job);
                    self.screen.set_compiling_mods(true);
                    self.dirty = true;
                }
            }
            if self.mod_compile.is_none() {
                self.screen.set_compiling_mods(false);
                self.dirty = true;
            }
        }
        let appearance_ready = match self.screen.play_appearance_sync() {
            AppearanceSync::Idle => true,
            AppearanceSync::Syncing => false,
            AppearanceSync::Failed(reason) => {
                if self.play_requested_at.take().is_some() {
                    self.screen.play_appearance_failed(reason);
                    self.dirty = true;
                }
                false
            }
        };
        if appearance_ready
            && self.mod_compile.is_none()
            && self.diagnostics_export.is_none()
            && self.file_transfer.is_none()
            && self.play_requested_at.is_some_and(|at| {
                matches!(self.game_files, GameFiles::Done)
                    || now.saturating_duration_since(at) >= MAX_FILE_WAIT
            })
        {
            self.play_requested_at = None;
            self.hand_off(event_loop);
        }
        // A frame after input at once; without input, every frame while a controller moves the
        // pointer or page dots pan, ten a second while an install, a sign-in or the game's files move on, and
        // one a second otherwise (sizes measured, a head downloaded), so an idle launcher
        // leaves the phone's CPU alone.
        let pad_moving = self
            .pad_used
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1));
        let working = self.screen.moving()
            || self.play_requested_at.is_some()
            || self.play_pending.is_some()
            || matches!(self.game_files, GameFiles::Writing(_))
            || self.diagnostics_export.is_some()
            || self.pending_import.is_some()
            || self.file_transfer.is_some();
        let next = if pad_moving || self.screen.animating() {
            16
        } else if working {
            100
        } else {
            1000
        };
        // A motion starts while a frame draws, after that frame's wait was set: its next frame is
        // due in 16 ms, not after the idle second.
        if next == 16 {
            self.next_frame = self.next_frame.min(now + Duration::from_millis(16));
        }
        if self.dirty || now >= self.next_frame {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            self.dirty = false;
            self.next_frame = now + Duration::from_millis(next);
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
    }
}
