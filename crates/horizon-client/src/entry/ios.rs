//! The iPhone's start (`docs/plans/ios-on-phone-prepare-2026-12-08.md`), as `meridian-android`'s
//! `android_main` is Android's: where the game's files are, and whether this start plays or shows
//! the launcher. iOS cannot start the app again, so the game starts in the launcher's own process
//! (`game::ios_app`), except after a preparation (see `mobile_launcher_host`).
//!
//! 1. A pending launch (written by a launcher that prepared, whose Play asked the player to open
//!    the app again) with the files prepared: the game, in that profile's folder, as Android
//!    enters it.
//! 2. Else the launcher: every open shows it.
use horizon_client::launcher_backend::{
    launch::{self, Launch},
    profile_dir,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The app's Documents folder, where the Files app looks and the launcher and the game keep their
/// files (an iOS app starts in `/`, which it cannot write).
fn documents() -> crate::Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or("iOS gave the app no HOME")?;
    Ok(Path::new(&home).join("Documents"))
}

/// Runs first in `entry::prepare`. Returns when the game is to start, with `command` holding its
/// arguments; the launcher never returns (it ends the process).
pub(super) fn start(command: &mut Command) -> crate::Result<()> {
    // The launcher's relative paths and the game's saves, logs and options all start in
    // Documents. (Java's own working folder is `<root>/.local`, which horizon-prepare gives the
    // JVM: vanilla's `logs/` land there.)
    let documents = documents()?;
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
    horizon_client_render::android_runtime::set_audio_session(meridian_ios::activate_audio_session);
    horizon_client_render::android_runtime::set_app_active(meridian_ios::app_active);
    // The keyboard's height, for the chat to lift above it (as Android's `imeHeight` does).
    meridian_ios::observe_keyboard();
    horizon_client_render::android_runtime::set_ime_height(meridian_ios::ime_height);
    carry_exporters(&documents);
    carry_builtin_mods(&documents);

    // A launch with no files to play (deleted since) shows the launcher instead.
    let Some(launch) = launch::take(&documents).filter(|_| launch::prepared(&documents)) else {
        match crate::game::mobile_launcher_host::run(&documents) {
            Ok(_) => {}
            Err(error) => eprintln!("Meridian: the launcher stopped: {error}"),
        }
        // iOS never leaves the event loop; this is a launcher that failed to show.
        meridian_ios::exit_now();
    };
    game_command(command, &documents, &launch)
}

/// The game's arguments for `launch`.
fn game_command(command: &mut Command, documents: &Path, launch: &Launch) -> crate::Result<()> {
    command.arg("--home").arg(documents);
    command.arg("--resources").arg(launch::resources_dir(documents));
    enter(command, documents, launch)
}

/// Play in the launcher's process: the game's start for `launch`, as a start that found its
/// launch would make it (`start`).
pub(super) fn game_startup(launch: &Launch) -> crate::Result<super::Startup> {
    let documents = documents()?;
    let mut command = Command::new(std::env::current_exe()?);
    let startup = game_command(&mut command, &documents, launch)
        .and_then(|()| super::startup_from(&command));
    if startup.is_err() {
        // `enter` moved into the profile's folder; the launcher stays and works from Documents.
        let _ = std::env::set_current_dir(&documents);
    }
    startup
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

/// Copies the built-in mod packages shipped in the app (`<app>/builtin-mods`: Logical Zoom and the
/// Bedrock HUD) to `<root>/builtin-mods` when they differ, as `meridian-android`'s
/// `carry_builtin_mods` writes the ones it carries: `launch::seed_builtin_mods` gives each profile
/// its copy from there.
fn carry_builtin_mods(documents: &Path) {
    let Some(from) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|app| app.join(launch::BUILTIN_MODS_DIR)))
    else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&from) else {
        eprintln!("Meridian: no built-in mods in the app");
        return;
    };
    let to = documents.join(launch::BUILTIN_MODS_DIR);
    for path in entries.flatten().map(|entry| entry.path()) {
        let (Some(name), Some("hmod")) = (
            path.file_name(),
            path.extension().and_then(|extension| extension.to_str()),
        ) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let target = to.join(name);
        if std::fs::read(&target).is_ok_and(|current| current == bytes) {
            continue;
        }
        // Written beside and renamed: a start cut short never leaves half a package.
        let part = to.join(format!("{}.part", name.to_string_lossy()));
        let carried = std::fs::create_dir_all(&to)
            .and_then(|()| std::fs::write(&part, &bytes))
            .and_then(|()| std::fs::rename(&part, &target));
        if let Err(error) = carried {
            eprintln!("Meridian: cannot carry the built-in mod {}: {error}", target.display());
            let _ = std::fs::remove_file(&part);
        }
    }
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
