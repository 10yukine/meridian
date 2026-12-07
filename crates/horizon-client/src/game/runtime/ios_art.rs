//! Meridian iOS scratch (test5): on iOS no launcher downloads Bedrock's control artwork, so the
//! game does it once at startup, before anything reads `horizon-data.bin` (which hides files added
//! later). `controls_art::fetch` checks every file against its pinned SHA-256, downloads only what
//! is missing or wrong, and drops a data file that lacks the artwork; the game then writes a new
//! data file itself once its resources are loaded (`resource_load::write_prepared_files`).
//! `controls_art::write_prepared_cache` is not called: that writer and the game's share one
//! temporary file name in this process.
#![cfg(target_os = "ios")]

use super::touch_debug;
use horizon_client::launcher_backend::controls_art;
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

/// How long startup waits for the first download (56 files, 74 KB). Offline, the downloader would
/// retry for longer than this.
const WAIT: Duration = Duration::from_secs(8);

/// Fetches the artwork into the prepared resources folder `resources`, waiting up to [`WAIT`]. A
/// failure or a slow network is logged and the game starts without the artwork: a download that
/// is still running finishes on its own thread and the artwork shows from the next launch.
pub(super) fn fetch(resources: &Path) {
    let resources = resources.to_path_buf();
    let (sender, receiver) = mpsc::channel();
    let started = Instant::now();
    let worker = std::thread::Builder::new()
        .name("Meridian control art".into())
        .spawn(move || {
            let _ = sender.send(controls_art::fetch(&resources));
        });
    if let Err(error) = worker {
        return touch_debug::line(&format!("art: thread not started: {error}"));
    }
    let took = || started.elapsed().as_millis();
    touch_debug::line(&match receiver.recv_timeout(WAIT) {
        Ok(Ok(count)) => format!("art: {count} files fetched, checked in {} ms", took()),
        Ok(Err(error)) => format!("art: failed after {} ms: {error}", took()),
        Err(_) => format!(
            "art: still downloading after {} ms; starting without it",
            took()
        ),
    });
}
