//! Launcher-side management of `.mnbundle` native-mod bundles and LAN/local build servers.

use crate::files::MAX_UNPACKED_BYTES;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
};
use zip::ZipArchive;

/// Maximum `.mnbundle` archive size accepted by the launcher (512 MiB).
const MAX_BUNDLE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_METADATA_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BUNDLE_ENTRIES: usize = 100_000;

fn default_mod_kind() -> String {
    "native".to_owned()
}

fn default_entry_type() -> String {
    "full_library".to_owned()
}

/// Summary of one mod compiled into a `.mnbundle`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeModEntry {
    pub id: String,
    pub version: String,
    pub side: String,
    #[serde(default = "default_mod_kind")]
    pub kind: String,
}

/// Metadata recorded in `manifest.json` (or `build.json`) inside a `.mnbundle`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeBuildRecord {
    #[serde(alias = "schema")]
    pub format_version: u32,
    #[serde(default)]
    pub target: String,
    pub abi: String,
    #[serde(default, alias = "apk_version")]
    pub meridian_version: String,
    #[serde(default, alias = "meridian_commit")]
    pub horizon_rev: String,
    #[serde(default)]
    pub mods: Vec<NativeModEntry>,
    #[serde(alias = "sha256")]
    pub library_sha256: String,
    #[serde(default = "default_entry_type")]
    pub entry_type: String,
}

/// Active native build state under `<app_root>/native/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeModStatus {
    pub active_key: Option<String>,
    pub record: Option<NativeBuildRecord>,
    pub notice: Option<String>,
}

/// Response returned by `GET /v1/health` on `tools/meridian_native_build.py serve`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildServerHealth {
    pub status: String,
    #[serde(default)]
    pub meridian_commit: String,
    #[serde(default)]
    pub abi: String,
    #[serde(default)]
    pub busy: bool,
}

/// Response returned by `GET /v1/job/<id>` on `tools/meridian_native_build.py serve`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildJobStatus {
    pub state: String,
    #[serde(default)]
    pub error: Option<String>,
}

/// Validates and normalizes a LAN or local build server URL (`http://` or `https://`).
pub fn validate_build_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Build server URL cannot be empty.".into());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Build server URL must not contain spaces or control characters.".into());
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "Build server URL must start with http:// or https://.".to_owned())?;
    let host_port = rest.split('/').next().unwrap_or_default();
    if rest.contains('?') || rest.contains('#') || rest.contains('@') {
        return Err(
            "Build server URL must contain only scheme, host, and optional port/path.".into(),
        );
    }
    let host = if let Some(after_bracket) = host_port.strip_prefix('[') {
        let Some((v6, rem)) = after_bracket.split_once(']') else {
            return Err("Invalid IPv6 host in build server URL.".into());
        };
        if v6.is_empty() {
            return Err("Build server URL host cannot be empty.".into());
        }
        if let Some(port_part) = rem.strip_prefix(':') {
            parse_port(port_part)?;
        } else if !rem.is_empty() {
            return Err("Invalid port in build server URL.".into());
        }
        v6
    } else if let Some((h, port_part)) = host_port.rsplit_once(':') {
        parse_port(port_part)?;
        h
    } else {
        host_port
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
    {
        return Err("Invalid host in build server URL.".into());
    }
    Ok(trimmed.trim_end_matches('/').to_owned())
}

fn parse_port(port: &str) -> Result<u16, String> {
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid port in build server URL: {port}"));
    }
    let value: u16 = port
        .parse()
        .map_err(|_| format!("Port out of range in build server URL: {port}"))?;
    if value == 0 {
        return Err("Port 0 is not valid in build server URL.".into());
    }
    Ok(value)
}

fn valid_sha256_hex(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

fn validate_bundle_entry_path(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() || raw.contains('\\') || raw.starts_with('/') || raw.contains(':') {
        return Err(format!("Unsafe path in native bundle: {raw}"));
    }
    let mut parts = Vec::new();
    for comp in Path::new(raw).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| format!("Invalid UTF-8 path in native bundle: {raw}"))?;
                parts.push(s.to_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Unsafe path in native bundle: {raw}"));
            }
        }
    }
    Ok(parts)
}

fn valid_single_filename(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn valid_key(key: &str) -> bool {
    valid_single_filename(key)
}

fn read_bounded_entry(
    archive: &mut ZipArchive<BufReader<File>>,
    name: &str,
    limit: u64,
) -> Result<Option<Vec<u8>>, String> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(format!("Could not read {name} from bundle: {e}")),
    };
    if entry.is_dir() {
        return Err(format!("{name} in bundle is a directory, expected file."));
    }
    if entry.size() > limit {
        return Err(format!("{name} exceeds size limit in bundle."));
    }
    let mut bytes = Vec::new();
    (&mut entry)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read {name} from bundle: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{name} exceeds size limit in bundle."));
    }
    Ok(Some(bytes))
}

fn extract_and_verify_sha256(
    archive: &mut ZipArchive<BufReader<File>>,
    entry_name: &str,
    dest_path: &Path,
    expected_sha256: &str,
    limit: u64,
) -> Result<(), String> {
    let mut entry = archive
        .by_name(entry_name)
        .map_err(|e| format!("Native bundle missing {entry_name}: {e}"))?;
    if entry.is_dir() {
        return Err(format!("{entry_name} in bundle is a directory."));
    }
    let mut out = File::create(dest_path)
        .map_err(|e| format!("Could not write {}: {e}", dest_path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = entry
            .read(&mut buf)
            .map_err(|e| format!("Could not read {entry_name}: {e}"))?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .ok_or_else(|| format!("{entry_name} exceeds size limit."))?;
        if total > limit {
            return Err(format!("{entry_name} exceeds unpacked bundle size limit."));
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("Could not write {}: {e}", dest_path.display()))?;
    }
    out.flush()
        .map_err(|e| format!("Could not flush {}: {e}", dest_path.display()))?;
    let actual = format!("{:x}", hasher.finalize());
    if actual != expected_sha256 {
        return Err(format!(
            "SHA-256 mismatch for {entry_name}: expected {expected_sha256}, got {actual}."
        ));
    }
    Ok(())
}

fn write_atomic_file(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let part = dest.with_file_name(format!(
        ".{}.part",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    let write_res = (|| -> io::Result<()> {
        let mut f = File::create(&part)?;
        f.write_all(bytes)?;
        f.flush()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&part);
        return Err(format!("{}: {e}", dest.display()));
    }
    fs::rename(&part, dest).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{}: {e}", dest.display())
    })
}

fn unique_staging_dir(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|e| format!("Could not create staging name: {e}"))?;
    let dir = parent.join(format!("{prefix}-{:016x}", u64::from_ne_bytes(nonce)));
    fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Deletes `.staging-*` directories an interrupted import left behind.
fn remove_stale_staging(native_root: &Path) {
    let Ok(entries) = fs::read_dir(native_root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(".staging-") {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// True when `installed` holds the same verified files as the freshly checked `staging`:
/// its library still hashes to `library_sha256` and every small file matches byte for byte.
fn same_install(
    staging: &Path,
    installed: &Path,
    library_sha256: &str,
    record: &NativeBuildRecord,
) -> bool {
    let Ok(mut lib) = File::open(installed.join("libmeridian.so")) else {
        return false;
    };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        match lib.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    if format!("{:x}", hasher.finalize()) != library_sha256 {
        return false;
    }
    let mut small: Vec<String> = ["manifest.json", "profile", "for", "apk"]
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    small.extend(
        record
            .mods
            .iter()
            .map(|item| format!("mods/{}.hmod", item.id)),
    );
    small.iter().all(
        |name| match (fs::read(staging.join(name)), fs::read(installed.join(name))) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        },
    )
}

fn profile_id(app_root: &Path, profile_home: &Path) -> Result<String, String> {
    let root = fs::canonicalize(app_root).map_err(|e| format!("Invalid app root: {e}"))?;
    let home = fs::canonicalize(profile_home).map_err(|e| format!("Invalid profile home: {e}"))?;
    if home == root {
        return Ok("vanilla".into());
    }
    let profiles = root.join("profiles");
    let relative = home
        .strip_prefix(&profiles)
        .map_err(|_| "Profile is outside app profiles.".to_owned())?;
    let id = relative
        .to_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 64
                && *id != "vanilla"
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        .ok_or_else(|| "Invalid profile directory.".to_owned())?;
    Ok(id.to_owned())
}

fn trusted_bundle_digest(file: &mut File, app_root: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Could not hash native bundle: {e}"))?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_BUNDLE_BYTES {
            return Err("Native bundle is larger than 512 MiB.".into());
        }
        hash.update(&buf[..n]);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("Could not rewind native bundle: {e}"))?;
    let digest = format!("{:x}", hash.finalize());
    let path = app_root.join("native/trusted-sha256.txt");
    let approvals = fs::read_to_string(&path).map_err(|_| {
        format!(
            "Native bundle must be independently approved by a developer: add its SHA-256 to {}.",
            path.display()
        )
    })?;
    if !approvals.lines().any(|line| {
        line.len() == 64
            && line
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && line == digest
    }) {
        return Err(format!(
            "Native bundle SHA-256 {digest} is not independently approved. Add it to {} after verifying it through a trusted developer channel.",
            path.display()
        ));
    }
    Ok(digest)
}

/// Validates and installs an independently approved full-library bundle.
pub fn import_native_bundle(
    bundle_path: &Path,
    app_root: &Path,
    profile_home: &Path,
    current_version: &str,
    apk_stamp: Option<&str>,
) -> Result<NativeBuildRecord, String> {
    import_native_bundle_for_build(
        bundle_path,
        app_root,
        profile_home,
        current_version,
        apk_stamp,
        option_env!("MERIDIAN_GAME_BUILD_ID"),
    )
}

fn import_native_bundle_for_build(
    bundle_path: &Path,
    app_root: &Path,
    profile_home: &Path,
    current_version: &str,
    apk_stamp: Option<&str>,
    expected_engine_id: Option<&str>,
) -> Result<NativeBuildRecord, String> {
    let profile_id = profile_id(app_root, profile_home)?;
    if crate::launch::stored_named_vanilla(app_root, &profile_id)? {
        return Err(crate::NAMED_VANILLA_MODS.into());
    }
    let meta =
        fs::metadata(bundle_path).map_err(|e| format!("Could not read native bundle: {e}"))?;
    if meta.len() > MAX_BUNDLE_BYTES {
        return Err("Native bundle is larger than 512 MiB.".into());
    }
    let mut file =
        File::open(bundle_path).map_err(|e| format!("Could not open native bundle: {e}"))?;
    let bundle_digest = trusted_bundle_digest(&mut file, app_root)?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Invalid native bundle ZIP: {e}"))?;

    if archive.len() > MAX_BUNDLE_ENTRIES {
        return Err("Native bundle contains too many entries.".into());
    }

    let mut names = std::collections::HashSet::new();
    let mut total_unpacked = 0u64;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Could not read bundle entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid bundle entry name: {e}"))?;
        let parts = validate_bundle_entry_path(&name)?;
        let canonical = parts.join("/");
        if canonical != name || !names.insert(canonical.to_ascii_lowercase()) {
            return Err(format!("Duplicate or non-canonical bundle path: {name}"));
        }
        if entry.unix_mode().unwrap_or_default() & 0o170000 == 0o120000 {
            return Err(format!("Symbolic link in native bundle: {name}"));
        }
        total_unpacked = total_unpacked
            .checked_add(entry.size())
            .ok_or_else(|| "Native bundle is too large to unpack.".to_owned())?;
        if total_unpacked > MAX_UNPACKED_BYTES {
            return Err("Native bundle exceeds 512 MiB unpacked limit.".into());
        }
    }

    let raw_manifest = match read_bounded_entry(&mut archive, "manifest.json", MAX_METADATA_BYTES)?
    {
        Some(bytes) => bytes,
        None => read_bounded_entry(&mut archive, "build.json", MAX_METADATA_BYTES)?
            .ok_or_else(|| "Native bundle is missing manifest.json / build.json.".to_owned())?,
    };
    let mut record: NativeBuildRecord = serde_json::from_slice(&raw_manifest)
        .map_err(|e| format!("Invalid native bundle manifest: {e}"))?;
    if record.format_version != 1 {
        return Err(format!(
            "Unsupported native bundle format version {}.",
            record.format_version
        ));
    }
    if record.entry_type.is_empty() {
        record.entry_type = "full_library".to_owned();
    }

    if record.meridian_version != current_version || record.meridian_version.is_empty() {
        return Err("Native bundle APK version does not match this APK.".into());
    }
    let engine_id = expected_engine_id
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "This APK has no engine build ID; native bundles cannot be verified.".to_owned()
        })?;
    if record.horizon_rev != engine_id {
        return Err("Native bundle engine commit does not match this APK.".into());
    }
    if record.abi != "arm64-v8a" {
        return Err("Native bundle ABI is not arm64-v8a.".into());
    }

    match record.entry_type.as_str() {
        "full_library" => {
            let stamp = apk_stamp
                .filter(|stamp| !stamp.is_empty())
                .ok_or("The APK installation stamp is unavailable.")?;
            if record.mods.is_empty() {
                return Err("Native bundle does not list any compiled mods.".into());
            }
            let expected_sha = valid_sha256_hex(&record.library_sha256).ok_or_else(|| {
                "Native bundle manifest has invalid library_sha256.".to_owned()
            })?;
            record.library_sha256 = expected_sha.clone();
            let key = format!("{:x}", Sha256::digest(format!("{bundle_digest}\n{profile_id}\n{stamp}")));
            let mut expected_paths = std::collections::HashSet::new();
            expected_paths.insert("libmeridian.so".to_owned());
            expected_paths.insert(if names.contains("manifest.json") { "manifest.json".to_owned() } else { "build.json".to_owned() });
            for item in &record.mods {
                if item.id.is_empty() || item.id.len() > 64 || !item.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
                    return Err(format!("Invalid native mod ID: {}", item.id));
                }
                if !matches!(item.side.as_str(), "client" | "server" | "both") {
                    return Err(format!("Invalid side for native mod {}.", item.id));
                }
                if !expected_paths.insert(format!("mods/{}.hmod", item.id)) {
                    return Err(format!("Duplicate native mod ID: {}", item.id));
                }
            }
            if names != expected_paths {
                return Err("Native bundle contains missing or unexpected files.".into());
            }
            let native_root = app_root.join("native");
            remove_stale_staging(&native_root);
            let staging = unique_staging_dir(&native_root, ".staging")?;
            let target_dir = native_root.join(&key);

            let stage_res = (|| -> Result<(), String> {
                extract_and_verify_sha256(
                    &mut archive,
                    "libmeridian.so",
                    &staging.join("libmeridian.so"),
                    &expected_sha,
                    MAX_UNPACKED_BYTES,
                )?;
                let mods_dir = staging.join("mods");
                fs::create_dir_all(&mods_dir).map_err(|e| format!("Could not create mods directory: {e}"))?;
                for item in &record.mods {
                    let path = mods_dir.join(format!("{}.hmod", item.id));
                    let name = format!("mods/{}.hmod", item.id);
                    let bytes = read_bounded_entry(&mut archive, &name, MAX_UNPACKED_BYTES)?
                        .ok_or_else(|| format!("Missing {name}."))?;
                    fs::write(&path, bytes).map_err(|e| format!("Could not stage {name}: {e}"))?;
                    let package = horizon_mod_package::manifest::Package::read(&path)
                        .map_err(|e| format!("Invalid {name}: {e}"))?;
                    let manifest = package.manifest;
                    let side = match manifest.side {
                        horizon_mod_package::manifest::Side::Client => "client",
                        horizon_mod_package::manifest::Side::Server => "server",
                        horizon_mod_package::manifest::Side::Both => "both",
                        _ => return Err(format!("Unsupported side in {name}.")),
                    };
                    if manifest.id != item.id || manifest.version != item.version || side != item.side || manifest.native.is_none() {
                        return Err(format!("Native mod package {name} does not match its build record."));
                    }
                }
                fs::write(staging.join("profile"), profile_id.as_bytes())
                    .map_err(|e| format!("Could not write profile marker: {e}"))?;
                let canonical_manifest = serde_json::to_vec_pretty(&record)
                    .map_err(|e| format!("Could not encode manifest.json: {e}"))?;
                fs::write(staging.join("manifest.json"), canonical_manifest)
                    .map_err(|e| format!("Could not write manifest.json: {e}"))?;
                fs::write(staging.join("for"), current_version.as_bytes())
                    .map_err(|e| format!("Could not write build version marker: {e}"))?;
                fs::write(staging.join("apk"), stamp.as_bytes())
                    .map_err(|e| format!("Could not write APK stamp marker: {e}"))?;
                Ok(())
            })();
            if let Err(e) = stage_res {
                let _ = fs::remove_dir_all(&staging);
                return Err(e);
            }

            if target_dir.exists() {
                // Importing the same bundle again (or after another one) just selects it, when
                // what is on disk still verifies. Anything else is replaced.
                if same_install(&staging, &target_dir, &expected_sha, &record) {
                    let _ = fs::remove_dir_all(&staging);
                    write_atomic_file(&native_root.join("current"), key.as_bytes())?;
                    let _ = fs::remove_file(native_root.join("notice"));
                    return Ok(record);
                }
                if let Err(e) = fs::remove_dir_all(&target_dir) {
                    let _ = fs::remove_dir_all(&staging);
                    return Err(format!("Could not replace {}: {e}", target_dir.display()));
                }
            }
            if let Err(e) = fs::rename(&staging, &target_dir) {
                let _ = fs::remove_dir_all(&staging);
                return Err(format!(
                    "Could not install native build into {}: {e}",
                    target_dir.display()
                ));
            }
            if let Err(error) = write_atomic_file(&native_root.join("current"), key.as_bytes()) {
                let _ = fs::remove_dir_all(&target_dir);
                return Err(error);
            }
            let _ = fs::remove_file(native_root.join("notice"));
            Ok(record)
        }
        // ponytail: Dynamic libraries lack equivalent package/profile checks; enable after parity is implemented.
        "dynamic_dir" => Err("Dynamic native bundles are not supported until package and profile verification is available.".into()),
        other => Err(format!("Unsupported native bundle entry_type {other:?}.")),
    }
}

/// Clears the active custom native build selection (`<app_root>/native/current` and `notice`).
pub fn clear_active_native_build(app_root: &Path) -> Result<(), String> {
    let native_dir = app_root.join("native");
    for file in ["current", "notice"] {
        let path = native_dir.join(file);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Ok(())
}

/// Reads the current native build status under `<app_root>/native/`.
pub fn read_native_status(app_root: &Path) -> NativeModStatus {
    let native_dir = app_root.join("native");
    let notice = fs::read_to_string(native_dir.join("notice"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let active_key = fs::read_to_string(native_dir.join("current"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|k| valid_key(k));
    let record = active_key.as_ref().and_then(|key| {
        let bytes = fs::read(native_dir.join(key).join("manifest.json"))
            .or_else(|_| fs::read(native_dir.join(key).join("build.json")))
            .ok()?;
        serde_json::from_slice::<NativeBuildRecord>(&bytes).ok()
    });
    NativeModStatus {
        active_key,
        record,
        notice,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    fn scratch(tag: &str) -> PathBuf {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "meridian-native-mods-{tag}-{:016x}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut w = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn bundle_requires_independent_approval_and_preserves_current() {
        let root = scratch("approval");
        let native = root.join("native");
        fs::create_dir_all(&native).unwrap();
        fs::write(native.join("current"), "existing").unwrap();
        let bundle = root.join("bundle.mnbundle");
        write_zip(&bundle, &[("build.json", b"{}")]);
        let digest = sha256_hex(&fs::read(&bundle).unwrap());
        let err = import_native_bundle(&bundle, &root, &root, "1", None).unwrap_err();
        assert!(err.contains("independently approved"));
        fs::write(native.join("trusted-sha256.txt"), digest.to_uppercase()).unwrap();
        assert!(
            import_native_bundle(&bundle, &root, &root, "1", None)
                .unwrap_err()
                .contains("independently approved")
        );
        fs::write(native.join("trusted-sha256.txt"), digest).unwrap();
        assert!(import_native_bundle(&bundle, &root, &root, "1", None).is_err());
        assert_eq!(
            fs::read_to_string(native.join("current")).unwrap(),
            "existing"
        );
        assert_eq!(profile_id(&root, &root).unwrap(), "vanilla");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn approved_bundle_checks_identity_and_installs_atomically() {
        let root = scratch("identity");
        let native = root.join("native");
        fs::create_dir_all(&native).unwrap();
        fs::write(native.join("current"), "old").unwrap();
        let library = b"library";
        let revision = "a".repeat(40);
        let mod_manifest = format!(
            "id='fixture'\nname='Fixture'\nversion='1.0.0'\napi='0.2'\nside='client'\ncapabilities=['registries']\n[native]\ngame='26.3'\nhorizon='{revision}'\nmixins='{revision}'\n"
        );
        let package = root.join("fixture.hmod");
        write_zip(
            &package,
            &[
                ("horizon-mod.toml", mod_manifest.as_bytes()),
                (
                    "Cargo.toml",
                    b"[package]\nname='fixture'\nversion='1.0.0'\n",
                ),
                ("src/lib.rs", b"// native fixture"),
            ],
        );
        let package = fs::read(package).unwrap();
        let record = format!(
            r#"{{"schema":1,"meridian_commit":"{revision}","apk_version":"1","abi":"arm64-v8a","sha256":"{}","mods":[{{"id":"fixture","version":"1.0.0","side":"client"}}]}}"#,
            sha256_hex(library)
        );
        let bundle = root.join("bundle.mnbundle");
        write_zip(
            &bundle,
            &[
                ("build.json", record.as_bytes()),
                ("libmeridian.so", library),
                ("mods/fixture.hmod", &package),
            ],
        );
        let digest = sha256_hex(&fs::read(&bundle).unwrap());
        fs::write(native.join("trusted-sha256.txt"), &digest).unwrap();
        for (version, engine) in [
            ("2", Some(revision.as_str())),
            ("1", Some("wrong")),
            ("1", None),
        ] {
            assert!(
                import_native_bundle_for_build(
                    &bundle,
                    &root,
                    &root,
                    version,
                    Some("123:4"),
                    engine
                )
                .is_err()
            );
            assert_eq!(fs::read_to_string(native.join("current")).unwrap(), "old");
        }
        import_native_bundle_for_build(&bundle, &root, &root, "1", Some("123:4"), Some(&revision))
            .unwrap();
        let key = fs::read_to_string(native.join("current")).unwrap();
        assert_eq!(
            fs::read_to_string(native.join(&key).join("profile")).unwrap(),
            "vanilla"
        );
        assert_eq!(
            fs::read(native.join(&key).join("mods/fixture.hmod")).unwrap(),
            package
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reimporting_a_bundle_selects_it_again() {
        let root = scratch("reimport");
        let native = root.join("native");
        fs::create_dir_all(&native).unwrap();
        let revision = "a".repeat(40);
        let mod_manifest = format!(
            "id='fixture'\nname='Fixture'\nversion='1.0.0'\napi='0.2'\nside='client'\ncapabilities=['registries']\n[native]\ngame='26.3'\nhorizon='{revision}'\nmixins='{revision}'\n"
        );
        let package = root.join("fixture.hmod");
        write_zip(
            &package,
            &[
                ("horizon-mod.toml", mod_manifest.as_bytes()),
                (
                    "Cargo.toml",
                    b"[package]\nname='fixture'\nversion='1.0.0'\n",
                ),
                ("src/lib.rs", b"// native fixture"),
            ],
        );
        let package = fs::read(package).unwrap();
        // One bundle per library; each is approved by its own digest.
        let make = |name: &str, library: &[u8]| {
            let record = format!(
                r#"{{"schema":1,"meridian_commit":"{revision}","apk_version":"1","abi":"arm64-v8a","sha256":"{}","mods":[{{"id":"fixture","version":"1.0.0","side":"client"}}]}}"#,
                sha256_hex(library)
            );
            let bundle = root.join(name);
            write_zip(
                &bundle,
                &[
                    ("build.json", record.as_bytes()),
                    ("libmeridian.so", library),
                    ("mods/fixture.hmod", &package),
                ],
            );
            let digest = sha256_hex(&fs::read(&bundle).unwrap());
            let trusted = native.join("trusted-sha256.txt");
            let mut lines = fs::read_to_string(&trusted).unwrap_or_default();
            lines.push_str(&format!("{digest}\n"));
            fs::write(trusted, lines).unwrap();
            bundle
        };
        let a = make("a.mnbundle", b"library a");
        let b = make("b.mnbundle", b"library b");
        let import = |bundle: &Path| {
            import_native_bundle_for_build(
                bundle,
                &root,
                &root,
                "1",
                Some("123:4"),
                Some(&revision),
            )
            .unwrap();
            fs::read_to_string(native.join("current")).unwrap()
        };
        let key_a = import(&a);
        assert_eq!(import(&a), key_a, "same bundle twice");
        let key_b = import(&b);
        assert_ne!(key_a, key_b);
        assert_eq!(import(&a), key_a, "A, B, then A again");
        // A damaged install is replaced rather than trusted.
        fs::write(native.join(&key_a).join("libmeridian.so"), b"torn").unwrap();
        fs::create_dir_all(native.join(".staging-0000000000000001")).unwrap();
        assert_eq!(import(&a), key_a);
        assert_eq!(
            fs::read(native.join(&key_a).join("libmeridian.so")).unwrap(),
            b"library a"
        );
        assert!(!native.join(".staging-0000000000000001").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn validates_build_server_urls() {
        assert_eq!(
            validate_build_server_url(" http://192.168.1.42:7890/ ").unwrap(),
            "http://192.168.1.42:7890"
        );
        assert_eq!(
            validate_build_server_url("https://builder.local").unwrap(),
            "https://builder.local"
        );
        assert_eq!(
            validate_build_server_url("http://[::1]:7890/").unwrap(),
            "http://[::1]:7890"
        );
        for bad in [
            "",
            "   ",
            "ftp://192.168.1.10:7890",
            "http://",
            "http://bad host:7890",
            "http://192.168.1.10:0",
            "http://192.168.1.10?q=1",
            "https://user@example.com",
        ] {
            assert!(validate_build_server_url(bad).is_err(), "{bad}");
        }
    }
}
