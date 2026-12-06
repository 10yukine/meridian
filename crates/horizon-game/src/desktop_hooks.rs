//! Meridian's launcher on Windows (R1): where it lives, and the platform parts it asks for
//! (`horizon_client_render::android_runtime`, which every platform fills in its own way).
use horizon_client_render::android_runtime as platform;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Meridian's folder, which the pickers stage their files in.
static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Runs the launcher in `%APPDATA%\Meridian` (never Horizon's own folder) and returns when its
/// window closes.
pub fn launcher() {
    let root = horizon_mod_package::selection::data_dir_with(|k| std::env::var_os(k)).join("Meridian");
    if let Err(error) = std::fs::create_dir_all(&root).and_then(|()| std::env::set_current_dir(&root)) {
        eprintln!("Meridian: cannot use {}: {error}", root.display());
        return;
    }
    horizon_client::logging::set_game_home(root.clone());
    carry_exporters(&root);
    install(&root);
    if let Err(error) = horizon_client::game::mobile_launcher_host::run(&root) {
        eprintln!("Meridian: the launcher stopped: {error}");
        // No console to read it in: keep it where the player can send it.
        let logs = root.join("logs");
        let _ = std::fs::create_dir_all(&logs);
        let _ = std::fs::write(logs.join("launcher-error.log"), format!("{error}\n"));
    }
}

fn install(root: &Path) {
    let _ = ROOT.set(root.to_owned());
    platform::set_open_link(|url| horizon_client::desktop::open_uri(url).is_ok());
    platform::set_copy_text(|text| horizon_client_input::clipboard::SystemClipboard::default().set_text(text));
    // "Share" on a PC shows the file in its folder.
    platform::set_share_file(|path| {
        Path::new(path)
            .parent()
            .is_some_and(|folder| horizon_client::desktop::open_path(folder).is_ok())
    });
    platform::set_pick_file(|| {
        ROOT.get()
            .is_some_and(|root| horizon_client::launcher_backend::desktop_picker::pick_skin(root.clone()))
    });
    platform::set_pick_import(|_mime, dest, max_bytes| {
        ROOT.get().is_some_and(|root| {
            horizon_client::launcher_backend::desktop_picker::pick_import(
                root.clone(),
                dest.to_owned(),
                max_bytes,
            )
        })
    });
    // No mod compiler: Windows has no wasm module cache to warm (horizon-mod-wasm's `module_cache`
    // keeps it off until Windows folder trust is verified), so precompiling would only delay Play.
}

/// The exporters compiled for this version (`Build-Zip.ps1` puts them in `exporters\` beside the
/// executable) go to Meridian's folder, where preparing looks: a PC then needs a Java runtime
/// but no compiler, which Mojang's runtime doesn't have.
fn carry_exporters(root: &Path) {
    let Some(from) = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("exporters")))
    else {
        return;
    };
    let manifest = |dir: &Path| std::fs::read(dir.join("manifest.json")).ok();
    let to = root.join("exporters");
    let shipped = manifest(&from);
    if shipped.is_none() || (shipped == manifest(&to) && to.join("server").is_dir()) {
        return;
    }
    let part = root.join("exporters.part");
    let _ = std::fs::remove_dir_all(&part);
    let carried = copy_dir(&from, &part)
        .and_then(|()| match std::fs::remove_dir_all(&to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        })
        .and_then(|()| std::fs::rename(&part, &to));
    if let Err(error) = carried {
        eprintln!("Meridian: exporters not carried: {error}");
        let _ = std::fs::remove_dir_all(&part);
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
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
