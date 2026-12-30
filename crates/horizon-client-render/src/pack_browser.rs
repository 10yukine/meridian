//! Browsing Modrinth for resource packs from the Select Resource Packs
//! screen, so a pack can be added without leaving the game.
//!
//! The launcher has its own browser (`launcher/src/browser/`), but the
//! launcher is a separate workspace: nothing there is reachable from the
//! game, so this is the small client the screen needs. Search and download
//! both run on a worker thread and report back over a channel; the screen
//! only ever polls.
//!
//! Meridian keeps its own backend here (Modrinth packs and shaders, the pinned
//! mirror, the Meridian catalogue), so the browser is there with nothing
//! registered. A provider registered through `horizon_hooks::pack_browser`
//! replaces it for the pack screen's Add button.
pub use horizon_hooks::pack_browser::{DownloadedPack, Filter, Hit, Provider};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
};

/// Modrinth asks every client to name itself.
const AGENT: &str = concat!(
    "10yukine/meridian/",
    env!("CARGO_PKG_VERSION"),
    " (in-game resource pack browser)"
);
const API: &str = "https://api.modrinth.com/v2";
const MIRROR_GAME: &str = "26.3";
#[cfg(target_os = "android")]
const MERIDIAN_INDEX: &str = "https://10yukine.github.io/meridian-mods/index.json";
const MERIDIAN_ID_PREFIX: &str = "meridian-registry:";

mod installed_icon;
pub use installed_icon::installed_catalogue_icon;

#[cfg(target_os = "android")]
use horizon_mod_package::index::{self as meridian_index, Index as MeridianIndex, Kind as MeridianKind};
#[cfg(target_os = "android")]
use std::sync::{Arc, Mutex};
#[cfg(target_os = "android")]
use std::time::{Duration, Instant};

#[cfg(target_os = "android")]
fn meridian_catalogue(fresh: bool) -> Result<Arc<MeridianIndex>, String> {
    use std::io::Read;
    static CACHE: Mutex<Option<(Instant, Arc<MeridianIndex>)>> = Mutex::new(None);
    const CAP: usize = 2 << 20;
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if !fresh && let Some((at, index)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(300)
    {
        return Ok(index.clone());
    }
    let mut raw = Vec::new();
    http().get(MERIDIAN_INDEX)
        .timeout(Duration::from_secs(8))
        .set("User-Agent", AGENT)
        .call().map_err(|e| e.to_string())?
        .into_reader().take((CAP + 1) as u64)
        .read_to_end(&mut raw).map_err(|e| e.to_string())?;
    if raw.len() > CAP { return Err("Meridian catalogue is too large.".into()); }
    let index = Arc::new(MeridianIndex::parse(std::str::from_utf8(&raw).map_err(|e| e.to_string())?)?);
    *cache = Some((Instant::now(), index.clone()));
    Ok(index)
}

#[cfg(target_os = "android")]
fn meridian_kind_matches(kind: ProjectType, candidate: &MeridianKind) -> bool {
    matches!(
        (kind, candidate),
        (ProjectType::ResourcePack, MeridianKind::ResourcePack)
            | (ProjectType::Shader, MeridianKind::Shader | MeridianKind::ShaderPack)
    )
}

#[cfg(target_os = "android")]
fn meridian_hits(index: &MeridianIndex, kind: ProjectType, game: &str, query: &str) -> Vec<Hit> {
    let query = query.trim().to_lowercase();
    index.projects.iter()
        .filter(|p| meridian_kind_matches(kind, &p.kind))
        .filter(|p| index.installable(p, game).is_some())
        .filter(|p| query.split_whitespace().all(|word| {
            [&p.id, &p.name, &p.summary].into_iter().chain(p.authors.iter()).chain(p.tags.iter())
                .any(|field| field.to_lowercase().contains(word))
        }))
        .map(|p| Hit {
            id: format!("{MERIDIAN_ID_PREFIX}{}", p.id),
            title: p.name.clone(),
            author: p.authors.join(", "),
            description: p.summary.clone(),
            downloads: p.downloads,
            icon_url: p.icon.clone().unwrap_or_default(),
        }).collect()
}

#[cfg(any(test, target_os = "android"))]
fn merge_meridian_hits(mut extra: Vec<Hit>, base: Message) -> Message {
    if extra.is_empty() { return base; }
    if let Message::Results(hits) = base {
        // The mirror answers only when the provider didn't. Its entry stays, so `unreached`
        // says so and the search is retried.
        if hits.iter().any(|hit| hit.id == "horizon-mirror:zenith") {
            extra.retain(|hit| hit.id != "meridian-registry:zenith");
        }
        extra.extend(hits);
    }
    Message::Results(extra)
}

// ponytail: two pinned mirror entries cover outages; expand the catalogue only
// when a maintained, verified pack index is available.
struct MirrorPack {
    id: &'static str,
    kind: ProjectType,
    title: &'static str,
    author: &'static str,
    description: &'static str,
    file: &'static str,
    size: usize,
    sha256: &'static str,
}

static MIRROR_PACKS: [MirrorPack; 2] = [
    MirrorPack {
        id: "horizon-mirror:abelha_skull",
        kind: ProjectType::ResourcePack,
        title: "Abelha skull",
        author: "MoonSkull_tutoriais",
        description: "Replaces the bee model and textures.",
        file: "abelha_skull-1.0.0-fix.zip",
        size: 214429,
        sha256: "eac1312f9a61a91a1d2b9e490793f88877dcede2aa89f444ddc1628ee97bdb77",
    },
    MirrorPack {
        id: "horizon-mirror:zenith",
        kind: ProjectType::Shader,
        title: "Zenith",
        author: "Zenith Contributors",
        description: "PBR shader pack for Horizon with shadows, volumetric light and custom skies.",
        file: "zenith-0.2.0.hshader",
        size: 133259,
        sha256: "25d02d9388c8d6789b8136b08e925da98830cdac89009a18d56a4dd581f27df3",
    },
];

fn search_result(
    result: Result<Vec<Hit>, String>,
    kind: ProjectType,
    query: &str,
    filters: &std::collections::BTreeSet<usize>,
    game: &str,
) -> Message {
    match result {
        Ok(hits) => Message::Results(hits),
        Err(reason) if filters.iter().any(|i| *i < kind.filters().len()) => Message::Failed(reason),
        Err(reason) => {
            let query = query.trim().to_lowercase();
            let hits: Vec<_> = MIRROR_PACKS
                .iter()
                .filter(|pack| {
                    pack.kind == kind
                        && game == MIRROR_GAME
                        && format!("{} {} {}", pack.title, pack.author, pack.description)
                            .to_lowercase()
                            .contains(&query)
                })
                .map(|pack| Hit {
                    id: pack.id.into(),
                    title: format!("{} · Horizon mirror", pack.title),
                    author: pack.author.into(),
                    description: pack.description.into(),
                    downloads: 0,
                    icon_url: String::new(),
                })
                .collect();
            if hits.is_empty() {
                Message::Failed(reason)
            } else {
                Message::Results(hits)
            }
        }
    }
}
/// Hits one search asks for. The list shows them all; Modrinth's own cap is
/// 100.
pub const LIMIT: usize = 20;

/// A downloaded pack is capped: a reply past this is refused rather than read into memory.
pub const MAX_PACK_BYTES: usize = 512 * 1024 * 1024;
/// A project icon is a small image; one past this is not read.
pub const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;

/// Always true in Meridian: the built-in backend needs no registration.
pub fn available() -> bool {
    true
}

/// The sidebar filters of the pack screen's resource pack browser.
pub fn filters() -> &'static [Filter] {
    let built_in: &'static [Filter] = &FILTERS;
    horizon_hooks::pack_browser::engine::provider().map_or(built_in, Provider::filters)
}

/// What the worker sends back.
#[derive(Debug)]
pub enum Message {
    Results(Vec<Hit>),
    /// A project's icon, as the PNG bytes Modrinth served.
    Icon(String, Vec<u8>),
    /// A pack landed in the packs folder under this file name.
    Downloaded(String),
    /// A technical reason in English: the screen shows it inside
    /// `horizon.pack.addFailed`.
    Failed(String),
}

/// The filters the sidebar offers: the label's translation key, and the
/// Modrinth facet it adds. Facets of one group are OR-ed, groups AND-ed, so
/// each group is its own inner list.
pub const FILTERS: [Filter; 6] = [
    Filter {
        label_key: "horizon.pack.filter.realistic",
        group: "categories",
        value: "realistic",
    },
    Filter {
        label_key: "horizon.pack.filter.simplistic",
        group: "categories",
        value: "simplistic",
    },
    Filter {
        label_key: "horizon.pack.filter.vanillaLike",
        group: "categories",
        value: "vanilla-like",
    },
    Filter {
        label_key: "horizon.pack.filter.x16",
        group: "resolutions",
        value: "16x",
    },
    Filter {
        label_key: "horizon.pack.filter.x32",
        group: "resolutions",
        value: "32x",
    },
    Filter {
        label_key: "horizon.pack.filter.x64",
        group: "resolutions",
        value: "64x",
    },
];

/// The kind of Modrinth project being browsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectType {
    ResourcePack,
    Shader,
}

impl ProjectType {
    pub fn filters(self) -> &'static [Filter] {
        match self {
            Self::ResourcePack => &FILTERS,
            Self::Shader => &[],
        }
    }

    fn facet(self) -> &'static str {
        match self {
            Self::ResourcePack => "resourcepack",
            Self::Shader => "shader",
        }
    }
}

/// The search URL for `query` with the chosen filters (indices into
/// the project type's filters). An empty query is Modrinth's
/// own browse (its default ordering).
pub fn search_url(
    project_type: ProjectType,
    query: &str,
    chosen: &std::collections::BTreeSet<usize>,
) -> String {
    search_url_for(project_type, query, chosen, None)
}

/// [`search_url`], listing only projects that name `game` when one is given.
fn search_url_for(
    project_type: ProjectType,
    query: &str,
    chosen: &std::collections::BTreeSet<usize>,
    game: Option<&str>,
) -> String {
    // One inner list per group: within a group Modrinth ORs, between groups
    // it ANDs, so picking 16x and 32x widens rather than excluding both.
    let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
    let filters = project_type.filters();
    for i in chosen.iter().filter(|i| **i < filters.len()) {
        let Filter { group, value, .. } = filters[*i];
        let term = format!("\"{group}:{value}\"");
        match groups.iter_mut().find(|(g, _)| *g == group) {
            Some((_, terms)) => terms.push(term),
            None => groups.push((group, vec![term])),
        }
    }
    let project = project_type.facet();
    let mut facets = format!("[[\"project_type:{project}\"]]");
    if !groups.is_empty() {
        let extra: Vec<String> = groups
            .iter()
            .map(|(_, terms)| format!("[{}]", terms.join(",")))
            .collect();
        facets = format!("[[\"project_type:{project}\"],{}]", extra.join(","));
    }
    if let Some(game) = game {
        facets.insert_str(facets.len() - 1, &format!(",[\"versions:{game}\"]"));
    }
    format!(
        "{API}/search?limit={LIMIT}&index=relevance&facets={}&query={}",
        urlencode(&facets),
        urlencode(query.trim())
    )
}

/// The project `query` names by its slug or id: `#pvc-plus`, `#oKsOeGEg`, as in the launcher's
/// browser (`SourceId::named`). It finds unlisted packs, which a search leaves out.
fn named(query: &str) -> Option<&str> {
    query
        .trim()
        .strip_prefix('#')
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn project_url(name: &str) -> String {
    format!("{API}/project/{}", urlencode(name))
}

/// The versions of `project` that name this game version, newest first as
/// Modrinth returns them.
pub fn versions_url(project: &str, game_version: &str) -> String {
    format!(
        "{API}/project/{}/version?game_versions={}",
        urlencode(project),
        urlencode(&format!("[\"{game_version}\"]"))
    )
}

/// All versions of `project`, newest first, used when no version explicitly lists the
/// current Minecraft release (resource packs remain compatible across nearby releases).
pub fn all_versions_url(project: &str) -> String {
    format!("{API}/project/{}/version", urlencode(project))
}

/// Percent-encoding for a query value: everything but the unreserved set.
fn urlencode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The hits of a `/search` reply. A hit missing the fields the list draws is
/// left out rather than drawn blank.
pub fn parse_search(body: &str) -> Result<Vec<Hit>, String> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let hits = value
        .get("hits")
        .and_then(|h| h.as_array())
        .ok_or("the reply has no hits")?;
    Ok(hits
        .iter()
        .filter_map(|hit| parse_hit(hit, "project_id"))
        .collect())
}

/// What the list draws of a search hit or a project: the two differ in the field of their id,
/// and a project names no author.
fn parse_hit(hit: &serde_json::Value, id: &str) -> Option<Hit> {
    let text = |field: &str| hit.get(field).and_then(|v| v.as_str());
    Some(Hit {
        id: text(id)?.to_owned(),
        title: text("title")?.to_owned(),
        author: text("author").unwrap_or_default().to_owned(),
        description: text("description").unwrap_or_default().to_owned(),
        downloads: hit.get("downloads").and_then(|d| d.as_u64()).unwrap_or(0),
        icon_url: text("icon_url").unwrap_or_default().to_owned(),
    })
}

/// The project of a `/project/{id}` reply, when it is a resource pack.
fn parse_project(body: &str, project_type: ProjectType) -> Result<Vec<Hit>, String> {
    let project: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let pack = project.get("project_type").and_then(|t| t.as_str()) == Some(project_type.facet());
    Ok(pack
        .then(|| parse_hit(&project, "id"))
        .flatten()
        .into_iter()
        .collect())
}

/// The hits for `query`: the one project it names ([`named`]), none when Modrinth has no such
/// project, or a search's.
fn find(
    project_type: ProjectType,
    query: &str,
    chosen: &std::collections::BTreeSet<usize>,
    game: Option<&str>,
    fetch: impl FnOnce(&str) -> Result<Option<String>, String>,
) -> Result<Vec<Hit>, String> {
    match named(query) {
        Some(name) => {
            fetch(&project_url(name))?
                .map_or(Ok(Vec::new()), |body| parse_project(&body, project_type))
        }
        None => {
            let body = fetch(&search_url_for(project_type, query, chosen, game))?.ok_or("Modrinth has no search")?;
            parse_search(&body)
        }
    }
}

fn extract_version_file(version: &serde_json::Value) -> Option<VersionDisplay> {
    let files = version.get("files")?.as_array()?;
    // `primary` marks the pack itself; some versions ship extras beside it.
    let file = files
        .iter()
        .find(|f| f.get("primary").and_then(|p| p.as_bool()) == Some(true))
        .or_else(|| files.first())?;
    let (Some(url), Some(name)) = (
        file.get("url").and_then(|u| u.as_str()),
        file.get("filename").and_then(|n| n.as_str()),
    ) else {
        return None;
    };
    let sha1 = file
        .get("hashes")
        .and_then(|h| h.get("sha1"))
        .and_then(|h| h.as_str())
        .map(str::to_owned);
    let label = version
        .get("version_number")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    Some((url.to_owned(), name.to_owned(), sha1, label))
}

fn version_targets(version: &serde_json::Value, target: &str) -> bool {
    version
        .get("game_versions")
        .and_then(|v| v.as_array())
        .is_some_and(|list| list.iter().any(|g| g.as_str() == Some(target)))
}

fn compatible_fallback_versions(game_version: &str) -> &'static [&'static str] {
    match game_version {
        "26.4.1" => &["26.4", "26.3", "26.2", "26.1", "26.0"],
        "26.4" => &["26.3", "26.2", "26.1", "26.0"],
        _ => &[],
    }
}

/// The primary file of the newest version: its URL, its file name and the
/// SHA-1 the index states for it.
pub fn parse_version_file(body: &str) -> Result<(String, String, Option<String>), String> {
    parse_version_file_preferring(body, &[])
}

fn parse_version_file_preferring(
    body: &str,
    preferred_versions: &[&str],
) -> Result<(String, String, Option<String>), String> {
    parse_version_display(body, preferred_versions)
        .map(|(url, name, checksum, _)| (url, name, checksum))
}

type VersionDisplay = (String, String, Option<String>, Option<String>);

fn parse_version_display(
    body: &str,
    preferred_versions: &[&str],
) -> Result<VersionDisplay, String> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let versions = value.as_array().ok_or("the reply is not a version list")?;
    // Modrinth lists archived versions too; its author withdrew them, so they aren't installed.
    let versions = || {
        versions.iter().filter(|v| {
            v.get("status")
                .and_then(|s| s.as_str())
                .is_none_or(|s| s == "listed")
        })
    };
    for preferred in preferred_versions {
        if let Some(found) = versions()
            .filter(|v| version_targets(v, preferred))
            .find_map(extract_version_file)
        {
            return Ok(found);
        }
    }
    if let Some(found) = versions().find_map(extract_version_file) {
        return Ok(found);
    }
    Err("no version of this pack names this game version".into())
}

/// A file name safe to write into the packs folder: Modrinth's own name with
/// every separator and parent reference taken out, and a `.zip` ending.
/// Without this a reply could name a path outside the folder.
pub fn safe_file_name(name: &str) -> String {
    let mut cleaned = safe_pack_basename(name);
    if !cleaned.to_ascii_lowercase().ends_with(".zip") {
        cleaned.push_str(".zip");
    }
    cleaned
}

// The first-party index already enforces the correct extension for each kind.
fn safe_pack_basename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut cleaned: String = base
        .chars()
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | ' ' | '(' | ')' | '[' | ']' => c,
            _ => '_',
        })
        .collect();
    cleaned = cleaned.trim_matches(['.', ' ']).to_owned();
    if cleaned.is_empty() {
        cleaned = "pack".into();
    }
    // Windows' device names cannot be files, whatever their extension.
    let stem = cleaned.split('.').next().unwrap_or_default().trim_end();
    let device = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
    ) || (stem.len() == 4
        && ["COM", "LPT"]
            .iter()
            .any(|p| stem[..3].eq_ignore_ascii_case(p))
        && stem.as_bytes()[3].is_ascii_digit());
    if device {
        cleaned.insert(0, '_');
    }
    cleaned
}

/// `name` in `dir`, numbered when something of that name is already there, so
/// a download never replaces a pack the player already has. `None` once every
/// number up to 999 is taken.
pub fn free_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    // A surviving sidecar (including unknown files or dangling links) must never
    // block metadata for a new download or be overwritten by it. Pick a fresh pair.
    let missing = |path: &Path| {
        matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    };
    let available = |path: &Path| missing(path) && missing(&display_path(path));
    if available(&path) {
        return Some(path);
    }
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "zip"));
    (2..1000)
        .map(|n| dir.join(format!("{stem} ({n}).{extension}")))
        .find(|candidate| available(candidate))
}

/// The browser's state, owned by the pack screen.
pub struct Browser {
    pub project_type: ProjectType,
    pub query: String,
    pub hits: Vec<Hit>,
    pub selected: Option<usize>,
    pub first_result_row: usize,
    /// Set while a search or a download is in flight.
    pub busy: bool,
    /// Already-translated text, shown in place of the list.
    pub status: Option<String>,
    /// The hit an install is running for.
    pub installing: Option<usize>,
    /// Hits already installed this visit, by index.
    pub installed: std::collections::BTreeSet<usize>,
    include_meridian: bool,
    /// The Minecraft version searches are for: this engine's own unless [`Self::for_game`].
    game: String,
    /// The sidebar filters that are on, as indices into [`FILTERS`].
    pub filters: std::collections::BTreeSet<usize>,
    /// `None` is Meridian's built-in backend.
    provider: Option<&'static dyn Provider>,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser")
            .field("query", &self.query)
            .field("hits", &self.hits.len())
            .field("busy", &self.busy)
            .finish()
    }
}

impl Clone for Browser {
    /// The screen is cloned for drawing; a clone carries the state, not the
    /// worker's channel, and starts its own.
    fn clone(&self) -> Self {
        let (sender, receiver) = channel();
        Self {
            project_type: self.project_type,
            query: self.query.clone(),
            hits: self.hits.clone(),
            selected: self.selected,
            first_result_row: self.first_result_row,
            busy: self.busy,
            status: self.status.clone(),
            installing: self.installing,
            installed: self.installed.clone(),
            filters: self.filters.clone(),
            include_meridian: self.include_meridian,
            provider: self.provider,
            game: self.game.clone(),
            sender,
            receiver,
        }
    }
}

impl Default for Browser {
    fn default() -> Self {
        Self::new()
    }
}

impl Browser {
    pub fn new() -> Self {
        Self::for_project(ProjectType::ResourcePack)
    }

    pub fn for_project(project_type: ProjectType) -> Self {
        let (sender, receiver) = channel();
        Self {
            project_type,
            query: String::new(),
            hits: Vec::new(),
            selected: None,
            first_result_row: 0,
            busy: false,
            status: None,
            installing: None,
            installed: Default::default(),
            filters: Default::default(),
            include_meridian: false,
            provider: None,
            game: horizon_core::VANILLA_VERSION.into(),
            sender,
            receiver,
        }
    }

    /// The resource pack browser behind the pack screen's Add button: the registered provider,
    /// or the built-in backend.
    pub fn open() -> Option<Self> {
        Some(
            horizon_hooks::pack_browser::engine::provider()
                .map_or_else(Self::new, Self::with_provider),
        )
    }

    /// Creates a browser backed by an explicit provider.
    pub fn with_provider(provider: &'static dyn Provider) -> Self {
        let mut browser = Self::new();
        browser.provider = Some(provider);
        browser
    }

    /// The sidebar filters this browser offers.
    pub fn filters(&self) -> &'static [Filter] {
        self.provider
            .map_or_else(|| self.project_type.filters(), Provider::filters)
    }

    /// Discover and Add on Android combine the normal provider and Meridian's reviewed registry.
    pub fn for_launcher_project(project_type: ProjectType) -> Self {
        let mut browser = Self::for_project(project_type);
        browser.include_meridian = cfg!(target_os = "android");
        browser
    }

    /// The launcher's: searches for a profile of another game than its own.
    pub fn for_game(mut self, game: &str) -> Self {
        self.game = game.into();
        self
    }

    pub fn game(&self) -> &str {
        &self.game
    }

    /// Whether the last search didn't reach the provider: it failed, or only the mirror's pinned
    /// packs answered.
    pub fn unreached(&self) -> bool {
        !self.busy
            && (self.status.is_some()
                || self.hits.iter().any(|h| h.id.starts_with("horizon-mirror:")))
    }

    /// Anything the worker has finished since the last call. The caller
    /// refreshes its pack list when a [`Message::Downloaded`] comes back.
    pub fn poll(&mut self) -> Option<Message> {
        let message = self.receiver.try_recv().ok()?;
        let was_busy = self.busy;
        self.busy = false;
        match &message {
            Message::Results(hits) => {
                self.hits = hits.clone();
                self.selected = None;
                self.first_result_row = 0;
                self.installed.clear();
                self.status = None;
            }
            Message::Downloaded(_) => {
                self.status = None;
                if let Some(i) = self.installing.take() {
                    self.installed.insert(i);
                }
            }
            // An icon is the screen's to keep; it does not end a search.
            Message::Icon(..) => self.busy = was_busy,
            Message::Failed(reason) => {
                self.status = Some(reason.clone());
                self.installing = None;
            }
        }
        Some(message)
    }

    /// Searches for the current query on a worker thread.
    pub fn search(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.status = None;
        // A profile of another game than this engine's sees only the packs made for it.
        let other = (self.game != horizon_core::VANILLA_VERSION).then(|| self.game.clone());
        let kind = self.project_type;
        let query = self.query.clone();
        let filters = self.filters.clone();
        let game = self.game.clone();
        #[cfg(target_os = "android")]
        let include_meridian = self.include_meridian;
        let sender = self.sender.clone();
        let provider = self.provider;
        spawn("pack-browser-search", Some(&self.sender), move || {
            if let Some(provider) = provider {
                let message = match provider.search(&query, &filters) {
                    Ok(hits) => Message::Results(hits),
                    Err(reason) => Message::Failed(reason),
                };
                let _ = sender.send(message);
                return;
            }
            let message = search_result(
                find(kind, &query, &filters, other.as_deref(), get_found),
                kind,
                &query,
                &filters,
                &game,
            );
            #[cfg(target_os = "android")]
            let message = if include_meridian && !filters.iter().any(|i| *i < kind.filters().len()) {
                match meridian_catalogue(false) {
                    Ok(index) => merge_meridian_hits(meridian_hits(&index, kind, &game, &query), message),
                    Err(error) => {
                        log::debug!("Horizon: Meridian catalogue did not load: {error}");
                        message
                    }
                }
            } else { message };
            let _ = sender.send(message);
        });
    }

    /// Fetches each hit's icon on one worker, so the list fills in as they
    /// arrive. Icons are small; a hit without one is skipped.
    pub fn fetch_icons(&self) {
        self.fetch_icons_matching(|_| true);
    }

    /// Omit known art before starting a worker, without changing the install/search row list.
    pub fn fetch_icons_matching(&self, needs: impl Fn(&str) -> bool) {
        let wanted: Vec<(String, String)> = self
            .hits
            .iter()
            .filter(|h| !h.icon_url.is_empty() && needs(&h.id))
            .map(|h| (h.id.clone(), h.icon_url.clone()))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let sender = self.sender.clone();
        let provider = self.provider;
        spawn("pack-browser-icons", None, move || {
            for (id, url) in wanted {
                let fetched = provider.map_or_else(
                    || fetch_icon_bytes(&url),
                    |provider| provider.fetch_icon(&url, MAX_ICON_BYTES),
                );
                match fetched {
                    Ok(bytes) => {
                        if sender.send(Message::Icon(id, bytes)).is_err() {
                            return;
                        }
                    }
                    // A missing icon only leaves that row without one.
                    Err(e) => log::debug!("Horizon: pack icon {id} did not load: {e}"),
                }
            }
        });
    }

    /// Downloads the selected pack into `dir` on a worker thread.
    pub fn download(&mut self, index: usize, dir: &Path, game_version: &str) {
        self.download_inner(index, dir, game_version, false);
    }

    /// Keep the title/version for the launcher inventory, regardless of which catalogue opened it.
    pub fn download_for_launcher(&mut self, index: usize, dir: &Path, game_version: &str) {
        self.download_inner(index, dir, game_version, true);
    }

    fn download_inner(&mut self, index: usize, dir: &Path, game_version: &str, keep_display: bool) {
        if self.busy {
            return;
        }
        let Some(hit) = self.hits.get(index) else {
            return;
        };
        self.installing = Some(index);
        self.busy = true;
        self.status = None;
        let mirror = MIRROR_PACKS.iter().find(|pack| pack.id == hit.id);
        let display = keep_display.then(|| (hit.id.clone(), hit.title.clone()));
        let registry_id = keep_display.then(|| hit.id.strip_prefix(MERIDIAN_ID_PREFIX))
            .flatten().map(str::to_owned);
        let project_type = self.project_type;
        let game = game_version.to_owned();
        let compatible = game_version == MIRROR_GAME;
        let project = hit.id.clone();
        let dir = dir.to_path_buf();
        let provider = self.provider;
        let sender = self.sender.clone();
        spawn("pack-browser-download", Some(&self.sender), move || {
            if let Some(provider) = provider {
                let message = match provider.download(&project, &game, MAX_PACK_BYTES) {
                    Ok(pack) => write_pack(&dir, &safe_file_name(&pack.filename), &pack.bytes),
                    Err(reason) => Message::Failed(reason),
                };
                let _ = sender.send(message);
                return;
            }
            let (message, version) = if let Some(id) = registry_id {
                match download_meridian_pack(&id, project_type, &game, &dir) {
                    Ok(found) => found,
                    Err(error) => (Message::Failed(error), None),
                }
            } else { match mirror {
                Some(pack) if compatible => (download_mirror_pack(pack, &dir), None),
                Some(_) => (
                    Message::Failed("this Horizon mirror pack is for game version 26.3".into()),
                    None,
                ),
                None => download_pack(&project, &game, &dir),
            }};
            if let (Message::Downloaded(name), Some((id, title))) = (&message, display) {
                save_installed_display(&dir.join(name), id, title, version);
            }
            let _ = sender.send(message);
        });
    }
}

fn spawn(name: &str, on_fail: Option<&Sender<Message>>, work: impl FnOnce() + Send + 'static) {
    finish_spawn(
        name,
        std::thread::Builder::new().name(name.into()).spawn(work),
        on_fail,
    );
}

fn finish_spawn<T>(name: &str, result: std::io::Result<T>, on_fail: Option<&Sender<Message>>) {
    if let Err(e) = result {
        log::warn!("Horizon: {name} did not start: {e}");
        if let Some(sender) = on_fail {
            let _ = sender.send(Message::Failed(format!("{name} did not start: {e}")));
        }
    }
}

/// Resolves the primary pack file for `project`: prefers `game_version`, and falls back to the
/// project's newest version when Modrinth returns an empty version list for `game_version`.
fn resolve_version_file(
    project: &str,
    game_version: &str,
    mut fetch: impl FnMut(&str) -> Result<String, String>,
) -> Result<VersionDisplay, String> {
    let body = fetch(&versions_url(project, game_version))?;
    match parse_version_display(&body, &[]) {
        Ok(found) => Ok(found),
        Err(err) => {
            let is_empty_or_unmatched_array = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .is_some_and(|v| v.as_array().is_some());
            if is_empty_or_unmatched_array {
                let all_body = fetch(&all_versions_url(project))?;
                parse_version_display(&all_body, compatible_fallback_versions(game_version))
            } else {
                Err(err)
            }
        }
    }
}

/// Fetches the version list, then the pack, and writes it into `dir`.
fn download_pack(project: &str, game_version: &str, dir: &Path) -> (Message, Option<String>) {
    let (url, name, sha1, version) = match resolve_version_file(project, game_version, get_text) {
        Ok(found) => found,
        Err(reason) => return (Message::Failed(reason), None),
    };
    let message = install_pack(dir, &safe_file_name(&name), |partial| {
        let found = get_file(&url, partial, MAX_PACK_BYTES)?;
        match &sha1 {
            Some(expected) if !found.eq_ignore_ascii_case(expected) => Err(format!(
                "the download did not match its checksum ({found} for {expected})"
            )),
            _ => Ok(()),
        }
    });
    (message, version)
}

const DISPLAY_LIMIT: u64 = 4096;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct InstalledDisplay {
    pub project: String,
    pub title: String,
    pub version: Option<String>,
    file_size: u64,
    modified_ms: u64,
}

fn pack_identity(path: &Path) -> Option<(u64, u64)> {
    let info = std::fs::symlink_metadata(path).ok()?;
    if !info.is_file() { return None; }
    let modified = info.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((info.len(), modified.as_millis().try_into().ok()?))
}

pub fn display_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".meridian.json");
    PathBuf::from(name)
}

fn display_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && !matches!(u32::from(*c), 0x202a..=0x202e | 0x2066..=0x2069))
        .take(180).collect::<String>().trim().to_owned()
}

fn save_installed_display(path: &Path, project: String, title: String, version: Option<String>) {
    use std::io::Write;
    let Some((file_size, modified_ms)) = pack_identity(path) else { return; };
    let title = display_text(&title);
    if title.is_empty() { return; }
    let record = InstalledDisplay {
        project: display_text(&project),
        title,
        version: version.map(|v| display_text(&v)).filter(|v| !v.is_empty()),
        file_size,
        modified_ms,
    };
    let Ok(bytes) = serde_json::to_vec(&record) else { return; };
    // A missing or partial sidecar is only a display fallback. Never follow links or
    // overwrite existing files here, and never use the sidecar to launch/install anything.
    if let Ok(mut output) = std::fs::OpenOptions::new().write(true).create_new(true).open(display_path(path)) {
        let _ = output.write_all(&bytes);
    }
}

pub fn read_installed_display(path: &Path) -> Option<InstalledDisplay> {
    read_display(path, false)
}

/// Only a matching record serialized exactly as this app writes it qualifies for
/// cleanup; a hand-edited or foreign JSON file remains untouched.
pub fn is_owned_installed_display(path: &Path) -> bool {
    read_display(path, true).is_some()
}

fn read_display(path: &Path, require_canonical: bool) -> Option<InstalledDisplay> {
    use std::io::Read;
    let sidecar = display_path(path);
    if !std::fs::symlink_metadata(&sidecar).ok()?.is_file() { return None; }
    let mut bytes = Vec::new();
    std::fs::File::open(sidecar).ok()?.take(DISPLAY_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > DISPLAY_LIMIT { return None; }
    let mut display: InstalledDisplay = serde_json::from_slice(&bytes).ok()?;
    if pack_identity(path)? != (display.file_size, display.modified_ms) { return None; }
    display.title = display_text(&display.title);
    display.project = display_text(&display.project);
    display.version = display.version.map(|v| display_text(&v)).filter(|v| !v.is_empty());
    if require_canonical && serde_json::to_vec(&display).ok()? != bytes { return None; }
    (!display.title.is_empty()).then_some(display)
}

#[cfg(test)]
mod installed_display_tests {
    use super::*;

    #[test]
    fn stores_the_selected_version_and_title_beside_the_exact_archive() {
        let directory = tempfile::tempdir().unwrap();
        let installed = directory.path().join("Pack (2).zip");
        std::fs::write(&installed, b"installed").unwrap();
        let listing = r#"[{"version_number":"r5.10.1","files":[{"url":"https://example.test/a.zip","filename":"a.zip","primary":true}]}]"#;
        let (_, _, _, version) = parse_version_display(listing, &[]).unwrap();
        save_installed_display(&installed, "project77".into(), "Complementary Reimagined".into(), version);
        let record = read_installed_display(&installed).unwrap();
        assert_eq!(record.title, "Complementary Reimagined");
        assert_eq!(record.version.as_deref(), Some("r5.10.1"));
        assert_eq!(record.project, "project77");
        assert!(read_installed_display(&directory.path().join("Pack.zip")).is_none());
        std::fs::write(&installed, b"replacement is not the same pack").unwrap();
        assert!(read_installed_display(&installed).is_none());
    }

    #[test]
    fn old_or_foreign_sidecars_do_not_block_display_metadata_on_reinstall() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("Pack.zip");
        std::fs::write(&original, b"archive").unwrap();
        save_installed_display(&original, "original_id".into(), "Original Pack".into(), None);
        assert!(is_owned_installed_display(&original));
        std::fs::remove_file(&original).unwrap();
        let stale = std::fs::read(display_path(&original)).unwrap();
        assert!(!is_owned_installed_display(&original));
        let fresh = free_path(dir.path(), "Pack.zip").unwrap();
        assert_ne!(fresh, original);
        std::fs::write(&fresh, b"new archive").unwrap();
        save_installed_display(&fresh, "fresh_id".into(), "Fresh Pack".into(), Some("2".into()));
        let record = read_installed_display(&fresh).unwrap();
        assert_eq!(record.project, "fresh_id");
        assert_eq!(record.title, "Fresh Pack");
        assert_eq!(record.version.as_deref(), Some("2"));
        assert_eq!(std::fs::read(display_path(&original)).unwrap(), stale);
        // Even a valid record with hand-edited formatting is not app-owned.
        let mut edited = std::fs::read(display_path(&fresh)).unwrap();
        edited.push(b'\n');
        std::fs::write(display_path(&fresh), edited).unwrap();
        assert!(read_installed_display(&fresh).is_some());
        assert!(!is_owned_installed_display(&fresh));
    }

    #[test]
    fn oversized_sidecars_and_plain_local_imports_are_ignored() {
        let directory = tempfile::tempdir().unwrap();
        let imported = directory.path().join("Imported.hshader");
        std::fs::write(&imported, b"pack").unwrap();
        assert!(read_installed_display(&imported).is_none());
        std::fs::write(display_path(&imported), vec![b'x'; DISPLAY_LIMIT as usize + 1]).unwrap();
        assert!(read_installed_display(&imported).is_none());
    }
}

fn mirror_verified(pack: &MirrorPack, body: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    body.len() == pack.size && format!("{:x}", Sha256::digest(body)) == pack.sha256
}

fn download_mirror_pack(pack: &MirrorPack, dir: &Path) -> Message {
    let url = format!("https://dl.playhorizon.dev/mods/files/{}", pack.file);
    let body = match get_bytes(&url, pack.size.min(MAX_PACK_BYTES)) {
        Ok(body) => body,
        Err(reason) => return Message::Failed(reason),
    };
    if !mirror_verified(pack, &body) {
        return Message::Failed(
            "the Horizon mirror download did not match its size or SHA-256".into(),
        );
    }
    // The names are pinned above, never taken from a server response.
    write_pack(dir, pack.file, &body)
}

#[cfg(target_os = "android")]
fn download_meridian_pack(
    id: &str, kind: ProjectType, game: &str, dir: &Path,
) -> Result<(Message, Option<String>), String> {
    // Re-read revocations before installing; a cached search card grants no trust.
    let index = meridian_catalogue(true)?;
    let project = index.project(id).filter(|p| meridian_kind_matches(kind, &p.kind))
        .ok_or("This Meridian project is no longer available.")?;
    let version = index.installable(project, game).ok_or("No compatible Meridian package version.")?;
    let max = usize::try_from(version.file.size).map_err(|_| "Package is too large.")?;
    if version.file.size > meridian_index::MAX_FILE || safe_pack_basename(&version.file.name) != version.file.name {
        return Err("The Meridian package has an invalid filename or size.".into());
    }
    let result = install_pack(dir, &version.file.name, |pending| {
        get_file(&version.file.url, pending, max)?;
        meridian_index::check_file(&index, project, version, pending).map(|_| ())
    });
    Ok((result, Some(version.version.clone())))
}

#[cfg(not(target_os = "android"))]
fn download_meridian_pack(
    _id: &str, _kind: ProjectType, _game: &str, _dir: &Path,
) -> Result<(Message, Option<String>), String> {
    Err("The Android catalogue is not available on this device.".into())
}

fn write_pack(dir: &Path, name: &str, body: &[u8]) -> Message {
    write_checked_pack(dir, name, body, |_| Ok(()))
}

fn write_checked_pack(
    dir: &Path, name: &str, body: &[u8], check: impl FnOnce(&Path) -> Result<(), String>,
) -> Message {
    install_pack(dir, name, |partial| {
        std::fs::write(partial, body).map_err(|e| e.to_string())?;
        check(partial)
    })
}

/// `fill` writes and checks the pack in the file it is given, which then becomes the pack.
fn install_pack(
    dir: &Path, name: &str, fill: impl FnOnce(&Path) -> Result<(), String>,
) -> Message {
    if let Err(e) = std::fs::create_dir_all(dir) {
        return Message::Failed(e.to_string());
    }
    // Serialize path selection and installation across browser workers.
    // ponytail: held while a pack downloads, so a second one waits its turn; reserve the name
    // and download outside the lock if packs should ever download side by side.
    static INSTALL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = INSTALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // A launcher killed mid-download leaves up to `MAX_PACK_BYTES` behind.
    #[cfg(target_os = "android")] // on PC the game may be downloading at the same time
    for old in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if old.path().extension().is_some_and(|e| e == "partial") {
            let _ = std::fs::remove_file(old.path());
        }
    }
    // Written beside the pack and renamed, so a pack list never sees a
    // half-written zip. The name is chosen afterwards: the player may import a
    // pack of this name while it downloads.
    let partial = dir.join(name).with_extension("partial");
    let install = fill(&partial).and_then(|()| {
        let path = free_path(dir, name)
            .ok_or_else(|| format!("{name}: every numbered name is taken"))?;
        std::fs::rename(&partial, &path).map_err(|e| e.to_string())?;
        Ok(path)
    });
    match install {
        Ok(path) => Message::Downloaded(
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| name.to_owned()),
        ),
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Message::Failed(e.to_string())
        }
    }
}


/// Only HTTPS: a reply names the URLs fetched next (icons, files), and a plain
/// `http://` one could point anywhere unencrypted, the player's own network
/// included.
fn https_only(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err(format!("{url} is not an https address"))
    }
}

fn get_text(url: &str) -> Result<String, String> {
    get_found(url)?.ok_or_else(|| format!("{url}: status code 404"))
}

/// The text at `url`, `None` when there is nothing there (404).
fn get_found(url: &str) -> Result<Option<String>, String> {
    match http().get(url)
        .timeout(std::time::Duration::from_secs(15))
        .set("User-Agent", AGENT)
        .call()
    {
        Ok(response) => response.into_string().map(Some).map_err(|e| e.to_string()),
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Shared bounded HTTPS icon fetch for the launcher and the in-game pack browser.
pub fn fetch_icon_bytes(url: &str) -> Result<Vec<u8>, String> {
    get_bytes(url, MAX_ICON_BYTES)
}

fn get_bytes(url: &str, max: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut body = Vec::new();
    open_url(url)?
        .take(max as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    if body.len() > max {
        return Err(format!("{url} is larger than {max} bytes"));
    }
    Ok(body)
}

/// Streams a reply of at most `max` bytes into `path`, so a large pack is never held in memory,
/// and returns its SHA-1 as lowercase hex.
fn get_file(url: &str, path: &Path, max: usize) -> Result<String, String> {
    copy_hashed(open_url(url)?, path, max).map_err(|e| format!("{url}: {e}"))
}

fn copy_hashed(mut from: impl std::io::Read, path: &Path, max: usize) -> Result<String, String> {
    use sha1::{Digest, Sha1};
    use std::io::Write;
    let mut out = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut hash = Sha1::new();
    let mut buffer = vec![0; 1 << 16];
    let mut total = 0;
    loop {
        let n = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        };
        total += n;
        if total > max {
            return Err(format!("larger than {max} bytes"));
        }
        hash.update(&buffer[..n]);
        out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// One agent keeps its connections, so a row of pictures doesn't greet the server for each.
/// Half the connect timeout goes to a server's first address before its next one is tried: with
/// ureq's own 30 s, one dead address of GitHub's four failed every request that has a time limit.
/// A stalled read ends the download (a slow one keeps going), so `installing` is never stuck.
pub fn http() -> ureq::Agent {
    static HTTP: std::sync::Mutex<Option<KeptAgent>> = std::sync::Mutex::new(None);
    let mut kept = HTTP.lock().unwrap_or_else(|e| e.into_inner());
    agent_at(&mut kept, std::time::SystemTime::now())
}

type KeptAgent = (std::time::SystemTime, ureq::Agent);

/// A server closes a connection that has been idle for some minutes, and ureq starts over by itself
/// only on some of the errors that gives. The others failed the request at once, one for each
/// connection it had kept: after a break, a pack said Retry two or three times. So the agent, and
/// what it kept, is replaced this long after it was made. Wall clock: `Instant` stands still while
/// Android sleeps.
const KEEP_CONNECTIONS: std::time::Duration = std::time::Duration::from_secs(10);

fn agent_at(kept: &mut Option<KeptAgent>, now: std::time::SystemTime) -> ureq::Agent {
    if let Some((made, agent)) = kept
        && now.duration_since(*made).is_ok_and(|age| age < KEEP_CONNECTIONS)
    {
        return agent.clone();
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(4))
        .timeout_read(std::time::Duration::from_secs(60))
        .max_idle_connections_per_host(4)
        .build();
    *kept = Some((now, agent.clone()));
    agent
}

fn open_url(url: &str) -> Result<impl std::io::Read, String> {
    https_only(url)?;
    let response = http()
        .get(url)
        .set("User-Agent", AGENT)
        .call()
        .map_err(|e| e.to_string())?;
    Ok(response.into_reader())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each answer names the connection it came over.
    #[test]
    fn kept_connections_are_replaced_after_a_while() {
        use std::io::{BufRead, Write};
        use std::time::{Duration, SystemTime};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (number, stream) in listener.incoming().enumerate() {
                std::thread::spawn(move || {
                    let mut stream = stream.unwrap();
                    let mut lines = std::io::BufReader::new(stream.try_clone().unwrap()).lines();
                    while let Some(Ok(line)) = lines.next() {
                        if line.is_empty() {
                            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n{number}").unwrap();
                        }
                    }
                });
            }
        });
        let (mut kept, start) = (None, SystemTime::now());
        let mut ask = |now| agent_at(&mut kept, now).get(&url).call().unwrap().into_string().unwrap();
        assert_eq!(ask(start), "0");
        assert_eq!(ask(start + KEEP_CONNECTIONS - Duration::from_millis(1)), "0", "a burst shares one");
        assert_eq!(ask(start + KEEP_CONNECTIONS), "1", "an old one is not trusted");
        assert_eq!(ask(start), "2", "nor is one from a clock that was set back");
    }

    #[test]
    fn mirror_fallback_only_on_failure_and_respects_query_and_filters() {
        let none = Default::default();
        assert!(
            matches!(search_result(Ok(vec![]), ProjectType::Shader, "", &none, MIRROR_GAME), Message::Results(hits) if hits.is_empty())
        );
        assert!(
            matches!(search_result(Err("offline".into()), ProjectType::Shader, "zEnItH", &none, MIRROR_GAME), Message::Results(hits) if hits.len() == 1 && hits[0].id == "horizon-mirror:zenith" && hits[0].title.contains("Horizon mirror"))
        );
        assert!(
            matches!(search_result(Err("offline".into()), ProjectType::ResourcePack, "missing", &none, MIRROR_GAME), Message::Failed(reason) if reason == "offline")
        );
        assert!(matches!(
            search_result(
                Err("offline".into()),
                ProjectType::ResourcePack,
                "",
                &[0].into_iter().collect(),
                MIRROR_GAME
            ),
            Message::Failed(_)
        ));
        assert!(
            matches!(search_result(Err("offline".into()), ProjectType::ResourcePack, "abelha", &none, MIRROR_GAME), Message::Results(hits) if hits.len() == 1)
        );
        // The mirror's packs are for one game: another's search shows the failure.
        assert!(matches!(
            search_result(Err("offline".into()), ProjectType::Shader, "zenith", &none, "99.1"),
            Message::Failed(reason) if reason == "offline"
        ));
    }

    #[test]
    fn first_party_pack_filenames_retain_their_index_extension() {
        assert_eq!(safe_pack_basename("zenith-1.0.hshader"), "zenith-1.0.hshader");
        assert_eq!(safe_pack_basename("tested-pack.zip"), "tested-pack.zip");
        assert_ne!(safe_pack_basename("../tested-pack.zip"), "../tested-pack.zip");
        assert_ne!(safe_pack_basename("NUL.hshader"), "NUL.hshader");
        assert_eq!(safe_file_name("external"), "external.zip");
    }

    #[test]
    fn checked_install_leaves_existing_pack_alone_on_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("test.hshader");
        std::fs::write(&existing, b"installed").unwrap();
        let result = write_checked_pack(dir.path(), "test.hshader", b"new copy", |pending| {
            assert_eq!(std::fs::read(pending).unwrap(), b"new copy");
            assert!(!dir.path().join("test (2).hshader").exists());
            Err("bad archive".into())
        });
        assert!(matches!(result, Message::Failed(reason) if reason == "bad archive"));
        assert_eq!(std::fs::read(&existing).unwrap(), b"installed");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        let result = write_checked_pack(dir.path(), "test.hshader", b"good copy", |_| Ok(()));
        assert!(matches!(result, Message::Downloaded(name) if name == "test (2).hshader"));
        assert_eq!(std::fs::read(dir.path().join("test (2).hshader")).unwrap(), b"good copy");
        assert_eq!(std::fs::read(&existing).unwrap(), b"installed");
    }

    #[test]
    fn mirror_requires_exact_size_and_sha256_and_preserves_shader_extension() {
        let pack = MirrorPack {
            id: "test",
            kind: ProjectType::Shader,
            title: "",
            author: "",
            description: "",
            file: "test.hshader",
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        assert!(mirror_verified(&pack, b"abc"));
        assert!(!mirror_verified(&pack, b"abd"));
        assert!(!mirror_verified(&pack, b"abcd"));
        assert_eq!(safe_file_name(pack.file), "test.hshader.zip");
        let dir = tempfile::tempdir().unwrap();
        assert!(
            matches!(write_pack(dir.path(), pack.file, b"abc"), Message::Downloaded(name) if name == "test.hshader")
        );
        assert_eq!(
            std::fs::read(dir.path().join("test.hshader")).unwrap(),
            b"abc"
        );
    }

    #[test]
    fn a_streamed_download_is_written_hashed_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pack");
        // Past one read buffer.
        let body = b"a".repeat(100_000);
        assert_eq!(
            copy_hashed(&body[..], &path, body.len()).unwrap(),
            "c4d4b30851182fc4eb8675494d42fd7f17e29c93"
        );
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert!(copy_hashed(&body[..], &path, body.len() - 1).is_err());
    }

    #[test]
    fn a_failed_or_mirror_only_search_is_searched_again() {
        let mut browser = Browser::for_launcher_project(ProjectType::Shader);
        assert!(!browser.unreached());
        browser.status = Some("offline".into());
        assert!(browser.unreached());
        browser.status = None;
        browser.hits.push(Hit {
            id: "horizon-mirror:zenith".into(),
            title: String::new(),
            author: String::new(),
            description: String::new(),
            downloads: 0,
            icon_url: String::new(),
        });
        assert!(browser.unreached());
    }

    #[test]
    fn search_asks_only_for_resource_packs() {
        let none = std::collections::BTreeSet::new();
        let other = search_url_for(ProjectType::ResourcePack, "blue", &none, Some("99.1"));
        assert!(other.contains("%2C%5B%22versions%3A99.1%22%5D%5D&"), "{other}");
        let url = search_url(ProjectType::ResourcePack, "blue", &none);
        assert!(url.starts_with("https://api.modrinth.com/v2/search?"));
        assert!(url.contains("project_type%3Aresourcepack"));
        assert!(url.ends_with("query=blue"));
        // A query with its own separators cannot add parameters.
        assert!(search_url(ProjectType::ResourcePack, "a&b=c", &none).ends_with("query=a%26b%3Dc"));
    }

    #[test]
    fn shader_search_uses_shader_facet_and_no_resource_filters() {
        let chosen = [0, 3].into_iter().collect();
        let url = search_url(ProjectType::Shader, " blue & gold ", &chosen);
        assert!(url.contains(&urlencode(r#"[["project_type:shader"]]"#)));
        assert!(url.ends_with("query=blue%20%26%20gold"));
        assert!(ProjectType::Shader.filters().is_empty());
    }

    #[test]
    fn filters_of_one_group_widen_and_groups_narrow() {
        let chosen = |v: &[usize]| v.iter().copied().collect();
        // Two resolutions are one group: Modrinth ORs inside a list.
        let both: std::collections::BTreeSet<usize> = chosen(&[3, 4]);
        let url = search_url(ProjectType::ResourcePack, "", &both);
        assert!(url.contains(&urlencode(
            r#"[["project_type:resourcepack"],["resolutions:16x","resolutions:32x"]]"#
        )));
        // A category and a resolution are separate lists, so they AND.
        let mixed: std::collections::BTreeSet<usize> = chosen(&[0, 3]);
        let url = search_url(ProjectType::ResourcePack, "", &mixed);
        assert!(url.contains(&urlencode(
            r#"[["project_type:resourcepack"],["categories:realistic"],["resolutions:16x"]]"#
        )));
        // Out-of-range indices are ignored rather than panicking.
        let silly: std::collections::BTreeSet<usize> = chosen(&[99]);
        assert!(
            search_url(ProjectType::ResourcePack, "", &silly)
                .contains(&urlencode(r#"[["project_type:resourcepack"]]"#))
        );
    }

    #[test]
    fn versions_are_asked_for_this_game_version() {
        let url = versions_url("abc", "26.3");
        assert_eq!(
            url,
            "https://api.modrinth.com/v2/project/abc/version?game_versions=%5B%2226.3%22%5D"
        );
    }

    #[test]
    fn a_hash_asks_for_one_project() {
        let none = std::collections::BTreeSet::new();
        let pack = r#"{"id":"oKsOeGEg","slug":"pvc-plus","project_type":"resourcepack",
            "status":"unlisted","title":"PVC+","description":"d","downloads":123}"#;
        for (query, name) in [("#pvc-plus", "pvc-plus"), (" # oKsOeGEg ", "oKsOeGEg")] {
            let hits = find(ProjectType::ResourcePack, query, &none, None, |url| {
                assert_eq!(url, format!("https://api.modrinth.com/v2/project/{name}"));
                Ok(Some(pack.into()))
            });
            assert_eq!(hits.unwrap()[0].id, "oKsOeGEg");
        }
        // The name can't leave its place in the path.
        let _ = find(ProjectType::ResourcePack, "#../search?a", &none, None, |url| {
            assert!(url.ends_with("/project/..%2Fsearch%3Fa"), "{url}");
            Ok(None)
        });
        // Not a resource pack, or nothing there: no hits. Any other failure is one.
        let a_mod = pack.replace("resourcepack", "mod");
        assert_eq!(find(ProjectType::ResourcePack, "#x", &none, None, |_| Ok(Some(a_mod))), Ok(Vec::new()));
        assert_eq!(find(ProjectType::ResourcePack, "#x", &none, None, |_| Ok(None)), Ok(Vec::new()));
        assert!(find(ProjectType::ResourcePack, "#x", &none, None, |_| Err("status code 429".into())).is_err());
        // `#` alone is a search.
        for query in ["#", " # ", "pvc-plus"] {
            let hits = find(ProjectType::ResourcePack, query, &none, None, |url| {
                assert!(url.contains("/search?"), "{url}");
                Ok(Some(r#"{"hits":[]}"#.into()))
            });
            assert_eq!(hits, Ok(Vec::new()));
        }
    }

    #[test]
    fn search_hits_are_read_and_incomplete_ones_left_out() {
        let body = r#"{"hits":[
            {"project_id":"aa","title":"Blue","author":"someone","description":"d","downloads":12},
            {"title":"no id"},
            {"project_id":"bb","title":"Bare"}
        ]}"#;
        let hits = parse_search(body).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "aa");
        assert_eq!(hits[0].downloads, 12);
        // The fields the list can do without default rather than drop the hit.
        assert_eq!(hits[1].id, "bb");
        assert_eq!(hits[1].author, "");
        assert_eq!(hits[1].downloads, 0);
        assert!(parse_search("not json").is_err());
        assert!(parse_search(r#"{"total":0}"#).is_err());
    }

    #[test]
    fn the_primary_file_of_the_newest_version_wins() {
        let body = r#"[
            {"files":[
                {"url":"https://e/x.txt","filename":"x.txt","primary":false},
                {"url":"https://e/p.zip","filename":"p.zip","primary":true,
                 "hashes":{"sha1":"abc"}}
            ]},
            {"files":[{"url":"https://e/old.zip","filename":"old.zip","primary":true}]}
        ]"#;
        let (url, name, sha1) = parse_version_file(body).unwrap();
        assert_eq!((url.as_str(), name.as_str()), ("https://e/p.zip", "p.zip"));
        assert_eq!(sha1.as_deref(), Some("abc"));
        // No file marked primary: the first one stands in.
        let single = r#"[{"files":[{"url":"https://e/a.zip","filename":"a.zip"}]}]"#;
        assert_eq!(parse_version_file(single).unwrap().1, "a.zip");
        assert!(parse_version_file("[]").is_err());
    }

    #[test]
    fn a_served_name_cannot_leave_the_packs_folder() {
        assert_eq!(safe_file_name("../../evil.zip"), "evil.zip");
        assert_eq!(safe_file_name("a/b/c.zip"), "c.zip");
        assert_eq!(safe_file_name(r"a\b\c.zip"), "c.zip");
        assert_eq!(safe_file_name("pack"), "pack.zip");
        assert_eq!(safe_file_name(""), "pack.zip");
        assert_eq!(safe_file_name("..."), "pack.zip");
        assert_eq!(safe_file_name("Nice Pack (v2).zip"), "Nice Pack (v2).zip");
        // Keeps its ending whatever its case, rather than gaining a second one.
        assert_eq!(safe_file_name("Pack.ZIP"), "Pack.ZIP");
        // Windows' device names get a prefix; a longer stem keeps its name.
        assert_eq!(safe_file_name("CON"), "_CON.zip");
        assert_eq!(safe_file_name("aux.zip"), "_aux.zip");
        assert_eq!(safe_file_name("com1.tar.zip"), "_com1.tar.zip");
        assert_eq!(safe_file_name("console.zip"), "console.zip");
        assert_eq!(safe_file_name("COM10.zip"), "COM10.zip");
    }

    #[test]
    fn a_mirror_answer_beside_meridians_is_kept_so_the_search_is_retried() {
        let hit = |id: &str| Hit {
            id: id.into(),
            title: String::new(),
            author: String::new(),
            description: String::new(),
            downloads: 0,
            icon_url: String::new(),
        };
        let merged = merge_meridian_hits(
            vec![hit("meridian-registry:zenith")],
            Message::Results(vec![hit("horizon-mirror:zenith")]),
        );
        let Message::Results(hits) = merged else { panic!("not results") };
        assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["horizon-mirror:zenith"]);
    }

    #[test]
    fn a_download_never_replaces_a_pack_already_there() {
        let dir = std::env::temp_dir().join(format!("horizon-browser-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("p.zip"));
        let _ = std::fs::remove_file(dir.join("p (2).zip"));
        let _ = std::fs::remove_file(dir.join("q.zip"));
        let _ = std::fs::remove_file(dir.join("q (2).zip"));
        assert_eq!(free_path(&dir, "p.zip"), Some(dir.join("p.zip")));
        std::fs::write(dir.join("p.zip"), b"x").unwrap();
        assert_eq!(free_path(&dir, "p.zip"), Some(dir.join("p (2).zip")));
        std::fs::write(dir.join("p (2).zip"), b"x").unwrap();
        assert_eq!(free_path(&dir, "p.zip"), Some(dir.join("p (3).zip")));
        // A pack imported under the same name while one downloads is kept.
        let done = install_pack(&dir, "q.zip", |partial| {
            std::fs::write(dir.join("q.zip"), b"imported").unwrap();
            std::fs::write(partial, b"downloaded").map_err(|e| e.to_string())
        });
        assert!(matches!(done, Message::Downloaded(name) if name == "q (2).zip"));
        assert_eq!(std::fs::read(dir.join("q.zip")).unwrap(), b"imported");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn worker_spawn_failure_sends_failed_and_clears_busy_and_installing() {
        let mut browser = Browser::new();
        browser.busy = true;
        browser.installing = Some(0);
        finish_spawn::<()>(
            "pack-browser-download",
            Err(std::io::Error::other("thread limit")),
            Some(&browser.sender),
        );
        let msg = browser.poll();
        assert!(
            matches!(msg, Some(Message::Failed(ref reason)) if reason.contains("thread limit"))
        );
        assert!(!browser.busy);
        assert!(browser.installing.is_none());
        assert!(browser.status.is_some());
    }

    #[test]
    fn an_archived_version_is_passed_over() {
        let version = |name: &str, status: &str| {
            serde_json::json!({"status": status, "game_versions": ["26.3"],
                "files": [{"url": format!("https://cdn.modrinth.com/{name}"), "filename": name}]})
        };
        let old = version("old.zip", "listed");
        let body = serde_json::json!([version("new.zip", "archived"), old]).to_string();
        for preferred in [&[][..], &["26.3"][..]] {
            let found = parse_version_file_preferring(&body, preferred).unwrap();
            assert_eq!(found.1, "old.zip", "{preferred:?}");
        }
        let body = serde_json::json!([version("new.zip", "archived")]).to_string();
        assert!(parse_version_file(&body).is_err());
    }

    #[test]
    fn resolve_version_file_prefers_exact_game_version_without_fallback() {
        let mut calls = Vec::new();
        let res = resolve_version_file("abc", "26.4", |url| {
            calls.push(url.to_owned());
            Ok(r#"[{"files":[{"url":"https://e/exact.zip","filename":"exact.zip","primary":true}]}]"#.into())
        })
        .unwrap();
        assert_eq!(res.0, "https://e/exact.zip");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0], versions_url("abc", "26.4"));
    }

    #[test]
    fn resolve_version_file_falls_back_to_newest_version_when_game_version_is_empty() {
        let mut calls = Vec::new();
        let res = resolve_version_file("abc", "26.4", |url| {
            calls.push(url.to_owned());
            if url == versions_url("abc", "26.4") {
                Ok("[]".into())
            } else {
                Ok(r#"[{"files":[{"url":"https://e/263.zip","filename":"263.zip","primary":true}]}]"#.into())
            }
        })
        .unwrap();
        assert_eq!(res.0, "https://e/263.zip");
        assert_eq!(
            calls,
            vec![versions_url("abc", "26.4"), all_versions_url("abc")]
        );
    }

    #[test]
    fn resolve_version_file_does_not_mask_fetch_errors() {
        let mut calls = 0;
        let err = resolve_version_file("abc", "26.4", |_| {
            calls += 1;
            Err("HTTP 503".into())
        })
        .unwrap_err();
        assert_eq!(err, "HTTP 503");
        assert_eq!(calls, 1);
    }

    #[test]
    fn resolve_version_file_fallback_prefers_compatible_26_3_over_newer_unmatched_target() {
        let res = resolve_version_file("abc", "26.4", |url| {
            if url == versions_url("abc", "26.4") {
                Ok("[]".into())
            } else {
                Ok(r#"[
                    {"game_versions":["26.5"],"files":[{"url":"https://e/265.zip","filename":"265.zip","primary":true}]},
                    {"game_versions":["1.21.1"],"files":[{"url":"https://e/1211.zip","filename":"1211.zip","primary":true}]},
                    {"game_versions":["26.3"],"files":[{"url":"https://e/263.zip","filename":"263.zip","primary":true}]}
                ]"#.into())
            }
        })
        .unwrap();
        assert_eq!(res.0, "https://e/263.zip");
    }
}
