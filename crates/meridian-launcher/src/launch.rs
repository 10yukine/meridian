//! The hand-off between the launcher and the game (`docs/launcher-spec.md`, "Hand-off"): each
//! switch is a fresh process, which `launch.json` in the app's folder tells what to play.
mod named_vanilla;
#[cfg(test)]
pub(crate) use named_vanilla::Scratch as NamedVanillaTestRoot;
#[cfg(not(target_os = "android"))]
pub(crate) use named_vanilla::ANDROID_BUILTINS as SHIPPED_MODS;
pub use named_vanilla::{check_named_vanilla_launch, renew_named_vanilla_mods, stored_named_vanilla};

use crate::{GameSession, VANILLA, engines, valid_offline_name};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const FILE: &str = "launch.json";
const SESSION: &str = "launch-session.json";
const LAST_PLAYED: &str = "last-played.txt";
/// Built-in `.hmod` packages carried in the app and seeded into every profile (`<root>/builtin-mods`).
pub const BUILTIN_MODS_DIR: &str = "builtin-mods";
/// Built-in mod IDs kept always enabled and hidden from user-facing Mods lists.
pub const HIDDEN_BUILTIN_MODS: &[&str] = &["meridian_bedrock_hud"];

pub fn is_hidden_builtin_mod(id: &str) -> bool {
    HIDDEN_BUILTIN_MODS.contains(&id)
}

pub(crate) fn valid_mod_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

pub(crate) fn read_local_manifest(path: &Path) -> Option<horizon_mod_package::Manifest> {
    if !path.is_file() {
        return None;
    }
    let text = horizon_mod_package::Package::entry(
        path,
        horizon_mod_package::manifest::MANIFEST,
        horizon_mod_package::manifest::MAX_MANIFEST,
    )
    .ok()
    .flatten()
    .and_then(|bytes| String::from_utf8(bytes).ok())?;
    horizon_mod_package::Manifest::parse(&text)
        .ok()
        .filter(|m| valid_mod_id(&m.id))
}

pub(crate) fn builtin_mod_ids(root: &Path) -> std::collections::BTreeSet<String> {
    horizon_mod_package::find(&root.join(BUILTIN_MODS_DIR))
        .into_iter()
        .filter_map(|path| read_local_manifest(&path).map(|m| m.id))
        .collect()
}

/// Copies built-in `.hmod` files from `<root>/builtin-mods` into `profile_home`'s
/// `horizon-mods/` folder when missing or updated, and switches newly seen built-in mods on
/// unless the player already turned them off (`mod.<id>:false`).
pub fn seed_builtin_mods(root: &Path, profile_home: &Path) {
    seed_builtin_packages(root, profile_home, false);
}

/// A named Vanilla owner never receives non-shipped candidates from the common seed directory.
pub fn seed_named_vanilla_mods(root: &Path, profile_home: &Path) {
    seed_builtin_packages(root, profile_home, true);
}

fn seed_builtin_packages(root: &Path, profile_home: &Path, shipped_only: bool) {
    if shipped_only && !fs::symlink_metadata(root.join(BUILTIN_MODS_DIR)).is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    let sources: Vec<_> = horizon_mod_package::find(&root.join(BUILTIN_MODS_DIR)).into_iter()
        .filter(|path| !shipped_only || (path.file_name().and_then(|n| n.to_str())
            .is_some_and(|name| named_vanilla::ANDROID_BUILTINS.contains(&name))
            && fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())))
        .collect();
    if sources.is_empty() {
        return;
    }
    let mut list = horizon_mod_package::mod_list::ModList::load(profile_home);
    let mut list_changed = false;
    for path in sources {
        let Some(manifest) = read_local_manifest(&path) else {
            continue;
        };
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let target = profile_home
            .join(horizon_mod_package::mod_list::DIR)
            .join(format!("{}.hmod", manifest.id));
        if fs::read(&target).ok().as_deref() != Some(bytes.as_slice())
            && let Err(error) = crate::sources::write_file(&target, &bytes)
        {
            eprintln!(
                "Meridian: cannot write built-in mod {}: {error}",
                target.display()
            );
            continue;
        }
        if is_hidden_builtin_mod(&manifest.id) {
            // Bedrock's display is for touch screens: a PC keeps Java's.
            let (on, off) = if cfg!(windows) {
                (&mut list.disabled, &mut list.enabled)
            } else {
                (&mut list.enabled, &mut list.disabled)
            };
            if !on.contains(&manifest.id) || off.contains(&manifest.id) {
                on.insert(manifest.id.clone());
                off.remove(&manifest.id);
                list_changed = true;
            }
        } else if !list.enabled.contains(&manifest.id) && !list.disabled.contains(&manifest.id) {
            list.enabled.insert(manifest.id);
            list_changed = true;
        }
    }
    if list_changed
        && let Err(error) = crate::sources::write_file(
            &profile_home.join(horizon_mod_package::mod_list::FILE),
            list.serialize().as_bytes(),
        )
    {
        eprintln!("Meridian: cannot update built-in mod list: {error}");
    }
}

/// What the launcher asks the next process to play.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Launch {
    /// The profile's id: its folder ([`crate::profile_dir`]) is the game folder.
    pub profile: String,
    /// Named Vanilla must boot the shipped Android library, not a profile's custom build.
    #[serde(default, skip_serializing_if = "not_vanilla_only")]
    pub vanilla_only: bool,
    /// The Minecraft version the profile plays. Android's Java reads it to load that engine.
    #[serde(default = "engines::main_game", skip_serializing_if = "is_main")]
    pub game: String,
    /// The offline account's name; an online account's comes with its session.
    pub name: Option<String>,
    /// An online account: its session waits in [`session_file`].
    pub session: bool,
    /// An online account playing without a connection: its profile's UUID, so its worlds know
    /// it. Only with `name` and without a session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
}

fn not_vanilla_only(value: &bool) -> bool { !value }
fn is_main(game: &str) -> bool { engines::is_main(game) }

/// What the game process needs from the launcher: its folder and environment.
pub struct GameEnv {
    /// The profile's folder, which the game runs in.
    pub dir: PathBuf,
    pub vars: Vec<(&'static str, std::ffi::OsString)>,
}

/// The hand-off for `launch`: set these on the game's process (Android sets them on itself, a PC
/// on the `Command` it spawns).
pub fn game_env(root: &Path, launch: &Launch) -> GameEnv {
    game_env_with_args(root, launch, &game_args(root))
}

/// Reuse the same arguments a guarded Android entry just validated, without a second file read.
pub fn game_env_with_args(root: &Path, launch: &Launch, args: &[String]) -> GameEnv {
    let mut vars: Vec<(&'static str, std::ffi::OsString)> = vec![
        ("HORIZON_HOME", root.into()),
        ("HORIZON_RESOURCES", engines::resources_dir(root, &launch.game).into()),
    ];
    if launch.session {
        vars.push(("HORIZON_SESSION_FILE", session_file(root).into()));
    }
    if let Some(name) = &launch.name {
        vars.push(("HORIZON_PLAYER_NAME", name.into()));
        let skin = match &launch.uuid {
            // The account's own kept skin, never the one an offline account of this name chose.
            Some(uuid) => {
                vars.push(("HORIZON_PLAYER_UUID", uuid.into()));
                account_skin(root, uuid)
            }
            // The skin this offline name chose on the launcher's Skins page.
            None => offline_skin(root, name),
        };
        if let Some((skin, slim)) = skin {
            vars.push(("HORIZON_OFFLINE_SKIN", skin.into()));
            vars.push((
                "HORIZON_OFFLINE_SKIN_MODEL",
                if slim { "slim" } else { "classic" }.into(),
            ));
        }
    }
    // The game's arguments from Settings.
    if !args.is_empty() {
        vars.push(("HORIZON_EXTRA_ARGS", args.join("
").into()));
    }
    GameEnv {
        dir: crate::profile_dir(root, &launch.profile),
        vars,
    }
}

/// The profile the last game ran with. Every profile's game logs into the shared home
/// (`logs/latest.log`, upstream's layout), so that log is this profile's. None before any.
pub fn last_played(root: &Path) -> Option<String> {
    let id = fs::read_to_string(root.join(LAST_PLAYED)).ok()?;
    Some(id.trim().to_owned()).filter(|id| !id.is_empty())
}

/// The online account's session for the game (`--session-file`): mode 0600, read once and
/// deleted by the game.
pub fn session_file(root: &Path) -> PathBuf {
    root.join(SESSION)
}

/// The main engine's prepared resources, which the launcher itself reads.
pub fn resources_dir(root: &Path) -> PathBuf {
    engines::resources_dir(root, engines::MAIN)
}

/// Removes what only preparing used and the next preparation rebuilds without a download: the
/// data generator's output (its reports sit beside the resources), leftover per-exporter scratch
/// folders/worker logs, and, for every Minecraft version, the preparer's copies of the jars and
/// libraries (imported again from the download cache). Worlds, accounts, settings and the
/// prepared resources stay. Every engine's under `home`.
pub fn drop_prepare_scratch(home: &Path) {
    drop_scratch(home);
    let mut freed = vec![home.join(".local/java25"), home.join(LAUNCHER_CACHE)];
    for engine in &engines::ENGINES {
        let root = engines::root(home, engine.game);
        freed.push(root.join(".local/launcher-downloads"));
        // Another engine's scratch only once it is ready: until then it may be preparing.
        if engine.game != engines::MAIN && engines::ready(home, engine.game) {
            drop_scratch(&root);
        }
    }
    // What a [`free_install_cache`] cut short (the app closed) left to delete.
    for dir in freed {
        let dir = dir.with_extension(FREEING);
        if let Err(e) = fs::remove_dir_all(&dir)
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("Meridian: {} not removed: {e}", dir.display());
        }
    }
}

fn drop_scratch(root: &Path) {
    let local = root.join(".local");
    let mut scratch = vec![
        local.join("datagen"),
        local.join("block-behaviours"),
        local.join("command-registries"),
        local.join("creative-inventory"),
        local.join("datafix-tables"),
        local.join("entity-models"),
        local.join("entity-types"),
        local.join("gameplay-facts"),
        local.join("horizon-client-block-behavior"),
        local.join("horizon-client-collision"),
        local.join("horizon-client-health"),
        local.join("horizon-client-motion"),
        local.join("horizon-client-render"),
        local.join("horizon-client-structures"),
        local.join("mob-data"),
    ];
    if let Ok(versions) = fs::read_dir(local.join("minecraft")) {
        for version in versions.flatten() {
            scratch.extend(["jars", "libraries"].map(|dir| version.path().join(dir)));
        }
    }
    for dir in scratch {
        if let Err(e) = fs::remove_dir_all(&dir)
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("Meridian: {} not removed: {e}", dir.display());
        }
    }
    for log_name in [
        "client-worker.log",
        "server-worker.log",
        "server-blocks-worker.log",
    ] {
        let log_path = local.join(log_name);
        if let Err(e) = remove(&log_path) {
            eprintln!("Meridian: {} not removed: {e}", log_path.display());
        }
    }
}

const FREEING: &str = "freeing";

/// The folder under the launcher's root for [`horizon_core::disk_cache`].
pub const LAUNCHER_CACHE: &str = "launcher-cache";

/// What only installing the game uses and playing never reads: each engine's downloads from
/// Mojang and the Java that prepares them; and the launcher's kept pictures and lists. Each is
/// downloaded again when needed; the prepared resources, worlds, profiles and settings are
/// elsewhere. An engine's
/// downloads stay until its music and languages are in: they need the version's index.
fn install_cache(home: &Path) -> Vec<PathBuf> {
    engines::ENGINES
        .iter()
        .filter(|engine| engines::later_done(home, engine.game))
        .map(|engine| engines::root(home, engine.game).join(".local/launcher-downloads"))
        .chain([home.join(".local/java25"), home.join(LAUNCHER_CACHE)])
        .collect()
}

/// The bytes [`free_install_cache`] would free. Walks thousands of files: call off the UI thread.
pub fn install_cache_size(root: &Path) -> u64 {
    install_cache(root)
        .iter()
        .map(|dir| crate::real::profiles::folder_bytes(dir))
        .sum()
}

/// Frees the install cache: moves it aside at once and deletes it on a worker, so the screen
/// doesn't wait. Call only while nothing installs. A deletion cut short finishes at the next
/// [`drop_prepare_scratch`].
pub fn free_install_cache(root: &Path) -> io::Result<()> {
    let mut aside = Vec::new();
    for dir in install_cache(root) {
        let to = dir.with_extension(FREEING);
        if let Err(e) = fs::remove_dir_all(&to)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
        match fs::rename(&dir, &to) {
            Ok(()) => aside.push(to),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    std::thread::spawn(move || {
        for dir in aside {
            if let Err(e) = fs::remove_dir_all(&dir) {
                eprintln!("Meridian: {} not removed: {e}", dir.display());
            }
        }
    });
    Ok(())
}

/// Writes the hand-off for the next process: the session first, then the file that names it.
pub fn write(root: &Path, launch: &Launch, session: Option<&GameSession>) -> io::Result<()> {
    write_for_pc(root, launch, session)?;
    fs::write(root.join(FILE), serde_json::to_vec(launch)?)
}

/// What a PC hands the game it starts itself: the session, and which profile played last. No
/// `launch.json`: the launcher stays, so there is no next process to read it.
pub fn write_for_pc(root: &Path, launch: &Launch, session: Option<&GameSession>) -> io::Result<()> {
    remove(&session_file(root))?;
    if let Some(session) = session {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        io::Write::write_all(
            &mut options.open(session_file(root))?,
            session.as_json().as_bytes(),
        )?;
    }
    fs::write(root.join(LAST_PLAYED), &launch.profile)
}

/// The launch the previous process asked for, deleted before it is read, so one the game can't
/// start with doesn't start it again and again. None (and a session left behind deleted) when
/// there is none or it doesn't hold up: the launcher shows.
pub fn take(root: &Path) -> Option<Launch> {
    let path = root.join(FILE);
    let launch = fs::read(&path)
        .ok()
        .and_then(|text| {
            fs::remove_file(&path).ok()?;
            serde_json::from_slice::<Launch>(&text).ok()
        })
        .filter(|launch| {
            (launch.profile == VANILLA || crate::real::profiles::safe_id(&launch.profile))
                && launch.name.as_deref().is_none_or(valid_offline_name)
                && launch.uuid.as_deref().is_none_or(|uuid| {
                    !launch.session
                        && launch.name.is_some()
                        && crate::real::canonical_profile_uuid(uuid).as_deref() == Some(uuid)
                })
        });
    if !launch.as_ref().is_some_and(|launch| launch.session) {
        let _ = remove(&session_file(root));
    }
    launch
}

/// The skin a Microsoft account wears on the Skins page (`skins/microsoft-<uuid>/`), and whether
/// its arms are slim. None for an account that keeps none there (Ely.by).
fn account_skin(root: &Path, uuid: &str) -> Option<(PathBuf, bool)> {
    let dir = root.join("skins").join(format!("microsoft-{uuid}"));
    let meta = fs::read(dir.join("slots.json")).ok()?;
    let meta: serde_json::Value = serde_json::from_slice(&meta).ok()?;
    let worn = meta["worn"].as_u64().filter(|slot| *slot < 6)?;
    let slim = meta["slots"][worn as usize].as_bool()?;
    let skin = dir.join(format!("slot-{worn}.png"));
    crate::decode_picked_skin(fs::read(&skin).ok()?).ok()?;
    Some((skin, slim))
}

/// The skins offline accounts chose on Skins: `<name>.classic.png` or `<name>.slim.png`.
const SKINS: &str = "launcher-skins";

/// The skin the offline account `name` chose, and whether its arms are slim: what the game wears
/// for that name (`HORIZON_OFFLINE_SKIN`, `horizon_client::skins::offline_skin`).
pub fn offline_skin(root: &Path, name: &str) -> Option<(PathBuf, bool)> {
    if !valid_offline_name(name) {
        return None;
    }
    [(false, "classic"), (true, "slim")]
        .into_iter()
        .map(|(slim, arms)| (root.join(SKINS).join(format!("{name}.{arms}.png")), slim))
        .find(|(path, _)| path.is_file())
}

/// Keeps `png` (checked: a 64x64 or 64x32 PNG) as the offline account `name`'s skin, in place of
/// the one it had.
pub(crate) fn save_offline_skin(root: &Path, name: &str, png: &[u8], slim: bool) -> io::Result<()> {
    if !valid_offline_name(name) {
        return Err(io::Error::other("not an offline name"));
    }
    let dir = root.join(SKINS);
    fs::create_dir_all(&dir)?;
    let (arms, other) = if slim {
        ("slim", "classic")
    } else {
        ("classic", "slim")
    };
    // Written beside and renamed: a game starting now never reads half a skin.
    let part = dir.join(format!("{name}.part"));
    fs::write(&part, png)?;
    fs::rename(&part, dir.join(format!("{name}.{arms}.png")))?;
    remove(&dir.join(format!("{name}.{other}.png")))
}

/// The game's arguments, as the player typed them on Settings.
const GAME_ARGS: &str = "game-arguments.txt";

/// `text` as arguments: split at spaces, a "quoted part" (or 'quoted') one argument with its
/// spaces. An unclosed quote is refused.
pub fn split_args(text: &str) -> Result<Vec<String>, String> {
    let (mut args, mut word, mut quote, mut in_word) = (Vec::new(), String::new(), None, false);
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                in_word = true;
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    args.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            (None, c) => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err("A quote isn't closed.".into());
    }
    if in_word {
        args.push(word);
    }
    Ok(args)
}

/// What the player typed as the game's arguments (empty: none).
pub fn game_args_text(root: &Path) -> String {
    fs::read_to_string(root.join(GAME_ARGS)).unwrap_or_default()
}

/// The game's arguments: what [`game_args_text`] holds, split.
pub fn game_args(root: &Path) -> Vec<String> {
    split_args(&game_args_text(root)).unwrap_or_default()
}

/// Keeps `text` as the game's arguments, once it splits (see [`split_args`]); empty removes them.
pub(crate) fn save_game_args(root: &Path, text: &str) -> Result<(), String> {
    let text = text.trim();
    split_args(text)?;
    if text.is_empty() {
        return remove(&root.join(GAME_ARGS)).map_err(|e| e.to_string());
    }
    fs::write(root.join(GAME_ARGS), text).map_err(|e| e.to_string())
}

const RUNNING: &str = "launch-running";
const REFUSED: &str = "launch-refused.txt";

/// The game didn't start, for a reason the player should read: the next launcher shows it.
pub fn refuse(root: &Path, reason: &str) -> io::Result<()> {
    fs::write(root.join(REFUSED), reason)
}

/// Why the last game didn't start, if it was refused; asking forgets it.
pub fn take_refusal(root: &Path) -> Option<String> {
    let path = root.join(REFUSED);
    let reason = fs::read_to_string(&path).ok()?;
    fs::remove_file(&path).ok()?;
    Some(reason)
}

/// This install of the app: the folder Android unpacked its library to, new with every install
/// or update (empty off Android).
fn install() -> String {
    fs::read_to_string("/proc/self/maps")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .find(|path| path.ends_with("/libmeridian.so"))
        .unwrap_or_default()
        .to_owned()
}

/// The game is about to run: a marker only its normal end removes, so the launcher can tell
/// next time that it closed unexpectedly (a crash, or Android ending it in the background).
pub fn game_started(root: &Path) -> io::Result<()> {
    fs::write(root.join(RUNNING), install())
}

/// The game ended normally.
pub fn game_ended(root: &Path) {
    let _ = remove(&root.join(RUNNING));
}

/// Whether the last game closed unexpectedly; asking forgets it. One that an install or update
/// ended (`adb install -r` over a running game) ran in another install: not a crash.
pub fn closed_unexpectedly(root: &Path) -> bool {
    let path = root.join(RUNNING);
    let Ok(marker) = fs::read(&path) else {
        return false;
    };
    fs::remove_file(&path).is_ok() && marker == install().as_bytes()
}

/// The settings a profile's game takes from Vanilla's when it has none of its own yet, so a new
/// profile starts the way the player plays instead of with the first-run defaults.
const SETTINGS: [&str; 4] = [
    "options.txt",
    "horizon-graphics.txt",
    "horizon-extras.txt",
    "touch-layout.json",
];

/// Copies Vanilla's settings (`root`) into the profile's folder `profile`, leaving the ones it
/// already has.
pub fn inherit_settings(root: &Path, profile: &Path) -> io::Result<()> {
    if profile == root {
        return Ok(());
    }
    for name in SETTINGS {
        let (from, to) = (root.join(name), profile.join(name));
        if from.is_file() && !to.exists() {
            fs::copy(from, to)?;
        }
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "meridian-launch-{:016x}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_game_env_carries_name_skin_session_and_args() {
        let root = scratch();
        let get = |env: &GameEnv, key: &str| {
            env.vars
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        };
        let offline = Launch {
            vanilla_only: false,
            game: engines::main_game(),
            profile: "my-pack".into(),
            name: Some("Steve".into()),
            session: false,
            uuid: None,
        };
        let env = game_env(&root, &offline);
        assert_eq!(env.dir, root.join("profiles").join("my-pack"));
        assert_eq!(get(&env, "HORIZON_HOME"), Some(root.clone().into_os_string()));
        assert_eq!(get(&env, "HORIZON_PLAYER_NAME"), Some("Steve".into()));
        assert_eq!(get(&env, "HORIZON_SESSION_FILE"), None);
        assert_eq!(get(&env, "HORIZON_OFFLINE_SKIN"), None);
        assert_eq!(get(&env, "HORIZON_EXTRA_ARGS"), None);

        let png = root.join(SKINS).join("Steve.slim.png");
        fs::create_dir_all(png.parent().unwrap()).unwrap();
        fs::write(&png, b"png").unwrap();
        fs::write(root.join(GAME_ARGS), "--width 800 --height 600").unwrap();
        let env = game_env(&root, &offline);
        assert_eq!(get(&env, "HORIZON_OFFLINE_SKIN"), Some(png.into_os_string()));
        assert_eq!(get(&env, "HORIZON_OFFLINE_SKIN_MODEL"), Some("slim".into()));
        assert_eq!(
            get(&env, "HORIZON_EXTRA_ARGS"),
            Some("--width
800
--height
600".into())
        );

        let online = Launch {
            vanilla_only: false,
            game: engines::main_game(),
            profile: VANILLA.into(),
            name: None,
            session: true,
            uuid: None,
        };
        let env = game_env(&root, &online);
        assert_eq!(env.dir, root);
        assert_eq!(get(&env, "HORIZON_SESSION_FILE"), Some(session_file(&root).into_os_string()));
        assert_eq!(get(&env, "HORIZON_PLAYER_NAME"), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_account_without_a_connection_keeps_its_uuid_and_its_worn_skin() {
        const UUID: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
        let root = scratch();
        let get = |env: &GameEnv, key: &str| {
            env.vars
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        };
        let launch = |uuid: &str, name: Option<&str>, session: bool| Launch {
            vanilla_only: false,
            game: engines::main_game(),
            profile: VANILLA.into(),
            name: name.map(str::to_owned),
            session,
            uuid: Some(uuid.into()),
        };
        let account = launch(UUID, Some("Alex"), false);
        // The skin an offline account of the same name chose is not this account's.
        let other = root.join(SKINS).join("Alex.slim.png");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(&other, b"png").unwrap();
        let env = game_env(&root, &account);
        assert_eq!(get(&env, "HORIZON_PLAYER_UUID"), Some(UUID.into()));
        assert_eq!(get(&env, "HORIZON_PLAYER_NAME"), Some("Alex".into()));
        assert_eq!(get(&env, "HORIZON_SESSION_FILE"), None);
        assert_eq!(get(&env, "HORIZON_OFFLINE_SKIN"), None);

        let dir = root.join("skins").join(format!("microsoft-{UUID}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("slots.json"), r#"{"slots":[null,false],"worn":1}"#).unwrap();
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 64, 64);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[255; 64 * 64 * 4])
            .unwrap();
        fs::write(dir.join("slot-1.png"), png).unwrap();
        let env = game_env(&root, &account);
        assert_eq!(
            get(&env, "HORIZON_OFFLINE_SKIN"),
            Some(dir.join("slot-1.png").into_os_string())
        );
        assert_eq!(get(&env, "HORIZON_OFFLINE_SKIN_MODEL"), Some("classic".into()));

        write(&root, &account, None).unwrap();
        assert_eq!(take(&root), Some(account));
        for bad in [
            launch("../saves", Some("Alex"), false),
            launch("069a79f444e94726a5befca90e38aaf5", Some("Alex"), false),
            launch(UUID, None, false),
            launch(UUID, Some("Alex"), true),
        ] {
            write(&root, &bad, None).unwrap();
            assert_eq!(take(&root), None, "{bad:?}");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_launch_is_taken_once_and_a_bad_one_never() {
        let root = scratch();
        let offline = Launch {
            vanilla_only: false,
            game: engines::main_game(),
            profile: VANILLA.into(),
            name: Some("Steve".into()),
            session: false,
            uuid: None,
        };
        write(&root, &offline, None).unwrap();
        assert_eq!(take(&root), Some(offline));
        assert_eq!(take(&root), None);

        let online = Launch {
            vanilla_only: false,
            game: engines::main_game(),
            profile: "my-pack".into(),
            name: None,
            session: true,
            uuid: None,
        };
        write(&root, &online, Some(&GameSession(r#"{"name":"Alex"}"#.into()))).unwrap();
        assert_eq!(take(&root), Some(online));
        // The game reads (and deletes) the session; it's still there for it.
        assert!(session_file(&root).is_file());

        for profile in ["../saves", "Bad Name", ""] {
            let bad = Launch {
                vanilla_only: false,
                game: engines::main_game(),
                profile: profile.into(),
                name: None,
                session: true,
                uuid: None,
            };
            write(&root, &bad, Some(&GameSession("{}".into()))).unwrap();
            assert_eq!(take(&root), None, "{profile}");
            assert!(!session_file(&root).exists(), "{profile}");
            assert!(!root.join(FILE).exists(), "{profile}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_offline_name_keeps_one_skin_with_its_arms() {
        let root = scratch();
        assert_eq!(offline_skin(&root, "Steve"), None);
        save_offline_skin(&root, "Steve", b"wide", false).unwrap();
        let (path, slim) = offline_skin(&root, "Steve").unwrap();
        assert!(!slim);
        assert_eq!(fs::read(path).unwrap(), b"wide");
        // A new choice replaces the old one, arms included.
        save_offline_skin(&root, "Steve", b"thin", true).unwrap();
        let (path, slim) = offline_skin(&root, "Steve").unwrap();
        assert!(slim);
        assert_eq!(fs::read(path).unwrap(), b"thin");
        assert_eq!(fs::read_dir(root.join(SKINS)).unwrap().count(), 1);
        // Each name its own; a name that isn't one is neither written nor read.
        assert_eq!(offline_skin(&root, "Alex"), None);
        assert!(save_offline_skin(&root, "../x", b"x", false).is_err());
        assert_eq!(offline_skin(&root, "../x"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn game_arguments_split_at_spaces_keep_quoted_parts_and_refuse_an_open_quote() {
        assert_eq!(
            split_args(r#"  --render-distance 8 --quickPlaySingleplayer "New World" 'a b'"#)
                .unwrap(),
            ["--render-distance", "8", "--quickPlaySingleplayer", "New World", "a b"]
        );
        assert_eq!(split_args(r#""" x"#).unwrap(), ["", "x"]);
        assert!(split_args("").unwrap().is_empty());
        assert!(split_args(r#"--world "unclosed"#).is_err());

        let root = scratch();
        save_game_args(&root, " --render-distance 8 ").unwrap();
        assert_eq!(game_args(&root), ["--render-distance", "8"]);
        assert!(save_game_args(&root, r#"--world "x"#).is_err());
        assert_eq!(game_args_text(&root), "--render-distance 8", "a refused one keeps the old");
        save_game_args(&root, "").unwrap();
        assert!(game_args(&root).is_empty());
        assert!(!root.join(GAME_ARGS).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn prepare_scratch_goes_and_everything_the_player_needs_stays() {
        let root = scratch();
        let file = |path: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        };
        let gone = [
            ".local/datagen/out/reports/items.json",
            ".local/horizon-client-block-behavior/stamp.json",
            ".local/gameplay-facts/classes/Placeholder.class",
            ".local/server-worker.log",
            ".local/minecraft/26.3/jars/client.jar",
            ".local/minecraft/26.3/libraries/a/b.jar",
            ".local/minecraft/26.4/jars/server.jar",
        ];
        let kept = [
            ".local/minecraft/26.3/prepared.json",
            ".local/horizon-client/26.3/horizon-resources.json",
            ".local/launcher-downloads/versions/26.3/26.3.jar",
            ".local/java25/lib/modules",
            "saves/New World/level.dat",
            "profiles/modded/saves/World/level.dat",
            "launcher-account.json",
            "options.txt",
        ];
        gone.iter().chain(&kept).for_each(|path| file(path));
        drop_prepare_scratch(&root);
        drop_prepare_scratch(&root); // nothing left to remove: no error
        for path in gone {
            assert!(!root.join(path).exists(), "{path}");
        }
        for path in kept {
            assert!(root.join(path).is_file(), "{path}");
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn freeing_space_takes_the_install_cache_and_nothing_the_game_plays_with() {
        let root = scratch();
        let file = |path: &str, bytes: usize| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![0; bytes]).unwrap();
        };
        let cache = [
            ".local/launcher-downloads/assets/objects/ab/abcd",
            ".local/launcher-downloads/versions/26.3/26.3.jar",
            ".local/java25/lib/modules",
            "launcher-cache/0123456789abcdef",
        ];
        let kept = [
            ".local/horizon-client/26.3/horizon-resources.json",
            ".local/horizon-client/26.3/horizon-data.bin",
            ".local/minecraft/26.3/prepared.json",
            "saves/New World/level.dat",
            "profiles/modded/mods/a.horizon",
            "launcher-account.json",
            "options.txt",
        ];
        cache.iter().for_each(|path| file(path, 1000));
        kept.iter().for_each(|path| file(path, 7));
        // Until the music and languages are in, the downloads stay: only Java and the kept
        // pictures and lists can go.
        assert_eq!(install_cache_size(&root), 2000);
        file(&format!(".local/horizon-client/{}/later-assets.done", engines::MAIN), 0);
        assert_eq!(install_cache_size(&root), 4000);
        // Each engine's downloads are judged by its own marker.
        let other = engines::other().game;
        let theirs = engines::root(&root, other).join(".local/launcher-downloads/index");
        fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        fs::write(&theirs, [0; 500]).unwrap();
        assert_eq!(install_cache_size(&root), 4000);
        free_install_cache(&root).unwrap();
        assert!(theirs.is_file());
        cache.iter().for_each(|path| file(path, 1000));
        let marker = engines::resources_dir(&root, other).join("later-assets.done");
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(marker, []).unwrap();
        assert_eq!(install_cache_size(&root), 4500);

        free_install_cache(&root).unwrap();
        assert_eq!(install_cache_size(&root), 0);
        for path in cache {
            assert!(!root.join(path).exists(), "{path}");
        }
        for path in kept {
            assert!(root.join(path).is_file(), "{path}");
        }
        // The worker deletes what was moved aside.
        let aside_gone = || {
            install_cache(&root)
                .iter()
                .all(|dir| !dir.with_extension(FREEING).exists())
        };
        for _ in 0..500 {
            if aside_gone() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(aside_gone());
        // Freeing again finds nothing; a deletion cut short goes at the next scratch sweep.
        free_install_cache(&root).unwrap();
        file(".local/java25.freeing/lib/modules", 1);
        drop_prepare_scratch(&root);
        assert!(!root.join(".local/java25.freeing").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_new_profile_takes_vanillas_settings_and_keeps_its_own() {
        let root = scratch();
        let profile = root.join("profiles/pack");
        fs::create_dir_all(&profile).unwrap();
        fs::write(root.join("options.txt"), "guiScale:3").unwrap();
        fs::write(root.join("touch-layout.json"), "vanilla").unwrap();
        fs::write(profile.join("touch-layout.json"), "own").unwrap();
        inherit_settings(&root, &profile).unwrap();
        assert_eq!(fs::read_to_string(profile.join("options.txt")).unwrap(), "guiScale:3");
        assert_eq!(fs::read_to_string(profile.join("touch-layout.json")).unwrap(), "own");
        assert!(!profile.join("horizon-graphics.txt").exists());

        assert!(!closed_unexpectedly(&root));
        game_started(&root).unwrap();
        game_ended(&root);
        assert!(!closed_unexpectedly(&root));
        game_started(&root).unwrap();
        assert!(closed_unexpectedly(&root));
        assert!(!closed_unexpectedly(&root));
        // Ended by another install (an update): forgotten, not a crash.
        fs::write(root.join(RUNNING), "/data/app/~~old==/lib/arm64/libmeridian.so").unwrap();
        assert!(!closed_unexpectedly(&root));
        assert!(!root.join(RUNNING).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hidden_builtin_mod_stays_seeded_updated_and_enabled() {
        let root = scratch();
        let profile = root.join("profiles/pack");
        fs::create_dir_all(&profile).unwrap();
        let make_hmod = |ver: &str| {
            let manifest = format!(
                "id = \"meridian_bedrock_hud\"\nname = \"Meridian Bedrock HUD\"\nversion = \"{ver}\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n"
            );
            horizon_mod_package::Package::write_files(&manifest, &[]).unwrap()
        };
        let builtin = root.join(BUILTIN_MODS_DIR).join("meridian_bedrock_hud.hmod");
        crate::sources::write_file(&builtin, &make_hmod("0.1.0")).unwrap();
        // Even if explicitly marked disabled in horizon-mods.txt, seeding forces it back on.
        fs::write(
            profile.join(horizon_mod_package::mod_list::FILE),
            "mod.meridian_bedrock_hud:false\n",
        )
        .unwrap();

        seed_builtin_mods(&root, &profile);
        let target = profile
            .join(horizon_mod_package::mod_list::DIR)
            .join("meridian_bedrock_hud.hmod");
        assert!(target.is_file());
        let list = horizon_mod_package::mod_list::ModList::load(&profile);
        assert!(list.enabled.contains("meridian_bedrock_hud"));
        assert!(!list.disabled.contains("meridian_bedrock_hud"));

        let updated = make_hmod("0.2.0");
        crate::sources::write_file(&builtin, &updated).unwrap();
        seed_builtin_mods(&root, &profile);
        assert_eq!(fs::read(&target).unwrap(), updated);
        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod game_tests {
    use super::*;

    #[test]
    fn a_refused_launch_is_told_once() {
        let root = NamedVanillaTestRoot::new();
        assert_eq!(take_refusal(root.path()), None);
        refuse(root.path(), "No.").unwrap();
        assert_eq!(take_refusal(root.path()).as_deref(), Some("No."));
        assert_eq!(take_refusal(root.path()), None);
    }

    #[test]
    fn a_launch_without_a_game_is_the_main_one_and_only_another_is_written() {
        let old: Launch =
            serde_json::from_str(r#"{"profile":"vanilla","name":null,"session":false}"#).unwrap();
        assert_eq!(old.game, engines::MAIN);
        assert!(!serde_json::to_string(&old).unwrap().contains("game"));
        let other = engines::other().game;
        let launch = Launch { game: other.into(), ..old };
        assert!(serde_json::to_string(&launch).unwrap().contains("\"game\""));
        let root = Path::new("home");
        let resources = game_env_with_args(root, &launch, &[])
            .vars.into_iter().find(|(key, _)| *key == "HORIZON_RESOURCES").unwrap().1;
        assert_eq!(PathBuf::from(resources), engines::resources_dir(root, other));
    }
}
