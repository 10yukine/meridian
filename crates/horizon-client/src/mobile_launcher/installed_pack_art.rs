//! Bounded, display-only artwork loading for the installed Android inventory.
//! No archive names, bytes or hashes are sent to any provider.
use crate::launcher_backend::profile_art::{self, Art};
use horizon_client_render::pack_browser::{
    InstalledDisplay, ProjectType, installed_catalogue_icon, read_installed_display,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

const ENTRIES: usize = 64;
const QUEUED: usize = 8;
const METADATA_ENTRIES: usize = 512;
const THUMB_EDGE: u32 = 128;
const THUMB_BYTES: u64 = 80 * 1024;
const CACHE_FILES: usize = 128;
const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 32_768;

#[derive(Default)]
pub(super) struct Loaded {
    pub(super) record: Option<InstalledDisplay>,
    pub(super) art: Option<Art>,
}

fn read_small(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let info = fs::symlink_metadata(path).ok()?;
    if !info.is_file() || info.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn thumbnail(bytes: &[u8]) -> Option<Art> {
    let mut art = profile_art::decode(bytes).ok()?;
    if art.width > THUMB_EDGE {
        art.rgba = art.pixels_at(THUMB_EDGE).into_owned();
        art.width = THUMB_EDGE;
        art.height = THUMB_EDGE;
    }
    // A fully transparent asset would render as a blank tile.
    art.rgba.chunks_exact(4).any(|p| p[3] != 0).then_some(art)
}

fn icons(kind: ProjectType) -> &'static [&'static str] {
    match kind {
        ProjectType::ResourcePack => &["pack.png"],
        ProjectType::Shader => &["icon.png", "pack.png"],
    }
}

fn embedded(path: &Path, kind: ProjectType) -> Option<Art> {
    let info = fs::symlink_metadata(path).ok()?;
    if info.is_dir() {
        return icons(kind).iter().find_map(|name| {
            read_small(&path.join(name), profile_art::MAX_BYTES).and_then(|bytes| thumbnail(&bytes))
        });
    }
    if !info.is_file() || info.len() > MAX_ARCHIVE {
        return None;
    }
    let mut zip = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    if zip.len() > MAX_ZIP_ENTRIES {
        return None;
    }
    for name in icons(kind) {
        // Only conventional root names. Never extract, scan paths or follow ZIP links.
        let Ok(entry) = zip.by_name(name) else {
            continue;
        };
        if !entry.is_file() || entry.is_symlink() || entry.size() > profile_art::MAX_BYTES {
            continue;
        }
        let mut bytes = Vec::new();
        if entry
            .take(profile_art::MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && let Some(art) = thumbnail(&bytes)
        {
            return Some(art);
        }
    }
    None
}

fn cache_file(root: &Path, kind: ProjectType, id: &str) -> PathBuf {
    // A value read from a sidecar never becomes part of a filesystem path.
    let key = Sha256::digest(format!("{kind:?}:{id}"));
    root.join("installed-pack-art").join(format!("{key:x}.png"))
}

fn save_thumbnail(path: &Path, art: &Art) {
    let Some(dir) = path.parent() else { return };
    if !dir.exists() && fs::create_dir(dir).is_err() {
        return;
    }
    if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    if entries.take(CACHE_FILES).count() >= CACHE_FILES && !path.is_file() {
        return; // Keep the private cache bounded without deleting anything.
    }
    let mut bytes = Vec::new();
    let encoded = {
        let mut png = png::Encoder::new(&mut bytes, art.width, art.height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()
            .and_then(|mut w| w.write_image_data(&art.rgba))
    };
    if encoded.is_err() || bytes.len() as u64 > THUMB_BYTES {
        return;
    }
    // Publish a complete PNG even if Android stops the app during the write.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let temp = path.with_extension(format!(
        "{}.{}.part",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    if let Ok(mut out) = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
    {
        let written = out.write_all(&bytes);
        drop(out);
        if written.is_err() || fs::rename(&temp, path).is_err() {
            let _ = fs::remove_file(&temp);
        }
    }
}

/// The known archives may predate install metadata or come from the old catalog.
/// Match only the published names; never send the filename off the device.
fn legacy_shader_project(path: &Path, kind: ProjectType) -> Option<&'static str> {
    if kind != ProjectType::Shader || !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    if name.eq_ignore_ascii_case("ComplementaryReimagined_r5.10.1.zip") {
        Some("HVnmMxH1")
    } else if name.eq_ignore_ascii_case("MakeUp-UltraFast-9.6b.zip") {
        Some("izsIPI7a")
    } else {
        None
    }
}

fn load(
    root: &Path,
    path: &Path,
    kind: ProjectType,
    fetch_catalogue: impl FnOnce(ProjectType, &str) -> Option<Vec<u8>>,
) -> Loaded {
    let record = read_installed_display(path);
    // Pack-supplied art shows even offline and needs no provider lookup.
    let art = embedded(path, kind).or_else(|| {
        let id = record.as_ref().map(|r| r.project.as_str()).filter(|id| !id.is_empty())
            .or_else(|| legacy_shader_project(path, kind))?;
        let cached = cache_file(root, kind, id);
        if cached
            .parent()
            .is_some_and(|dir| fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()))
            && let Some(art) = read_small(&cached, THUMB_BYTES).and_then(|bytes| thumbnail(&bytes))
        {
            return Some(art);
        }
        // The worker gets only a recorded or pinned public project ID.
        let art = thumbnail(&fetch_catalogue(kind, id)?)?;
        save_thumbnail(&cached, &art);
        Some(art)
    });
    Loaded { record, art }
}

struct Request {
    generation: u64,
    root: PathBuf,
    path: PathBuf,
    kind: ProjectType,
}

struct Worker {
    input: mpsc::SyncSender<Request>,
    output: mpsc::Receiver<(u64, PathBuf, Loaded)>,
}

impl Worker {
    fn start(current: Arc<AtomicU64>, metadata_only: bool) -> Option<Self> {
        let (input, inbox) = mpsc::sync_channel::<Request>(QUEUED);
        let (result, output) = mpsc::channel();
        std::thread::Builder::new()
            .name(if metadata_only { "installed-pack-metadata" } else { "installed-pack-art" }.into())
            .spawn(move || {
                while let Ok(req) = inbox.recv() {
                    // Profile inventory was invalidated (e.g. an import or download finished).
                    if req.generation != current.load(Ordering::Relaxed) {
                        continue;
                    }
                    let row = if metadata_only {
                        Loaded { record: read_installed_display(&req.path), art: None }
                    } else {
                        load(&req.root, &req.path, req.kind, installed_catalogue_icon)
                    };
                    if result.send((req.generation, req.path, row)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { input, output })
    }
}

#[derive(Default)]
pub(super) struct Cache {
    rows: VecDeque<(PathBuf, Loaded)>,
    pending: HashSet<PathBuf>,
    generation: Arc<AtomicU64>,
    worker: Option<Worker>,
    metadata: HashMap<PathBuf, Option<InstalledDisplay>>,
    metadata_pending: HashSet<PathBuf>,
    metadata_worker: Option<Worker>,
}

impl Cache {
    pub(super) fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.rows.clear();
        self.pending.clear();
        self.metadata.clear();
        self.metadata_pending.clear();
    }

    pub(super) fn get(&self, path: &Path) -> Option<&Loaded> {
        self.rows
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, row)| row)
    }

    fn insert(&mut self, path: PathBuf, row: Loaded) {
        if self.rows.len() >= ENTRIES {
            self.rows.pop_front();
        }
        self.rows.push_back((path, row));
    }

    pub(super) fn request(&mut self, root: &Path, path: &Path, kind: ProjectType) {
        if self.get(path).is_some() || self.pending.contains(path) || self.pending.len() >= QUEUED {
            return;
        }
        // Preserve old metadata behavior outside the regular app. In particular,
        // Offline QA does not create a worker or make a provider request.
        if !cfg!(any(target_os = "android", windows)) || cfg!(any(test, feature = "offline-qa")) {
            self.insert(
                path.to_owned(),
                Loaded {
                    record: read_installed_display(path),
                    art: None,
                },
            );
            return;
        }
        if self.worker.is_none() {
            self.worker = Worker::start(Arc::clone(&self.generation), false);
        }
        let Some(worker) = &self.worker else { return };
        let req = Request {
            generation: self.generation.load(Ordering::Relaxed),
            root: root.to_owned(),
            path: path.to_owned(),
            kind,
        };
        if worker.input.try_send(req).is_ok() {
            self.pending.insert(path.to_owned());
        }
    }

    /// Queue only the bounded, local sidecar read. A slow artwork fetch cannot
    /// block this lane, and querying a hidden row never fetches its icon.
    pub(super) fn request_metadata(&mut self, root: &Path, path: &Path, kind: ProjectType) {
        if self.get(path).is_some()
            || self.metadata.contains_key(path)
            || self.metadata_pending.contains(path)
            || self.metadata_pending.len() >= QUEUED
            || self.metadata.len() + self.metadata_pending.len() >= METADATA_ENTRIES
        {
            return;
        }
        if self.metadata_worker.is_none() {
            self.metadata_worker = Worker::start(Arc::clone(&self.generation), true);
        }
        let Some(worker) = &self.metadata_worker else { return };
        let req = Request {
            generation: self.generation.load(Ordering::Relaxed),
            root: root.to_owned(),
            path: path.to_owned(),
            kind,
        };
        if worker.input.try_send(req).is_ok() {
            self.metadata_pending.insert(path.to_owned());
        }
    }

    pub(super) fn record(&self, path: &Path) -> Option<&InstalledDisplay> {
        self.get(path)
            .and_then(|row| row.record.as_ref())
            .or_else(|| self.metadata.get(path).and_then(Option::as_ref))
    }

    pub(super) fn busy(&self) -> bool {
        !self.pending.is_empty() || !self.metadata_pending.is_empty()
    }

    pub(super) fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Some(worker) = &self.worker {
            match worker.output.try_recv() {
                Ok((generation, path, row)) => {
                    if generation == self.generation.load(Ordering::Relaxed) {
                        self.pending.remove(&path);
                        self.insert(path, row);
                        changed = true;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.pending.clear();
                    break;
                }
            }
        }
        while let Some(worker) = &self.metadata_worker {
            match worker.output.try_recv() {
                Ok((generation, path, row)) => {
                    if generation == self.generation.load(Ordering::Relaxed) {
                        self.metadata_pending.remove(&path);
                        self.metadata.insert(path, row.record);
                        changed = true;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.metadata_worker = None;
                    self.metadata_pending.clear();
                    break;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn sample_png() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut png = png::Encoder::new(&mut out, 1, 1);
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.write_header()
                .unwrap()
                .write_image_data(&[12, 34, 56, 255])
                .unwrap();
        }
        out
    }

    fn zip_at(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn cold_sidecar_is_available_even_if_no_row_requested_artwork() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("VanillaLabel.zip");
        let rejected = dir.path().join("Other.zip");
        assert_ne!(pack, rejected);
        zip_at(&pack, &[("pack.png", &sample_png())]);
        std::fs::write(&rejected, b"no sidecar").unwrap();
        let metadata = std::fs::metadata(&pack).unwrap();
        let modified = metadata.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap();
        let sidecar = serde_json::json!({
            "project": "",
            "title": "Photon Glow",
            "version": "1.2.3",
            "file_size": metadata.len(),
            "modified_ms": modified.as_millis() as u64
        });
        std::fs::write(pack.with_extension("zip.meridian.json"), sidecar.to_string()).unwrap();

        let mut cache = Cache::default();
        assert!(cache.record(&pack).is_none());
        // Cold Find-in-profile can filter the row out before a painter sees it.
        // This separate request must not start the art worker or decode pack.png.
        cache.request_metadata(dir.path(), &pack, ProjectType::ResourcePack);
        cache.request_metadata(dir.path(), &rejected, ProjectType::ResourcePack);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while cache.busy() && std::time::Instant::now() < deadline {
            cache.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        assert!(!cache.busy());
        assert!(cache.get(&pack).is_none() && cache.worker.is_none());
        assert_eq!(cache.record(&pack).unwrap().title, "Photon Glow");
        assert_eq!(cache.record(&pack).unwrap().version.as_deref(), Some("1.2.3"));
        assert!(matches!(cache.metadata.get(&rejected), Some(None)));
        cache.request_metadata(dir.path(), &rejected, ProjectType::ResourcePack);
        assert!(!cache.busy(), "missing sidecars must not be retried every frame");
        cache.clear();
        assert!(cache.record(&pack).is_none());
    }

    #[test]
    fn imported_pack_and_native_shader_use_their_real_root_art() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("FreshAnimations_v1.11.2_26.1_.zip");
        let shader = dir.path().join("Meridian.hshader");
        let image = sample_png();
        zip_at(&pack, &[("pack.png", &image)]);
        zip_at(&shader, &[("icon.png", &image)]);
        for (kind, archive) in [
            (ProjectType::ResourcePack, pack),
            (ProjectType::Shader, shader),
        ] {
            let row = load(dir.path(), &archive, kind, |_, _| {
                panic!("import must stay local")
            });
            assert!(row.record.is_none());
            assert_eq!(row.art.unwrap().rgba, [12, 34, 56, 255]);
        }
    }

    #[test]
    fn imported_archive_with_nested_invalid_or_oversize_icon_has_no_art_or_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Unidentified.zip");
        for entries in [
            vec![("outside/pack.png", sample_png())],
            vec![("pack.png", b"not an image".to_vec())],
            vec![("pack.png", vec![0; profile_art::MAX_BYTES as usize + 1])],
        ] {
            let refs: Vec<_> = entries
                .iter()
                .map(|(name, bytes)| (*name, bytes.as_slice()))
                .collect();
            zip_at(&pack, &refs);
            assert!(
                load(dir.path(), &pack, ProjectType::ResourcePack, |_, _| {
                    panic!("no project record to authorize lookup")
                })
                .art
                .is_none()
            );
        }
    }

    #[test]
    fn two_legacy_shaders_without_sidecars_fetch_their_covers_and_cache_them() {
        let dir = tempfile::tempdir().unwrap();
        for (name, id) in [
            ("ComplementaryReimagined_r5.10.1.zip", "HVnmMxH1"),
            ("MakeUp-UltraFast-9.6b.zip", "izsIPI7a"),
        ] {
            let path = dir.path().join(name);
            zip_at(&path, &[]);
            let row = load(dir.path(), &path, ProjectType::Shader, |kind, project| {
                assert_eq!((kind, project), (ProjectType::Shader, id));
                Some(sample_png())
            });
            assert!(row.record.is_none());
            assert_eq!(row.art.unwrap().rgba, [12, 34, 56, 255]);
            let reopened = load(dir.path(), &path, ProjectType::Shader, |_, _| {
                panic!("the cached cover should be usable offline")
            });
            assert_eq!(reopened.art.unwrap().rgba, [12, 34, 56, 255]);
        }
    }

    #[test]
    fn unrelated_archives_do_not_trigger_a_provider_request() {
        let dir = tempfile::tempdir().unwrap();
        for (name, kind) in [
            ("ComplementaryReimagined_r5.10.1-custom.zip", ProjectType::Shader),
            ("MakeUp-UltraFast-9.6b.zip", ProjectType::ResourcePack),
        ] {
            let path = dir.path().join(name);
            zip_at(&path, &[]);
            assert!(load(dir.path(), &path, kind, |_, _| panic!("unknown project")).art.is_none());
        }
    }

    #[test]
    fn stamped_install_uses_project_only_and_reuses_its_thumbnail_offline() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Local download.zip");
        zip_at(&pack, &[]);
        let info = fs::metadata(&pack).unwrap();
        let modified_ms = info
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let sidecar = dir.path().join("Local download.zip.meridian.json");
        fs::write(
            sidecar,
            serde_json::to_vec(&serde_json::json!({
                "title":"Fresh Animations", "project":"50dA9Sha", "version":"1.11.2",
                "file_size":info.len(), "modified_ms":modified_ms,
            }))
            .unwrap(),
        )
        .unwrap();
        let first = load(dir.path(), &pack, ProjectType::ResourcePack, |kind, id| {
            assert_eq!((kind, id), (ProjectType::ResourcePack, "50dA9Sha"));
            Some(sample_png())
        });
        assert_eq!(first.record.unwrap().title, "Fresh Animations");
        assert_eq!(first.art.unwrap().rgba, [12, 34, 56, 255]);
        let reopened = load(dir.path(), &pack, ProjectType::ResourcePack, |_, _| {
            panic!("cache must win")
        });
        assert_eq!(reopened.art.unwrap().rgba, [12, 34, 56, 255]);

        fs::write(&pack, b"a different archive").unwrap();
        let changed = load(dir.path(), &pack, ProjectType::ResourcePack, |_, _| {
            panic!("stale install record")
        });
        assert!(changed.record.is_none() && changed.art.is_none());
    }
}
