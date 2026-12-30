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
#[cfg(all(target_os = "android", target_arch = "aarch64"))]
pub(crate) use android::native_dir;
#[cfg(not(target_os = "android"))]
mod desktop_java;
mod remembered;
pub(crate) use remembered::canonical_profile_uuid;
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

/// Validate and decode the bytes delivered by the skin picker.
pub fn decode_picked_skin(png: Vec<u8>) -> Result<PickedSkin, String> {
    if png.len() > account::skins::MAX_PNG {
        return Err("That file is too big for a skin.".into());
    }
    let (face, skin) = heads::decode(&png)
        .ok_or_else(|| "Choose a 64×64 or 64×32 PNG skin.".to_owned())?;
    if !skin.chunks_exact(4).any(|pixel| pixel[3] != 0) {
        return Err("This skin is fully transparent.".into());
    }
    Ok(PickedSkin { png, face, skin })
}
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

/// Resolve a restore or repeat sign-in before limiting new Android accounts.
/// A shelf from an older build may already exceed five; keep every entry usable.
fn account_slot(
    entries: &[Remembered],
    item: &Remembered,
    replace: Option<usize>,
    android: bool,
) -> Result<Option<usize>, &'static str> {
    let slot = replace.or_else(|| entries.iter().position(|old| old.same_player(item)));
    if android && slot.is_none() && entries.len() >= 5 {
        return Err("You can save up to 5 accounts on this device.");
    }
    Ok(slot)
}

#[derive(Default)]
struct Identity {
    shelf: Shelf,
    sign_in: SignIn,
    session: Option<Session>,
    cape_generation: u64,
    /// The last restore of the active account failed because there was no connection.
    no_connection: bool,
}

impl Identity {
    fn account_details(&self) -> Option<AccountDetails> {
        let active = self.shelf.active?;
        self.shelf.entries.get(active).map(Remembered::account_details)
    }

    /// A saved Microsoft or Ely.by account without a working session (offline at launch, a restore
    /// cancelled, or the session expired) and no sign-in running: Play and the capes page restart it
    /// instead of staying dead until a relaunch.
    fn needs_restore_retry(&self) -> bool {
        self.no_working_session()
            && !matches!(self.sign_in, SignIn::Starting | SignIn::Code { .. })
            && self
                .shelf
                .active
                .and_then(|i| self.shelf.entries.get(i))
                .is_some_and(|entry| {
                    matches!(entry, Remembered::Microsoft { .. } | Remembered::Ely(_))
                })
    }

    fn no_working_session(&self) -> bool {
        self.session.as_ref().is_none_or(|session| session.game_session().is_err())
    }

    /// See [`Backend::offline_player`].
    fn offline_player(&self) -> Option<OfflinePlayer> {
        if !self.no_connection
            || !matches!(self.sign_in, SignIn::Failed(_))
            || !self.no_working_session()
        {
            return None;
        }
        let entry = self.shelf.entries.get(self.shelf.active?)?;
        if matches!(entry, Remembered::Offline { .. }) {
            return None;
        }
        // None for an account saved before its profile was.
        let details = entry.account_details();
        Some(OfflinePlayer {
            name: details.player_name?,
            uuid: details.uuid?,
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
        let slot = account_slot(
            &self.shelf.entries,
            &item,
            replace,
            cfg!(target_os = "android"),
        )?;
        let mut shelf = self.shelf.clone();
        let account = item.account();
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

/// The games whose base files are prepared.
#[derive(Clone, Default)]
struct Ready(Arc<Mutex<std::collections::BTreeSet<String>>>);

impl Ready {
    fn get(&self, game: &str) -> bool {
        self.0.lock().unwrap().contains(game)
    }

    fn add(&self, game: &str) {
        self.0.lock().unwrap().insert(game.into());
    }

    fn any(&self) -> bool {
        !self.0.lock().unwrap().is_empty()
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
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    active_download_gate: Option<Arc<crate::download_gate::DownloadGate>>,
    /// Stops [`fetch_later`] when the launcher closes; the next start goes on with it.
    later_cancel: Arc<AtomicBool>,
    ready: Ready,
    /// The game the last install was for: its failure shows only on a profile of that game.
    setup_game: String,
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
        let ready = Ready::default();
        for game in engines::offered() {
            if engines::ready(&root, game) {
                ready.add(game);
            }
        }
        let any_ready = ready.any();
        let saved_lang = i18n::saved_language(&root);
        let lang_ready =
            saved_lang == Language::English || i18n::load_for_launcher(&root, saved_lang).is_ok();
        #[cfg(target_os = "android")]
        let lang_cached = (1u128 << Language::ALL.len()) - 1;
        #[cfg(not(target_os = "android"))]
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
            // Only Running and Failed are kept here; [`Backend::setup`] derives the rest.
            setup: Arc::new(Mutex::new(Setup::Needed)),
            setup_cancel: Arc::default(),
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            active_download_gate: None,
            later_cancel: Arc::default(),
            ready,
            setup_game: engines::MAIN.into(),
            reclaimable: Arc::new(AtomicU64::new(if any_ready { MEASURING } else { 0 })),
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
            #[cfg(not(target_os = "android"))]
            backend.fetch_language(saved_lang);
            #[cfg(target_os = "android")]
            {
                *backend.language_download.lock().unwrap() =
                    LanguageDownload::Failed("Could not load the bundled language.".into());
            }
        }
        if any_ready {
            measure_install_cache(&backend.root, &backend.reclaimable);
            spawn_later(
                backend.root.clone(),
                backend.later_cancel.clone(),
                backend.reclaimable.clone(),
            );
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
        run: impl FnOnce(&Mutex<Identity>, &AtomicBool) -> Result<Session, account::SignInError>
        + Send
        + 'static,
    ) {
        self.cancel_sign_in();
        let cancel = Arc::new(AtomicBool::new(false));
        self.sign_in_cancel = cancel.clone();
        let identity = self.identity.clone();
        let file = self.account_file.clone();
        {
            let mut state = identity.lock().unwrap();
            state.sign_in = SignIn::Starting;
            state.no_connection = false;
        }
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
                    Err(error) => {
                        // Only a restore (`replace`): adding another account says nothing about
                        // the active one.
                        state.no_connection = replace.is_some() && error.offline;
                        state.sign_in = SignIn::Failed(error.message);
                    }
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
        let root = self.root.clone();
        let appearance = self.appearance.clone();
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
                        let key = format!("microsoft-{uuid}");
                        let _ = appearance.remember_capes(&root, &key, &capes);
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

    fn account_details(&self) -> Option<AccountDetails> {
        self.identity.lock().unwrap().account_details()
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
        let mut state = self.identity.lock().unwrap();
        let account = state.select(
            Remembered::Offline { name: name.into() },
            None,
            self.account_file.as_deref(),
        )?;
        // Only once the choice is saved: a failed save leaves the running restore to finish.
        // Under the lock, so it can't write its account over this one.
        self.cancel_sign_in();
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

    fn cached_player_head(&self, player: &Account) -> Option<Head> {
        self.heads.ready_head(player)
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

    fn offline_player(&self) -> Option<OfflinePlayer> {
        self.identity.lock().unwrap().offline_player()
    }

    fn retry_sign_in(&mut self) -> bool {
        let retry = self.identity.lock().unwrap().needs_restore_retry();
        if retry {
            self.restore_active();
        }
        retry
    }

    /// Whether the selected profile's game can play, is installing, or failed to.
    fn setup(&self) -> Setup {
        let current = self.setup.lock().unwrap().clone();
        if matches!(current, Setup::Running(_)) {
            return current;
        }
        let game = self.profiles.game(&self.profiles.selected());
        if !self.profiles.offers(&game) {
            Setup::Failed {
                stage: Stage::Check,
                error: engines::unavailable(&game),
            }
        } else if matches!(current, Setup::Failed { .. }) && self.setup_game == game {
            current
        } else if self.ready.get(&game) {
            Setup::Ready
        } else {
            Setup::Needed
        }
    }

    fn main_files_ready(&self) -> bool {
        self.ready.get(engines::MAIN) && !matches!(self.setup(), Setup::Running(_))
    }

    fn profile_game(&self, id: &str) -> String {
        self.profiles.game(id)
    }

    fn offered_games(&self) -> Vec<&'static str> {
        self.profiles.offered()
    }

    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    fn launch_setup<'a>(&self, setup: &'a Setup) -> &'a Setup {
        let game = self.profiles.game(&self.profiles.selected());
        android_launch_setup(setup, self.ready.get(&game))
    }

    fn profiles(&self) -> Vec<Profile> {
        self.profiles
            .list(&|game| self.ready.get(game), self.setup())
    }

    #[cfg(any(target_os = "android", test))]
    fn profile_playtime_seconds(&self, id: &str) -> Option<u64> {
        self.profiles.playtime_seconds(id)
    }

    #[cfg(any(target_os = "android", test))]
    fn recently_played(&self) -> Vec<String> {
        let mut played: Vec<_> = self.profiles().into_iter()
            .filter_map(|p| Some((crate::playtime::last_played(&self.root, &p.id)?, p.id))).collect();
        played.sort_unstable_by(|a, b| b.cmp(a));
        played.into_iter().map(|(_, id)| id).collect()
    }

    fn selected_profile(&self) -> String {
        self.profiles.selected()
    }
    fn select_profile(&mut self, id: &str) -> Result<(), String> {
        self.profiles.select(id)
    }
    fn profile_played(&mut self, id: &str) {
        self.profiles.recount(id);
    }
    fn remove_profile(&mut self, id: &str) -> Result<(), String> {
        self.profiles.remove(id)
    }
    fn create_profile(
        &mut self,
        name: &str,
        preset: Option<&str>,
        mods: &[String],
        game: &str,
    ) -> Result<String, String> {
        self.profiles.create(name, preset, mods, game)
    }
    fn export_profile_recipe(&self, id: &str) -> Result<crate::profile_recipe::ProfileRecipe, String> {
        self.profiles.export_recipe(id)
    }
    fn profile_recipe_copy_job(&self, recipe: crate::profile_recipe::ProfileRecipe)
        -> Option<crate::profile_recipe::CopyJob>
    {
        let store = self.profiles.clone();
        Some(Box::new(move || store.copy_recipe(&recipe)))
    }
    fn copy_profile_recipe(&mut self, recipe: &crate::profile_recipe::ProfileRecipe) -> Result<String, String> {
        self.profiles.copy_recipe(recipe)
    }
    fn profile_kind(&self, id: &str) -> crate::ProfileKind {
        self.profiles.kind(id)
    }
    fn create_named_vanilla(&mut self, name: &str, game: &str) -> Result<String, String> {
        self.profiles.create_named_vanilla(name, game)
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
    fn poll_mod_search(&mut self) -> bool {
        self.profiles.poll_search()
    }
    fn mod_search_stale(&self) -> bool {
        self.profiles.search_stale()
    }
    fn set_search_game(&mut self, game: &str) {
        self.profiles.set_search_game(game);
    }
    fn search_game_without_mods(&self) -> Option<String> {
        self.profiles.search_game_without_mods()
    }
    fn registry_mod_icon(&self, id: &str) -> Option<String> {
        self.profiles.registry_mod_icon(id)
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
        self.profiles.reject_named_vanilla_mods(&profile)?;
        let store = self.profiles.clone();
        Ok(Box::new(move || store.import_mod(&profile, &path, &name)))
    }

    fn warm_runtime(&self) {
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        if !matches!(self.setup(), Setup::Running(_))
            && !self.ready.get(&self.profiles.game(&self.profiles.selected()))
        {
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
        let game = self.profiles.game(id);
        let has_base = self.ready.get(&game);
        if matches!(self.setup(), Setup::Running(_))
            || (self.profiles.kind(id).is_vanilla() && has_base)
        {
            return;
        }
        self.setup_game = game.clone();
        // Mojang's files come down only where someone who owns the game signed in.
        if !has_base && !self.game_allowed() {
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
        let ready = self.ready.clone();
        let reclaimable = self.reclaimable.clone();
        let later_cancel = self.later_cancel.clone();
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        let java_warm = self.java_warm.clone();
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        let gate = (!has_base).then(|| {
            // Another engine's downloads pause at a gate of their own, relayed to it.
            if game == horizon_core::VANILLA_VERSION {
                java_warm.begin_download_gate()
            } else {
                Arc::default()
            }
        });
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        { self.active_download_gate = gate.clone(); }
        stage(&setup, Stage::Check, None);
        let worker = std::thread::Builder::new()
            .name("launcher-setup".into())
            .spawn(move || {
                let result: Result<(), String> = (|| {
                    if !has_base {
                        if game == horizon_core::VANILLA_VERSION {
                            prepare(
                                &engines::root(&root, &game),
                                &setup,
                                &cancel,
                                #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                                &root,
                                #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                                &java_warm,
                                #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                                gate.as_ref().expect("initial setup has a download gate"),
                            )?;
                        } else {
                            // The other engine installs the shared Java itself: one writer.
                            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                            java_warm.stop();
                            cancelled(&cancel)?;
                            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                            let gate = gate.clone().expect("initial setup has a download gate");
                            #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
                            let gate = crate::download_gate::DownloadGate::default();
                            let relay = engines::Relay::new(Some(&setup), &cancel, &gate);
                            engines::prepare_other(&root, &game, false, relay)?;
                        }
                        ready.add(&game);
                        spawn_later(root.clone(), later_cancel, reclaimable.clone());
                        // Installing filled the cache again.
                        reclaimable.store(launch::install_cache_size(&root), Relaxed);
                    }
                    if let Some(entry) = entry {
                        profiles.install(entry, &setup, &cancel, profiles::read_index)?;
                    }
                    Ok(())
                })().map_err(downloads::plain);
                #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                if result.is_err() && let Some(gate) = gate.as_ref() { gate.cancel(); }
                // Before Android enables Retry, release the exact profile's worker slot.
                #[cfg(all(target_os = "android", target_arch = "aarch64"))]
                profiles.finish(&task_id, &result, ready.get(engines::MAIN));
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
                #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
                profiles.finish(&task_id, &result, ready.get(engines::MAIN));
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
        {
            if let Some(gate) = self.active_download_gate.as_ref() { gate.cancel(); }
            self.java_warm.cancel();
        }
    }

    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    fn setup_download(&self) -> Option<crate::SetupDownload> {
        use crate::download_gate::State;
        if !matches!(self.setup(), Setup::Running(p) if p.stage == Stage::Download) { return None; }
        match self.active_download_gate.as_ref()?.state() {
            State::Running => Some(crate::SetupDownload::Downloading),
            State::Pausing => Some(crate::SetupDownload::Pausing),
            State::Paused => Some(crate::SetupDownload::Paused),
            _ => None,
        }
    }

    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    fn set_setup_download_paused(&mut self, paused: bool) -> bool {
        if self.setup_download().is_none() { return false; }
        let Some(gate) = self.active_download_gate.as_ref() else { return false; };
        if paused { gate.pause() } else { gate.resume() }
    }

    fn reclaimable(&self) -> Option<u64> {
        Some(self.reclaimable.load(Relaxed)).filter(|&bytes| bytes != MEASURING)
    }

    fn free_space(&mut self) -> Result<u64, String> {
        // Setup and profile installs share this state: nothing is installing unless it's Running.
        if matches!(self.setup(), Setup::Running(_)) {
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
            Ok(_) => decode_picked_skin(png),
            Err(e) => Err(format!("Could not read the file: {e}")),
        })
    }

    fn take_desktop_skin_picker_result(&mut self) -> Option<Result<Option<PickedSkin>, String>> {
        crate::desktop_picker::take_skin_picker_result()
            .map(|result| result.and_then(|png| png.map(decode_picked_skin).transpose()))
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
        let cached;
        {
            let identity = self.identity.lock().unwrap();
            let status = self.capes.lock().unwrap();
            if status.0 == identity.cape_generation
                && matches!(status.1, CapeState::Loading | CapeState::Ready(_))
            {
                return;
            }
            cached = identity.shelf.active
                .and_then(|i| identity.shelf.entries.get(i))
                .and_then(skin_slots::account_key)
                .and_then(|key| self.appearance.remembered_capes(&self.root, &key).ok().flatten())
                .is_some();
        }
        // A usable local wardrobe shouldn't trigger a sign-in retry while offline.
        // When the session exists, the worker can still refresh ownership by GET.
        if !cached && self.retry_sign_in() {
            return;
        }
        self.cape_worker();
    }

    fn capes(&self) -> CapeState {
        let identity = self.identity.lock().unwrap();
        let Some(key) = identity.shelf.active
            .and_then(|i| identity.shelf.entries.get(i))
            .and_then(skin_slots::account_key)
            .filter(|key| key.starts_with("microsoft-"))
        else {
            return CapeState::Idle;
        };
        let status = self.capes.lock().unwrap();
        let live = status.0 == identity.cape_generation
            && matches!(identity.session, Some(Session::Microsoft(..)));
        // Refreshing or going offline must not hide the wardrobe this account
        // already verified on this device.
        let mut snapshot = match &status.1 {
            ready @ CapeState::Ready(_) if live => ready.clone(),
            _ => match self.appearance.remembered_capes(&self.root, &key) {
                Ok(Some(capes)) => CapeState::Ready(capes),
                _ => match &identity.sign_in {
                    // A failed restore leaves an expired session in place.
                    SignIn::Failed(reason)
                        if identity.session.as_ref().is_none_or(|s| s.game_session().is_err()) =>
                        CapeState::Failed(reason.clone()),
                    _ if live => status.1.clone(),
                    _ => CapeState::Idle,
                },
            },
        };
        if let CapeState::Ready(capes) = &mut snapshot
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
        self.cape_art.get(&self.root, &url)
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
        let fallback;
        let capes = match &status.1 {
            CapeState::Ready(capes) if status.0 == identity.cape_generation
                && matches!(identity.session, Some(Session::Microsoft(..))) => capes,
            _ => {
                fallback = self.appearance.remembered_capes(&self.root, &key)?
                    .ok_or("Load your capes first.")?;
                &fallback
            }
        };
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
        self.appearance.remember_capes(&self.root, &key, capes)?;
        self.appearance.select_cape(&self.root, &key, id, active)
    }

    fn start_appearance_sync(&mut self) {
        let (session, key, offline) = {
            let state = self.identity.lock().unwrap();
            let Some(entry @ Remembered::Microsoft { profile: Some(owner), .. }) =
                state.shelf.active.and_then(|i| state.shelf.entries.get(i))
            else {
                return;
            };
            let Some(key) = skin_slots::account_key(entry) else {
                return;
            };
            let session = match &state.session {
                Some(Session::Microsoft(profile, secrets))
                    if heads::parse_uuid(&profile.uuid) == heads::parse_uuid(&owner.uuid) =>
                {
                    Some((profile.uuid.clone(), secrets.clone()))
                }
                _ => None,
            };
            (session, key, state.offline_player().is_some())
        };
        let mut status = self.appearance_sync.lock().unwrap();
        if status.0 == key && status.1 == AppearanceSync::Syncing {
            return;
        }
        // Without a connection, what is queued waits for a Play that has one.
        if offline {
            *status = (key, AppearanceSync::Idle);
            return;
        }
        // Bind both pending values to this Play before authentication or any
        // worker scheduling can let a subsequent local selection in.
        let choices = match self.appearance.capture_play(&self.root, &key) {
            Ok(Some(choices)) => choices,
            Ok(None) => {
                *status = (key, AppearanceSync::Idle);
                return;
            }
            Err(error) => {
                *status = (key, AppearanceSync::Failed(error));
                return;
            }
        };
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
        let (identity, status, file, capes) = (
            self.identity.clone(),
            self.appearance_sync.clone(),
            self.account_file.clone(),
            self.capes.clone(),
        );
        let worker_key = key.clone();
        let appearance_store = self.appearance.clone();
        let root = self.root.clone();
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
                choices.apply(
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
                        let _ = appearance_store.remember_capes(&root, &worker_key, &list);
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

    fn set_saved_skin_model(&mut self, owner: &Account, slot: usize, slim: bool) -> Result<(), String> {
        let entry = {
            let identity = self.identity.lock().unwrap();
            identity.shelf.active.and_then(|i| identity.shelf.entries.get(i))
                .filter(|entry| entry.account() == *owner).cloned()
        }.ok_or_else(|| "The active account changed.".to_owned())?;
        self.skin_slots.set_model(&self.root, &entry, slot, slim, |skin| {
            match &entry {
                Remembered::Microsoft { .. } => {
                    let key = skin_slots::account_key(&entry).ok_or("No Microsoft profile.")?;
                    // select_skin edits local appearance state; only Play starts the sync.
                    self.appearance.select_skin(&self.root, &key,
                        appearance::Skin { png: skin.png.clone(), slim })
                }
                Remembered::Offline { name } => {
                    launch::save_offline_skin(&self.root, name, &skin.png, slim)
                        .map_err(|e| e.to_string())?;
                    // The filename carries the model but the face bytes are identical.
                    if let Some(url) = heads::offline_skin(&self.root, owner) {
                        self.heads.reuse_face_at(owner, url, &skin.png);
                    }
                    Ok(())
                }
                _ => Err("Skin models are unavailable for this account.".into()),
            }
        })?;
        Ok(())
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
        crate::game_settings::load_inheriting(&crate::profile_dir(&self.root, profile), &self.root)
    }

    fn set_game_options(&mut self, profile: &str, options: GameOptions) -> Result<(), String> {
        let dir = crate::profile_dir(&self.root, profile);
        // A profile not played yet gets Vanilla's files first: the save changes only its own lines.
        crate::launch::inherit_settings(&self.root, &dir).map_err(|e| e.to_string())?;
        crate::game_settings::save(&dir, options)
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
        #[cfg(any(target_os = "android", windows))]
        {
            if let Err(err) = i18n::load_for_launcher(&self.root, language) {
                *self.language_download.lock().unwrap() = LanguageDownload::Failed(err);
                return;
            }
            if i18n::save_language(&self.root, language).is_err() {
                *self.language_download.lock().unwrap() =
                    LanguageDownload::Failed("Could not save the selected language.".into());
                return;
            }
            *self.language.lock().unwrap() = language;
            *self.language_download.lock().unwrap() = LanguageDownload::Idle;
            i18n::set(language);
        }
        #[cfg(not(any(target_os = "android", windows)))]
        {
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
            vanilla_only: false,
            game: engines::MAIN.into(),
            profile: "pack".into(),
            name: Some("Steve".into()),
            session: false,
            uuid: None,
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
        // Vanilla is the main game's, whatever this program was built for.
        release.profiles.games.push(engines::MAIN);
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

/// [`fetch_later`] on a thread of its own, one ready engine after the other, then the install
/// cache measured again: it counts an engine's downloads only once this is done.
fn spawn_later(home: PathBuf, cancel: Arc<AtomicBool>, reclaimable: Arc<AtomicU64>) {
    let _ = std::thread::Builder::new()
        .name("launcher-later-assets".into())
        .spawn(move || {
            if LATER.swap(true, Relaxed) {
                return;
            }
            // Each once a start, so a failure doesn't repeat; one readied meanwhile is found.
            let mut tried = Vec::new();
            while !cancel.load(Relaxed)
                && let Some(game) = engines::offered().into_iter().find(|game| {
                    !tried.contains(game)
                        && !engines::later_done(&home, game)
                        && engines::ready(&home, game)
                })
            {
                tried.push(game);
                let result = if game == horizon_core::VANILLA_VERSION {
                    fetch_later(&engines::root(&home, game), &cancel)
                } else {
                    let gate = crate::download_gate::DownloadGate::default();
                    let relay = engines::Relay::new(None, &cancel, &gate);
                    engines::prepare_other(&home, game, true, relay)
                };
                if let Err(error) = result {
                    eprintln!("Meridian: {game} music and languages: {error}");
                }
            }
            if !tried.is_empty() {
                reclaimable.store(launch::install_cache_size(&home), Relaxed);
            }
            LATER.store(false, Relaxed);
        });
}

/// `meridian_engine_prepare_v1`, in an engine library the launcher didn't start from: this
/// engine's base files under its own root (`later`: its music and languages), with the shared
/// Java. Progress goes to `report`; returns 0 when done.
pub fn engine_prepare(
    home: &Path,
    later: bool,
    report: &mut dyn FnMut(&str) -> std::ffi::c_int,
) -> std::ffi::c_int {
    let root = engines::root(home, horizon_core::VANILLA_VERSION);
    let setup = Arc::new(Mutex::new(Setup::Needed));
    stage(&setup, Stage::Check, None);
    let cancel = Arc::new(AtomicBool::new(false));
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    let java_warm = Arc::new(android::JavaWarm::new());
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    let gate = java_warm.begin_download_gate();
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    let gate = Arc::new(crate::download_gate::DownloadGate::default());
    let stop = || {
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        java_warm.cancel();
    };
    let work = || {
        if later {
            return fetch_later(&root, &cancel);
        }
        prepare(
            &root,
            &setup,
            &cancel,
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            home,
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            &java_warm,
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            &gate,
        )?;
        launch::drop_prepare_scratch(&root);
        Ok(())
    };
    engines::run_reported(&setup, &cancel, &gate, &stop, work, report)
}

/// The assets the game starts without (music, records, the other languages: about 380 MB of
/// 485), downloaded after the first start and imported into its resources, so a first start waits
/// for a fifth of the download. Runs at each start until done; a cut-short run keeps what it got.
/// It needs the install cache's version file and index, which Free Up Space keeps until this is
/// done ([`launch::free_install_cache`]).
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
    // Rebuild `horizon-data.bin` atomically with all newly imported languages instead of deleting it
    // and forcing the next game launch to scan thousands of loose files.
    controls_art::rebuild_prepared_cache(&resources).map_err(|e| e.to_string())?;
    sources::write_file(&done, b"")?;
    // Only after the marker: a launcher closed during the rebuild must not download it all again.
    drop_asset_objects(&game);
    Ok(())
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
    // Where Java lives, which every engine shares; `root` is this engine's.
    #[cfg(all(target_os = "android", target_arch = "aarch64"))] java_root: &Path,
    #[cfg(all(target_os = "android", target_arch = "aarch64"))] java_warm: &Arc<android::JavaWarm>,
    #[cfg(all(target_os = "android", target_arch = "aarch64"))] gate: &Arc<crate::download_gate::DownloadGate>,
) -> Result<(), String> {
    let lock: serde_json::Value = serde_json::from_str(LOCK).map_err(|e| e.to_string())?;
    let pins = sources::Pins::read(&lock).ok_or("Missing Minecraft version pins.")?;
    let resources = horizon_prepare::resources_dir(root, &pins.version, None);
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    sources::write_file(&root.join("research-lock.json"), LOCK.as_bytes())?;
    if horizon_prepare::check(root, &resources).is_ok_and(|missing| missing.is_empty()) {
        return Ok(());
    }

    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    stage(state, Stage::Download, Some("Downloading Minecraft files".into()));
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    let transfer_gate = Some(Arc::clone(gate));
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    let transfer_gate = None;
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
    let java_bytes = if android::installed(java_root) {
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
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    stage(state, Stage::Download, Some("Downloading Minecraft files".into()));
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    let (plan, asset_bytes) = {
        let mut plan = plan;
        let bytes = mojang::pending(&mut plan.assets.downloads);
        (plan, bytes)
    };
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    let asset_bytes = 0;
    sized(state, java_bytes.saturating_add(plan.pending_bytes).saturating_add(asset_bytes));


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
                .download_paced(asset_pacer.clone(), cancel, &asset_abort, transfer_gate.clone(),
                    transfer_gate.as_ref().map(|_| Arc::clone(&on_bytes)))
        });

        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        let (java_stop, java_done) = (AtomicBool::new(false), AtomicBool::new(false));
        let jdk = std::thread::scope(|dl_scope| {
            // The Java worker stops on the user's cancel or on a game-file error; the error must
            // not set `cancel`, or the player would see "Cancelled" instead of what went wrong.
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            let java = dl_scope.spawn(|| {
                let _done = AbortOnDrop(&java_done, true);
                java_warm.ensure_jdk(java_root, &java_stop, Arc::clone(&on_bytes), gate)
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
                mojang::download_game_files(&plan, cancel, Arc::clone(&on_bytes), &note_log, transfer_gate.clone());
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

        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        let verified_assets = {
            let verified = asset_worker.join().map_err(|_| "The asset download stopped unexpectedly".to_owned())??;
            abort_guard.disarm();
            // A late pause that wins while the last chunk drains holds the
            // Download stage open until the user resumes or cancels.
            while !gate.complete() {
                cancelled(cancel)?;
                if gate.state() == crate::download_gate::State::Cancelled {
                    return Err(downloads::CANCELLED.into());
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            verified
        };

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
            #[cfg(all(target_os = "android", target_arch = "aarch64"))]
            let verified = verified_assets;
            #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
            let verified = {
                abort_guard.disarm();
                asset_worker.join().map_err(|_| "The asset download stopped unexpectedly".to_owned())??
            };
            cancelled(cancel)?;
            Ok(verified)
        })
    })?;
    // A finished preparation is finished: preparing takes no cancel flag, so a late one is dropped.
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
    fn account_details_follow_only_the_active_entry() {
        let mut identity = Identity::default();
        identity.shelf.entries = vec![
            Remembered::Offline { name: "Steve".into() },
            Remembered::Offline { name: "Alex".into() },
        ];
        assert!(identity.account_details().is_none());
        for (index, expected) in [(0, "Steve"), (1, "Alex")] {
            identity.shelf.active = Some(index);
            let details = identity.account_details().unwrap();
            assert_eq!(details.player_name.as_deref(), Some(expected));
        }
        identity.shelf.active = Some(2);
        assert!(identity.account_details().is_none());
    }

    #[test]
    fn android_account_limit_counts_the_active_slot_and_preserves_legacy_shelves() {
        let offline = |i: usize| Remembered::Offline {
            name: format!("QA_{i}"),
        };
        let mut entries: Vec<_> = (0..4).map(offline).collect();
        assert_eq!(account_slot(&entries, &offline(4), None, true), Ok(None));
        entries.push(offline(4));
        assert!(account_slot(&entries, &offline(5), None, true).is_err());
        assert_eq!(account_slot(&entries, &offline(5), None, false), Ok(None));
        assert_eq!(account_slot(&entries, &offline(2), None, true), Ok(Some(2)));

        entries.push(offline(5));
        assert!(account_slot(&entries, &offline(6), None, true).is_err());
        assert_eq!(account_slot(&entries, &offline(5), None, true), Ok(Some(5)));
    }

    #[test]
    fn android_account_limit_allows_refresh_and_matches_identity_not_display_name() {
        let online = |uuid: &str, name: &str| Remembered::Microsoft {
            profile: Some(account::Account {
                uuid: uuid.into(),
                name: name.into(),
                skin: None,
                cape: None,
            }),
            refresh_token: "fixture".into(),
        };
        let mut entries: Vec<_> = (0..4)
            .map(|i| Remembered::Offline {
                name: format!("QA_{i}"),
            })
            .collect();
        entries.push(online("a", "QA_4"));
        let renamed = online("a", "Renamed");
        assert_eq!(account_slot(&entries, &renamed, None, true), Ok(Some(4)));
        assert!(account_slot(&entries, &online("b", "QA_4"), None, true).is_err());

        // A legacy entry may not have a cached profile until its first refresh.
        entries[4] = Remembered::Microsoft {
            profile: None,
            refresh_token: "fixture".into(),
        };
        assert_eq!(account_slot(&entries, &renamed, Some(4), true), Ok(Some(4)));
    }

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
            // An expired session stays after a failed restore.
            let owner: account::Account = serde_json::from_value(serde_json::json!(
                {"uuid": "069a79f444e94726a5befca90e38aaf5", "name": "n", "skin": null, "cape": null}
            ))
            .unwrap();
            let secrets = serde_json::from_value(serde_json::json!(
                {"refresh_token": "r", "minecraft_token": "t", "minecraft_expires_at": 0}
            ))
            .unwrap();
            backend.identity.lock().unwrap().session = Some(Session::Microsoft(owner, secrets));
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
    fn offline_wardrobe_uses_the_right_cached_microsoft_capes() {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-cape-cache-{}", u64::from_ne_bytes(nonce)
        ));
        fs::create_dir(&root).unwrap();
        let mut backend = Real::with_store(root.clone(), None);
        let account = |uuid: &str, name: &str| Remembered::Microsoft {
            refresh_token: "fixture".into(),
            profile: Some(account::Account {
                uuid: uuid.into(), name: name.into(), skin: None, cape: None,
            }),
        };
        let key;
        {
            let mut identity = backend.identity.lock().unwrap();
            identity.shelf.entries = vec![
                account("069a79f444e94726a5befca90e38aaf5", "One"),
                account("5627dd98e6be3c21b8a8e92344183641", "Two"),
            ];
            key = skin_slots::account_key(&identity.shelf.entries[0]).unwrap();
            identity.shelf.active = Some(0);
            identity.sign_in = SignIn::Failed("Offline".into());
        }
        let item = |id: &str, active| Cape { id: id.into(), name: id.into(), url: None, active };
        backend.appearance.remember_capes(&root, &key, &[item("a", true), item("b", false)]).unwrap();
        backend.appearance = appearance::Store::default(); // reconnect nothing, read the persisted list
        backend.load_capes();
        assert_eq!(backend.capes(), CapeState::Ready(vec![item("a", true), item("b", false)]));
        assert!(backend.use_cape(Some("unknown".into())).is_err());
        backend.use_cape(Some("b".into())).unwrap();
        assert_eq!(backend.capes(), CapeState::Ready(vec![item("a", false), item("b", true)]));
        assert!(backend.appearance.pending(&root, &key).unwrap());
        assert_eq!(backend.appearance_sync(), AppearanceSync::Idle);
        backend.appearance = appearance::Store::default();
        assert_eq!(backend.capes(), CapeState::Ready(vec![item("a", false), item("b", true)]));
        backend.identity.lock().unwrap().shelf.active = Some(1);
        assert!(!matches!(backend.capes(), CapeState::Ready(_)));
        assert!(backend.use_cape(Some("b".into())).is_err());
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
        // A cancelled or dismissed restore leaves no one running one.
        identity.sign_in = SignIn::Idle;
        assert!(identity.needs_restore_retry());
        let owner: account::Account = serde_json::from_value(serde_json::json!(
            {"uuid": "069a79f444e94726a5befca90e38aaf5", "name": "n", "skin": null, "cape": null}
        ))
        .unwrap();
        let secrets = |expires: u64| {
            serde_json::from_value(serde_json::json!(
                {"refresh_token": "r", "minecraft_token": "t", "minecraft_expires_at": expires}
            ))
            .unwrap()
        };
        identity.session = Some(Session::Microsoft(owner.clone(), secrets(u64::MAX)));
        assert!(!identity.needs_restore_retry());
        // An expired session is renewed while the launcher stays open.
        identity.session = Some(Session::Microsoft(owner, secrets(0)));
        assert!(identity.needs_restore_retry());
        identity.session = None;
        identity.shelf.entries[0] = Remembered::Ely(
            serde_json::from_str(r#"{"name":"n","uuid":"u","token":"t","client":"c"}"#).unwrap(),
        );
        assert!(identity.needs_restore_retry());
    }

    #[test]
    fn only_a_restore_without_a_connection_offers_the_saved_player() {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-offline-player-{}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir(&root).unwrap();
        let mut backend = Real::with_store(root.clone(), None);
        let account = |profile| Remembered::Microsoft {
            refresh_token: "fixture".into(),
            profile,
        };
        {
            let mut identity = backend.identity.lock().unwrap();
            identity.shelf.entries.push(account(Some(account::Account {
                uuid: "069a79f444e94726a5befca90e38aaf5".into(),
                name: "Owner".into(),
                skin: None,
                cape: None,
            })));
            identity.shelf.entries.push(account(None));
            identity.shelf.active = Some(0);
        }
        let fail = |backend: &mut Real, replace, offline| {
            backend.start_sign_in(replace, move |_, _| {
                Err(account::SignInError {
                    message: "fixture".into(),
                    offline,
                })
            });
            while backend.sign_in() == SignIn::Starting {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            backend.offline_player()
        };
        let owner = OfflinePlayer {
            name: "Owner".into(),
            uuid: "069a79f4-44e9-4726-a5be-fca90e38aaf5".into(),
        };
        assert_eq!(fail(&mut backend, Some(0), true), Some(owner.clone()));
        // A queued skin neither holds Play up nor is given up.
        let skin = appearance::Skin {
            png: vec![1],
            slim: false,
        };
        let key = "microsoft-069a79f4-44e9-4726-a5be-fca90e38aaf5";
        backend.appearance.select_skin(&root, key, skin).unwrap();
        backend.start_appearance_sync();
        assert_eq!(backend.appearance_sync(), AppearanceSync::Idle);
        // Refused, or another account that couldn't be added: not offered.
        assert_eq!(fail(&mut backend, Some(0), false), None);
        assert_eq!(fail(&mut backend, None, true), None);
        // No saved profile: nothing to play as.
        backend.identity.lock().unwrap().shelf.active = Some(1);
        assert_eq!(fail(&mut backend, Some(1), true), None);
        drop(backend);
        let _ = fs::remove_dir_all(root);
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

/// A terminal profile error is not a missing shared game install. Keep running jobs and
/// cold failures unchanged; only a positively verified warm base permits other profiles.
#[cfg(any(test, all(target_os = "android", target_arch = "aarch64")))]
fn android_launch_setup(setup: &Setup, base_ready: bool) -> &Setup {
    if base_ready && matches!(setup, Setup::Failed { .. }) {
        &Setup::Ready
    } else {
        setup
    }
}

#[cfg(test)]
mod android_launch_setup_tests {
    use super::*;

    #[test]
    fn warm_terminal_failure_does_not_poison_shared_runtime() {
        for error in ["Setup canceled", "Mod registry unavailable"] {
            let failed = Setup::Failed { stage: Stage::Download, error: error.into() };
            assert!(matches!(android_launch_setup(&failed, true), Setup::Ready));
            assert!(std::ptr::eq(android_launch_setup(&failed, false), &failed));
            assert!(matches!(failed, Setup::Failed { .. }));
        }
        let running = Setup::Running(crate::Progress {
            stage: Stage::Check, done: 0, total: 0, bytes_per_second: 0, note: None,
        });
        assert!(std::ptr::eq(android_launch_setup(&running, true), &running));
        let needed = Setup::Needed;
        assert!(std::ptr::eq(android_launch_setup(&needed, true), &needed));
    }
}

#[cfg(test)]
mod game_options_tests {
    use super::*;

    #[test]
    fn one_switch_before_the_first_play_keeps_vanillas_other_settings() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-options-{:016x}",
            u64::from_ne_bytes(nonce)
        ));
        let profile = root.join("profiles/new");
        fs::create_dir_all(&profile).unwrap();
        let vanilla = "version:4892\nrenderDistance:9\nautoJump:true\nmaxFps:90\n";
        fs::write(root.join("options.txt"), vanilla).unwrap();
        let mut real = Real::with_store(root.clone(), None);
        let mut options = real.game_options("new");
        assert!(options.auto_jump, "Vanilla's, while the profile has none");
        options.coords = true;
        real.set_game_options("new", options).unwrap();
        let saved = fs::read_to_string(profile.join("options.txt")).unwrap();
        for line in ["renderDistance:9", "autoJump:true", "maxFps:90"] {
            assert!(saved.lines().any(|l| l == line), "{line}: {saved}");
        }
        assert!(real.game_options("new").coords);
        assert_eq!(fs::read_to_string(root.join("options.txt")).unwrap(), vanilla);
        let _ = fs::remove_dir_all(root);
    }
}
