//! Clean-room conversion from Sunrise `.smod` packages (`sunrise-mod.toml`) to Horizon `.hmod`
//! packages (`horizon-mod.toml`).

use std::path::Path;

/// Result of translating a `sunrise-mod.toml` manifest into `horizon-mod.toml`.
#[derive(Clone, Debug)]
pub struct TranslatedManifest {
    pub toml: String,
    pub manifest: crate::Manifest,
    pub is_native: bool,
}

/// Result of converting a `.smod` archive into a validated `.hmod` archive.
#[derive(Clone, Debug)]
pub struct ConvertedMod {
    pub manifest: crate::Manifest,
    pub is_native: bool,
    pub repinned: bool,
}

const SMOD_MANIFEST: &str = "sunrise-mod.toml";

const UNSUPPORTED_KEYS: [&str; 8] = [
    "served_by",
    "builtin",
    "library",
    "runtime",
    "wasm",
    "wasm_memory_mib",
    "jar",
    "inject",
];

#[cfg(not(target_arch = "wasm32"))]
const MAX_UNPACKED_BYTES: u64 = 512 << 20;
#[cfg(not(target_arch = "wasm32"))]
const MAX_ENTRIES: usize = 100_000;

/// Returns `true` if the ZIP archive at `path` has a root `sunrise-mod.toml` and no
/// `horizon-mod.toml`. Returns an error if both manifests are present.
#[cfg(not(target_arch = "wasm32"))]
pub fn is_smod_archive(path: &Path) -> Result<bool, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
    let has_entry = |zip: &mut zip::ZipArchive<std::fs::File>, name: &str| -> Result<bool, String> {
        match zip.by_name(name) {
            Ok(_) => Ok(true),
            Err(zip::result::ZipError::FileNotFound) => Ok(false),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    };
    let has_smod = has_entry(&mut zip, SMOD_MANIFEST)?;
    let has_hmod = has_entry(&mut zip, crate::manifest::MANIFEST)?;
    if has_smod && has_hmod {
        return Err(format!(
            "{}: archive contains both {SMOD_MANIFEST} and {}",
            path.display(),
            crate::manifest::MANIFEST
        ));
    }
    Ok(has_smod)
}

/// Translates `sunrise-mod.toml` text into a validated `horizon-mod.toml` manifest.
pub fn translate_manifest(
    toml_text: &str,
    repin_horizon: Option<&str>,
) -> Result<TranslatedManifest, String> {
    let mut table: toml::Table =
        toml::from_str(toml_text).map_err(|e| format!("{SMOD_MANIFEST}: {e}"))?;

    for key in UNSUPPORTED_KEYS {
        if table.contains_key(key) {
            return Err(format!(
                "{SMOD_MANIFEST}: unsupported field `{key}` in Sunrise mod conversion"
            ));
        }
    }

    table.remove("default_enabled");
    table.remove("legacy_enabled_from");

    if let Some(toml::Value::String(version)) = table.get_mut("version") {
        let split_at = version.find(['-', '+']).unwrap_or(version.len());
        let (core, suffix) = version.split_at(split_at);
        let dots = core.bytes().filter(|&b| b == b'.').count();
        if !core.is_empty() && dots < 2 {
            let pad = if dots == 0 { ".0.0" } else { ".0" };
            *version = format!("{core}{pad}{suffix}");
        }
    }

    table
        .entry("api")
        .or_insert_with(|| toml::Value::String(crate::manifest::API.to_owned()));
    table.entry("capabilities").or_insert_with(|| {
        toml::Value::Array(vec![toml::Value::String("registries".to_owned())])
    });

    if let Some(toml::Value::Table(native)) = table.get_mut("native") {
        if let Some(serves_content) = native.remove("serves_content") {
            match serves_content.as_bool() {
                Some(true) => {
                    return Err(format!(
                        "{SMOD_MANIFEST}: unsupported [native] field `serves_content = true`"
                    ));
                }
                Some(false) => {}
                None => {
                    return Err(format!(
                        "{SMOD_MANIFEST}: invalid [native] field `serves_content` (expected boolean)"
                    ));
                }
            }
        }

        if let Some(sunrise_rev) = native.remove("sunrise") {
            native.entry("horizon").or_insert(sunrise_rev);
        }
        if let Some(sha) = repin_horizon {
            native.insert("horizon".to_owned(), toml::Value::String(sha.to_owned()));
        }
        native
            .entry("mixins")
            .or_insert_with(|| toml::Value::String(crate::mixins_tool::REV.to_owned()));

        if let Some(toml::Value::Array(mixins)) = native.get_mut("mixin") {
            for row in mixins {
                if let Some(row_table) = row.as_table_mut()
                    && let Some(toml::Value::String(target)) = row_table.get_mut("target")
                {
                    *target = normalize_crate_paths(target);
                }
            }
        }

        if let Some(toml::Value::Array(modules)) = native.get_mut("module") {
            for row in modules {
                if let Some(row_table) = row.as_table_mut()
                    && let Some(toml::Value::String(file)) = row_table.get_mut("file")
                {
                    *file = file.replace("crates/sunrise-", "crates/horizon-");
                }
            }
        }
    }

    let toml = toml::to_string(&table).map_err(|e| format!("{SMOD_MANIFEST}: {e}"))?;
    let manifest = crate::Manifest::parse(&toml)?;
    let is_native = manifest.native.is_some();
    Ok(TranslatedManifest {
        toml,
        manifest,
        is_native,
    })
}

/// Normalizes Sunrise SDK crate and path references in a `Cargo.toml`.
pub fn translate_cargo_toml(cargo_text: &str) -> String {
    cargo_text
        .replace("sunrise-mod-api", "horizon-mod-api")
        .replace("sunrise-mod-points", "horizon-mod-points")
        .replace("sunrise-internals", "horizon-internals")
        .replace(".sunrise/sdk/", ".horizon/sdk/")
}

/// Normalizes Sunrise engine crate prefixes in Rust source code.
pub fn translate_rust_source(source: &str) -> String {
    // ponytail: minimal crate-prefix normalization only; any post-fork Sunrise API drift surfaces
    // as a `rustc` compile error rather than silent rewriting.
    normalize_crate_paths(source)
}

fn normalize_crate_paths(text: &str) -> String {
    text.replace("sunrise_client::", "horizon_client::")
        .replace("sunrise_core::", "horizon_core::")
}

/// Error returned when a valid native Sunrise manifest is refused before conversion.
pub const NATIVE_DISABLED_ERROR: &str =
    "native Sunrise mods are disabled unless allow_native is enabled";

/// Converts a Sunrise `.smod` archive at `src_smod` into a validated Horizon `.hmod` archive at
/// `dst_hmod`.
#[cfg(not(target_arch = "wasm32"))]
pub fn convert_smod_to_hmod(
    src_smod: &Path,
    dst_hmod: &Path,
    allow_native: bool,
    repin_horizon: Option<&str>,
) -> Result<ConvertedMod, String> {
    use std::collections::HashSet;
    use std::io::{Read, Write};

    let src_file =
        std::fs::File::open(src_smod).map_err(|e| format!("{}: {e}", src_smod.display()))?;
    let mut zip =
        zip::ZipArchive::new(src_file).map_err(|e| format!("{}: {e}", src_smod.display()))?;

    if zip.len() > MAX_ENTRIES {
        return Err(format!(
            "{}: archive exceeds {MAX_ENTRIES} entries",
            src_smod.display()
        ));
    }

    let mut has_smod = false;
    let mut has_hmod = false;
    let mut declared_total = 0u64;
    let mut file_indices = Vec::new();

    for i in 0..zip.len() {
        let entry = zip
            .by_index_raw(i)
            .map_err(|e| format!("{}: {e}", src_smod.display()))?;
        let name = entry
            .name()
            .map_err(|e| format!("{}: {e}", src_smod.display()))?
            .into_owned();
        let mode = entry.unix_mode().unwrap_or_default();
        if entry.is_symlink() || (mode != 0 && !matches!(mode & 0o170000, 0 | 0o040000 | 0o100000))
        {
            return Err(format!("{name}: symbolic links and special files are not allowed"));
        }
        let bare = name.strip_suffix('/').unwrap_or(&name);
        if bare.starts_with('/')
            || bare.contains('\\')
            || bare.contains(':')
            || bare.split('/').any(|part| part == "..")
        {
            return Err(format!("invalid package path: {name:?}"));
        }
        if let Some(why) = crate::manifest::path_problem(bare) {
            return Err(format!("invalid package path: {name:?}: {why}"));
        }
        declared_total = declared_total
            .checked_add(entry.size())
            .filter(|&total| total <= MAX_UNPACKED_BYTES)
            .ok_or_else(|| {
                format!(
                    "{}: archive exceeds {} MiB unpacked limit",
                    src_smod.display(),
                    MAX_UNPACKED_BYTES >> 20
                )
            })?;
        if entry.is_dir() {
            continue;
        }
        if name == SMOD_MANIFEST {
            has_smod = true;
        } else if name == crate::manifest::MANIFEST {
            has_hmod = true;
        } else {
            file_indices.push((i, name));
        }
    }

    if has_hmod {
        return Err(format!(
            "{}: archive already contains {}",
            src_smod.display(),
            crate::manifest::MANIFEST
        ));
    }
    if !has_smod {
        return Err(format!("{}: missing {SMOD_MANIFEST}", src_smod.display()));
    }

    let mut smod_toml = String::new();
    zip.by_name(SMOD_MANIFEST)
        .map_err(|e| format!("{SMOD_MANIFEST}: {e}"))?
        .take(crate::manifest::MAX_MANIFEST + 1)
        .read_to_string(&mut smod_toml)
        .map_err(|e| format!("{SMOD_MANIFEST}: {e}"))?;
    if smod_toml.len() as u64 > crate::manifest::MAX_MANIFEST {
        return Err(format!(
            "{SMOD_MANIFEST}: exceeds {} MiB",
            crate::manifest::MAX_MANIFEST >> 20
        ));
    }

    let translated = translate_manifest(&smod_toml, repin_horizon)?;
    if !allow_native && translated.is_native {
        return Err(format!(
            "{}: {NATIVE_DISABLED_ERROR}",
            translated.manifest.id
        ));
    }

    if let Some(parent) = dst_hmod.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let tmp_path = tmp_hmod_path(dst_hmod);
    let result = (|| -> Result<ConvertedMod, String> {
        let out_file = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("{}: {e}", tmp_path.display()))?;
        let mut writer = zip::ZipWriter::new(std::io::BufWriter::new(out_file));
        let options = zip::write::SimpleFileOptions::default();
        let zip_err = |e: zip::result::ZipError| e.to_string();

        writer
            .start_file(crate::manifest::MANIFEST, options)
            .map_err(zip_err)?;
        writer
            .write_all(translated.toml.as_bytes())
            .map_err(|e| e.to_string())?;

        let mut actual_total = translated.toml.len() as u64;
        let mut seen_folded = HashSet::new();
        seen_folded.insert(crate::manifest::MANIFEST.to_ascii_lowercase());
        let mut has_content = false;

        for (index, src_name) in file_indices {
            let entry = zip
                .by_index(index)
                .map_err(|e| format!("{src_name}: {e}"))?;
            let remaining = MAX_UNPACKED_BYTES.saturating_sub(actual_total);
            let mut bytes = Vec::new();
            entry
                .take(remaining + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("{src_name}: {e}"))?;
            actual_total = actual_total
                .checked_add(bytes.len() as u64)
                .filter(|&total| total <= MAX_UNPACKED_BYTES)
                .ok_or_else(|| {
                    format!(
                        "{}: archive exceeds {} MiB unpacked limit",
                        src_smod.display(),
                        MAX_UNPACKED_BYTES >> 20
                    )
                })?;

            let (dst_name, transformed) =
                transform_entry(&src_name, bytes, allow_native, &translated)?;
            if !seen_folded.insert(dst_name.to_ascii_lowercase()) {
                return Err(format!("duplicate package path after conversion: {dst_name}"));
            }
            if dst_name.starts_with("assets/") || dst_name.starts_with("data/") {
                has_content = true;
            }
            writer.start_file(&dst_name, options).map_err(zip_err)?;
            writer.write_all(&transformed).map_err(|e| e.to_string())?;
        }

        let buf = writer.finish().map_err(zip_err)?;
        buf.into_inner()
            .map_err(|e| e.into_error().to_string())?
            .sync_all()
            .map_err(|e| format!("{}: {e}", tmp_path.display()))?;

        let package = crate::Package::read(&tmp_path)?;
        if !translated.is_native || has_content {
            crate::Content::read(&tmp_path, &package.manifest)?;
        }

        #[cfg(windows)]
        if dst_hmod.exists() {
            let _ = std::fs::remove_file(dst_hmod);
        }
        std::fs::rename(&tmp_path, dst_hmod)
            .map_err(|e| format!("{}: {e}", dst_hmod.display()))?;

        Ok(ConvertedMod {
            manifest: package.manifest,
            is_native: translated.is_native,
            repinned: translated.is_native && repin_horizon.is_some(),
        })
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
fn tmp_hmod_path(dst_hmod: &Path) -> std::path::PathBuf {
    let file_name = dst_hmod
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("converted.hmod");
    dst_hmod.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()))
}

#[cfg(not(target_arch = "wasm32"))]
fn transform_entry(
    src_name: &str,
    bytes: Vec<u8>,
    allow_native: bool,
    translated: &TranslatedManifest,
) -> Result<(String, Vec<u8>), String> {
    if src_name == "icon.png" || is_root_doc_file(src_name) || src_name.starts_with("assets/") {
        return Ok((src_name.to_owned(), bytes));
    }
    if src_name.starts_with("data/") {
        let dst_name = remap_data_path(src_name, &translated.manifest)?;
        return Ok((dst_name, bytes));
    }
    if allow_native && translated.is_native {
        if src_name == "Cargo.toml" {
            let text =
                String::from_utf8(bytes).map_err(|e| format!("{src_name}: invalid UTF-8: {e}"))?;
            return Ok((
                src_name.to_owned(),
                translate_cargo_toml(&text).into_bytes(),
            ));
        }
        if src_name == "Cargo.lock" {
            return Ok((src_name.to_owned(), bytes));
        }
        if src_name.starts_with("src/")
            && (src_name.ends_with(".rs") || src_name.ends_with(".toml"))
        {
            let text =
                String::from_utf8(bytes).map_err(|e| format!("{src_name}: invalid UTF-8: {e}"))?;
            return Ok((
                src_name.to_owned(),
                translate_rust_source(&text).into_bytes(),
            ));
        }
    }
    Err(format!("{src_name}: unsupported entry in .smod archive"))
}

#[cfg(not(target_arch = "wasm32"))]
fn is_root_doc_file(name: &str) -> bool {
    !name.contains('/')
        && ["LICENSE", "LICENCE", "README", "NOTICE"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

#[cfg(not(target_arch = "wasm32"))]
fn remap_data_path(name: &str, manifest: &crate::Manifest) -> Result<String, String> {
    let mut parts = name.splitn(3, '/');
    let (top, namespace, rest) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );
    if top == "data"
        && manifest.owned_namespaces().any(|owned| owned == namespace)
        && let Some(after_sunrise) = rest.strip_prefix("sunrise/")
    {
        let kind = after_sunrise.split('/').next().unwrap_or("");
        if matches!(kind, "block" | "item" | "menu" | "creative_tab") {
            return Ok(format!("data/{namespace}/horizon/{after_sunrise}"));
        }
        // ponytail: only confirmed registry schemas are mapped; extend when additional schemas are supported.
        return Err(format!(
            "{name}: unsupported Sunrise registry data path `{kind}` (only `block`, `item`, `menu` and `creative_tab` are supported)"
        ));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn translate_manifest_handles_content_defaults_version_padding_and_rejections() {
        let raw = r#"
id = "ruby_blocks"
name = "Ruby Blocks"
version = "1.2"
default_enabled = true
legacy_enabled_from = "0.9"
"#;
        let translated = translate_manifest(raw, None).unwrap();
        assert!(!translated.is_native);
        assert_eq!(translated.manifest.version, "1.2.0");
        assert_eq!(translated.manifest.api, crate::manifest::API);
        assert_eq!(
            translated.manifest.capabilities,
            vec![crate::Capability::Registries]
        );

        let single = translate_manifest("id = 'x'\nname = 'X'\nversion = '2'\n", None).unwrap();
        assert_eq!(single.manifest.version, "2.0.0");

        for unsupported in [
            "served_by = 'server'",
            "builtin = true",
            "library = true",
            "runtime = 'wasm'",
            "[wasm]\nsha512 = 'a'",
            "wasm_memory_mib = 64",
            "[[jar]]\nsha512 = 'a'",
            "[[inject]]\nid = 'a'",
        ] {
            let err = translate_manifest(
                &format!("id = 'x'\nname = 'X'\nversion = '1.0.0'\n{unsupported}\n"),
                None,
            )
            .unwrap_err();
            let field = unsupported
                .split(['=', '[', ']'])
                .find(|s| !s.trim().is_empty())
                .unwrap()
                .trim();
            assert!(err.contains(field), "{err}");
        }
    }

    #[test]
    fn translate_manifest_handles_native_mixins_modules_and_repinning() {
        let rev = "a".repeat(40);
        let repin = "b".repeat(40);
        let raw = format!(
            r#"
id = "example_native"
name = "Example Native"
version = "0.4"
[native]
game = "26.3"
sunrise = "{rev}"
serves_content = false

[[native.mixin]]
id = "hud"
target = "sunrise_client::renderer::draw"
kind = "HEAD"
helper = "src/hud.rs"

[[native.module]]
id = "helper_mod"
file = "crates/sunrise-client/src/lib.rs"
name = "helper_mod"
source = "src/helper_mod.rs"
"#
        );
        let kept = translate_manifest(&raw, None).unwrap();
        assert!(kept.is_native);
        let native = kept.manifest.native.as_ref().unwrap();
        assert_eq!(native.horizon, rev);
        assert_eq!(native.mixins, crate::mixins_tool::REV);
        assert_eq!(native.mixin[0].target, "horizon_client::renderer::draw");
        assert_eq!(native.module[0].file, "crates/horizon-client/src/lib.rs");

        let repinned = translate_manifest(&raw, Some(&repin)).unwrap();
        assert_eq!(repinned.manifest.native.as_ref().unwrap().horizon, repin);

        let err = translate_manifest(
            &raw.replace("serves_content = false", "serves_content = true"),
            None,
        )
        .unwrap_err();
        assert!(err.contains("serves_content"), "{err}");
    }

    #[test]
    fn translate_cargo_and_rust_source_rewrite_sunrise_names() {
        let cargo = r#"
[package]
name = "sample"
version = "0.1.0"
edition = "2024"

[dependencies]
sunrise-mod-api = { path = ".sunrise/sdk/crates/sunrise-mod-api" }
sunrise-mod-points = { path = ".sunrise/sdk/crates/sunrise-mod-points" }
sunrise-internals = { path = ".sunrise/sdk/crates/sunrise-internals" }
"#;
        let out_cargo = translate_cargo_toml(cargo);
        assert!(out_cargo.contains("horizon-mod-api"));
        assert!(out_cargo.contains("horizon-mod-points"));
        assert!(out_cargo.contains("horizon-internals"));
        assert!(out_cargo.contains(".horizon/sdk/"));
        assert!(!out_cargo.contains("sunrise"));

        let src = "use sunrise_client::game::State;\nuse sunrise_core::id::Id;\n";
        let out_src = translate_rust_source(src);
        assert_eq!(
            out_src,
            "use horizon_client::game::State;\nuse horizon_core::id::Id;\n"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn converts_content_smod_and_remaps_registry_paths() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("gem_content.smod");
        let dst = dir.path().join("gem_content.hmod");
        write_zip(
            &src,
            &[
                (
                    "sunrise-mod.toml",
                    b"id = 'gem_content'\nname = 'Gem Content'\nversion = '1.1'\ndefault_enabled = true\n",
                ),
                (
                    "data/gem_content/sunrise/block/ruby_ore.json",
                    br#"{"template":"minecraft:stone"}"#,
                ),
                (
                    "data/gem_content/sunrise/item/ruby.json",
                    br#"{"template":"minecraft:apple"}"#,
                ),
                (
                    "data/gem_content/sunrise/menu/gems.json",
                    br#"{"slots":9,"data_slots":2}"#,
                ),
                (
                    "data/gem_content/sunrise/creative_tab/gems.json",
                    br#"{"title":"Gems","icon":"gem_content:ruby","items":["gem_content:ruby"]}"#,
                ),
                ("README.md", b"# Gem Content\n"),
                ("LICENSE", b"MIT\n"),
            ],
        );

        assert!(is_smod_archive(&src).unwrap());
        let converted = convert_smod_to_hmod(&src, &dst, false, None).unwrap();
        assert!(!converted.is_native);
        assert!(!converted.repinned);
        assert_eq!(converted.manifest.version, "1.1.0");
        assert!(!is_smod_archive(&dst).unwrap());

        let pkg = crate::Package::read(&dst).unwrap();
        let content = crate::Content::read(&dst, &pkg.manifest).unwrap();
        assert_eq!(content.blocks.len(), 1);
        assert_eq!(content.blocks[0].id, "gem_content:ruby_ore");
        assert_eq!(content.items.len(), 1);
        assert_eq!(content.items[0].id, "gem_content:ruby");
        assert_eq!(content.menu_types.len(), 1);
        assert_eq!(content.menu_types[0].id, "gem_content:gems");
        assert_eq!(content.menu_types[0].data_slots, 2);
        assert_eq!(content.creative_tabs.len(), 1);
        assert_eq!(content.creative_tabs[0].id, "gem_content:gems");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn converts_native_mixin_smod_when_allowed_and_refuses_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("native_mix.smod");
        let dst = dir.path().join("native_mix.hmod");
        let rev = "c".repeat(40);
        let repin = "d".repeat(40);
        let manifest = format!(
            r#"
id = "native_mix"
name = "Native Mix"
version = "1"
[native]
game = "26.3"
sunrise = "{rev}"

[[native.mixin]]
id = "tick"
target = "sunrise_client::world::tick"
kind = "HEAD"
helper = "src/tick.rs"
"#
        );
        write_zip(
            &src,
            &[
                ("sunrise-mod.toml", manifest.as_bytes()),
                (
                    "Cargo.toml",
                    b"[package]\nname = 'native_mix'\nversion = '0.1.0'\n[dependencies]\nsunrise-mod-api = { path = '.sunrise/sdk/api' }\n",
                ),
                ("Cargo.lock", b"# lock\n"),
                (
                    "src/lib.rs",
                    b"use sunrise_core::id::Id;\npub fn hooks() {}\n",
                ),
                (
                    "src/tick.rs",
                    b"pub fn tick() { let _ = sunrise_client::game::VERSION; }\n",
                ),
                ("NOTICE.txt", b"Notice\n"),
            ],
        );

        let refused = convert_smod_to_hmod(&src, &dst, false, None).unwrap_err();
        assert!(refused.contains("allow_native"), "{refused}");
        assert!(!dst.exists());

        let converted = convert_smod_to_hmod(&src, &dst, true, Some(&repin)).unwrap();
        assert!(converted.is_native);
        assert!(converted.repinned);
        let native = converted.manifest.native.as_ref().unwrap();
        assert_eq!(native.horizon, repin);
        assert_eq!(native.mixins, crate::mixins_tool::REV);
        assert_eq!(native.mixin[0].target, "horizon_client::world::tick");

        let mut archive = zip::ZipArchive::new(std::fs::File::open(&dst).unwrap()).unwrap();
        let mut cargo = String::new();
        archive
            .by_name("Cargo.toml")
            .unwrap()
            .read_to_string(&mut cargo)
            .unwrap();
        assert!(cargo.contains("horizon-mod-api"));
        assert!(cargo.contains(".horizon/sdk/api"));
        let mut tick = String::new();
        archive
            .by_name("src/tick.rs")
            .unwrap()
            .read_to_string(&mut tick)
            .unwrap();
        assert!(tick.contains("horizon_client::game::VERSION"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn rejects_traversal_unsupported_sunrise_data_and_both_manifests() {
        let dir = tempfile::tempdir().unwrap();
        let bad_path = dir.path().join("bad_path.smod");
        let dst = dir.path().join("out.hmod");
        write_zip(
            &bad_path,
            &[
                (
                    "sunrise-mod.toml",
                    b"id = 'bad'\nname = 'Bad'\nversion = '1.0.0'\n",
                ),
                ("../escape.txt", b"oops"),
            ],
        );
        assert!(convert_smod_to_hmod(&bad_path, &dst, false, None).is_err());

        let bad_kind = dir.path().join("bad_kind.smod");
        write_zip(
            &bad_kind,
            &[
                (
                    "sunrise-mod.toml",
                    b"id = 'bad'\nname = 'Bad'\nversion = '1.0.0'\n",
                ),
                ("data/bad/sunrise/entity_type/foo.json", b"{}"),
            ],
        );
        let err = convert_smod_to_hmod(&bad_kind, &dst, false, None).unwrap_err();
        assert!(err.contains("entity_type"), "{err}");

        let both = dir.path().join("both.smod");
        write_zip(
            &both,
            &[
                (
                    "sunrise-mod.toml",
                    b"id = 'both'\nname = 'Both'\nversion = '1.0.0'\n",
                ),
                (
                    "horizon-mod.toml",
                    b"id = 'both'\nname = 'Both'\nversion = '1.0.0'\napi = '0.2'\ncapabilities = ['registries']\n",
                ),
            ],
        );
        assert!(is_smod_archive(&both).is_err());
        assert!(convert_smod_to_hmod(&both, &dst, false, None).is_err());
    }
}
