use super::*;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop_java;
mod remembered;
use remembered::{Remembered, Shelf};
mod appearance;
mod heads;
pub(crate) mod profiles;
mod skin_slots;

const LOCK: &str = include_str!("../../../research-lock.json");
const EXPORTER_SOURCES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/exporters.rs"));
/// [`Real::reclaimable`] while the install cache is being measured.
const MEASURING: u64 = u64::MAX;
/// A [`fetch_later`] is running: one at a time, and the install cache stays until it's done.
static LATER: AtomicBool = AtomicBool::new(false);
/// Where the platform's file picker leaves the chosen skin (`MeridianActivity.pickSkin`).
const PICKED_SKIN: &str = "picked-skin.png";
/// The game log's end [`Real::game_log`] reads, and the most lines it keeps of it.
const LOG_TAIL: u64 = 128 * 1024;
const LOG_LINES: usize = 400;

/// The game log [`Real::game_log`] last read: its path, length and change time, and its lines.
type LogTail = (PathBuf, u64, Option<std::time::SystemTime>, Vec<String>);

enum Session {
    Microsoft(account::Account, account::Secrets),
    Ely(ely::Session),
}

impl Session {
    fn remembered(&self) -> Remembered {
        match self {
            Self::Microsoft(profile, secrets) => Remembered::Microsoft {
                profile: Some(profile.clone()),
                refresh_token: secrets.refresh_token().into(),
            },
            Self::Ely(session) => Remembered::Ely(session.clone()),
        }
    }

    fn game_session(&self) -> Result<GameSession, String> {
        match self {
            Self::Microsoft(profile, secrets) => account::game_session(profile, secrets),
            Self::Ely(session) => session.game_session(),
        }
        .map(GameSession)
    }
}

#[derive(Default)]
struct Identity {
    shelf: Shelf,
    sign_in: SignIn,
    session: Option<Session>,
    cape_generation: u64,
}

impl Identity {
    /// A saved Microsoft or Ely.by account whose startup restore failed (offline at launch) and that
    /// no one has retried: Play and the capes page restart it instead of staying dead until a relaunch.
    fn needs_restore_retry(&self) -> bool {
        self.session.is_none()
            && matches!(self.sign_in, SignIn::Failed(_))
            && self
                .shelf
                .active
                .and_then(|i| self.shelf.entries.get(i))
                .is_some_and(|entry| {
                    matches!(entry, Remembered::Microsoft { .. } | Remembered::Ely(_))
                })
    }

    fn commit(&mut self, shelf: Shelf, path: Option<&Path>) -> Result<(), String> {
        if let Some(path) = path {
            shelf.save(path).map_err(|_| remembered::SAVE_ERROR)?;
        }
        self.shelf = shelf;
        Ok(())
    }

    fn select(
        &mut self,
        item: Remembered,
        replace: Option<usize>,
        path: Option<&Path>,
    ) -> Result<Account, String> {
        let mut shelf = self.shelf.clone();
        let account = item.account();
        let slot = replace.or_else(|| shelf.entries.iter().position(|old| old.same_player(&item)));
        let index = match slot {
            Some(index) => {
                shelf.entries[index] = item;
                index
            }
            None => {
                shelf.entries.push(item);
                shelf.entries.len() - 1
            }
        };
        shelf.active = Some(index);
        self.commit(shelf, path)?;
        self.cape_generation = self.cape_generation.wrapping_add(1);
        self.sign_in = SignIn::Done(account.clone());
        Ok(account)
    }
}

/// Launcher workers and their frame-safe snapshots. Pass the absolute app-private game directory.
pub struct Real {
    root: PathBuf,
    account_file: Option<PathBuf>,
    identity: Arc<Mutex<Identity>>,
    sign_in_cancel: Arc<AtomicBool>,
    setup: Arc<Mutex<Setup>>,
    setup_cancel: Arc<AtomicBool>,
    /// Stops [`fetch_later`] when the launcher closes; the next start goes on with it.
    later_cancel: Arc<AtomicBool>,
    base_ready: Arc<AtomicBool>,
    /// The install cache's bytes ([`launch::install_cache_size`]), or [`MEASURING`].
    reclaimable: Arc<AtomicU64>,
    skin_upload: Arc<Mutex<SkinUpload>>,
    appearance: appearance::Store,
    appearance_sync: Arc<Mutex<(String, AppearanceSync)>>,
    appearance_running: Arc<AtomicBool>,
    capes: Arc<Mutex<(u64, CapeState)>>,
    cape_art: account::capes::ArtCache,
    language: Arc<Mutex<Language>>,
    language_download: Arc<Mutex<LanguageDownload>>,
    language_cached: Arc<Mutex<u128>>,
    log_tail: Mutex<Option<LogTail>>,
    heads: heads::Cache,
    skin_slots: skin_slots::Store,
    profiles: profiles::Store,
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    java_warm: Arc<android::JavaWarm>,
    /// [`crate::RELEASE`], kept here so tests can be a release build.
    release: bool,
}

impl Real {
    pub fn new(root: PathBuf) -> Self {
        let account_file = if cfg!(any(target_os = "android", windows)) {
            remembered::private_account_file(&root)
        } else {
            None
        };
        Self::with_store(root, account_file)
    }

    fn with_store(root: PathBuf, account_file: Option<PathBuf>) -> Self {
        let profiles = profiles::Store::new(root.clone());
        let resources = horizon_prepare::resources_dir(&root, horizon_core::VANILLA_VERSION, None);
        let ready =
            horizon_prepare::check(&root, &resources).is_ok_and(|missing| missing.is_empty());
        let saved_lang = i18n::saved_language(&root);
        let lang_ready =
            saved_lang == Language::English || i18n::load_from_disk(&root, saved_lang).is_ok();
        let lang_cached = i18n::cached_mask(&root);
        i18n::set(if lang_ready {
            saved_lang
        } else {
            Language::English
        });
        let mut backend = Self {
            root,
            account_file,
            identity: Arc::default(),
            sign_in_cancel: Arc::default(),
            setup: Arc::new(Mutex::new(if ready { Setup::Ready } else { Setup::Needed })),
            setup_cancel: Arc::default(),
            later_cancel: Arc::default(),
            base_ready: Arc::new(AtomicBool::new(ready)),
            reclaimable: Arc::new(AtomicU64::new(if ready { MEASURING } else { 0 })),
            skin_upload: Arc::default(),
            appearance: appearance::Store::default(),
            appearance_sync: Arc::default(),
            appearance_running: Arc::default(),
            capes: Arc::default(),
            cape_art: account::capes::ArtCache::default(),
            language: Arc::new(Mutex::new(saved_lang)),
            language_download: Arc::default(),
            language_cached: Arc::new(Mutex::new(lang_cached)),
            log_tail: Mutex::default(),
            heads: heads::Cache::default(),
            skin_slots: skin_slots::Store::default(),
            profiles,
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            java_warm: Arc::new(android::JavaWarm::new()),
            release: crate::RELEASE,
        };
        if !lang_ready {
            backend.fetch_language(saved_lang);
        }
        if ready {
            measure_install_cache(&backend.root, &backend.reclaimable);
            spawn_later(backend.root.clone(), backend.later_cancel.clone());
        }
        let Some(path) = backend.account_file.as_deref() else {
            return backend;
        };
        match Shelf::load(path) {
            Ok(shelf) => {
                backend.identity.lock().unwrap().shelf = shelf;
                backend.restore_active();
            }
            Err(_) => {
                backend.identity.lock().unwrap().sign_in =
                    SignIn::Failed("Could not restore your saved accounts. Sign in again.".into());
            }
        }
        backend
    }

    fn restore_active(&mut self) {
        let selected = {
            let state = self.identity.lock().unwrap();
            state
                .shelf
                .active
                .map(|i| (i, state.shelf.entries[i].clone()))
        };
        match selected {
            Some((i, Remembered::Microsoft { refresh_token, .. })) => {
                self.start_sign_in(Some(i), move |_, _| {
                    let client = account::client_id().ok_or(account::NOT_CONFIGURED)?;
                    let endpoints = account::Endpoints::live();
                    let ms = account::refresh(&endpoints, &client, &refresh_token)?;
                    let (profile, secrets) = account::finish_sign_in(&endpoints, ms)?;
                    Ok(Session::Microsoft(profile, secrets))
                });
            }
            Some((i, Remembered::Ely(session))) => {
                self.start_sign_in(Some(i), move |_, _| ely::restore(session).map(Session::Ely));
            }
            _ => {}
        }
    }

    fn start_sign_in(
        &mut self,
        replace: Option<usize>,
        run: impl FnOnce(&Mutex<Identity>, &AtomicBool) -> Result<Session, String> + Send + 'static,
    ) {
        self.cancel_sign_in();
        let cancel = Arc::new(AtomicBool::new(false));
        self.sign_in_cancel = cancel.clone();
        let identity = self.identity.clone();
        let file = self.account_file.clone();
        identity.lock().unwrap().sign_in = SignIn::Starting;
        let worker = std::thread::Builder::new()
            .name("launcher-sign-in".into())
            .spawn(move || {
                let result = run(&identity, &cancel);
                let mut state = identity.lock().unwrap();
                if cancel.load(Relaxed) {
                    return;
                }
                match result {
                    Ok(session) => {
                        match state.select(session.remembered(), replace, file.as_deref()) {
                            Ok(_) => state.session = Some(session),
                            Err(error) => state.sign_in = SignIn::Failed(error),
                        }
                    }
                    Err(error) => state.sign_in = SignIn::Failed(error),
                }
            });
        if let Err(e) = worker {
            self.identity.lock().unwrap().sign_in =
                SignIn::Failed(format!("Could not start sign-in: {e}"));
        }
    }

    fn cancel_sign_in(&self) {
        self.sign_in_cancel.store(true, Relaxed);
    }

    fn fetch_language(&mut self, language: Language) {
        *self.language_download.lock().unwrap() = LanguageDownload::Downloading(language);
        let root = self.root.clone();
        let chosen = self.language.clone();
        let status = self.language_download.clone();
        let cached = self.language_cached.clone();
        let spawned = std::thread::Builder::new()
            .name("launcher-language".into())
            .spawn(move || {
                let result = i18n::fetch(&root, language);
                if result.is_ok() {
                    *cached.lock().unwrap() |= 1u128 << language.index();
                }
                if *chosen.lock().unwrap() != language {
                    return;
                }
                *status.lock().unwrap() = match result {
                    Ok(()) => LanguageDownload::Idle,
                    Err(e) => LanguageDownload::Failed(e),
                };
            });
        if spawned.is_err() {
            *self.language_download.lock().unwrap() =
                LanguageDownload::Failed("Could not start the download.".into());
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        self.cancel_sign_in();
        self.cancel_setup();
        self.later_cancel.store(true, Relaxed);
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        self.java_warm.cancel();
    }
}

impl Real {
    fn cape_worker(&mut self) {
        let identity = self.identity.clone();
        let status = self.capes.clone();
        let (uuid, secrets, generation) = {
            let mut state = identity.lock().unwrap();
            let (uuid, secrets) = match &state.session {
                Some(Session::Microsoft(profile, secrets)) => {
                    (profile.uuid.clone(), secrets.clone())
                }
                _ => return,
            };
            state.cape_generation = state.cape_generation.wrapping_add(1);
            (uuid, secrets, state.cape_generation)
        };
        *status.lock().unwrap() = (generation, CapeState::Loading);
        let status_worker = status.clone();
        let account_file = self.account_file.clone();
        let appearance_running = self.appearance_running.clone();
        if std::thread::Builder::new()
            .name("launcher-capes".into())
            .spawn(move || {
                let ep = account::Endpoints::live();
                let result = (|| {
                    let secrets = if secrets.expired() {
                        // The appearance sync refreshes with the same token: leave it to that.
                        if appearance_running.load(Relaxed) {
                            return Err(SYNCING.into());
                        }
                        let client = account::client_id().ok_or(account::NOT_CONFIGURED)?;
                        let ms = account::refresh(&ep, &client, secrets.refresh_token())?;
                        let (profile, refreshed) = account::finish_sign_in(&ep, ms)?;
                        if profile.uuid != uuid {
                            return Err("Account changed.".into());
                        }
                        let mut state = identity.lock().unwrap();
                        // Saved even if the player switched account meanwhile: the old token is spent.
                        keep_refreshed(
                            &mut state,
                            account_file.as_deref(),
                            secrets.refresh_token(),
                            profile,
                            refreshed.clone(),
                        )?;
                        if state.cape_generation != generation {
                            return Err("Account changed.".into());
                        }
                        refreshed
                    } else {
                        secrets
                    };
                    account::capes::inventory(&ep, &secrets, &uuid)
                })();
                let mut state = identity.lock().unwrap();
                if state.cape_generation != generation {
                    return;
                }
                let result = result.and_then(|capes| {
                    if let Some(Session::Microsoft(profile, _)) = &mut state.session {
                        if profile.uuid != uuid {
                            return Err("Account changed.".into());
                        }
                        profile.cape = capes.iter().find(|c| c.active).and_then(|c| c.url.clone());
                        let item = state.session.as_ref().unwrap().remembered();
                        let mut shelf = state.shelf.clone();
                        if let Some(i) = shelf.active {
                            shelf.entries[i] = item;
                        }
                        state.commit(shelf, account_file.as_deref())?;
                        Ok(capes)
                    } else {
                        Err("Account changed.".into())
                    }
                });
                let mut published = status_worker.lock().unwrap();
                *published = (
                    generation,
                    match result {
                        Ok(capes) => CapeState::Ready(capes),
                        // The sync may have ended since the check: its guard resets only a
                        // failure already published, so decide under the capes lock.
                        Err(error) if error == SYNCING && !appearance_running.load(Relaxed) => {
                            CapeState::Idle
                        }
                        Err(error) => CapeState::Failed(error),
                    },
                );
            })
            .is_err()
        {
            *status.lock().unwrap() = (
                generation,
                CapeState::Failed("Could not start the cape request.".into()),
            );
        }
    }
}

/// Saves a rotated Microsoft refresh token for the account it was refreshed for, even when
/// another account is selected now. It only replaces the token it was refreshed from, so a newer
/// one saved by another refresh is never overwritten. The live session follows when it is still
/// that account.
fn keep_refreshed(
    state: &mut Identity,
    file: Option<&Path>,
    old: &str,
    profile: account::Account,
    refreshed: account::Secrets,
) -> Result<(), String> {
    let Some(i) = state.shelf.entries.iter().position(|entry| {
        matches!(entry, Remembered::Microsoft { refresh_token, profile: Some(p) }
            if p.uuid == profile.uuid && refresh_token.as_str() == old)
    }) else {
        return Ok(());
    };
    let mut shelf = state.shelf.clone();
    shelf.entries[i] = Session::Microsoft(profile.clone(), refreshed.clone()).remembered();
    state.commit(shelf, file)?;
    if matches!(&state.session, Some(Session::Microsoft(current, _)) if current.uuid == profile.uuid)
    {
        state.session = Some(Session::Microsoft(profile, refreshed));
    }
    Ok(())
}

/// The cape load's failure while an appearance sync holds the refresh token.
const SYNCING: &str = "Your appearance is syncing. Try again in a moment.";

/// Ends an appearance sync even if its thread panics: Play must not wait on it forever.
struct SyncGuard {
    running: Arc<AtomicBool>,
    status: Arc<Mutex<(String, AppearanceSync)>>,
    capes: Arc<Mutex<(u64, CapeState)>>,
    key: String,
}

impl Drop for SyncGuard {
    fn drop(&mut self) {
        self.running.store(false, Relaxed);
        // The cape strip may show "syncing": Idle makes the UI load the capes again.
        let mut capes = self.capes.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(&capes.1, CapeState::Failed(reason) if reason == SYNCING) {
            capes.1 = CapeState::Idle;
        }
        drop(capes);
        if std::thread::panicking() {
            let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if status.0 == self.key {
                status.1 =
                    AppearanceSync::Failed("Appearance sync stopped. Press Play again.".into());
            }
        }
    }
}

fn keep_appearance_profile(
    identity: &Mutex<Identity>,
    file: Option<&Path>,
    uuid: &str,
    profile: account::Account,
) -> Result<(), String> {
    if profile.uuid != uuid {
        return Err("The Minecraft profile did not match the signed-in account.".into());
    }
    let mut state = identity.lock().unwrap();
    let Some(Session::Microsoft(current, _)) = &mut state.session else {
        return Err("Account changed.".into());
    };
    if current.uuid != uuid {
        return Err("Account changed.".into());
    }
    *current = profile;
    let item = state.session.as_ref().unwrap().remembered();
    let mut shelf = state.shelf.clone();
    let i = shelf.active.ok_or("Account changed.")?;
    shelf.entries[i] = item;
    state.commit(shelf, file)
}

fn current_microsoft(identity: &Mutex<Identity>, uuid: &str) -> bool {
    matches!(&identity.lock().unwrap().session, Some(Session::Microsoft(profile, _)) if profile.uuid == uuid)
}

impl Backend for Real {
    fn account(&self) -> Option<Account> {
        let state = self.identity.lock().unwrap();
        state.shelf.active.map(|i| state.shelf.entries[i].account())
    }

    fn sign_in_microsoft(&mut self) {
        self.start_sign_in(None, |identity, cancel| {
            let client = account::client_id().ok_or(account::NOT_CONFIGURED)?;
            let endpoints = account::Endpoints::live();
            let code = account::device_code(&endpoints, &client)?;
            {
                let mut state = identity.lock().unwrap();
                if cancel.load(Relaxed) {
                    return Err("Sign-in cancelled.".into());
                }
                state.sign_in = SignIn::Code {
                    url: code.verification_uri.clone(),
                    code: code.user_code.clone(),
                };
            }
            let token =
                account::wait_for_sign_in(&endpoints, &client, &code, &|| cancel.load(Relaxed))?;
            let (profile, secrets) = account::finish_sign_in(&endpoints, token)?;
            Ok(Session::Microsoft(profile, secrets))
        });
    }

    fn sign_in_ely(&mut self, username: &str, password: &str, otp: &str) -> Result<(), String> {
        if !self.game_allowed() {
            return Err(crate::NEEDS_OWNER.into());
        }
        let username = username.to_owned();
        let password = password.to_owned();
        let otp = otp.to_owned();
        self.start_sign_in(None, move |_, _| {
            ely::authenticate(&username, &password, &otp).map(Session::Ely)
        });
        Ok(())
    }
    fn sign_in(&self) -> SignIn {
        self.identity.lock().unwrap().sign_in.clone()
    }

    fn sign_in_offline(&mut self, name: &str) -> Result<Account, String> {
        if !self.game_allowed() {
            return Err(crate::NEEDS_OWNER.into());
        }
        if !valid_offline_name(name) {
            return Err("Use 1 to 16 letters, digits or underscores.".into());
        }
        self.cancel_sign_in();
        let mut state = self.identity.lock().unwrap();
        let account = state.select(
            Remembered::Offline { name: name.into() },
            None,
            self.account_file.as_deref(),
        )?;
        state.session = None;
        Ok(account)
    }

    fn game_allowed(&self) -> bool {
        crate::game_allowed(self.release, &self.accounts())
    }

    fn accounts(&self) -> Vec<Account> {
        self.identity
            .lock()
            .unwrap()
            .shelf
            .entries
            .iter()
            .map(Remembered::account)
            .collect()
    }

    fn active_account(&self) -> Option<usize> {
        self.identity.lock().unwrap().shelf.active
    }

    fn switch_account(&mut self, index: usize) -> Result<(), String> {
        {
            let mut state = self.identity.lock().unwrap();
            if index >= state.shelf.entries.len() {
                return Err("No such account.".into());
            }
            let mut shelf = state.shelf.clone();
            shelf.active = Some(index);
            state.commit(shelf, self.account_file.as_deref())?;
            self.cancel_sign_in();
            state.session = None;
            state.cape_generation = state.cape_generation.wrapping_add(1);
            state.sign_in = SignIn::Idle;
        }
        self.restore_active();
        Ok(())
    }

    fn remove_account(&mut self, index: usize) -> Result<(), String> {
        let restore = {
            let mut state = self.identity.lock().unwrap();
            if index >= state.shelf.entries.len() {
                return Err("No such account.".into());
            }
            let mut shelf = state.shelf.clone();
            let removed_entry = shelf.entries.remove(index);
            let removed = removed_entry.account();
            let active_removed = shelf.active == Some(index);
            shelf.active = match shelf.active {
                Some(active) if active == index => (!shelf.entries.is_empty()).then_some(0),
                Some(active) if active > index => Some(active - 1),
                active => active,
            };
            state.commit(shelf, self.account_file.as_deref())?;
            self.heads.remove(&removed);
            if let Some(key) = skin_slots::account_key(&removed_entry) {
                self.skin_slots.remove(&key);
                self.appearance.remove(&self.root, &key);
            }
            // Cancel any index-based restoration, whose target shifted on removal.
            self.cancel_sign_in();
            if active_removed {
                state.cape_generation = state.cape_generation.wrapping_add(1);
                state.session = None;
            }
            state.sign_in = SignIn::Idle;
            state.session.is_none()
        };
        if restore {
            self.restore_active();
        }
        Ok(())
    }

    fn player_head(&self, player: &Account) -> Option<Head> {
        let state = self.identity.lock().unwrap();
        let entry = state
            .shelf
            .entries
            .iter()
            .find(|item| item.account() == *player)?;
        let source = heads::url(entry).or_else(|| heads::offline_skin(&self.root, player))?;
        self.heads.get(player, source)
    }

    fn sign_out(&mut self) {
        if let Some(index) = self.active_account()
            && let Err(error) = self.remove_account(index)
        {
            self.identity.lock().unwrap().sign_in = SignIn::Failed(error);
        } else if self.active_account().is_none() {
            self.cancel_sign_in();
            self.identity.lock().unwrap().sign_in = SignIn::Idle;
        }
    }

    fn dismiss_sign_in(&mut self) {
        self.cancel_sign_in();
        let mut state = self.identity.lock().unwrap();
        if !matches!(state.sign_in, SignIn::Done(_)) {
            state.sign_in = SignIn::Idle;
        }
    }

    fn game_session(&self) -> Result<Option<GameSession>, String> {
        let state = self.identity.lock().unwrap();
        match (state.session.as_ref(), state.shelf.active) {
            (Some(session), _) => session.game_session().map(Some),
            (None, Some(i)) if !matches!(state.shelf.entries[i], Remembered::Offline { .. }) => {
                Err(
                    "The online account is not ready. Wait for sign-in or choose another account."
                        .into(),
                )
            }
            _ => Ok(None),
        }
    }

    fn retry_sign_in(&mut self) -> bool {
        let retry = self.identity.lock().unwrap().needs_restore_retry();
        if retry {
            self.restore_active();
        }
        retry
    }

    fn setup(&self) -> Setup {
        self.setup.lock().unwrap().clone()
    }

    fn profiles(&self) -> Vec<Profile> {
        self.profiles
            .list(self.base_ready.load(Relaxed), self.setup())
    }

    fn selected_profile(&self) -> String {
        self.profiles.selected()
    }
    fn select_profile(&mut self, id: &str) -> Result<(), String> {
        self.profiles.select(id)
    }
    fn remove_profile(&mut self, id: &str) -> Result<(), String> {
        self.profiles.remove(id)
    }
    fn create_profile(
        &mut self,
        name: &str,
        preset: Option<&str>,
        mods: &[String],
    ) -> Result<String, String> {
        self.profiles.create(name, preset, mods)
    }
    fn rename_profile(&mut self, id: &str, name: &str) -> Result<(), String> {
        self.profiles.rename(id, name)
    }
    fn mods(&self, id: &str) -> Vec<ProfileMod> {
        self.profiles.mods(id)
    }
    fn set_mod_enabled(&mut self, profile: &str, id: &str, enabled: bool) -> Result<(), String> {
        self.profiles.enable(profile, id, enabled)
    }
    fn search_mods(&mut self, query: &str) {
        self.profiles.search(query);
    }
    fn mod_search(&self) -> ModSearch {
        self.profiles.mod_search()
    }
    fn add_mod(&mut self, profile: &str, id: &str) -> Result<(), String> {
        self.profiles.add(profile, id)
    }
    fn remove_mod(&mut self, profile: &str, id: &str) -> Result<(), String> {
        self.profiles.remove_mod(profile, id)
    }
    fn import_mod_job(
        &self,
        profile: String,
        path: PathBuf,
        name: String,
    ) -> Result<Box<dyn FnOnce() -> Result<crate::files::ImportedMod, String> + Send>, String> {
        let store = self.profiles.clone();
        Ok(Box::new(move || store.import_mod(&profile, &path, &name)))
    }

    fn warm_runtime(&self) {
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        if !self.base_ready.load(Relaxed) {
            self.java_warm.start_if_needed(self.root.clone());
        }
    }

    fn runtime_busy(&self) -> bool {
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        {
            self.java_warm.is_unpacking()
        }
        #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
        {
            false
        }
    }

    fn install_profile(&mut self, id: &str) {
        if matches!(self.setup(), Setup::Running(_))
            || (id == VANILLA && self.base_ready.load(Relaxed))
        {
            return;
        }
        // Mojang's files come down only where someone who owns the game signed in.
        if !self.base_ready.load(Relaxed) && !self.game_allowed() {
            *self.setup.lock().unwrap() = Setup::Failed {
                stage: Stage::Check,
                error: crate::NEEDS_OWNER.into(),
            };
            return;
        }
        let entry = match self.profiles.begin(id) {
            Ok(entry) => entry,
            Err(error) => {
                *self.setup.lock().unwrap() = Setup::Failed {
                    stage: Stage::Check,
                    error,
                };
                return;
            }
        };
        self.setup_cancel = Arc::default();
        let cancel = self.setup_cancel.clone();
        let setup = self.setup.clone();
        let root = self.root.clone();
        let profiles = self.profiles.clone();
        let id = id.to_owned();
        let task_id = id.clone();
        let base_ready = self.base_ready.clone();
        let reclaimable = self.reclaimable.clone();
        let later_cancel = self.later_cancel.clone();
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        let java_warm = self.java_warm.clone();
        stage(&setup, Stage::Check, None);
        let worker = std::thread::Builder::new()
            .name("launcher-setup".into())
            .spawn(move || {
                let result: Result<(), String> = (|| {
                    if !base_ready.load(Relaxed) {
                        prepare(
                            &root,
                            &setup,
                            &cancel,
                            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                            &java_warm,
                        )?;
                        base_ready.store(true, Relaxed);
                        spawn_later(root.clone(), later_cancel);
                        // Installing filled the cache again.
                        reclaimable.store(launch::install_cache_size(&root), Relaxed);
                    }
                    if let Some(entry) = entry {
                        profiles.install(entry, &setup, &cancel, profiles::read_index)?;
                    }
                    Ok(())
                })();
                {
                    let mut state = setup.lock().unwrap();
                    let current = match &*state {
                        Setup::Running(progress) => progress.stage,
                        _ => Stage::Check,
                    };
                    *state = match &result {
                        Ok(()) => Setup::Ready,
                        Err(error) => Setup::Failed {
                            stage: current,
                            error: error.clone(),
                        },
                    };
                }
                profiles.finish(&task_id, &result, base_ready.load(Relaxed));
            });
        if let Err(error) = worker {
            let error = error.to_string();
            self.profiles.finish(&id, &Err(error.clone()), false);
            *self.setup.lock().unwrap() = Setup::Failed {
                stage: Stage::Check,
                error,
            };
        }
    }

    fn start_setup(&mut self) {
        self.install_profile(&self.selected_profile());
    }

    fn cancel_setup(&mut self) {
        self.setup_cancel.store(true, Relaxed);
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        self.java_warm.cancel();
    }

    fn reclaimable(&self) -> Option<u64> {
        Some(self.reclaimable.load(Relaxed)).filter(|&bytes| bytes != MEASURING)
    }

    fn free_space(&mut self) -> Result<u64, String> {
        // Setup and profile installs share this state: nothing is installing while it's Ready.
        if !matches!(self.setup(), Setup::Ready) {
            return Err("Wait until installing is done.".into());
        }
        if LATER.load(Relaxed) {
            return Err("Music and languages are still downloading. Try again later.".into());
        }
        let bytes = self
            .reclaimable()
            .ok_or("Still measuring. Try again in a moment.")?;
        launch::free_install_cache(&self.root).map_err(|e| format!("Not freed: {e}"))?;
        self.reclaimable.store(0, Relaxed);
        Ok(bytes)
    }

    fn take_picked_skin(&mut self) -> Option<Result<PickedSkin, String>> {
        let path = self.root.join(PICKED_SKIN);
        let file = fs::File::open(&path).ok()?;
        let mut png = Vec::new();
        let read = file
            .take(account::skins::MAX_PNG as u64 + 1)
            .read_to_end(&mut png);
        let _ = fs::remove_file(&path);
        Some(match read {
            Ok(_) if png.len() <= account::skins::MAX_PNG => heads::decode(&png)
                .map(|(face, skin)| PickedSkin { png, face, skin })
                .ok_or_else(|| "Choose a 64x64 PNG skin.".to_owned()),
            Ok(_) => Err("That file is too big for a skin.".into()),
            Err(e) => Err(format!("Could not read the file: {e}")),
        })
    }

    fn use_skin(&mut self, png: Vec<u8>, slim: bool) {
        // An offline account wears it in the game on this phone: kept beside its name.
        if let Some(account) = self.account()
            && let Account::Offline { name } = &account
        {
            let kept = launch::save_offline_skin(&self.root, name, &png, slim);
            self.heads.remove(&account);
            *self.skin_upload.lock().unwrap() = match kept {
                Ok(()) => SkinUpload::Done,
                Err(e) => SkinUpload::Failed(format!("Skin not saved: {e}")),
            };
            return;
        }
        let entry = {
            let state = self.identity.lock().unwrap();
            state
                .shelf
                .active
                .and_then(|i| state.shelf.entries.get(i).cloned())
        };
        let result = entry
            .as_ref()
            .and_then(skin_slots::account_key)
            .filter(|key| key.starts_with("microsoft-"))
            .ok_or_else(|| "No Microsoft account selected.".to_owned())
            .and_then(|key| {
                if heads::decode(&png).is_none() || png.len() > account::skins::MAX_PNG {
                    return Err("Choose a 64x64 PNG skin.".into());
                }
                self.appearance
                    .select_skin(&self.root, &key, appearance::Skin { png, slim })
            });
        *self.skin_upload.lock().unwrap() = match result {
            Ok(()) => SkinUpload::Done,
            Err(e) => SkinUpload::Failed(format!("Skin not saved: {e}")),
        };
    }

    fn skin_upload(&self) -> SkinUpload {
        self.skin_upload.lock().unwrap().clone()
    }

    fn load_capes(&mut self) {
        if self.retry_sign_in() {
            return;
        }
        if matches!(self.capes(), CapeState::Loading) {
            return;
        }
        self.cape_worker();
    }

    fn capes(&self) -> CapeState {
        let identity = self.identity.lock().unwrap();
        if identity.session.is_none()
            && identity
                .shelf
                .active
                .and_then(|i| identity.shelf.entries.get(i))
                .is_some_and(|entry| matches!(entry, Remembered::Microsoft { .. }))
            && let SignIn::Failed(reason) = &identity.sign_in
        {
            return CapeState::Failed(reason.clone());
        }
        let state = self.capes.lock().unwrap();
        if state.0 != identity.cape_generation
            || !matches!(identity.session, Some(Session::Microsoft(..)))
        {
            return CapeState::Idle;
        }
        let mut snapshot = state.1.clone();
        if let CapeState::Ready(capes) = &mut snapshot
            && let Some(key) = identity
                .shelf
                .active
                .and_then(|i| identity.shelf.entries.get(i))
                .and_then(skin_slots::account_key)
            && let Ok(Some(choice)) = self.appearance.cape(&self.root, &key)
        {
            for cape in capes {
                cape.active = choice.id.as_ref() == Some(&cape.id);
            }
        }
        snapshot
    }

    fn cape_art(&self, id: &str) -> Option<CapeArt> {
        let CapeState::Ready(capes) = self.capes() else {
            return None;
        };
        let url = capes.into_iter().find(|cape| cape.id == id)?.url?;
        self.cape_art.get(&url)
    }

    fn cape_art_pending(&self) -> bool {
        self.cape_art.pending()
    }

    fn use_cape(&mut self, id: Option<String>) -> Result<(), String> {
        let identity = self.identity.lock().unwrap();
        let status = self.capes.lock().unwrap();
        let entry = identity
            .shelf
            .active
            .and_then(|i| identity.shelf.entries.get(i))
            .ok_or("No active account.")?;
        let key = skin_slots::account_key(entry)
            .filter(|key| key.starts_with("microsoft-"))
            .ok_or("No Microsoft account selected.")?;
        let CapeState::Ready(capes) = &status.1 else {
            return Err("Load your capes first.".into());
        };
        if status.0 != identity.cape_generation
            || !matches!(identity.session, Some(Session::Microsoft(..)))
        {
            return Err("Microsoft session is not ready.".into());
        }
        if id
            .as_ref()
            .is_some_and(|id| !capes.iter().any(|cape| &cape.id == id))
        {
            return Err("This cape is not owned by this account.".into());
        }
        let active = capes
            .iter()
            .find(|cape| cape.active)
            .map(|cape| cape.id.clone());
        self.appearance.select_cape(&self.root, &key, id, active)
    }

    fn start_appearance_sync(&mut self) {
        let (session, key) = {
            let state = self.identity.lock().unwrap();
            let Some(key) = state
                .shelf
                .active
                .and_then(|i| state.shelf.entries.get(i))
                .and_then(skin_slots::account_key)
                .filter(|key| key.starts_with("microsoft-"))
            else {
                return;
            };
            let session = match &state.session {
                Some(Session::Microsoft(profile, secrets)) => {
                    Some((profile.uuid.clone(), secrets.clone()))
                }
                _ => None,
            };
            (session, key)
        };
        let mut status = self.appearance_sync.lock().unwrap();
        if status.0 == key && status.1 == AppearanceSync::Syncing {
            return;
        }
        match self.appearance.pending(&self.root, &key) {
            Ok(false) => {
                *status = (key, AppearanceSync::Idle);
                return;
            }
            Err(error) => {
                *status = (key, AppearanceSync::Failed(error));
                return;
            }
            Ok(true) => {}
        }
        // Only a queued change needs the session: Play with nothing queued never waits for it.
        let Some((uuid, secrets)) = session else {
            *status = (
                key,
                AppearanceSync::Failed("Microsoft session is not ready. Sign in again.".into()),
            );
            return;
        };
        if self.appearance_running.swap(true, Relaxed) {
            *status = (
                key,
                AppearanceSync::Failed(
                    "Another account is syncing. Press Play again shortly.".into(),
                ),
            );
            return;
        }
        *status = (key.clone(), AppearanceSync::Syncing);
        drop(status);
        let running = self.appearance_running.clone();
        let (identity, appearance, status, root, file, capes) = (
            self.identity.clone(),
            self.appearance.clone(),
            self.appearance_sync.clone(),
            self.root.clone(),
            self.account_file.clone(),
            self.capes.clone(),
        );
        let worker_key = key.clone();
        let guard = SyncGuard {
            running: running.clone(),
            status: status.clone(),
            capes: capes.clone(),
            key: key.clone(),
        };
        let spawned = std::thread::Builder::new().name("launcher-appearance".into()).spawn(move || {
            let _guard = guard;
            let ep = account::Endpoints::live();
            let result = (|| {
                let secrets = if secrets.expired() {
                    let client = account::client_id().ok_or(account::NOT_CONFIGURED)?;
                    let ms = account::refresh(&ep, &client, secrets.refresh_token())?;
                    let (profile, refreshed) = account::finish_sign_in(&ep, ms)?;
                    if profile.uuid != uuid { return Err("Account changed.".into()); }
                    let mut state = identity.lock().unwrap();
                    keep_refreshed(&mut state, file.as_deref(), secrets.refresh_token(), profile, refreshed.clone())?;
                    if !matches!(&state.session, Some(Session::Microsoft(current, _)) if current.uuid == uuid) { return Err("Account changed.".into()); }
                    refreshed
                } else { secrets };
                appearance.apply(&root, &worker_key,
                    |skin| {
                        if !current_microsoft(&identity, &uuid) { return Err("Account changed.".into()); }
                        let profile = account::skins::upload(&ep, &secrets, &skin.png, skin.slim)?;
                        keep_appearance_profile(&identity, file.as_deref(), &uuid, profile)
                    },
                    |cape| {
                        if !current_microsoft(&identity, &uuid) { return Err("Account changed.".into()); }
                        let list = account::capes::change(&ep, &secrets, &uuid, cape.id.as_deref(), || current_microsoft(&identity, &uuid))?;
                        let mut identity = identity.lock().unwrap();
                        let Some(Session::Microsoft(profile, _)) = &mut identity.session else { return Err("Account changed.".into()); };
                        if profile.uuid != uuid { return Err("Account changed.".into()); }
                        profile.cape = list.iter().find(|c| c.active).and_then(|c| c.url.clone());
                        let item = identity.session.as_ref().unwrap().remembered();
                        let mut shelf = identity.shelf.clone();
                        let i = shelf.active.ok_or("Account changed.")?;
                        shelf.entries[i] = item;
                        identity.commit(shelf, file.as_deref())?;
                        // A cape load that started before this change must not land over it.
                        identity.cape_generation = identity.cape_generation.wrapping_add(1);
                        let generation = identity.cape_generation;
                        *capes.lock().unwrap() = (generation, CapeState::Ready(list));
                        Ok(())
                    }
                )
            })();
            let mut status = status.lock().unwrap();
            if status.0 == worker_key {
                status.1 = match result { Ok(()) => AppearanceSync::Idle, Err(error) => AppearanceSync::Failed(error) };
            }
        });
        if spawned.is_err() {
            self.appearance_running.store(false, Relaxed);
            *self.appearance_sync.lock().unwrap() = (
                key,
                AppearanceSync::Failed("Could not start appearance sync.".into()),
            );
        }
    }

    fn appearance_sync(&self) -> AppearanceSync {
        let identity = self.identity.lock().unwrap();
        let key = identity
            .shelf
            .active
            .and_then(|i| identity.shelf.entries.get(i))
            .and_then(skin_slots::account_key);
        let status = self.appearance_sync.lock().unwrap();
        if key.as_deref() == Some(&status.0) {
            status.1.clone()
        } else {
            AppearanceSync::Idle
        }
    }

    fn player_skin(&self, player: &Account) -> Option<(Arc<[u8]>, bool)> {
        let slim = {
            let state = self.identity.lock().unwrap();
            match state
                .shelf
                .entries
                .iter()
                .find(|item| item.account() == *player)?
            {
                Remembered::Microsoft {
                    profile: Some(profile),
                    ..
                } => profile
                    .skin
                    .as_ref()
                    .is_some_and(|(_, arms)| arms == "slim"),
                // The skin an offline name chose (`<name>.slim.png`), else its default one.
                _ => heads::offline_skin(&self.root, player)
                    .is_some_and(|url| url.ends_with(".slim.png") || url.contains("/slim/")),
            }
        };
        // Loads it with the head, if it isn't yet.
        self.player_head(player)?;
        Some((self.heads.skin(player)?, slim))
    }

    fn skin_slots(&self, player: &Account) -> [Option<SkinSlot>; SKIN_SLOTS] {
        let entry = {
            let state = self.identity.lock().unwrap();
            state
                .shelf
                .entries
                .iter()
                .find(|item| item.account() == *player)
                .cloned()
        };
        let Some(entry) = entry else {
            return std::array::from_fn(|_| None);
        };
        self.skin_slots.get(&self.root, &entry, || {
            self.player_head(player);
            self.heads.png(player)
        })
    }

    fn save_skin_slot(&mut self, slot: usize, png: Vec<u8>, slim: bool) {
        let active = {
            let state = self.identity.lock().unwrap();
            state
                .shelf
                .active
                .and_then(|i| state.shelf.entries.get(i).cloned())
        };
        let Some(entry) = active else {
            *self.skin_upload.lock().unwrap() = SkinUpload::Failed("No active account.".into());
            return;
        };
        let player = entry.account();
        if let Err(e) = self
            .skin_slots
            .save(&self.root, &entry, slot, png.clone(), slim, || {
                self.player_head(&player);
                self.heads.png(&player)
            })
        {
            *self.skin_upload.lock().unwrap() = SkinUpload::Failed(format!("Skin not saved: {e}"));
            return;
        }
        if let Some(key) =
            skin_slots::account_key(&entry).filter(|key| key.starts_with("microsoft-"))
        {
            let result =
                self.appearance
                    .select_skin(&self.root, &key, appearance::Skin { png, slim });
            *self.skin_upload.lock().unwrap() = match result {
                Ok(()) => SkinUpload::Done,
                Err(e) => SkinUpload::Failed(format!("Skin not saved: {e}")),
            };
        } else {
            self.use_skin(png, slim);
        }
    }

    fn game_args(&self) -> String {
        launch::game_args_text(&self.root)
    }

    fn set_game_args(&mut self, text: &str) -> Result<(), String> {
        launch::save_game_args(&self.root, text)
    }

    fn game_options(&self, profile: &str) -> GameOptions {
        crate::game_settings::load(&crate::profile_dir(&self.root, profile))
    }

    fn set_game_options(&mut self, profile: &str, options: GameOptions) -> Result<(), String> {
        crate::game_settings::save(&crate::profile_dir(&self.root, profile), options)
    }

    fn profile_worlds(&self, profile: &str) -> Vec<String> {
        crate::files::list_worlds(&crate::profile_dir(&self.root, profile))
    }

    fn export_diagnostics(&mut self, extras: &[(&str, String)]) -> Result<PathBuf, String> {
        let players: Vec<String> = self
            .accounts()
            .into_iter()
            .map(|a| match a {
                Account::Microsoft { name } | Account::Ely { name } | Account::Offline { name } => {
                    name
                }
            })
            .collect();
        let profiles: Vec<String> = self
            .profiles()
            .into_iter()
            .filter(|p| p.id != VANILLA)
            .map(|p| p.name)
            .collect();
        let hide = diagnostics::Hide {
            players: &players,
            profiles: &profiles,
        };
        diagnostics::export(&self.root, extras, &hide)
    }

    fn game_log(&self, profile: &str) -> Vec<String> {
        // Every profile's game logs into the shared home: the log there is the last played
        // one's (Vanilla's, from before the launcher kept which that was).
        let played = launch::last_played(&self.root).unwrap_or_else(|| VANILLA.to_owned());
        if played != profile {
            return Vec::new();
        }
        let path = self.root.join("logs/latest.log");
        let Ok(meta) = fs::metadata(&path) else {
            return Vec::new();
        };
        let (len, modified) = (meta.len(), meta.modified().ok());
        // Read again only when the game wrote to it (the screen asks ten times a second).
        let mut kept = self.log_tail.lock().unwrap();
        if let Some((p, l, m, lines)) = &*kept
            && (p, *l, *m) == (&path, len, modified)
        {
            return lines.clone();
        }
        let lines = read_log_tail(&path, len).unwrap_or_default();
        *kept = Some((path, len, modified, lines.clone()));
        lines
    }

    fn language(&self) -> Language {
        *self.language.lock().unwrap()
    }

    fn set_language(&mut self, language: Language) {
        let _ = i18n::save_language(&self.root, language);
        *self.language.lock().unwrap() = language;
        if language == Language::English || i18n::load_from_disk(&self.root, language).is_ok() {
            *self.language_cached.lock().unwrap() |= 1u128 << language.index();
            *self.language_download.lock().unwrap() = LanguageDownload::Idle;
            i18n::set(language);
        } else {
            *self.language_cached.lock().unwrap() &= !(1u128 << language.index());
            i18n::set(Language::English);
            self.fetch_language(language);
        }
    }

    fn language_download(&self) -> LanguageDownload {
        self.language_download.lock().unwrap().clone()
    }

    fn language_cached(&self, language: Language) -> bool {
        language == Language::English
            || i18n::is_loaded(language)
            || (*self.language_cached.lock().unwrap() & (1u128 << language.index())) != 0
    }
}

/// The last [`LOG_LINES`] lines of the `len`-byte log at `path`, from its last [`LOG_TAIL`]
/// bytes (the first, cut line of those dropped).
fn read_log_tail(path: &Path, len: u64) -> std::io::Result<Vec<String>> {
    let mut file = fs::File::open(path)?;
    let start = len.saturating_sub(LOG_TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(LOG_TAIL).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text
        .lines()
        .skip(usize::from(start > 0))
        .map(str::to_owned)
        .collect();
    lines.drain(..lines.len().saturating_sub(LOG_LINES));
    Ok(lines)
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn the_log_tail_keeps_whole_last_lines() {
        let path = std::env::temp_dir().join(format!("meridian-log-{}.log", std::process::id()));
        let short = "[1] a\n[2] b\n";
        fs::write(&path, short).unwrap();
        assert_eq!(
            read_log_tail(&path, short.len() as u64).unwrap(),
            ["[1] a", "[2] b"]
        );
        // A long log: its end only, starting at a whole line.
        let text: String = (0..20_000).map(|i| format!("[{i:05}] line\n")).collect();
        fs::write(&path, &text).unwrap();
        let lines = read_log_tail(&path, text.len() as u64).unwrap();
        assert_eq!(lines.len(), LOG_LINES);
        assert_eq!(lines.last().unwrap(), "[19999] line");
        assert!(
            lines
                .iter()
                .all(|line| line.ends_with("] line") && line.starts_with('['))
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_game_log_is_the_last_played_profiles() {
        let root = std::env::temp_dir().join(format!("meridian-played-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("logs")).unwrap();
        fs::write(root.join("logs/latest.log"), "[1] played\n").unwrap();
        let backend = Real::with_store(root.clone(), None);
        // Before any Play: Vanilla's, whose folder the home is.
        assert_eq!(backend.game_log(VANILLA), ["[1] played"]);
        assert!(backend.game_log("pack").is_empty());
        // A modded profile played: the shared log is its own now.
        let launch = launch::Launch {
            profile: "pack".into(),
            name: Some("Steve".into()),
            session: false,
        };
        launch::write(&root, &launch, None).unwrap();
        fs::write(root.join("logs/latest.log"), "[2] modded run\n").unwrap();
        assert_eq!(backend.game_log("pack"), ["[2] modded run"]);
        assert!(backend.game_log(VANILLA).is_empty());
        drop(backend);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_release_build_needs_a_game_owner_before_offline_play_or_downloads() {
        let microsoft = Account::Microsoft {
            name: "Owner".into(),
        };
        let offline = Account::Offline {
            name: "Steve".into(),
        };
        assert!(crate::game_allowed(false, &[]));
        assert!(!crate::game_allowed(true, &[]));
        assert!(!crate::game_allowed(true, std::slice::from_ref(&offline)));
        assert!(crate::game_allowed(true, &[offline, microsoft]));

        let root = std::env::temp_dir().join(format!("meridian-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        // A release build on a phone nobody who owns the game signed in on: no offline or
        // Ely.by account, and no download.
        let mut release = Real::with_store(root.clone(), None);
        release.release = true;
        assert!(!release.game_allowed());
        assert_eq!(
            release.sign_in_offline("Steve"),
            Err(crate::NEEDS_OWNER.to_owned())
        );
        assert_eq!(
            release.sign_in_ely("steve", "secret", ""),
            Err(crate::NEEDS_OWNER.to_owned())
        );
        assert!(release.accounts().is_empty());
        release.install_profile(VANILLA);
        assert_eq!(
            release.setup(),
            Setup::Failed {
                stage: Stage::Check,
                error: crate::NEEDS_OWNER.to_owned(),
            }
        );
        drop(release);
        // A development build stays open.
        let mut dev = Real::with_store(root.clone(), None);
        dev.release = false;
        assert!(dev.game_allowed());
        assert!(dev.sign_in_offline("Steve").is_ok());
        drop(dev);
        let _ = fs::remove_dir_all(root);
    }
}

/// Measures the install cache on a worker: it walks thousands of files.
fn measure_install_cache(root: &Path, into: &Arc<AtomicU64>) {
    let (root, measured) = (root.to_owned(), into.clone());
    let worker = std::thread::Builder::new()
        .name("launcher-measure".into())
        .spawn(move || measured.store(launch::install_cache_size(&root), Relaxed));
    if worker.is_err() {
        // Nothing offered rather than "measuring" forever.
        into.store(0, Relaxed);
    }
}

fn stage(state: &Mutex<Setup>, stage: Stage, note: Option<String>) {
    // The device log (logcat stamps it): where setup's time goes.
    eprintln!(
        "Meridian: setup {stage:?}: {}",
        note.as_deref().unwrap_or("")
    );
    *state.lock().unwrap() = Setup::Running(Progress {
        stage,
        done: 0,
        total: 0,
        bytes_per_second: 0,
        note,
    });
}

/// The running stage's total once it is known: bytes while downloading.
fn sized(state: &Mutex<Setup>, total: u64) {
    if let Setup::Running(progress) = &mut *state.lock().unwrap() {
        progress.total = total;
    }
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Relaxed) {
        Err("Setup cancelled. Retry to continue.".into())
    } else {
        Ok(())
    }
}

/// [`fetch_later`] on a thread of its own, once the game is ready.
fn spawn_later(root: PathBuf, cancel: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name("launcher-later-assets".into())
        .spawn(move || {
            if LATER.swap(true, Relaxed) {
                return;
            }
            if let Err(error) = fetch_later(&root, &cancel) {
                eprintln!("Meridian: music and languages: {error}");
            }
            LATER.store(false, Relaxed);
        });
}

/// The assets the game starts without (music, records, the other languages: about 380 MB of
/// 485), downloaded after the first start and imported into its resources, so a first start waits
/// for a fifth of the download. Runs at each start until done; a cut-short run keeps what it got.
/// ponytail: it needs the install cache's version file and index: freed before it finished (Free
/// Up Space refuses while it runs), the music comes back only with a repair.
fn fetch_later(root: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let lock: serde_json::Value = serde_json::from_str(LOCK).map_err(|e| e.to_string())?;
    let pins = sources::Pins::read(&lock).ok_or("Missing Minecraft version pins.")?;
    let resources = horizon_prepare::resources_dir(root, &pins.version, None);
    let done = resources.join("later-assets.done");
    if done.is_file() {
        return Ok(());
    }
    let game = root.join(".local/launcher-downloads");
    let assets = mojang::later_assets(&pins.version, &game)?;
    assets.download_later(LATER_JOBS, cancel)?;
    cancelled(cancel)?;
    let log = |line: &str| eprintln!("Meridian: music and languages: {line}");
    horizon_prepare::sounds(root, Some(&game), &log)?;
    horizon_prepare::languages(root, Some(&game), &log)?;
    drop_asset_objects(&game);
    // Rebuild `horizon-data.bin` atomically with all newly imported languages instead of deleting it
    // and forcing the next game launch to scan thousands of loose files.
    controls_art::rebuild_prepared_cache(&resources).map_err(|e| e.to_string())?;
    sources::write_file(&done, b"")
}

/// Mojang's asset objects once they are imported into the game's resources, which is all the
/// game reads: kept, they would be every sound and language twice (Android allows no hard links
/// in app storage). A repair downloads the ones it needs again.
fn drop_asset_objects(game: &Path) {
    let objects = game.join("assets/objects");
    if let Err(e) = fs::remove_dir_all(&objects)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("Meridian: {} not removed: {e}", objects.display());
    }
}

const LATER_JOBS: usize = 8;

fn prepare(
    root: &Path,
    state: &Arc<Mutex<Setup>>,
    cancel: &Arc<AtomicBool>,
    #[cfg(all(target_os = "android", target_arch = "aarch64"))] java_warm: &Arc<android::JavaWarm>,
) -> Result<(), String> {
    let lock: serde_json::Value = serde_json::from_str(LOCK).map_err(|e| e.to_string())?;
    let pins = sources::Pins::read(&lock).ok_or("Missing Minecraft version pins.")?;
    let resources = horizon_prepare::resources_dir(root, &pins.version, None);
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    sources::write_file(&root.join("research-lock.json"), LOCK.as_bytes())?;
    if horizon_prepare::check(root, &resources).is_ok_and(|missing| missing.is_empty()) {
        return Ok(());
    }

    stage(
        state,
        Stage::Download,
        Some("Downloading Minecraft files".into()),
    );
    let started = Instant::now();
    let on_bytes: downloads::ProgressFn = {
        let state = Arc::clone(state);
        Arc::new(move |bytes| {
            if let Setup::Running(progress) = &mut *state.lock().unwrap()
                && progress.stage == Stage::Download
            {
                progress.done += bytes;
                progress.bytes_per_second =
                    (progress.done as f64 / started.elapsed().as_secs_f64().max(0.1)) as u64;
            }
        })
    };
    let game = root.join(".local/launcher-downloads");
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };
    let note_log = |note: String| {
        if let Setup::Running(progress) = &mut *state.lock().unwrap() {
            progress.note = Some(note);
        }
    };
    let plan = mojang::plan_game(&pins, &game, &resources, os, cancel, &note_log)?;
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    let java_bytes = if android::installed(root) {
        0
    } else {
        android::LENGTH as u64
    };
    // A PC finds Java now, or plans downloading Mojang's runtime, which counts in the total.
    #[cfg(not(target_os = "android"))]
    let desktop_java = {
        let major = lock["minecraft"]["java_major"]
            .as_i64()
            .ok_or("Missing Java version pin.")?;
        desktop_java::plan(root, &game, &pins.version, major, cancel)?
    };
    #[cfg(not(target_os = "android"))]
    let java_bytes = desktop_java.bytes();
    #[cfg(all(target_os = "android", not(target_arch = "aarch64")))]
    let java_bytes = 0;
    sized(state, java_bytes + plan.pending_bytes);

    let asset_pacer = Arc::new(downloads::Pacer::new(8, 32));
    let asset_abort = AtomicBool::new(false);
    struct AbortOnDrop<'a>(&'a AtomicBool, bool);
    impl Drop for AbortOnDrop<'_> {
        fn drop(&mut self) {
            if self.1 {
                self.0.store(true, Relaxed);
            }
        }
    }
    impl AbortOnDrop<'_> {
        fn disarm(&mut self) {
            self.1 = false;
        }
    }

    let made = std::thread::scope(|scope| -> Result<PathBuf, String> {
        let mut abort_guard = AbortOnDrop(&asset_abort, true);
        let asset_worker = scope.spawn(|| {
            plan.assets
                .download_paced(asset_pacer.clone(), cancel, &asset_abort)
        });

        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        let (java_stop, java_done) = (AtomicBool::new(false), AtomicBool::new(false));
        let jdk = std::thread::scope(|dl_scope| {
            // The Java worker stops on the user's cancel or on a game-file error; the error must
            // not set `cancel`, or the player would see "Cancelled" instead of what went wrong.
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            let java = dl_scope.spawn(|| {
                let _done = AbortOnDrop(&java_done, true);
                java_warm.ensure_jdk(root, &java_stop, Arc::clone(&on_bytes))
            });
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            dl_scope.spawn(|| {
                while !java_done.load(Relaxed) {
                    if cancel.load(Relaxed) {
                        java_stop.store(true, Relaxed);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            });
            #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
            let _ = dl_scope;
            let game_files =
                mojang::download_game_files(&plan, cancel, Arc::clone(&on_bytes), &note_log);
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            if game_files.is_err() {
                java_stop.store(true, Relaxed);
            }
            game_files?;
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            let jdk = Some(
                java.join()
                    .map_err(|_| "The Java download stopped unexpectedly".to_owned())??,
            );
            #[cfg(not(target_os = "android"))]
            let jdk = {
                note_log("Preparing Java".into());
                Some(desktop_java.jdk(cancel, Arc::clone(&on_bytes))?)
            };
            #[cfg(all(target_os = "android", not(target_arch = "aarch64")))]
            let jdk = None;
            Ok::<_, String>(jdk)
        })?;
        cancelled(cancel)?;
        // JARs + JRE finished: unleash full HTTP/2 parallelism for remaining `now` assets.
        asset_pacer.ramp();

        stage(
            state,
            Stage::Verify,
            Some("Checking downloaded files".into()),
        );
        let client_jar = game
            .join("versions")
            .join(&pins.version)
            .join(format!("{}.jar", pins.version));
        if !client_jar.is_file() {
            return Err("Minecraft client jar is missing.".into());
        }

        stage(
            state,
            Stage::Prepare,
            Some("Preparing game resources".into()),
        );
        for (relative, contents) in EXPORTER_SOURCES {
            let path = root.join(relative);
            if fs::read(&path).as_deref().ok() != Some(*contents) {
                sources::write_file(&path, contents)?;
            }
        }
        let options = horizon_prepare::Options {
            root: root.to_owned(),
            import: true,
            minecraft_dir: Some(game.clone()),
            server_jar: None,
            java_home: None,
            inputs: Default::default(),
            output: None,
        };
        let log = |line: &str| {
            eprintln!("Meridian: prepare: {line}");
            if let Setup::Running(progress) = &mut *state.lock().unwrap() {
                progress.note = Some(line.into());
            }
        };
        let progress = |fraction: f32| {
            if let Setup::Running(progress) = &mut *state.lock().unwrap() {
                progress.total = 100;
                progress.done = (fraction * 100.0) as u64;
            }
        };
        // The guard moves into `finish_assets` and disarms when it starts, the one place that
        // joins `asset_worker`; if `prepare_for_launcher` fails first, the closure drops it armed.
        horizon_prepare::prepare_for_launcher(&options, &log, &progress, jdk, move || {
            abort_guard.disarm();
            let verified = asset_worker
                .join()
                .map_err(|_| "The asset download stopped unexpectedly".to_owned())??;
            cancelled(cancel)?;
            Ok(verified)
        })
    })?;
    cancelled(cancel)?;
    let missing = horizon_prepare::check(root, &made)?;
    if missing.is_empty() {
        drop_asset_objects(&game);
        if let Err(error) = controls_art::fetch(&made) {
            eprintln!("Meridian: control artwork: {error}");
        }
        Ok(())
    } else {
        Err(missing.join("; "))
    }
}

#[cfg(test)]
mod account_tests {
    use super::*;

    #[test]
    fn capes_wait_for_restore_and_show_its_account_scoped_failure() {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-cape-restore-{}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir(&root).unwrap();
        let mut backend = Real::with_store(root.clone(), None);
        {
            let mut identity = backend.identity.lock().unwrap();
            identity.shelf.entries.push(Remembered::Microsoft {
                refresh_token: "fixture".into(),
                profile: Some(account::Account {
                    uuid: "069a79f444e94726a5befca90e38aaf5".into(),
                    name: "Owner".into(),
                    skin: None,
                    cape: None,
                }),
            });
            identity.shelf.active = Some(0);
            identity.sign_in = SignIn::Starting;
            identity.cape_generation = 7;
        }
        backend.load_capes();
        assert_eq!(backend.capes(), CapeState::Idle);
        assert_eq!(backend.identity.lock().unwrap().cape_generation, 7);
        {
            let mut identity = backend.identity.lock().unwrap();
            identity.sign_in = SignIn::Failed("Restore failed.".into());
        }
        assert_eq!(backend.capes(), CapeState::Failed("Restore failed.".into()));
        {
            let mut identity = backend.identity.lock().unwrap();
            identity.shelf.entries.push(Remembered::Offline {
                name: "Steve".into(),
            });
            identity.shelf.active = Some(1);
        }
        assert_eq!(backend.capes(), CapeState::Idle);
        drop(backend);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_failed_online_restore_without_a_session_is_retried() {
        let microsoft = Remembered::Microsoft {
            refresh_token: "fixture".into(),
            profile: None,
        };
        let mut identity = Identity::default();
        identity.shelf.entries.push(microsoft);
        identity.shelf.entries.push(Remembered::Offline {
            name: "Steve".into(),
        });
        identity.shelf.active = Some(0);
        identity.sign_in = SignIn::Failed("offline".into());
        assert!(identity.needs_restore_retry());
        identity.sign_in = SignIn::Starting;
        assert!(!identity.needs_restore_retry());
        identity.sign_in = SignIn::Failed("offline".into());
        identity.shelf.active = Some(1);
        assert!(!identity.needs_restore_retry());
        identity.shelf.active = Some(0);
        identity.session = Some(Session::Ely(
            serde_json::from_str(
                r#"{"name":"n","uuid":"u","token":"t","client":"c"}"#,
            )
            .unwrap(),
        ));
        assert!(!identity.needs_restore_retry());
        identity.session = None;
        identity.shelf.entries[0] = Remembered::Ely(
            serde_json::from_str(r#"{"name":"n","uuid":"u","token":"t","client":"c"}"#).unwrap(),
        );
        assert!(identity.needs_restore_retry());
    }

    #[test]
    fn play_without_queued_changes_needs_no_session_and_a_panicking_sync_is_released() {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-appearance-sync-{}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir(&root).unwrap();
        let mut backend = Real::with_store(root.clone(), None);
        {
            let mut identity = backend.identity.lock().unwrap();
            identity.shelf.entries.push(Remembered::Microsoft {
                refresh_token: "fixture".into(),
                profile: Some(account::Account {
                    uuid: "069a79f444e94726a5befca90e38aaf5".into(),
                    name: "Owner".into(),
                    skin: None,
                    cape: None,
                }),
            });
            identity.shelf.active = Some(0);
        }
        // The session is still restoring: nothing queued means Play goes on.
        backend.start_appearance_sync();
        assert_eq!(backend.appearance_sync(), AppearanceSync::Idle);
        let key = "microsoft-069a79f4-44e9-4726-a5be-fca90e38aaf5";
        backend
            .appearance
            .select_cape(&root, key, Some("a".into()), None)
            .unwrap();
        backend.start_appearance_sync();
        assert!(matches!(
            backend.appearance_sync(),
            AppearanceSync::Failed(_)
        ));
        // Signing out forgets what was queued.
        let saved = root.join("skins").join(key).join("appearance.json");
        assert!(saved.exists());
        backend.remove_account(0).unwrap();
        assert!(!saved.exists());
        assert!(!backend.appearance.pending(&root, key).unwrap());
        drop(backend);
        fs::remove_dir_all(&root).unwrap();

        let running = Arc::new(AtomicBool::new(true));
        let status = Arc::new(Mutex::new(("k".to_owned(), AppearanceSync::Syncing)));
        let capes = Arc::new(Mutex::new((3, CapeState::Failed(SYNCING.into()))));
        let guard = SyncGuard {
            running: running.clone(),
            status: status.clone(),
            capes: capes.clone(),
            key: "k".into(),
        };
        let _ = std::thread::spawn(move || {
            let _guard = guard;
            panic!("sync worker failed");
        })
        .join();
        assert!(!running.load(Relaxed));
        assert!(matches!(
            status.lock().unwrap().1,
            AppearanceSync::Failed(_)
        ));
        // The "syncing" cape failure clears for a reload; any other state is left alone.
        assert_eq!(capes.lock().unwrap().1, CapeState::Idle);
        *capes.lock().unwrap() = (3, CapeState::Failed("Offline.".into()));
        drop(SyncGuard {
            running: running.clone(),
            status: status.clone(),
            capes: capes.clone(),
            key: "k".into(),
        });
        assert_eq!(
            capes.lock().unwrap().1,
            CapeState::Failed("Offline.".into())
        );
    }

    #[test]
    fn selected_account_survives_relaunch_until_sign_out() {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "meridian-account-test-{}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("launcher-account.json");
        let launcher = || Real::with_store(dir.clone(), Some(path.clone()));

        let mut first = launcher();
        first.sign_in_offline("First").unwrap();
        let expected = first.sign_in_offline("Offline_2").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        drop(first);

        let mut second = launcher();
        assert_eq!(second.account(), Some(expected));
        assert!(second.game_session().unwrap().is_none());
        assert_eq!(second.accounts().len(), 2);
        second.switch_account(0).unwrap();
        drop(second);
        let mut third = launcher();
        assert_eq!(
            third.account(),
            Some(Account::Offline {
                name: "First".into()
            })
        );
        third.sign_out();
        assert_eq!(third.accounts().len(), 1);
        third.sign_out();
        assert!(!path.exists());
        assert!(launcher().account().is_none());
        fs::remove_dir(dir).unwrap();
    }
}
