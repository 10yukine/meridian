//! Meridian iOS scratch (test5): `Documents/touch-debug.log`, so one test run says why touches miss
//! the on-screen controls. One line per event: every `Resized`, `ScaleFactorChanged` and `Focused`,
//! the first touch starts and ends of the game and of the menus, and a sample of the moves. A write
//! that fails is dropped: this never stops the game.
#![cfg(target_os = "ios")]

use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};
use winit::{
    event::{Touch, TouchPhase, WindowEvent},
    window::Window,
};

/// Touch starts, ends and cancels logged per kind of screen (the game, the menus).
const MAX_EDGES: u32 = 300;
/// One move in this many is logged, up to `MAX_MOVES`.
const MOVE_EVERY: u32 = 20;
const MAX_MOVES: u32 = 150;

struct State {
    file: Option<File>,
    tried: bool,
    begun: Option<Instant>,
    /// Per kind (0 menus, 1 game): edges logged, moves seen, moves logged.
    edges: [u32; 2],
    seen: [u32; 2],
    moves: [u32; 2],
}

static STATE: Mutex<State> = Mutex::new(State {
    file: None,
    tried: false,
    begun: None,
    edges: [0; 2],
    seen: [0; 2],
    moves: [0; 2],
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn log_path() -> PathBuf {
    let documents = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Documents"));
    documents.unwrap_or_default().join("touch-debug.log")
}

/// Appends one line, stamped with the seconds since the first one. Written whole, so it survives a
/// crash right after.
pub(super) fn line(text: &str) {
    let mut state = state();
    let begun = *state.begun.get_or_insert_with(Instant::now);
    if !state.tried {
        state.tried = true;
        state.file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(log_path())
            .ok();
        if let Some(file) = &mut state.file {
            let _ = writeln!(
                file,
                "---- touch debug start (pid {}) ----",
                std::process::id()
            );
        }
    }
    if let Some(file) = &mut state.file {
        let _ = writeln!(file, "t={:.3} {text}", begun.elapsed().as_secs_f64());
    }
}

/// The window as winit reports it: both scale factors (the view's and the monitor's), the inner
/// size (the safe area on iOS unless patched) and the outer size.
fn geometry(window: Option<&Arc<Window>>) -> String {
    let Some(window) = window else {
        return "win=none".into();
    };
    let (inner, outer) = (window.inner_size(), window.outer_size());
    let monitor = window.current_monitor().map(|m| m.scale_factor());
    format!(
        "win{{scale={} monitor_scale={monitor:?} inner={}x{} outer={}x{}}}",
        window.scale_factor(),
        inner.width,
        inner.height,
        outer.width,
        outer.height,
    )
}

/// A window event worth knowing for the sizes: `tag` says which handler saw it, `config` is the
/// renderer's surface size before the event is handled.
pub(super) fn window_event(
    tag: &str,
    window: Option<&Arc<Window>>,
    config: Option<[u32; 2]>,
    event: &WindowEvent,
) {
    let what = match event {
        WindowEvent::Resized(size) => format!("Resized {}x{}", size.width, size.height),
        WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
            format!("ScaleFactorChanged {scale_factor}")
        }
        WindowEvent::Focused(focused) => format!("Focused {focused}"),
        _ => return,
    };
    let config = config.map_or_else(|| "none".to_owned(), |[w, h]| format!("{w}x{h}"));
    line(&format!(
        "{tag} {what} {} cfg_before={config}",
        geometry(window)
    ));
}

/// One touch event's line, written when dropped, so whatever the handler decides can be added on
/// the way. Inert (nothing built, nothing written) for an event past the limits.
pub(super) struct Line(Option<String>);

impl Line {
    /// `tag` is "game" or "menu"; `config` the renderer's surface size and `point` the touch as the
    /// handler normalised it; `extra` the handler's own state, built only for a logged event.
    pub(super) fn new(
        tag: &str,
        window: Option<&Arc<Window>>,
        touch: &Touch,
        config: [u32; 2],
        point: [f32; 2],
        extra: impl FnOnce() -> String,
    ) -> Self {
        let kind = usize::from(tag == "game");
        let wanted = {
            let mut state = state();
            if touch.phase == TouchPhase::Moved {
                state.seen[kind] += 1;
                let wanted = state.seen[kind] % MOVE_EVERY == 1 && state.moves[kind] < MAX_MOVES;
                state.moves[kind] += u32::from(wanted);
                wanted
            } else {
                let wanted = state.edges[kind] < MAX_EDGES;
                state.edges[kind] += u32::from(wanted);
                wanted
            }
        };
        if !wanted {
            return Self(None);
        }
        Self(Some(format!(
            "{tag} touch {:?} id={:#x} raw=({:.1},{:.1}) {} cfg={}x{} norm=({:.3},{:.3}) {}",
            touch.phase,
            touch.id,
            touch.location.x,
            touch.location.y,
            geometry(window),
            config[0],
            config[1],
            point[0],
            point[1],
            extra(),
        )))
    }

    /// Adds what the handler decided, after a " | ".
    pub(super) fn add(&mut self, text: impl FnOnce() -> String) {
        if let Some(line) = &mut self.0 {
            line.push_str(" | ");
            line.push_str(&text());
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        if let Some(text) = self.0.take() {
            line(&text);
        }
    }
}
