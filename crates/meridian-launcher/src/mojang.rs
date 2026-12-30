//! Adapted from launcher/src/mojang.rs for first-run resource preparation: fetches the pinned
//! version JSON, asset index, client jar, this system's libraries, and assets in parallel,
//! writing verified sounds directly into the prepared folder to avoid double-copying on flash.
//! Nothing of Mojang's is part of Horizon.
//!
//! Each file is checked against the size and SHA-1 Mojang lists, and written atomically via
//! `.part` files + rename. A stopped or cancelled run keeps finished files on disk.

use crate::downloads::{self, Artifact, Checksum, Pacer, ProgressFn};
use crate::sources::{Pins, fetch_manifest, sha1_file, write_file};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const OBJECTS: &str = "https://resources.download.minecraft.net";
const MAX_JSON_DOWNLOAD: u64 = 16 * 1024 * 1024;
const GAME_DOWNLOAD_JOBS: usize = 16;

fn is_sound(name: &str) -> bool {
    name == "minecraft/sounds.json" || name.starts_with("minecraft/sounds/")
}

pub(crate) struct GamePlan {
    pub(crate) game: Vec<Artifact>,
    pub(crate) pending_bytes: u64,
    pub(crate) assets: Assets,
}

/// Planned `now` or `later` asset downloads.
/// For first install (`resources = Some(...)`), sounds download directly into
/// `.local/horizon-client/<version>/assets/` while the ~15 placeholder-replacing assets
/// (panorama, unifont, built-in packs, `pack.mcmeta`) go into `assets/objects/` for
/// `extract_client_resources` / `sounds::copy_all`.
pub(crate) struct Assets {
    pub(crate) downloads: Vec<Artifact>,
    pub(crate) aliases: Vec<(PathBuf, PathBuf)>,
    pub(crate) direct_verified: Vec<PathBuf>,
}

/// Fetches the version JSON and asset index immediately, plans `client.jar`, allowed
/// non-desktop-native libraries, and `now` assets (`server.jar` is omitted via `server_from_client`).
pub(crate) fn plan_game(
    pins: &Pins,
    dir: &Path,
    resources: &Path,
    os: &str,
    cancel: &AtomicBool,
    log: &dyn Fn(String),
) -> Result<GamePlan, String> {
    let downloader = downloads::shared()?;
    let fetch_json = |url: &str| downloads::run(downloader.metadata(url, MAX_JSON_DOWNLOAD, cancel));
    let v = &pins.version;
    let versions = dir.join("versions").join(v);
    let manifest_path = versions.join(format!("{v}.json"));
    fetch_manifest(pins, &manifest_path, &fetch_json, log)?;
    let manifest = read_json(&manifest_path)?;
    let client = &manifest["downloads"]["client"];
    let client_sha1 = match pins.client_sha1.as_str() {
        "" => text(client, "sha1")?,
        pinned => pinned.to_string(),
    };
    let mut game = vec![Artifact {
        url: text(client, "url")?,
        checksum: Checksum::Sha1(client_sha1),
        size: client["size"].as_u64(),
        path: versions.join(format!("{v}.jar")),
        allow_redirects: true,
    }];
    let libraries = manifest["libraries"]
        .as_array()
        .ok_or("The version file has no libraries")?;
    // A phone runs no desktop native code: preparing does without it there.
    let wanted = |l: &Value| {
        !(cfg!(target_os = "android")
            && l["name"]
                .as_str()
                .is_some_and(horizon_prepare::artifacts::desktop_native))
    };
    for library in libraries.iter().filter(|l| allowed(l, os) && wanted(l)) {
        // Before 1.19 a library's natives for this system are a classifier of its own.
        let native = native_classifier(library, os)
            .map(|key| &library["downloads"]["classifiers"][key.as_str()]);
        for artifact in [Some(&library["downloads"]["artifact"]), native]
            .into_iter()
            .flatten()
            .filter(|a| !a.is_null())
        {
            game.push(Artifact {
                url: text(artifact, "url")?,
                checksum: Checksum::Sha1(text(artifact, "sha1")?),
                size: artifact["size"].as_u64(),
                path: dir
                    .join("libraries")
                    .join(relative(&text(artifact, "path")?)?),
                allow_redirects: true,
            });
        }
    }
    let libraries = game.len() - 1;
    // The logging setup the game is started with (`logging.client.argument`): for 1.7 to 1.18,
    // Mojang's fixed one is what keeps Log4Shell out.
    let logging = &manifest["logging"]["client"]["file"];
    if !logging.is_null() {
        game.push(Artifact {
            url: text(logging, "url")?,
            checksum: Checksum::Sha1(text(logging, "sha1")?),
            size: logging["size"].as_u64(),
            path: dir
                .join("assets/log_configs")
                .join(relative(&text(logging, "id")?)?),
            allow_redirects: true,
        });
    }
    let index = &manifest["assetIndex"];
    let index_artifact = Artifact {
        url: text(index, "url")?,
        checksum: Checksum::Sha1(text(index, "sha1")?),
        size: index["size"].as_u64(),
        path: dir
            .join("assets/indexes")
            .join(relative(&format!("{}.json", text(index, "id")?))?),
        allow_redirects: true,
    };
    downloads::run(downloader.download_one(&index_artifact, cancel, None))?;
    let assets = build_assets(&read_json(&index_artifact.path)?, dir, Some(resources), false)?;
    log(format!(
        "Downloading Minecraft {v} from Mojang: the game and {libraries} libraries"
    ));
    // The asset index is fetched above without a progress callback, so it is not counted here.
    let pending_bytes = pending(&mut game);
    Ok(GamePlan {
        game,
        pending_bytes,
        assets,
    })
}

pub(crate) fn download_game_files(
    plan: &GamePlan,
    cancel: &AtomicBool,
    on_bytes: ProgressFn,
    log: &dyn Fn(String),
    gate: Option<Arc<crate::download_gate::DownloadGate>>,
) -> Result<(), String> {
    if plan.game.is_empty() {
        return Ok(());
    }
    let downloader = downloads::shared()?;
    downloads::run(downloads::gated_setup(gate, downloader.batch(
        &plan.game,
        GAME_DOWNLOAD_JOBS,
        cancel,
        true,
        Some(on_bytes),
        None,
    )))?;
    log(format!(
        "Downloaded {} of {} Minecraft files",
        plan.game.len(),
        plan.game.len()
    ));
    Ok(())
}

/// The assets the game starts without ([`horizon_prepare::later_asset`]) still to download, from
/// the version file and asset index [`plan_game`] kept.
pub(crate) fn later_assets(version: &str, dir: &Path) -> Result<Assets, String> {
    let manifest = read_json(
        &dir.join("versions")
            .join(version)
            .join(format!("{version}.json")),
    )?;
    let id = text(&manifest["assetIndex"], "id")?;
    let index = dir
        .join("assets/indexes")
        .join(relative(&format!("{id}.json"))?);
    let mut assets = build_assets(&read_json(&index)?, dir, None, true)?;
    pending(&mut assets.downloads);
    Ok(assets)
}

impl Assets {
    pub(crate) fn download_paced(
        &self,
        pacer: Arc<Pacer>,
        cancel: &AtomicBool,
        abort: &AtomicBool,
        gate: Option<Arc<crate::download_gate::DownloadGate>>,
        on_bytes: Option<ProgressFn>,
    ) -> Result<HashSet<PathBuf>, String> {
        let downloader = downloads::shared()?;
        downloads::run(downloads::gated_setup(gate, downloader.batch_paced(&self.downloads, pacer, cancel, abort, on_bytes)))?;
        for (src, dst) in &self.aliases {
            if src == dst {
                continue;
            }
            let bytes = fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
            if !fs::read(dst).is_ok_and(|existing| existing == bytes) {
                write_file(dst, &bytes)?;
            }
        }
        Ok(self.direct_verified.iter().cloned().collect())
    }

    pub(crate) fn download_later(&self, jobs: usize, cancel: &AtomicBool) -> Result<(), String> {
        let downloader = downloads::shared()?;
        downloads::run(downloader.batch(&self.downloads, jobs, cancel, false, None, None))
            .map(|_| ())
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn text(v: &Value, key: &str) -> Result<String, String> {
    v[key]
        .as_str()
        .map(String::from)
        .ok_or_else(|| format!("The version file has no {key} in {v}"))
}

/// A path from the version file, refused if it could leave the folder.
pub(crate) fn relative(path: &str) -> Result<PathBuf, String> {
    let safe = !path.contains('\\')
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    safe.then(|| PathBuf::from(path))
        .ok_or_else(|| format!("Unsafe path {path:?} in the version file"))
}

/// Whether a library's rules let this system (`osx`, `windows`, `linux`) use it: the last
/// rule that matches decides.
fn allowed(library: &Value, os: &str) -> bool {
    let Some(rules) = library["rules"].as_array() else {
        return true;
    };
    rules
        .iter()
        .rfind(|rule| rule["os"]["name"].as_str().is_none_or(|name| name == os))
        .is_some_and(|rule| rule["action"] == "allow")
}

/// The classifier holding a library's natives for `os` (`natives-osx`), from its `natives` map;
/// `${arch}` is this system's word size, as old versions name Windows' natives.
pub(crate) fn native_classifier(library: &Value, os: &str) -> Option<String> {
    let arch = if cfg!(target_pointer_width = "64") {
        "64"
    } else {
        "32"
    };
    library["natives"][os]
        .as_str()
        .map(|key| key.replace("${arch}", arch))
}

/// Builds the `now` (`later == false`) or `later` (`later == true`) asset transfer plan.
/// When `resources` is provided (`later == false`), sounds are written directly into
/// `<resources>/assets/<name>` to eliminate writing and deleting 4,870 duplicate object files.
fn build_assets(
    index: &Value,
    dir: &Path,
    resources: Option<&Path>,
    later: bool,
) -> Result<Assets, String> {
    let objects = index["objects"]
        .as_object()
        .ok_or("The asset index has no objects")?;
    let mut object_store: BTreeMap<String, Option<u64>> = BTreeMap::new();
    let mut sound_primary: HashMap<String, PathBuf> = HashMap::new();
    let mut downloads = Vec::new();
    let mut aliases = Vec::new();
    let mut direct_verified = Vec::new();
    for (name, object) in objects {
        if !horizon_prepare::includes_index_asset(name)
            || horizon_prepare::later_asset(name) != later
        {
            continue;
        }
        let hash = text(object, "hash")?;
        if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("Bad asset hash {hash:?} in the asset index"));
        }
        let size = object["size"].as_u64();
        if let Some(resources_dir) = resources.filter(|_| !later && is_sound(name)) {
            let rel = relative(name)?;
            let dest = resources_dir.join("assets").join(rel);
            direct_verified.push(dest.clone());
            if let Some(primary) = sound_primary.get(&hash) {
                aliases.push((primary.clone(), dest));
            } else {
                sound_primary.insert(hash.clone(), dest.clone());
                let object_rel = format!("{}/{hash}", &hash[..2]);
                downloads.push(Artifact {
                    url: format!("{OBJECTS}/{object_rel}"),
                    checksum: Checksum::Sha1(hash),
                    size,
                    path: dest,
                    allow_redirects: true,
                });
            }
        } else {
            object_store.entry(hash).or_insert(size);
        }
    }
    for (hash, size) in object_store {
        let path = format!("{}/{hash}", &hash[..2]);
        downloads.push(Artifact {
            url: format!("{OBJECTS}/{path}"),
            checksum: Checksum::Sha1(hash),
            size,
            path: dir.join("assets/objects").join(path),
            allow_redirects: true,
        });
    }
    Ok(Assets {
        downloads,
        aliases,
        direct_verified,
    })
}

fn is_pending(artifact: &Artifact) -> bool {
    match &artifact.checksum {
        Checksum::Sha1(expected) => sha1_file(&artifact.path).as_ref() != Some(expected),
        Checksum::Sha256(_) => true,
    }
}

/// Keeps the files still to fetch (missing or not the listed sha1) and returns their size: the
/// download's total, so its progress is right on a first run and on a resumed one alike.
pub(crate) fn pending(files: &mut Vec<Artifact>) -> u64 {
    files.retain(is_pending);
    files.iter().filter_map(|f| f.size).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::sha1_hex;

    #[test]
    fn sound_alias_repairs_equal_length_corruption() {
        let dir = std::env::temp_dir().join(format!("meridian-alias-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("source.ogg");
        let dst = dir.join("alias.ogg");
        fs::write(&src, b"good").unwrap();
        fs::write(&dst, b"evil").unwrap();
        let assets = Assets {
            downloads: Vec::new(),
            aliases: vec![(src, dst.clone())],
            direct_verified: vec![dst.clone()],
        };
        let cancel = AtomicBool::new(false);
        let verified = assets.download_paced(Arc::new(Pacer::new(1, 1)), &cancel, &cancel, None, None).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"good");
        assert!(verified.contains(&dst));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_download_total_counts_only_what_is_still_missing() {
        let dir = std::env::temp_dir().join(format!("meridian-pending-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, body: &[u8], size| Artifact {
            url: String::new(),
            checksum: Checksum::Sha1(sha1_hex(body)),
            size: Some(size),
            path: dir.join(name),
            allow_redirects: false,
        };
        fs::write(dir.join("kept.jar"), b"intact").unwrap();
        fs::write(dir.join("broken.jar"), b"half").unwrap();
        let mut files = vec![
            file("kept.jar", b"intact", 6),
            file("broken.jar", b"the whole file", 14),
            file("missing.jar", b"never fetched", 13),
        ];
        assert_eq!(pending(&mut files), 27);
        let left: Vec<_> = files.iter().map(|f| f.path.file_name().unwrap()).collect();
        assert_eq!(left, ["broken.jar", "missing.jar"]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn asset_downloads_match_preparation_and_deduplicate_hashes() {
        let sound = "a".repeat(40);
        let extra = "b".repeat(40);
        let font = "c".repeat(40);
        let music = "d".repeat(40);
        let index = serde_json::json!({
            "objects": {
                "minecraft/sounds/example.ogg": {"hash": sound, "size": 11},
                "minecraft/sounds/shared.ogg": {"hash": sound, "size": 11},
                "minecraft/font/unifont.zip": {"hash": font, "size": 12},
                "realms/sounds/unread.ogg": {"hash": extra, "size": 13},
                "minecraft/sounds/music/game/calm1.ogg": {"hash": music, "size": 14}
            }
        });
        let direct = build_assets(&index, Path::new("cache"), Some(Path::new("res")), false).unwrap();
        assert_eq!(direct.downloads.len(), 2);
        assert_eq!(direct.aliases.len(), 1);
        assert_eq!(direct.direct_verified.len(), 2);
        assert_eq!(
            direct.downloads[0].path,
            Path::new("res/assets/minecraft/sounds/example.ogg")
        );
        assert_eq!(
            direct.downloads[1].path,
            PathBuf::from("cache/assets/objects").join(&font[..2]).join(&font)
        );
        // Music waits for after the first start.
        let later = build_assets(&index, Path::new("cache"), None, true).unwrap();
        assert_eq!(later.downloads.len(), 1);
        assert_eq!(later.downloads[0].checksum, Checksum::Sha1(music));
    }
}
