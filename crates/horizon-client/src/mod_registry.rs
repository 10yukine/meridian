//! Horizon's mod registry from inside the game (Options > Mods > Browse mods,
//! docs/design/mod-hotload.md): the same `index.json` the launcher reads (the
//! one its verified registry list pins, `index::record`; Meridian's catalogue
//! itself while the launcher writes no such record), the
//! projects this game can install, and installing one exactly as the launcher
//! does (`launcher/src/browser/horizon.rs`, `install_version`): downloaded into
//! `mod-browser/downloads/`, checked against the index (size, SHA-256, the
//! author's signature, the file's own manifest), moved into `horizon-mods/`
//! and recorded in `mod-browser.json`, so the launcher lists, updates and
//! removes it as one of its own.
//!
//! The launcher is a separate workspace, so this is the small part of it the
//! game needs. Everything here blocks: the game runs it on a worker
//! (`game/interface/mod_browser.rs`).
use crate::mod_browser::Listing;
use horizon_client_render::pack_browser::http;
use horizon_mod_package::index::{self, Index, Kind, Project, Trust, Version};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where Meridian's catalogue publishes its index (the launcher's `INDEX_URL`).
pub const INDEX_URL: &str = "https://10yukine.github.io/meridian-mods/index.json";
/// The Minecraft version this game is: the registry's `game`.
pub const GAME: &str = horizon_core::version::VERSION_ID;
/// The registry's pages on the website, `<SITE>/<id>`.
pub const SITE: &str = "https://github.com/10yukine/meridian-mods/blob/main/mods";
/// The last index fetched from [`INDEX_URL`], beside `options.txt`: the launcher keeps its own
/// copy there too.
pub const CACHE: &str = "mod-browser/horizon-index.json";
/// What the launcher's browser installed (`installed::MANIFEST`).
pub const MANIFEST: &str = "mod-browser.json";
/// Where a download waits for its checks.
const DOWNLOADS: &str = "mod-browser/downloads";
/// The game asks the registry by this name.
const AGENT: &str = concat!(
    "meridian/",
    env!("CARGO_PKG_VERSION"),
    " (in-game mod browser)"
);

/// `HORIZON_MOD_INDEX` (a file or an `https://` address, for a test registry),
/// as the launcher reads it; None for Meridian's registry.
pub fn location() -> Option<String> {
    std::env::var("HORIZON_MOD_INDEX")
        .ok()
        .filter(|v| !v.is_empty())
}

/// A local test registry: its files may be `file://` paths.
fn is_local(at: &str) -> bool {
    !at.starts_with("https://")
}

/// The test registry at `at`, else the index the launcher last verified for
/// `home`, else (no record at all) Meridian's catalogue, [`CACHE`]d.
pub fn load_index(home: &Path, at: Option<&str>) -> Result<Index, String> {
    load_index_from(home, at, INDEX_URL)
}

/// [`load_index`] with the catalogue's address given (a test's, which is never the network).
fn load_index_from(home: &Path, at: Option<&str>, catalogue: &str) -> Result<Index, String> {
    match at {
        Some(at) if is_local(at) => Index::parse_local(&fetch_text(at)?),
        Some(at) => Index::parse(&fetch_text(at)?),
        None => match index::record::stored(home)? {
            Some(_) => Index::parse(&index::record::read(home, None)?),
            // ponytail: meridian-launcher doesn't write the v2 record yet; fetch Meridian's
            // catalogue directly like 0.1.6. Upgrade: have meridian-launcher write the record.
            None => catalogue_index(home, catalogue),
        },
    }
}

/// The index at `at`, kept in `home`'s [`CACHE`]; the kept copy when the registry can't be
/// reached.
fn catalogue_index(home: &Path, at: &str) -> Result<Index, String> {
    let parse = |text: &str| match is_local(at) {
        true => Index::parse_local(text),
        false => Index::parse(text),
    };
    let fetched = fetch_text(at).and_then(|text| parse(&text).map(|index| (index, text)));
    let cache = home.join(CACHE);
    match fetched {
        Ok((index, text)) => {
            if let Some(dir) = cache.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(&cache, text);
            Ok(index)
        }
        Err(e) => {
            let kept = fs::read_to_string(&cache).map_err(|_| e.clone())?;
            parse(&kept).map_err(|_| e)
        }
    }
}

fn fetch_text(at: &str) -> Result<String, String> {
    if !at.starts_with("https://") {
        return fs::read_to_string(at).map_err(|e| format!("{at}: {e}"));
    }
    let response = http().get(at)
        .set("User-Agent", AGENT)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("the mod registry answered {code}"),
            ureq::Error::Transport(t) => format!("the mod registry can't be reached: {t}"),
        })?;
    let mut text = String::new();
    response
        .into_reader()
        .take(index::record::MAX_INDEX)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    Ok(text)
}

/// The version of content mod `p` this game installs: the newest for this
/// Minecraft version that wasn't taken down and has no code.
pub fn installable<'a>(index: &Index, p: &'a Project) -> Option<&'a Version> {
    if p.kind != Kind::Mod {
        return None;
    }
    index
        .installable(p, GAME)
        .filter(|v| v.capabilities.known() == [horizon_mod_package::Capability::Registries])
}

/// The registry's projects the browser offers, most downloaded first: content
/// mods this game installs, with the version installed in `home` when there is
/// one.
pub fn listings(index: &Index, home: &Path) -> Vec<Listing> {
    let installed = Installed::load(home).unwrap_or_default();
    let mut out: Vec<Listing> = index
        .projects
        .iter()
        .filter_map(|p| {
            let v = installable(index, p)?;
            Some(Listing {
                id: p.id.clone(),
                name: p.name.clone(),
                summary: p.summary.clone(),
                description: p.description.clone(),
                authors: p.authors.clone(),
                license: p.license.clone(),
                categories: p.categories.clone(),
                tags: p.tags.clone(),
                version: v.version.clone(),
                published: v.published.clone(),
                changelog: v.changelog.clone(),
                downloads: p.downloads,
                page: format!("{SITE}/{}.toml", p.id),
                installed: installed.version_of(home, &p.id),
            })
        })
        .collect();
    out.sort_by(|a, b| b.downloads.cmp(&a.downloads).then(a.name.cmp(&b.name)));
    out
}

/// What [`install`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub id: String,
    pub version: String,
    /// Checked against the author's key, or unsigned (the SHA-256 still pins
    /// the reviewed file).
    pub verified: bool,
}

/// [`install`] by the index the launcher verified for `home` as it is now,
/// read again under the folder's install lock: the launcher may have moved on,
/// or cleared it, since the page was read. A test registry's `index` is used
/// as given. Also returns the index it went by: None when there is none now.
pub fn install_current(
    index: Arc<Index>,
    home: &Path,
    id: &str,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>, String>,
) -> (Result<Done, String>, Option<Arc<Index>>) {
    let _lock = match horizon_mod_package::install_lock::lock_home(home) {
        Ok(lock) => lock,
        Err(e) => {
            let e = format!("cannot lock mod browser in {}: {e}", home.display());
            return (Err(e), Some(index));
        }
    };
    let index = match (location(), index::record::stored(home)) {
        (Some(_), _) => index,
        // ponytail: no record (meridian-launcher writes none yet): the index the page showed
        // (Meridian's catalogue) stands; no second fetch under the lock. Upgrade: with the
        // record written, this arm goes and every install reads the record again.
        (None, Ok(None)) => index,
        (None, _) => match load_index(home, None) {
            Ok(index) => Arc::new(index),
            Err(e) => return (Err(e), None),
        },
    };
    (install(&index, home, id, get), Some(index))
}

/// Whether the game folder `home` is one of the launcher's named Vanilla profiles,
/// `<root>/profiles/<id>`.
fn named_vanilla(home: &Path) -> bool {
    let Ok(home) = home.canonicalize() else {
        return false;
    };
    let (Some(id), Some(profiles)) = (home.file_name().and_then(|n| n.to_str()), home.parent())
    else {
        return false;
    };
    profiles.file_name().is_some_and(|n| n == "profiles")
        && profiles.parent().is_some_and(|root| {
            crate::launcher_backend::launch::stored_named_vanilla(root, id).unwrap_or(false)
        })
}

/// Installs the newest installable version of the registry's content mod `id`
/// into the game folder `home`, as the launcher does: `horizon-mods/<id>.hmod`,
/// recorded in `mod-browser.json`. Turning it on is the caller's
/// (`horizon-mods.txt` belongs to the game's settings). `get` downloads a file
/// of at most `max` bytes (the network, or a test's files).
pub fn install(
    index: &Index,
    home: &Path,
    id: &str,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<Done, String> {
    // A mod added here would stop the profile's next start, with no way to remove it.
    if named_vanilla(home) {
        return Err("Vanilla profiles play without extra mods. Make a Modded profile in Meridian to add this one.".into());
    }
    let p = index
        .project(id)
        .ok_or_else(|| format!("{id} isn't in the mod catalogue"))?;
    let v = installable(index, p)
        .ok_or_else(|| format!("{} has no version this game can install", p.name))?;
    let relative = format!("{}/{id}.hmod", crate::mod_list::DIR);
    let target = home.join(&relative);
    // Share the entire read/modify/write transaction with the launcher's installers.
    let _lock = horizon_mod_package::install_lock::lock_home(home)
        .map_err(|e| format!("cannot lock mod browser in {}: {e}", home.display()))?;
    let mut list = Installed::load(home)?;
    let ours = list.position(id);
    let old_file = ours.and_then(|i| list.entries[i]["file"].as_str().map(str::to_owned));
    // A missing file does not relinquish the launcher's native pin or change its kind.
    if (ours.is_some() && old_file.as_deref() != Some(relative.as_str()))
        || home
            .join(crate::mod_list::NATIVE_DIR)
            .join(format!("{id}.hmod"))
            .exists()
    {
        return Err("code mods are installed and updated in the launcher".into());
    }
    if target.exists() && old_file.as_deref() == Some(relative.as_str()) {
        let package = horizon_mod_package::Package::read(&target)?;
        if package.manifest.native.is_some() || package.manifest.wasm.is_some() {
            return Err("code mods are installed and updated in the launcher".into());
        }
    }
    if let Some(i) = ours
        && list.entries[i]["version"].as_str() == Some(v.version.as_str())
        && target.exists()
    {
        return Ok(Done {
            id: id.to_owned(),
            version: v.version.clone(),
            verified: list.entries[i]["verdict"].as_str() == Some("Verified"),
        });
    }
    // Never over a mod the player put there themselves.
    let theirs = target.exists() && old_file.as_deref() != Some(relative.as_str());
    if theirs || home.join(crate::mod_list::DIR).join(id).is_dir() {
        return Err(format!(
            "a mod with the id {id} is already in {}: move it away first",
            crate::mod_list::DIR
        ));
    }
    if let Some(other) = list.taken_by(&relative, id) {
        return Err(format!("{relative} belongs to {other}: remove it first"));
    }
    let bytes = get(&v.file.url, v.file.size)?;
    let staging = home.join(DOWNLOADS);
    fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let download = staging.join(format!("{id}.hmod.part"));
    fs::write(&download, &bytes).map_err(|e| format!("{}: {e}", download.display()))?;
    let checked = || -> Result<_, String> {
        let trust = index::check_file(index, p, v, &download)?;
        let package = horizon_mod_package::Package::read(&download)?;
        if package.manifest.native.is_some() || package.manifest.wasm.is_some() {
            return Err("code mods are installed and updated in the launcher".into());
        }
        Ok(trust)
    };
    let trust = checked().inspect_err(|_| {
        let _ = fs::remove_file(&download);
    })?;
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::rename(&download, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    let verified = trust == Trust::Verified;
    list.record(serde_json::json!({
        "source": "horizon",
        "project": p.id,
        "slug": p.id,
        "title": p.name,
        "kind": "mod",
        "version": v.version,
        "number": v.version,
        "file": relative,
        "checksum": format!("SHA-256:{}", v.file.sha256),
        "page": format!("{SITE}/{}.toml", p.id),
        "dependency": false,
        "verdict": if verified { "Verified" } else { "Unsigned" },
    }));
    list.save(home)?;
    Ok(Done {
        id: id.to_owned(),
        version: v.version.clone(),
        verified,
    })
}

/// Downloads `url` (at most `max` bytes): `https://` only, or a `file://` path
/// when the index itself is a local test registry.
pub fn download(url: &str, max: u64) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        if !location().is_some_and(|at| is_local(&at)) {
            return Err(format!("{url} is not an https address"));
        }
        return fs::read(path).map_err(|e| format!("{path}: {e}"));
    }
    if !url.starts_with("https://") {
        return Err(format!("{url} is not an https address"));
    }
    let response = http().get(url)
        .set("User-Agent", AGENT)
        .call()
        .map_err(|e| e.to_string())?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(max + 1)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    if body.len() as u64 > max {
        return Err(format!("{url} is larger than the index says"));
    }
    Ok(body)
}

/// `mod-browser.json`, kept as JSON values so the launcher's entries this
/// game doesn't model (Modrinth resource packs, ported Java mods) are written
/// back as they were.
#[derive(Debug, Default)]
struct Installed {
    entries: Vec<serde_json::Value>,
}

impl Installed {
    fn load(home: &Path) -> Result<Self, String> {
        let path = home.join(MANIFEST);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let entries = value["entries"]
            .as_array()
            .ok_or_else(|| format!("{}: entries must be an array", path.display()))?
            .clone();
        Ok(Self { entries })
    }

    fn save(&self, home: &Path) -> Result<(), String> {
        let path = home.join(MANIFEST);
        let part = home.join(format!(".{MANIFEST}.part"));
        let text = serde_json::to_string_pretty(&serde_json::json!({ "entries": self.entries }))
            .map_err(|e| e.to_string())?;
        fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
        fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The registry's entry for project `id`.
    fn position(&self, id: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e["source"] == "horizon" && e["project"] == id)
    }

    /// The title of another entry that owns `file`.
    fn taken_by(&self, file: &str, id: &str) -> Option<String> {
        self.entries
            .iter()
            .find(|e| e["file"] == file && !(e["source"] == "horizon" && e["project"] == id))
            .map(|e| e["title"].as_str().unwrap_or("another mod").to_owned())
    }

    fn record(&mut self, entry: serde_json::Value) {
        let id = entry["project"].clone();
        self.entries
            .retain(|e| !(e["source"] == "horizon" && e["project"] == id));
        self.entries.push(entry);
    }

    /// The version of `id` installed from the registry whose file is still
    /// there; for a `horizon-mods/<id>.hmod` put there another way, its
    /// manifest's version.
    fn version_of(&self, home: &Path, id: &str) -> Option<String> {
        if let Some(e) = self.position(id).map(|i| &self.entries[i])
            && let (Some(version), Some(file)) = (e["version"].as_str(), e["file"].as_str())
            && home.join(file).exists()
        {
            return Some(version.to_owned());
        }
        let path: PathBuf = home.join(crate::mod_list::DIR).join(format!("{id}.hmod"));
        horizon_mod_package::Package::read(&path)
            .ok()
            .filter(|p| p.manifest.id == id)
            .map(|p| p.manifest.version)
    }
}

#[cfg(test)]
mod tests;
