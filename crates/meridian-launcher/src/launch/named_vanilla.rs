//! Read-only launch preflight for a launcher-created, mod-free, non-root owner.
use super::{BUILTIN_MODS_DIR, VANILLA};
use crate::ProfileKind;
use std::{fs, io, path::{Path, PathBuf}};

/// The two packages carried into the Android APK by meridian-android::carry_builtin_mods.
/// Merely having another package in builtin-mods does not make it trusted for this kind.
pub(crate) const ANDROID_BUILTINS: &[&str] = &["logical_zoom.hmod", "meridian_bedrock_hud.hmod"];

pub fn stored_named_vanilla(root: &Path, profile: &str) -> Result<bool, String> {
    Ok(profile != VANILLA
        && crate::real::profiles::stored_profile(root, profile)?
            .is_some_and(|(kind, _)| kind == ProfileKind::Vanilla))
}

fn owned_directory(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let path = parent.join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| "The Vanilla profile folder is unavailable.")?;
    let real = path.canonicalize().map_err(|_| "The Vanilla profile folder is unavailable.")?;
    if !meta.file_type().is_dir() || real.parent() != Some(parent) {
        return Err("The Vanilla profile folder points outside its owner.".into());
    }
    Ok(real)
}

/// Copies the shipped packages of `profile`'s engine over the ones it has: the app may have been
/// updated since. Never through a folder that belongs to another instance.
pub fn renew_named_vanilla_mods(root: &Path, profile: &str, game: &str) {
    use crate::real::profiles::{child_dir, safe_id};
    if safe_id(profile)
        && let Ok(root) = root.canonicalize()
        && let Ok(profiles) = child_dir(&root, "profiles")
        && let Ok(home) = child_dir(&profiles, profile)
        && fs::symlink_metadata(home.join(horizon_mod_package::mod_list::DIR))
            .is_ok_and(|meta| meta.file_type().is_dir())
    {
        super::seed_named_vanilla_mods(&crate::engines::root(&root, game), &home);
    }
}

fn packages_are_shipped(root: &Path, home: &Path, leaf: &str) -> Result<(), String> {
    const FOREIGN: &str = "Remove external mods from this named Vanilla profile before playing.";
    let path = home.join(leaf);
    let items = match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Ok(meta) if meta.file_type().is_dir() => fs::read_dir(&path).map_err(|_| FOREIGN)?,
        _ => return Err(FOREIGN.into()),
    };
    for item in items {
        let item = item.map_err(|_| FOREIGN)?;
        let name = item.file_name();
        let name = name.to_str().ok_or(FOREIGN)?;
        // The game keeps its mods' settings beside the packages. With a manifest in it,
        // though, the loader would take it for a mod.
        if leaf == horizon_mod_package::mod_list::DIR
            && name == horizon_mod_package::manifest::STORAGE_DIR
            && item.file_type().is_ok_and(|ty| ty.is_dir())
            && !item.path().join(horizon_mod_package::manifest::MANIFEST).exists()
        {
            continue;
        }
        // Neither package/native directory aliases nor alternate native-library paths are safe.
        if leaf != horizon_mod_package::mod_list::DIR || !ANDROID_BUILTINS.contains(&name)
            || !item.file_type().is_ok_and(|ty| ty.is_file())
        {
            return Err(FOREIGN.into());
        }
        let shipped_dir = owned_directory(root, BUILTIN_MODS_DIR)?;
        let shipped = shipped_dir.join(name);
        let shipped_meta = fs::symlink_metadata(&shipped).map_err(|_| FOREIGN)?;
        let candidate = item.metadata().map_err(|_| FOREIGN)?;
        if !shipped_meta.is_file() || candidate.len() != shipped_meta.len()
            || fs::read(item.path()).map_err(|_| FOREIGN)? != fs::read(&shipped).map_err(|_| FOREIGN)?
        {
            return Err(FOREIGN.into());
        }
    }
    Ok(())
}

/// Check exact owned paths, the same arguments the game consumes, and the allowed package
/// inventory before compiling or entering the game. Never remove anything to make a check pass.
pub fn check_named_vanilla_launch(root: &Path, profile: &str, args: &[String]) -> Result<(), String> {
    if !crate::real::profiles::safe_id(profile) || !stored_named_vanilla(root, profile)? {
        return Err("The requested named Vanilla profile does not exist.".into());
    }
    let root = root.canonicalize().map_err(|_| "The launcher folder is unavailable.")?;
    // The shipped packages are the profile's engine's.
    let game = crate::real::profiles::stored_profile(&root, profile)?
        .map_or_else(crate::engines::main_game, |(_, game)| game);
    let shipped = crate::engines::root(&root, &game);
    let profiles = owned_directory(&root, "profiles")?;
    let home = owned_directory(&profiles, profile)?;
    let parsed = horizon_mod_package::selection::LaunchArguments::parse(
        args.iter().cloned(), &home, &root, Some(root.as_os_str()),
    ).map_err(|e| e.to_string())?;
    if parsed.context.game_dir != home || parsed.context.home != root || !parsed.context.dev_mods.is_empty()
        || parsed.rest.iter().any(|arg| {
            use horizon_mod_package::selection::Argument;
            match arg {
                // The upstream converter is a different operation, not a profile launch.
                Argument::Dedicated(_) | Argument::Convert(_) => true,
                Argument::Value(name, world) if matches!(name.as_str(), "--world" | "--quickPlaySingleplayer") => {
                    let mut parts = Path::new(world).components();
                    world.contains(['/', '\\'])
                        || !matches!((parts.next(), parts.next()), (Some(std::path::Component::Normal(_)), None))
                        || fs::symlink_metadata(home.join("saves").join(world))
                            .is_ok_and(|metadata| !metadata.file_type().is_dir())
                }
                Argument::Value(name, _) => matches!(name.as_str(), "--player-dir" | "--resources"),
                Argument::Switch(name) => matches!(name.as_str(), "--game-tests" | "--developer-single-player"),
            }
        })
    {
        return Err("Named Vanilla cannot change the game folder or load development mods.".into());
    }
    // A stock loader must never inherit another owner's saves or pack folders.
    for leaf in ["saves", "resourcepacks", "shaderpacks"] {
        match fs::symlink_metadata(home.join(leaf)) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("A world or pack folder points outside its Vanilla profile.".into()),
        }
    }
    for leaf in [
        horizon_mod_package::mod_list::DIR,
        horizon_mod_package::mod_list::NATIVE_DIR,
        "native-libs",
    ] {
        packages_are_shipped(&shipped, &home, leaf)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) struct Scratch(PathBuf);

#[cfg(test)]
impl Scratch {
    pub(crate) fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let path = std::env::temp_dir().join(format!(
            "named-vanilla-{}-{}-{}", std::process::id(), now.as_nanos(), NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    pub(crate) fn path(&self) -> &Path { &self.0 }
}

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Scratch, PathBuf) {
        let scratch = Scratch::new();
        let root = scratch.path();
        let home = root.join("profiles/quiet");
        fs::create_dir_all(&home).unwrap();
        fs::write(root.join("launcher-profiles.json"), br#"{
            "entries": [
                {"id":"quiet","name":"Quiet","kind":"vanilla","installed":true,"mods":[]},
                {"id":"legacy","name":"Legacy","installed":true,"mods":[]}
            ], "selected": "quiet"
        }"#).unwrap();
        (scratch, home)
    }

    #[test]
    fn named_vanilla_launch_requires_real_kind_and_keeps_default_owner() {
        let (scratch, _) = fixture();
        let root = scratch.path();
        assert!(stored_named_vanilla(root, "quiet").unwrap());
        assert!(!stored_named_vanilla(root, "legacy").unwrap());
        assert!(!stored_named_vanilla(root, VANILLA).unwrap());
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_ok());
        assert!(check_named_vanilla_launch(root, "quiet", &["--render-distance".into(), "8".into()]).is_ok());
        assert!(check_named_vanilla_launch(root, "legacy", &[]).is_err());
        assert!(check_named_vanilla_launch(root, VANILLA, &[]).is_err());
        for args in [
            vec!["--gameDir", "../legacy"], vec!["--home", "/other-owner"],
            vec!["--dev-mod", "external.hmod"], vec!["--dedicated"],
            vec!["--player-dir", "../legacy"], vec!["--game-tests"],
            vec!["convert"],
            vec!["--world", "../legacy/saves/Other"], vec!["--world", "/outside"],
            vec!["--quickPlaySingleplayer", "../../outside"],
        ] {
            let args: Vec<_> = args.into_iter().map(str::to_owned).collect();
            assert!(check_named_vanilla_launch(root, "quiet", &args).is_err(), "{args:?}");
        }
        let handoff = super::super::Launch { profile: "quiet".into(), vanilla_only: true, game: crate::engines::main_game(), name: None, session: false, uuid: None };
        let wire = serde_json::to_value(&handoff).unwrap();
        assert_eq!(wire["vanilla_only"], true);
        let old: super::super::Launch = serde_json::from_str(r#"{"profile":"legacy","name":null,"session":false}"#).unwrap();
        assert!(!old.vanilla_only);
        assert!(serde_json::to_value(&old).unwrap().get("vanilla_only").is_none());
    }

    #[test]
    fn named_vanilla_launch_allows_only_matching_shipped_bytes_and_no_native_override() {
        let (scratch, home) = fixture();
        let root = scratch.path();
        let mods = home.join(horizon_mod_package::mod_list::DIR);
        let native = home.join("native-libs");
        let builtins = root.join(BUILTIN_MODS_DIR);
        fs::create_dir_all(&mods).unwrap();
        fs::create_dir_all(&builtins).unwrap();
        fs::write(builtins.join("logical_zoom.hmod"), b"known APK fixture").unwrap();
        fs::write(mods.join("logical_zoom.hmod"), b"known APK fixture").unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_ok());
        fs::write(mods.join("community.hmod"), b"foreign").unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        assert_eq!(fs::read(mods.join("community.hmod")).unwrap(), b"foreign");
        fs::remove_file(mods.join("community.hmod")).unwrap();
        fs::write(mods.join("logical_zoom.hmod"), b"unknown package!").unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        fs::write(mods.join("logical_zoom.hmod"), b"known APK fixture").unwrap();
        // The settings the built-in mods keep are not a mod.
        let settings = mods.join(horizon_mod_package::manifest::STORAGE_DIR);
        fs::create_dir_all(settings.join("meridian_bedrock_hud")).unwrap();
        fs::write(settings.join("meridian_bedrock_hud/coordinates"), b"true").unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_ok());
        fs::write(settings.join(horizon_mod_package::manifest::MANIFEST), b"id = 'x'").unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        fs::remove_dir_all(&settings).unwrap();
        fs::write(&settings, b"not a folder").unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        fs::remove_file(&settings).unwrap();
        fs::create_dir(&native).unwrap();
        fs::create_dir(native.join(horizon_mod_package::manifest::STORAGE_DIR)).unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        fs::remove_dir(native.join(horizon_mod_package::manifest::STORAGE_DIR)).unwrap();
        fs::write(native.join("native-mods.json"), b"{}").unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        // The public native-import perimeter refuses this owner before opening a bundle.
        let error = crate::native_mods::import_native_bundle(
            &root.join("no-input.mnbundle"), root, &home, "0.1.7", None,
        ).unwrap_err();
        assert_eq!(error, crate::NAMED_VANILLA_MODS);
    }

    #[cfg(unix)]
    #[test]
    fn named_vanilla_launch_never_follows_aliases_to_another_game_folder() {
        use std::os::unix::fs::symlink;
        let (scratch, home) = fixture();
        let root = scratch.path();
        let other = root.join("profiles/legacy");
        fs::create_dir_all(&other).unwrap();
        let target = home.join(horizon_mod_package::mod_list::DIR);
        symlink(&other, &target).unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        fs::remove_file(&target).unwrap();
        fs::create_dir(&target).unwrap();
        symlink(&other, target.join(horizon_mod_package::manifest::STORAGE_DIR)).unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        fs::remove_file(target.join(horizon_mod_package::manifest::STORAGE_DIR)).unwrap();
        fs::remove_dir(&target).unwrap();
        let saves = home.join("saves");
        symlink(&other, &saves).unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
        fs::remove_file(&saves).unwrap();
        fs::create_dir(&saves).unwrap();
        symlink(&other, saves.join("Alias")).unwrap();
        let args = ["--world".into(), "Alias".into()];
        assert!(check_named_vanilla_launch(root, "quiet", &args).is_err());
        fs::remove_file(saves.join("Alias")).unwrap();
        fs::remove_dir(saves).unwrap();
        fs::remove_dir(&home).unwrap();
        symlink(&other, &home).unwrap();
        assert!(check_named_vanilla_launch(root, "quiet", &[]).is_err());
    }
}
