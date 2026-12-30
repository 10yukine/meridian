// game-module-cfg: any(target_os = "android", windows)
// game-module-visibility: pub
//! Meridian's launcher on Android and on Windows (`docs/launcher-spec.md`, "Hand-off"): the launcher screens
//! (`horizon_client::mobile_launcher`) in a process of their own, before any game starts. Play
//! writes the hand-off (`launcher_backend::launch`); the platform then starts the app again, and
//! that process plays. On Windows (R1) the same host runs in a window of its own: Play starts
//! the game as a child process of this same executable and the launcher shows a read-only session bar.
use super::*;
use horizon_client::launcher_backend::{
    Account, AppearanceSync, ImportKind, Setup, Stage, VANILLA, VERSION, controls_art,
    diagnostics, files,
    engines,
    launch::{self, Launch},
    native_mods, profile_dir,
};
#[cfg(windows)]
use horizon_client::mobile_launcher::{CursorKind, Place, Shortcut};
#[cfg(target_os = "android")]
use horizon_client::mobile_launcher::SafeInsets;
#[cfg(not(all(target_os = "android", feature = "offline-qa")))]
use horizon_client::launcher_backend::Real;
use horizon_client::mobile_launcher::{Action, MobileLauncher, PendingOpenPrompt};

const OFFLINE_QA: bool = cfg!(all(target_os = "android", feature = "offline-qa"));
use horizon_client::ui_theme::Ui;
use horizon_client_render::android_runtime;
use horizon_client_render::gamepad::{Button, PadState};
use winit::event::{MouseButton, Touch, TouchPhase};

#[cfg(target_os = "android")]
#[path = "mobile_launcher_host/add_ime_viewport.rs"]
mod add_ime_viewport;
#[cfg(all(target_os = "android", feature = "offline-qa"))]
#[path = "mobile_launcher_host/qa_ime.rs"]
mod qa_ime;
#[cfg(all(target_os = "android", feature = "offline-qa"))]
pub use qa_ime::{QaImeWindow, QaViewFrame};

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
    let options = crate::game::Options::validate(launch).map_err(|e| e.to_string())?;
    #[cfg(any(windows, target_os = "android"))]
    if options.is_some_and(|options| {
        options.session_stdin || options.headless || options.dedicated.is_some()
    }) {
        return Err("The launcher cannot use --session-stdin, --headless or --dedicated.".into());
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod launcher_stop_tests {
    #[test]
    fn launcher_rejects_arguments_that_compete_for_stdin_or_skip_client() {
        for arg in ["--session-stdin", "--headless", "--dedicated"] {
            assert!(super::check_game_args(&[arg.to_owned()]).is_err(), "{arg}");
        }
        assert!(super::check_game_args(&["--render-distance".into(), "8".into()]).is_ok());
    }
}

#[cfg(any(test, all(target_os = "android", not(feature = "offline-qa"))))]
fn installed_ime_dismissed(seen: &mut Option<u64>, ticket: Option<u64>, height: u32) -> bool {
    let visible = if height > 0 { ticket } else { None };
    let before = std::mem::replace(seen, visible);
    height == 0 && ticket.is_some() && before == ticket
}

#[cfg(test)]
#[test]
fn installed_ime_releases_only_after_the_same_focus_was_visible() {
    let mut seen = None;
    assert!(!installed_ime_dismissed(&mut seen, Some(7), 0));
    assert!(!installed_ime_dismissed(&mut seen, Some(7), 310));
    assert!(installed_ime_dismissed(&mut seen, Some(7), 0));
    assert!(!installed_ime_dismissed(&mut seen, Some(7), 0));
    assert!(!installed_ime_dismissed(&mut seen, Some(7), 310));
    assert!(!installed_ime_dismissed(&mut seen, Some(8), 0));
    assert!(!installed_ime_dismissed(&mut seen, Some(8), 310));
    assert!(!installed_ime_dismissed(&mut seen, None, 0));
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
const SIGNING_IN: &str = "Signing in… Play starts when it's ready.";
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
    /// It stopped a list that still glided, so it doesn't tap either.
    caught: bool,
    #[cfg(target_os = "android")]
    row_hold: Option<(String, (f32, f32), Instant)>,
    #[cfg(target_os = "android")]
    row_hold_consumed: bool,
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

#[cfg(windows)]
fn launcher_icon(accent: u32) -> Option<winit::window::Icon> {
    let bytes = horizon_client::window::icon_png()?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    // Preserve neutral pillars, edge blending and alpha. Only tint the violet orbit and star.
    let [_, red, green, blue] = accent.to_be_bytes();
    for pixel in rgba.chunks_exact_mut(4) {
        let base = pixel[1];
        let chroma = pixel[2].saturating_sub(base);
        if chroma > 24 && pixel[2] > pixel[0] {
            for (channel, tint) in pixel.iter_mut().zip([red, green, blue]) {
                *channel = base.saturating_add((u16::from(chroma) * u16::from(tint) / 255) as u8);
            }
        }
    }
    winit::window::Icon::from_rgba(rgba, info.width, info.height).ok()
}

struct Host {
    root: Option<std::path::PathBuf>,
    window: Option<Arc<Window>>,
    #[cfg(windows)]
    icon_accent: Option<u32>,
    renderer: Option<Renderer>,
    gui: UiResources,
    screen: MobileLauncher,
    #[cfg(target_os = "android")]
    pending_share: Option<i64>,
    #[cfg(target_os = "android")]
    pending_cover: Option<(i64, std::sync::mpsc::Receiver<Option<String>>, Box<Action>)>,
    /// The pointer (or finger) in physical pixels.
    pointer: (f64, f64),
    finger: Option<Finger>,
    /// The phone's keyboard is up for a text field.
    keyboard: bool,
    /// How far the keyboard covers the window, in pixels (polled: the window doesn't shrink).
    ime: u32,
    #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
    installed_ime_visible_ticket: Option<u64>,
    #[cfg(target_os = "android")]
    add_ime: add_ime_viewport::AddImeViewport,
    #[cfg(target_os = "android")]
    unobscured_cutout: android_runtime::LauncherInsets,
    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    qa_ime: qa_ime::Probe,
    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    qa_ime_reader: fn() -> Option<QaImeWindow>,
    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    qa_ime_resumed: bool,
    /// The display cutout's insets (left, top, right, bottom) in pixels, as last given to the
    /// launcher: the window reaches under a notch, the controls stay clear of it. `None` until
    /// the first frame gives them.
    #[cfg(target_os = "android")]
    cutout: Option<android_runtime::LauncherInsets>,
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
    /// The account this Play goes on as because its sign-in found no connection.
    play_offline: Option<horizon_client::launcher_backend::OfflinePlayer>,
    /// The game, while it plays: only the session Stop control stays active.
    #[cfg(windows)]
    child: Option<std::process::Child>,
    #[cfg(windows)]
    child_started: Option<Instant>,
    /// Ctrl, Alt and Shift as they are held (a PC's shortcuts).
    #[cfg(windows)]
    modifiers: winit::keyboard::ModifiersState,
    /// Where the window is while it is neither maximized nor minimized.
    #[cfg(windows)]
    place: Option<Place>,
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
#[cfg(not(all(target_os = "android", feature = "offline-qa")))]
pub fn run(root: &std::path::Path) -> Result<bool> {
    let started = Instant::now();
    horizon_client::spans::startup::init(started);
    // The menus' look (the design system's colours and built-in fonts, so the launcher's text
    // shows before any game files exist) is given by whoever starts the launcher, before it
    // runs: `horizon_game::give_menu_look()` from `meridian-android`'s `android_main` and from
    // `horizon_game::meridian_main`. This crate can't name `horizon-game`.
    let settings = Settings::load(&Game::options_path());
    // The player's language, from the strings compiled in: there may be no prepared ones yet.
    horizon_client::lang::set(horizon_client::lang::Language::load(
        &[],
        &settings.language,
    ));
    // Before anything is fetched. The game has its own process, and keeps none.
    horizon_core::disk_cache::set_dir(root.join(launch::LAUNCHER_CACHE));
    let backend = Real::new(root.to_path_buf());
    eprintln!(
        "Meridian: launcher backend after {} ms",
        started.elapsed().as_millis()
    );
    let mut screen = MobileLauncher::new(Box::new(backend));
    screen.set_pack_root(root.to_path_buf());
    // A PC's shell: the sidebar, the account at the top right, Play on Home.
    #[cfg(windows)]
    {
        screen.set_desktop(true);
        screen.start_update_check();
    }
    let closed = launch::closed_unexpectedly(root);
    if let Some(refusal) = launch::take_refusal(root) {
        screen.note(refusal);
    } else if closed {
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
    run_screen(Some(root.to_path_buf()), screen, gui, settings, started)
}

#[cfg(all(target_os = "android", feature = "offline-qa"))]
pub fn run_offline_qa(qa_ime_reader: fn() -> Option<QaImeWindow>) -> Result<()> {
    let screen = MobileLauncher::new_offline_qa();
    let gui = UiResources {
        atlas: HudAtlas::launcher(),
        panorama: Arc::new(horizon_client::gfx::panorama::Faces::colour([0; 4])),
        splashes: Arc::from(""),
    };
    // Never assign a pack root or read settings. The shared event loop only draws and routes UI.
    let started = Instant::now();
    run_screen(None, screen, gui, Settings::default(), started, qa_ime_reader)?;
    Ok(())
}

fn run_screen(
    root: Option<std::path::PathBuf>,
    screen: MobileLauncher,
    gui: UiResources,
    settings: Settings,
    started: Instant,
    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    qa_ime_reader: fn() -> Option<QaImeWindow>,
) -> Result<bool> {
    #[cfg(target_os = "android")]
    let _scope = horizon_client::ui_theme::AndroidLauncherFrameScope::enter();
    let mut host = Host {
        root,
        window: None,
        #[cfg(windows)]
        icon_accent: None,
        renderer: None,
        gui,
        screen,
        pointer: (0.0, 0.0),
        #[cfg(target_os = "android")]
        pending_share: None,
        #[cfg(target_os = "android")]
        pending_cover: None,
        finger: None,
        keyboard: false,
        ime: 0,
        #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
        installed_ime_visible_ticket: None,
        #[cfg(target_os = "android")]
        add_ime: add_ime_viewport::AddImeViewport::default(),
        #[cfg(target_os = "android")]
        unobscured_cutout: android_runtime::LauncherInsets::default(),
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        qa_ime: qa_ime::Probe::default(),
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        qa_ime_reader,
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        qa_ime_resumed: false,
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
        play_offline: None,
        #[cfg(windows)]
        child: None,
        #[cfg(windows)]
        child_started: None,
        #[cfg(windows)]
        modifiers: winit::keyboard::ModifiersState::empty(),
        #[cfg(windows)]
        place: None,
        #[cfg(windows)]
        cursor: CursorKind::Default,
        started,
        shown: false,
        runtime_warmed: false,
        error: None,
    };
    // A shared file a closed launcher was still asking about, and a picked one it was still
    // importing (up to 8 GiB).
    if let Some(root) = &host.root {
        files::drop_opened_file(root);
        for suffix in ["", ".part", ".name"] {
            let _ = std::fs::remove_file(root.join(format!("picked-import.bin{suffix}")));
        }
    }
    let result = super::event_loop::new_event_loop()?.run_app(&mut host);
    // Do not let a normal launcher exit interrupt an import transaction.
    if let Some(transfer) = host.file_transfer.take() {
        let _ = transfer.job.join();
    }
    result?;
    host.error.map_or(Ok(host.play), Err)
}

/// Respect the display's DPI while leaving enough room on smaller monitors.
#[cfg(windows)]
fn desktop_density(size: winit::dpi::PhysicalSize<u32>, scale: f64) {
    if size.width == 0 || size.height == 0 {
        return;
    }
    let density =
        horizon_client::mobile_launcher::desktop_density(size.width, size.height, scale as f32);
    horizon_client::ui_theme::set_min_density(density);
    horizon_client::ui_theme::set_max_density(density);
}

/// What a key does on a PC; `typing`: a field has the caret, and Home and End are its own.
#[cfg(windows)]
fn shortcut(code: KeyCode, held: winit::keyboard::ModifiersState, typing: bool) -> Option<Shortcut> {
    Some(match (held.control_key(), held.alt_key(), held.shift_key(), code) {
        (true, false, false, KeyCode::KeyK | KeyCode::KeyL) => Shortcut::Search,
        (true, false, false, KeyCode::KeyF) => Shortcut::Find,
        (true, false, false, KeyCode::Comma) => Shortcut::Settings,
        (true, false, false, KeyCode::KeyN) => Shortcut::NewProfile,
        (true, false, _, KeyCode::Equal | KeyCode::NumpadAdd) => Shortcut::Zoom(1),
        (true, false, _, KeyCode::Minus | KeyCode::NumpadSubtract) => Shortcut::Zoom(-1),
        (true, false, false, KeyCode::Digit0 | KeyCode::Numpad0) => Shortcut::Zoom(0),
        (false, true, false, KeyCode::ArrowLeft) => Shortcut::Back,
        (false, true, false, KeyCode::ArrowRight) => Shortcut::Forward,
        (false, true, true, KeyCode::KeyH) => Shortcut::Home,
        (false, true, true, KeyCode::KeyL) => Shortcut::LeftPanel,
        (false, true, true, KeyCode::KeyR) => Shortcut::RightPanel,
        (false, false, back, KeyCode::Tab) => Shortcut::Next(!back),
        (false, false, false, KeyCode::PageDown) => Shortcut::Page(true),
        (false, false, false, KeyCode::PageUp) => Shortcut::Page(false),
        (false, false, false, KeyCode::End) if !typing => Shortcut::End(true),
        (false, false, false, KeyCode::Home) if !typing => Shortcut::End(false),
        _ => return None,
    })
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

    /// Only ordinary text routes reflow. Add and Name keep the original Detail shell.
    fn batch(&self) -> HudBatch {
        let size = self.size();
        #[cfg(target_os = "android")]
        if let Some(ticket) = self.screen.android_overlay_sheet_ticket() {
            let shell = if self.add_ime.ticket == Some(ticket) && self.add_ime.shell[0] == size[0] {
                self.add_ime.shell
            } else {
                size
            };
            return HudBatch::new(shell, self.settings.gui_scale_inputs());
        }
        let mut batch = HudBatch::new(size, self.settings.gui_scale_inputs());
        // The GUI scale rounds down: what is left over would stay empty at the bottom and the right.
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            (batch.width, batch.height) = (size[0] as f32 / batch.scale, size[1] as f32 / batch.scale);
        }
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
        // Hit tests use a disposable batch. finish() would drain the atlas patches
        // needed by the next rendered frame into this batch, which is never submitted.
        let result = f(&mut self.screen, &mut ui);
        #[cfg(not(target_os = "android"))]
        ui.finish();
        result
    }

    fn draw(&mut self) {
        if self.renderer.is_none() {
            return;
        }
        #[cfg(windows)]
        if let Some(window) = &self.window
            && self.icon_accent != Some(self.screen.theme_rgb())
        {
            use winit::platform::windows::WindowExtWindows;
            let accent = self.screen.theme_rgb();
            if let Some(icon) = launcher_icon(accent) {
                window.set_window_icon(Some(icon.clone()));
                window.set_taskbar_icon(Some(icon));
            } else {
                eprintln!("Meridian: cannot decode themed icon, keeping the executable icon");
            }
            self.icon_accent = Some(accent);
        }
        let mut batch = self.batch();
        for attempt in 0..2 {
            let cursor = (
                self.pointer.0 as f32 / batch.scale,
                self.pointer.1 as f32 / batch.scale,
            );
            let mut ui = Ui::new(&self.gui.atlas, &mut batch, cursor);
            self.screen.draw(&mut ui);
            if attempt == 0 && horizon_client::ui_theme::recycle_full_page(&self.gui.atlas) {
                // Earlier vertices still refer to the old page: throw them away before
                // reusing it. One replay max even if a single scene exceeds the page.
                drop(ui);
                batch = self.batch();
                continue;
            }
            ui.finish();
            break;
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
        // The launcher paints its whole window: no title panorama or world passes under it.
        frame.title = false;
        frame.gui_only = true;
        // A launcher pop-up blurs the page behind it (`MobileLauncher` marks where: `blur_at`), at
        // vanilla's default menu blur.
        if batch.blur_at > 0 {
            frame.menu_blur = Some(5.0);
        }
        match renderer.render(&frame) {
            Ok(true) => {
                #[cfg(target_os = "android")]
                self.screen.android_launcher_frame_presented();
                if !std::mem::replace(&mut self.shown, true) {
                    // Confirm a Windows update only once a frame has actually been presented.
                    #[cfg(windows)]
                    horizon_client::launcher_backend::update::desktop::acknowledge_launch();
                    eprintln!(
                        "Meridian: launcher shown after {} ms",
                        self.started.elapsed().as_millis()
                    );
                }
            }
            #[cfg(not(target_os = "android"))]
            Ok(false) => horizon_client::ui_theme::reset_atlas(),
            #[cfg(not(target_os = "android"))]
            Err(e) => eprintln!("Meridian: launcher frame failed: {e}"),
            #[cfg(target_os = "android")]
            skipped => {
                // The atlas might never have seen these uploads. Preserve their order and
                // re-submit them, including resource-pack glyphs, on the next real frame.
                if let Err(e) = skipped { eprintln!("Meridian: launcher frame failed: {e}"); }
                horizon_client::ui_theme::retry_uploads(&self.gui.atlas, batch.patches);
            }
        }
    }

    fn click(&mut self, event_loop: &ActiveEventLoop) {
        if self.play_requested_at.is_some() {
            return;
        }
        // Any click means the player moved on from the wait for sign-in.
        let waited = self.play_pending.take().is_some();
        // A new Play tries to sign in again.
        self.play_offline = None;
        let action = self.with_ui(|screen, ui| screen.click(ui));
        #[cfg(windows)]
        if self.screen.requested_game_stop() {
            self.request_game_stop();
        }
        if waited {
            // The message no longer promises that Play starts.
            self.screen.drop_note(horizon_client::launcher_backend::i18n::tr(SIGNING_IN));
        }
        #[cfg(target_os = "android")]
        self.sync_add_ime(self.ime);
        if OFFLINE_QA {
            // Never launch a platform activity here. PickSkin receives only embedded bytes.
            match action {
                #[cfg(all(target_os = "android", feature = "offline-qa"))]
                Some(Action::PickSkin) => self.screen.receive_offline_qa_skin(),
                Some(_) => self.screen.note("Offline QA: external actions are disabled."),
                None => {}
            }
            self.sync_keyboard(true);
            return;
        }
        self.handle_launcher_action(action, event_loop);
    }

    fn handle_launcher_action(&mut self, action: Option<Action>, event_loop: &ActiveEventLoop) {
        match action {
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
                let root = self.root.as_ref().expect("production launcher root");
                let args = launch::game_args(root);
                if let Err(error) = check_game_args(&args) {
                    self.screen.game_args_refused(error);
                    return;
                }
                let profile = self.screen.backend().selected_profile();
                let game = self.screen.backend().profile_game(&profile);
                if !self.screen.backend().offered_games().contains(&game.as_str()) {
                    self.screen.note(engines::unavailable(&game));
                    return;
                }
                // Another engine prepares its own mods, when its game starts.
                let own_engine = game == horizon_core::VANILLA_VERSION;
                let named = self.screen.backend().profile_is_named_vanilla(&profile);
                if named {
                    // An app update may have renewed this engine's mods since the profile's copies.
                    launch::renew_named_vanilla_mods(root, &profile, &game);
                    if let Err(error) = launch::check_named_vanilla_launch(root, &profile, &args) {
                        self.screen.note(error);
                        return;
                    }
                }
                let profile_dir = profile_dir(root, &profile);
                if own_engine {
                    if named {
                        launch::seed_named_vanilla_mods(root, &profile_dir);
                    } else {
                        launch::seed_builtin_mods(root, &profile_dir);
                    }
                }
                // Before the queued skin or cape, which is uploaded with this session.
                if self.session_or_wait().is_none() {
                    return;
                }
                self.screen.start_play_appearance_sync();
                self.play_compile_retried = false;
                // The other engine may have been prepared since the game files were seen to.
                if !own_engine && matches!(self.game_files, GameFiles::Done) {
                    self.game_files = GameFiles::Pending;
                }
                self.prepare_game_files();
                if self.mod_compile.is_some() {
                    self.screen.set_compiling_mods(true);
                    self.screen.note(horizon_client::launcher_backend::i18n::tr(
                        "Compiling mods…",
                    ));
                } else if own_engine && android_runtime::mods_need_compile(&profile_dir) {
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
            Some(Action::OpenSignIn { url, code }) => {
                // The card shows the code and the address too, should one of these fail.
                if !android_runtime::copy_text(&code) {
                    eprintln!("Meridian: no clipboard for the sign-in code");
                }
                if !android_runtime::open_link(&url) {
                    eprintln!("Meridian: no browser opened the sign-in page");
                }
            }
            Some(Action::CopyText(text)) => {
                if !android_runtime::copy_text(&text) {
                    eprintln!("Meridian: no clipboard to copy the game log to");
                }
            }
            #[cfg(target_os = "android")]
            Some(Action::ShareProfileCover { prior, width, height, rgba }) => {
                let (ticket, url) = match prior.as_ref() {
                    Action::ShareProfileLink { ticket, url, .. } |
                    Action::ShareProfileCard { ticket, link: Some((url, _)), .. } => (*ticket, url.clone()),
                    _ => return,
                };
                if self.pending_cover.is_some() {
                    self.handle_launcher_action(Some(*prior), event_loop);
                    return;
                }
                let (send, receive) = std::sync::mpsc::sync_channel(1);
                let job = std::thread::Builder::new().name("Meridian cover thumbnail".into())
                    .spawn(move || {
                        let rich = horizon_client::mobile_launcher::share_cover::upload(&url, width, height, &rgba);
                        let _ = send.send(rich);
                    });
                if job.is_ok() {
                    self.pending_cover = Some((ticket, receive, prior));
                } else {
                    self.handle_launcher_action(Some(*prior), event_loop);
                }
            }
            #[cfg(target_os = "android")]
            Some(Action::ShareProfileCard { png, link, destination, ticket }) => {
                use horizon_client::mobile_launcher::ProfileCardShareDestination as D;
                let dest = match destination {
                    D::More => 0, D::Discord => 1, D::CopyImage => 2,
                    D::Facebook => 3, D::SaveImage => 4, D::Messenger => 5,
                };
                let (url, caption) = link.as_ref().map_or(("", ""), |(url, caption)| (url.as_str(), caption.as_str()));
                if android_runtime::share_profile_card(&png, url, caption, dest, ticket) {
                    self.pending_share = Some(ticket);
                } else {
                    self.screen.finish_card_share(ticket, -1);
                }
            }
            #[cfg(not(target_os = "android"))]
            Some(Action::ShareProfileCard { .. }) => {}
            #[cfg(target_os = "android")]
            Some(Action::ShareProfileLink { ticket, url, caption, destination }) => {
                if android_runtime::share_profile_link(&url, &caption, destination, ticket) {
                    self.pending_share = Some(ticket);
                } else {
                    self.screen.finish_card_share(ticket, -1);
                }
            }
            #[cfg(not(target_os = "android"))]
            Some(Action::ShareProfileLink { .. }) => {}
            #[cfg(windows)]
            Some(Action::CopyDesktopProfileLink(url)) => {
                use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                let owner = self.window.as_ref().and_then(|window| {
                    match window.window_handle().ok()?.as_raw() {
                        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                        _ => None,
                    }
                });
                let copied = !cfg!(feature = "offline-qa") && owner.is_some_and(|hwnd|
                    horizon_client::launcher_backend::desktop_share::copy_link(hwnd, &url));
                self.screen.finish_desktop_profile_link_copy(copied);
                self.dirty = true;
            }
            #[cfg(not(windows))]
            Some(Action::CopyDesktopProfileLink(_)) => {}
            Some(Action::ExportDiagnostics) => self.start_diagnostics_export(),
            Some(Action::PickProfileIcon) => {
                use horizon_client::launcher_backend::profile_art::{MAX_BYTES, PICKED_FILE};
                if !android_runtime::pick_import("image/*", PICKED_FILE, MAX_BYTES) {
                    self.screen.icon_picker_unavailable();
                }
            }
            Some(Action::PickSkin) => {
                if !android_runtime::pick_file() {
                    self.screen.no_file_picker();
                }
            }
            Some(Action::ImportFile(kind)) => self.start_import(kind),
            Some(Action::CopyProfileRecipe(recipe)) => self.copy_profile_recipe(recipe),
            Some(Action::ConfirmPendingOpen) => self.confirm_pending_open(),
            Some(Action::CancelPendingOpen) => self.cancel_pending_open(),
            Some(Action::ExportWorld(world)) => self.start_world_export(world),
            Some(Action::Quit) => event_loop.exit(),
            None => {}
        }
        if self.screen.needs_full_atlas()
            && !horizon_client::ui_theme::pack_font_ready(&self.gui.atlas)
            && self.screen.backend().main_files_ready()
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
        let (Ok(atlas), Some(window)) = (full_atlas(self.root.as_ref().expect("production launcher root")), self.window.clone()) else {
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
            horizon_client::graphics::RayTracingMode::Off,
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
            || !self.screen.backend().main_files_ready()
        {
            return;
        }
        let root = self.root.as_ref().expect("production launcher root").clone();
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
                // Another engine's touch controls draw with the same art, in its own folder.
                for game in engines::offered() {
                    if game != engines::MAIN
                        && engines::ready(&root, game)
                        && let Err(error) = controls_art::fetch(&engines::resources_dir(&root, game))
                    {
                        eprintln!("Meridian: control artwork for {game}: {error}");
                    }
                }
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
        if self.screen.backend().profile_is_named_vanilla(&selected)
            || self.mod_warmed_profile.as_deref() == Some(selected.as_str())
        {
            return;
        }
        self.mod_warmed_profile = Some(selected.clone());
        if self.screen.backend().profile_game(&selected) != horizon_core::VANILLA_VERSION {
            return;
        }
        let dir = profile_dir(self.root.as_ref().expect("production launcher root"), &selected);
        launch::seed_builtin_mods(self.root.as_ref().expect("production launcher root"), &dir);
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
        let root = self.root.as_ref().expect("production launcher root").clone();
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
                    Err(
                        horizon_client::launcher_backend::i18n::tr(if cfg!(windows) {
                            "Couldn't open the folder"
                        } else {
                            "Couldn't open the share sheet"
                        })
                        .into(),
                    )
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
        let profile_id = self.screen.import_profile(kind);
        if self.screen.blocked_named_vanilla_import(kind, &profile_id) {
            self.screen.file_transfer_finished(Some(Err(
                horizon_client::launcher_backend::NAMED_VANILLA_MODS.into(),
            )));
            return;
        }
        for suffix in ["", ".part", ".name", ".cancelled", ".error", ".error.part"] {
            let _ = std::fs::remove_file(self.root.as_ref().expect("production launcher root").join(format!("{DEST}{suffix}")));
        }
        let (mime, max_bytes) = match kind {
            ImportKind::World => ("application/zip", files::MAX_WORLD_BYTES),
            ImportKind::ResourcePack => ("application/zip", files::MAX_PACK_BYTES),
            ImportKind::ShaderPack | ImportKind::Mod | ImportKind::NativeBundle => {
                ("*/*", files::MAX_PACK_BYTES)
            }
            ImportKind::TouchLayout => ("*/*", files::MAX_TOUCH_LAYOUT_BYTES),
        };
        if android_runtime::pick_import(mime, DEST, max_bytes) {
            let profile_dir = profile_dir(self.root.as_ref().expect("production launcher root"), &profile_id);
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
        let root = self.root.as_ref().expect("production launcher root").clone();
        let profile_home = profile_dir(self.root.as_ref().expect("production launcher root"), &self.screen.backend().selected_profile());
        let job = std::thread::Builder::new()
            .name("Meridian world export".into())
            .spawn(move || {
                files::export_world(&root, &profile_home, &world)
                    .map(|p| FileTransferOutcome::ExportedWorld(p.to_string_lossy().into_owned()))
            });
        match job {
            Ok(job) => {
                self.file_transfer = Some(FileTransferJob { job });
                self.screen.file_transfer_started(None);
            }
            Err(error) => {
                self.screen
                    .file_transfer_finished(Some(Err(format!("Could not start export: {error}"))));
            }
        }
    }

    fn remove_pending_open_files(&self) {
        files::drop_opened_file(self.root.as_ref().expect("production launcher root"));
    }

    fn spawn_import_job(
        &mut self,
        kind: ImportKind,
        src: std::path::PathBuf,
        name_path: std::path::PathBuf,
        profile_id: String,
        profile_dir: std::path::PathBuf,
        display_name: String,
        // Higher for a world the player picked than for one another app sent.
        world_limit: u64,
    ) {
        if self.screen.blocked_named_vanilla_import(kind, &profile_id) {
            let _ = std::fs::remove_file(&src);
            let _ = std::fs::remove_file(&name_path);
            self.screen.file_transfer_finished(Some(Err(
                horizon_client::launcher_backend::NAMED_VANILLA_MODS.into(),
            )));
            return;
        }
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
        let app_root = self.root.as_ref().expect("production launcher root").clone();
        let job = std::thread::Builder::new()
            .name("Meridian file import".into())
            .spawn(move || {
                let res = match kind {
                    ImportKind::World => files::import_world(&src, &profile_dir, &display_name, world_limit)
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
                self.screen.file_transfer_started(Some(kind));
            }
            Err(error) => {
                self.screen
                    .file_transfer_finished(Some(Err(format!("Could not start import: {error}"))));
            }
        }
        self.dirty = true;
    }

    fn copy_profile_recipe(&mut self, recipe: horizon_client::launcher_backend::profile_recipe::ProfileRecipe) {
        if OFFLINE_QA || !horizon_client::launcher_backend::profile_recipe::android_links_enabled()
            || self.file_transfer.is_some()
        {
            self.screen.file_transfer_finished(None);
            return;
        }
        let Some(copy) = self.screen.backend().profile_recipe_copy_job(recipe) else {
            self.screen.file_transfer_finished(Some(Err("Profile copying is unavailable.".into())));
            return;
        };
        match std::thread::Builder::new().name("profile-recipe-copy".into()).spawn(move || {
            copy().map(|_| FileTransferOutcome::Message("Profile copied. Find it in Profiles.".into()))
        }) {
            Ok(job) => {
                self.file_transfer = Some(FileTransferJob { job });
                self.screen.file_transfer_started(None);
            }
            Err(_) => self.screen.file_transfer_finished(Some(Err("Could not start profile copying.".into()))),
        }
    }

    #[cfg(target_os = "android")]
    fn poll_profile_link(&mut self) {
        use horizon_client::launcher_backend::profile_recipe::{self, ProfileRecipe};
        if !profile_recipe::android_links_enabled() || !self.shown || self.screen.has_pending_open()
            || self.pending_import.is_some() || self.file_transfer.is_some() || self.pending_open_probe.is_some()
            || self.staged_open.is_some() || self.play_pending.is_some() || self.play_requested_at.is_some()
        { return; }
        let Some(link) = android_runtime::take_profile_link() else { return; };
        match ProfileRecipe::from_share_url(&link) {
            Ok(recipe) => {
                self.screen.set_pending_open(PendingOpenPrompt {
                    kind: ImportKind::ResourcePack, // Unused for profile recipes.
                    display_name: recipe.name().to_owned(),
                    detail: String::new(),
                    recipe: Some(recipe),
                    replaces: false,
                });
            }
            Err(message) => self.screen.file_transfer_finished(Some(Err(message))),
        }
        self.dirty = true;
    }

    fn confirm_pending_open(&mut self) {
        let Some((staged, bin_path)) = self.staged_open.take() else {
            self.screen.file_transfer_finished(None);
            return;
        };
        let profile_id = self.screen.import_profile(staged.kind);
        let profile_dir = profile_dir(self.root.as_ref().expect("production launcher root"), &profile_id);
        let name_path = self.root.as_ref().expect("production launcher root").join("opening.name");
        self.spawn_import_job(
            staged.kind,
            bin_path,
            name_path,
            profile_id,
            profile_dir,
            staged.display_name,
            files::MAX_PACK_BYTES,
        );
    }

    fn cancel_pending_open(&mut self) {
        self.staged_open = None;
        self.remove_pending_open_files();
        self.dirty = true;
    }

    fn poll_file_transfer(&mut self) {
        if let Some(pending) = &self.pending_import {
            let cancelled = self.root.as_ref().expect("production launcher root").join(format!("{}.cancelled", pending.dest));
            if cancelled.is_file() {
                let _ = std::fs::remove_file(&cancelled);
                self.pending_import = None;
                self.screen.file_transfer_finished(None);
                self.dirty = true;
                return;
            }
            let err_file = self.root.as_ref().expect("production launcher root").join(format!("{}.error", pending.dest));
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
            let picked = self.root.as_ref().expect("production launcher root").join(pending.dest);
            if picked.is_file() {
                let pending = self.pending_import.take().unwrap();
                let name_path = self.root.as_ref().expect("production launcher root").join(format!("{}.name", pending.dest));
                let display_name = files::read_staged_name(&name_path, "import");
                self.spawn_import_job(
                    pending.kind,
                    picked,
                    name_path,
                    pending.profile_id,
                    pending.profile_dir,
                    display_name,
                    files::MAX_WORLD_BYTES,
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
                        recipe: None,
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
            let root = self.root.as_ref().expect("production launcher root").clone();
            // The activity's note that a shared file couldn't be copied.
            let failed = root.join("pending-open.bin.error");
            let gave_up = root.join("pending-open.bin.cancelled");
            if failed.is_file() || gave_up.is_file() {
                let message = std::fs::read_to_string(&failed)
                    .ok()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Could not read the selected file.".to_owned());
                let _ = std::fs::remove_file(&failed);
                let _ = std::fs::remove_file(&gave_up);
                self.screen.file_transfer_finished(Some(Err(message)));
                self.dirty = true;
            } else if let Some(taken) = files::take_shared_file(&root) {
                let (bin, name_path) = match taken {
                    Ok(paths) => paths,
                    Err(error) => {
                        self.screen.file_transfer_finished(Some(Err(error)));
                        self.dirty = true;
                        return;
                    }
                };
                let profile_home =
                    profile_dir(self.root.as_ref().expect("production launcher root"), &self.screen.import_profile(ImportKind::Mod));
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
                let opened = android_runtime::share_file(&path_str);
                // The phone's save screen is open now: Android says what came of it.
                if opened && cfg!(target_os = "android") {
                    self.screen.file_transfer_finished(None);
                    self.dirty = true;
                    return;
                }
                if opened {
                    Ok(format!("Exported: {name}"))
                } else {
                    Err(
                        horizon_client::launcher_backend::i18n::tr(if cfg!(windows) {
                            "Couldn't open the folder"
                        } else {
                            "Couldn't open the share sheet"
                        })
                        .into(),
                    )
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
        #[cfg(windows)]
        if self.screen.pack_download_busy()
            || matches!(self.screen.backend().setup(), Setup::Running(_))
            || self.screen.backend().profiles().iter().any(|profile| {
                matches!(
                    &profile.state,
                    horizon_client::launcher_backend::ProfileState::Installing(_)
                )
            })
        {
            self.screen
                .note("Wait for installs to finish before playing.");
            return;
        }
        if let Err(error) = check_game_args(&launch::game_args(self.root.as_ref().expect("production launcher root"))) {
            self.screen.game_args_refused(error);
            return;
        }
        let Some((session, offline)) = self.session_or_wait() else {
            return;
        };
        // Spent: a PC's launcher stays open, and its next Play tries to sign in again.
        self.play_offline = None;
        let backend = self.screen.backend();
        let (name, uuid) = match (offline, backend.account()) {
            (Some(player), _) => (Some(player.name), Some(player.uuid)),
            (None, Some(Account::Offline { name })) if session.is_none() => (Some(name), None),
            _ => (None, None),
        };
        let profile = backend.selected_profile();
        let vanilla_only = backend.profile_is_named_vanilla(&profile);
        if vanilla_only {
            let root = self.root.as_ref().expect("production launcher root");
            // Play may have prepared the other engine again since it renewed the profile's mods.
            launch::renew_named_vanilla_mods(root, &profile, &backend.profile_game(&profile));
            if let Err(error) = launch::check_named_vanilla_launch(root, &profile, &launch::game_args(root)) {
                self.screen.note(error);
                self.dirty = true;
                return;
            }
        }
        let launch = Launch {
            game: backend.profile_game(&profile),
            profile,
            vanilla_only,
            name,
            session: session.is_some(),
            uuid,
        };
        // A PC plays in a child process and the launcher stays: only the session is written.
        #[cfg(windows)]
        {
            let _ = event_loop;
            if let Err(error) = self.spawn_game(&launch, session.as_ref()) {
                eprintln!("Meridian: could not start the game: {error}");
                self.screen
                    .note(format!("Could not start the game: {error}"));
            }
        }
        #[cfg(not(windows))]
        match launch::write(self.root.as_ref().expect("production launcher root"), &launch, session.as_ref()) {
            Ok(()) => {
                self.play = true;
                event_loop.exit();
            }
            Err(error) => {
                eprintln!("Meridian: could not hand the game its profile: {error}");
                self.screen
                    .note(format!("Could not start the game: {error}"));
                self.dirty = true;
            }
        }
    }

    /// The session Play goes on with, and the online account it goes on as without one (neither
    /// for an offline name). When the online account isn't ready, a failed or expired sign-in is
    /// restarted and Play goes on when it's done (`poll_play_pending`); otherwise the note says
    /// why.
    #[allow(clippy::type_complexity)]
    fn session_or_wait(
        &mut self,
    ) -> Option<(
        Option<horizon_client::launcher_backend::GameSession>,
        Option<horizon_client::launcher_backend::OfflinePlayer>,
    )> {
        let backend = self.screen.backend();
        let error = match backend.game_session() {
            Ok(session) => return Some((session, None)),
            Err(error) => error,
        };
        // This Play already waited for the sign-in: it isn't tried again.
        if let Some(player) = &self.play_offline {
            return Some((None, Some(player.clone())));
        }
        eprintln!("Meridian: not playing yet: {error}");
        let i18n = horizon_client::launcher_backend::i18n::tr;
        // A restore still running isn't restarted, only waited for.
        let starting = matches!(backend.sign_in(), horizon_client::launcher_backend::SignIn::Starting);
        if self.screen.retry_sign_in() || starting {
            self.play_pending = Some(Instant::now());
            self.screen.note(i18n(SIGNING_IN));
        } else if let Some(player) = self.screen.backend().offline_player() {
            self.play_offline = Some(player.clone());
            return Some((None, Some(player)));
        } else {
            self.screen.note(i18n(&error));
        }
        self.dirty = true;
        None
    }

    /// Play waiting on a restarted sign-in: goes on once there is a session, and says why if the
    /// sign-in ends without one or takes over `PLAY_SIGN_IN_WAIT`.
    fn poll_play_pending(&mut self, event_loop: &ActiveEventLoop) {
        let Some(at) = self.play_pending else { return };
        let backend = self.screen.backend();
        let Err(error) = backend.game_session() else {
            self.play_pending = None;
            // Play from the top: what is queued for the account goes up first.
            self.handle_launcher_action(Some(Action::Play), event_loop);
            return;
        };
        let sign_in = backend.sign_in();
        let starting = matches!(sign_in, horizon_client::launcher_backend::SignIn::Starting);
        if starting && at.elapsed() < PLAY_SIGN_IN_WAIT {
            return;
        }
        self.play_pending = None;
        // No connection: the account saved here plays on without one.
        if let Some(player) = backend.offline_player() {
            self.play_offline = Some(player);
            self.handle_launcher_action(Some(Action::Play), event_loop);
            return;
        }
        let reason = match sign_in {
            horizon_client::launcher_backend::SignIn::Failed(reason) => reason,
            _ => error,
        };
        self.screen
            .note(horizon_client::launcher_backend::i18n::tr(&reason));
        self.dirty = true;
    }

    /// Starts the version's program ([`engines::program`]) with no arguments and `HORIZON_RESOURCES`
    /// set, so it plays, in the profile's folder with its output in `logs/game-output.log`.
    #[cfg(windows)]
    fn spawn_game(
        &mut self,
        launch: &Launch,
        session: Option<&horizon_client::launcher_backend::GameSession>,
    ) -> std::io::Result<()> {
        // The version's own program. Without it nothing starts, and no session file is written.
        let Some(program) = engines::program(&launch.game) else {
            self.screen.note(engines::unavailable(&launch.game));
            self.dirty = true;
            return Ok(());
        };
        launch::write_for_pc(self.root.as_ref().expect("production launcher root"), launch, session)?;
        let env = launch::game_env(self.root.as_ref().expect("production launcher root"), launch);
        std::fs::create_dir_all(&env.dir)?;
        // A new profile plays the way Vanilla does (options, graphics).
        if let Err(error) = launch::inherit_settings(self.root.as_ref().expect("production launcher root"), &env.dir) {
            eprintln!(
                "Meridian: profile {} keeps the default settings: {error}",
                launch.profile
            );
        }
        // This version's mods only: another's never reach its profile.
        let shipped = engines::root(self.root.as_ref().expect("production launcher root"), &launch.game);
        // A named Vanilla profile takes only the shipped packages, as everywhere else.
        if launch.vanilla_only {
            launch::seed_named_vanilla_mods(&shipped, &env.dir);
        } else {
            launch::seed_builtin_mods(&shipped, &env.dir);
        }
        let logs = self.root.as_ref().expect("production launcher root").join("logs");
        std::fs::create_dir_all(&logs)?;
        let output = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("game-output.log"))?;
        let child = std::process::Command::new(program)
            .current_dir(&env.dir)
            .envs(env.vars)
            .env("MERIDIAN_LAUNCHER_STOP_STDIN", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()?;
        self.child = Some(child);
        let started = Instant::now();
        self.child_started = Some(started);
        self.screen.set_game_running(Some(started));
        self.dirty = true;
        Ok(())
    }

    /// Looks after the game this launcher started. When it ends the window comes back, with a note
    /// if it didn't end well. True while it plays.
    #[cfg(windows)]
    fn wait_for_game(&mut self) -> bool {
        let Some(child) = &mut self.child else {
            return false;
        };
        let ended = match child.try_wait() {
            Ok(None) => return true,
            Ok(Some(status)) => Some(status.success()),
            Err(error) => {
                eprintln!("Meridian: lost the game's process: {error}");
                return true;
            }
        };
        self.child = None;
        self.child_started = None;
        self.screen.set_game_running(None);
        // What Play said ("Compiling mods…") is over with.
        self.screen.clear_note();
        if ended == Some(false) {
            self.screen.note(horizon_client::launcher_backend::i18n::tr(
                "The game closed unexpectedly last time.",
            ));
        }
        if let Some(window) = &self.window {
            window.set_visible(true);
            window.set_minimized(false);
            window.focus_window();
            window.request_redraw();
        }
        self.dirty = true;
        false
    }

    #[cfg(windows)]
    fn request_game_stop(&mut self) {
        use std::io::Write;
        let result = self
            .child
            .as_mut()
            .and_then(|child| child.stdin.as_mut())
            .ok_or_else(|| std::io::Error::other("game stop pipe is unavailable"))
            .and_then(|pipe| pipe.write_all(&[1]));
        if let Err(error) = result {
            eprintln!("Meridian: could not request game shutdown: {error}");
            self.screen
                .note("Could not request game shutdown. Try again or close the game window.");
            self.screen.set_game_running(self.child_started);
        }
        self.dirty = true;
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

    #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
    fn observe_installed_search_ime(&mut self, height: u32) -> bool {
        let ticket = self.screen.android_installed_search_ime_ticket();
        // The OS can consume Back to dismiss a docked IME without forwarding
        // the key. Count the visible-to-hidden edge only for the same focus
        // session; a new or floating/unmeasured editor still owns its first key.
        if installed_ime_dismissed(&mut self.installed_ime_visible_ticket, ticket, height)
            && self.screen.release_android_installed_search_ime()
        {
            self.sync_keyboard(false);
            self.dirty = true;
            return true;
        }
        false
    }

    #[cfg(target_os = "android")]
    fn sync_add_ime(&mut self, ime: u32) {
        let surface = self.size();
        let ticket = self.screen.android_overlay_sheet_ticket();
        if self.add_ime.update(ticket, surface, ime) {
            self.cutout = None;
            self.dirty = true;
        }
        self.dirty |= self.screen.set_android_overlay_ime_occlusion(self.add_ime.obscured);
    }

    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    fn reset_qa_ime(&mut self) {
        self.qa_ime.invalidate();
        self.reset_qa_ime_viewport();
    }

    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    fn resize_qa_ime(&mut self, surface: [u32; 2]) {
        self.qa_ime.resized(surface);
        self.reset_qa_ime_viewport();
    }

    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    fn reset_qa_ime_viewport(&mut self) {
        self.screen.set_offline_qa_add_ime_measured(false);
        self.screen.set_offline_qa_profile_create_ime_measured(false);
        self.ime = 0;
        self.cutout = None;
        self.dirty = true;
    }

    #[cfg(all(target_os = "android", feature = "offline-qa"))]
    fn poll_qa_ime(&mut self, now: Instant) -> u32 {
        let surface = self.size();
        // Create and Profiles search reflow. Add and Detail Name have independent
        // focus generations and keep a stable shell under the visible modal.
        let target = self.screen.android_add_find_ime_ticket()
            .map(|ticket| ticket.wrapping_mul(8).wrapping_add(4))
            .or_else(|| self.screen.android_add_sheet_ticket()
                .map(|ticket| ticket.wrapping_mul(8)))
            .or_else(|| self.screen.android_profile_create_ime_ticket()
                .map(|ticket| ticket.wrapping_mul(8).wrapping_add(1)))
            .or_else(|| self.screen.android_profile_search_ime_ticket()
                .map(|ticket| ticket.wrapping_mul(8).wrapping_add(2)))
            .or_else(|| self.screen.android_installed_search_ime_ticket()
                .map(|ticket| ticket.wrapping_mul(8).wrapping_add(3)))
            .or_else(|| self.screen.android_profile_name_ime_ticket()
                .map(|ticket| ticket.wrapping_mul(8).wrapping_add(5)))
            .filter(|_| self.qa_ime_resumed && self.renderer.is_some())
            .map(|sheet| qa_ime::Target { sheet, surface });
        let read = self.qa_ime_reader;
        self.qa_ime.poll(target, now, |reply| {
            if let Some(app) = horizon_client::ANDROID_APP.get() {
                app.run_on_java_main_thread(Box::new(move || {
                    let value = read();
                    let _ = reply.try_send((Instant::now(), value));
                }));
            }
        });
        // A system Back may close the IME without reaching the launcher as a key.
        if target.is_some_and(|target| target.sheet % 8 == 3)
            && self.qa_ime.settled_dismissal(now)
            && self.screen.release_android_installed_search_ime()
        {
            self.sync_keyboard(false);
            self.dirty = true;
        }
        if target.is_some_and(|target| target.sheet % 8 == 4)
            && self.qa_ime.settled_dismissal(now)
            && self.screen.release_android_detail_add_ime()
        {
            self.sync_keyboard(false);
            self.dirty = true;
        }
        if target.is_some_and(|target| target.sheet % 8 == 5)
            && self.qa_ime.settled_dismissal(now)
            && self.screen.release_android_profile_name_ime()
        {
            self.sync_keyboard(false);
            self.dirty = true;
        }
        let value = self.qa_ime.current(now);
        self.dirty |= self.screen.set_offline_qa_add_ime_measured(value.is_some());
        self.dirty |= self.screen.set_offline_qa_profile_create_ime_measured(value.is_some());
        value.map_or(0, |reading| reading.overlap)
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
                #[cfg(target_os = "android")]
                if let Some(finger) = self.finger.as_mut().filter(|finger| finger.id != id) {
                    finger.row_hold_consumed |= finger.row_hold.take().is_some();
                    self.dirty |= self.screen.stop_android_profile_row_flash();
                    return;
                }
                self.dirty |= self.screen.finish_phone_news_drag(false, 0.0, 0.0);
                self.screen.finish_phone_detail_pull(false);
                if clear_pointer {
                    self.screen.press(((at.0 / density) as f32, (at.1 / density) as f32));
                    self.dirty = true;
                }
                #[cfg(target_os = "android")]
                let row_hold = if clear_pointer {
                    let now = Instant::now();
                    let hold = self.with_ui(|screen, ui| {
                        screen.start_android_profile_row_flash(ui, now)
                            .map(|id| (id, (ui.w, ui.h), now + Duration::from_millis(500)))
                    });
                    self.dirty |= hold.is_some();
                    hold
                } else {
                    None
                };
                self.finger = Some(Finger {
                    id,
                    down: at,
                    last: at,
                    dragging: false,
                    caught: self.screen.catch_glide(),
                    #[cfg(target_os = "android")]
                    row_hold,
                    #[cfg(target_os = "android")]
                    row_hold_consumed: false,
                });
            }
            (TouchPhase::Moved, Some(finger)) if finger.id == id => {
                #[cfg(target_os = "android")]
                if finger.row_hold_consumed { return; }
                let moved = (at.0 - finger.down.0).hypot(at.1 - finger.down.1);
                let down = ((finger.down.0 / density) as f32, (finger.down.1 / density) as f32);
                // A mouse only drags what is made for it: a page scrolls with the wheel.
                if !finger.dragging && moved >= DRAG * density && (clear_pointer || self.screen.draggable(down)) {
                    finger.dragging = true;
                    self.screen.release(false);
                    #[cfg(target_os = "android")]
                    if clear_pointer {
                        finger.row_hold = None;
                        self.dirty |= self.screen.stop_android_profile_row_flash();
                    }
                    // Include the threshold-crossing motion in the first scroll update.
                    // Where it went down decides what it moves (on Mods: a list's pages or the tabs).
                    self.screen.drag_from(down);
                }
                if finger.dragging {
                    let dx = ((at.0 - finger.last.0) / density) as f32;
                    let dy = ((at.1 - finger.last.1) / density) as f32;
                    if clear_pointer {
                        self.screen.drag(dx, dy, Instant::now());
                    } else {
                        // What a mouse holds stops with it.
                        self.screen.scroll(dx, dy);
                    }
                    finger.last = at;
                }
            }
            (TouchPhase::Ended, Some(finger)) if finger.id == id => {
                let tapped = !finger.dragging && !finger.caught;
                if finger.dragging && clear_pointer { self.screen.let_go(Instant::now()); }
                let down = ((finger.down.0 / density) as f32, (finger.down.1 / density) as f32);
                #[cfg(target_os = "android")]
                let tapped = tapped && !finger.row_hold_consumed;
                let dx = ((at.0 - finger.last.0) / density) as f32;
                let dy = ((at.1 - finger.last.1) / density) as f32;
                self.dirty |= self.screen.finish_phone_news_drag(finger.dragging, dx, dy);
                self.screen.finish_phone_detail_pull_with_offset(finger.dragging, dx, dy);
                self.finger = None;
                let tapped = tapped && (clear_pointer || self.with_ui(|screen, ui| screen.same_target(ui, down)));
                self.screen.release(tapped);
                #[cfg(target_os = "android")]
                if clear_pointer { self.dirty |= self.screen.stop_android_profile_row_flash(); }
                if tapped {
                    self.click(event_loop);
                }
                if clear_pointer {
                    // A lifted finger points at nothing, so nothing stays highlighted where it was.
                    self.pointer = (-1.0, -1.0);
                }
            }
            (TouchPhase::Cancelled, Some(finger)) if finger.id == id => {
                self.screen.release(false);
                #[cfg(target_os = "android")]
                if clear_pointer { self.dirty |= self.screen.stop_android_profile_row_flash(); }
                self.dirty |= self.screen.finish_phone_news_drag(false, 0.0, 0.0);
                self.screen.finish_phone_detail_pull(false);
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

    /// Draws at Windows' own size, times what the player chose (Ctrl with + and -).
    #[cfg(windows)]
    fn fit(&self, window: &Window) {
        desktop_density(window.inner_size(), window.scale_factor() * f64::from(self.screen.zoom()));
    }

    #[cfg(windows)]
    fn press_shortcut(&mut self, event_loop: &ActiveEventLoop, key: Shortcut) {
        let action = self.with_ui(|screen, ui| screen.shortcut(key, ui));
        self.handle_launcher_action(action, event_loop);
        if let (Shortcut::Zoom(_), Some(window)) = (key, self.window.clone()) {
            self.fit(&window);
        }
        self.sync_cursor();
    }

    #[cfg(windows)]
    fn wheel(&mut self, delta: winit::event::MouseScrollDelta) {
        self.with_ui(|screen, ui| {
            // UI pixels, positive when the wheel turns up.
            let dy = match delta {
                winit::event::MouseScrollDelta::LineDelta(_, y) => y * 100.0,
                winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / ui.density,
            };
            screen.wheel(ui.cursor, dy);
        });
        self.sync_cursor();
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
                CursorKind::Resize => winit::window::CursorIcon::ColResize,
            });
        }
    }
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        {
            self.qa_ime_resumed = true;
            self.reset_qa_ime();
        }
        // Perhaps with a connection again.
        self.screen.reload_home_lists();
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
        // A PC's window (R1): 1280x720, never smaller than the launcher fits, with Meridian's icon from the
        // embedded Windows resource (`packaging/windows/exe.rs`, ordinal 1).
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            self.icon_accent = None;
            let icon = winit::window::Icon::from_resource(1, Some(winit::dpi::PhysicalSize::new(64, 64))).ok();
            let attributes = attributes
                .with_class_name(horizon_client::launcher_backend::one_launcher::WINDOW_CLASS)
                .with_window_icon(icon.clone())
                .with_taskbar_icon(icon)
                .with_theme(Some(winit::window::Theme::Dark))
                .with_min_inner_size(winit::dpi::LogicalSize::new(800.0, 600.0))
                .with_resizable(true);
            // Where it was the last time, unless that screen is gone.
            let screens = event_loop.available_monitors().map(|screen| {
                let (at, size) = (screen.position(), screen.size());
                (at.x, at.y, size.width, size.height)
            });
            self.place = self.screen.window_place().filter(|place| place.reachable(screens));
            match self.place {
                Some(place) => attributes
                    .with_position(winit::dpi::PhysicalPosition::new(place.x, place.y))
                    .with_inner_size(winit::dpi::PhysicalSize::new(place.w, place.h))
                    .with_maximized(place.full),
                None => attributes.with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0)),
            }
        };
        let made = event_loop
            .create_window(attributes)
            .map_err(Into::into)
            .and_then(|window| {
                let window = Arc::new(window);
                #[cfg(windows)]
                {
                    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    if let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) {
                        use horizon_client_render::level_loading::{Ink, north_star};
                        let mut mark = Vec::new();
                        north_star(|corners, ink| mark.push((corners, match ink {
                            Ink::White => 0xffffff, Ink::Gray => 0x706d80,
                            Ink::Accent => 0xa575f6, Ink::Star => 0xd7baff,
                        })));
                        horizon_client::launcher_backend::one_launcher::show_start(
                            handle.hwnd.get(),
                            window.scale_factor(),
                            &mark,
                        );
                    }
                }
                let renderer = loading_renderer(
                    window.clone(),
                    false,
                    Some(&self.gui.atlas),
                    Some(&self.gui.panorama),
                    None,
                    self.settings.horizon.api,
                    false,
                    horizon_client::graphics::RayTracingMode::Off,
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
                {
                    let (scale, size) = (window.scale_factor() as f32, window.inner_size());
                    let font = std::env::var("MERIDIAN_FONT_SCALE").ok().and_then(|v| v.parse().ok());
                    let short = size.width.min(size.height) as f32 / scale;
                    horizon_client::ui_theme::set_min_density(
                        scale * horizon_client::mobile_launcher::text_scale(font.unwrap_or(1.0), short),
                    );
                }
                #[cfg(windows)]
                self.fit(&window);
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
        #[cfg(target_os = "android")]
        {
            self.dirty |= self.screen.finish_phone_news_drag(false, 0.0, 0.0);
            self.screen.finish_phone_detail_pull(false);
            self.dirty |= self.screen.stop_android_profile_row_flash();
            self.finger = None;
        }
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        {
            self.qa_ime_resumed = false;
            self.reset_qa_ime();
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.suspend();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone().filter(|w| w.id() == id) else {
            return;
        };
        // The window outlives the game it started: it holds the game's Stop.
        #[cfg(windows)]
        if self.child.is_some() && matches!(event, WindowEvent::CloseRequested) {
            window.set_minimized(true);
            return;
        }
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.dirty = true;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                #[cfg(all(target_os = "android", feature = "offline-qa"))]
                self.resize_qa_ime([size.width, size.height]);
                #[cfg(target_os = "android")]
                {
                    self.cutout = None;
                    // Repack the launcher's atlas before the first frame at the new size.
                    // A portrait shelf can otherwise run out of space on the larger landscape cover.
                    horizon_client::ui_theme::reset_atlas();
                }
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
                #[cfg(target_os = "android")]
                self.sync_add_ime(0); // the old overlap belongs to the old surface
                #[cfg(windows)]
                {
                    self.fit(&window);
                    self.sync_cursor();
                }
                window.request_redraw();
            }
            #[cfg(windows)]
            WindowEvent::ScaleFactorChanged { .. } => {
                self.fit(&window);
                self.sync_cursor();
                window.request_redraw();
            }
            #[cfg(all(target_os = "android", feature = "offline-qa"))]
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Focused(false) => {
                self.dirty |= self.screen.finish_phone_news_drag(false, 0.0, 0.0);
                self.screen.finish_phone_detail_pull(false);
                self.dirty |= self.screen.stop_android_profile_row_flash();
                self.finger = None;
                self.reset_qa_ime();
            }
            #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
            WindowEvent::Focused(false) => {
                self.dirty |= self.screen.finish_phone_news_drag(false, 0.0, 0.0);
                self.screen.finish_phone_detail_pull(false);
                self.dirty |= self.screen.stop_android_profile_row_flash();
                self.finger = None;
            }
            #[cfg(windows)]
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
            }
            #[cfg(windows)]
            WindowEvent::MouseWheel { delta, .. } => {
                self.wheel(delta);
            }
            #[cfg(windows)]
            WindowEvent::CursorLeft { .. } if self.finger.is_none() => {
                // Nothing stays lit where the mouse left.
                self.pointer = (-1.0, -1.0);
            }
            #[cfg(windows)]
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: button @ (MouseButton::Back | MouseButton::Forward),
                ..
            } => {
                let back = button == MouseButton::Back;
                self.press_shortcut(event_loop, if back { Shortcut::Back } else { Shortcut::Forward });
            }
            #[cfg(windows)]
            WindowEvent::DroppedFile(path) => {
                // Only the Skins page takes a dropped file, as its picked skin.
                if self.screen.showing_skins() && self.child.is_none()
                    && let Err(error) = horizon_client::launcher_backend::desktop_picker::stage_skin(
                        &path, self.root.as_ref().expect("production launcher root"),
                    )
                {
                    eprintln!("Meridian: dropped skin not taken: {error}");
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x, position.y);
                #[cfg(windows)]
                {
                    if self.finger.as_ref().is_some_and(|f| f.id == MOUSE_DRAG_ID) {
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
                button: MouseButton::Right,
                ..
            } if self.finger.is_none() => {
                if self.with_ui(|screen, ui| screen.desktop_profile_context(ui)) {
                    self.sync_cursor();
                    window.request_redraw();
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
                if self.finger.as_ref().is_some_and(|f| f.id == MOUSE_DRAG_ID) {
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
            WindowEvent::Focused(true) => {
                // Packs may have been put in the folder, or taken out, in Explorer.
                self.screen.refresh_profile_pack_files();
                self.dirty = true;
            }
            #[cfg(windows)]
            WindowEvent::Focused(false) => {
                if self.finger.as_ref().is_some_and(|f| f.id == MOUSE_DRAG_ID) {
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
                if let PhysicalKey::Code(code) = event.physical_key {
                    let typing = self.screen.wants_text();
                    if let Some(key) = shortcut(code, self.modifiers, typing) {
                        let again = matches!(key, Shortcut::Next(_) | Shortcut::Page(_) | Shortcut::Zoom(_));
                        if again || !event.repeat {
                            self.press_shortcut(event_loop, key);
                        }
                        return;
                    }
                    let press = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space);
                    if press && let Some(at) = self.with_ui(|screen, ui| {
                        screen.focused_point(ui).map(|at| (f64::from(at.0 * ui.density), f64::from(at.1 * ui.density)))
                    }) {
                        // The control Tab chose is pressed where it is; the mouse stays where it was.
                        if !event.repeat {
                            let pointer = std::mem::replace(&mut self.pointer, at);
                            self.click(event_loop);
                            self.pointer = pointer;
                            self.sync_cursor();
                        }
                        return;
                    }
                }
                // AltGr is Ctrl and Alt: it types characters, it isn't a shortcut.
                #[cfg(windows)]
                if self.modifiers.control_key() && !self.modifiers.alt_key() {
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
                #[cfg(target_os = "android")]
                if event.logical_key
                    == winit::keyboard::Key::Named(winit::keyboard::NamedKey::BrowserBack)
                    || event.physical_key == PhysicalKey::Code(KeyCode::Escape)
                {
                    // Give an unmeasured or floating keyboard first refusal too.
                    // Don't let a stale probe from the previous focus eat a second Back.
                    if self.screen.android_profile_name_sheet_open() {
                        self.screen.escape();
                        self.sync_keyboard(false);
                        self.dirty = true;
                        return;
                    }
                    #[cfg(feature = "offline-qa")]
                    {
                        let now = Instant::now();
                        let naming = self.screen.android_profile_create_ime_ticket().is_some();
                        let library = self.screen.android_profile_search_ime_ticket().is_some();
                        let installed = self.screen.android_installed_search_ime_ticket().is_some();
                        let add_find = self.screen.android_add_find_ime_ticket().is_some();
                        let unmeasured_input = (naming || library || installed || add_find)
                            && self.qa_ime.current(now).is_none()
                            && self.screen.wants_text();
                        if self.qa_ime.owns_back(now) || unmeasured_input {
                            // A visible (even floating) IME or an in-flight name sample can
                            // own Back. Hide it without discarding the draft. Legacy Add keeps its existing behavior.
                            window.set_ime_allowed(false);
                            if naming {
                                self.screen.release_offline_qa_profile_create_ime();
                                self.keyboard = false;
                            }
                            if library {
                                self.screen.release_android_profile_search_ime();
                                self.keyboard = false;
                            }
                            if installed {
                                self.screen.release_android_installed_search_ime();
                                self.keyboard = false;
                            }
                            if self.screen.release_android_detail_add_ime() {
                                self.keyboard = false;
                            }
                            self.dirty = true;
                            return;
                        }
                    }
                    #[cfg(not(feature = "offline-qa"))]
                    let installed_already_hidden = self.observe_installed_search_ime(
                        android_runtime::launcher_ime_height(),
                    );
                    #[cfg(feature = "offline-qa")]
                    let installed_already_hidden = false;
                    if self.screen.release_android_installed_search_ime()
                        || self.screen.release_android_detail_add_ime()
                    {
                        window.set_ime_allowed(false);
                        self.keyboard = false;
                    } else if installed_already_hidden || self.ime == 0 {
                        self.screen.escape();
                    } else if self.screen.release_android_profile_search_ime() {
                        window.set_ime_allowed(false);
                        self.keyboard = false;
                    }
                    self.sync_keyboard(false);
                    self.dirty = true;
                    return;
                }
                #[cfg(windows)]
                if event.physical_key == PhysicalKey::Code(KeyCode::Escape) {
                    self.screen.escape();
                    self.sync_cursor();
                    return;
                }
                // External keyboards can turn the focused phone model, never an unfocused
                // page or a field being edited through the platform input method.
                if self.ime == 0
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::ArrowLeft | KeyCode::ArrowRight))
                    && self.screen.rotate_focused_preview(event.physical_key == PhysicalKey::Code(KeyCode::ArrowRight))
                {
                    window.request_redraw();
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

    #[cfg(windows)]
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        let full = self.window.as_ref().is_some_and(|window| window.is_maximized());
        self.screen.keep_window(self.place.map(|place| Place { full, ..place }));
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // By now Windows has told all of a change, so a maximized window doesn't pass for a placed one.
        #[cfg(windows)]
        if let Some(window) = &self.window
            && !window.is_maximized()
            && window.is_minimized() == Some(false)
            && let Ok(at) = window.outer_position()
        {
            let size = window.inner_size();
            self.place = Some(Place { x: at.x, y: at.y, w: size.width, h: size.height, full: false });
        }
        #[cfg(windows)]
        let playing = self.wait_for_game();
        #[cfg(not(windows))]
        let playing = false;
        let now = Instant::now();
        #[cfg(target_os = "android")]
        if self.screen.android_profile_row_flash_deadline().is_some_and(|deadline| now >= deadline) {
            self.dirty |= self.screen.stop_android_profile_row_flash();
        }
        #[cfg(target_os = "android")]
        if let Some((owner, viewport, down)) = self.finger.as_mut().and_then(|finger| {
            if finger.row_hold.as_ref().is_none_or(|(_, _, deadline)| now < *deadline) {
                return None;
            }
            let (owner, viewport, _) = finger.row_hold.take()?;
            Some((owner, viewport, finger.down))
        }) {
            // Repaint hit layout from the initiating finger, not a stale global
            // hover cursor or whichever item now shares a sorted row index.
            let pointer = std::mem::replace(&mut self.pointer, down);
            let opened = self.with_ui(|screen, ui| {
                (ui.w, ui.h) == viewport && screen.hold_android_profile_row(ui, &owner)
            });
            self.pointer = pointer;
            if let Some(finger) = &mut self.finger {
                // An expired hold cannot also tap a new route/row or the sheet on lift,
                // even when revalidation prevented its owner menu from opening.
                finger.row_hold_consumed = true;
            }
            self.dirty |= opened;
        }
        let seconds = now.duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        let ime = self.poll_qa_ime(now);
        #[cfg(not(all(target_os = "android", feature = "offline-qa")))]
        let ime = android_runtime::launcher_ime_height();
        #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
        self.observe_installed_search_ime(ime);
        #[cfg(target_os = "android")]
        if (ime > 0) != (self.ime > 0) {
            self.cutout = None;
        }
        self.dirty |= ime != self.ime;
        self.ime = ime;
        // A PC has no display cutout or home bar: its safe area stays zero.
        #[cfg(target_os = "android")]
        {
            let before = self.add_ime;
            self.sync_add_ime(ime);
            // Back can put the keyboard away without reaching the launcher as a key.
            if before.obscured > 0
                && self.add_ime.obscured == 0
                && before.ticket == self.add_ime.ticket
                && self.screen.android_add_keyboard_closed()
            {
                self.sync_keyboard(false);
                self.dirty = true;
            }
        }
        #[cfg(target_os = "android")]
        let cutout = {
            let platform = if OFFLINE_QA { android_runtime::LauncherInsets::default() }
                else { android_runtime::launcher_insets() };
            if ime == 0 && self.add_ime.obscured == 0 {
                self.unobscured_cutout = platform;
            }
            if self.add_ime.obscured != 0 { self.unobscured_cutout } else { platform }
        };
        #[cfg(target_os = "android")]
        if self.cutout != Some(cutout) {
            self.cutout = Some(cutout);
            self.dirty = true;
            let [width, height] = if self.add_ime.ticket.is_some() {
                self.add_ime.shell
            } else {
                self.size()
            };
            let density = self.with_ui(|_, ui| ui.density);
            let [left, top, right, bottom] = cutout.safe.map(|pixels| pixels as f32 / density);
            let notch = SafeInsets {
                top,
                right,
                bottom,
                left,
            };
            let mut safe = SafeInsets::android_window(
                width as f32 / density, height as f32 / density, notch, OFFLINE_QA,
            );
            // Only ordinary text routes have an already-shrunken batch. Add owns its
            // separate inset; the route's original safe area cannot follow the keyboard.
            if ime > 0 && self.add_ime.ticket.is_none() {
                safe.bottom = 0.0;
            }
            self.screen.set_safe_insets(safe);
            self.screen.set_keyboard_open(ime > 0);
            self.screen.set_android_chrome_insets(
                cutout.occupied_top.map(|pixels| pixels as f32 / density),
                cutout.occupied_bottom.map(|pixels| pixels as f32 / density),
            );
        }
        #[cfg(target_os = "android")]
        if let Some((ticket, receiver, mut prior)) = self.pending_cover.take() {
            if self.screen.pending_share_ticket() == Some(ticket) {
                match receiver.try_recv() {
                    Ok(rich) => {
                        if let Some(rich) = rich {
                            match prior.as_mut() {
                                Action::ShareProfileLink { url, .. } |
                                Action::ShareProfileCard { link: Some((url, _)), .. } => *url = rich,
                                _ => {}
                            }
                        }
                        self.handle_launcher_action(Some(*prior), event_loop);
                        self.dirty = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        self.pending_cover = Some((ticket, receiver, prior));
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.handle_launcher_action(Some(*prior), event_loop);
                        self.dirty = true;
                    }
                }
            }
        }
        #[cfg(target_os = "android")]
        if let Some(ticket) = self.pending_share {
            let cancel = self.screen.pending_share_ticket() != Some(ticket);
            let result = android_runtime::profile_card_status(ticket, cancel);
            if result != 0 || cancel {
                self.pending_share = None;
                self.screen.finish_card_share(ticket, result);
                self.dirty = true;
            }
        }
        self.dirty |= self.screen.poll();
        // The fixture never starts jobs, reads pending receipts, warms game files or hands off. Beside a
        // running game all of it rests: the controller is the game's then, and nothing gets prepared.
        if !OFFLINE_QA && !playing {
            self.poll_diagnostics_export();
            self.poll_file_transfer();
            #[cfg(target_os = "android")]
            self.poll_profile_link();
            self.poll_play_pending(event_loop);
            if self.screen.take_play_when_ready() {
                self.handle_launcher_action(Some(Action::Play), event_loop);
                self.dirty = true;
            }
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
                let selected = self.screen.backend().selected_profile();
                if self.play_requested_at.is_some()
                    && !self.play_compile_retried
                    && self.screen.backend().profile_game(&selected) == horizon_core::VANILLA_VERSION
                {
                    let dir = profile_dir(self.root.as_ref().expect("production launcher root"), &selected);
                    if !self.screen.backend().profile_is_named_vanilla(&selected) {
                        launch::seed_builtin_mods(self.root.as_ref().expect("production launcher root"), &dir);
                    }
                    if !self.screen.backend().profile_is_named_vanilla(&selected)
                        && android_runtime::mods_need_compile(&dir)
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
                self.screen.drop_note(horizon_client::launcher_backend::i18n::tr("Finishing game files…"));
                self.hand_off(event_loop);
            }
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
        #[cfg(target_os = "android")]
        let working = working || self.pending_share.is_some() || self.pending_cover.is_some();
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
        let wake = self.next_frame;
        #[cfg(windows)]
        let wake = if playing { wake.min(now + Duration::from_millis(500)) } else { wake }; // for the game's end
        #[cfg(target_os = "android")]
        let wake = wake.min(self.screen.android_profile_row_flash_deadline().unwrap_or(wake))
            .min(self.finger.as_ref().and_then(|finger| finger.row_hold.as_ref())
                .map_or(wake, |(_, _, deadline)| *deadline));
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        let wake = wake.min(self.qa_ime.next_check().unwrap_or(wake));
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}
