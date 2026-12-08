//! The iPhone's start (`docs/plans/ios-on-phone-prepare-2026-12-08.md`), as `meridian-android`'s
//! `android_main` is Android's: where the game's files are, and whether this start plays or shows
//! the launcher. iOS cannot start the app again, so the launcher ends by asking the player to
//! close it (`mobile_launcher_host`), and the next start plays.
//!
//! 1. A pending launch (the launcher's Play): the game, in that profile's folder, as Android enters it.
//! 2. Else the game's files are prepared: the game as it always was here, in Documents.
//! 3. Else the launcher, which prepares them.
use horizon_client::launcher_backend::{
    launch::{self, Launch},
    profile_dir,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs first in `entry::prepare`. Returns when the game is to start, with `command` holding its
/// arguments; the launcher never returns (it ends the process).
pub(super) fn start(command: &mut Command) -> crate::Result<()> {
    // An iOS app starts in `/`, which it cannot write; the Files app shows Documents. The launcher's
    // relative paths and the game's saves, logs and options all start there. (Java's own working
    // folder is `<root>/.local`, which horizon-prepare gives the JVM: vanilla's `logs/` land there.)
    let home = std::env::var_os("HOME").ok_or("iOS gave the app no HOME")?;
    let documents = Path::new(&home).join("Documents");
    std::fs::create_dir_all(&documents)?;
    std::env::set_current_dir(&documents)?;
    // iOS starts an app at 256 open files; a JVM over jars and the game's resources need more.
    match meridian_ios::raise_nofile() {
        Some(limit) => eprintln!("Meridian: open files allowed: {limit}"),
        None => eprintln!("Meridian: the open-file limit could not be read"),
    }
    meridian_ios::set_env("HORIZON_HOME", &documents);
    horizon_client_render::android_runtime::set_open_link(meridian_ios::open_link);
    horizon_client_render::android_runtime::set_copy_text(meridian_ios::copy_text);
    horizon_client_render::android_runtime::set_keep_awake(meridian_ios::keep_awake);
    carry_exporters(&documents);

    let resources = prepared(&documents);
    // A launch with no files to play (deleted since) shows the launcher instead.
    let launch = launch::take(&documents).filter(|_| resources.is_some());
    let Some(resources) = resources else {
        match crate::game::mobile_launcher_host::run(&documents) {
            Ok(_) => {}
            Err(error) => eprintln!("Meridian: the launcher stopped: {error}"),
        }
        // iOS never leaves the event loop; this is a launcher that failed to show.
        meridian_ios::exit_now();
    };
    command.arg("--home").arg(&documents);
    command.arg("--resources").arg(&resources);
    match launch {
        Some(launch) => enter(command, &documents, &launch)?,
        None => {
            command.arg("--game-dir").arg(&documents);
        }
    }
    Ok(())
}

/// The folder with the prepared game files: the launcher's, or the `resources` folder of a phone
/// whose files were prepared on a computer and put in Documents (what this start played before
/// there was a launcher).
fn prepared(documents: &Path) -> Option<PathBuf> {
    if launch::prepared(documents) {
        return Some(launch::resources_dir(documents));
    }
    let legacy = documents.join("resources");
    legacy.join("horizon-resources.json").is_file().then_some(legacy)
}

/// The game folder and account the launcher chose, as `--game-dir`, `--name` and `--session-file`
/// give them on a computer (`meridian-android`'s `enter`).
fn enter(command: &mut Command, documents: &Path, launch: &Launch) -> crate::Result<()> {
    let dir = profile_dir(documents, &launch.profile);
    std::fs::create_dir_all(&dir)?;
    std::env::set_current_dir(&dir)?;
    command.arg("--game-dir").arg(&dir);
    // A new profile plays the way Vanilla does (options, graphics, touch layout).
    if let Err(error) = launch::inherit_settings(documents, &dir) {
        eprintln!("Meridian: profile {} keeps the default settings: {error}", launch.profile);
    }
    launch::seed_builtin_mods(documents, &dir);
    if launch.session {
        command.arg("--session-file").arg(launch::session_file(documents));
    }
    if let Some(name) = &launch.name {
        command.arg("--name").arg(name);
        // The skin this offline name chose on the launcher's Skins page.
        if let Some((skin, slim)) = launch::offline_skin(documents, name) {
            meridian_ios::set_env("HORIZON_OFFLINE_SKIN", skin);
            meridian_ios::set_env("HORIZON_OFFLINE_SKIN_MODEL", if slim { "slim" } else { "classic" });
        }
    }
    // The game's arguments from Settings: the app starts without any.
    command.args(launch::game_args(documents));
    // (No `game_started` marker: nothing marks this game's normal end, so it would call every
    // start after a play a crash.)
    Ok(())
}

/// Copies the exporter classes shipped in the app (`<app>/exporters`) to `<root>/exporters` when
/// that folder's copy differs, as `meridian-android`'s `carry_exporters` unpacks them: the phone
/// has no javac, so horizon-prepare runs these.
fn carry_exporters(documents: &Path) {
    let Some(from) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|app| app.join("exporters")))
    else {
        return;
    };
    let Ok(manifest) = std::fs::read(from.join("manifest.json")) else {
        eprintln!("Meridian: no exporter classes in the app");
        return;
    };
    let to = documents.join("exporters");
    if std::fs::read(to.join("manifest.json")).is_ok_and(|current| current == manifest)
        && to.join("server").is_dir()
    {
        return;
    }
    // Copied beside and renamed: a start cut short never leaves half a bundle.
    let staging = documents.join("exporters.part");
    let _ = std::fs::remove_dir_all(&staging);
    let carried = copy_dir(&from, &staging).and_then(|()| {
        let _ = std::fs::remove_dir_all(&to);
        std::fs::rename(&staging, &to)
    });
    if let Err(error) = carried {
        eprintln!("Meridian: cannot carry the exporter classes: {error}");
        let _ = std::fs::remove_dir_all(&staging);
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}
