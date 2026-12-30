// Copyright (c) 2026 Ludovic Marie and the Horizon contributors.
// SPDX-License-Identifier: MIT
//! The touch controls' Bedrock artwork (MCPE look), downloaded from Mojang's own `bedrock-samples`
//! at a pinned revision and checked file by file: never shipped in the APK or the repository.
//! The files land in the prepared resources' `textures/gui/bedrock`, where the game's atlas finds
//! them (`gui/bedrock/...` sprites); without them the controls keep Meridian's own look. Adapted
//! from Starling's `crates/horizon-client/src/android_control_assets.rs` and its
//! `packaging/android/bedrock-controls.json` at 5432370d5736.
use crate::downloads::{self, Artifact, Checksum};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Component, Path},
    sync::{Mutex, atomic::AtomicBool},
};

const MANIFEST: &str = include_str!("../assets/bedrock-controls.json");
static CACHE_WRITE: Mutex<()> = Mutex::new(());
/// Larger than any control texture: a file claiming more is not one of them.
const MAX_FILE: u64 = 1 << 20;

#[derive(serde::Deserialize)]
struct Manifest {
    revision: String,
    files: Vec<Entry>,
}

#[derive(serde::Deserialize)]
struct Entry {
    path: String,
    #[serde(default)]
    source: Option<String>,
    sha256: String,
    size: u64,
}

/// Where the artwork goes in the prepared resources folder `resources`.
fn folder(resources: &Path) -> std::path::PathBuf {
    resources.join("assets/minecraft/textures/gui/bedrock")
}

/// Downloads what is missing or doesn't check out in parallel; the number of files fetched.
pub fn fetch(resources: &Path) -> Result<usize, String> {
    fetch_with(resources, |artifacts| {
        let downloader = downloads::shared()?;
        let cancel = AtomicBool::new(false);
        downloads::run(downloader.batch(artifacts, 16, &cancel, true, None, None))
    })
}

fn fetch_with(
    resources: &Path,
    download: impl FnOnce(&[Artifact]) -> Result<usize, String>,
) -> Result<usize, String> {
    let manifest = manifest()?;
    let target = folder(resources);
    let mut artifacts = Vec::new();
    for entry in &manifest.files {
        if verified(&target, entry) {
            continue;
        }
        let source = if entry.path == "LICENSE.md" {
            "LICENSE.md".to_owned()
        } else {
            format!(
                "resource_pack/textures/{}",
                entry.source.as_deref().ok_or("A control texture has no source.")?
            )
        };
        let url = format!(
            "https://raw.githubusercontent.com/Mojang/bedrock-samples/{}/{source}",
            manifest.revision
        );
        artifacts.push(Artifact {
            url,
            path: target.join(&entry.path),
            checksum: Checksum::Sha256(entry.sha256.clone()),
            size: Some(entry.size),
            allow_redirects: false,
        });
    }
    let outcome = if artifacts.is_empty() {
        Ok(0)
    } else {
        download(&artifacts)
    };
    // Offline with nothing new: the data file, slow to write again, is still as good as it was.
    if outcome.is_err()
        && manifest.files.iter().filter(|entry| !verified(&target, entry)).count() == artifacts.len()
    {
        return outcome;
    }
    // A failed batch may have replaced some files before it stopped, so the data file is stale then too.
    let dropped =
        drop_stale_data_file(resources, &manifest, outcome.as_ref().copied().unwrap_or(1));
    let fetched = outcome?;
    dropped.map_err(|e| e.to_string())?;
    Ok(fetched)
}

/// Writes the prepared data file after the caller finishes checking the artwork.
/// Call on a background thread. Returns false when a usable file is already on disk.
pub fn write_prepared_cache(resources: &Path) -> io::Result<bool> {
    use horizon_core::prepared_files;
    let _guard = CACHE_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    // The launcher atlas may still hold an open copy even after fetch unlinks a stale cache.
    if resources.join(prepared_files::FILE_NAME).is_file()
        && prepared_files::open(resources).is_some()
    {
        return Ok(false);
    }
    prepared_files::write_with_readers(resources, 4)?;
    Ok(true)
}

pub(crate) fn rebuild_prepared_cache(resources: &Path) -> io::Result<()> {
    use horizon_core::prepared_files;
    let _guard = CACHE_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(error) = prepared_files::write_with_readers(resources, 4) {
        eprintln!("Meridian: music and languages: cache rebuild failed: {error}");
        match fs::remove_file(resources.join(prepared_files::FILE_NAME)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// The game reads `assets` from the prepared folder's `horizon-data.bin` when it has one, and
/// that holds only what was there when the game wrote it: a file added since reads as missing.
/// Remove it when it lacks this artwork (or holds older bytes), so the writer includes it.
fn drop_stale_data_file(resources: &Path, manifest: &Manifest, fetched: usize) -> io::Result<()> {
    use horizon_core::prepared_files;
    let _guard = CACHE_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(held) = prepared_files::files_under(&folder(resources)) else {
        return Ok(());
    };
    if fetched == 0 && manifest.files.iter().all(|e| held.contains(&e.path)) {
        return Ok(());
    }
    match fs::remove_file(resources.join(prepared_files::FILE_NAME)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The pinned list, with every path a plain relative one and every size in bounds.
fn manifest() -> Result<Manifest, String> {
    let manifest: Manifest = serde_json::from_str(MANIFEST).map_err(|e| e.to_string())?;
    let hex = |s: &str| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex(&manifest.revision)
        || manifest.files.iter().any(|e| {
            e.size > MAX_FILE
                || e.path.is_empty()
                || !Path::new(&e.path)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)))
                // The license comes from the repository's root (`fetch`); the textures from
                // their own folder, by a plain name.
                || (e.path != "LICENSE.md" && e.source.as_deref().is_none_or(|s| s.contains("..")))
        })
    {
        return Err("The control texture list is invalid.".into());
    }
    Ok(manifest)
}

fn verified(target: &Path, entry: &Entry) -> bool {
    fs::read(target.join(&entry.path)).is_ok_and(|bytes| checks_out(entry, &bytes))
}

fn checks_out(entry: &Entry, bytes: &[u8]) -> bool {
    bytes.len() as u64 == entry.size && format!("{:x}", Sha256::digest(bytes)) == entry.sha256
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pinned_list_is_valid_and_names_the_controls_drawn() {
        let manifest = manifest().unwrap();
        assert_eq!(manifest.revision, "46ba6ea985fb5a92d79a9419198f10dda14c199d");
        for name in [
            "controls/up.png",
            "controls/jump.png",
            "ui/attack_pressed.png",
            "ui/interact.png",
            "ui/joystick_frame.png",
            "ui/joystick_knob.png",
            "ui/pick_block.png",
            "ui/pick_block_pressed.png",
            "LICENSE.md",
        ] {
            assert!(manifest.files.iter().any(|e| e.path == name), "{name}");
        }
        // A file that doesn't check out is fetched again, never kept.
        let entry = &manifest.files[0];
        assert!(!checks_out(entry, b"not a texture"));
    }

    #[test]
    fn cache_writer_replaces_an_unlinked_cache_with_the_new_art() {
        use horizon_core::prepared_files;
        let root = prepared(&[]);
        assert!(!write_prepared_cache(&root).unwrap());
        fs::remove_file(root.join(prepared_files::FILE_NAME)).unwrap();
        let art = folder(&root).join("ui/jump.png");
        fs::create_dir_all(art.parent().unwrap()).unwrap();
        fs::write(&art, b"new art").unwrap();
        assert!(write_prepared_cache(&root).unwrap());
        // Open under an alias so the launcher process's previously cached handle is not reused.
        let reopened = prepared_files::open(&root.join("assets/..")).unwrap();
        assert_eq!(
            reopened
                .read("assets/minecraft/textures/gui/bedrock/ui/jump.png")
                .unwrap()
                .unwrap(),
            b"new art"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concurrent_cache_rebuild_and_write_leave_a_valid_cache() {
        let root = prepared(&[]);
        std::thread::scope(|scope| {
            let rebuild = scope.spawn(|| rebuild_prepared_cache(&root));
            let write = scope.spawn(|| write_prepared_cache(&root));
            rebuild.join().unwrap().unwrap();
            write.join().unwrap().unwrap();
        });
        assert!(horizon_core::prepared_files::open(&root.join("assets/..")).is_some());
        fs::remove_dir_all(root).unwrap();
    }

    /// A prepared root with `horizon-data.bin` written over `art` (paths in the artwork folder).
    fn prepared(art: &[&str]) -> std::path::PathBuf {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!("meridian-art-{:016x}", u64::from_ne_bytes(nonce)));
        fs::create_dir_all(root.join("assets/minecraft/textures/gui")).unwrap();
        fs::write(root.join("horizon-resources.json"), "{}").unwrap();
        fs::write(root.join("assets/minecraft/textures/gui/icons.png"), "x").unwrap();
        for name in art {
            let file = folder(&root).join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "x").unwrap();
        }
        horizon_core::prepared_files::write(&root).unwrap();
        root
    }

    #[test]
    fn a_download_that_brings_nothing_keeps_the_data_file() {
        let root = prepared(&["ui/jump.png"]);
        let offline = fetch_with(&root, |_| Err("offline".into()));
        assert_eq!(offline, Err("offline".into()));
        assert!(root.join(horizon_core::prepared_files::FILE_NAME).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_data_file_without_the_artwork_is_dropped_and_one_with_it_kept() {
        let manifest = manifest().unwrap();
        let data = horizon_core::prepared_files::FILE_NAME;
        // Written before the download: the game would never see the artwork.
        let before = prepared(&[]);
        drop_stale_data_file(&before, &manifest, 0).unwrap();
        assert!(!before.join(data).exists());
        // Written with it: kept, unless this download just replaced some of it.
        let names: Vec<&str> = manifest.files.iter().map(|e| e.path.as_str()).collect();
        let after = prepared(&names);
        drop_stale_data_file(&after, &manifest, 0).unwrap();
        assert!(after.join(data).exists());
        drop_stale_data_file(&after, &manifest, 1).unwrap();
        assert!(!after.join(data).exists());
        let _ = fs::remove_dir_all(before);
        let _ = fs::remove_dir_all(after);
    }
}
