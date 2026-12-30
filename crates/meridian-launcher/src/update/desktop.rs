use super::{CHANNEL, MAX_REPLY, Offer, WINDOWS_ZIP, version};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;
const MAX_EXTRACTED: u64 = 1024 * 1024 * 1024;
const REQUIRED: [&str; 5] = [
    "Meridian.exe",
    "horizon-wasm-std.wasm",
    "README.txt",
    "LICENSE",
    "THIRD_PARTY_NOTICES.md",
];
/// What a further version's program needs in `engines/<version>/`.
const ENGINE_REQUIRED: [&str; 3] = [
    "Meridian.exe",
    "horizon-wasm-std.wasm",
    "exporters/manifest.json",
];

struct Staged {
    dir: PathBuf,
    version: String,
    checksums_digest: String,
    handed_off: bool,
}

impl Drop for Staged {
    fn drop(&mut self) {
        // A normal quit is not consent to install. Discard this unused download only.
        if !self.handed_off {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StageState {
    #[default]
    Idle,
    Downloading,
    Ready,
    RolledBack,
    Failed(String),
}

#[derive(Clone)]
pub struct Stager(Arc<Mutex<(StageState, Option<Staged>)>>);

impl Default for Stager {
    fn default() -> Self {
        // Don't silently download the same failed release again on recovery.
        let state = if cfg!(windows)
            && std::env::var("MERIDIAN_UPDATE_ROLLED_BACK").as_deref() == Ok("1")
        {
            StageState::RolledBack
        } else {
            StageState::Idle
        };
        Self(Arc::new(Mutex::new((state, None))))
    }
}

/// Only the successfully rendered replacement may acknowledge this particular handoff.
/// Never accept a directory path from the environment.
#[cfg(windows)]
pub fn acknowledge_launch() {
    use std::os::windows::fs::MetadataExt;
    let Ok(id) = std::env::var("MERIDIAN_UPDATE_ID") else {
        return;
    };
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(install) = exe.parent() else {
        return;
    };
    let dir = install.join(format!("meridian-update-{id}"));
    const REPARSE_POINT: u32 = 0x400;
    if !fs::symlink_metadata(&dir)
        .is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE_POINT == 0)
    {
        return;
    }
    let receipt = dir.join(format!("ready-{}", std::process::id()));
    if let Ok(mut file) = fs::File::create_new(receipt) {
        let _ = file.write_all(crate::VERSION.as_bytes());
    }
}

impl Stager {
    pub fn retry(&self) {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(guard.0, StageState::Failed(_) | StageState::RolledBack) {
            *guard = (StageState::Idle, None);
        }
    }

    pub fn state(&self) -> StageState {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).0.clone()
    }

    pub fn start(&self, offer: &Offer) {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if guard.0 != StageState::Idle {
            return;
        }
        guard.0 = StageState::Downloading;
        let result = self.0.clone();
        let tag = offer.version.clone();
        if std::thread::Builder::new()
            .name("meridian-update-download".into())
            .spawn(move || {
                let next = stage(&tag);
                let mut guard = result.lock().unwrap_or_else(|e| e.into_inner());
                match next {
                    Ok(path) => {
                        guard.0 = StageState::Ready;
                        guard.1 = Some(path);
                    }
                    Err(e) => {
                        guard.0 = StageState::Failed(e);
                        guard.1 = None;
                    }
                }
            })
            .is_err()
        {
            guard.0 = StageState::Failed("Could not start the update download.".into());
        }
    }

    #[cfg(windows)]
    pub fn restart(&self) -> Result<(), String> {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if guard.0 != StageState::Ready {
            return Err("The update is not ready.".into());
        }
        let result = guard
            .1
            .as_mut()
            .ok_or_else(|| "The staged update is missing.".to_string())
            .and_then(Staged::hand_off);
        if let Err(error) = &result {
            *guard = (StageState::Failed(error.clone()), None);
        }
        result
    }
}

#[cfg(windows)]
impl Staged {
    fn hand_off(&mut self) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        let dir = &self.dir;
        if self.handed_off || !dir.join("checksums.json").is_file() {
            return Err("The update is no longer available. Download it again.".into());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if !exe
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("Meridian.exe"))
        {
            return Err("Updates require the packaged Meridian.exe.".into());
        }
        let install = exe.parent().ok_or("Cannot find the installation folder.")?;
        if !install.join("horizon-wasm-std.wasm").is_file() {
            return Err("Updates require a complete Meridian package.".into());
        }
        let script = dir.join("handoff.ps1");
        fs::File::create_new(&script)
            .and_then(|mut file| file.write_all(include_bytes!("handoff.ps1")))
            .map_err(|e| format!("Could not prepare the updater: {e}"))?;
        let powershell = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .ok_or("Windows system directory is unavailable.")?
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        std::process::Command::new(powershell)
            // PowerShell 7's own path, inherited when it started Meridian, hides Windows PowerShell's
            // modules (Get-FileHash); without one it uses its own.
            .env_remove("PSModulePath")
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(script)
            .arg(dir)
            .arg(install)
            .arg(std::process::id().to_string())
            .arg(&self.checksums_digest)
            .arg(&self.version)
            .creation_flags(0x08000000)
            .spawn()
            .map_err(|e| format!("Could not start updater: {e}"))?;
        self.handed_off = true;
        Ok(())
    }
}

fn stage(tag: &str) -> Result<Staged, String> {
    if !matches!((version(tag), version(crate::VERSION)), (Some(new), Some(old)) if new > old) {
        return Err("The release must be newer than this launcher.".into());
    }
    let agent = ureq::AgentBuilder::new()
        .https_only(true)
        .timeout_connect(Duration::from_secs(30))
        // Per read, not for the whole download: the ZIP takes as long as the line needs.
        .timeout_read(Duration::from_secs(120))
        .build();
    let response = agent
        .get(CHANNEL)
        .set("User-Agent", "Meridian-launcher")
        .set("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(120))
        .call()
        .map_err(|e| e.to_string())?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_REPLY + 1)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    if body.len() as u64 > MAX_REPLY {
        return Err("Release information is too large.".into());
    }
    let data: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let (url, size, digest) = release_asset(&data, tag)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let install = exe.parent().ok_or("Cannot find the installation folder.")?;
    if !exe
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("Meridian.exe"))
        || REQUIRED.iter().any(|name| !install.join(name).is_file())
    {
        return Err("Updates require a complete Meridian package.".into());
    }
    let response = agent
        .get(url)
        .set("User-Agent", "Meridian-launcher")
        .call()
        .map_err(|_| "Could not download the release.")?;
    stage_download(install, tag, response.into_reader(), size, digest)
}

fn stage_download(
    install: &Path,
    tag: &str,
    input: impl Read,
    size: u64,
    digest: &str,
) -> Result<Staged, String> {
    let mut staged = Staged {
        dir: tempfile_dir(install)?,
        version: tag.strip_prefix('v').unwrap_or(tag).to_owned(),
        checksums_digest: String::new(),
        handed_off: false,
    };
    let archive = staged.dir.join("release.zip");
    let mut file = fs::File::create_new(&archive).map_err(|e| e.to_string())?;
    let actual = copy_hashed(input, &mut file, size)?;
    if !actual.eq_ignore_ascii_case(digest) {
        return Err("Release digest does not match.".into());
    }
    drop(file);
    let checksums = extract(&archive, &staged.dir.join("files"))?;
    fs::remove_file(archive).map_err(|e| e.to_string())?;
    // The digest travels separately to the helper. It verifies each extracted file
    // again after the launcher exits, without hashing a large ZIP on the UI thread.
    let bytes = serde_json::to_vec(&checksums).map_err(|e| e.to_string())?;
    staged.checksums_digest = format!("{:x}", Sha256::digest(&bytes));
    fs::File::create_new(staged.dir.join("checksums.json"))
        .and_then(|mut out| out.write_all(&bytes))
        .map_err(|e| e.to_string())?;
    Ok(staged)
}

fn release_asset<'a>(
    data: &'a serde_json::Value,
    tag: &str,
) -> Result<(&'a str, u64, &'a str), String> {
    if data["tag_name"].as_str() != Some(tag)
        || data["draft"].as_bool() != Some(false)
        || data["prerelease"].as_bool() != Some(false)
    {
        return Err("The release changed. Check for updates again.".into());
    }
    let assets = data["assets"].as_array().ok_or("Missing release assets.")?;
    let asset = assets
        .iter()
        .find(|a| {
            a["name"].as_str() == Some(WINDOWS_ZIP) && a["state"].as_str() == Some("uploaded")
        })
        .ok_or("Missing Windows release.")?;
    let digest = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Missing release digest.")?;
    let url = asset["browser_download_url"]
        .as_str()
        .ok_or("Missing download URL.")?;
    let expected_url =
        format!("https://github.com/10yukine/Meridian/releases/download/{tag}/{WINDOWS_ZIP}");
    if !url.eq_ignore_ascii_case(&expected_url) {
        return Err("Unexpected release download URL.".into());
    }
    let size = asset["size"]
        .as_u64()
        .filter(|s| *s > 0 && *s <= MAX_ARCHIVE)
        .ok_or("Invalid release size.")?;
    Ok((url, size, digest))
}

fn copy_hashed(input: impl Read, out: &mut impl Write, expected: u64) -> Result<String, String> {
    let mut input = input.take(expected + 1);
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut count = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > expected {
            return Err("Release data exceeds the declared size.".into());
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    if count != expected {
        return Err("Release data is incomplete.".into());
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn tempfile_dir(base: &Path) -> Result<PathBuf, String> {
    for _ in 0..10 {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|e| e.to_string())?;
        let path = base.join(format!(
            "meridian-update-{}",
            id.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Could not create a staging directory.".into())
}

// Keep the update package within Build-Zip.ps1's shipping layout: the launcher and its
// licences, and each further Minecraft version's program in engines/<version>/. Nothing
// else belongs here. handoff.ps1 knows the same files.
fn package_path(name: &str, directory: bool) -> bool {
    if (!directory && REQUIRED.contains(&name)) || (directory && name == "engines") {
        return true;
    }
    let Some(rest) = name.strip_prefix("engines/") else {
        return program_path(name, directory);
    };
    let (version, inner) = rest.split_once('/').unwrap_or((rest, ""));
    // Digits joined by dots, not a list: a later release may bring versions unknown here.
    version
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && if inner.is_empty() {
            directory
        } else {
            program_path(inner, directory)
        }
}

/// What every program has beside it: itself, the WASM runtime, built-in mods and exporters.
fn program_path(name: &str, directory: bool) -> bool {
    if !directory && matches!(name, "Meridian.exe" | "horizon-wasm-std.wasm") {
        return true;
    }
    if directory && matches!(name, "exporters" | "builtin-mods") {
        return true;
    }
    if let Some(module) = name.strip_prefix("builtin-mods/") {
        return !directory
            && module.strip_suffix(".hmod").is_some_and(|stem| {
                !stem.is_empty()
                    && stem
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            });
    }
    let Some(rest) = name.strip_prefix("exporters/") else {
        return false;
    };
    if !directory && matches!(rest, "manifest.json" | "server.log" | "client.log") {
        return true;
    }
    for prefix in [
        "server/dev/horizonlab/parity/",
        "client/dev/horizonlab/parity/",
    ] {
        if directory && prefix.starts_with(&format!("{rest}/")) {
            return true;
        }
        if !directory
            && let Some(class) = rest
                .strip_prefix(prefix)
                .and_then(|s| s.strip_suffix(".class"))
            && !class.is_empty()
            && class
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
        {
            return true;
        }
    }
    false
}

fn extract(archive: &Path, dest: &Path) -> Result<BTreeMap<String, String>, String> {
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    if zip.len() > 10000 {
        return Err("Too many files in release.".into());
    }
    fs::create_dir(dest).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    let mut names = std::collections::HashSet::new();
    let mut engines = BTreeSet::new();
    let mut checksums = BTreeMap::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let path = entry.enclosed_name().ok_or("Invalid archive path.")?;
        let name = path
            .to_str()
            .ok_or("Invalid archive name.")?
            .replace('\\', "/");
        // As written in the archive: a backslash never matches.
        let raw = entry.name().map_err(|e| e.to_string())?.to_string();
        if raw.strip_suffix('/').unwrap_or(&raw) != name
            || entry.is_symlink()
            || !package_path(&name, entry.is_dir())
            || !names.insert(name.to_ascii_lowercase())
        {
            return Err("Unexpected or duplicate release file.".into());
        }
        if let Some(rest) = name.strip_prefix("engines/") {
            engines.insert(rest.split('/').next().unwrap_or(rest).to_owned());
        }
        if entry.is_dir() {
            continue;
        }
        let size = entry.size();
        total = total.checked_add(size).ok_or("Release too large.")?;
        if total > MAX_EXTRACTED {
            return Err("Release too large.".into());
        }
        if size == 0 && !name.ends_with(".log") {
            return Err("Empty release file.".into());
        }
        let target = dest.join(&path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create_new(target).map_err(|e| e.to_string())?;
        checksums.insert(name, copy_hashed(entry, &mut out, size)?);
    }
    if REQUIRED.iter().any(|name| !checksums.contains_key(*name))
        || !checksums.contains_key("exporters/manifest.json")
        || !checksums.contains_key("exporters/server/dev/horizonlab/parity/PrepareWorker.class")
        || !checksums.contains_key("exporters/client/dev/horizonlab/parity/PrepareWorker.class")
        || engines.iter().any(|version| {
            ENGINE_REQUIRED
                .iter()
                .any(|name| !checksums.contains_key(&format!("engines/{version}/{name}")))
        })
    {
        return Err("Release is incomplete.".into());
    }
    Ok(checksums)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn metadata_pins_release_tag_asset_size_and_digest() {
        use serde_json::json;
        let tag = "v0.1.7";
        let digest = "f".repeat(64);
        let url =
            format!("https://github.com/10yukine/meridian/releases/download/{tag}/{WINDOWS_ZIP}");
        let data = json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "assets": [{"name": WINDOWS_ZIP, "state": "uploaded", "size": 42,
                "digest": format!("sha256:{digest}"), "browser_download_url": url}]
        });
        assert_eq!(
            release_asset(&data, tag).unwrap(),
            (url.as_str(), 42, digest.as_str())
        );
        assert!(release_asset(&data, "v0.1.8").is_err());
        for (key, value) in [
            ("size", json!(0)),
            ("size", json!(MAX_ARCHIVE + 1)),
            ("state", json!("pending")),
            ("digest", json!("sha256:invalid")),
            (
                "browser_download_url",
                json!("https://example.com/meridian-windows-x64.zip"),
            ),
        ] {
            let mut invalid = data.clone();
            invalid["assets"][0][key] = value;
            assert!(release_asset(&invalid, tag).is_err());
        }
        assert!(stage(crate::VERSION).is_err());
        assert!(stage("v0.1.7-rc1").is_err());
    }

    const SAMPLE: [&str; 15] = [
        "Meridian.exe",
        "horizon-wasm-std.wasm",
        "README.txt",
        "LICENSE",
        "THIRD_PARTY_NOTICES.md",
        "builtin-mods/logical_zoom.hmod",
        "exporters/manifest.json",
        "exporters/server/dev/horizonlab/parity/PrepareWorker.class",
        "exporters/client/dev/horizonlab/parity/PrepareWorker.class",
        "exporters/client/dev/horizonlab/parity/PrepareWorker$1.class",
        "engines/26.4.1/Meridian.exe",
        "engines/26.4.1/horizon-wasm-std.wasm",
        "engines/26.4.1/builtin-mods/meridian_bedrock_hud.hmod",
        "engines/26.4.1/exporters/manifest.json",
        "engines/26.4.1/exporters/server/dev/horizonlab/parity/PrepareWorker.class",
    ];

    /// A ZIP of these entries; a name ending in `/` is a directory.
    fn package<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for name in names {
            if let Some(directory) = name.strip_suffix('/') {
                zip.add_directory(directory, options).unwrap();
            } else {
                zip.start_file(name, options).unwrap();
                zip.write_all(name.as_bytes()).unwrap();
            }
        }
        zip.finish().unwrap().into_inner()
    }

    fn accepted(zip: &[u8]) -> bool {
        let dir = tempfile_dir(&std::env::temp_dir()).unwrap();
        let path = dir.join("test.zip");
        fs::write(&path, zip).unwrap();
        let accepted = extract(&path, &dir.join("files")).is_ok();
        fs::remove_dir_all(dir).unwrap();
        accepted
    }

    #[test]
    fn complete_package_stages_with_bound_hashes_then_cleans_up_on_quit() {
        let root = tempfile_dir(&std::env::temp_dir()).unwrap();
        let zip = package(SAMPLE);
        let size = zip.len() as u64;
        let digest = format!("{:x}", Sha256::digest(&zip));
        for (bytes, hash) in [(size, "wrong"), (size - 1, &digest), (size + 1, &digest)] {
            assert!(stage_download(&root, "v0.1.7", &zip[..], bytes, hash).is_err());
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        }
        let staged = stage_download(&root, "v0.1.7", &zip[..], size, &digest).unwrap();
        assert_eq!(staged.version, "0.1.7");
        let manifest = fs::read(staged.dir.join("checksums.json")).unwrap();
        assert_eq!(
            staged.checksums_digest,
            format!("{:x}", Sha256::digest(&manifest))
        );
        let files: BTreeMap<String, String> = serde_json::from_slice(&manifest).unwrap();
        assert_eq!(files.len(), SAMPLE.len());
        for (name, hash) in files {
            let bytes = fs::read(staged.dir.join("files").join(name)).unwrap();
            assert_eq!(hash, format!("{:x}", Sha256::digest(bytes)));
        }
        assert!(!staged.dir.join("release.zip").exists());
        drop(staged);
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn failed_update_waits_for_retry_without_restarting_a_live_download() {
        let stager = Stager::default();
        for state in [StageState::Failed("test".into()), StageState::RolledBack] {
            stager.0.lock().unwrap().0 = state.clone();
            stager.start(&Offer {
                version: "invalid".into(),
                url: String::new(),
            });
            assert_eq!(stager.state(), state);
            stager.retry();
            assert_eq!(stager.state(), StageState::Idle);
        }
        stager.0.lock().unwrap().0 = StageState::Downloading;
        stager.retry();
        assert_eq!(stager.state(), StageState::Downloading);
    }

    #[test]
    fn only_bundled_exporters_and_top_level_files_are_allowed() {
        assert!(package_path("exporters/server/dev/horizonlab/parity", true));
        assert!(package_path("exporters/server.log", false));
        for path in [
            "exporters",
            "README.txt/other.txt",
            "exporters/user.dat",
            "exporters/client/dev/horizonlab/parity/sub/Other.class",
            "exporters/app.exe",
        ] {
            assert!(!package_path(path, false));
        }
    }

    #[test]
    fn every_version_has_the_same_kinds_of_files_and_no_others() {
        for (path, directory) in [
            ("builtin-mods", true),
            ("builtin-mods/logical_zoom.hmod", false),
            ("engines", true),
            ("engines/26.4.1", true),
            ("engines/27/Meridian.exe", false),
            ("engines/30.1.2.3/builtin-mods/a-b.hmod", false),
            ("engines/26.4.1/exporters/server/dev", true),
            ("engines/26.4.1/exporters/client.log", false),
        ] {
            assert!(package_path(path, directory), "{path}");
        }
        for path in [
            "builtin-mods/x.exe",
            "builtin-mods/.hmod",
            "builtin-mods/more/a.hmod",
            "engines/26.4.1",
            "engines/Meridian.exe",
            "engines/latest/Meridian.exe",
            "engines/26..4/Meridian.exe",
            "engines/.26/Meridian.exe",
            "engines/26./Meridian.exe",
            "engines//Meridian.exe",
            "engines/26.4.1/evil.dll",
            "engines/26.4.1/README.txt",
            "engines/26.4.1/engines/26.3/Meridian.exe",
        ] {
            assert!(!package_path(path, false), "{path}");
        }
    }

    #[test]
    fn whole_packages_are_accepted_or_refused() {
        assert!(accepted(&package(SAMPLE)));
        let one_version = SAMPLE
            .into_iter()
            .filter(|name| !name.starts_with("engines/"));
        assert!(accepted(&package(one_version)));
        for extra in [
            "engines/../x",
            "engines/26.4.1/../../x",
            "/engines/26.4.1/exporters/client.log",
            "C:/Meridian.exe",
            "exporters\\server.log",
            "engines/26.4.1/evil.dll",
            "builtin-mods/x.exe",
            "builtin-mods/LOGICAL_ZOOM.hmod",
            "engines/latest/Meridian.exe",
            // A version with nothing in it.
            "engines/26.5/",
        ] {
            assert!(!accepted(&package(SAMPLE.into_iter().chain([extra]))), "{extra}");
        }
        for missing in ENGINE_REQUIRED {
            let missing = format!("engines/26.4.1/{missing}");
            let rest = SAMPLE.into_iter().filter(|name| *name != missing);
            assert!(!accepted(&package(rest)), "{missing}");
        }
    }

    #[test]
    fn rejects_unexpected_release_entries() {
        let dir = tempfile_dir(&std::env::temp_dir()).unwrap();
        let path = dir.join("test.zip");
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("saves/world.dat", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"world").unwrap();
        writer.finish().unwrap();
        assert!(extract(&path, &dir.join("files")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_incomplete_archive() {
        let dir = tempfile_dir(&std::env::temp_dir()).unwrap();
        let path = dir.join("test.zip");
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("Meridian.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"program").unwrap();
        writer.finish().unwrap();
        assert!(extract(&path, &dir.join("files")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
