//! OptiFine custom skies (`horizon_optifine::sky`) on the engine's sky layers
//! ([`horizon_client_render::custom_sky`]): a pack's layers with their decoded textures, read once with the pack,
//! and each frame's choice of layers, their brightness and rotation. A pack without
//! `optifine/sky` has none, and the sky stays vanilla.

use horizon_client_render::resource_source::ResourceSource;

use glam::{Mat4, Vec3};
use horizon_optifine::fabricskyboxes::{self, SkyTexture};
use horizon_optifine::sky::{Blend, Conditions, Now, Skies, SkyLayer, Transition};
use std::collections::{BTreeMap, HashMap};

use horizon_client_render::custom_sky::{self as engine, Draw, Image, SkyLayers, State};

/// The pack's layers, by world, with each layer's index into `images` (layers sharing a texture
/// reuse one slot), plus optional custom `sun` / `moon` textures per world.
#[derive(Default)]
pub struct CustomSky {
    worlds: Vec<(i32, Vec<(SkyLayer, u16)>)>,
    pub images: Vec<Image>,
    sun_images: Vec<(i32, Image)>,
    moon_images: Vec<(i32, Image)>,
}

/// Textures past this many texels in all are left out (a skybox is a few megapixels at most).
const TEXEL_BUDGET: u64 = 64 << 20;

#[derive(PartialEq, Eq, Hash)]
enum TextureKey {
    Single(String),
    Faces6([String; 6]),
}

fn load_texture(
    cache: &mut HashMap<TextureKey, Option<u16>>,
    images: &mut Vec<Image>,
    texels: &mut u64,
    key: TextureKey,
    decode: impl FnOnce(&mut u64) -> Option<Image>,
) -> Option<u16> {
    if let Some(&slot) = cache.get(&key) {
        return slot;
    }
    let slot = u16::try_from(images.len()).ok().and_then(|idx| {
        let img = decode(texels)?;
        images.push(img);
        Some(idx)
    });
    cache.insert(key, slot);
    slot
}

fn decode_within_budget(
    root: &ResourceSource,
    path: &str,
    texels: &mut u64,
    budget: u64,
) -> Option<Image> {
    match root
        .read(path)
        .map_err(Into::into)
        .and_then(|bytes| horizon_client_render::hud::decode_image_bytes(&bytes))
    {
        Ok((width, height, rgba))
            if *texels + u64::from(width) * u64::from(height) <= budget =>
        {
            *texels += u64::from(width) * u64::from(height);
            Some(Image {
                width,
                height,
                rgba,
            })
        }
        Ok(_) => {
            log::warn!("{path}: past the custom sky's texture budget");
            None
        }
        Err(e) => {
            log::warn!("{path}: {e:#}");
            None
        }
    }
}

fn stitch_faces6(
    root: &ResourceSource,
    faces: [&str; 6],
    texels: &mut u64,
    budget: u64,
) -> Option<Image> {
    let mut decoded: Vec<(u32, u32, Vec<u8>)> = Vec::with_capacity(6);
    let mut side: Option<u32> = None;
    for path in faces {
        let (w, h, rgba) = match root
            .read(path)
            .map_err(Into::into)
            .and_then(|bytes| horizon_client_render::hud::decode_image_bytes(&bytes))
        {
            Ok(img) => img,
            Err(e) => {
                log::warn!("{path}: {e:#}");
                return None;
            }
        };
        if w == 0 || w != h || side.is_some_and(|expected| expected != w) {
            log::warn!("{path}: FabricSkyBoxes face must be matching non-zero square dimensions");
            return None;
        }
        side = Some(w);
        decoded.push((w, h, rgba));
    }
    let s = side?;
    let total_w = s.checked_mul(3)?;
    let total_h = s.checked_mul(2)?;
    let layer_texels = u64::from(total_w).checked_mul(u64::from(total_h))?;
    if *texels + layer_texels > budget {
        log::warn!("{}: past the custom sky's texture budget", faces[0]);
        return None;
    }
    *texels += layer_texels;

    let stride = (s as usize) * 4;
    let total_stride = (total_w as usize) * 4;
    let mut out = vec![0u8; (total_w as usize) * (total_h as usize) * 4];
    for (idx, (_, _, face_rgba)) in decoded.into_iter().enumerate() {
        let col = idx % 3;
        let row = idx / 3;
        for y in 0..s as usize {
            let dst_off = (row * s as usize + y) * total_stride + col * stride;
            let src_off = y * stride;
            out[dst_off..dst_off + stride].copy_from_slice(&face_rgba[src_off..src_off + stride]);
        }
    }
    Some(Image {
        width: total_w,
        height: total_h,
        rgba: out,
    })
}

impl CustomSky {
    /// The custom skies of the overlay at `root` (OptiFine + FabricSkyBoxes). Textures that do
    /// not decode or exceed [`TEXEL_BUDGET`] are dropped with a warning.
    pub fn load(root: &ResourceSource) -> Self {
        Self::load_with_budget(root, TEXEL_BUDGET)
    }

    fn load_with_budget(root: &ResourceSource, budget: u64) -> Self {
        let skies = Skies::scan(root);
        let mut out = Self::default();
        let mut texels = 0u64;
        let mut cache: HashMap<TextureKey, Option<u16>> = HashMap::new();
        let mut by_world: BTreeMap<i32, Vec<(SkyLayer, u16)>> = BTreeMap::new();

        for (world, sky) in skies.worlds {
            if let Some(sun) = sky.sun
                && let Some(img) = decode_within_budget(root, &sun.source, &mut texels, budget)
            {
                out.sun_images.push((world, img));
            }
            if let Some(moon) = sky.moon
                && let Some(img) = decode_within_budget(root, &moon.source, &mut texels, budget)
            {
                out.moon_images.push((world, img));
            }
            let entry = by_world.entry(world).or_default();
            for layer in sky.layers {
                let source = layer.source.clone();
                if let Some(image) = load_texture(
                    &mut cache,
                    &mut out.images,
                    &mut texels,
                    TextureKey::Single(source.clone()),
                    |t| decode_within_budget(root, &source, t, budget),
                ) {
                    entry.push((layer, image));
                }
            }
        }

        for (world, layers) in fabricskyboxes::scan(root) {
            let entry = by_world.entry(world).or_default();
            for fsb in layers {
                let image = match &fsb.source {
                    SkyTexture::Grid3x2(path) => load_texture(
                        &mut cache,
                        &mut out.images,
                        &mut texels,
                        TextureKey::Single(path.clone()),
                        |t| decode_within_budget(root, path, t, budget),
                    ),
                    SkyTexture::Faces6 {
                        bottom,
                        top,
                        south,
                        west,
                        north,
                        east,
                    } => load_texture(
                        &mut cache,
                        &mut out.images,
                        &mut texels,
                        TextureKey::Faces6([
                            bottom.clone(),
                            top.clone(),
                            south.clone(),
                            west.clone(),
                            north.clone(),
                            east.clone(),
                        ]),
                        |t| {
                            stitch_faces6(
                                root,
                                [
                                    bottom.as_str(),
                                    top.as_str(),
                                    south.as_str(),
                                    west.as_str(),
                                    north.as_str(),
                                    east.as_str(),
                                ],
                                t,
                                budget,
                            )
                        },
                    ),
                };
                if let Some(image) = image {
                    entry.push((fsb.layer, image));
                }
            }
        }

        for (world, layers) in by_world {
            if !layers.is_empty() {
                out.worlds.push((world, layers));
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.worlds.is_empty() && self.sun_images.is_empty() && self.moon_images.is_empty()
    }
}

/// The engine's sky blend for OptiFine's.
fn blend(blend: Blend) -> engine::Blend {
    match blend {
        Blend::Add => engine::Blend::Add,
        Blend::Subtract => engine::Blend::Subtract,
        Blend::Multiply => engine::Blend::Multiply,
        Blend::Dodge => engine::Blend::Dodge,
        Blend::Burn => engine::Blend::Burn,
        Blend::Screen => engine::Blend::Screen,
        Blend::Replace => engine::Blend::Replace,
        Blend::Overlay => engine::Blend::Overlay,
        Blend::Alpha => engine::Blend::Alpha,
    }
}

impl SkyLayers for CustomSky {
    fn images(&self) -> &[Image] {
        &self.images
    }

    /// Whether `world` has layers (`0` the Overworld, `1` the End).
    fn has(&self, world: i32) -> bool {
        self.worlds.iter().any(|(w, _)| *w == world)
    }

    fn sun_image(&self, world: i32) -> Option<&Image> {
        self.sun_images
            .iter()
            .find_map(|(w, img)| (*w == world).then_some(img))
    }

    fn moon_image(&self, world: i32) -> Option<&Image> {
        self.moon_images
            .iter()
            .find_map(|(w, img)| (*w == world).then_some(img))
    }

    /// The layers whose conditions hold, eased over their `transition`, at the brightness of
    /// their fade times.
    fn draws(
        &self,
        world: i32,
        conditions: &engine::Conditions,
        sun_turns: f32,
        seconds: f32,
        state: &mut State,
        out: &mut Vec<Draw>,
    ) {
        let conditions = &Conditions {
            day_time: conditions.day_time,
            weather: match conditions.weather {
                engine::Weather::Clear => Now::Clear,
                engine::Weather::Rain => Now::Rain,
                engine::Weather::Thunder => Now::Thunder,
            },
            biome: conditions.biome,
            y: conditions.y,
        };
        out.clear();
        let Some(layers) = self
            .worlds
            .iter()
            .find_map(|(w, layers)| (*w == world).then_some(layers))
        else {
            state.world = None;
            return;
        };
        // A new world (or pack) starts each layer where its conditions put it: no fade in.
        let snap = state.world != Some(world) || state.eased.len() != layers.len();
        if snap {
            state.world = Some(world);
            state.eased.clear();
            state.eased.resize(layers.len(), 0.0);
        }
        for ((layer, image), eased) in layers.iter().zip(&mut state.eased) {
            let target = if layer.shows(conditions) { 1.0 } else { 0.0 };
            let shown = if snap {
                *eased = target;
                target
            } else {
                let mut t = Transition { value: *eased };
                *eased = t.step(target, seconds, layer.transition);
                *eased
            };
            let brightness = shown * layer.brightness(conditions.day_time);
            if brightness <= 0.0 {
                continue;
            }
            let turns = layer.turns(conditions.day_time, sun_turns);
            let rotation = if turns == 0.0 {
                Mat4::IDENTITY
            } else {
                Mat4::from_axis_angle(Vec3::from_array(layer.axis), turns * std::f32::consts::TAU)
            };
            out.push(Draw {
                image: *image,
                blend: blend(layer.blend),
                brightness,
                rotation,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_client_render::custom_sky::{Conditions, Weather};

    fn pack(files: &[(&str, &str)]) -> (std::path::PathBuf, CustomSky) {
        let root = std::env::temp_dir().join(format!(
            "horizon-custom-sky-{}-{}",
            std::process::id(),
            files.len()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("assets/minecraft/optifine/sky/world0");
        std::fs::create_dir_all(&dir).unwrap();
        let png = {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, 6, 4);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[255, 0, 0, 255].repeat(24))
                .unwrap();
            writer.finish().unwrap();
            bytes
        };
        for (name, text) in files {
            std::fs::write(dir.join(format!("{name}.properties")), text).unwrap();
            std::fs::write(dir.join(format!("{name}.png")), &png).unwrap();
        }
        let sky = CustomSky::load(&ResourceSource::directory(root.clone()));
        (root, sky)
    }

    fn noon(biome: &str) -> Conditions<'_> {
        Conditions {
            day_time: 6000,
            weather: Weather::Clear,
            biome,
            y: 64,
        }
    }

    #[test]
    fn layers_ease_in_at_a_biome_border_but_not_on_arrival() {
        let (root, sky) = pack(&[
            ("sky1", "biomes=desert\ntransition=2"),
            ("sky2", "blend=alpha\nrotate=false"),
        ]);
        let _ = std::fs::remove_dir_all(root);
        assert!(sky.has(0) && !sky.has(1));
        assert_eq!(sky.images[0].width, 6);
        let (mut state, mut out) = (State::default(), Vec::new());
        sky.draws(
            0,
            &noon("minecraft:desert"),
            0.0,
            0.05,
            &mut state,
            &mut out,
        );
        assert_eq!(
            out.iter().map(|d| d.brightness).collect::<Vec<_>>(),
            [1.0, 1.0]
        );
        // Out of the desert: the first layer fades over its two seconds.
        sky.draws(0, &noon("minecraft:plains"), 0.0, 0.5, &mut state, &mut out);
        assert_eq!(out[0].brightness, 0.75);
        assert_eq!(out[1].blend, engine::Blend::Alpha);
        sky.draws(0, &noon("minecraft:plains"), 0.0, 2.0, &mut state, &mut out);
        assert_eq!(out.len(), 1, "a dark layer is not drawn");
        assert_eq!(out[0].image, 1);
        // Into the End, which has no layers, and back: no fade.
        sky.draws(1, &noon("minecraft:desert"), 0.0, 0.0, &mut state, &mut out);
        assert!(out.is_empty());
        sky.draws(0, &noon("minecraft:desert"), 0.0, 0.0, &mut state, &mut out);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn a_layer_turns_west_like_the_sun() {
        let (root, sky) = pack(&[("sky1", "")]);
        let _ = std::fs::remove_dir_all(root);
        let (mut state, mut out) = (State::default(), Vec::new());
        // A quarter turn after noon (sunset): the skybox's zenith has gone down to the west.
        let c = Conditions {
            day_time: 12000,
            ..noon("minecraft:plains")
        };
        sky.draws(0, &c, 0.25, 0.0, &mut state, &mut out);
        let up = out[0].rotation.transform_vector3(Vec3::Y);
        assert!((up - Vec3::NEG_X).length() < 1e-5, "{up}");
    }

    #[test]
    fn loads_fabricskyboxes_grid_and_six_faces_plus_custom_sun_moon() {
        let root = std::env::temp_dir().join(format!("horizon-fsb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let make_png = |w: u32, h: u32, rgba: [u8; 4]| {
            let mut bytes = Vec::new();
            let mut enc = png::Encoder::new(&mut bytes, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer
                .write_image_data(&rgba.repeat((w * h) as usize))
                .unwrap();
            writer.finish().unwrap();
            bytes
        };

        let fsb_dir = root.join("assets/fabricskyboxes/sky");
        let tex_dir = root.join("assets/fabricskyboxes/textures");
        std::fs::create_dir_all(&fsb_dir).unwrap();
        std::fs::create_dir_all(&tex_dir).unwrap();

        std::fs::write(
            fsb_dir.join("a_grid.json"),
            r#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:textures/grid.png","properties":{"priority":1,"fade":{"alwaysOn":true}},"conditions":{"worlds":["minecraft:overworld"]}}"#,
        )
        .unwrap();
        std::fs::write(tex_dir.join("grid.png"), make_png(6, 4, [10, 20, 30, 255])).unwrap();

        std::fs::write(
            fsb_dir.join("b_faces.json"),
            r#"{"schemaVersion":1,"type":"square-textured","textures":{"bottom":"fabricskyboxes:textures/b.png","top":"fabricskyboxes:textures/t.png","south":"fabricskyboxes:textures/s.png","west":"fabricskyboxes:textures/w.png","north":"fabricskyboxes:textures/n.png","east":"fabricskyboxes:textures/e.png"},"properties":{"priority":2,"fade":{"alwaysOn":true}},"conditions":{"worlds":["minecraft:the_end"]}}"#,
        )
        .unwrap();
        for (name, color) in [
            ("b.png", [1, 0, 0, 255]),
            ("t.png", [2, 0, 0, 255]),
            ("s.png", [3, 0, 0, 255]),
            ("w.png", [4, 0, 0, 255]),
            ("n.png", [5, 0, 0, 255]),
            ("e.png", [6, 0, 0, 255]),
        ] {
            std::fs::write(tex_dir.join(name), make_png(2, 2, color)).unwrap();
        }

        let of_world0 = root.join("assets/minecraft/optifine/sky/world0");
        std::fs::create_dir_all(&of_world0).unwrap();
        std::fs::write(of_world0.join("sun.png"), make_png(4, 4, [255, 255, 0, 255])).unwrap();
        std::fs::write(
            of_world0.join("moon_phases.png"),
            make_png(8, 4, [200, 200, 255, 255]),
        )
        .unwrap();

        let sky = CustomSky::load(&ResourceSource::directory(root.clone()));
        assert!(!sky.is_empty());
        assert!(sky.has(0));
        assert!(sky.has(1));
        assert_eq!(sky.sun_image(0).unwrap().width, 4);
        assert_eq!(sky.moon_image(0).unwrap().width, 8);
        assert!(sky.sun_image(1).is_none());

        // Overworld has Grid3x2, End has stitched Faces6 (3*2 x 2*2 = 6x4).
        let (mut state, mut out) = (State::default(), Vec::new());
        sky.draws(1, &noon("minecraft:the_end"), 0.0, 0.0, &mut state, &mut out);
        assert_eq!(out.len(), 1);
        let stitched = &sky.images()[usize::from(out[0].image)];
        assert_eq!((stitched.width, stitched.height), (6, 4));
        // Top row cells (bottom=1, top=2, south=3); bottom row cells (west=4, north=5, east=6).
        assert_eq!(stitched.rgba[0], 1);
        assert_eq!(stitched.rgba[2 * 4], 2);
        assert_eq!(stitched.rgba[4 * 4], 3);
        let row2 = 2 * 6 * 4;
        assert_eq!(stitched.rgba[row2], 4);
        assert_eq!(stitched.rgba[row2 + 2 * 4], 5);
        assert_eq!(stitched.rgba[row2 + 4 * 4], 6);

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn worldless_fabricskyboxes_layers_are_decoded_and_budgeted_once() {
        let root = std::env::temp_dir().join(format!("horizon-fsb-worldless-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let make_png = |w: u32, h: u32, rgba: [u8; 4]| {
            let mut bytes = Vec::new();
            let mut enc = png::Encoder::new(&mut bytes, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer
                .write_image_data(&rgba.repeat((w * h) as usize))
                .unwrap();
            writer.finish().unwrap();
            bytes
        };

        let fsb_dir = root.join("assets/fabricskyboxes/sky");
        let tex_dir = root.join("assets/fabricskyboxes/textures");
        std::fs::create_dir_all(&fsb_dir).unwrap();
        std::fs::create_dir_all(&tex_dir).unwrap();

        std::fs::write(
            fsb_dir.join("a_grid.json"),
            r#"{"schemaVersion":2,"type":"single-sprite-square-textured","textures":"fabricskyboxes:textures/grid.png","properties":{"priority":1,"fade":{"alwaysOn":true}}}"#,
        )
        .unwrap();
        std::fs::write(tex_dir.join("grid.png"), make_png(6, 4, [10, 20, 30, 255])).unwrap();

        std::fs::write(
            fsb_dir.join("b_faces.json"),
            r#"{"schemaVersion":1,"type":"square-textured","textures":{"bottom":"fabricskyboxes:textures/b.png","top":"fabricskyboxes:textures/t.png","south":"fabricskyboxes:textures/s.png","west":"fabricskyboxes:textures/w.png","north":"fabricskyboxes:textures/n.png","east":"fabricskyboxes:textures/e.png"},"properties":{"priority":2,"fade":{"alwaysOn":true}}}"#,
        )
        .unwrap();
        for name in ["b.png", "t.png", "s.png", "w.png", "n.png", "e.png"] {
            std::fs::write(tex_dir.join(name), make_png(2, 2, [1, 2, 3, 255])).unwrap();
        }

        // Exact texel budget for decoding each 6x4 layer once (24 + 24 = 48 texels).
        let sky = CustomSky::load_with_budget(&ResourceSource::directory(root.clone()), 48);
        let _ = std::fs::remove_dir_all(root);

        assert_eq!(sky.images().len(), 2);
        assert!(sky.has(-1) && sky.has(0) && sky.has(1));

        let (mut state, mut out) = (State::default(), Vec::new());
        for world in [-1, 0, 1] {
            sky.draws(world, &noon("minecraft:plains"), 0.0, 0.0, &mut state, &mut out);
            assert_eq!(out.iter().map(|d| d.image).collect::<Vec<_>>(), [0, 1]);
        }
    }
}
