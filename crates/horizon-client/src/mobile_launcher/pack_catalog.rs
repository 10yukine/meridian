use super::*;
use super::pack_kind::PackKind;
use horizon_client_render::pack_browser::{Browser, Message, ProjectType};

use crate::launcher_backend::{ProfileMod, profile_art::{self, Art}};
use horizon_client_render::pack_browser::{Hit, fetch_icon_bytes};
use std::{collections::VecDeque, sync::mpsc};

/// Provider type + stable ID is the identity, never a title, profile or result index.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ArtKey {
    Pack(ProjectType, String),
    RegistryMod(String),
}

const ART_LIMIT: usize = 128;
const WORKERS: usize = 4;
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(15);

/// A fetched picture ready to paint. The workers call it: a picture can be 2 MiB, too slow to
/// decode, scale and hash on the UI thread.
fn decode_art(bytes: &[u8]) -> Result<Art, String> {
    let mut art = profile_art::decode(bytes)?;
    // All painters sample at most 128px. Reject empty pixels; retain at most 8 MiB.
    if art.width > 128 {
        art.rgba = art.pixels_at(128).into_owned();
        art.width = 128;
        art.height = 128;
    }
    if !art.rgba.chunks_exact(4).any(|p| p[3] != 0) { return Err("An empty picture.".into()); }
    Ok(art)
}

/// The picture kept from before, else the fetched one, which is kept if it decodes. Its URL
/// changes with its content, so a kept one needs no refresh.
fn picture(url: &str) -> Result<Art, String> {
    if let Some(art) = horizon_core::disk_cache::load(url).and_then(|b| decode_art(&b).ok()) {
        return Ok(art);
    }
    let bytes = fetch_icon_bytes(url)?;
    let art = decode_art(&bytes)?;
    horizon_core::disk_cache::store(url, &bytes);
    Ok(art)
}

/// What a tile shows: its picture, a plain tile while the picture is on its way, or letters.
#[derive(Clone, Copy)]
pub(super) enum Thumb<'a> { Art(&'a Art), Coming, Missing }

impl<'a> Thumb<'a> {
    #[cfg(test)]
    pub(super) fn art(self) -> Option<&'a Art> {
        if let Self::Art(art) = self { Some(art) } else { None }
    }
}

impl<'a> From<Option<&'a Art>> for Thumb<'a> {
    fn from(art: Option<&'a Art>) -> Self { art.map_or(Self::Missing, Self::Art) }
}

/// One shared, bounded cache and fetch queue for every launcher surface. The paint path
/// only enqueues visible missing art; workers own network IO, and poll publishes decoded art.
#[derive(Default)]
pub(super) struct CatalogueArt {
    entries: VecDeque<(ArtKey, Art)>,
    requests: RefCell<VecDeque<(ArtKey, String)>>,
    pending: Vec<(ArtKey, mpsc::Receiver<Result<Art, String>>)>,
    failed: VecDeque<(ArtKey, Instant)>,
}

impl CatalogueArt {
    fn get_key(&self, key: &ArtKey) -> Option<&Art> {
        self.entries.iter().rev().find(|(k, _)| k == key).map(|(_, art)| art)
    }

    pub(super) fn get(&self, kind: ProjectType, id: &str) -> Option<&Art> {
        self.get_key(&ArtKey::Pack(kind, id.to_owned()))
    }

    fn request(&self, key: ArtKey, url: impl FnOnce() -> Option<String>) -> Thumb<'_> {
        if let Some(art) = self.get_key(&key) { return Thumb::Art(art); }
        if cfg!(all(feature = "offline-qa", not(test))) { return Thumb::Missing; }
        // A picture that failed once keeps its letters while it is tried again.
        let failed = self.failed.iter().find(|(k, _)| k == &key).map(|(_, at)| at.elapsed());
        let shown = if failed.is_some() { Thumb::Missing } else { Thumb::Coming };
        let mut queued = self.requests.borrow_mut();
        if queued.len() >= ART_LIMIT || queued.iter().any(|(k, _)| k == &key)
            || self.pending.iter().any(|(k, _)| k == &key)
            || failed.is_some_and(|ago| ago < RETRY_AFTER)
        {
            return shown;
        }
        let Some(url) = url().filter(|u| u.starts_with("https://") && u.len() <= 4096) else {
            return Thumb::Missing;
        };
        queued.push_back((key, url));
        shown
    }

    pub(super) fn hit_art(&self, kind: ProjectType, hit: &Hit) -> Thumb<'_> {
        self.request(ArtKey::Pack(kind, hit.id.clone()), || Some(hit.icon_url.clone()))
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool { self.entries.is_empty() }

    #[cfg(test)]
    pub(super) fn receive(&mut self, kind: ProjectType, id: String, bytes: &[u8]) -> bool {
        self.receive_key(ArtKey::Pack(kind, id), bytes)
    }

    #[cfg(test)]
    pub(super) fn receive_registry(&mut self, id: String, bytes: &[u8]) -> bool {
        self.receive_key(ArtKey::RegistryMod(id), bytes)
    }

    #[cfg(test)]
    fn receive_key(&mut self, key: ArtKey, bytes: &[u8]) -> bool {
        decode_art(bytes).is_ok_and(|art| self.insert(key, art))
    }

    fn insert(&mut self, key: ArtKey, art: Art) -> bool {
        if self.get_key(&key).is_some() { return false; }
        if self.entries.len() >= ART_LIMIT { self.entries.pop_front(); }
        self.entries.push_back((key, art));
        true
    }

    pub(super) fn busy(&self) -> bool {
        !cfg!(any(test, feature = "offline-qa"))
            && (!self.pending.is_empty() || !self.requests.borrow().is_empty())
    }

    fn fail(&mut self, key: ArtKey) {
        self.failed.retain(|(k, _)| k != &key);
        if self.failed.len() >= ART_LIMIT { self.failed.pop_front(); }
        self.failed.push_back((key, Instant::now()));
    }

    pub(super) fn poll(&mut self) -> bool {
        if cfg!(any(test, feature = "offline-qa")) { return false; }
        let mut changed = false;
        let mut i = 0;
        while i < self.pending.len() {
            let reply = match self.pending[i].1.try_recv() {
                Ok(reply) => reply.ok(),
                Err(mpsc::TryRecvError::Empty) => { i += 1; continue; }
                Err(mpsc::TryRecvError::Disconnected) => None,
            };
            let (key, _) = self.pending.swap_remove(i);
            if let Some(art) = reply {
                changed |= self.insert(key.clone(), art);
            }
            if self.get_key(&key).is_none() { self.fail(key); }
        }
        while self.pending.len() < WORKERS {
            let Some((key, url)) = self.requests.get_mut().pop_front() else { break };
            if self.get_key(&key).is_some() { continue; }
            let (tx, rx) = mpsc::channel();
            let started = std::thread::Builder::new().name("launcher-catalogue-art".into())
                .spawn(move || { let _ = tx.send(picture(&url)); });
            if started.is_ok() {
                self.pending.push((key, rx));
            } else {
                self.fail(key);
            }
        }
        changed
    }
}

/// Reuse the existing image mask and fallback, without changing the caller's row optics.
/// On atlas exhaustion the artwork didn't actually draw, so fall back instead of a blank.
pub(super) fn draw_catalogue_tile(
    p: &mut ui_theme::Ui, (x, y, size): (f32, f32, f32), title: &str,
    art: Thumb<'_>, discover: bool, radius: f32, fallback_radius: f32,
) {
    if let Thumb::Coming = art {
        p.rounded(x, y, size, size, radius, palette::surface());
        return;
    }
    if let Thumb::Art(art) = art {
        p.rounded(x, y, size, size, radius, palette::surface_hover());
        let before = p.batch.vertices.len();
        if discover {
            p.discover_cover_tile(art, x, y, size);
        } else {
            p.cover_tile(art, x, y, size, false, 128);
        }
        if p.batch.vertices.len() != before { return; }
    }
    home::monogram_with_radius(p, x, y, size, fallback_radius, title);
}

impl MobileLauncher {
    pub(super) fn catalogue_browser(&self, kind: ProfileContent) -> Option<&Browser> {
        let project = PackKind::from_content(kind)?.project();
        self.discovery.iter().find(|b| b.project_type == project)
    }

    pub(super) fn catalogue_hit(&self, kind: ProfileContent, index: usize) -> Option<(ProjectType, &Hit)> {
        let browser = self.catalogue_browser(kind)?;
        Some((browser.project_type, browser.hits.get(index)?))
    }

    pub(super) fn registry_art(&self, id: &str) -> Thumb<'_> {
        self.discovery_art.request(ArtKey::RegistryMod(id.to_owned()),
            || self.backend.registry_mod_icon(id))
    }

    pub(super) fn profile_mod_art(&self, entry: &ProfileMod) -> Thumb<'_> {
        // Local/builtin mods do not acquire a different registry project's art by ID.
        if entry.builtin && entry.info.id == "logical_zoom" {
            static ZOOM: std::sync::OnceLock<Option<Art>> = std::sync::OnceLock::new();
            return ZOOM.get_or_init(|| decode_art(include_bytes!("art/smooth-zoom.webp")).ok()).as_ref().into();
        }
        registry_profile_mod_id(entry).map_or(Thumb::Missing, |id| self.registry_art(id))
    }

    pub(super) fn catalogue_result_art(&self, id: ButtonId, mods: &ModSearch) -> Thumb<'_> {
        match id {
            ButtonId::FindProject(ProfileContent::Mods, i) => match mods {
                ModSearch::Done(entries) => entries.get(i)
                    .map_or(Thumb::Missing, |entry| self.registry_art(&entry.id)),
                _ => Thumb::Missing,
            },
            ButtonId::FindProject(kind, i) => self.catalogue_hit(kind, i)
                .map_or(Thumb::Missing, |(project, hit)| self.discovery_art.hit_art(project, hit)),
            _ => Thumb::Missing,
        }
    }
}

fn registry_profile_mod_id(entry: &ProfileMod) -> Option<&str> {
    (!entry.local && !entry.builtin).then_some(entry.info.id.as_str())
}

impl MobileLauncher {
    /// The host supplies the same root used for launching and importing profiles.
    pub fn set_pack_root(&mut self, root: PathBuf) {
        self.pack_root = Some(root);
        self.pack_view = None;
        // All/Find can cache inventory even if no per-kind pack view was opened.
        self.refresh_profile_pack_files();
        self.refresh_pack_view();
    }

    pub(super) fn refresh_pack_view(&mut self) {
        let kind = self.profile_content;
        let Some(pack) = PackKind::from_content(kind) else { return };
        let project = pack.project();
        let profile = self.effective_mods_profile_id(&self.backend.profiles());
        let view = (profile, kind);
        if self.pack_view.as_ref() == Some(&view) {
            return;
        }
        let game = self.backend.profile_game(&view.0);
        self.pack_view = Some(view);
        if self
            .profile_pack_browser
            .as_ref()
            .is_none_or(|b| b.project_type != project || b.game() != game)
        {
            if let Some(browser) = self.profile_pack_browser.take()
                && browser.installing.is_some()
            {
                self.background_pack_browsers
                    .push((browser, self.pack_download_profile.take()));
            }
            self.pack_download_profile = None;
            let mut browser = Browser::for_launcher_project(project).for_game(&game);
            if self.pack_root.is_some() {
                browser.search();
            }
            self.profile_pack_browser = Some(browser);
        } else if let Some(browser) = &mut self.profile_pack_browser {
            browser.installed.clear();
        }
        self.refresh_profile_pack_files();
    }

    pub(super) fn pack_count(&self, id: &str, kind: ProfileContent) -> Option<usize> {
        if self
            .pack_view
            .as_ref()
            .is_some_and(|(pid, k)| pid == id && *k == kind)
        {
            return Some(self.profile_pack_files.len());
        }
        let root = self.pack_root.as_deref()?;
        let key = (id.to_owned(), kind);
        let mut counts = self.pack_counts.borrow_mut();
        if let Some((_, n)) = counts.iter().find(|(k, _)| *k == key) {
            return Some(*n);
        }
        let n = Self::installed_files(root, id, kind).len();
        counts.push((key, n));
        Some(n)
    }

    /// Refresh after a local import or a completed download, never on every frame.
    pub fn refresh_profile_pack_files(&mut self) {
        self.phone_pack_downloads.forget_folder();
        self.pack_counts.borrow_mut().clear();
        *self.phone_detail_all.files.borrow_mut() = None;
        self.phone_detail_all.installed_display.borrow_mut().clear();
        self.profile_pack_files.clear();
        let (Some(root), Some((profile, kind))) = (&self.pack_root, &self.pack_view) else {
            return;
        };
        self.profile_pack_files = Self::installed_files(root, profile, *kind);
    }

    pub(super) fn installed_files(root: &std::path::Path, profile: &str, kind: ProfileContent) -> Vec<String> {
        let mut files: Vec<String> = Vec::new();
        let Some(pack) = PackKind::from_content(kind) else { return files };
        let folder = pack.folder();
        let dir = crate::launcher_backend::profile_dir(root, profile).join(folder);
        if let Ok(entries) = std::fs::read_dir(dir) {
            files = entries
                .flatten()
                .filter_map(|entry| {
                    let ty = entry.file_type().ok()?;
                    let name = entry.file_name().to_string_lossy().into_owned();
                    (ty.is_dir()
                        || (ty.is_file() && {
                            let lower = name.to_ascii_lowercase();
                            lower.ends_with(".zip")
                                || (kind == ProfileContent::Shaders && lower.ends_with(".hshader"))
                        }))
                    .then_some(name)
                })
                .collect();
            files.sort_by_key(|name| name.to_lowercase());
        }
        files
    }

    pub(super) fn install_profile_pack(&mut self, index: usize) {
        if self.phone_pack_downloads.busy() { return; }
        let (Some(root), Some((profile, kind)), Some(browser)) = (
            &self.pack_root,
            &self.pack_view,
            &mut self.profile_pack_browser,
        ) else {
            return;
        };
        if browser.busy || index >= browser.hits.len() {
            return;
        }
        let Some(pack) = PackKind::from_content(*kind) else { return };
        let folder = pack.folder();
        let dir = crate::launcher_backend::profile_dir(root, profile).join(folder);
        self.pack_download_profile = Some(profile.clone());
        browser.download_for_launcher(index, &dir, &self.backend.profile_game(profile));
    }

    pub(super) fn poll_pack_catalog(&mut self) -> bool {
        let mut changed = false;
        let mut refresh = false;
        if let Some(browser) = &mut self.profile_pack_browser {
            while let Some(message) = browser.poll() {
                changed = true;
                match message {
                    Message::Downloaded(_) => {
                        if self.pack_download_profile.as_ref()
                            != self.pack_view.as_ref().map(|v| &v.0)
                        {
                            browser.installed.clear();
                        }
                        self.pack_download_profile = None;
                        refresh = true;
                    }
                    Message::Failed(_) => self.pack_download_profile = None,
                    _ => {}
                }
            }
        }
        self.background_pack_browsers.retain_mut(|(browser, _)| {
            while let Some(message) = browser.poll() {
                changed = true;
                if matches!(message, Message::Downloaded(_)) {
                    refresh = true;
                }
            }
            browser.busy
        });
        if refresh {
            self.refresh_profile_pack_files();
        }
        changed
    }

    pub fn pack_download_busy(&self) -> bool {
        self.phone_pack_downloads.busy() || self.profile_pack_browser
            .as_ref()
            .is_some_and(|b| b.installing.is_some())
            || self
                .background_pack_browsers
                .iter()
                .any(|(b, _)| b.installing.is_some())
    }
}

#[cfg(test)]
#[test]
fn catalogue_art_is_typed_and_missing_or_invalid_icons_stay_missing() {
    let mut cache = CatalogueArt::default();
    let png = include_bytes!("offline_qa_sample_skin.png");
    assert!(!cache.receive(ProjectType::ResourcePack, "x".into(), b"bad"));
    assert!(cache.get(ProjectType::ResourcePack, "x").is_none());
    assert!(cache.receive(ProjectType::ResourcePack, "x".into(), png));
    assert!(!cache.receive(ProjectType::ResourcePack, "x".into(), png));
    assert!(cache.get(ProjectType::Shader, "x").is_none());
    assert!(cache.receive(ProjectType::Shader, "x".into(), png));
    assert!(cache.get(ProjectType::Shader, "x").unwrap().width <= 128);
}


#[cfg(test)]
#[test]
fn catalogue_art_keys_follow_provider_ids_not_duplicate_titles() {
    fn hit(id: &str) -> Hit {
        Hit { id: id.into(), title: "Same name".into(), author: "Fixture".into(),
            description: String::new(), downloads: 0,
            icon_url: format!("https://example.invalid/{id}.png") }
    }
    let mut cache = CatalogueArt::default();
    let a = hit("a");
    let b = hit("b");
    let png = include_bytes!("offline_qa_sample_skin.png");
    assert!(cache.receive(ProjectType::ResourcePack, a.id.clone(), png));
    assert!(cache.receive(ProjectType::ResourcePack, b.id.clone(), png));
    assert!(cache.receive_key(ArtKey::RegistryMod(a.id.clone()), png));
    let rows = [b, a];
    let first = cache.hit_art(ProjectType::ResourcePack, &rows[0]).art().unwrap();
    let second = cache.hit_art(ProjectType::ResourcePack, &rows[1]).art().unwrap();
    assert!(!std::ptr::eq(first, second));
    assert!(!std::ptr::eq(second, cache.get_key(&ArtKey::RegistryMod("a".into())).unwrap()));
    assert!(cache.get(ProjectType::Shader, "a").is_none());
    let missing = hit("missing");
    assert!(matches!(cache.hit_art(ProjectType::Shader, &missing), Thumb::Coming));
    assert!(matches!(cache.hit_art(ProjectType::Shader, &missing), Thumb::Coming));
    assert_eq!(cache.requests.borrow().len(), 1);
    let no_icon = Hit { icon_url: String::new(), ..hit("no_icon") };
    assert!(matches!(cache.hit_art(ProjectType::Shader, &no_icon), Thumb::Missing));
    assert_eq!(cache.requests.borrow().len(), 1);
    let missing_key = ArtKey::Pack(ProjectType::Shader, missing.id);
    cache.requests.get_mut().clear();
    cache.fail(missing_key.clone());
    let retry = || Some("https://example.invalid/retry.png".into());
    assert!(matches!(cache.request(missing_key.clone(), retry), Thumb::Missing));
    assert!(cache.requests.borrow().is_empty());
    // Tried again after a while: still letters, not a tile that flickers.
    if let Some(long_ago) = Instant::now().checked_sub(RETRY_AFTER) {
        cache.failed[0].1 = long_ago;
        assert!(matches!(cache.request(missing_key, retry), Thumb::Missing));
        assert_eq!(cache.requests.borrow().len(), 1);
    }
}

#[cfg(test)]
#[test]
fn local_and_builtin_mods_never_borrow_registry_art_for_matching_id() {
    let mut pm = ProfileMod {
        info: ModInfo { id: "registry_id".into(), name: "Same name".into(),
            description: String::new(), version: "1".into(), size: 0 },
        enabled: true, local: false, builtin: false,
    };
    assert_eq!(registry_profile_mod_id(&pm), Some("registry_id"));
    pm.local = true;
    assert_eq!(registry_profile_mod_id(&pm), None);
    pm.local = false;
    pm.builtin = true;
    assert_eq!(registry_profile_mod_id(&pm), None);
}

#[cfg(test)]
#[test]
fn catalogue_art_limits_queue_and_decoded_cache() {
    let mut cache = CatalogueArt::default();
    let png = include_bytes!("offline_qa_sample_skin.png");
    for i in 0..ART_LIMIT+4 {
        let key = ArtKey::RegistryMod(format!("mod-{i}"));
        assert!(cache.request(key.clone(), || Some("https://example.invalid/icon.png".into())).art().is_none());
        assert!(cache.receive_key(key, png));
    }
    assert_eq!(cache.entries.len(), ART_LIMIT);
    assert!(cache.requests.borrow().len() <= ART_LIMIT);
    assert!(cache.get_key(&ArtKey::RegistryMod("mod-0".into())).is_none());
    assert!(cache.get_key(&ArtKey::RegistryMod(format!("mod-{}", ART_LIMIT+3))).is_some());
}


#[cfg(test)]
#[test]
fn transparent_catalogue_icons_are_not_cached_as_available_art() {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&[255, 0, 0, 0]).unwrap();
    }
    let mut cache = CatalogueArt::default();
    assert!(!cache.receive_registry("transparent".into(), &bytes));
    assert!(cache.get_key(&ArtKey::RegistryMod("transparent".into())).is_none());
}
