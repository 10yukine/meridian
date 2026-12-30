//! The files each version brings along, written into its folder. Android has their bytes in its
//! library (`meridian-android`), a PC has them as files beside the program.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Writes `bytes` to `path` when the file there differs, and returns the path; none without
/// bytes or when it can't be written.
pub fn file(path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    if bytes.is_empty() {
        return None;
    }
    if fs::read(path).is_ok_and(|current| current == bytes) {
        return Some(path.to_path_buf());
    }
    if let Some(parent) = path.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        eprintln!("Meridian: cannot create {}: {error}", parent.display());
        return None;
    }
    let part = path.with_file_name(format!(
        "{}.part",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    match fs::write(&part, bytes).and_then(|()| fs::rename(&part, path)) {
        Ok(()) => Some(path.to_path_buf()),
        Err(error) => {
            eprintln!("Meridian: cannot write {}: {error}", path.display());
            None
        }
    }
}

/// Puts an exporter set into `<home>/exporters` when the one there has another `manifest.json` or
/// no `server` folder: `fill` writes it into a folder beside it, which then replaces it whole.
pub fn exporters(home: &Path, manifest: &[u8], fill: impl FnOnce(&Path) -> Result<(), String>) {
    let dest = home.join("exporters");
    if fs::read(dest.join("manifest.json")).is_ok_and(|current| current == manifest)
        && dest.join("server").is_dir()
    {
        return;
    }
    let staging = home.join("exporters.part");
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    if let Err(error) = fill(&staging) {
        eprintln!("Meridian: {error}");
        let _ = fs::remove_dir_all(&staging);
        return;
    }
    if dest.exists()
        && let Err(error) = fs::remove_dir_all(&dest)
    {
        eprintln!("Meridian: cannot replace old {}: {error}", dest.display());
        let _ = fs::remove_dir_all(&staging);
        return;
    }
    if let Err(error) = fs::rename(&staging, &dest) {
        eprintln!("Meridian: cannot publish {}: {error}", dest.display());
        let _ = fs::remove_dir_all(&staging);
    }
}

/// A PC's side: the built-in mods and exporters beside the program, in `from`, go to `home`.
/// The exporters spare preparing a compiler, which Mojang's Java runtime doesn't have.
#[cfg(not(target_os = "android"))]
pub fn beside_program(from: &Path, home: &Path) {
    for name in crate::launch::SHIPPED_MODS {
        let path = Path::new(crate::launch::BUILTIN_MODS_DIR).join(name);
        if let Ok(bytes) = fs::read(from.join(&path)) {
            file(&home.join(&path), &bytes);
        }
    }
    let shipped = from.join("exporters");
    if let Ok(manifest) = fs::read(shipped.join("manifest.json")) {
        exporters(home, &manifest, |to| {
            copy_dir(&shipped, to).map_err(|error| format!("exporters not carried: {error}"))
        });
    }
}

#[cfg(not(target_os = "android"))]
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_programs_files_reach_its_folder_and_a_failed_copy_keeps_the_old_ones() {
        let temp = crate::launch::NamedVanillaTestRoot::new();
        let (from, home) = (temp.path().join("program"), temp.path().join("home"));
        let put = |path: &str, text: &str| {
            fs::create_dir_all(from.join(path).parent().unwrap()).unwrap();
            fs::write(from.join(path), text).unwrap();
        };
        put("builtin-mods/logical_zoom.hmod", "zoom");
        put("builtin-mods/other.hmod", "not ours");
        put("exporters/manifest.json", "one");
        put("exporters/server/A.class", "a");
        beside_program(&from, &home);
        let read = |path: &str| fs::read_to_string(home.join(path)).unwrap();
        assert_eq!(read("builtin-mods/logical_zoom.hmod"), "zoom");
        assert!(!home.join("builtin-mods/other.hmod").exists());
        assert_eq!(read("exporters/server/A.class"), "a");

        put("builtin-mods/logical_zoom.hmod", "newer zoom");
        put("exporters/manifest.json", "two");
        put("exporters/server/A.class", "b");
        beside_program(&from, &home);
        assert_eq!(read("builtin-mods/logical_zoom.hmod"), "newer zoom");
        assert_eq!(read("exporters/server/A.class"), "b");

        exporters(&home, b"three", |to| {
            fs::create_dir_all(to).unwrap();
            Err("no space".into())
        });
        assert_eq!(read("exporters/manifest.json"), "two");
        assert!(!home.join("exporters.part").exists());
    }
}
