//! FabricSkyBoxes (`assets/fabricskyboxes/sky/*.json`) parser, converting schema v1/v2
//! JSON skybox definitions into [`crate::sky::SkyLayer`] values and their texture layouts.
//!
//! Written from FabricSkyBoxes' public schema documentation (`schemaVersion` 1 and 2,
//! `single-sprite-square-textured` and `square-textured`); no FabricSkyBoxes code was read.

use std::collections::BTreeMap;

use horizon_assets::resource_source::ResourceSource;

use crate::cem::json::Json;
use crate::matchers::{IdList, RangeList, namespaced};
use crate::paths::in_root;
use crate::sky::{Blend, Fade, SkyLayer, Weather, time as parse_clock_time};

const DAY: i64 = 24_000;
const FSB_DIR: &str = "assets/fabricskyboxes/sky/";
/// FabricSkyBoxes definitions are small JSON files.
const MAX_JSON_BYTES: u64 = 1024 * 1024;

/// Texture layout of a FabricSkyBoxes layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkyTexture {
    /// A single 3x2 skybox sheet (`single-sprite-square-textured`).
    Grid3x2(String),
    /// Six separate face textures (`square-textured`).
    Faces6 {
        bottom: String,
        top: String,
        south: String,
        west: String,
        north: String,
        east: String,
    },
}

impl SkyTexture {
    fn all_exist(&self, root: &ResourceSource) -> bool {
        match self {
            Self::Grid3x2(path) => root.contains(path),
            Self::Faces6 {
                bottom,
                top,
                south,
                west,
                north,
                east,
            } => [bottom, top, south, west, north, east]
                .into_iter()
                .all(|p| root.contains(p)),
        }
    }
}

/// A parsed FabricSkyBoxes sky layer.
#[derive(Clone, Debug, PartialEq)]
pub struct FabricSkyLayer {
    pub file: String,
    pub priority: i32,
    pub source: SkyTexture,
    pub layer: SkyLayer,
}

impl FabricSkyLayer {
    /// Parses one FabricSkyBoxes JSON file at resource path `file`.
    pub fn parse(file: &str, text: &str) -> Option<Self> {
        Self::parse_with_worlds(file, text).map(|(layer, _)| layer)
    }

    /// Parses one FabricSkyBoxes JSON file and its target dimension numbers (`0`, `-1`, `1`).
    /// An empty or absent world list means the layer applies to every dimension; a non-empty list
    /// naming only unsupported dimensions returns `None` so callers skip the layer.
    pub fn parse_with_worlds(file: &str, text: &str) -> Option<(Self, Vec<i32>)> {
        let root = Json::parse(text).ok()?;
        let schema = as_i32(root.get("schemaVersion")?)?;
        if schema != 1 && schema != 2 {
            return None;
        }

        let kind = root.get("type")?.as_str()?.trim();
        let kind = kind.strip_prefix("fabricskyboxes:").unwrap_or(kind);
        let (source, primary_source) = match kind {
            "single-sprite-square-textured" => {
                // The real key is the singular `texture`; `textures` is accepted too.
                let texture = root.get("texture").or_else(|| root.get("textures"))?;
                let path = resolve_texture(texture.as_str()?)?;
                (SkyTexture::Grid3x2(path.clone()), path)
            }
            "square-textured" => {
                let textures = root.get("textures")?;
                let bottom = resolve_texture(textures.get("bottom")?.as_str()?)?;
                let top = resolve_texture(textures.get("top")?.as_str()?)?;
                let south = resolve_texture(textures.get("south")?.as_str()?)?;
                let west = resolve_texture(textures.get("west")?.as_str()?)?;
                let north = resolve_texture(textures.get("north")?.as_str()?)?;
                let east = resolve_texture(textures.get("east")?.as_str()?)?;
                let primary = north.clone();
                (
                    SkyTexture::Faces6 {
                        bottom,
                        top,
                        south,
                        west,
                        north,
                        east,
                    },
                    primary,
                )
            }
            _ => return None,
        };

        let props = root.get("properties");
        let priority = props
            .and_then(|p| p.get("priority"))
            .and_then(as_i32)
            .unwrap_or(0);
        let fade = props.and_then(|p| p.get("fade")).and_then(parse_fade);
        let rotate = props
            .and_then(|p| p.get("shouldRotate"))
            .and_then(as_bool)
            .unwrap_or(false);
        let rotation = props.and_then(|p| p.get("rotation"));
        let speed = rotation
            .and_then(|r| r.get("rotationSpeed").or_else(|| r.get("speed")))
            .and_then(as_f32)
            .filter(|s| s.is_finite())
            .unwrap_or(1.0);
        let axis = rotation
            .and_then(|r| r.get("axis"))
            .and_then(parse_axis)
            .unwrap_or([0.0, 0.0, 1.0]);
        let blend = match props.and_then(|p| p.get("blend")) {
            Some(v) => parse_blend(v)?,
            None => Blend::Add,
        };
        let transition_ticks = props
            .and_then(|p| p.get("transitionInDuration"))
            .and_then(as_f32)
            .or_else(|| {
                props
                    .and_then(|p| p.get("transitionOutDuration"))
                    .and_then(as_f32)
            });
        let transition = transition_ticks
            .filter(|t| t.is_finite() && *t >= 0.0)
            .map_or(1.0, |ticks| ticks / 20.0);

        let conditions = root.get("conditions");
        let worlds = match conditions
            .and_then(|c| c.get("worlds"))
            .and_then(Json::as_array)
        {
            Some(arr) if !arr.is_empty() => {
                let parsed = parse_worlds(arr);
                if parsed.is_empty() {
                    return None;
                }
                parsed
            }
            _ => Vec::new(),
        };
        let weather = conditions
            .and_then(|c| c.get("weather"))
            .map(parse_weather)
            .unwrap_or(Weather {
                clear: true,
                rain: true,
                thunder: true,
            });
        let biomes = conditions.and_then(|c| c.get("biomes")).and_then(parse_biomes);
        let heights = conditions
            .and_then(|c| c.get("heights"))
            .and_then(parse_heights);

        let layer = SkyLayer {
            file: file.to_owned(),
            source: primary_source,
            fade,
            blend,
            rotate,
            speed,
            axis,
            days: None,
            days_loop: 8,
            weather,
            biomes,
            heights,
            transition,
        };

        Some((
            Self {
                file: file.to_owned(),
                priority,
                source,
                layer,
            },
            worlds,
        ))
    }
}

/// Scans `assets/fabricskyboxes/sky/*.json` under `root`, grouping layers by dimension
/// (`0` Overworld, `-1` Nether, `1` End) sorted by `(priority, file)`.
pub fn scan(root: &ResourceSource) -> BTreeMap<i32, Vec<FabricSkyLayer>> {
    let mut by_world: BTreeMap<i32, Vec<FabricSkyLayer>> = BTreeMap::new();
    for file in root.list(FSB_DIR) {
        if !file.ends_with(".json") {
            continue;
        }
        let Ok(bytes) = root.read_limited(&file, MAX_JSON_BYTES) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let Some((parsed, worlds)) = FabricSkyLayer::parse_with_worlds(&file, &text) else {
            log::warn!("{file}: unsupported or invalid FabricSkyBoxes sky; skipped");
            continue;
        };
        if !parsed.source.all_exist(root) {
            log::warn!("{file}: missing skybox texture; skipped");
            continue;
        }
        let targets: &[i32] = if worlds.is_empty() {
            &[0, -1, 1]
        } else {
            &worlds
        };
        for &world in targets {
            by_world.entry(world).or_default().push(parsed.clone());
        }
    }
    for layers in by_world.values_mut() {
        layers.sort_by(|a, b| (a.priority, &a.file).cmp(&(b.priority, &b.file)));
    }
    by_world
}

fn resolve_texture(id: &str) -> Option<String> {
    let id = id.trim();
    let (ns, path) = match id.split_once(':') {
        Some(("", rest)) => ("minecraft", rest),
        Some((ns, rest)) => (ns, rest),
        None => ("minecraft", id),
    };
    if path.is_empty() {
        return None;
    }
    let path = if path.ends_with(".png") {
        path.to_owned()
    } else {
        format!("{path}.png")
    };
    in_root(format!("assets/{}/{path}", ns.to_ascii_lowercase()))
}

fn parse_fade(v: &Json) -> Option<Fade> {
    if v.get("alwaysOn").and_then(as_bool) == Some(true) {
        return None;
    }
    let start_in = parse_tick(v.get("startFadeIn")?)?;
    let end_in = parse_tick(v.get("endFadeIn")?)?;
    let end_out = parse_tick(v.get("endFadeOut")?)?;
    let start_out = match v.get("startFadeOut") {
        Some(s) => parse_tick(s)?,
        None => (end_out - (end_in - start_in).rem_euclid(DAY)).rem_euclid(DAY),
    };
    Some(Fade {
        start_in,
        end_in,
        start_out,
        end_out,
    })
}

fn parse_tick(v: &Json) -> Option<i64> {
    match v {
        Json::Num(n) if n.is_finite() => Some((n.round() as i64).rem_euclid(DAY)),
        Json::Str(s) => parse_clock_time(s),
        _ => None,
    }
}

fn parse_axis(v: &Json) -> Option<[f32; 3]> {
    let arr = v.as_array()?;
    let [x, y, z] = arr else { return None };
    let (x, y, z) = (as_f32(x)?, as_f32(y)?, as_f32(z)?);
    let len = (x * x + y * y + z * z).sqrt();
    (len > 1e-6 && len.is_finite()).then(|| [x / len, y / len, z / len])
}

fn parse_blend(v: &Json) -> Option<Blend> {
    let raw = match v {
        Json::Str(s) => s.as_str(),
        Json::Obj(_) => v.get("type")?.as_str()?,
        _ => return None,
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "add" | "additive" => Some(Blend::Add),
        "subtract" => Some(Blend::Subtract),
        "multiply" => Some(Blend::Multiply),
        "dodge" => Some(Blend::Dodge),
        "burn" => Some(Blend::Burn),
        "screen" => Some(Blend::Screen),
        "replace" => Some(Blend::Replace),
        "overlay" => Some(Blend::Overlay),
        "alpha" | "normal" | "decorations" => Some(Blend::Alpha),
        _ => None,
    }
}

fn parse_worlds(arr: &[Json]) -> Vec<i32> {
    let mut out = Vec::new();
    for item in arr {
        let Some(s) = item.as_str() else { continue };
        let id = match s.trim().to_ascii_lowercase().as_str() {
            "minecraft:overworld" | "overworld" => 0,
            "minecraft:the_nether" | "the_nether" => -1,
            "minecraft:the_end" | "the_end" => 1,
            _ => continue,
        };
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn parse_weather(v: &Json) -> Weather {
    let Some(arr) = v.as_array() else {
        return Weather {
            clear: true,
            rain: true,
            thunder: true,
        };
    };
    if arr.is_empty() {
        return Weather {
            clear: true,
            rain: true,
            thunder: true,
        };
    }
    let mut out = Weather {
        clear: false,
        rain: false,
        thunder: false,
    };
    for item in arr {
        let Some(s) = item.as_str() else { continue };
        match s.trim().to_ascii_lowercase().as_str() {
            "clear" => out.clear = true,
            "rain" | "snow" => out.rain = true,
            "thunder" => out.thunder = true,
            _ => {}
        }
    }
    out
}

fn parse_biomes(v: &Json) -> Option<IdList> {
    if let Some(arr) = v.as_array() {
        if arr.is_empty() {
            return None;
        }
        let mut out = IdList::default();
        for item in arr {
            let Some(id) = item.as_str() else { continue };
            match id.trim().strip_prefix('!') {
                Some(excl) => out.exclude.push(namespaced(excl)),
                None => out.include.push(namespaced(id.trim())),
            }
        }
        return (!out.include.is_empty() || !out.exclude.is_empty()).then_some(out);
    }
    if v.as_object().is_some() {
        let mut out = IdList::default();
        if let Some(inc) = v.get("includes").and_then(Json::as_array) {
            for item in inc {
                if let Some(id) = item.as_str() {
                    out.include.push(namespaced(id.trim()));
                }
            }
        }
        if let Some(exc) = v.get("excludes").and_then(Json::as_array) {
            for item in exc {
                if let Some(id) = item.as_str() {
                    out.exclude.push(namespaced(id.trim()));
                }
            }
        }
        return (!out.include.is_empty() || !out.exclude.is_empty()).then_some(out);
    }
    None
}

fn parse_heights(v: &Json) -> Option<RangeList> {
    let arr = v.as_array()?;
    let mut ranges = Vec::new();
    for item in arr {
        match item {
            Json::Obj(_) => {
                let lo = item.get("min").and_then(as_i32).unwrap_or(i32::MIN);
                let hi = item.get("max").and_then(as_i32).unwrap_or(i32::MAX);
                ranges.push((lo.min(hi), lo.max(hi)));
            }
            Json::Num(_) => {
                if let Some(n) = as_i32(item) {
                    ranges.push((n, n));
                }
            }
            Json::Str(s) => {
                if let Some(list) = RangeList::parse(s) {
                    ranges.extend(list.0);
                }
            }
            _ => {}
        }
    }
    (!ranges.is_empty()).then_some(RangeList(ranges))
}

fn as_bool(v: &Json) -> Option<bool> {
    match v {
        Json::Bool(b) => Some(*b),
        _ => None,
    }
}

fn as_f32(v: &Json) -> Option<f32> {
    match v {
        Json::Num(n) if n.is_finite() => Some(*n as f32),
        _ => None,
    }
}

fn as_i32(v: &Json) -> Option<i32> {
    match v {
        Json::Num(n) if n.is_finite() && *n >= f64::from(i32::MIN) && *n <= f64::from(i32::MAX) => {
            Some(n.round() as i32)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::{Conditions, Now};
    use horizon_assets::resource_source::Resource;
    use std::collections::BTreeMap;

    #[test]
    fn parses_schema_v2_single_sprite_layer() {
        let json = r#"{
            "schemaVersion": 2,
            "type": "single-sprite-square-textured",
            "textures": "fabricskyboxes:sky/night.png",
            "properties": {
                "priority": 5,
                "fade": {
                    "startFadeIn": 12000,
                    "endFadeIn": 14000,
                    "startFadeOut": 22000,
                    "endFadeOut": 24000,
                    "alwaysOn": false
                },
                "shouldRotate": true,
                "rotation": {
                    "axis": [0, 3, 4],
                    "speed": 0.5
                },
                "blend": {
                    "type": "screen"
                },
                "transitionInDuration": 40
            },
            "conditions": {
                "worlds": ["minecraft:overworld"],
                "weather": ["clear", "rain"],
                "biomes": ["minecraft:plains", "!minecraft:desert"],
                "heights": [{"min": 64, "max": 320}]
            }
        }"#;
        let (parsed, worlds) =
            FabricSkyLayer::parse_with_worlds("assets/fabricskyboxes/sky/night.json", json)
                .unwrap();
        assert_eq!(worlds, [0]);
        assert_eq!(parsed.priority, 5);
        assert_eq!(
            parsed.source,
            SkyTexture::Grid3x2("assets/fabricskyboxes/sky/night.png".to_owned())
        );
        assert_eq!(parsed.layer.blend, Blend::Screen);
        assert!(parsed.layer.rotate);
        assert_eq!(parsed.layer.speed, 0.5);
        assert!((parsed.layer.axis[1] - 0.6).abs() < 1e-6);
        assert!((parsed.layer.axis[2] - 0.8).abs() < 1e-6);
        assert_eq!(parsed.layer.transition, 2.0);
        assert_eq!(
            parsed.layer.fade,
            Some(Fade {
                start_in: 12000,
                end_in: 14000,
                start_out: 22000,
                end_out: 0,
            })
        );
        assert!(parsed.layer.shows(&Conditions {
            day_time: 18000,
            weather: Now::Rain,
            biome: "minecraft:plains",
            y: 100,
        }));
        assert!(!parsed.layer.shows(&Conditions {
            day_time: 18000,
            weather: Now::Thunder,
            biome: "minecraft:plains",
            y: 100,
        }));
        assert!(!parsed.layer.shows(&Conditions {
            day_time: 18000,
            weather: Now::Clear,
            biome: "minecraft:desert",
            y: 100,
        }));
    }

    #[test]
    fn single_sprite_accepts_singular_texture_and_rotation_speed() {
        let json = r#"{
            "schemaVersion": 2,
            "type": "fabricskyboxes:single-sprite-square-textured",
            "texture": "fabricskyboxes:sky/day.png",
            "properties": { "shouldRotate": true, "rotation": { "rotationSpeed": 2.5 } }
        }"#;
        let parsed = FabricSkyLayer::parse("assets/fabricskyboxes/sky/day.json", json).unwrap();
        assert_eq!(
            parsed.source,
            SkyTexture::Grid3x2("assets/fabricskyboxes/sky/day.png".to_owned())
        );
        assert_eq!(parsed.layer.speed, 2.5);
    }

    #[test]
    fn parses_schema_v1_square_textured_six_faces() {
        let json = r#"{
            "schemaVersion": 1,
            "type": "square-textured",
            "textures": {
                "bottom": "mypack:sky/bottom.png",
                "top": "mypack:sky/top.png",
                "south": "mypack:sky/south.png",
                "west": "mypack:sky/west.png",
                "north": "mypack:sky/north.png",
                "east": "mypack:sky/east.png"
            },
            "properties": {
                "fade": { "alwaysOn": true },
                "blend": "alpha"
            }
        }"#;
        let parsed = FabricSkyLayer::parse("assets/fabricskyboxes/sky/end.json", json).unwrap();
        assert_eq!(
            parsed.source,
            SkyTexture::Faces6 {
                bottom: "assets/mypack/sky/bottom.png".to_owned(),
                top: "assets/mypack/sky/top.png".to_owned(),
                south: "assets/mypack/sky/south.png".to_owned(),
                west: "assets/mypack/sky/west.png".to_owned(),
                north: "assets/mypack/sky/north.png".to_owned(),
                east: "assets/mypack/sky/east.png".to_owned(),
            }
        );
        assert_eq!(parsed.layer.fade, None);
        assert_eq!(parsed.layer.blend, Blend::Alpha);
        assert!(!parsed.layer.rotate);
    }

    #[test]
    fn rejects_invalid_schemas_and_traversal() {
        let bad_schema = r#"{"schemaVersion": 3, "type": "single-sprite-square-textured", "textures": "a.png"}"#;
        assert!(FabricSkyLayer::parse("assets/fabricskyboxes/sky/a.json", bad_schema).is_none());

        let traversal = r#"{"schemaVersion": 2, "type": "single-sprite-square-textured", "textures": "minecraft:../../secret.png"}"#;
        assert!(FabricSkyLayer::parse("assets/fabricskyboxes/sky/a.json", traversal).is_none());
    }

    #[test]
    fn scan_sorts_by_priority_and_filters_missing_textures() {
        let mut files = BTreeMap::new();
        files.insert(
            "assets/fabricskyboxes/sky/b.json".to_owned(),
            Resource::bytes(
                br#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:sky/b.png","properties":{"priority":10},"conditions":{"worlds":["minecraft:overworld"]}}"#
                    .to_vec(),
            ),
        );
        files.insert(
            "assets/fabricskyboxes/sky/a.json".to_owned(),
            Resource::bytes(
                br#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:sky/a.png","properties":{"priority":1},"conditions":{"worlds":["minecraft:overworld"]}}"#
                    .to_vec(),
            ),
        );
        files.insert(
            "assets/fabricskyboxes/sky/missing.json".to_owned(),
            Resource::bytes(
                br#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:sky/nope.png"}"#
                    .to_vec(),
            ),
        );
        files.insert(
            "assets/fabricskyboxes/sky/a.png".to_owned(),
            Resource::bytes(b"png".to_vec()),
        );
        files.insert(
            "assets/fabricskyboxes/sky/b.png".to_owned(),
            Resource::bytes(b"png".to_vec()),
        );

        let source = ResourceSource::indexed(files);
        let scanned = scan(&source);
        let overworld = &scanned[&0];
        assert_eq!(overworld.len(), 2);
        assert_eq!(overworld[0].file, "assets/fabricskyboxes/sky/a.json");
        assert_eq!(overworld[1].file, "assets/fabricskyboxes/sky/b.json");
    }

    #[test]
    fn modded_only_worlds_list_is_skipped_instead_of_all_dimensions() {
        let modded_json = r#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:sky/m.png","conditions":{"worlds":["twilightforest:twilight_forest"]}}"#;
        assert!(
            FabricSkyLayer::parse_with_worlds("assets/fabricskyboxes/sky/modded.json", modded_json)
                .is_none()
        );

        let mut files = BTreeMap::new();
        files.insert(
            "assets/fabricskyboxes/sky/modded.json".to_owned(),
            Resource::bytes(modded_json.as_bytes().to_vec()),
        );
        files.insert(
            "assets/fabricskyboxes/sky/mixed.json".to_owned(),
            Resource::bytes(
                br#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:sky/x.png","conditions":{"worlds":["twilightforest:twilight_forest","minecraft:the_end"]}}"#
                    .to_vec(),
            ),
        );
        files.insert(
            "assets/fabricskyboxes/sky/empty.json".to_owned(),
            Resource::bytes(
                br#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:sky/e.png","conditions":{"worlds":[]}}"#
                    .to_vec(),
            ),
        );
        for png in ["m.png", "x.png", "e.png"] {
            files.insert(
                format!("assets/fabricskyboxes/sky/{png}"),
                Resource::bytes(b"png".to_vec()),
            );
        }

        let scanned = scan(&ResourceSource::indexed(files));
        assert_eq!(scanned[&0].len(), 1);
        assert_eq!(scanned[&0][0].file, "assets/fabricskyboxes/sky/empty.json");
        assert_eq!(scanned[&-1].len(), 1);
        assert_eq!(scanned[&-1][0].file, "assets/fabricskyboxes/sky/empty.json");
        assert_eq!(scanned[&1].len(), 2);
        assert_eq!(scanned[&1][0].file, "assets/fabricskyboxes/sky/empty.json");
        assert_eq!(scanned[&1][1].file, "assets/fabricskyboxes/sky/mixed.json");
    }

    #[test]
    fn scan_skips_json_files_over_size_limit() {
        let padding = " ".repeat(MAX_JSON_BYTES as usize);
        let big = format!(
            r#"{padding}{{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:sky/a.png"}}"#
        );
        let mut files = BTreeMap::new();
        files.insert(
            "assets/fabricskyboxes/sky/big.json".to_owned(),
            Resource::bytes(big.into_bytes()),
        );
        files.insert(
            "assets/fabricskyboxes/sky/a.png".to_owned(),
            Resource::bytes(b"png".to_vec()),
        );
        assert!(scan(&ResourceSource::indexed(files)).is_empty());
    }
}
