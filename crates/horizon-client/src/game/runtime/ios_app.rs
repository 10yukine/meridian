// game-module-cfg: target_os = "ios"
// game-module-visibility: pub(crate)
//! The iPhone's one event loop (`docs/plans/ios-on-phone-prepare-2026-12-08.md`, "test9 plan").
//! winit's `run_app` never returns on iOS and a second loop cannot be made, so the launcher and the
//! game take turns on the one loop:
//!
//! - Every open runs the launcher (`mobile_launcher_host`). Play, in a process that did not run
//!   the JVM, starts the game right there: the launcher's window and surface go, the game's normal
//!   start-up runs from the launcher's callback (`entry::ios_run`, up to `run_loading`), and
//!   `run_loading` gives its `App` to this module instead of running a loop of its own.
//! - A start that finds a pending launch (after a preparation, whose JVM heap must not sit next to
//!   the game) has no launcher loop: `run_loading` runs the game's loop through this wrapper.
//! - winit ignores `exit()` on iOS (the patched copy keeps the request, `exiting()`): when the
//!   game asks, this module does what the end of `run_loading` and `entry::start` would, then ends
//!   the process. The next open shows the launcher.
//!
//! ponytail: neither the game nor the launcher can run twice in one process (their globals, the
//! one event loop), so there is no game -> launcher round trip: quitting the game ends the app.
//! The upgrade is a clean teardown of both, to switch back and forth.
use super::*;
use horizon_client::launcher_backend::launch::{self, Launch};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

/// The launcher's loop is the one running: a game that starts now gives its `App` over.
static HOSTED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The `App` a game started from the launcher's loop made (main thread).
    static HANDOVER: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// A game's start-up has given its loop over and is still to run (`entry::start` then keeps what
/// it holds and returns).
pub(crate) fn handed_over() -> bool {
    HANDOVER.with(|slot| slot.borrow().is_some())
}

/// Whether `run_loading` is running inside the launcher's loop.
pub(super) fn hosted() -> bool {
    HOSTED.load(Ordering::Relaxed)
}

/// `run_loading`'s `App`, for the launcher's loop to run.
pub(super) fn hand_over(app: App) {
    HANDOVER.with(|slot| *slot.borrow_mut() = Some(app));
}

enum IosApp<'a> {
    Launcher(Box<mobile_launcher_host::Host>),
    /// The launcher is gone and the game's start-up is running.
    Starting,
    Game(&'a mut App),
}

/// The launcher on iOS: the loop it and then the game run in. Never returns.
pub(super) fn run_launcher(host: mobile_launcher_host::Host) -> Result<bool> {
    HOSTED.store(true, Ordering::Relaxed);
    super::event_loop::new_event_loop()?.run_app(&mut IosApp::Launcher(Box::new(host)))?;
    Ok(false)
}

/// The game's own loop, for a start that has no launcher loop. Never returns.
pub(super) fn run_game(app: &mut App) -> std::result::Result<(), EventLoopError> {
    super::event_loop::new_event_loop()?.run_app(&mut IosApp::Game(app))
}

impl IosApp<'_> {
    /// Play: the game's start for `launch` takes the launcher's place.
    fn play(&mut self, event_loop: &ActiveEventLoop, launch: Launch) {
        let IosApp::Launcher(host) = self else { return };
        // Checked while the launcher is up: a refusal stays on its screen.
        let startup = match crate::entry::ios_startup(&launch) {
            Ok(startup) => startup,
            Err(error) => return host.refuse(error.to_string()),
        };
        let IosApp::Launcher(mut host) = std::mem::replace(self, IosApp::Starting) else {
            return;
        };
        host.leave();
        drop(host);
        horizon_client::ui_theme::leave_launcher();
        // The game's start-up runs here, on the main thread as it always has, and returns when
        // `run_loading` has handed its `App` over.
        crate::entry::ios_run(startup);
        let Some(app) = HANDOVER.with(|slot| slot.borrow_mut().take()) else {
            eprintln!("Meridian: the game did not start");
            meridian_ios::exit_now();
        };
        // The game lives as long as the process does.
        let app: &'static mut App = Box::leak(Box::new(app));
        // This loop resumed already: the game makes its own window and surface now.
        app.resumed(event_loop);
        *self = IosApp::Game(app);
        // The launcher's wait for its next frame no longer applies.
        event_loop.set_control_flow(ControlFlow::Poll);
    }
}

/// The app's Documents folder, where the launcher keeps the hand-off files (`entry::ios` set it).
fn root() -> Option<std::path::PathBuf> {
    std::env::var_os("HORIZON_HOME").map(Into::into)
}

/// What `run_loading`'s end and `entry::start`'s would do, and the process ends. The closing save
/// ran already (`about_to_wait` -> `poll_closing_save`); `exiting` is the last pass, as winit gives
/// it on the platforms whose loop ends.
fn game_ended(app: &mut App, event_loop: &ActiveEventLoop) -> ! {
    // A quit is no ending to come back from: the next open shows the launcher.
    if let Some(root) = root() {
        launch::clear_resume(&root);
    }
    app.exiting(event_loop);
    narrator::stop();
    let error = match app {
        App::Ready(split) => {
            if let Err(error) = write_report(&split.host) {
                eprintln!("Meridian: the report was not written: {error}");
            }
            split.host.error.take()
        }
        App::Loading(loading) => loading.error.take(),
    };
    if let Some(error) = error {
        log::error!("Horizon: {error}");
        horizon_client::logging::flush();
        crate::crash::report_error(&horizon_client::logging::game_home(), "client", &*error);
    }
    horizon_hooks::engine::shutdown();
    horizon_client::logging::flush();
    meridian_ios::exit_now()
}

impl ApplicationHandler for IosApp<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        match self {
            IosApp::Launcher(host) => host.resumed(event_loop),
            IosApp::Starting => {}
            IosApp::Game(app) => {
                app.resumed(event_loop);
                // The process lived through the background: nothing to come back to.
                if let Some(root) = root() {
                    launch::clear_resume(&root);
                }
            }
        }
    }
    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        match self {
            IosApp::Launcher(host) => host.suspended(event_loop),
            IosApp::Starting => {}
            IosApp::Game(app) => {
                app.suspended(event_loop);
                // iOS may end the app here without a word: the next open goes back to the game
                // (the launcher presses Play), unless `resumed` or a quit takes this back.
                if let Some(root) = root() {
                    launch::mark_resume(&root);
                }
            }
        }
        // iOS may end a backgrounded app without a word: the lines still queued for the log's
        // writer thread go to the file now. (touch-debug.log writes each line at once.)
        horizon_client::logging::flush();
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match self {
            IosApp::Launcher(host) => host.window_event(event_loop, id, event),
            IosApp::Starting => {}
            IosApp::Game(app) => app.window_event(event_loop, id, event),
        }
    }
    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if let IosApp::Game(app) = self {
            app.device_event(event_loop, id, event);
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        match self {
            IosApp::Launcher(host) => {
                host.about_to_wait(event_loop);
                if event_loop.exiting() {
                    // The launcher could not show (winit never leaves the loop here).
                    let why = host.failure().map_or_else(String::new, |e| e.to_string());
                    eprintln!("Meridian: the launcher stopped: {why}");
                    meridian_ios::exit_now();
                }
                if let Some(launch) = host.take_handover() {
                    self.play(event_loop, launch);
                }
            }
            IosApp::Starting => {}
            IosApp::Game(app) => {
                // The request may have come in an event, before this pass.
                if !event_loop.exiting() {
                    app.about_to_wait(event_loop);
                }
                if event_loop.exiting() {
                    game_ended(app, event_loop);
                }
            }
        }
    }
    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        // winit's own call (the app is terminating): the game saves as it would on any platform.
        if let IosApp::Game(app) = self {
            app.exiting(event_loop);
        }
        horizon_client::logging::flush();
    }
}
