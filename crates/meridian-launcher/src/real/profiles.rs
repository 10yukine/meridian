//! Profile folders and registry installs. File verification follows the desktop launcher's
//! browser/horizon/pack.rs, including the registry's exact dependency pins.
mod recipe;
use super::*;
use crate::{ProfileKind, NAMED_VANILLA_MODS};
use horizon_mod_package::{
    index::{self, Index, Kind, Project, Requirement, Version},
    mod_list::{self, ModList},
    modpack::Modpack,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const INDEX: &str = "https://10yukine.github.io/meridian-mods/index.json";
const INDEX_CAP: u64 = 16 << 20;

fn fetch(
    agent: &ureq::Agent,
    url: &str,
    max_bytes: u64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<Vec<u8>, String> {
    cancelled(cancel)?;
    if !url.starts_with("https://") {
        return Err("Setup requires HTTPS downloads.".into());
    }
    let mut reader = agent
        .get(url)
        .call()
        .map_err(|e| match e {
            ureq::Error::Transport(e) => {
                eprintln!("Meridian: {e}");
                downloads::OFFLINE.to_owned()
            }
            e => e.to_string(),
        })?
        .into_reader();
    let mut data = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        cancelled(cancel)?;
        let got = reader.read(&mut chunk).map_err(|e| e.to_string())?;
        if got == 0 {
            return Ok(data);
        }
        if data.len() as u64 + got as u64 > max_bytes {
            return Err("Download exceeds the size limit.".into());
        }
        data.extend_from_slice(&chunk[..got]);
        progress(got as u64);
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Entry {
    id: String,
    name: String,
    #[serde(default, skip_serializing_if = "ProfileKind::is_modded")]
    kind: ProfileKind,
    /// Chosen when it is made and never changed. Not written for the main game, which also is
    /// what an older release's entries play, so that release still reads the list.
    #[serde(default = "engines::main_game", skip_serializing_if = "engines::is_main")]
    game: String,
    #[serde(default)]
    preset: Option<Requirement>,
    #[serde(default)]
    preset_applied: bool,
    installed: bool,
    mods: Vec<Choice>,
    #[serde(default)]
    installed_mods: BTreeMap<String, String>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Choice {
    shown: ProfileMod,
    sha256: String,
    #[serde(default)]
    inherit: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Library {
    entries: Vec<Entry>,
    selected: Option<String>,
}

#[derive(Default)]
struct State {
    library: Library,
    installing: Option<String>,
    errors: BTreeMap<String, String>,
    usage: BTreeMap<String, (u64, usize)>,
    #[cfg(any(target_os = "android", test))]
    playtime: BTreeMap<String, u64>,
    loading_error: Option<String>,
    /// (profile, file stem) of mods just taken out of a profile whose files are still being
    /// deleted: they are not local mods.
    removing: std::collections::BTreeSet<(String, String)>,
}

/// What a profile's `horizon-mods/` folder held when last read: (file stem, mod) by mod id.
/// Kept until the folder or `horizon-mods.txt` changes, because the mods page asks every frame.
struct Scan {
    folder: Option<std::time::SystemTime>,
    list: Option<std::time::SystemTime>,
    builtins: Option<std::time::SystemTime>,
    found: Vec<(String, ProfileMod)>,
}

#[derive(Default)]
struct Catalog {
    query: String,
    /// The game the search lists for ([`Store::set_search_game`]); empty: the main one.
    game: String,
    /// Fetched by this process. Profiles pin versions and hashes from it alone.
    index: Option<Index>,
    /// The last run's, only to list and picture mods until `index` is here.
    stored: Option<Index>,
    /// A fresh index waiting for [`Store::poll_search`]: the stored list is on screen.
    next: Option<Index>,
    fetching: bool,
    /// Why the stored list on screen couldn't be refreshed.
    refresh_error: Option<String>,
    search: ModSearch,
}

#[derive(Clone)]
pub(super) struct Store {
    root: PathBuf,
    /// [`engines::offered`].
    pub(super) games: Vec<&'static str>,
    state: Arc<Mutex<State>>,
    catalog: Arc<Mutex<Catalog>>,
    /// By profile id; locked after `state`.
    scans: Arc<Mutex<BTreeMap<String, Scan>>>,
}

impl Catalog {
    fn game(&self) -> &str {
        if self.game.is_empty() { engines::MAIN } else { &self.game }
    }

    fn results(&self, index: &Index) -> Vec<ModInfo> {
        results(index, &self.query, self.game())
    }

    /// The index to list from.
    fn listed(&self) -> Option<&Index> {
        self.index.as_ref().or(self.stored.as_ref())
    }

    /// The index to pin mods from.
    fn fresh(&self) -> Result<&Index, String> {
        self.index.as_ref().ok_or_else(|| {
            self.refresh_error
                .clone()
                .unwrap_or_else(|| "Wait for the registry to load first.".into())
        })
    }
}

impl Store {
    pub(super) fn new(root: PathBuf) -> Self {
        let (library, loading_error) = match fs::read(root.join("launcher-profiles.json")) {
            Ok(data) => match serde_json::from_slice::<Library>(&data) {
                Ok(library) if valid_library(&library) => (library, None),
                _ => (
                    Library::default(),
                    Some("The saved profile list could not be read.".into()),
                ),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (Library::default(), None)
            }
            Err(error) => (Library::default(), Some(error.to_string())),
        };
        let store = Self {
            root,
            games: engines::offered(),
            state: Arc::new(Mutex::new(State {
                library,
                loading_error,
                ..State::default()
            })),
            catalog: Arc::default(),
            scans: Arc::default(),
        };
        let ids = store
            .state
            .lock()
            .unwrap()
            .library
            .entries
            .iter()
            .map(|p| (p.id.clone(), p.kind, p.game.clone()))
            .collect::<Vec<_>>();
        // Android returns to a fresh launcher process after the game. Read each tiny record
        // once, never from the profile paint loop. New/renamed/deleted profiles use stable IDs.
        #[cfg(any(target_os = "android", test))]
        {
            let recorded = std::iter::once(VANILLA)
                .chain(ids.iter().map(|(id, ..)| id.as_str()))
                .filter_map(|id| crate::playtime::recorded(&store.root, id).map(|s| (id.to_owned(), s)))
                .collect();
            store.state.lock().unwrap().playtime = recorded;
        }
        // Deleted profiles' folders that a closed launcher didn't finish deleting. Listed here, not
        // on the thread: `remove` renames a folder back when its save fails.
        let mut stale: Vec<_> = fs::read_dir(store.root.join("profiles"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".removed-"))
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        // What a world import the app was killed in left half unpacked, in Vanilla's folder (the
        // root) or a profile's. No import can be running as the launcher starts.
        #[cfg(any(target_os = "android", test))]
        {
            let dirs = |folder: &Path| {
                fs::read_dir(folder)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            };
            let profiles = dirs(&store.root.join("profiles")).map(|e| e.path());
            for home in std::iter::once(store.root.clone()).chain(profiles) {
                stale.extend(
                    dirs(&home)
                        .filter(|e| e.file_name().to_str().is_some_and(crate::files::is_import_staging))
                        .map(|e| e.path()),
                );
            }
        }
        if !stale.is_empty() {
            let _ = std::thread::Builder::new()
                .name("launcher-profile-cleanup".into())
                .spawn(move || {
                    for folder in stale {
                        let _ = fs::remove_dir_all(folder);
                    }
                });
        }
        launch::seed_builtin_mods(&store.root, &store.root);
        // Each profile's from its own engine: a Vanilla one refuses another's as foreign.
        for (id, kind, game) in &ids {
            if kind.is_vanilla() {
                launch::renew_named_vanilla_mods(&store.root, id, game);
            } else {
                launch::seed_builtin_mods(&engines::root(&store.root, game), &profile_dir(&store.root, id));
            }
        }
        let ids = ids.into_iter().map(|(id, ..)| id).collect::<Vec<_>>();
        let reader = store.clone();
        let _ = std::thread::Builder::new()
            .name("launcher-profile-size".into())
            .spawn(move || {
                let ids: Vec<String> = std::iter::once(VANILLA.to_owned()).chain(ids).collect();
                // Every profile's worlds first (a delete confirmation shows them): the sizes walk
                // every file.
                for id in &ids {
                    let worlds = reader.worlds(id);
                    reader.put_usage(id, |usage| usage.1 = worlds);
                }
                for id in &ids {
                    reader.refresh_usage(id);
                }
            });
        store
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn playtime_seconds(&self, id: &str) -> Option<u64> {
        self.state.lock().unwrap().playtime.get(id).copied()
    }

    fn save(&self, state: &mut State, library: Library) -> Result<(), String> {
        if let Some(error) = &state.loading_error {
            return Err(error.clone());
        }
        let bytes = serde_json::to_vec(&library).map_err(|e| e.to_string())?;
        sources::write_file(&self.root.join("launcher-profiles.json"), &bytes)?;
        state.library = library;
        Ok(())
    }

    /// The worlds in a profile's `saves`: folders with a `level.dat`.
    fn worlds(&self, id: &str) -> usize {
        fs::read_dir(profile_dir(&self.root, id).join("saves"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                entry.file_type().is_ok_and(|ty| ty.is_dir())
                    && entry.path().join("level.dat").is_file()
            })
            .count()
    }

    /// Changes a known profile's (bytes, worlds).
    fn put_usage(&self, id: &str, set: impl FnOnce(&mut (u64, usize))) {
        let mut state = self.state.lock().unwrap();
        if id == VANILLA || state.library.entries.iter().any(|entry| entry.id == id) {
            set(state.usage.entry(id.into()).or_default());
        }
    }

    fn refresh_usage(&self, id: &str) {
        let home = profile_dir(&self.root, id);
        let worlds = self.worlds(id);
        let size = if id == VANILLA {
            folder_bytes(&engines::resources_dir(&self.root, engines::MAIN))
                + folder_bytes(&home.join("saves"))
        } else {
            folder_bytes(&home)
        };
        self.put_usage(id, |usage| *usage = (size, worlds));
    }

    /// The worlds at once; the size walks every file, so it follows from a thread.
    pub(super) fn recount(&self, id: &str) {
        let worlds = self.worlds(id);
        self.put_usage(id, |usage| usage.1 = worlds);
        let (store, id) = (self.clone(), id.to_owned());
        let _ = std::thread::Builder::new()
            .name("launcher-profile-size".into())
            .spawn(move || store.refresh_usage(&id));
    }

    pub(super) fn offered(&self) -> Vec<&'static str> {
        self.games.clone()
    }

    pub(super) fn offers(&self, game: &str) -> bool {
        self.games.contains(&game)
    }

    /// The game a profile plays; the main one for Vanilla and an unknown id.
    pub(super) fn game(&self, id: &str) -> String {
        self.state.lock().unwrap().library.entries.iter()
            .find(|entry| entry.id == id)
            .map_or_else(engines::main_game, |entry| entry.game.clone())
    }

    fn require(&self, game: &str) -> Result<(), String> {
        if self.offers(game) { Ok(()) } else { Err(engines::unavailable(game)) }
    }

    pub(super) fn list(&self, ready: &dyn Fn(&str) -> bool, setup: Setup) -> Vec<Profile> {
        let state = self.state.lock().unwrap();
        let view = |id: &str, installed: bool| {
            if state.installing.as_deref() == Some(id)
                && let Setup::Running(progress) = &setup
            {
                ProfileState::Installing(progress.clone())
            } else if let Some(error) = state.errors.get(id) {
                ProfileState::Failed(error.clone())
            } else if installed {
                ProfileState::Installed
            } else {
                ProfileState::Available
            }
        };
        let (size, worlds) = state.usage.get(VANILLA).copied().unwrap_or_default();
        let vanilla = Profile {
            id: VANILLA.into(),
            name: "Vanilla".into(),
            description: "Minecraft as it comes, no mods.".into(),
            mods: 0,
            size,
            worlds,
            state: view(VANILLA, ready(engines::MAIN)),
            game: engines::MAIN.into(),
        };
        std::iter::once(vanilla)
            .chain(state.library.entries.iter().map(|entry| {
                let (bytes, worlds) = state.usage.get(&entry.id).copied().unwrap_or_default();
                let local_count = if entry.kind.is_vanilla() {
                    0
                } else {
                    self.local_mods(&state, &entry.id, Some(entry))
                        .iter().filter(|m| !m.builtin).count()
                };
                Profile {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                    description: if entry.kind.is_vanilla() {
                        "A separate Vanilla instance without external mods.".into()
                    } else { String::new() },
                    mods: entry.mods.len() + local_count,
                    worlds,
                    size: if entry.installed {
                        bytes
                    } else {
                        entry.mods.iter().map(|m| m.shown.info.size).sum()
                    },
                    state: if self.offers(&entry.game) {
                        view(&entry.id, ready(&entry.game) && entry.installed)
                    } else {
                        ProfileState::Failed(engines::unavailable(&entry.game))
                    },
                    game: entry.game.clone(),
                }
            }))
            .collect()
    }

    pub(super) fn kind(&self, id: &str) -> ProfileKind {
        if id == VANILLA {
            return ProfileKind::Vanilla;
        }
        self.state.lock().unwrap().library.entries.iter()
            .find(|entry| entry.id == id).map_or(ProfileKind::Modded, |entry| entry.kind)
    }

    pub(super) fn reject_named_vanilla_mods(&self, id: &str) -> Result<(), String> {
        if id != VANILLA && self.kind(id).is_vanilla() {
            Err(NAMED_VANILLA_MODS.into())
        } else {
            Ok(())
        }
    }

    pub(super) fn create_named_vanilla(&self, name: &str, game: &str) -> Result<String, String> {
        self.require(game)?;
        let name = name.trim();
        if !valid_profile_name(name) {
            return Err("Use a name of 1 to 32 characters.".into());
        }
        let mut state = self.state.lock().unwrap();
        if let Some(error) = &state.loading_error {
            return Err(error.clone());
        }
        if state.installing.is_some() {
            return Err("Wait for setup to finish.".into());
        }
        let mut library = state.library.clone();
        if name.eq_ignore_ascii_case("Vanilla")
            || library.entries.iter().any(|entry| entry.name.eq_ignore_ascii_case(name))
        {
            return Err("That profile name is already taken.".into());
        }
        let profiles = child_dir(&self.root, "profiles")?;
        let mut taken: Vec<_> = library.entries.iter().map(|p| p.id.clone()).collect();
        taken.extend(
            fs::read_dir(&profiles).map_err(|e| e.to_string())?.flatten()
                .filter_map(|entry| entry.file_name().into_string().ok()),
        );
        let id = profile_id(name, &taken);
        let home = profiles.join(&id);
        // Exclusive creation: a stale directory/symlink can never become the new owner.
        fs::create_dir(&home).map_err(|e| e.to_string())?;
        library.entries.push(Entry {
            id: id.clone(),
            name: name.into(),
            kind: ProfileKind::Vanilla,
            game: game.into(),
            preset: None,
            preset_applied: false,
            // There is no modpack install. The common base-ready flag still gates actual Play.
            installed: true,
            mods: Vec::new(),
            installed_mods: BTreeMap::new(),
        });
        library.selected = Some(id.clone());
        if let Err(error) = self.save(&mut state, library) {
            let _ = fs::remove_dir(&home); // only the new, still-empty directory we created
            return Err(error);
        }
        drop(state);
        // Another engine's built-in mods are its own: it adds them when the game starts.
        if game == horizon_core::VANILLA_VERSION {
            launch::seed_named_vanilla_mods(&engines::root(&self.root, game), &home);
        }
        self.refresh_usage(&id);
        Ok(id)
    }

    pub(super) fn selected(&self) -> String {
        self.state
            .lock()
            .unwrap()
            .library
            .selected
            .clone()
            .unwrap_or_else(|| VANILLA.into())
    }

    pub(super) fn select(&self, id: &str) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        let mut library = state.library.clone();
        if id != VANILLA && !library.entries.iter().any(|entry| entry.id == id) {
            return Err("No such profile.".into());
        }
        library.selected = (id != VANILLA).then(|| id.to_owned());
        self.save(&mut state, library)
    }

    pub(super) fn create(
        &self,
        name: &str,
        preset: Option<&str>,
        mods: &[String],
        game: &str,
    ) -> Result<String, String> {
        self.require(game)?;
        if !valid_profile_name(name) {
            return Err("Use a name of 1 to 32 characters.".into());
        }
        let catalog = self.catalog.lock().unwrap();
        let mut choices = Vec::new();
        let mut seed = None;
        if preset.is_some() || !mods.is_empty() {
            let index = catalog.fresh()?;
            if let Some(id) = preset {
                let pack = project(index, id, Kind::Modpack)?;
                let version = newest(index, pack, game).ok_or("No compatible preset version.")?;
                seed = Some(pin(pack, version));
                for required in &version.requires {
                    let (module, version) = resolve(index, required, Kind::Mod, game)?;
                    choices.push(choice(module, version, true));
                }
            }
            for id in mods {
                if choices.iter().any(|m| m.shown.info.id == *id) {
                    continue;
                }
                let module = project(index, id, Kind::Mod)?;
                let version = newest(index, module, game).ok_or("No compatible mod version.")?;
                choices.push(choice(module, version, false));
            }
        }
        drop(catalog);
        let mut state = self.state.lock().unwrap();
        let mut library = state.library.clone();
        let mut taken: Vec<_> = library.entries.iter().map(|p| p.id.clone()).collect();
        taken.extend(
            fs::read_dir(self.root.join("profiles"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok()),
        );
        let id = profile_id(name, &taken);
        // With no mods and no preset there is nothing to fetch: Play needs no install first.
        let empty = choices.is_empty() && seed.is_none();
        if empty {
            child_dir(&child_dir(&self.root, "profiles")?, &id)?;
        }
        library.entries.push(Entry {
            id: id.clone(),
            name: name.trim().into(),
            kind: ProfileKind::Modded,
            game: game.into(),
            preset: seed,
            preset_applied: false,
            installed: empty,
            mods: choices,
            installed_mods: BTreeMap::new(),
        });
        library.selected = Some(id.clone());
        self.save(&mut state, library)?;
        drop(state);
        if game == horizon_core::VANILLA_VERSION {
            launch::seed_builtin_mods(&engines::root(&self.root, game), &profile_dir(&self.root, &id));
        }
        self.refresh_usage(&id);
        Ok(id)
    }

    fn edit(
        &self,
        id: &str,
        edit: impl FnOnce(&mut Entry) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if state.installing.as_deref() == Some(id) {
            return Err("Wait for this profile to finish installing.".into());
        }
        let mut library = state.library.clone();
        let entry = library
            .entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or("No such editable profile.")?;
        let previous = entry.clone();
        edit(entry)?;
        // Undoing a change that never installed brings back what is on disk: playable again
        // without the registry.
        if !entry.installed
            && previous.mods != entry.mods
            && (entry.preset.is_none() || entry.preset_applied)
            && entry
                .mods
                .iter()
                .all(|m| entry.installed_mods.get(&m.shown.info.id) == Some(&m.sha256))
        {
            entry.installed = true;
        }
        let mut discarded = Vec::new();
        if entry.installed && previous.mods != entry.mods {
            let home = child_dir(&child_dir(&self.root, "profiles")?, id)?;
            let path = home.join(mod_list::FILE);
            let original = match fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.to_string()),
            };
            entry.installed_mods.retain(|id, hash| {
                let kept = entry.mods.iter().any(|m| m.shown.info.id == *id);
                if !kept {
                    discarded.push((id.clone(), hash.clone()));
                }
                kept
            });
            write_enabled(&home, &previous.installed_mods, &entry.mods)?;
            if let Err(error) = self.save(&mut state, library) {
                match original {
                    Some(bytes) => sources::write_file(&path, &bytes)?,
                    None => fs::remove_file(&path).map_err(|e| e.to_string())?,
                }
                return Err(error);
            }
        } else {
            self.save(&mut state, library)?;
        }
        state.errors.remove(id);
        drop(state);
        if !discarded.is_empty() {
            self.cleanup_removed(id, discarded);
        }
        Ok(())
    }

    fn cleanup_removed(&self, id: &str, discarded: Vec<(String, String)>) {
        let store = self.clone();
        let id = id.to_owned();
        let stems: Vec<_> = discarded.iter().map(|(module, _)| module.clone()).collect();
        store
            .state
            .lock()
            .unwrap()
            .removing
            .extend(stems.iter().map(|stem| (id.clone(), stem.clone())));
        let _ = std::thread::Builder::new()
            .name("launcher-mod-cleanup".into())
            .spawn(move || {
                let home = profile_dir(&store.root, &id);
                let mods = home.join(mod_list::DIR);
                for (module, hash) in discarded {
                    let path = mods.join(format!("{module}.hmod"));
                    if index::sha256_file(&path).as_ref() != Ok(&hash) {
                        continue;
                    }
                    let state = store.state.lock().unwrap();
                    let readded = state
                        .library
                        .entries
                        .iter()
                        .find(|p| p.id == id)
                        .is_none_or(|p| p.mods.iter().any(|m| m.shown.info.id == module));
                    if !readded
                        && state.installing.as_deref() != Some(&id)
                        && mods
                            .canonicalize()
                            .ok()
                            .and_then(|path| path.parent().map(Path::to_owned))
                            == home.canonicalize().ok()
                    {
                        let _ = fs::remove_file(path);
                    }
                }
                store
                    .state
                    .lock()
                    .unwrap()
                    .removing
                    .retain(|(profile, stem)| !(*profile == id && stems.contains(stem)));
                store.refresh_usage(&id);
            });
    }

    pub(super) fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        if !valid_profile_name(name) {
            return Err("Use a name of 1 to 32 characters.".into());
        }
        self.edit(id, |entry| {
            if entry.kind.is_vanilla() && name.trim().eq_ignore_ascii_case("Vanilla") {
                return Err("That profile name is already taken.".into());
            }
            entry.name = name.trim().into();
            Ok(())
        })
    }

    pub(super) fn remove(&self, id: &str) -> Result<(), String> {
        if !safe_id(id) {
            return Err("This profile can't be removed.".into());
        }
        let mut state = self.state.lock().unwrap();
        if state.installing.as_deref() == Some(id) {
            return Err("Wait for this profile to finish installing.".into());
        }
        let mut library = state.library.clone();
        let i = library
            .entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or("No such profile.")?;
        library.entries.remove(i);
        if library.selected.as_deref() == Some(id) {
            library.selected = None;
        }
        let home = profile_dir(&self.root, id);
        let mut moved = None;
        match fs::symlink_metadata(&home) {
            Ok(meta) => {
                let canonical = home.canonicalize().map_err(|e| e.to_string())?;
                let parent = self
                    .root
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .join("profiles");
                if !meta.is_dir() || canonical.parent() != Some(parent.as_path()) {
                    return Err(
                        "The profile folder is outside Meridian's profiles directory.".into(),
                    );
                }
                let mut nonce = [0; 8];
                getrandom::fill(&mut nonce)
                    .map_err(|_| "Could not reserve a deleted profile folder.")?;
                let trash = parent.join(format!(".removed-{:016x}", u64::from_ne_bytes(nonce)));
                fs::rename(&canonical, &trash).map_err(|e| e.to_string())?;
                moved = Some(trash);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        if let Err(error) = self.save(&mut state, library) {
            if let Some(trash) = &moved {
                fs::rename(trash, &home)
                    .map_err(|e| format!("{error} Folder recovery failed: {e}"))?;
            }
            return Err(error);
        }
        state.usage.remove(id);
        #[cfg(any(target_os = "android", test))]
        state.playtime.remove(id);
        state.errors.remove(id);
        drop(state);
        if let Some(trash) = moved {
            let _ = std::thread::Builder::new()
                .name("launcher-profile-cleanup".into())
                .spawn(move || {
                    let _ = fs::remove_dir_all(trash);
                });
        }
        Ok(())
    }

    /// The profile's built-in mods first, then its registry mods, then the non-builtin `.hmod`
    /// files in its folder the registry didn't put there, by mod id. The mods page draws and clicks
    /// by index into this list.
    pub(super) fn mods(&self, id: &str) -> Vec<ProfileMod> {
        let state = self.state.lock().unwrap();
        let entry = if id == VANILLA {
            None
        } else {
            let Some(entry) = state.library.entries.iter().find(|entry| entry.id == id) else {
                return Vec::new();
            };
            Some(entry)
        };
        let disk = self.local_mods(&state, id, entry);
        let mut mods: Vec<_> = disk.iter().filter(|m| m.builtin).cloned().collect();
        if let Some(entry) = entry {
            if entry.kind.is_vanilla() {
                return mods;
            }
            mods.extend(entry.mods.iter().map(|choice| choice.shown.clone()));
        }
        mods.extend(disk.into_iter().filter(|m| !m.builtin));
        mods
    }

    /// The mods in the profile's `horizon-mods/` that aren't the registry's (installed or being
    /// deleted), with their state in `horizon-mods.txt`.
    fn local_mods(&self, state: &State, id: &str, entry: Option<&Entry>) -> Vec<ProfileMod> {
        let home = profile_dir(&self.root, id);
        let stamp = |path: PathBuf| fs::metadata(path).and_then(|m| m.modified()).ok();
        let engine = engines::root(&self.root, entry.map_or(engines::MAIN, |e| &e.game));
        let (folder, list, builtins) = (
            stamp(home.join(mod_list::DIR)),
            stamp(home.join(mod_list::FILE)),
            stamp(engine.join(launch::BUILTIN_MODS_DIR)),
        );
        let mut scans = self.scans.lock().unwrap();
        if scans.get(id).is_none_or(|scan| {
            scan.folder != folder || scan.list != list || scan.builtins != builtins
        }) {
            let builtin_ids = launch::builtin_mod_ids(&engine);
            let found = scan_local(&home, &builtin_ids);
            scans.insert(
                id.to_owned(),
                Scan {
                    folder,
                    list,
                    builtins,
                    found,
                },
            );
        }
        scans[id]
            .found
            .iter()
            .filter(|(stem, m)| {
                let mod_id = &m.info.id;
                let in_registry = entry.is_some_and(|e| {
                    e.mods.iter().any(|choice| choice.shown.info.id == *mod_id)
                        || e.installed_mods.contains_key(mod_id)
                });
                !launch::is_hidden_builtin_mod(mod_id)
                    && !in_registry
                    && !state.removing.contains(&(id.to_owned(), stem.clone()))
            })
            .map(|(_, m)| m.clone())
            .collect()
    }

    /// Switches a local or built-in mod: `mod.<id>:true` or `:false` in `horizon-mods.txt`.
    fn enable_local(&self, profile: &str, id: &str, enabled: bool) -> Result<(), String> {
        let state = self.state.lock().unwrap();
        if state.installing.as_deref() == Some(profile) {
            return Err("Wait for this profile to finish installing.".into());
        }
        let entry = if profile == VANILLA {
            None
        } else {
            Some(
                state
                    .library
                    .entries
                    .iter()
                    .find(|entry| entry.id == profile)
                    .ok_or("No such editable profile.")?,
            )
        };
        if entry.is_some_and(|entry| entry.kind.is_vanilla()) {
            return Err(NAMED_VANILLA_MODS.into());
        }
        if !self
            .local_mods(&state, profile, entry)
            .iter()
            .any(|m| m.info.id == id)
        {
            return Err("No such mod in this profile.".into());
        }
        let home = profile_dir(&self.root, profile);
        let mut list = ModList::load(&home);
        if enabled {
            list.enabled.insert(id.into());
            list.disabled.remove(id);
        } else {
            list.enabled.remove(id);
            list.disabled.insert(id.into());
        }
        sources::write_file(&home.join(mod_list::FILE), list.serialize().as_bytes())?;
        self.scans.lock().unwrap().remove(profile);
        Ok(())
    }

    pub(super) fn enable(&self, profile: &str, id: &str, enabled: bool) -> Result<(), String> {
        self.reject_named_vanilla_mods(profile)?;
        let registry = self
            .state
            .lock()
            .unwrap()
            .library
            .entries
            .iter()
            .find(|entry| entry.id == profile)
            .is_some_and(|entry| entry.mods.iter().any(|c| c.shown.info.id == id));
        if !registry {
            return self.enable_local(profile, id, enabled);
        }
        self.edit(profile, |entry| {
            if entry.kind.is_vanilla() { return Err(NAMED_VANILLA_MODS.into()); }
            let choice = entry
                .mods
                .iter_mut()
                .find(|choice| choice.shown.info.id == id)
                .ok_or("No such mod in this profile.")?;
            choice.shown.enabled = enabled;
            choice.inherit = false;
            Ok(())
        })
    }

    pub(super) fn add(&self, profile: &str, id: &str) -> Result<(), String> {
        self.reject_named_vanilla_mods(profile)?;
        let game = self.game(profile);
        let choice = {
            let catalog = self.catalog.lock().unwrap();
            let index = catalog.fresh()?;
            let p = project(index, id, Kind::Mod)?;
            choice(
                p,
                newest(index, p, &game).ok_or("No compatible mod version.")?,
                false,
            )
        };
        self.edit(profile, |entry| {
            if entry.kind.is_vanilla() { return Err(NAMED_VANILLA_MODS.into()); }
            if !entry.mods.iter().any(|old| old.shown.info.id == id) {
                entry.mods.push(choice);
                entry.installed = false;
            }
            Ok(())
        })
    }

    /// Deletes an imported mod's file and its switch.
    fn remove_local(&self, profile: &str, id: &str) -> Result<(), String> {
        let state = self.state.lock().unwrap();
        if state.installing.as_deref() == Some(profile) {
            return Err("Wait for this profile to finish installing.".into());
        }
        let entry = if profile == VANILLA {
            None
        } else {
            Some(
                state
                    .library
                    .entries
                    .iter()
                    .find(|entry| entry.id == profile)
                    .ok_or("No such editable profile.")?,
            )
        };
        if !self
            .local_mods(&state, profile, entry)
            .iter()
            .any(|m| m.info.id == id && !m.builtin)
        {
            return Err("No such mod in this profile.".into());
        }
        let home = profile_dir(&self.root, profile);
        // Every file of that id: a second copy would come back as the same mod.
        for path in horizon_mod_package::find(&home.join(mod_list::DIR)) {
            if launch::read_local_manifest(&path).is_some_and(|m| m.id == id) {
                if path.is_dir() {
                    fs::remove_dir_all(&path)
                } else {
                    fs::remove_file(&path)
                }
                .map_err(|e| format!("Could not remove the mod: {e}"))?;
            }
        }
        let mut list = ModList::load(&home);
        list.enabled.remove(id);
        list.disabled.remove(id);
        sources::write_file(&home.join(mod_list::FILE), list.serialize().as_bytes())?;
        self.scans.lock().unwrap().remove(profile);
        drop(state);
        self.refresh_usage(profile);
        Ok(())
    }

    pub(super) fn remove_mod(&self, profile: &str, id: &str) -> Result<(), String> {
        self.reject_named_vanilla_mods(profile)?;
        let registry = self
            .state
            .lock()
            .unwrap()
            .library
            .entries
            .iter()
            .find(|entry| entry.id == profile)
            .is_some_and(|entry| entry.mods.iter().any(|c| c.shown.info.id == id));
        if !registry {
            return self.remove_local(profile, id);
        }
        self.edit(profile, |entry| {
            if entry.kind.is_vanilla() { return Err(NAMED_VANILLA_MODS.into()); }
            let before = entry.mods.len();
            entry.mods.retain(|choice| choice.shown.info.id != id);
            if entry.mods.len() == before {
                return Err("No such mod in this profile.".into());
            }
            Ok(())
        })
    }

    pub(super) fn import_mod(
        &self,
        profile: &str,
        path: &Path,
        name: &str,
    ) -> Result<crate::files::ImportedMod, String> {
        use crate::files::{self, ImportedMod};
        self.reject_named_vanilla_mods(profile)?;
        if fs::metadata(path)
            .map_err(|e| format!("Could not read mod file: {e}"))?
            .len()
            > files::MAX_PACK_BYTES
        {
            return Err("Mod file is larger than 512 MiB.".into());
        }
        // The incoming file and this exclusive staging file are private to the transfer worker.
        let staged = files::reserve_mod_staging(path.parent().ok_or("Invalid mod path.")?)?;
        let manifest = match files::prepare_mod(path, name, &staged) {
            Ok(manifest) => manifest,
            Err(error) => {
                let _ = fs::remove_file(&staged);
                return Err(error);
            }
        };
        let result = (|| {
            let mut state = self.state.lock().unwrap();
            if state.installing.as_deref() == Some(profile) {
                return Err("Wait for this profile to finish installing.".into());
            }
            if state
                .removing
                .contains(&(profile.to_owned(), manifest.id.clone()))
            {
                return Err("Wait for the previous mod removal to finish.".into());
            }
            if launch::builtin_mod_ids(&self.root).contains(&manifest.id) {
                return Err("Built-in mods cannot be replaced by an imported file.".into());
            }
            if let Some(error) = &state.loading_error {
                return Err(error.clone());
            }
            let mut library = state.library.clone();
            if profile != VANILLA {
                let entry = library
                    .entries
                    .iter_mut()
                    .find(|entry| entry.id == profile)
                    .ok_or("No such profile.")?;
                if entry.kind.is_vanilla() {
                    return Err(NAMED_VANILLA_MODS.into());
                }
                entry
                    .mods
                    .retain(|choice| choice.shown.info.id != manifest.id);
                entry.installed_mods.remove(&manifest.id);
            }
            let home = if profile == VANILLA {
                self.root.clone()
            } else {
                child_dir(&child_dir(&self.root, "profiles")?, profile)?
            };
            let dir = child_dir(&home, mod_list::DIR)?;
            let dest = dir.join(format!("{}.hmod", manifest.id));
            let backup = dir.join(format!("{}.hmod.import-backup", manifest.id));
            // An import that was killed mid-way left its backup behind: put the old mod back
            // when it is gone, or drop the stale backup when the new one made it in.
            if backup.exists() {
                if dest.exists() {
                    fs::remove_file(&backup).map_err(|e| format!("Could not clear backup: {e}"))?;
                } else {
                    fs::rename(&backup, &dest)
                        .map_err(|e| format!("Could not restore the earlier mod: {e}"))?;
                }
            }
            let list_path = home.join(mod_list::FILE);
            let previous_list = match fs::read(&list_path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("Could not read mod settings: {e}")),
            };
            let replacing = dest.exists();
            if replacing {
                fs::rename(&dest, &backup).map_err(|e| format!("Could not back up mod: {e}"))?;
            }
            let commit = (|| -> Result<(), String> {
                fs::rename(&staged, &dest).map_err(|e| format!("Could not install mod: {e}"))?;
                if !replacing {
                    let mut list = ModList::load(&home);
                    list.disabled.remove(&manifest.id);
                    list.enabled.insert(manifest.id.clone());
                    sources::write_file(&list_path, list.serialize().as_bytes())?;
                }
                if profile != VANILLA {
                    self.save(&mut state, library)?;
                }
                Ok(())
            })();
            if let Err(error) = commit {
                let rollback = (|| -> Result<(), String> {
                    if dest.exists() {
                        fs::remove_file(&dest).map_err(|e| e.to_string())?;
                    }
                    if replacing {
                        fs::rename(&backup, &dest).map_err(|e| e.to_string())?;
                    }
                    match previous_list {
                        Some(bytes) => sources::write_file(&list_path, &bytes)?,
                        None if list_path.exists() => {
                            fs::remove_file(&list_path).map_err(|e| e.to_string())?
                        }
                        None => {}
                    }
                    Ok(())
                })();
                return Err(match rollback {
                    Ok(()) => error,
                    Err(e) => format!("{error}; could not restore previous mod or settings: {e}"),
                });
            }
            if replacing {
                let _ = fs::remove_file(&backup);
            }
            self.scans.lock().unwrap().remove(profile);
            Ok(ImportedMod {
                id: manifest.id.clone(),
                name: if manifest.name.is_empty() {
                    manifest.id.clone()
                } else {
                    manifest.name.clone()
                },
            })
        })();
        let _ = fs::remove_file(staged);
        if result.is_ok() {
            self.refresh_usage(profile);
        }
        result
    }

    pub(super) fn search(&self, query: &str) {
        let mut state = self.catalog.lock().unwrap();
        let query = query.trim().to_lowercase();
        state.query = query;
        if let Some(index) = state.listed() {
            let found = state.results(index);
            state.search = ModSearch::Done(found);
        }
        if state.index.is_some() || state.fetching {
            return;
        }
        let first = state.stored.is_none();
        if first {
            state.search = ModSearch::Searching;
        }
        state.fetching = true;
        state.refresh_error = None;
        let catalog = self.catalog.clone();
        let worker = std::thread::Builder::new()
            .name("launcher-mod-registry".into())
            .spawn(move || {
                // The last run's list shows while the network answers.
                if first && let Some(index) = stored_index() {
                    let mut state = catalog.lock().unwrap();
                    state.search = ModSearch::Done(state.results(&index));
                    state.stored = Some(index);
                }
                let got = read_index(&agent(), &AtomicBool::new(false));
                let mut state = catalog.lock().unwrap();
                match got {
                    // A list is on screen: the UI thread swaps it.
                    Ok(index) if state.stored.is_some() => state.next = Some(index),
                    Ok(index) => {
                        state.search = ModSearch::Done(state.results(&index));
                        state.index = Some(index);
                        state.fetching = false;
                    }
                    Err(error) => {
                        if state.stored.is_some() {
                            state.refresh_error = Some(error);
                        } else {
                            state.search = ModSearch::Failed(error);
                        }
                        state.fetching = false;
                    }
                }
            });
        if let Err(e) = worker {
            state.fetching = false;
            if state.stored.is_none() {
                state.search = ModSearch::Failed(e.to_string());
            }
        }
    }

    /// Takes a fresh index that arrived while the stored list was on screen.
    pub(super) fn poll_search(&self) -> bool {
        let mut state = self.catalog.lock().unwrap();
        let Some(index) = state.next.take() else {
            return false;
        };
        let found = state.results(&index);
        state.search = ModSearch::Done(found);
        state.index = Some(index);
        state.stored = None;
        state.fetching = false;
        true
    }

    pub(super) fn search_stale(&self) -> bool {
        self.catalog.lock().unwrap().refresh_error.is_some()
    }

    pub(super) fn set_search_game(&self, game: &str) {
        let mut state = self.catalog.lock().unwrap();
        if state.game() == game {
            return;
        }
        state.game = game.into();
        if matches!(state.search, ModSearch::Done(_))
            && let Some(index) = state.listed()
        {
            let found = state.results(index);
            state.search = ModSearch::Done(found);
        }
    }

    pub(super) fn search_game_without_mods(&self) -> Option<String> {
        let state = self.catalog.lock().unwrap();
        let index = state.listed()?;
        results(index, "", state.game())
            .is_empty()
            .then(|| state.game().to_owned())
    }

    pub(super) fn mod_search(&self) -> ModSearch {
        self.catalog.lock().unwrap().search.clone()
    }

    // The cached index is independent of the current search query and already validated.
    pub(super) fn registry_mod_icon(&self, id: &str) -> Option<String> {
        self.catalog.lock().unwrap().listed()?.projects.iter()
            .find(|p| p.kind == Kind::Mod && p.id == id)?.icon.clone()
    }

    pub(super) fn begin(&self, id: &str) -> Result<Option<Entry>, String> {
        let mut state = self.state.lock().unwrap();
        if state.installing.is_some() {
            return Err("Wait for setup to finish.".into());
        }
        let entry = if id == VANILLA {
            None
        } else {
            if let Some(error) = &state.loading_error {
                return Err(error.clone());
            }
            Some(
                state
                    .library
                    .entries
                    .iter()
                    .find(|p| p.id == id)
                    .cloned()
                    .ok_or("No such profile.")?,
            )
        };
        if let Some(entry) = &entry {
            self.require(&entry.game)?;
        }
        state.installing = Some(id.into());
        state.errors.remove(id);
        Ok(entry)
    }

    pub(super) fn finish(&self, id: &str, result: &Result<(), String>, base_ready: bool) {
        let mut state = self.state.lock().unwrap();
        state.installing = None;
        if let Err(error) = result {
            state.errors.insert(id.into(), error.clone());
        }
        drop(state);
        if base_ready {
            self.refresh_usage(VANILLA);
        }
        if id != VANILLA && result.is_ok() {
            self.refresh_usage(id);
        }
    }

    pub(super) fn install(
        &self,
        mut entry: Entry,
        setup: &Mutex<Setup>,
        cancel: &AtomicBool,
        registry: impl FnOnce(&ureq::Agent, &AtomicBool) -> Result<Index, String>,
    ) -> Result<(), String> {
        if entry.kind.is_vanilla() {
            // Only common base preparation is needed; never invoke the registry/preset worker.
            return Ok(());
        }
        cancelled(cancel)?;
        let profiles = child_dir(&self.root, "profiles")?;
        let home = child_dir(&profiles, &entry.id)?;
        let downloads = child_dir(&home, ".meridian-downloads")?;
        let mods_dir = child_dir(&home, mod_list::DIR)?;
        let before = entry.installed_mods.clone();
        let mut installed = BTreeMap::new();
        // A mod already on disk as pinned needs no catalogue: one that has left it keeps working.
        let kept: Vec<bool> = entry
            .mods
            .iter()
            .map(|choice| {
                let id = &choice.shown.info.id;
                before.get(id) == Some(&choice.sha256)
                    && index::sha256_file(&mods_dir.join(format!("{id}.hmod"))).as_ref()
                        == Ok(&choice.sha256)
            })
            .collect();
        let pinned_pack = entry.preset.as_ref().filter(|_| !entry.preset_applied);
        if pinned_pack.is_none() && !kept.contains(&false) {
            installed.extend(
                entry
                    .mods
                    .iter()
                    .map(|choice| (choice.shown.info.id.clone(), choice.sha256.clone())),
            );
        } else {
            let agent = agent();
            stage(
                setup,
                Stage::Download,
                Some("Checking the mod registry".into()),
            );
            let index = registry(&agent, cancel)?;
            let pack = pinned_pack
                .map(|pin| resolve(&index, pin, Kind::Modpack, &entry.game))
                .transpose()?;
            let mods: Vec<_> = entry
                .mods
                .iter()
                .zip(&kept)
                .map(|(choice, kept)| {
                    let id = &choice.shown.info.id;
                    if *kept {
                        if index.revoked(id, &choice.sha256).is_some() {
                            return Err(format!(
                                "{id} {} is unavailable for this game.",
                                choice.shown.info.version
                            ));
                        }
                        return Ok(None);
                    }
                    resolve(
                        &index,
                        &Requirement {
                            id: id.clone(),
                            version: choice.shown.info.version.clone(),
                            sha256: choice.sha256.clone(),
                        },
                        Kind::Mod,
                        &entry.game,
                    )
                    .map(Some)
                })
                .collect::<Result<_, _>>()?;
            let total = mods
                .iter()
                .flatten()
                .map(|(_, v)| v.file.size)
                .sum::<u64>()
                .saturating_add(pack.map_or(0, |(_, v)| v.file.size));
            let mut done = 0u64;
            let started = Instant::now();
            let mut get = |p: &Project, v: &Version| {
                let bytes = checked_file(&agent, &index, p, v, &downloads, cancel, |current| {
                    *setup.lock().unwrap() = Setup::Running(Progress {
                        stage: Stage::Download,
                        done: (done + current).min(total),
                        total,
                        bytes_per_second: ((done + current) as f64
                            / started.elapsed().as_secs_f64().max(0.1))
                            as u64,
                        note: Some(format!("{} {}", p.name, v.version)),
                    });
                })?;
                done = done.saturating_add(v.file.size);
                Ok::<_, String>(bytes)
            };
            let pack_path = pack.map(|(p, v)| get(p, v)).transpose()?;
            let files = mods
                .iter()
                .map(|found| found.map(|(p, v)| get(p, v)).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            cancelled(cancel)?;
            stage(
                setup,
                Stage::Prepare,
                Some("Installing profile mods".into()),
            );
            if let Some(path) = &pack_path {
                let pack = Modpack::read(path)?;
                for m in entry.mods.iter_mut().filter(|m| m.inherit) {
                    if let Some(pm) = pack
                        .manifest
                        .mods
                        .iter()
                        .find(|pm| pm.id == m.shown.info.id)
                    {
                        m.shown.enabled = pm.on;
                    }
                    m.inherit = false;
                }
                apply_overrides(path, &home, &downloads)?;
                entry.preset_applied = true;
            }
            for (choice, file) in entry.mods.iter().zip(files) {
                let id = &choice.shown.info.id;
                let Some(file) = file else {
                    installed.insert(id.clone(), choice.sha256.clone());
                    continue;
                };
                let target = mods_dir.join(format!("{id}.hmod"));
                if target.exists() {
                    let current = index::sha256_file(&target)?;
                    if current != choice.sha256 && before.get(id) != Some(&current) {
                        return Err(format!("{id} was installed outside this profile manager."));
                    }
                    if current == choice.sha256 {
                        installed.insert(id.clone(), current);
                        continue;
                    }
                }
                sources::write_file(&target, &fs::read(file).map_err(|e| e.to_string())?)?;
                installed.insert(id.clone(), choice.sha256.clone());
            }
        }
        cancelled(cancel)?;
        for (id, sha) in &before {
            if installed.contains_key(id) || !launch::valid_mod_id(id) {
                continue;
            }
            let target = mods_dir.join(format!("{id}.hmod"));
            if index::sha256_file(&target).as_ref() == Ok(sha) {
                fs::remove_file(target).map_err(|e| e.to_string())?;
            }
        }
        write_enabled(&home, &before, &entry.mods)?;
        if entry.game == horizon_core::VANILLA_VERSION {
            launch::seed_builtin_mods(&engines::root(&self.root, &entry.game), &home);
        }
        entry.installed_mods = installed;
        entry.installed = true;
        let mut state = self.state.lock().unwrap();
        let mut library = state.library.clone();
        let slot = library
            .entries
            .iter_mut()
            .find(|p| p.id == entry.id)
            .ok_or("Profile was removed.")?;
        *slot = entry;
        self.save(&mut state, library)
    }
}

/// The `.hmod` files in `home`'s mods folder as mods: (file stem, mod) by mod id, from each
/// manifest's own id, switched on as `horizon-mods.txt` says. A file that isn't a readable mod
/// is left out.
fn scan_local(
    home: &Path,
    builtins: &std::collections::BTreeSet<String>,
) -> Vec<(String, ProfileMod)> {
    let on = ModList::load(home).enabled;
    let mut found = BTreeMap::new();
    for path in horizon_mod_package::find(&home.join(mod_list::DIR)) {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(m) = launch::read_local_manifest(&path) else {
            continue;
        };
        found.entry(m.id.clone()).or_insert_with(|| {
            let size = fs::metadata(&path).map_or(0, |meta| meta.len());
            let enabled = on.contains(&m.id);
            let is_builtin = builtins.contains(&m.id);
            let info = ModInfo {
                id: m.id,
                name: m.name,
                description: m.description,
                version: m.version,
                size,
            };
            (
                stem.to_owned(),
                ProfileMod {
                    info,
                    enabled,
                    local: !is_builtin,
                    builtin: is_builtin,
                },
            )
        });
    }
    found.into_values().collect()
}

/// Read the persisted type without opening Store (which seeds packages and starts workers).
pub(crate) fn stored_profile(root: &Path, profile: &str) -> Result<Option<(ProfileKind, String)>, String> {
    if profile == VANILLA {
        return Ok(Some((ProfileKind::Vanilla, engines::main_game())));
    }
    let raw = match fs::read(root.join("launcher-profiles.json")) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let library: Library = serde_json::from_slice(&raw)
        .map_err(|_| "The saved profile list could not be read.".to_owned())?;
    if !valid_library(&library) {
        return Err("The saved profile list could not be read.".into());
    }
    Ok(library.entries.into_iter().find(|entry| entry.id == profile).map(|entry| (entry.kind, entry.game)))
}

fn valid_library(library: &Library) -> bool {
    let mut ids = std::collections::BTreeSet::new();
    library.entries.iter().all(|p| {
        safe_id(&p.id)
            && ids.insert(p.id.as_str())
            && valid_profile_name(&p.name)
            && (!p.kind.is_vanilla()
                || (p.preset.is_none() && !p.preset_applied && p.mods.is_empty() && p.installed_mods.is_empty()))
            && p.mods
                .iter()
                .all(|m| launch::valid_mod_id(&m.shown.info.id))
            && p.installed_mods.keys().all(|id| launch::valid_mod_id(id))
    }) && library
        .selected
        .as_deref()
        .is_none_or(|id| ids.contains(id))
}

pub(crate) fn child_dir(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = parent.join(name);
    if fs::symlink_metadata(&dir).is_ok_and(|m| !m.file_type().is_dir()) {
        return Err("The profile folder is not a directory.".into());
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file_type = fs::symlink_metadata(&dir)
        .map_err(|e| e.to_string())?
        .file_type();
    let canonical = dir.canonicalize().map_err(|e| e.to_string())?;
    let parent = parent.canonicalize().map_err(|e| e.to_string())?;
    if !file_type.is_dir() || canonical.parent() != Some(parent.as_path()) {
        return Err("The profile's folder points outside its parent.".into());
    }
    Ok(canonical)
}

fn apply_overrides(path: &Path, home: &Path, downloads: &Path) -> Result<(), String> {
    let stage = child_dir(downloads, "overrides-stage")?;
    for written in Modpack::extract_overrides(path, &stage)? {
        let relative = written.strip_prefix(&stage).map_err(|e| e.to_string())?;
        let mut parent = home.to_path_buf();
        for component in relative.parent().into_iter().flat_map(Path::components) {
            let name = component
                .as_os_str()
                .to_str()
                .ok_or("Invalid override path.")?;
            parent = child_dir(&parent, name)?;
        }
        let target = parent.join(relative.file_name().ok_or("Missing override filename.")?);
        if !target.exists() {
            let data = fs::read(&written).map_err(|e| e.to_string())?;
            sources::write_file_unsynced(&target, &data)?;
        }
    }
    Ok(())
}

fn write_enabled(
    home: &Path,
    previous: &BTreeMap<String, String>,
    choices: &[Choice],
) -> Result<(), String> {
    let mut enabled = ModList::load(home);
    for id in previous
        .keys()
        .chain(choices.iter().map(|choice| &choice.shown.info.id))
    {
        enabled.enabled.remove(id);
        enabled.disabled.remove(id);
    }
    enabled.enabled.extend(
        choices
            .iter()
            .filter(|m| m.shown.enabled)
            .map(|m| m.shown.info.id.clone()),
    );
    sources::write_file(&home.join(mod_list::FILE), enabled.serialize().as_bytes())
}

pub(crate) fn safe_id(id: &str) -> bool {
    id != VANILLA
        && (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

pub(crate) fn folder_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let ty = entry.file_type().ok()?;
            if ty.is_dir() {
                Some(folder_bytes(&entry.path()))
            } else if ty.is_file() {
                Some(entry.metadata().ok()?.len())
            } else {
                None
            }
        })
        .sum()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_read(Duration::from_secs(20))
        .timeout_connect(Duration::from_secs(10))
        .build()
}

/// Always from the network: installs check their files against it.
pub(super) fn read_index(agent: &ureq::Agent, cancel: &AtomicBool) -> Result<Index, String> {
    let body = fetch(agent, INDEX, INDEX_CAP, cancel, |_| {})?;
    let index = parse_index(&body)?;
    horizon_core::disk_cache::store(INDEX, &body);
    Ok(index)
}

fn parse_index(body: &[u8]) -> Result<Index, String> {
    Index::parse(std::str::from_utf8(body).map_err(|_| "Invalid registry text.")?)
}

/// What [`read_index`] last read, for the list only.
fn stored_index() -> Option<Index> {
    let body = horizon_core::disk_cache::load(INDEX).filter(|b| b.len() as u64 <= INDEX_CAP)?;
    parse_index(&body).ok()
}

fn newest<'a>(index: &Index, project: &'a Project, game: &str) -> Option<&'a Version> {
    index.installable(project, game)
}

fn missing_registry_project_error(id: &str, windows: bool) -> String {
    if windows {
        format!("{id} is not in the Meridian registry.")
    } else {
        format!("{id} is not in the Android-compatible registry.")
    }
}

fn project<'a>(index: &'a Index, id: &str, kind: Kind) -> Result<&'a Project, String> {
    index
        .project(id)
        .filter(|p| p.kind == kind)
        .ok_or_else(|| missing_registry_project_error(id, cfg!(windows)))
}

fn resolve<'a>(
    index: &'a Index,
    pin: &Requirement,
    kind: Kind,
    game: &str,
) -> Result<(&'a Project, &'a Version), String> {
    let project = project(index, &pin.id, kind)?;
    let version = project
        .versions
        .iter()
        .find(|v| {
            v.version == pin.version
                && v.game == game
                && v.capabilities.unknown().is_empty()
                && v.file.sha256 == pin.sha256
                && index.revoked(&project.id, &v.file.sha256).is_none()
        })
        .ok_or_else(|| format!("{} {} is unavailable for this game.", pin.id, pin.version))?;
    Ok((project, version))
}

fn pin(p: &Project, v: &Version) -> Requirement {
    Requirement {
        id: p.id.clone(),
        version: v.version.clone(),
        sha256: v.file.sha256.clone(),
    }
}

fn info(p: &Project, v: &Version) -> ModInfo {
    ModInfo {
        id: p.id.clone(),
        name: p.name.clone(),
        description: p.summary.clone(),
        version: v.version.clone(),
        size: v.file.size,
    }
}

fn choice(p: &Project, v: &Version, inherit: bool) -> Choice {
    Choice {
        shown: ProfileMod {
            info: info(p, v),
            enabled: true,
            local: false,
            builtin: false,
        },
        sha256: v.file.sha256.clone(),
        inherit,
    }
}

fn results(index: &Index, query: &str, game: &str) -> Vec<ModInfo> {
    index
        .projects
        .iter()
        .filter_map(|project| {
            if project.kind != Kind::Mod
                || ![&project.id, &project.name, &project.summary]
                    .iter()
                    .any(|s| s.to_lowercase().contains(query))
            {
                return None;
            }
            newest(index, project, game).map(|version| info(project, version))
        })
        .collect()
}

fn checked_file(
    agent: &ureq::Agent,
    registry: &Index,
    project: &Project,
    version: &Version,
    dir: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<PathBuf, String> {
    cancelled(cancel)?;
    let path = dir.join(&version.file.name);
    if index::check_file(registry, project, version, &path).is_ok() {
        progress(version.file.size);
        return Ok(path);
    }
    let mut received = 0;
    let bytes = fetch(agent, &version.file.url, version.file.size, cancel, |n| {
        received += n;
        progress(received);
    })?;
    let pending = path.with_extension("pending");
    sources::write_file(&pending, &bytes)?;
    if let Err(error) = index::check_file(registry, project, version, &pending) {
        let _ = fs::remove_file(&pending);
        return Err(error);
    }
    fs::rename(&pending, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-profiles-{:016x}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir(&root).unwrap();
        root
    }

    #[test]
    fn import_mod_recovers_a_leftover_backup() {
        use std::io::Write;
        let root = scratch();
        let hmod = root.join("demo.hmod");
        let mut zip = zip::ZipWriter::new(fs::File::create(&hmod).unwrap());
        zip.start_file("horizon-mod.toml", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(
            b"id = \"demo_mod\"\nname = \"Demo\"\nversion = \"1.0.0\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n",
        )
        .unwrap();
        zip.finish().unwrap();
        let dir = root.join(mod_list::DIR);
        fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("demo_mod.hmod");
        let backup = dir.join("demo_mod.hmod.import-backup");
        let store = Store::new(root.clone());
        // Killed after the backup rename: the live mod is missing.
        fs::write(&backup, b"old").unwrap();
        store.import_mod(VANILLA, &hmod, "demo.hmod").unwrap();
        assert!(dest.is_file() && !backup.exists());
        // Killed after the new mod landed: both exist.
        fs::write(&backup, b"old").unwrap();
        store.import_mod(VANILLA, &hmod, "demo.hmod").unwrap();
        assert!(dest.is_file() && !backup.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn profile_creation_install_rename_and_deletion_keep_vanilla_worlds() {
        let root = scratch();
        let vanilla = root.join("saves/Vanilla");
        fs::create_dir_all(&vanilla).unwrap();
        fs::write(vanilla.join("level.dat"), b"vanilla").unwrap();
        let store = Store::new(root.clone());
        let id = store.create("First project", None, &[], engines::BUILT).unwrap();
        assert_eq!(id, "first-project");
        assert_eq!(store.selected(), id);
        assert!(store.select("../saves").is_err());
        assert!(store.remove(VANILLA).is_err());
        let entry = store.begin(&id).unwrap().unwrap();
        let setup = Mutex::new(Setup::Needed);
        let result = store.install(entry, &setup, &AtomicBool::new(false), read_index);
        assert!(result.is_ok(), "{result:?}");
        store.finish(&id, &result, true);
        let profile = profile_dir(&root, &id);
        let world = profile.join("saves/Isolated");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), b"custom").unwrap();
        store.recount(&id);
        store.rename(&id, "Renamed").unwrap();
        let list = store.list(&|_| true, Setup::Ready);
        assert_eq!(list[0].worlds, 1);
        assert_eq!(list[1].worlds, 1);
        assert_eq!(list[1].name, "Renamed");
        assert_eq!(list[1].state, ProfileState::Installed);
        let restored = Store::new(root.clone());
        assert_eq!(restored.selected(), id);
        restored.remove(&id).unwrap();
        assert_eq!(restored.selected(), VANILLA);
        assert!(!profile.exists());
        assert_eq!(fs::read(vanilla.join("level.dat")).unwrap(), b"vanilla");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn registry_artwork_is_exact_id_and_independent_of_result_query() {
        let root = scratch();
        let mut catalog = Index::parse(include_str!(
            "../../../horizon-mod-package/tests/index/index-v1.json"
        )).unwrap();
        let mod_project = catalog.projects.iter_mut().find(|p| p.kind == Kind::Mod).unwrap();
        mod_project.icon = Some("https://example.invalid/registry-icon.png".into());
        let id = mod_project.id.clone();
        let name = mod_project.name.clone();
        let store = Store::new(root.clone());
        {
            let mut state = store.catalog.lock().unwrap();
            state.index = Some(catalog);
            state.query = "other query".into();
            state.search = ModSearch::Done(vec![]);
        }
        assert_eq!(store.registry_mod_icon(&id).as_deref(), Some("https://example.invalid/registry-icon.png"));
        assert_eq!(store.registry_mod_icon("not-the-id"), None);
        if name != id { assert_eq!(store.registry_mod_icon(&name), None); }
        assert_eq!(store.mod_search(), ModSearch::Done(vec![]));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn checked_pack_installs_toggles_and_removes_a_registry_mod() {
        let root = scratch();
        let catalog = Index::parse(include_str!(
            "../../../horizon-mod-package/tests/index/index-v1.json"
        ))
        .unwrap();
        let store = Store::new(root.clone());
        store.catalog.lock().unwrap().index = Some(catalog.clone());
        let id = store.create("With a pack", Some("cozy"), &[], engines::BUILT).unwrap();
        let home = profile_dir(&root, &id);
        let cache = home.join(".meridian-downloads");
        fs::create_dir_all(&cache).unwrap();
        fs::write(
            cache.join("cozy-1.0.0.hpack"),
            include_bytes!("../../../horizon-mod-package/tests/index/cozy-1.0.0.hpack"),
        )
        .unwrap();
        fs::write(
            cache.join("coords_hud-0.1.0.hmod"),
            include_bytes!("../../../horizon-mod-package/tests/index/coords_hud-0.1.0.hmod"),
        )
        .unwrap();
        let entry = store.begin(&id).unwrap().unwrap();
        let setup = Mutex::new(Setup::Needed);
        let result = store.install(entry, &setup, &AtomicBool::new(false), |_, _| Ok(catalog));
        assert!(result.is_ok(), "{result:?}");
        store.finish(&id, &result, true);
        let module = home.join(mod_list::DIR).join("coords_hud.hmod");
        assert!(module.is_file());
        assert_eq!(store.mods(&id)[0].info.id, "coords_hud");
        // Its file is the registry's, not a local mod listed a second time.
        assert_eq!(store.mods(&id).len(), 1);
        store.enable(&id, "coords_hud", false).unwrap();
        assert!(!ModList::load(&home).enabled.contains("coords_hud"));
        store.enable(&id, "coords_hud", true).unwrap();
        assert!(ModList::load(&home).enabled.contains("coords_hud"));
        store.remove_mod(&id, "coords_hud").unwrap();
        assert!(!ModList::load(&home).enabled.contains("coords_hud"));
        assert!(store.mods(&id).is_empty());
        for _ in 0..50 {
            if !module.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!module.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_hmod_in_the_mods_folder_is_a_local_mod_with_its_own_switch() {
        let root = scratch();
        let store = Store::new(root.clone());
        let id = store.create("Local", None, &[], engines::BUILT).unwrap();
        let home = profile_dir(&root, &id);
        let manifest = "id = \"logical_zoom\"
name = \"Logical Zoom\"
version = \"1.2.0\"
api = \"0.2\"
capabilities = [\"registries\"]
";
        let file = home.join(mod_list::DIR).join("zoom-1.2.0.hmod");
        sources::write_file(
            &file,
            &horizon_mod_package::Package::write_files(manifest, &[]).unwrap(),
        )
        .unwrap();
        // Not a mod: left out.
        fs::write(file.with_file_name("junk.hmod"), b"not a zip").unwrap();
        let mods = store.mods(&id);
        assert_eq!(mods.len(), 1);
        let zoom = &mods[0];
        assert!(zoom.local && !zoom.builtin && !zoom.enabled);
        assert_eq!(zoom.info.id, "logical_zoom");
        assert_eq!(zoom.info.name, "Logical Zoom");
        assert_eq!(zoom.info.version, "1.2.0");
        let on = |on: &str| {
            fs::read_to_string(home.join(mod_list::FILE))
                .unwrap()
                .contains(on)
        };
        store.enable(&id, "logical_zoom", true).unwrap();
        assert!(on("mod.logical_zoom:true") && store.mods(&id)[0].enabled);
        store.enable(&id, "logical_zoom", false).unwrap();
        assert!(on("mod.logical_zoom:false") && !store.mods(&id)[0].enabled);
        assert!(store.enable(&id, "missing", true).is_err());
        // Remove deletes an imported mod's file and its switch.
        assert!(store.remove_mod(&id, "missing").is_err());
        store.remove_mod(&id, "logical_zoom").unwrap();
        assert!(!file.exists() && store.mods(&id).is_empty());
        assert!(!on("mod.logical_zoom"));
        assert!(file.with_file_name("junk.hmod").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn mods_on_disk_need_no_catalogue_and_an_undone_change_is_playable() {
        let root = scratch();
        let catalog = Index::parse(include_str!(
            "../../../horizon-mod-package/tests/index/index-v1.json"
        ))
        .unwrap();
        // A deleted profile's folder a closed launcher left behind goes at the next start.
        let stale = root.join("profiles/.removed-00");
        fs::create_dir_all(stale.join("saves")).unwrap();
        // So do the folders of killed world imports, and only those.
        let imports = [".import-00000000000000af", "profiles/one/.import-0123456789abcdef"];
        let kept = [".import-mine", "profiles/one/saves/.import-0123456789abcdef"];
        for folder in imports.iter().chain(&kept) {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let store = Store::new(root.clone());
        for _ in 0..100 {
            if !stale.exists() && imports.iter().all(|folder| !root.join(folder).exists()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!stale.exists());
        assert!(imports.iter().all(|folder| !root.join(folder).exists()));
        assert!(kept.iter().all(|folder| root.join(folder).exists()));
        store.catalog.lock().unwrap().index = Some(catalog.clone());
        let state_of = |id: &str| {
            store
                .list(&|_| true, Setup::Ready)
                .into_iter()
                .find(|p| p.id == id)
                .unwrap()
                .state
        };
        // Nothing to fetch: installed as it is made.
        let empty = store.create("Empty", None, &[], engines::BUILT).unwrap();
        assert!(matches!(state_of(&empty), ProfileState::Installed));
        let id = store.create("Delisted", Some("cozy"), &[], engines::BUILT).unwrap();
        let cache = profile_dir(&root, &id).join(".meridian-downloads");
        fs::create_dir_all(&cache).unwrap();
        fs::write(
            cache.join("cozy-1.0.0.hpack"),
            include_bytes!("../../../horizon-mod-package/tests/index/cozy-1.0.0.hpack"),
        )
        .unwrap();
        fs::write(
            cache.join("coords_hud-0.1.0.hmod"),
            include_bytes!("../../../horizon-mod-package/tests/index/coords_hud-0.1.0.hmod"),
        )
        .unwrap();
        let setup = Mutex::new(Setup::Needed);
        let install = |catalog: Index| {
            let entry = store.begin(&id).unwrap().unwrap();
            let result = store.install(entry, &setup, &AtomicBool::new(false), |_, _| Ok(catalog));
            store.finish(&id, &result, true);
            result
        };
        install(catalog.clone()).unwrap();
        let mut delisted = catalog;
        delisted.projects.retain(|p| p.id != "coords_hud");
        {
            let mut state = store.state.lock().unwrap();
            let entry = state.library.entries.iter_mut().find(|p| p.id == id).unwrap();
            let mut other = entry.mods[0].clone();
            other.shown.info.id = "other".into();
            entry.mods.push(other);
            entry.installed = false;
        }
        // Only the new mod is looked up, not the delisted one already on disk.
        let error = install(delisted).unwrap_err();
        assert!(error.starts_with("other "), "{error}");
        store.remove_mod(&id, "other").unwrap();
        assert!(matches!(state_of(&id), ProfileState::Installed));
        assert!(ModList::load(&profile_dir(&root, &id)).enabled.contains("coords_hud"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn builtin_mod_seeds_into_vanilla_and_profiles_on_by_default_and_respects_off_switch() {
        let root = scratch();
        let hmod = |id: &str, name: &str, version: &str| {
            let manifest = format!(
                "id = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n"
            );
            horizon_mod_package::Package::write_files(&manifest, &[]).unwrap()
        };
        let builtin_file = root
            .join(launch::BUILTIN_MODS_DIR)
            .join("logical_zoom.hmod");
        sources::write_file(
            &builtin_file,
            &hmod("logical_zoom", "Logical Zoom", "0.1.0"),
        )
        .unwrap();
        let hidden_file = root
            .join(launch::BUILTIN_MODS_DIR)
            .join("meridian_bedrock_hud.hmod");
        sources::write_file(
            &hidden_file,
            &hmod("meridian_bedrock_hud", "Meridian Bedrock HUD", "0.1.0"),
        )
        .unwrap();

        let store = Store::new(root.clone());
        let vanilla_mods = store.mods(VANILLA);
        assert_eq!(vanilla_mods.len(), 1);
        assert_eq!(vanilla_mods[0].info.id, "logical_zoom");
        assert!(vanilla_mods[0].builtin && !vanilla_mods[0].local && vanilla_mods[0].enabled);
        assert!(ModList::load(&root).enabled.contains("logical_zoom"));
        assert!(
            ModList::load(&root)
                .enabled
                .contains("meridian_bedrock_hud")
        );

        // Turning a built-in mod OFF writes mod.logical_zoom:false and stays off across re-seeding.
        store.enable(VANILLA, "logical_zoom", false).unwrap();
        assert!(!store.mods(VANILLA)[0].enabled);
        assert!(ModList::load(&root).disabled.contains("logical_zoom"));
        assert!(store.remove_mod(VANILLA, "logical_zoom").is_err());

        // Updating the built-in .hmod refreshes the profile's copy without flipping the OFF switch.
        sources::write_file(
            &builtin_file,
            &hmod("logical_zoom", "Logical Zoom", "0.2.0"),
        )
        .unwrap();
        let store = Store::new(root.clone());
        let vanilla_mods = store.mods(VANILLA);
        assert_eq!(vanilla_mods[0].info.version, "0.2.0");
        assert!(!vanilla_mods[0].enabled);

        // New profiles seed the built-in mod ON by default and list it before registry mods.
        // Theirs are their engine's (the same folder on 26.3).
        let engine = engines::root(&root, engines::BUILT).join(launch::BUILTIN_MODS_DIR);
        for file in [&builtin_file, &hidden_file] {
            let bytes = fs::read(file).unwrap();
            sources::write_file(&engine.join(file.file_name().unwrap()), &bytes).unwrap();
        }
        let catalog = Index::parse(include_str!(
            "../../../horizon-mod-package/tests/index/index-v1.json"
        ))
        .unwrap();
        store.catalog.lock().unwrap().index = Some(catalog.clone());
        let pid = store.create("With Pack", Some("cozy"), &[], engines::BUILT).unwrap();
        let mods = store.mods(&pid);
        assert_eq!(mods[0].info.id, "logical_zoom");
        assert!(mods[0].builtin && mods[0].enabled);
        assert_eq!(mods[1].info.id, "coords_hud");
        assert!(!mods[1].builtin);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn registry_filters_native_and_enforces_exact_dependency_hashes() {
        let hash = "a".repeat(64);
        let item = |id: &str, kind: &str| {
            serde_json::json!({
                "id": id, "kind": kind, "name": id, "summary": "test", "license": "MIT", "source": "https://example.test",
                "versions": [{
                    "version": "1.0.0", "api": "0.2", "game": engines::BUILT, "side": "client",
                    "capabilities": ["registries"],
                    "file": {
                        "name": format!("{id}-1.0.0.hmod"), "url": format!("{}/{id}-1.0.0.hmod", index::FILE_HOST.trim_end_matches('/')),
                        "size": 42, "sha256": hash
                    }
                }]
            })
        };
        let mut catalog = Index::default();
        catalog.projects = vec![
            serde_json::from_value(item("contentmod", "mod")).unwrap(),
            serde_json::from_value(item("native_test", "native-mod")).unwrap(),
        ];
        assert_eq!(
            results(&catalog, "", engines::BUILT)
                .iter()
                .map(|info| info.id.as_str())
                .collect::<Vec<_>>(),
            ["contentmod"]
        );
        let p = project(&catalog, "contentmod", Kind::Mod).unwrap();
        let v = newest(&catalog, p, engines::BUILT).unwrap();
        let mut requirement = pin(p, v);
        assert!(resolve(&catalog, &requirement, Kind::Mod, engines::BUILT).is_ok());
        requirement.sha256 = "b".repeat(64);
        assert!(resolve(&catalog, &requirement, Kind::Mod, engines::BUILT).is_err());
    }

    #[test]
    fn sunrise_content_import_uses_transaction_and_rejects_unsafe_packages() {
        use std::io::Write;
        let root = scratch();
        let store = Store::new(root.clone());
        let id = store.create("Sunrise", None, &[], engines::BUILT).unwrap();
        let input = root.join("incoming.zip");
        let manifest = "id='demo'\nname='Demo'\nversion='1.0.0'\n";
        let make = |entries: &[(&str, &[u8])]| {
            let mut zip = zip::ZipWriter::new(fs::File::create(&input).unwrap());
            for (path, bytes) in entries {
                zip.start_file(*path, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
        };
        make(&[
            ("sunrise-mod.toml", manifest.as_bytes()),
            (
                "data/demo/sunrise/block/test.json",
                br#"{"template":"minecraft:stone"}"#,
            ),
        ]);
        let original = fs::read(&input).unwrap();
        assert_eq!(
            crate::files::classify_staged_file(&input, "incoming.zip", &root)
                .unwrap()
                .kind,
            crate::ImportKind::Mod
        );
        store.import_mod(&id, &input, "incoming.zip").unwrap();
        assert_eq!(fs::read(&input).unwrap(), original);
        let dest = profile_dir(&root, &id)
            .join(mod_list::DIR)
            .join("demo.hmod");
        let list = profile_dir(&root, &id).join(mod_list::FILE);
        fs::write(&list, b"mod.demo:false\n").unwrap();
        store.import_mod(&id, &input, "incoming.smod").unwrap();
        assert_eq!(fs::read(&list).unwrap(), b"mod.demo:false\n");
        let horizon_manifest = format!("{manifest}api='0.2'\ncapabilities=['registries']\n");
        let hmod = horizon_mod_package::Package::write_files(&horizon_manifest, &[]).unwrap();
        fs::write(&input, &hmod).unwrap();
        store.import_mod(&id, &input, "incoming.hmod").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), hmod);
        assert_eq!(fs::read(&list).unwrap(), b"mod.demo:false\n");
        fs::write(&input, &original).unwrap();
        store.import_mod(&id, &input, "incoming.smod").unwrap();
        assert_eq!(fs::read(&list).unwrap(), b"mod.demo:false\n");
        let saved = fs::read(&dest).unwrap();
        let package = horizon_mod_package::Package::read(&dest).unwrap();
        let content =
            horizon_mod_package::content::Content::read(&dest, &package.manifest).unwrap();
        assert_eq!(content.blocks.len(), 1);
        let native = format!("{manifest}[native]\ngame='{}'\n", engines::BUILT);
        for entries in [
            vec![("sunrise-mod.toml", native.as_bytes())],
            vec![
                ("sunrise-mod.toml", manifest.as_bytes()),
                ("horizon-mod.toml", manifest.as_bytes()),
            ],
            vec![
                ("sunrise-mod.toml", manifest.as_bytes()),
                ("../escape", b"x".as_slice()),
            ],
        ] {
            make(&entries);
            assert!(store.import_mod(&id, &input, "incoming.smod").is_err());
            assert_eq!(fs::read(&dest).unwrap(), saved);
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_mod_import_does_not_touch_installing_profile() {
        let root = scratch();
        let store = Store::new(root.clone());
        let id = store.create("Busy", None, &[], engines::BUILT).unwrap();
        let staged = root.join("incoming.hmod");
        let manifest = "id = \"demo\"\nname = \"Demo\"\nversion = \"1.0.0\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n";
        fs::write(
            &staged,
            horizon_mod_package::Package::write_files(manifest, &[]).unwrap(),
        )
        .unwrap();
        store.begin(&id).unwrap();
        assert!(
            store
                .import_mod(&id, &staged, "demo.hmod")
                .unwrap_err()
                .contains("finish installing")
        );
        assert!(
            !profile_dir(&root, &id)
                .join(mod_list::DIR)
                .join("demo.hmod")
                .exists()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_mod_import_restores_previous_file_when_profile_save_fails() {
        let root = scratch();
        let store = Store::new(root.clone());
        let id = store.create("Save failure", None, &[], engines::BUILT).unwrap();
        let home = profile_dir(&root, &id);
        let mods = home.join(mod_list::DIR);
        fs::create_dir_all(&mods).unwrap();
        let dest = mods.join("demo.hmod");
        fs::write(&dest, b"old mod").unwrap();
        let list = home.join(mod_list::FILE);
        fs::write(&list, b"mod.demo:false\n").unwrap();
        let staged = root.join("incoming.hmod");
        let manifest = "id = \"demo\"\nname = \"Demo\"\nversion = \"1.0.0\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n";
        fs::write(
            &staged,
            horizon_mod_package::Package::write_files(manifest, &[]).unwrap(),
        )
        .unwrap();
        fs::remove_file(root.join("launcher-profiles.json")).unwrap();
        fs::create_dir(root.join("launcher-profiles.json")).unwrap();
        assert!(store.import_mod(&id, &staged, "demo.hmod").is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"old mod");
        assert_eq!(fs::read(&list).unwrap(), b"mod.demo:false\n");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_mod_import_clears_stale_scan_and_conflicting_registry_entry() {
        let root = scratch();
        let catalog = Index::parse(include_str!(
            "../../../horizon-mod-package/tests/index/index-v1.json"
        ))
        .unwrap();
        let store = Store::new(root.clone());
        store.catalog.lock().unwrap().index = Some(catalog.clone());
        let id = store
            .create("Conflicted", None, &["coords_hud".into()], engines::BUILT)
            .unwrap();
        let home = profile_dir(&root, &id);
        let cache = home.join(".meridian-downloads");
        fs::create_dir_all(&cache).unwrap();
        fs::write(
            cache.join("coords_hud-0.1.0.hmod"),
            include_bytes!("../../../horizon-mod-package/tests/index/coords_hud-0.1.0.hmod"),
        )
        .unwrap();
        let entry = store.begin(&id).unwrap().unwrap();
        let setup = Mutex::new(Setup::Needed);
        let res = store.install(entry, &setup, &AtomicBool::new(false), |_, _| Ok(catalog));
        assert!(res.is_ok(), "{res:?}");
        store.finish(&id, &res, true);

        // Prime the scan cache first, then replace with a locally imported version of coords_hud.
        assert_eq!(store.mods(&id).len(), 1);
        assert!(!store.mods(&id)[0].local);
        let staged = root.join("local_coords.hmod");
        let local_manifest = "id = \"coords_hud\"
name = \"Coordinates HUD Local\"
version = \"9.9.9\"
api = \"0.2\"
capabilities = [\"registries\"]
";
        fs::write(
            &staged,
            horizon_mod_package::Package::write_files(local_manifest, &[]).unwrap(),
        )
        .unwrap();
        let imported = store.import_mod(&id, &staged, "local_coords.hmod").unwrap();
        assert_eq!(imported.id, "coords_hud");

        let mods = store.mods(&id);
        assert_eq!(mods.len(), 1);
        assert!(mods[0].local);
        assert_eq!(mods[0].info.name, "Coordinates HUD Local");
        assert_eq!(mods[0].info.version, "9.9.9");
        let listed = store.list(&|_| true, Setup::Ready);
        assert_eq!(listed.iter().find(|p| p.id == id).unwrap().mods, 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_registry_project_error_matches_platform() {
        let win = missing_registry_project_error("sodium", true);
        assert!(!win.contains("Android"));
        assert!(win.contains("Meridian registry"));
        let android = missing_registry_project_error("sodium", false);
        assert_eq!(android, "sodium is not in the Android-compatible registry.");
    }
}
#[cfg(test)]
mod named_vanilla_tests {
use super::*;
use crate::launch::NamedVanillaTestRoot;

#[test]
fn named_vanilla_store_persists_a_distinct_owner_while_legacy_remains_modded() {
    let scratch = NamedVanillaTestRoot::new();
    let root = scratch.path();
    let store = Store::new(root.to_path_buf());
    let legacy = store.create("Legacy empty modded", None, &[], engines::BUILT).unwrap();
    let id = store.create_named_vanilla("Quiet Vanilla", engines::BUILT).unwrap();
    assert_ne!(id, crate::VANILLA);
    assert_eq!(store.kind(&id), ProfileKind::Vanilla);
    assert_eq!(store.kind(&legacy), ProfileKind::Modded);
    assert_eq!(store.kind(crate::VANILLA), ProfileKind::Vanilla);
    assert_eq!(store.selected(), id);
    let home = profile_dir(root, &id);
    assert_eq!(home, root.join("profiles").join(&id));
    assert!(home.is_dir());
    assert_eq!(profile_dir(root, crate::VANILLA), root);
    for leaf in ["saves/My World", "resourcepacks", "shaderpacks"] {
        fs::create_dir_all(home.join(leaf)).unwrap();
        fs::write(home.join(leaf).join("fixture"), b"only this instance").unwrap();
        assert!(!root.join(leaf).join("fixture").exists());
        assert!(!profile_dir(root, &legacy).join(leaf).join("fixture").exists());
    }
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("launcher-profiles.json")).unwrap()).unwrap();
    assert!(saved["entries"][0].get("kind").is_none());
    assert_eq!(saved["entries"][1]["kind"], "vanilla");
    let reopened = Store::new(root.to_path_buf());
    assert_eq!(reopened.kind(&legacy), ProfileKind::Modded);
    assert_eq!(reopened.kind(&id), ProfileKind::Vanilla);
    let profile = reopened.list(&|_| true, Setup::Ready).into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(profile.mods, 0);
    assert_eq!(profile.state, ProfileState::Installed);
    assert!(reopened.create_named_vanilla("quiet vanilla", engines::BUILT).is_err());
    assert!(reopened.create_named_vanilla("Vanilla", engines::BUILT).is_err());
    assert!(reopened.rename(crate::VANILLA, "Not the root").is_err());
    assert!(reopened.remove(crate::VANILLA).is_err());
    reopened.rename(&id, "New Name").unwrap();
    assert_eq!(reopened.kind(&id), ProfileKind::Vanilla);
    assert!(home.join("saves/My World/fixture").is_file());
}

#[test]
fn named_vanilla_store_rejects_mod_actions_before_reading_external_files() {
    let scratch = NamedVanillaTestRoot::new();
    let root = scratch.path();
    let store = Store::new(root.to_path_buf());
    let id = store.create_named_vanilla("Read only mods", engines::BUILT).unwrap();
    let no_file = root.join("does-not-exist.hmod");
    let before = fs::read(root.join("launcher-profiles.json")).unwrap();
    assert_eq!(store.add(&id, "unsupported").unwrap_err(), NAMED_VANILLA_MODS);
    assert_eq!(store.enable(&id, "unsupported", true).unwrap_err(), NAMED_VANILLA_MODS);
    assert_eq!(store.remove_mod(&id, "unsupported").unwrap_err(), NAMED_VANILLA_MODS);
    assert_eq!(store.import_mod(&id, &no_file, "unsupported.hmod").unwrap_err(), NAMED_VANILLA_MODS);
    assert_eq!(fs::read(root.join("launcher-profiles.json")).unwrap(), before);
    assert!(!no_file.exists());
}

}

#[cfg(test)]
mod game_tests {
    use super::*;
    use crate::launch::NamedVanillaTestRoot;

    #[test]
    fn saved_profiles_without_a_game_are_the_main_game_and_stay_readable_by_older_releases() {
        let temp = NamedVanillaTestRoot::new();
        let file = temp.path().join("launcher-profiles.json");
        fs::write(&file, br#"{"entries":[{"id":"old","name":"Old","installed":true,"mods":[]}],"selected":"old"}"#).unwrap();
        let mut store = Store::new(temp.path().into());
        store.games = vec![engines::MAIN];
        assert_eq!(store.game("old"), engines::MAIN);
        assert_eq!(store.game(VANILLA), engines::MAIN);
        store.rename("old", "Older").unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("\"game\""));

        let other = engines::other().game;
        assert!(store.create("New", None, &[], other).is_err(), "not offered");
        store.games.push(other);
        let id = store.create("New", None, &[], other).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains(&format!("\"game\":\"{other}\"")));
        assert_eq!(Store::new(temp.path().into()).game(&id), other);
    }

    /// On a phone the launcher is one engine's library and a profile's game may be the other's.
    #[test]
    fn a_vanilla_profile_of_the_other_game_keeps_that_games_built_in_mods() {
        let temp = NamedVanillaTestRoot::new();
        let (root, other) = (temp.path(), engines::other().game);
        let engine = engines::root(root, other);
        let carry = |to: &Path, version: &str| {
            let manifest = format!(
                "id = \"logical_zoom\"\nname = \"Zoom\"\nversion = \"{version}\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n"
            );
            let bytes = horizon_mod_package::Package::write_files(&manifest, &[]).unwrap();
            sources::write_file(&to.join(launch::BUILTIN_MODS_DIR).join("logical_zoom.hmod"), &bytes).unwrap();
        };
        carry(root, "1.0.0");
        carry(&engine, "2.0.0");
        let mut store = Store::new(root.into());
        store.games.push(other);
        let id = store.create_named_vanilla("Quiet", other).unwrap();
        // Its game's first start adds that engine's; opening the launcher again leaves them.
        launch::seed_named_vanilla_mods(&engine, &profile_dir(root, &id));
        Store::new(root.into());
        launch::check_named_vanilla_launch(root, &id, &[]).unwrap();
        // An update's newer ones arrive as its game starts, before the check.
        carry(&engine, "2.1.0");
        assert!(launch::check_named_vanilla_launch(root, &id, &[]).is_err());
        launch::renew_named_vanilla_mods(root, &id, other);
        launch::check_named_vanilla_launch(root, &id, &[]).unwrap();
    }

    #[test]
    fn a_profile_of_a_missing_game_stays_listed_and_refuses_install() {
        let temp = NamedVanillaTestRoot::new();
        fs::write(temp.path().join("launcher-profiles.json"),
            br#"{"entries":[{"id":"later","name":"Later","game":"99.1","installed":true,"mods":[]}],"selected":null}"#).unwrap();
        let store = Store::new(temp.path().into());
        let listed = store.list(&|_| true, Setup::Ready).into_iter().find(|p| p.id == "later").unwrap();
        assert_eq!(listed.game, "99.1");
        assert_eq!(listed.state, ProfileState::Failed(engines::unavailable("99.1")));
        assert_eq!(store.begin("later").err(), Some(engines::unavailable("99.1")));
        assert!(store.begin(VANILLA).is_ok(), "the refusal leaves nothing installing");
    }
}
