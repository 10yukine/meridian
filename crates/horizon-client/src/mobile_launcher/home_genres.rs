use super::ProfileContent;

/// Preserve the prototype headings, then add narrower genres represented in the live
/// catalogues. A project needs evidence in its title or description, not search rank.
const PACKS: [&str; 7] = [
    "World & Gameplay",
    "UI & Chat",
    "Animation & Models",
    "Foliage & Sky",
    "Classic & HD Textures",
    "Sound & Music",
    "More packs",
];
const SHADERS: [&str; 7] = [
    "Cinematic & Atmospheric",
    "Fast & Vanilla-Friendly",
    "Colorful & Stylized",
    "Moody & Horror",
    "Realistic & Ray Traced",
    "Skies & Weather",
    "More shaders",
];
const MODS: [&str; 8] = [
    "HUD & Utility",
    "Worldgen & Adventure",
    "Building & Decor",
    "Farming & Mining",
    "Combat & Survival",
    "Magic & Progression",
    "Storage & Crafting",
    "More mods",
];

pub(super) const SHELF_COUNT: usize = 4 + PACKS.len() + SHADERS.len() + MODS.len();

pub(super) fn groups(kind: ProfileContent) -> (usize, &'static [&'static str]) {
    match kind {
        ProfileContent::Packs => (4, &PACKS),
        ProfileContent::Shaders => (4 + PACKS.len(), &SHADERS),
        ProfileContent::Mods => (4 + PACKS.len() + SHADERS.len(), &MODS),
        _ => (0, &[]),
    }
}

pub(super) fn category_tile_width(w: f32) -> f32 {
    // Two real cards overflow even on wider portrait layouts; a lone card isn't duplicated.
    w * 0.53
}

/// These ordered, bounded phrases are based on the project metadata exposed by the
/// existing browser/registry types. Specific genres beat broad labels within one field.
const PACK_RULES: &[(usize, &[&str])] = &[
    (
        5,
        &[
            "music",
            "sound effects",
            "sound pack",
            "music discs",
            "radio",
        ],
    ),
    (
        2,
        &[
            "animations",
            "animation",
            "animated entities",
            "fresh moves",
            "player model",
            "player animations",
            "default skins",
            "3d models",
        ],
    ),
    (
        3,
        &[
            "grass", "grasses", "leaves", "foliage", "sky", "skys", "skies", "crops", "clouds",
        ],
    ),
    (
        4,
        &[
            "faithful",
            "bare bones",
            "programmer art",
            "classic textures",
            "classic texture",
            "high-resolution",
            "hd textures",
            "original texture",
        ],
    ),
    (
        1,
        &[
            "ui",
            "gui",
            "chat",
            "emoji",
            "emojis",
            "emojiful",
            "hud",
            "interface",
            "menu",
            "font",
            "tooltips",
            "translations",
            "dark mode",
            "minimap",
            "boss bars",
            "icons",
        ],
    ),
    (
        0,
        &[
            "world",
            "gameplay",
            "ores",
            "blocks",
            "mobs",
            "textures",
            "skins",
            "biomes",
            "resource pack",
            "fullbright",
            "low fire",
            "low shield",
            "low on fire",
            "enchantment outlines",
        ],
    ),
];
const SHADER_RULES: &[(usize, &[&str])] = &[
    (
        3,
        &[
            "horror",
            "insanity",
            "hysteria",
            "spooky",
            "spooklementary",
            "haunted",
        ],
    ),
    (
        4,
        &[
            "raytracing",
            "ray tracing",
            "ray-traced",
            "path tracing",
            "path-traced",
            "semi-realistic",
            "high-quality realistic",
            "photorealistic",
            "physically based",
            "realistic lighting",
        ],
    ),
    (
        5,
        &[
            "galaxie",
            "galaxy",
            "planets",
            "milky way",
            "night sky",
            "weather effects",
            "rainbows",
            "aurora",
            "starry sky",
            "clear water with gentle waves",
        ],
    ),
    (
        2,
        &[
            "pastel",
            "painterly",
            "colorful",
            "colourful",
            "stylized",
            "fantasy styled",
            "fantasy stylized",
            "vivid colours",
            "cartoon",
        ],
    ),
    (
        1,
        &[
            "fast",
            "lite",
            "lightweight",
            "fps",
            "potato",
            "vanilla friendly",
            "vanilla feel",
            "vanilla horizon",
            "vanillaa",
            "vanilla plus",
            "i like vanilla",
            "super duper vanilla",
            "staying faithful",
            "vanilla rendering",
            "minimal performance impact",
            "little gpu",
        ],
    ),
    (
        0,
        &[
            "cinematic",
            "atmospheric",
            "volumetric",
            "reflection",
            "reflections",
            "lighting",
            "shadows",
            "reimagined",
            "unbound",
            "visual overhaul",
        ],
    ),
    (1, &["performance", "high performance"]),
    (4, &["realistic"]),
];
const MOD_RULES: &[(usize, &[&str])] = &[
    (
        4,
        &[
            "pvp",
            "combat",
            "weapons",
            "guards",
            "defence",
            "defense",
            "damage indicator",
            "gravestone",
            "survival",
            "guns",
            "arsenal",
            "guard villagers",
            "wearable lanterns",
        ],
    ),
    (
        5,
        &[
            "magic",
            "mage",
            "spells",
            "skill tree",
            "transmutation",
            "progression",
            "end-game",
            "endgame",
            "sockets",
            "nether star",
            "star seed",
            "tea",
        ],
    ),
    (
        6,
        &[
            "backpacks",
            "storage",
            "crates",
            "furnace",
            "compressed",
            "recycling",
            "machines",
            "gears",
            "industrial",
            "crafting recipes",
            "crafting recipe",
        ],
    ),
    (
        0,
        &[
            "hud",
            "utility",
            "zoom",
            "performance",
            "inventory",
            "map",
            "chunks",
            "debug",
            "tooltips",
            "controls",
            "fps",
            "optimization",
            "health bars",
            "jade",
            "keystrokes",
        ],
    ),
    (
        1,
        &[
            "worldgen",
            "adventure",
            "world generation",
            "dungeons",
            "temples",
            "villages",
            "biomes",
            "dimensions",
            "structures",
            "exploration",
            "temple",
            "strongholds",
            "fortresses",
            "monuments",
            "witch huts",
            "end island",
        ],
    ),
    (
        2,
        &[
            "building",
            "decor",
            "decorative",
            "decoration",
            "furniture",
            "lanterns",
            "lamps",
            "trapdoors",
            "windows",
            "doors",
            "fences",
            "bridges",
            "color panels",
            "light-emitting",
        ],
    ),
    (
        3,
        &[
            "farming",
            "mining",
            "crops",
            "ores",
            "harvest",
            "smelting",
            "pickaxes",
            "vein",
            "delight",
            "enchant",
            "silk touch",
        ],
    ),
];

pub(super) fn classify(kind: ProfileContent, title: &str, description: &str) -> usize {
    let rules = match kind {
        ProfileContent::Packs => PACK_RULES,
        ProfileContent::Shaders => SHADER_RULES,
        ProfileContent::Mods => MOD_RULES,
        _ => &[],
    };
    let classify_text = |field: &str| {
        let input = field.to_ascii_lowercase();
        rules
            .iter()
            .find(|(_, terms)| {
                terms.iter().any(|term| {
                    input.match_indices(term).any(|(start, hit)| {
                        let end = start + hit.len();
                        (start == 0 || !input.as_bytes()[start - 1].is_ascii_alphanumeric())
                            && (end == input.len()
                                || !input.as_bytes()[end].is_ascii_alphanumeric())
                    })
                })
            })
            .map(|(group, _)| *group)
    };
    classify_text(title)
        .or_else(|| classify_text(description))
        .unwrap_or_else(|| groups(kind).1.len().saturating_sub(1))
}

pub(super) fn partition<'a>(
    kind: ProfileContent,
    items: impl IntoIterator<Item = (usize, &'a str, &'a str, &'a str)>,
) -> Vec<(&'static str, Vec<(usize, &'a str)>)> {
    let (_, titles) = groups(kind);
    let mut genres: Vec<_> = titles
        .iter()
        .copied()
        .map(|title| (title, Vec::new()))
        .collect();
    let mut seen = std::collections::HashSet::new();
    for (index, id, title, description) in items {
        if seen.insert(id)
            && let Some((_, group)) = genres.get_mut(classify(kind, title, description))
        {
            group.push((index, title));
        }
    }
    // A rail needs at least two real entries to be browseable. Consolidate isolated
    // genre matches at the end (also kept in provider order), never pad with repeats.
    if let Some(((_, more), regular)) = genres.split_last_mut() {
        for (_, entries) in regular {
            if entries.len() == 1 {
                more.append(entries);
            }
        }
        more.sort_unstable_by_key(|(index, _)| *index);
    }
    genres
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProfileContent::{Mods, Packs, Shaders};

    #[test]
    fn actual_catalogue_metadata_finds_more_genres_without_guessing() {
        for (kind, title, description, expected) in [
            (
                Packs,
                "Emojiful (Twemoji pack)",
                "Minecraft texture resource pack",
                "UI & Chat",
            ),
            (Packs, "Gleaming Ores", "", "World & Gameplay"),
            (Packs, "Menu Panorama", "", "UI & Chat"),
            (Packs, "Fresh Animations", "", "Animation & Models"),
            (Packs, "Fast Better Grass", "", "Foliage & Sky"),
            (Packs, "Faithful 64x", "", "Classic & HD Textures"),
            (
                Packs,
                "Puff Radio",
                "Pokemon in-game music",
                "Sound & Music",
            ),
            (
                Shaders,
                "Complementary Reimagined",
                "Supports performance presets",
                "Cinematic & Atmospheric",
            ),
            (
                Shaders,
                "MakeUp - Ultra Fast",
                "Volumetric clouds and reflection",
                "Fast & Vanilla-Friendly",
            ),
            (
                Shaders,
                "Montarc",
                "Bright, colorful shader pack: soft shadows, colored light",
                "Colorful & Stylized",
            ),
            (
                Shaders,
                "Insanity Shader",
                "A stylized, horror themed Iris shaderpack",
                "Moody & Horror",
            ),
            (
                Shaders,
                "Vivid Horizon Raytracing",
                "",
                "Realistic & Ray Traced",
            ),
            (Shaders, "Hipped's Galaxie Shader", "", "Skies & Weather"),
            (Mods, "Smooth Zoom", "", "HUD & Utility"),
            (
                Mods,
                "Salt",
                "Adds dungeons and structures",
                "Worldgen & Adventure",
            ),
            (
                Mods,
                "Additional Lights",
                "Decorative lamps and recipes",
                "Building & Decor",
            ),
            (Mods, "Harvest Everything", "", "Farming & Mining"),
            (
                Mods,
                "Guard Villagers",
                "Villages raise guards who defend the town",
                "Combat & Survival",
            ),
            (Mods, "Kotost Mage Items", "", "Magic & Progression"),
            (
                Mods,
                "Vast Packs (content)",
                "The backpacks of Vast Packs",
                "Storage & Crafting",
            ),
            (Mods, "Maple syrup", "Some unusual content", "More mods"),
            (Shaders, "Vague", "", "More shaders"),
        ] {
            assert_eq!(
                groups(kind).1[classify(kind, title, description)],
                expected,
                "{title}"
            );
        }
    }

    #[test]
    fn keeps_original_indices_and_consolidates_singletons_without_duplicates() {
        let rows = partition(
            Packs,
            [
                (3, "world", "Animated Mobs", ""),
                (8, "chat1", "Chat Styles", ""),
                (9, "world", "Duplicated listing", ""),
                (11, "ores", "Gleaming Ores", ""),
                (12, "chat2", "Emojiful", ""),
                (13, "unknown", "Unlabelled", ""),
                (15, "music", "Puff Radio", ""),
            ],
        );
        let live: Vec<_> = rows
            .iter()
            .filter(|(_, entries)| !entries.is_empty())
            .map(|(title, entries)| (*title, entries.clone()))
            .collect();
        assert_eq!(
            live,
            [
                (
                    "World & Gameplay",
                    vec![(3, "Animated Mobs"), (11, "Gleaming Ores")]
                ),
                ("UI & Chat", vec![(8, "Chat Styles"), (12, "Emojiful")]),
                ("More packs", vec![(13, "Unlabelled"), (15, "Puff Radio")]),
            ]
        );
    }

    #[test]
    fn two_real_cards_can_swipe_at_each_supported_width_and_rails_are_distinct() {
        for w in [242.0, 288.0, 360.0, 411.0, 548.0, 768.0] {
            let art = category_tile_width(w);
            assert!(art > 0.0 && art < w && art * 2.0 + 12.0 > w, "{w}");
        }
        let slots: Vec<_> = [Packs, Shaders, Mods]
            .into_iter()
            .flat_map(|kind| {
                let (start, names) = groups(kind);
                start..start + names.len()
            })
            .collect();
        assert_eq!(slots, (4..SHELF_COUNT).collect::<Vec<_>>());
    }
}
