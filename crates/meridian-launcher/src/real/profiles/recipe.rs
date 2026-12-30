//! Local, explicit profile replication. Never ingest a package, path or ID from the sender.
mod safe_copy;
use super::*;
use crate::profile_recipe::{HUD, ProfileRecipe, ZOOM};

fn owned_existing_dir(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let path = parent.join(name);
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir()) {
        return Err("The required profile folder is unavailable.".into());
    }
    let dir = path.canonicalize().map_err(|e| e.to_string())?;
    if dir.parent() != Some(parent) {
        return Err("The profile folder is not local to its owner.".into());
    }
    Ok(dir)
}

fn shipped_bytes(dir: &Path, id: &str) -> Result<Vec<u8>, String> {
    let file = dir.join(format!("{id}.hmod"));
    if !fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= 16 * 1024 * 1024)
        || !launch::read_local_manifest(&file).is_some_and(|m| m.id == id)
    {
        return Err(format!("The bundled {id} package is unavailable."));
    }
    fs::read(file).map_err(|e| e.to_string())
}

fn unused_display_name(name: &str, entries: &[Entry]) -> String {
    let taken = |candidate: &str| {
        candidate.eq_ignore_ascii_case("Vanilla")
            || entries
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(candidate))
    };
    if !taken(name) {
        return name.into();
    }
    for n in 2usize.. {
        let suffix = format!(" ({n})");
        let base: String = name.chars().take(32 - suffix.len()).collect();
        let candidate = format!("{}{suffix}", base.trim_end());
        if !taken(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

impl Store {
    pub(in crate::real) fn export_recipe(&self, id: &str) -> Result<ProfileRecipe, String> {
        let state = self.state.lock().unwrap();
        if let Some(err) = &state.loading_error {
            return Err(err.clone());
        }
        if state.installing.as_deref() == Some(id) {
            return Err("Wait for profile setup to finish.".into());
        }
        let root = self.root.canonicalize().map_err(|e| e.to_string())?;
        let (name, kind, game, home) = if id == VANILLA {
            ("Vanilla", ProfileKind::Vanilla, engines::main_game(), root.clone())
        } else {
            let e = state
                .library
                .entries
                .iter()
                .find(|e| e.id == id)
                .ok_or("No such profile.")?;
            let parent = owned_existing_dir(&root, "profiles")?;
            let home = owned_existing_dir(&parent, &e.id)?;
            (e.name.as_str(), e.kind, e.game.clone(), home)
        };
        // Another engine's profile gets its packages when it first plays: only its switch is
        // here to read, and Logical Zoom is on until switched off.
        if game != engines::BUILT {
            let zoom = !ModList::load(&home).disabled.contains(ZOOM);
            return ProfileRecipe::project(name, kind, zoom, &game);
        }
        let shipped = owned_existing_dir(&engines::root(&root, &game), launch::BUILTIN_MODS_DIR)?;
        let active = owned_existing_dir(&home, mod_list::DIR)?;
        if shipped_bytes(&shipped, ZOOM)? != shipped_bytes(&active, ZOOM)? {
            return Err("The profile does not contain the bundled Logical Zoom.".into());
        }
        if !fs::symlink_metadata(home.join(mod_list::FILE)).is_ok_and(|m| m.is_file()) {
            return Err("The profile's built-in settings could not be read.".into());
        }
        let flags = ModList::load(&home);
        let zoom = flags.enabled.contains(ZOOM);
        if zoom == flags.disabled.contains(ZOOM) {
            return Err("The Logical Zoom setting is ambiguous or missing.".into());
        }
        ProfileRecipe::project(name, kind, zoom, &game)
    }

    pub(in crate::real) fn copy_recipe(&self, recipe: &ProfileRecipe) -> Result<String, String> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = &state.loading_error {
            return Err(err.clone());
        }
        if state.installing.is_some() {
            return Err("Wait for setup to finish.".into());
        }
        self.require(recipe.game())?;
        let root = self.root.canonicalize().map_err(|e| e.to_string())?;
        // Resolve exactly the two files this Android build provisions. Do not enumerate
        // third-party mods, inherit sender files, select the copy or start its first launch.
        // Another engine carries its own packages and seeds them when the copy first plays.
        let packages = if recipe.game() == engines::BUILT {
            let engine = engines::root(&root, recipe.game());
            let shipped = owned_existing_dir(&engine, launch::BUILTIN_MODS_DIR)?;
            vec![
                ("logical_zoom.hmod", shipped_bytes(&shipped, ZOOM)?),
                ("meridian_bedrock_hud.hmod", shipped_bytes(&shipped, HUD)?),
            ]
        } else {
            Vec::new()
        };
        let parent = child_dir(&root, "profiles")?;
        let mut library = state.library.clone();
        let name = unused_display_name(recipe.name(), &library.entries);
        let mut taken: Vec<_> = library.entries.iter().map(|e| e.id.clone()).collect();
        for entry in fs::read_dir(&parent).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            taken.push(entry.file_name().to_string_lossy().into_owned());
        }
        let id = profile_id(&name, &taken);
        let home = parent.join(&id);
        let mut flags = ModList::default();
        flags.enabled.insert(HUD.into());
        if recipe.logical_zoom() {
            flags.enabled.insert(ZOOM.into());
        } else {
            flags.disabled.insert(ZOOM.into());
        }
        safe_copy::create_and_publish(&home, &packages, &flags.serialize(), || {
            library.entries.push(Entry {
                id: id.clone(),
                name,
                kind: recipe.kind(),
                game: recipe.game().into(),
                preset: None,
                preset_applied: false,
                // Nothing to download: its packages are written here or come with its game.
                installed: true,
                mods: Vec::new(),
                installed_mods: BTreeMap::new(),
            });
            self.save(&mut state, library)
        })?;
        drop(state);
        // The rest of the built-ins, as `create` adds them to a profile with nothing to install.
        if recipe.game() == engines::BUILT && !recipe.kind().is_vanilla() {
            launch::seed_builtin_mods(&engines::root(&self.root, recipe.game()), &home);
        }
        self.refresh_usage(&id);
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::NamedVanillaTestRoot;

    fn bundle(path: &Path, id: &str) {
        let manifest = format!(
            "id = \"{id}\"\nname = \"Fixture\"\nversion = \"1.0.0\"\napi = \"0.2\"\ncapabilities = [\"registries\"]\n"
        );
        let bytes = horizon_mod_package::Package::write_files(&manifest, &[]).unwrap();
        sources::write_file(&path.join(format!("{id}.hmod")), &bytes).unwrap();
    }

    #[test]
    fn two_devices_round_trip_disabled_zoom_and_skip_all_non_bundled_content() {
        let sender = NamedVanillaTestRoot::new();
        let receiver = NamedVanillaTestRoot::new();
        for root in [sender.path(), receiver.path()] {
            for id in [HUD, ZOOM] {
                bundle(&engines::root(root, engines::BUILT).join(launch::BUILTIN_MODS_DIR), id);
            }
        }
        let from = Store::new(sender.path().into());
        let id = from.create("Cherry Grove", None, &[], engines::BUILT).unwrap();
        from.enable(&id, ZOOM, false).unwrap();
        let source = profile_dir(sender.path(), &id);
        bundle(&source.join(mod_list::DIR), "private_mod");
        fs::write(source.join("options.txt"), "private settings").unwrap();
        let r = ProfileRecipe::decode(&from.export_recipe(&id).unwrap().encode().unwrap()).unwrap();
        let to = Store::new(receiver.path().into());
        let existing = to.create("Cherry Grove", None, &[], engines::BUILT).unwrap();
        let copy = to.copy_recipe(&r).unwrap();
        assert_ne!(copy, existing);
        assert_eq!(to.selected(), existing);
        assert_eq!(to.kind(&copy), ProfileKind::Modded);
        // Playable at the first tap: there is nothing to install.
        let listed = to.list(&|_| true, Setup::Ready);
        assert_eq!(listed.iter().find(|p| p.id == copy).unwrap().state, ProfileState::Installed);
        let home = profile_dir(receiver.path(), &copy);
        assert!(!home.join("options.txt").exists());
        assert_eq!(fs::read_dir(home.join(mod_list::DIR)).unwrap().count(), 2);
        let stored = ModList::load(&home);
        assert!(stored.disabled.contains(ZOOM) && stored.enabled.contains(HUD));
        let after = to.export_recipe(&copy).unwrap();
        assert!(!after.logical_zoom());
        assert_eq!(after.name(), "Cherry Grove (2)");
        assert!(to.export_recipe(&existing).unwrap().logical_zoom());
        let reopened = Store::new(receiver.path().into());
        assert_eq!(reopened.export_recipe(&copy).unwrap(), after);
        assert_eq!(reopened.selected(), existing);
    }

    #[test]
    fn vanilla_copy_preserves_its_kind_without_replacing_stock_vanilla() {
        let temp = NamedVanillaTestRoot::new();
        for id in [HUD, ZOOM] {
            bundle(&temp.path().join(launch::BUILTIN_MODS_DIR), id);
        }
        let mut store = Store::new(temp.path().into());
        // Vanilla is the main game's, whatever this program was built for.
        store.games.push(engines::MAIN);
        let r = store.export_recipe(VANILLA).unwrap();
        let id = store.copy_recipe(&r).unwrap();
        assert_ne!(id, VANILLA);
        assert_eq!(store.selected(), VANILLA);
        assert!(store.kind(&id).is_vanilla());
        assert_eq!(store.export_recipe(&id).unwrap().name(), "Vanilla (2)");
    }

    #[test]
    fn another_engines_profile_shares_its_game_and_copies_without_packages() {
        let temp = NamedVanillaTestRoot::new();
        let mut store = Store::new(temp.path().into());
        let other = engines::ENGINES.iter().find(|e| e.game != engines::BUILT).unwrap().game;
        store.games = vec![engines::BUILT, other];
        let sent = ProfileRecipe::project("Elsewhere", ProfileKind::Modded, false, other).unwrap();
        let id = store.copy_recipe(&sent).unwrap();
        assert_eq!(store.game(&id), other);
        let home = profile_dir(temp.path(), &id);
        assert!(ModList::load(&home).disabled.contains(ZOOM));
        assert_eq!(fs::read_dir(home.join(mod_list::DIR)).unwrap().count(), 0);
        assert_eq!(store.export_recipe(&id).unwrap(), sent);
        store.games = vec![engines::BUILT];
        assert_eq!(store.copy_recipe(&sent), Err(engines::unavailable(other)));
    }

    #[test]
    fn missing_or_wrong_recipient_bundle_leaves_library_and_selection_intact() {
        let temp = NamedVanillaTestRoot::new();
        let shipped = engines::root(temp.path(), engines::BUILT).join(launch::BUILTIN_MODS_DIR);
        bundle(&shipped, ZOOM);
        let store = Store::new(temp.path().into());
        // This engine's game, so that the copy needs its packages.
        let r = ProfileRecipe::project("Vanilla", ProfileKind::Vanilla, true, engines::BUILT).unwrap();
        assert!(store.copy_recipe(&r).is_err());
        assert!(!temp.path().join("launcher-profiles.json").exists());
        fs::copy(
            shipped.join("logical_zoom.hmod"),
            shipped.join("meridian_bedrock_hud.hmod"),
        )
        .unwrap();
        assert!(store.copy_recipe(&r).is_err());
        assert!(!temp.path().join("profiles").exists());
        assert_eq!(store.selected(), VANILLA);
    }
}
