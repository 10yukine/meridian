//! Polytone's creative tab modifiers (wiki "Creative Tab Modifiers") on the engine's
//! [`horizon_client_render::pack_hooks::TabModifier`].
use horizon_client_render::pack_hooks;
use horizon_polytone::creative_tabs::TabModifier;
use horizon_client_render::resource_source::ResourceSource;

struct Modifier(TabModifier);

impl pack_hooks::TabModifier for Modifier {
    fn aims_at(&self, tab: &str) -> bool {
        self.0.targets.matches(tab, |_| false)
    }

    fn apply(&self, items: &mut Vec<String>, in_tag: &dyn Fn(&str, &str) -> bool) {
        self.0.apply(items, in_tag);
    }

    fn icon(&self) -> Option<&str> {
        self.0.icon.as_deref()
    }

    fn name(&self) -> Option<&serde_json::Value> {
        self.0.name.as_ref()
    }
}

/// The modifiers of the packs merged in `source`, in load order. Read through the source, not a
/// folder: on Meridian the player's packs are not all files under the prepared root.
pub fn read(source: &ResourceSource) -> Vec<Box<dyn pack_hooks::TabModifier>> {
    let entries: Vec<(String, String)> = source
        .list_under("assets", &["polytone/creative_tab_modifiers"])
        .into_iter()
        .filter(|path| path.ends_with(".json"))
        .filter_map(|path| match source.read_to_string(&path) {
            Ok(text) => Some((path, text)),
            Err(e) => {
                log::warn!("{path}: {e}");
                None
            }
        })
        .collect();
    TabModifier::read_all_from_entries(entries.iter().map(|(p, t)| (p.as_str(), t.as_str())))
        .into_iter()
        .map(|m| Box::new(Modifier(m)) as _)
        .collect()
}

#[cfg(test)]
mod tests {
    use horizon_client_render::resource_source::ResourceSource;
    use horizon_client_render::pack_hooks::PackFormats;
    use serde_json::json;

    #[test]
    fn the_formats_hook_reads_a_pack_modifier_as_an_engine_modifier() {
        let dir =
            std::env::temp_dir().join(format!("pack-formats-creative-tabs-{}", std::process::id()));
        let folder = dir.join("assets/demo/polytone/creative_tab_modifiers/nested");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("fight.json"),
            r#"{
                "targets": ["minecraft:combat"],
                "icon": {"id": "demo:star", "count": 1},
                "name": {"text": "Fight"},
                "removals": [{"type": "tag_match", "tag": "swords"}],
                "additions": [{"items": ["demo:stick"], "before": true, "predicate": {"type": "true"}}]
            }"#,
        )
        .unwrap();
        let modifiers = crate::pack_formats::Formats
            .creative_tab_modifiers(&ResourceSource::directory(dir.clone()));
        assert_eq!(modifiers.len(), 1);
        let m = &modifiers[0];
        assert!(m.aims_at("minecraft:combat"));
        assert!(!m.aims_at("minecraft:tools"));
        assert_eq!(m.icon(), Some("demo:star"));
        assert_eq!(m.name(), Some(&json!({"text": "Fight"})));
        let mut items: Vec<String> = ["demo:sword", "demo:apple"].map(String::from).into();
        m.apply(&mut items, &|item, tag| {
            tag == "minecraft:swords" && item == "demo:sword"
        });
        assert_eq!(items, ["demo:stick", "demo:apple"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
