//! Safe ZIP import and export of worlds, resource packs, and shader packs for a profile.
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Maximum total uncompressed bytes accepted when importing a world ZIP (512 MiB).
pub const MAX_UNPACKED_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum size for imported pack ZIPs (512 MiB).
pub const MAX_PACK_BYTES: u64 = 512 * 1024 * 1024;
/// The limit for a world the player picks in the launcher: an exported world can be gigabytes and
/// must import again. A world another app sends keeps [`MAX_PACK_BYTES`].
pub const MAX_WORLD_BYTES: u64 = 8 << 30;
/// Maximum size for an imported touch layout JSON file (2 MiB).
pub const MAX_TOUCH_LAYOUT_BYTES: u64 = 2 * 1024 * 1024;

/// Classification result for an incoming staged file (`VIEW` / `SEND` intent).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedFile {
    pub kind: crate::ImportKind,
    pub display_name: String,
    pub detail: String,
    /// A mod whose id is installed already: importing replaces it (and keeps whether it is on).
    pub replaces: bool,
}

/// The longest display name taken from a staged file's `.name` sidecar (the activity caps it too).
pub const MAX_DISPLAY_NAME: usize = 96;

/// The display name the activity wrote beside a staged file: trimmed and capped at
/// [`MAX_DISPLAY_NAME`] characters, `fallback` when it is missing or empty.
pub fn read_staged_name(name_path: &Path, fallback: &str) -> String {
    fs::read_to_string(name_path)
        .ok()
        .map(|s| s.trim().chars().take(MAX_DISPLAY_NAME).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// Takes the file opened with or shared to Meridian (the activity's `pending-open.bin` and its
/// `.name`) over to names only the launcher uses, so a later share keeps its own file and gets its
/// own question. Returns (file, name file), or None when nothing waits.
pub fn take_shared_file(root: &Path) -> Option<Result<(PathBuf, PathBuf), String>> {
    let shared = root.join("pending-open.bin");
    if !shared.is_file() {
        return None;
    }
    let (file, name) = (root.join("opening.bin"), root.join("opening.name"));
    let _ = fs::remove_file(&name);
    if let Err(e) = fs::rename(&shared, &file) {
        let _ = fs::remove_file(&shared);
        return Some(Err(format!("Could not read the shared file: {e}")));
    }
    let _ = fs::rename(root.join("pending-open.bin.name"), &name);
    Some(Ok((file, name)))
}

/// Removes what [`take_shared_file`] took: cancelled, refused, or left by a closed launcher.
/// A share still waiting is not touched.
pub fn drop_opened_file(root: &Path) {
    let _ = fs::remove_file(root.join("opening.bin"));
    let _ = fs::remove_file(root.join("opening.name"));
}

/// A world folder's name without what an earlier export's file name added around it.
fn export_name(folder: &str) -> &str {
    let name = folder.trim_start_matches("meridian-world-");
    match name.rsplit_once('-') {
        Some((head, secs)) if secs.len() == 10 && secs.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => name,
    }
}

fn slugify(name: &str, fallback: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_end_matches('-').chars().take(48).collect();
    if slug.is_empty() {
        fallback.to_owned()
    } else {
        slug
    }
}

fn unique_child(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{stem}-{n}{ext}")))
        .find(|p| !p.exists())
        .expect("unbounded")
}

/// Validates a ZIP entry path and returns its clean relative components.
/// Rejects `..`, drive letters, absolute paths, and backslashes.
fn validate_zip_path(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() || raw.contains('\\') || raw.starts_with('/') {
        return Err(format!("Unsafe path in ZIP archive: {raw}"));
    }
    if raw.as_bytes().get(1) == Some(&b':') {
        return Err(format!("Unsafe drive path in ZIP archive: {raw}"));
    }
    let mut parts = Vec::new();
    for comp in Path::new(raw).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| format!("Invalid UTF-8 path in ZIP archive: {raw}"))?;
                if s.contains(':') {
                    return Err(format!("Unsafe path in ZIP archive: {raw}"));
                }
                parts.push(s.to_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Unsafe path in ZIP archive: {raw}"));
            }
        }
    }
    Ok(parts)
}

/// Validates a resource pack ZIP entry path, normalizing Windows `\` separators to `/`.
/// Rejects empty paths, leading slashes, drive letters, and `..` traversal.
fn validate_resource_pack_zip_path(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Err("Empty path in ZIP archive.".into());
    }
    let normalized = raw.replace('\\', "/");
    validate_zip_path(&normalized)
}

fn repack_resource_pack_zip(
    zip_path: &Path,
    dest: &Path,
    strip_top: Option<&str>,
) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| "Invalid destination".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let part = dest.with_file_name(format!(
        "{}.part",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    let file = File::open(zip_path).map_err(|e| format!("Could not open resource pack: {e}"))?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Invalid resource pack ZIP: {e}"))?;

    let write_res = (|| -> Result<(), String> {
        let out_file = File::create(&part).map_err(|e| format!("{}: {e}", dest.display()))?;
        let mut writer = ZipWriter::new(out_file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut written_bytes: u64 = 0;
        let mut seen = std::collections::HashSet::new();
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| format!("Could not read ZIP entry: {e}"))?;
            if entry.unix_mode().unwrap_or_default() & 0o170000 == 0o120000 {
                return Err("Symbolic links are not allowed in resource packs.".into());
            }
            let raw = entry
                .name()
                .map_err(|e| format!("Invalid ZIP entry name: {e}"))?
                .into_owned();
            let parts = validate_resource_pack_zip_path(&raw)?;
            if parts.first().map(String::as_str) == Some("__MACOSX") {
                continue;
            }
            let rel_parts: &[String] = match strip_top {
                Some(top) => {
                    if parts.first().map(String::as_str) != Some(top) {
                        continue;
                    }
                    &parts[1..]
                }
                None => &parts,
            };
            if rel_parts.is_empty() || entry.is_dir() {
                continue;
            }
            let rel = rel_parts.join("/");
            if !seen.insert(rel.clone()) {
                return Err(format!("Duplicate resource pack path: {rel}"));
            }
            writer
                .start_file(&rel, options)
                .map_err(|e| format!("Could not write resource pack entry: {e}"))?;
            let remaining = MAX_UNPACKED_BYTES.saturating_sub(written_bytes);
            let mut limited = (&mut entry).take(remaining + 1);
            let copied = io::copy(&mut limited, &mut writer)
                .map_err(|e| format!("Could not repack resource pack entry: {e}"))?;
            written_bytes = written_bytes.saturating_add(copied);
            if written_bytes > MAX_UNPACKED_BYTES {
                return Err("Resource pack ZIP unpacks to more than 512 MiB.".into());
            }
        }
        writer
            .finish()
            .map_err(|e| format!("Could not finalize resource pack ZIP: {e}"))?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    fs::rename(&part, dest).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{}: {e}", dest.display())
    })
}

pub(crate) fn copy_zip_atomically(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| "Invalid destination".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let part = dest.with_file_name(format!(
        "{}.part",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    let copy_res = (|| -> io::Result<()> {
        let mut src = File::open(zip_path)?;
        let mut dst = File::create(&part)?;
        io::copy(&mut src, &mut dst)?;
        dst.flush()?;
        dst.sync_all()?;
        Ok(())
    })();
    if let Err(e) = copy_res {
        let _ = fs::remove_file(&part);
        return Err(format!("{}: {e}", dest.display()));
    }
    fs::rename(&part, dest).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{}: {e}", dest.display())
    })
}

/// A world import unpacks into `.import-<16 hex digits>` in the profile's folder.
const IMPORT_STAGING: &str = ".import-";

/// Whether `name` is exactly what [`import_world`] calls its staging folder.
#[cfg(any(target_os = "android", test))]
pub(crate) fn is_import_staging(name: &str) -> bool {
    name.strip_prefix(IMPORT_STAGING).is_some_and(|hex| {
        hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Validates and extracts a world ZIP (`<= max_bytes`, packed and unpacked) into
/// `<profile_home>/saves/<folder>/`.
pub fn import_world(
    zip_path: &Path,
    profile_home: &Path,
    display_name: &str,
    max_bytes: u64,
) -> Result<String, String> {
    let mib = max_bytes >> 20;
    // The activity copies one byte past its limit, so a bigger file reads as too big here
    // rather than as a cut-off, invalid ZIP.
    let size = fs::metadata(zip_path).map_err(|e| format!("Could not read world ZIP: {e}"))?;
    if size.len() > max_bytes {
        return Err(format!("World ZIP is larger than {mib} MiB."));
    }
    let file = File::open(zip_path).map_err(|e| format!("Could not open world ZIP: {e}"))?;
    let mut archive =
        ZipArchive::new(BufReader::new(file)).map_err(|e| format!("Invalid world ZIP: {e}"))?;

    let mut total_unpacked: u64 = 0;
    let mut root_level_dat = false;
    let mut nested_top: Option<String> = None;

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Could not read ZIP entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid ZIP entry name: {e}"))?;
        let parts = validate_zip_path(&name)?;
        if !entry.is_dir() {
            total_unpacked = total_unpacked
                .checked_add(entry.size())
                .ok_or_else(|| "World ZIP is too large to unpack.".to_owned())?;
            if total_unpacked > max_bytes {
                return Err(format!("World ZIP unpacks to more than {mib} MiB."));
            }
            if parts.len() == 1 && parts[0] == "level.dat" {
                root_level_dat = true;
            } else if parts.len() == 2 && parts[1] == "level.dat" && parts[0] != "__MACOSX" {
                if nested_top.is_none() {
                    nested_top = Some(parts[0].clone());
                } else if nested_top.as_deref() != Some(parts[0].as_str()) {
                    return Err("World ZIP contains multiple worlds.".into());
                }
            }
        }
    }

    let strip_top = if root_level_dat {
        None
    } else if let Some(top) = nested_top {
        Some(top)
    } else {
        return Err("That ZIP does not contain a Minecraft world (missing level.dat).".into());
    };

    let stem = display_name
        .strip_suffix(".zip")
        .or_else(|| display_name.strip_suffix(".ZIP"))
        .unwrap_or(display_name);
    let base_name = if !stem.trim().is_empty() && stem != "picked-import.bin" {
        stem
    } else {
        strip_top.as_deref().unwrap_or("world")
    };
    let saves_dir = profile_home.join("saves");
    fs::create_dir_all(&saves_dir).map_err(|e| format!("Could not create saves folder: {e}"))?;
    // Staging folders an interrupted import left behind (imports run one at a time). They stay
    // outside `saves`: the game would list a half-unpacked world there, and a played one must not
    // be deleted. So older `saves/.import-*` folders are left alone.
    for stale in fs::read_dir(profile_home).into_iter().flatten().flatten() {
        if stale.file_name().to_string_lossy().starts_with(IMPORT_STAGING) {
            let _ = fs::remove_dir_all(stale.path());
        }
    }
    let target = unique_child(&saves_dir, &slugify(base_name, "world"), "");
    let folder_name = target
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();

    let mut nonce = [0u8; 8];
    let _ = getrandom::fill(&mut nonce);
    let staging = profile_home.join(format!("{IMPORT_STAGING}{:016x}", u64::from_ne_bytes(nonce)));
    fs::create_dir_all(&staging).map_err(|e| format!("Could not stage world import: {e}"))?;

    let extract_res = (|| -> Result<(), String> {
        let mut written_bytes: u64 = 0;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| format!("Could not read ZIP entry: {e}"))?;
            let name = entry
                .name()
                .map_err(|e| format!("Invalid ZIP entry name: {e}"))?
                .into_owned();
            let parts = validate_zip_path(&name)?;
            let rel_parts: &[String] = match &strip_top {
                Some(top) => {
                    if parts.first().map(String::as_str) != Some(top.as_str()) {
                        continue;
                    }
                    &parts[1..]
                }
                None => &parts,
            };
            if rel_parts.is_empty() {
                continue;
            }
            let mut out_path = staging.clone();
            for seg in rel_parts {
                out_path.push(seg);
            }
            if entry.is_dir() {
                fs::create_dir_all(&out_path)
                    .map_err(|e| format!("Could not create folder: {e}"))?;
            } else {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Could not create folder: {e}"))?;
                }
                let remaining = max_bytes.saturating_sub(written_bytes);
                let mut dst = File::create(&out_path)
                    .map_err(|e| format!("Could not write world file: {e}"))?;
                let mut limited = (&mut entry).take(remaining + 1);
                let copied = io::copy(&mut limited, &mut dst)
                    .map_err(|e| format!("Could not unpack world file: {e}"))?;
                written_bytes = written_bytes.saturating_add(copied);
                if written_bytes > max_bytes {
                    return Err(format!("World ZIP unpacks to more than {mib} MiB."));
                }
            }
        }
        if !staging.join("level.dat").is_file() {
            return Err("That ZIP does not contain a Minecraft world (missing level.dat).".into());
        }
        Ok(())
    })();

    if let Err(e) = extract_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    fs::rename(&staging, &target).map_err(|e| {
        let _ = fs::remove_dir_all(&staging);
        format!("Could not finalize imported world: {e}")
    })?;
    Ok(folder_name)
}

/// Validates a resource pack ZIP (`pack.mcmeta`) and copies it atomically into
/// `<profile_home>/resourcepacks/<unique_name>.zip`.
pub fn import_resource_pack(
    zip_path: &Path,
    profile_home: &Path,
    display_name: &str,
) -> Result<String, String> {
    let meta = fs::metadata(zip_path).map_err(|e| format!("Could not read ZIP: {e}"))?;
    if meta.len() > MAX_PACK_BYTES {
        return Err("Resource pack ZIP is larger than 512 MiB.".into());
    }
    let file = File::open(zip_path).map_err(|e| format!("Could not open resource pack: {e}"))?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Invalid resource pack ZIP: {e}"))?;

    let mut has_root_mcmeta = false;
    let mut nested_top: Option<String> = None;
    let mut top_folders = std::collections::HashSet::new();
    let mut has_backslash = false;
    let mut total_unpacked: u64 = 0;

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Could not read ZIP entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid ZIP entry name: {e}"))?
            .into_owned();
        if name.contains('\\') {
            has_backslash = true;
        }
        if entry.unix_mode().unwrap_or_default() & 0o170000 == 0o120000 {
            return Err("Symbolic links are not allowed in resource packs.".into());
        }
        let parts = validate_resource_pack_zip_path(&name)?;
        if parts.is_empty() || parts.first().map(String::as_str) == Some("__MACOSX") {
            continue;
        }
        if !entry.is_dir() {
            total_unpacked = total_unpacked
                .checked_add(entry.size())
                .ok_or_else(|| "Resource pack ZIP is too large to unpack.".to_owned())?;
            if total_unpacked > MAX_UNPACKED_BYTES {
                return Err("Resource pack ZIP unpacks to more than 512 MiB.".into());
            }
            top_folders.insert(parts[0].clone());
            if parts.len() == 1 && parts[0] == "pack.mcmeta" {
                has_root_mcmeta = true;
            } else if parts.len() == 2 && parts[1] == "pack.mcmeta" {
                match nested_top.as_deref() {
                    None => nested_top = Some(parts[0].clone()),
                    Some(existing) if existing == parts[0] => {}
                    Some(_) => {
                        return Err("Resource pack ZIP contains multiple packs.".into());
                    }
                }
            }
        } else {
            top_folders.insert(parts[0].clone());
        }
    }
    drop(archive);

    let strip_top = if has_root_mcmeta {
        None
    } else if let Some(top) = nested_top {
        if top_folders.len() > 1 {
            return Err("Resource pack ZIP contains extra folders beside the pack root.".into());
        }
        Some(top)
    } else {
        return Err("That ZIP is not a resource pack (missing pack.mcmeta).".into());
    };

    let stem = display_name
        .strip_suffix(".zip")
        .or_else(|| display_name.strip_suffix(".ZIP"))
        .unwrap_or(display_name);
    let dir = profile_home.join("resourcepacks");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create resourcepacks folder: {e}"))?;
    let dest = unique_child(&dir, &slugify(stem, "resource-pack"), ".zip");
    if strip_top.is_none() && !has_backslash {
        copy_zip_atomically(zip_path, &dest)?;
    } else {
        repack_resource_pack_zip(zip_path, &dest, strip_top.as_deref())?;
    }
    Ok(dest
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned())
}

// Native pack discovery requires this exact root path and the .hshader extension.
const NATIVE_SHADER_MANIFEST: &str = "horizon-shaders.toml";
const ERR_SHADER_MANIFEST: &str = "Native shader pack is missing horizon-shaders.toml at its root.";

fn native_shader_manifest(name: &str, is_dir: bool) -> bool {
    !is_dir && name == NATIVE_SHADER_MANIFEST
}

/// Copies a native `.hshader` or classic shader ZIP into the profile's shaderpacks folder.
pub fn import_shader_pack(
    zip_path: &Path,
    profile_home: &Path,
    display_name: &str,
) -> Result<String, String> {
    let meta = fs::metadata(zip_path).map_err(|e| format!("Could not read ZIP: {e}"))?;
    if meta.len() > MAX_PACK_BYTES {
        return Err("Shader pack ZIP is larger than 512 MiB.".into());
    }
    let file = File::open(zip_path).map_err(|e| format!("Could not open shader pack: {e}"))?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Invalid shader pack ZIP: {e}"))?;

    let mut valid_shader = false;
    let mut native_shader = false;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Could not read ZIP entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid ZIP entry name: {e}"))?;
        let parts = validate_zip_path(&name)?;
        native_shader |= native_shader_manifest(&name, entry.is_dir());
        if parts.first().map(String::as_str) == Some("shaders")
            || parts.get(1).map(String::as_str) == Some("shaders")
            || (parts.len() == 1 && parts[0] == "horizon-shader.toml")
            || (parts.len() == 2 && parts[1] == "horizon-shader.toml")
        {
            valid_shader = true;
        }
    }
    let lower = display_name.trim().to_ascii_lowercase();
    if lower.ends_with(".hshader") && !native_shader {
        return Err(ERR_SHADER_MANIFEST.into());
    }
    if !native_shader && !valid_shader {
        return Err(
            "That ZIP is not a shader pack (missing shaders/ or horizon-shaders.toml).".into(),
        );
    }

    let display_name = display_name.trim();
    let stem = if lower.ends_with(".hshader") {
        &display_name[..display_name.len() - ".hshader".len()]
    } else if lower.ends_with(".zip") {
        &display_name[..display_name.len() - ".zip".len()]
    } else {
        display_name
    };
    let dir = profile_home.join("shaderpacks");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create shaderpacks folder: {e}"))?;
    let ext = if native_shader { ".hshader" } else { ".zip" };
    let dest = unique_child(&dir, &slugify(stem, "shader-pack"), ext);
    copy_zip_atomically(zip_path, &dest)?;
    Ok(dest
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned())
}

fn zip_dir_recursive(
    writer: &mut ZipWriter<File>,
    dir: &Path,
    prefix: &str,
    options: SimpleFileOptions,
) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let rel = if prefix.is_empty() {
            name_str.into_owned()
        } else {
            format!("{prefix}/{name_str}")
        };
        if file_type.is_dir() {
            writer.add_directory(format!("{rel}/"), options)?;
            zip_dir_recursive(writer, &entry.path(), &rel, options)?;
        } else if file_type.is_file() {
            writer.start_file(&rel, options)?;
            let mut f = File::open(entry.path())?;
            io::copy(&mut f, writer)?;
        }
    }
    Ok(())
}

/// World exports kept before a new one is written (the last may still be on its way to a share).
const KEEP_WORLD_EXPORTS: usize = 1;

/// Deletes half-written exports and all but the newest `keep` world ZIPs: a world can be
/// gigabytes, and every export used to stay forever.
fn prune_world_exports(dir: &Path, keep: usize) {
    let mut zips = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("meridian-world-") {
            continue;
        }
        if name.ends_with(".zip.part") {
            let _ = fs::remove_file(entry.path());
        } else if name.ends_with(".zip")
            && let Some(modified) = entry.metadata().ok().and_then(|m| m.modified().ok())
        {
            zips.push((modified, entry.path()));
        }
    }
    zips.sort();
    let excess = zips.len().saturating_sub(keep);
    for (_, path) in zips.into_iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}

/// Zips `<profile_home>/saves/<world_folder>` atomically to
/// `<root>/exports/meridian-world-<slug>-<unix_secs>.zip`. A name that is no world but one of
/// `backups/<name>.zip` is copied there as it is.
pub fn export_world(
    root: &Path,
    profile_home: &Path,
    world_folder: &str,
) -> Result<PathBuf, String> {
    if world_folder.is_empty()
        || world_folder == "."
        || world_folder == ".."
        || world_folder.contains('/')
        || world_folder.contains('\\')
    {
        return Err("Invalid world folder name.".into());
    }
    let saves_dir = profile_home.join("saves");
    let world_dir = saves_dir.join(world_folder);
    let backup = profile_home.join("backups").join(format!("{world_folder}.zip"));
    let is_backup = !world_dir.join("level.dat").is_file()
        && fs::symlink_metadata(&backup).is_ok_and(|meta| meta.is_file());
    let canon_world = if is_backup {
        None
    } else {
        let canon_saves = saves_dir
            .canonicalize()
            .map_err(|e| format!("Could not access saves folder: {e}"))?;
        let canon_world = world_dir
            .canonicalize()
            .map_err(|e| format!("Could not access world folder: {e}"))?;
        if canon_world.parent() != Some(canon_saves.as_path())
            || !canon_world.join("level.dat").is_file()
        {
            return Err("Selected folder is not a valid Minecraft world.".into());
        }
        Some(canon_world)
    };

    let exports_dir = root.join("exports");
    fs::create_dir_all(&exports_dir)
        .map_err(|e| format!("Could not create exports folder: {e}"))?;
    prune_world_exports(&exports_dir, KEEP_WORLD_EXPORTS);
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let slug = slugify(export_name(world_folder), "world");
    let dest = exports_dir.join(format!("meridian-world-{slug}-{secs}.zip"));
    let part = exports_dir.join(format!("meridian-world-{slug}-{secs}.zip.part"));

    let write_res = (|| -> io::Result<()> {
        let Some(canon_world) = &canon_world else {
            return fs::copy(&backup, &part).map(drop);
        };
        let file = File::create(&part)?;
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip_dir_recursive(&mut writer, canon_world, &slug, options)?;
        writer.finish()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&part);
        return Err(format!("Could not export world: {e}"));
    }
    fs::rename(&part, &dest).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("Could not finalize world export: {e}")
    })?;
    Ok(dest)
}

const fn jar_error(windows: bool) -> &'static str {
    if windows {
        "Java mods (.jar) aren't supported. Use WebAssembly or content .hmod / .smod mods, or a .mnbundle mod."
    } else {
        "Java mods (.jar) aren't supported. On Android, use WebAssembly or content .hmod / .smod mods, or .mnbundle mods compiled on a PC."
    }
}

const fn native_unbuilt_error(windows: bool) -> &'static str {
    if windows {
        "Unbuilt native Rust mods (.hmod / .smod with [native]) can't be imported directly here. Build them into a .mnbundle first."
    } else {
        "Native Rust mods (.hmod / .smod with [native]) cannot be compiled on a phone due to Android, memory, and storage limitations. Compile them on a PC into a .mnbundle first."
    }
}

const ERR_HNMOD: &str = "The .hnmod format is retired. Use a compatible Horizon .hmod or Sunrise .smod instead.";
const ERR_JAR: &str = jar_error(cfg!(windows));
const ERR_NESTED_MANIFEST: &str = "Invalid .hmod layout: horizon-mod.toml must be at the root of the archive, not inside a subfolder.";
const ERR_NATIVE_UNBUILT: &str = native_unbuilt_error(cfg!(windows));

/// Identity of a locally imported `.hmod` (for syncing launcher profile state and UI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedMod {
    pub id: String,
    pub name: String,
}

fn manifest_declares_native(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == "[native]"
            || (trimmed.starts_with("[native]") && trimmed[8..].trim_start().starts_with('#'))
            || trimmed.starts_with("[native.")
            || trimmed.starts_with("[[native.")
    })
}

/// Write a validated package to a private staging file, converting compatible Sunrise mods.
pub(crate) fn prepare_mod(
    path: &Path,
    name: &str,
    dest: &Path,
) -> Result<horizon_mod_package::Manifest, String> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.ends_with(".hnmod") {
        return Err(ERR_HNMOD.into());
    }
    if lower.ends_with(".jar") {
        return Err(ERR_JAR.into());
    }
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_PACK_BYTES {
        return Err("Mod file is larger than 512 MiB.".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    let mut sunrise = false;
    let mut horizon = false;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map_err(|e| e.to_string())?;
        sunrise |= !entry.is_dir() && name == "sunrise-mod.toml";
        horizon |= !entry.is_dir() && name == "horizon-mod.toml";
    }
    drop(zip);
    if sunrise && horizon {
        return Err("Archive contains both Sunrise and Horizon manifests.".into());
    }
    if lower.ends_with(".smod") && !sunrise && !horizon {
        return Err("Archive is missing sunrise-mod.toml.".into());
    }
    if !sunrise {
        fs::copy(path, dest).map_err(|e| format!("Could not stage mod: {e}"))?;
        fs::OpenOptions::new()
            .write(true)
            .open(dest)
            .and_then(|f| f.sync_all())
            .map_err(|e| format!("Could not stage mod: {e}"))?;
        check_prepared_size(dest)?;
        return read_hmod_manifest(dest, name);
    }
    let converted = horizon_mod_package::smod_compat::convert_smod_to_hmod(path, dest, false, None)
        .map_err(|e| {
            if e.ends_with(horizon_mod_package::smod_compat::NATIVE_DISABLED_ERROR) {
                ERR_NATIVE_UNBUILT.into()
            } else if e.contains("sunrise-mod.toml") || e.contains("horizon-mod.toml") {
                format!("Invalid or incompatible Sunrise manifest: {e}")
            } else {
                e
            }
        })?;
    check_prepared_size(dest)?;
    if !crate::launch::valid_mod_id(&converted.manifest.id) {
        return Err(format!(
            "Unsupported mod id {:?} in sunrise-mod.toml.",
            converted.manifest.id
        ));
    }
    Ok(converted.manifest)
}

fn check_prepared_size(path: &Path) -> Result<(), String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_PACK_BYTES {
        return Err("Mod file is larger than 512 MiB.".into());
    }
    Ok(())
}

pub(crate) fn reserve_mod_staging(dir: &Path) -> Result<PathBuf, String> {
    for _ in 0..4 {
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
        let dest = dir.join(format!(
            ".meridian-mod-{:032x}.validated-part",
            u128::from_ne_bytes(nonce)
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
        {
            Ok(_) => return Ok(dest),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Could not stage mod: {e}")),
        }
    }
    Err("Could not create a unique mod staging file.".into())
}

fn with_prepared_mod<T>(
    path: &Path,
    name: &str,
    staging_dir: &Path,
    f: impl FnOnce(&Path, &horizon_mod_package::Manifest) -> Result<T, String>,
) -> Result<T, String> {
    let dest = reserve_mod_staging(staging_dir)?;
    let result = prepare_mod(path, name, &dest).and_then(|manifest| f(&dest, &manifest));
    let _ = fs::remove_file(dest);
    result
}

/// Parses and validates a `.hmod` package inside an archive, rejecting legacy `.hnmod` and malformed archives.
fn read_hmod_manifest(
    path: &Path,
    display_name: &str,
) -> Result<horizon_mod_package::Manifest, String> {
    let lower = display_name.trim().to_ascii_lowercase();
    if lower.ends_with(".hnmod") {
        return Err(ERR_HNMOD.to_owned());
    }
    if lower.ends_with(".jar") {
        return Err(ERR_JAR.to_owned());
    }

    let file = File::open(path).map_err(|e| format!("Could not open mod archive: {e}"))?;
    let mut archive =
        ZipArchive::new(BufReader::new(file)).map_err(|e| format!("Invalid mod archive: {e}"))?;
    let mut has_legacy_native = false;
    let mut has_sunrise_manifest = false;
    let mut has_root_manifest = false;
    let mut has_nested_manifest = false;

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Could not read ZIP entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid ZIP entry name: {e}"))?;
        let parts = validate_zip_path(&name)?;
        if horizon_mod_package::manifest::legacy_path(&name) {
            has_legacy_native = true;
        }
        if !entry.is_dir() && parts.len() == 1 && parts[0] == "sunrise-mod.toml" {
            has_sunrise_manifest = true;
        }
        if !entry.is_dir()
            && parts.len() == 1
            && parts[0] == horizon_mod_package::manifest::MANIFEST
        {
            has_root_manifest = true;
        } else if !entry.is_dir()
            && parts.len() > 1
            && parts.first().map(String::as_str) != Some("__MACOSX")
            && parts.last().map(String::as_str) == Some(horizon_mod_package::manifest::MANIFEST)
        {
            has_nested_manifest = true;
        }
    }
    drop(archive);

    if has_legacy_native {
        return Err(ERR_HNMOD.to_owned());
    }
    if has_sunrise_manifest && has_root_manifest {
        return Err("Archive contains both Sunrise and Horizon manifests.".into());
    }
    if has_sunrise_manifest {
        return Err("Archive contains a Sunrise manifest, not a Horizon mod.".into());
    }
    if !has_root_manifest {
        if has_nested_manifest {
            return Err(ERR_NESTED_MANIFEST.to_owned());
        }
        return Err("Archive is missing horizon-mod.toml.".to_owned());
    }

    let bytes = horizon_mod_package::Package::entry(
        path,
        horizon_mod_package::manifest::MANIFEST,
        horizon_mod_package::manifest::MAX_MANIFEST,
    )
    .map_err(|e| format!("Could not read mod manifest: {e}"))?
    .ok_or_else(|| "Archive is missing horizon-mod.toml.".to_owned())?;
    let text =
        String::from_utf8(bytes).map_err(|_| "horizon-mod.toml is not valid UTF-8.".to_owned())?;

    match horizon_mod_package::Package::read(path) {
        Ok(package) => {
            if !crate::launch::valid_mod_id(&package.manifest.id) {
                return Err(format!(
                    "Unsupported mod id {:?} in horizon-mod.toml.",
                    package.manifest.id
                ));
            }
            if package.manifest.native.is_some() {
                return Err(ERR_NATIVE_UNBUILT.into());
            }
            Ok(package.manifest)
        }
        Err(err) => {
            if manifest_declares_native(&text) {
                return Err(format!("Invalid or incompatible native mod package: {err}"));
            }
            Err(format!("Invalid mod package: {err}"))
        }
    }
}

/// Validates a staged `.hmod` or compatible `.smod` and installs it into `<profile_home>/horizon-mods/<id>.hmod`,
/// enabling it in `horizon-mods.txt`.
pub fn import_mod(
    hmod_path: &Path,
    profile_home: &Path,
    display_name: &str,
) -> Result<ImportedMod, String> {
    let meta = fs::metadata(hmod_path).map_err(|e| format!("Could not read mod file: {e}"))?;
    if meta.len() > MAX_PACK_BYTES {
        return Err("Mod file is larger than 512 MiB.".into());
    }
    let staging_dir = profile_home
        .ancestors()
        .find(|path| path.is_dir())
        .unwrap_or_else(|| Path::new("."));
    with_prepared_mod(
        hmod_path,
        display_name,
        staging_dir,
        |prepared, manifest| {
            let dir = profile_home.join(horizon_mod_package::mod_list::DIR);
            fs::create_dir_all(&dir)
                .map_err(|e| format!("Could not create horizon-mods folder: {e}"))?;
            let dest = dir.join(format!("{}.hmod", manifest.id));
            let replacing = dest.exists();
            copy_zip_atomically(prepared, &dest)?;
            // A mod that was installed keeps the player's on/off choice; a new one starts on.
            if !replacing {
                let mut list = horizon_mod_package::mod_list::ModList::load(profile_home);
                list.disabled.remove(&manifest.id);
                list.enabled.insert(manifest.id.clone());
                list.save(profile_home);
            }
            let name = if manifest.name.is_empty() {
                manifest.id.clone()
            } else {
                manifest.name.clone()
            };
            Ok(ImportedMod {
                id: manifest.id.clone(),
                name,
            })
        },
    )
}

/// Inspects a staged incoming file (`VIEW`/`SEND` intent) and determines whether it is a valid
/// Meridian world, resource pack, shader pack, `.hmod` or compatible content `.smod`, or touch layout JSON.
/// `profile_home` is the profile it would be imported into (to tell a mod that replaces one).
pub fn classify_staged_file(
    path: &Path,
    display_name: &str,
    profile_home: &Path,
) -> Result<StagedFile, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Could not read staged file: {e}"))?;
    if meta.len() > MAX_PACK_BYTES {
        return Err("File is larger than 512 MiB.".into());
    }
    let lower = display_name.trim().to_ascii_lowercase();
    if lower.ends_with(".mcpack") || lower.ends_with(".mcworld") || lower.ends_with(".mcaddon") {
        return Err(
            "Bedrock Edition packs (.mcpack/.mcworld/.mcaddon) are not compatible with Java Edition."
                .into(),
        );
    }
    if lower.ends_with(".hnmod") {
        return Err(ERR_HNMOD.into());
    }
    if lower.ends_with(".jar") {
        return Err(ERR_JAR.into());
    }
    if lower.ends_with(".json") {
        if meta.len() > MAX_TOUCH_LAYOUT_BYTES {
            return Err("Touch layout JSON is larger than 2 MiB.".into());
        }
        let bytes = fs::read(path).map_err(|e| format!("Could not read JSON file: {e}"))?;
        let val: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid JSON touch layout: {e}"))?;
        if !val.is_object() {
            return Err("Touch layout JSON must be an object.".into());
        }
        return Ok(StagedFile {
            kind: crate::ImportKind::TouchLayout,
            display_name: display_name.to_owned(),
            detail: "Touch controls layout".to_owned(),
            replaces: false,
        });
    }

    let file = File::open(path).map_err(|e| format!("Could not open staged file: {e}"))?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("Unsupported file (not a valid ZIP/archive): {e}"))?;

    if lower.ends_with(".mnbundle") {
        let mut has_file = |name| archive.by_name(name).is_ok_and(|entry| !entry.is_dir());
        if !(has_file("build.json") || has_file("manifest.json")) || !has_file("libmeridian.so") {
            return Err("Native build is missing its manifest or libmeridian.so.".into());
        }
        return Ok(StagedFile {
            kind: crate::ImportKind::NativeBundle,
            display_name: display_name.to_owned(),
            detail: "Native mod build".into(),
            replaces: false,
        });
    }

    let mut has_manifest = false;
    let mut has_nested_manifest = false;
    let mut has_legacy_native = false;
    let mut has_sunrise_manifest = false;
    let mut has_world = false;
    let mut has_shader = false;
    let mut has_native_shader = false;
    let mut has_root_mcmeta = false;
    let mut nested_mcmeta_top: Option<String> = None;
    let mut multi_mcmeta_top = false;
    let mut rp_top_folders = std::collections::HashSet::new();
    let mut first_backslash_err: Option<String> = None;

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Could not read ZIP entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid ZIP entry name: {e}"))?
            .into_owned();
        let parts = match validate_zip_path(&name) {
            Ok(parts) => parts,
            Err(err) => {
                if name.contains('\\') {
                    first_backslash_err.get_or_insert(err);
                    validate_resource_pack_zip_path(&name)?
                } else {
                    return Err(err);
                }
            }
        };
        has_native_shader |= native_shader_manifest(&name, entry.is_dir());
        if parts.is_empty() {
            continue;
        }
        if horizon_mod_package::manifest::legacy_path(&name) {
            has_legacy_native = true;
        }
        if !entry.is_dir() && parts.len() == 1 && parts[0] == "sunrise-mod.toml" {
            has_sunrise_manifest = true;
        }
        if !entry.is_dir()
            && parts.len() == 1
            && parts[0] == horizon_mod_package::manifest::MANIFEST
        {
            has_manifest = true;
        } else if !entry.is_dir()
            && parts.len() > 1
            && parts.first().map(String::as_str) != Some("__MACOSX")
            && parts.last().map(String::as_str) == Some(horizon_mod_package::manifest::MANIFEST)
        {
            has_nested_manifest = true;
        }
        // `__MACOSX/level.dat` is Finder's metadata, which `import_world` ignores too.
        if !entry.is_dir()
            && parts.len() <= 2
            && parts.last().map(String::as_str) == Some("level.dat")
            && parts.first().map(String::as_str) != Some("__MACOSX")
        {
            has_world = true;
        }
        if parts.first().map(String::as_str) == Some("shaders")
            || parts.get(1).map(String::as_str) == Some("shaders")
            || (parts.len() == 1 && parts[0] == "horizon-shader.toml")
            || (parts.len() == 2 && parts[1] == "horizon-shader.toml")
        {
            has_shader = true;
        }
        if parts.first().map(String::as_str) != Some("__MACOSX") {
            rp_top_folders.insert(parts[0].clone());
            if !entry.is_dir() && parts.len() == 1 && parts[0] == "pack.mcmeta" {
                has_root_mcmeta = true;
            } else if !entry.is_dir() && parts.len() == 2 && parts[1] == "pack.mcmeta" {
                match nested_mcmeta_top.as_deref() {
                    None => nested_mcmeta_top = Some(parts[0].clone()),
                    Some(existing) if existing == parts[0] => {}
                    Some(_) => multi_mcmeta_top = true,
                }
            }
        }
    }
    drop(archive);

    let has_resource_pack =
        has_root_mcmeta || (!multi_mcmeta_top && nested_mcmeta_top.is_some() && rp_top_folders.len() == 1);
    if let Some(err) = first_backslash_err {
        if has_resource_pack {
            return Ok(StagedFile {
                kind: crate::ImportKind::ResourcePack,
                display_name: display_name.to_owned(),
                detail: String::new(),
                replaces: false,
            });
        }
        return Err(err);
    }

    let is_hshader = lower.ends_with(".hshader");
    if is_hshader && !has_native_shader {
        return Err(ERR_SHADER_MANIFEST.into());
    }
    if lower.ends_with(".smod") && !has_manifest && !has_sunrise_manifest {
        return Err("Archive is missing sunrise-mod.toml.".into());
    }
    if !is_hshader && (has_manifest || has_sunrise_manifest) {
        let manifest = if has_sunrise_manifest {
            let dir = path.parent().ok_or("Invalid staged file path.")?;
            with_prepared_mod(path, display_name, dir, |_, manifest| Ok(manifest.clone()))?
        } else {
            read_hmod_manifest(path, display_name)?
        };
        return Ok(StagedFile {
            kind: crate::ImportKind::Mod,
            display_name: display_name.to_owned(),
            detail: format!("{} {}", manifest.name, manifest.version)
                .trim()
                .to_owned(),
            replaces: profile_home
                .join(horizon_mod_package::mod_list::DIR)
                .join(format!("{}.hmod", manifest.id))
                .exists(),
        });
    }
    if !is_hshader && has_world {
        return Ok(StagedFile {
            kind: crate::ImportKind::World,
            display_name: display_name.to_owned(),
            detail: String::new(),
            replaces: false,
        });
    }
    if has_shader || has_native_shader {
        return Ok(StagedFile {
            kind: crate::ImportKind::ShaderPack,
            display_name: display_name.to_owned(),
            detail: String::new(),
            replaces: false,
        });
    }
    if has_resource_pack {
        return Ok(StagedFile {
            kind: crate::ImportKind::ResourcePack,
            display_name: display_name.to_owned(),
            detail: String::new(),
            replaces: false,
        });
    }
    if has_legacy_native {
        return Err(ERR_HNMOD.into());
    }
    if has_nested_manifest {
        return Err(ERR_NESTED_MANIFEST.into());
    }
    Err(
        "Unsupported archive: expected a Horizon mod (.hmod), compatible Sunrise content mod (.smod), world, resource pack, shader pack, or touch layout."
            .into(),
    )
}

/// Lists what Export World offers: valid world folder names under `<profile_home>/saves/`,
/// newest modified first, then the names of the ZIPs in `backups/` (an upgrade's among them),
/// latest name first.
pub fn list_worlds(profile_home: &Path) -> Vec<String> {
    let saves = profile_home.join("saves");
    let mut worlds: Vec<(SystemTime, String)> = Vec::new();
    for entry in fs::read_dir(&saves).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let level_dat = path.join("level.dat");
        if path.is_dir() && level_dat.is_file() {
            let modified = fs::metadata(&level_dat)
                .and_then(|m| m.modified())
                .or_else(|_| fs::metadata(&path).and_then(|m| m.modified()))
                .unwrap_or(UNIX_EPOCH);
            worlds.push((modified, name));
        }
    }
    worlds.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut names: Vec<String> = worlds.into_iter().map(|(_, name)| name).collect();
    let mut backups: Vec<String> = fs::read_dir(profile_home.join("backups"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|ty| ty.is_file()))
        .filter_map(|entry| Some(entry.file_name().to_str()?.strip_suffix(".zip")?.to_owned()))
        .filter(|name| !name.starts_with('.') && !names.contains(name))
        .collect();
    // A backup's name starts with when it was made.
    backups.sort_by(|a, b| b.cmp(a));
    names.append(&mut backups);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let dir =
            std::env::temp_dir().join(format!("meridian-files-{:016x}", u64::from_ne_bytes(nonce)));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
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
    fn world_backups_are_listed_after_the_worlds_and_export_as_they_are() {
        let root = scratch();
        let profile = root.join("profiles/p");
        let backups = profile.join("backups");
        fs::create_dir_all(&backups).unwrap();
        let name = "2026-12-27_10-00-00_World";
        fs::write(backups.join(format!("{name}.zip")), b"the backup").unwrap();
        fs::write(backups.join("notes.txt"), b"not a backup").unwrap();
        // Without a saves folder too.
        assert_eq!(list_worlds(&profile), [name]);
        let exported = export_world(&root, &profile, name).unwrap();
        assert_eq!(fs::read(exported).unwrap(), b"the backup");

        fs::create_dir_all(profile.join("saves/World")).unwrap();
        fs::write(profile.join("saves/World/level.dat"), b"x").unwrap();
        assert_eq!(list_worlds(&profile), ["World", name]);
        assert!(export_world(&root, &profile, "notes").is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_zip_slip_and_missing_level_dat() {
        let root = scratch();
        let bad_zip = root.join("slip.zip");
        make_zip(&bad_zip, &[("../evil.txt", b"no"), ("level.dat", b"x")]);
        assert!(import_world(&bad_zip, &root, "Evil", MAX_PACK_BYTES).is_err());

        let backslash_zip = root.join("bs.zip");
        make_zip(&backslash_zip, &[("a\\level.dat", b"x")]);
        assert!(import_world(&backslash_zip, &root, "Bs", MAX_PACK_BYTES).is_err());

        let no_level = root.join("empty.zip");
        make_zip(&no_level, &[("readme.txt", b"hello")]);
        assert!(import_world(&no_level, &root, "Empty", MAX_PACK_BYTES).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_world_exports_and_stale_import_staging_are_pruned() {
        let root = scratch();
        let exports = root.join("exports");
        fs::create_dir_all(&exports).unwrap();
        let base = SystemTime::now();
        for (i, name) in [
            "meridian-world-a-1.zip",
            "meridian-world-a-2.zip",
            "meridian-world-a-3.zip",
        ]
        .iter()
        .enumerate()
        {
            let file = File::create(exports.join(name)).unwrap();
            file.set_modified(base + std::time::Duration::from_secs(i as u64))
                .unwrap();
        }
        fs::write(exports.join("meridian-world-a-4.zip.part"), b"half").unwrap();
        fs::write(exports.join("other.txt"), b"mine").unwrap();
        prune_world_exports(&exports, 1);
        let mut left: Vec<_> = fs::read_dir(&exports)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["meridian-world-a-3.zip", "other.txt"]);

        let profile = root.join("profile");
        fs::create_dir_all(profile.join(".import-0123/region")).unwrap();
        // Left in `saves` by an older build: the player may have played it since.
        fs::create_dir_all(profile.join("saves/.import-4567")).unwrap();
        fs::write(profile.join("saves/.import-4567/level.dat"), b"played").unwrap();
        let zip = root.join("w.zip");
        make_zip(&zip, &[("level.dat", b"x")]);
        import_world(&zip, &profile, "W.zip", MAX_PACK_BYTES).unwrap();
        assert!(!profile.join(".import-0123").exists());
        assert!(profile.join("saves/.import-4567/level.dat").is_file());
        // The limit is the caller's: the packed file and what it unpacks to.
        let small = import_world(&zip, &profile, "W.zip", 1).unwrap_err();
        assert!(small.contains("larger than"), "{small}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn world_export_and_import_round_trip() {
        let root = scratch();
        let profile = root.join("profile");
        let world_dir = profile.join("saves/My World");
        fs::create_dir_all(world_dir.join("region")).unwrap();
        fs::write(world_dir.join("level.dat"), b"nbt-bytes").unwrap();
        fs::write(world_dir.join("region/r.0.0.mca"), b"chunk-bytes").unwrap();

        assert_eq!(list_worlds(&profile), vec!["My World".to_string()]);
        assert!(export_world(&root, &profile, "../outside").is_err());
        // A world that came from an export doesn't get the prefix and the time twice.
        assert_eq!(export_name("meridian-world-my-world-1700000000"), "my-world");
        assert_eq!(export_name("My World-2"), "My World-2");

        let exported = export_world(&root, &profile, "My World").unwrap();
        assert!(exported.is_file());
        assert!(
            exported
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("meridian-world-my-world-")
        );

        let profile2 = root.join("profile2");
        let imported = import_world(&exported, &profile2, "Imported World.zip", MAX_PACK_BYTES).unwrap();
        assert_eq!(imported, "imported-world");
        assert_eq!(
            fs::read(profile2.join("saves/imported-world/level.dat")).unwrap(),
            b"nbt-bytes"
        );
        assert_eq!(
            fs::read(profile2.join("saves/imported-world/region/r.0.0.mca")).unwrap(),
            b"chunk-bytes"
        );
        assert_eq!(list_worlds(&profile2), vec!["imported-world".to_string()]);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_later_share_waits_for_its_own_question() {
        let root = scratch();
        assert!(take_shared_file(&root).is_none());
        fs::write(root.join("pending-open.bin"), b"first").unwrap();
        // The activity writes the name beside the file it stages.
        fs::write(root.join("pending-open.bin.name"), b"first.zip").unwrap();
        let (file, name) = take_shared_file(&root).unwrap().unwrap();
        fs::write(root.join("pending-open.bin"), b"second").unwrap();
        fs::write(root.join("pending-open.bin.name"), b"second.zip").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"first");
        assert_eq!(read_staged_name(&name, "x"), "first.zip");
        drop_opened_file(&root);
        assert!(!file.exists() && !name.exists());
        let (file, name) = take_shared_file(&root).unwrap().unwrap();
        assert_eq!(fs::read(file).unwrap(), b"second");
        assert_eq!(read_staged_name(&name, "x"), "second.zip");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn staged_names_are_trimmed_and_capped() {
        let root = scratch();
        let name = root.join("pending-open.name");
        fs::write(&name, format!("  {}  ", "é".repeat(300))).unwrap();
        assert_eq!(
            read_staged_name(&name, "x").chars().count(),
            MAX_DISPLAY_NAME
        );
        fs::write(&name, "  ").unwrap();
        assert_eq!(read_staged_name(&name, "incoming.zip"), "incoming.zip");
        assert_eq!(
            read_staged_name(&root.join("missing"), "incoming.zip"),
            "incoming.zip"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imports_resource_and_shader_packs() {
        let root = scratch();
        let rp = root.join("rp.zip");
        make_zip(&rp, &[("pack.mcmeta", b"{}")]);
        let rp_name = import_resource_pack(&rp, &root, "Faithful 32x.zip").unwrap();
        assert_eq!(rp_name, "faithful-32x.zip");
        assert!(root.join("resourcepacks/faithful-32x.zip").is_file());

        let bad_rp = root.join("bad_rp.zip");
        make_zip(&bad_rp, &[("readme.txt", b"hi")]);
        assert!(import_resource_pack(&bad_rp, &root, "Bad.zip").is_err());

        let sp = root.join("sp.zip");
        make_zip(&sp, &[("shaders/gbuffers_terrain.fsh", b"void main(){}")]);
        let sp_name = import_shader_pack(&sp, &root, "Complementary.zip").unwrap();
        assert_eq!(sp_name, "complementary.zip");
        assert!(root.join("shaderpacks/complementary.zip").is_file());

        let horizon_sp = root.join("hsp.zip");
        make_zip(&horizon_sp, &[("horizon-shader.toml", b"name = 'x'")]);
        let hsp_name = import_shader_pack(&horizon_sp, &root, "Horizon Shader.zip").unwrap();
        assert_eq!(hsp_name, "horizon-shader.zip");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_shader_import_and_classification() {
        let root = scratch();
        let native = root.join("native.zip");
        make_zip(&native, &[("horizon-shaders.toml", b"schema = 1")]);
        for name in ["Proton-1.7.1.HSHADER", "Proton.zip", "Proton"] {
            assert_eq!(
                classify_staged_file(&native, name, &root).unwrap().kind,
                crate::ImportKind::ShaderPack
            );
            let imported = import_shader_pack(&native, &root, name).unwrap();
            assert!(imported.ends_with(".hshader"));
            assert_eq!(
                fs::read(root.join("shaderpacks").join(imported)).unwrap(),
                fs::read(&native).unwrap()
            );
        }

        let classic = root.join("classic.zip");
        make_zip(&classic, &[("shaders/main.fsh", b"void main(){}")]);
        let imported = import_shader_pack(&classic, &root, "Classic.zip").unwrap();
        assert_eq!(imported, "classic.zip");
        assert_eq!(
            fs::read(root.join("shaderpacks").join(imported)).unwrap(),
            fs::read(&classic).unwrap()
        );
        for path in [&classic, &root.join("world.zip")] {
            if path != &classic {
                make_zip(path, &[("level.dat", b"world")]);
            }
            assert!(
                classify_staged_file(path, "bad.hshader", &root)
                    .unwrap_err()
                    .contains(ERR_SHADER_MANIFEST)
            );
            assert!(
                import_shader_pack(path, &root, "bad.hshader")
                    .unwrap_err()
                    .contains(ERR_SHADER_MANIFEST)
            );
        }

        let nested = root.join("nested.zip");
        make_zip(&nested, &[("pack/horizon-shaders.toml", b"schema = 1")]);
        assert!(classify_staged_file(&nested, "nested.hshader", &root).is_err());
        assert!(import_shader_pack(&nested, &root, "nested.hshader").is_err());
        let unsafe_pack = root.join("unsafe.zip");
        make_zip(
            &unsafe_pack,
            &[("horizon-shaders.toml", b"schema = 1"), ("../bad", b"x")],
        );
        assert!(classify_staged_file(&unsafe_pack, "unsafe.hshader", &root).is_err());
        assert!(import_shader_pack(&unsafe_pack, &root, "unsafe.hshader").is_err());
        let mixed_world = root.join("mixed-world.zip");
        make_zip(
            &mixed_world,
            &[
                ("horizon-shaders.toml", b"schema = 1"),
                ("level.dat", b"world"),
            ],
        );
        assert_eq!(
            classify_staged_file(&mixed_world, "mixed.zip", &root)
                .unwrap()
                .kind,
            crate::ImportKind::World
        );
        assert_eq!(
            classify_staged_file(&mixed_world, "mixed.hshader", &root)
                .unwrap()
                .kind,
            crate::ImportKind::ShaderPack
        );
        let mixed_mod = root.join("mixed-mod.zip");
        make_zip(
            &mixed_mod,
            &[
                ("horizon-shaders.toml", b"schema = 1"),
                ("horizon-mod.toml", SAMPLE_WASM_MOD.as_bytes()),
            ],
        );
        assert_eq!(
            classify_staged_file(&mixed_mod, "mixed.zip", &root)
                .unwrap()
                .kind,
            crate::ImportKind::Mod
        );
        assert_eq!(
            classify_staged_file(&mixed_mod, "mixed.hshader", &root)
                .unwrap()
                .kind,
            crate::ImportKind::ShaderPack
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_build_open_with_requires_a_manifest_and_library() {
        let root = scratch();
        let bundle = root.join("incoming.zip");
        make_zip(&bundle, &[("build.json", b"{}")]);
        assert!(classify_staged_file(&bundle, "test.mnbundle", &root).is_err());
        make_zip(
            &bundle,
            &[("build.json", b"{}"), ("libmeridian.so", b"stub")],
        );
        assert_eq!(
            classify_staged_file(&bundle, "test.mnbundle", &root).unwrap().kind,
            crate::ImportKind::NativeBundle
        );
        fs::remove_dir_all(root).unwrap();
    }

    const SAMPLE_WASM_MOD: &str = r#"
id = "demo_mod"
name = "Demo Mod"
version = "1.2.3"
api = "0.2"
capabilities = ["registries"]
"#;

    const SAMPLE_NATIVE_MOD: &str = r#"
id = "native_mod"
name = "Native Mod"
version = "1.0.0"
api = "0.2"
capabilities = ["registries"]

[native]
game = "1.21.4"
horizon = "0123456789abcdef0123456789abcdef01234567"
mixins = "0123456789abcdef0123456789abcdef01234567"
"#;

    #[test]
    fn classifies_staged_files_and_imports_mod() {
        let root = scratch();

        let hmod = root.join("demo.hmod");
        make_zip(&hmod, &[("horizon-mod.toml", SAMPLE_WASM_MOD.as_bytes())]);
        let staged_mod = classify_staged_file(&hmod, "Demo.hmod", &root).unwrap();
        assert_eq!(staged_mod.kind, crate::ImportKind::Mod);
        assert_eq!(staged_mod.detail, "Demo Mod 1.2.3");

        let profile = root.join("profile");
        let imported = import_mod(&hmod, &profile, "Demo.hmod").unwrap();
        assert_eq!(imported.id, "demo_mod");
        assert_eq!(imported.name, "Demo Mod");
        assert!(profile.join("horizon-mods/demo_mod.hmod").is_file());
        let list = horizon_mod_package::mod_list::ModList::load(&profile);
        assert!(list.enabled.contains("demo_mod"));

        let native_hmod = root.join("native.hmod");
        make_zip(
            &native_hmod,
            &[
                ("horizon-mod.toml", SAMPLE_NATIVE_MOD.as_bytes()),
                (
                    "Cargo.toml",
                    b"[package]\nname='native_mod'\nversion='1.0.0'\n",
                ),
                ("src/lib.rs", b"pub fn init() {}"),
            ],
        );
        let staged_native_err = classify_staged_file(&native_hmod, "Native.hmod", &root).unwrap_err();
        assert_eq!(staged_native_err, ERR_NATIVE_UNBUILT);

        let world = root.join("world.zip");
        make_zip(&world, &[("MyWorld/level.dat", b"nbt")]);
        assert_eq!(
            classify_staged_file(&world, "world.zip", &root)
                .unwrap()
                .kind,
            crate::ImportKind::World
        );
        assert!(
            classify_staged_file(&world, "world.smod", &root)
                .unwrap_err()
                .contains("missing sunrise-mod.toml")
        );
        assert!(
            import_mod(&world, &root, "world.smod")
                .unwrap_err()
                .contains("missing sunrise-mod.toml")
        );

        let rp = root.join("rp.zip");
        make_zip(&rp, &[("pack.mcmeta", b"{}")]);
        assert_eq!(
            classify_staged_file(&rp, "rp.zip", &root).unwrap().kind,
            crate::ImportKind::ResourcePack
        );

        let sp = root.join("sp.zip");
        make_zip(&sp, &[("shaders/main.fsh", b"")]);
        assert_eq!(
            classify_staged_file(&sp, "sp.zip", &root).unwrap().kind,
            crate::ImportKind::ShaderPack
        );

        let layout = root.join("controls.json");
        fs::write(&layout, br#"{"version":8}"#).unwrap();
        assert_eq!(
            classify_staged_file(&layout, "controls.json", &root)
                .unwrap()
                .kind,
            crate::ImportKind::TouchLayout
        );

        assert!(classify_staged_file(&rp, "Addon.mcpack", &root).is_err());
        assert!(classify_staged_file(&world, "World.mcworld", &root).is_err());

        let slip = root.join("slip.zip");
        make_zip(&slip, &[("../bad.txt", b"x"), ("pack.mcmeta", b"{}")]);
        assert!(classify_staged_file(&slip, "slip.zip", &root).is_err());

        // Finder's metadata folder is not a world, and an installed mod id is a replacement.
        let finder = root.join("finder.zip");
        make_zip(
            &finder,
            &[("__MACOSX/level.dat", b"x"), ("notes.txt", b"hi")],
        );
        assert!(classify_staged_file(&finder, "finder.zip", &root).is_err());
        assert!(!staged_mod.replaces);
        let replaced = classify_staged_file(&hmod, "Demo.hmod", &profile).unwrap();
        assert!(replaced.replaces);

        // Re-importing keeps the player's choice: a mod they turned off stays off.
        let mut list = horizon_mod_package::mod_list::ModList::load(&profile);
        list.enabled.remove("demo_mod");
        list.save(&profile);
        import_mod(&hmod, &profile, "Demo.hmod").unwrap();
        let list = horizon_mod_package::mod_list::ModList::load(&profile);
        assert!(!list.enabled.contains("demo_mod"));

        let unknown = root.join("unknown.zip");
        make_zip(&unknown, &[("notes.txt", b"hello")]);
        assert!(classify_staged_file(&unknown, "unknown.zip", &root).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn world_named_like_legacy_native_folder_is_still_a_world() {
        let root = scratch();
        for name in ["rust", "native"] {
            let archive = root.join(format!("{name}.zip"));
            make_zip(&archive, &[(&format!("{name}/level.dat"), b"nbt")]);
            assert_eq!(
                classify_staged_file(&archive, "world.zip", &root)
                    .unwrap()
                    .kind,
                crate::ImportKind::World
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_hnmod_native_smod_jar_nested_and_broken_wasm_with_clear_errors() {
        let root = scratch();
        let profile = root.join("profile");

        // .hnmod by extension and by legacy archive entries
        let any_zip = root.join("legacy.bin");
        make_zip(&any_zip, &[("horizon-native.json", b"{}")]);
        for name in ["zoom-2.0.0.hnmod", "Zoom.HNMOD"] {
            let e1 = import_mod(&any_zip, &profile, name).unwrap_err();
            assert!(e1.contains(".hnmod"), "{e1}");
            let e2 = classify_staged_file(&any_zip, name, &profile).unwrap_err();
            assert!(e2.contains(".hnmod"), "{e2}");
        }
        let legacy_named_hmod = root.join("legacy_hmod.bin");
        make_zip(&legacy_named_hmod, &[("rust/src/lib.rs", b"fn x() {}")]);
        let e = import_mod(&legacy_named_hmod, &profile, "legacy.hmod").unwrap_err();
        assert!(e.contains(".hnmod"), "{e}");
        let e = classify_staged_file(&legacy_named_hmod, "legacy.hmod", &profile).unwrap_err();
        assert!(e.contains(".hnmod"), "{e}");

        // Valid-schema [native] .hmod and incomplete/unknown-field [native] .hmod are both rejected cleanly.
        let native_hmod = root.join("native.hmod");
        make_zip(
            &native_hmod,
            &[
                ("horizon-mod.toml", SAMPLE_NATIVE_MOD.as_bytes()),
                (
                    "Cargo.toml",
                    b"[package]\nname='native_mod'\nversion='1.0.0'\n",
                ),
                ("src/lib.rs", b"pub fn init() {}"),
            ],
        );
        let native_err = import_mod(&native_hmod, &profile, "native.hmod").unwrap_err();
        assert_eq!(native_err, ERR_NATIVE_UNBUILT);
        assert!(!profile.join("horizon-mods/native_mod.hmod").exists());

        let old_native = root.join("old_native.hmod");
        make_zip(
            &old_native,
            &[(
                "horizon-mod.toml",
                br#"
id = "old_native"
name = "Old Native"
version = "1.0.0"
api = "0.2"
capabilities = ["registries"]

[native] # comment
game = "26.1"
legacy_field = true
"#,
            )],
        );
        let e = import_mod(&old_native, &profile, "old_native.hmod").unwrap_err();
        assert!(e.contains("native mod package"), "{e}");
        let e = classify_staged_file(&old_native, "old_native.hmod", &profile).unwrap_err();
        assert!(e.contains("native mod package"), "{e}");

        // Malformed Sunrise manifests are rejected for either extension.
        let smod = root.join("mod.smod");
        make_zip(&smod, &[("sunrise-mod.toml", b"id = 'x'")]);
        assert!(
            import_mod(&smod, &profile, "mod.smod")
                .unwrap_err()
                .contains("Sunrise manifest")
        );
        assert!(
            classify_staged_file(&smod, "mod.smod", &profile)
                .unwrap_err()
                .contains("Sunrise manifest")
        );
        assert!(
            import_mod(&smod, &profile, "mod.zip")
                .unwrap_err()
                .contains("Sunrise manifest")
        );
        assert!(
            classify_staged_file(&smod, "mod.zip", &profile)
                .unwrap_err()
                .contains("Sunrise manifest")
        );

        // Java .jar
        assert!(
            import_mod(&smod, &profile, "sodium.jar")
                .unwrap_err()
                .contains(".jar")
        );
        assert!(
            classify_staged_file(&smod, "sodium.jar", &profile)
                .unwrap_err()
                .contains(".jar")
        );

        // Nested horizon-mod.toml
        let nested = root.join("nested.hmod");
        make_zip(
            &nested,
            &[("my_mod/horizon-mod.toml", SAMPLE_WASM_MOD.as_bytes())],
        );
        assert!(
            import_mod(&nested, &profile, "nested.hmod")
                .unwrap_err()
                .contains("root of the archive")
        );
        assert!(
            classify_staged_file(&nested, "nested.hmod", &profile)
                .unwrap_err()
                .contains("root of the archive")
        );

        // Broken [wasm] .hmod (missing mod.wasm)
        let broken_wasm = root.join("broken_wasm.hmod");
        let sha = "0".repeat(128);
        let manifest = format!(
            "id = \"broken_wasm\"\nname = \"Broken\"\nversion = \"1.0.0\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n[wasm]\nsha512 = \"{sha}\"\ntoolchain = \"1.99.1 abc\"\n"
        );
        make_zip(&broken_wasm, &[("horizon-mod.toml", manifest.as_bytes())]);
        let e = import_mod(&broken_wasm, &profile, "broken.hmod").unwrap_err();
        assert!(e.contains("Invalid mod package"), "{e}");
        let e = classify_staged_file(&broken_wasm, "broken.hmod", &profile).unwrap_err();
        assert!(e.contains("Invalid mod package"), "{e}");

        // Valid content .hmod still imports cleanly
        let content_hmod = root.join("content.hmod");
        make_zip(
            &content_hmod,
            &[
                ("horizon-mod.toml", SAMPLE_WASM_MOD.as_bytes()),
                ("assets/demo_mod/lang/en_us.json", b"{}"),
            ],
        );
        let ok = import_mod(&content_hmod, &profile, "content.hmod").unwrap();
        assert_eq!(ok.id, "demo_mod");
        assert_eq!(ok.name, "Demo Mod");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refuses_native_mixin_smod_and_imports_nested_or_backslash_resource_packs() {
        let root = scratch();
        let profile = root.join("profile");

        let native_smod = root.join("viewer.smod");
        make_zip(
            &native_smod,
            &[
                (
                    "sunrise-mod.toml",
                    br#"
id = "viewer_smod"
name = "Viewer Smod"
version = "0.2.2"
capabilities = ["registries"]

[native]
game = "26.3"
sunrise = "0123456789abcdef0123456789abcdef01234567"

[[native.mixin]]
id = "hook"
target = "sunrise_client::ui::draw"
kind = "HEAD"
helper = "src/hook.rs"
"#,
                ),
                (
                    "Cargo.toml",
                    b"[package]\nname='viewer_smod'\nversion='0.2.2'\n[dependencies]\nsunrise-mod-api = '0.2'\n",
                ),
                (
                    "src/lib.rs",
                    b"pub fn init() { let _ = sunrise_core::MARKER; }",
                ),
                (
                    "src/hook.rs",
                    b"pub fn hook() {}",
                ),
                ("data/viewer_smod/sunrise/owned_slots/example.json", b"{}"),
            ],
        );
        let dest = root.join("converted.hmod");
        assert_eq!(
            prepare_mod(&native_smod, "viewer.smod", &dest).unwrap_err(),
            ERR_NATIVE_UNBUILT
        );
        assert!(!dest.exists());

        let staged_err = classify_staged_file(&native_smod, "viewer.smod", &profile).unwrap_err();
        assert_eq!(staged_err, ERR_NATIVE_UNBUILT);

        let import_err = import_mod(&native_smod, &profile, "viewer.smod").unwrap_err();
        assert_eq!(import_err, ERR_NATIVE_UNBUILT);
        assert!(!profile.join("horizon-mods/viewer_smod.hmod").exists());

        // Nested-root and Windows backslash resource pack ZIPs are normalized and unpacked cleanly.
        let nested_rp = root.join("nested-rp.zip");
        make_zip(
            &nested_rp,
            &[
                ("__MACOSX/MyPack/._pack.mcmeta", b"junk"),
                ("MyPack/pack.mcmeta", br#"{"pack":{"pack_format":34,"description":"Nested"}}"#),
                ("MyPack/assets/minecraft/textures/block/stone.png", b"stone"),
            ],
        );
        assert_eq!(
            classify_staged_file(&nested_rp, "NestedPack.zip", &profile)
                .unwrap()
                .kind,
            crate::ImportKind::ResourcePack
        );
        let out_nested = import_resource_pack(&nested_rp, &profile, "NestedPack.zip").unwrap();
        let mut z1 = ZipArchive::new(File::open(profile.join("resourcepacks").join(&out_nested)).unwrap()).unwrap();
        assert!(z1.by_name("pack.mcmeta").is_ok());
        assert!(z1.by_name("assets/minecraft/textures/block/stone.png").is_ok());
        drop(z1);

        let bs_rp = root.join("bs-rp.zip");
        make_zip(
            &bs_rp,
            &[
                ("WinPack\\pack.mcmeta", br#"{"pack":{"pack_format":34,"description":"Win"}}"#),
                ("WinPack\\assets\\minecraft\\optifine\\color.properties", b"lilypad=208030"),
            ],
        );
        assert_eq!(
            classify_staged_file(&bs_rp, "WinPack.zip", &profile)
                .unwrap()
                .kind,
            crate::ImportKind::ResourcePack
        );
        let out_bs = import_resource_pack(&bs_rp, &profile, "WinPack.zip").unwrap();
        let mut z2 = ZipArchive::new(File::open(profile.join("resourcepacks").join(&out_bs)).unwrap()).unwrap();
        assert!(z2.by_name("pack.mcmeta").is_ok());
        assert!(z2.by_name("assets/minecraft/optifine/color.properties").is_ok());
        drop(z2);

        // Multi-folder pack is rejected cleanly.
        let multi_rp = root.join("multi-rp.zip");
        make_zip(
            &multi_rp,
            &[("PackA/pack.mcmeta", b"{}"), ("PackB/readme.txt", b"x")],
        );
        assert!(import_resource_pack(&multi_rp, &profile, "multi.zip").is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn platform_mod_errors_match_target() {
        for windows_msg in [jar_error(true), native_unbuilt_error(true)] {
            assert!(!windows_msg.contains("Android"));
            assert!(!windows_msg.contains("phone"));
        }
        assert!(jar_error(false).contains("Android"));
        assert!(native_unbuilt_error(false).contains("Android"));
        assert_eq!(ERR_JAR, jar_error(cfg!(windows)));
        assert_eq!(ERR_NATIVE_UNBUILT, native_unbuilt_error(cfg!(windows)));
    }
}
