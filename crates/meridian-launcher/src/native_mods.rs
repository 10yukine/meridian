//! Launcher-side management of `.mnbundle` native-mod bundles and LAN/local build servers.

use crate::files::MAX_UNPACKED_BYTES;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Write},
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
        return Err("Build server URL must contain only scheme, host, and optional port/path.".into());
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
    #[cfg(windows)]
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&part, dest).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{}: {e}", dest.display())
    })
}

fn unique_staging_dir(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let mut nonce = [0u8; 8];
    let _ = getrandom::fill(&mut nonce);
    let dir = parent.join(format!("{prefix}-{:016x}", u64::from_ne_bytes(nonce)));
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

#[derive(Deserialize)]
struct DynamicManifest {
    libraries: Vec<DynamicLibraryRow>,
}

#[derive(Deserialize)]
struct DynamicLibraryRow {
    file: String,
    #[serde(default)]
    sha256: String,
}

/// Validates and installs a `.mnbundle` archive into `<app_root>/native/<key>/` (for
/// `full_library`) or `<profile_home>/native-libs/` (for `dynamic_dir`).
pub fn import_native_bundle(
    bundle_path: &Path,
    app_root: &Path,
    profile_home: &Path,
    current_version: &str,
    apk_stamp: Option<&str>,
) -> Result<NativeBuildRecord, String> {
    let meta =
        fs::metadata(bundle_path).map_err(|e| format!("Could not read native bundle: {e}"))?;
    if meta.len() > MAX_BUNDLE_BYTES {
        return Err("Native bundle is larger than 512 MiB.".into());
    }
    let file =
        File::open(bundle_path).map_err(|e| format!("Could not open native bundle: {e}"))?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Invalid native bundle ZIP: {e}"))?;

    if archive.len() > MAX_BUNDLE_ENTRIES {
        return Err("Native bundle contains too many entries.".into());
    }

    let mut total_unpacked = 0u64;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Could not read bundle entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid bundle entry name: {e}"))?;
        validate_bundle_entry_path(&name)?;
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

    let raw_manifest = match read_bounded_entry(&mut archive, "manifest.json", MAX_METADATA_BYTES)? {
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

    match record.entry_type.as_str() {
        "full_library" => {
            let expected_sha = valid_sha256_hex(&record.library_sha256).ok_or_else(|| {
                "Native bundle manifest has invalid library_sha256.".to_owned()
            })?;
            record.library_sha256 = expected_sha.clone();
            let key = &expected_sha[..16];
            let native_root = app_root.join("native");
            let staging = unique_staging_dir(&native_root, ".staging")?;
            let target_dir = native_root.join(key);

            let stage_res = (|| -> Result<(), String> {
                extract_and_verify_sha256(
                    &mut archive,
                    "libmeridian.so",
                    &staging.join("libmeridian.so"),
                    &expected_sha,
                    MAX_UNPACKED_BYTES,
                )?;
                let canonical_manifest = serde_json::to_vec_pretty(&record)
                    .map_err(|e| format!("Could not encode manifest.json: {e}"))?;
                fs::write(staging.join("manifest.json"), canonical_manifest)
                    .map_err(|e| format!("Could not write manifest.json: {e}"))?;
                fs::write(staging.join("for"), current_version.as_bytes())
                    .map_err(|e| format!("Could not write build version marker: {e}"))?;
                if let Some(stamp) = apk_stamp {
                    fs::write(staging.join("apk"), stamp.as_bytes())
                        .map_err(|e| format!("Could not write APK stamp marker: {e}"))?;
                }
                Ok(())
            })();
            if let Err(e) = stage_res {
                let _ = fs::remove_dir_all(&staging);
                return Err(e);
            }

            if target_dir.exists() {
                let _ = fs::remove_dir_all(&target_dir);
            }
            if let Err(e) = fs::rename(&staging, &target_dir) {
                let _ = fs::remove_dir_all(&staging);
                return Err(format!(
                    "Could not install native build into {}: {e}",
                    target_dir.display()
                ));
            }
            write_atomic_file(&native_root.join("current"), key.as_bytes())?;
            let _ = fs::remove_file(native_root.join("notice"));
            Ok(record)
        }
        "dynamic_dir" => {
            let native_mods_bytes =
                read_bounded_entry(&mut archive, "native-mods.json", MAX_METADATA_BYTES)?
                    .ok_or_else(|| {
                        "Dynamic native bundle is missing native-mods.json.".to_owned()
                    })?;
            let manifest: DynamicManifest = serde_json::from_slice(&native_mods_bytes)
                .map_err(|e| format!("Invalid native-mods.json in bundle: {e}"))?;
            let libs_dir = profile_home.join("native-libs");
            let staging = unique_staging_dir(profile_home, ".native-libs-staging")?;

            let stage_res = (|| -> Result<(), String> {
                fs::write(staging.join("native-mods.json"), &native_mods_bytes)
                    .map_err(|e| format!("Could not write native-mods.json: {e}"))?;
                let canonical_manifest = serde_json::to_vec_pretty(&record)
                    .map_err(|e| format!("Could not encode manifest.json: {e}"))?;
                fs::write(staging.join("manifest.json"), canonical_manifest)
                    .map_err(|e| format!("Could not write manifest.json: {e}"))?;
                for lib in &manifest.libraries {
                    if !valid_single_filename(&lib.file) {
                        return Err(format!(
                            "Invalid library filename in native-mods.json: {}",
                            lib.file
                        ));
                    }
                    let expected = valid_sha256_hex(&lib.sha256).ok_or_else(|| {
                        format!(
                            "Invalid SHA-256 for {} in native-mods.json.",
                            lib.file
                        )
                    })?;
                    extract_and_verify_sha256(
                        &mut archive,
                        &lib.file,
                        &staging.join(&lib.file),
                        &expected,
                        MAX_UNPACKED_BYTES,
                    )?;
                }
                Ok(())
            })();
            if let Err(e) = stage_res {
                let _ = fs::remove_dir_all(&staging);
                return Err(e);
            }

            if libs_dir.exists() {
                let _ = fs::remove_dir_all(&libs_dir);
            }
            if let Err(e) = fs::rename(&staging, &libs_dir) {
                let _ = fs::remove_dir_all(&staging);
                return Err(format!(
                    "Could not install dynamic native libraries into {}: {e}",
                    libs_dir.display()
                ));
            }
            Ok(record)
        }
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
    fn imports_verifies_reads_and_clears_full_library_bundle() {
        let root = scratch("valid");
        let app_root = root.join("app");
        let profile = root.join("profile");
        let so_bytes = b"\x7fELFfake-arm64-meridian-binary";
        let sha = sha256_hex(so_bytes);

        let record = NativeBuildRecord {
            format_version: 1,
            target: "aarch64-linux-android".into(),
            abi: "arm64-v8a".into(),
            meridian_version: "0.1.4".into(),
            horizon_rev: "deadbeef".into(),
            mods: vec![NativeModEntry {
                id: "universal_viewer".into(),
                version: "0.2.2".into(),
                kind: "native".into(),
            }],
            library_sha256: sha.clone(),
            entry_type: "full_library".into(),
        };
        let manifest_json = serde_json::to_vec(&record).unwrap();
        let bundle = root.join("test.mnbundle");
        write_zip(
            &bundle,
            &[
                ("manifest.json", &manifest_json),
                ("libmeridian.so", so_bytes),
            ],
        );

        let installed =
            import_native_bundle(&bundle, &app_root, &profile, "0.1.4", Some("123:4")).unwrap();
        assert_eq!(installed, record);

        let status = read_native_status(&app_root);
        let expected_key = &sha[..16];
        assert_eq!(status.active_key.as_deref(), Some(expected_key));
        assert_eq!(status.record.as_ref(), Some(&record));
        assert_eq!(status.notice, None);

        let key_dir = app_root.join("native").join(expected_key);
        assert_eq!(fs::read(key_dir.join("libmeridian.so")).unwrap(), so_bytes);
        assert_eq!(fs::read_to_string(key_dir.join("for")).unwrap(), "0.1.4");
        assert_eq!(fs::read_to_string(key_dir.join("apk")).unwrap(), "123:4");

        clear_active_native_build(&app_root).unwrap();
        let cleared = read_native_status(&app_root);
        assert_eq!(cleared.active_key, None);
        assert_eq!(cleared.record, None);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn accepts_build_json_schema_from_meridian_native_build() {
        let root = scratch("build-json");
        let app_root = root.join("app");
        let profile = root.join("profile");
        let so_bytes = b"\x7fELFfrom-python-builder";
        let sha = sha256_hex(so_bytes);
        let build_json = format!(
            r#"{{"schema":1,"meridian_commit":"9c2a1d14","apk_version":"0.1.4","abi":"arm64-v8a","library":"libmeridian.so","sha256":"{sha}","mods":[{{"id":"zoom","version":"1.0.0"}}]}}"#
        );
        let bundle = root.join("py.mnbundle");
        write_zip(
            &bundle,
            &[
                ("build.json", build_json.as_bytes()),
                ("libmeridian.so", so_bytes),
            ],
        );
        let installed =
            import_native_bundle(&bundle, &app_root, &profile, "0.1.4", None).unwrap();
        assert_eq!(installed.format_version, 1);
        assert_eq!(installed.meridian_version, "0.1.4");
        assert_eq!(installed.horizon_rev, "9c2a1d14");
        assert_eq!(installed.entry_type, "full_library");
        assert_eq!(installed.mods[0].kind, "native");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_tampered_sha256_and_zip_slip_without_publishing() {
        let root = scratch("tamper");
        let app_root = root.join("app");
        let profile = root.join("profile");
        let so_bytes = b"\x7fELFreal-binary";
        let record = NativeBuildRecord {
            format_version: 1,
            target: "aarch64-linux-android".into(),
            abi: "arm64-v8a".into(),
            meridian_version: "0.1.4".into(),
            horizon_rev: "deadbeef".into(),
            mods: Vec::new(),
            library_sha256: "f".repeat(64),
            entry_type: "full_library".into(),
        };
        let manifest_json = serde_json::to_vec(&record).unwrap();
        let tampered = root.join("tampered.mnbundle");
        write_zip(
            &tampered,
            &[
                ("manifest.json", &manifest_json),
                ("libmeridian.so", so_bytes),
            ],
        );

        let err = import_native_bundle(&tampered, &app_root, &profile, "0.1.4", None).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
        assert!(!app_root.join("native/current").exists());
        assert!(!app_root.join("native").join(&"f".repeat(16)).exists());

        let slip = root.join("slip.mnbundle");
        write_zip(
            &slip,
            &[
                ("../evil.txt", b"no"),
                ("manifest.json", &manifest_json),
                ("libmeridian.so", so_bytes),
            ],
        );
        assert!(import_native_bundle(&slip, &app_root, &profile, "0.1.4", None).is_err());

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
