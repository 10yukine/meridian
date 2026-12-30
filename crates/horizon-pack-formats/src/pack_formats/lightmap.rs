//! OptiFine custom lightmaps (`optifine/lightmap/world<N>.png`) on the engine's
//! [`horizon_client_render::custom_lightmap::CustomLightmap`] extension point.

use horizon_client_render::custom_lightmap::{
    CustomLightmap as EngineLightmap, LightmapFrameParams,
};
use horizon_client_render::hud;
use horizon_client_render::resource_source::ResourceSource;
use horizon_optifine::lightmap::{LightmapParams, WorldLightmap, resource_paths};
use std::collections::BTreeMap;

/// Decoded custom lightmaps keyed by dimension id (`-1` Nether, `0` Overworld, `1` End).
#[derive(Default)]
pub struct CustomLightmap {
    worlds: BTreeMap<i32, WorldLightmap>,
}

impl CustomLightmap {
    /// Scans `root` for `world-1.png`, `world0.png`, and `world1.png` under `optifine/lightmap/`
    /// or `mcpatcher/lightmap/`.
    pub fn load(root: &ResourceSource) -> Self {
        let mut worlds = BTreeMap::new();
        for world in [-1, 0, 1] {
            for path in resource_paths(world) {
                let Ok(bytes) = root.read_limited(&path, 16 << 20) else {
                    continue;
                };
                // Reject packs outside the lightmap format before sizing a decoded buffer.
                let Some((width, height)) = hud::png_bytes_size(&bytes) else {
                    continue;
                };
                if !(2..=hud::MAX_ATLAS_SIZE).contains(&width) || !matches!(height, 32 | 64) {
                    continue;
                }
                match hud::decode_bytes(&bytes) {
                    Ok((width, height, rgba)) => {
                        if let Some(map) = WorldLightmap::new(width, height, rgba) {
                            worlds.insert(world, map);
                            break;
                        }
                        log::warn!(
                            "{path}: invalid OptiFine lightmap dimensions ({width}x{height}, expected width>=2 and height 32 or 64)"
                        );
                    }
                    Err(e) => log::warn!("{path}: {e:#}"),
                }
            }
        }
        Self { worlds }
    }

    pub fn is_empty(&self) -> bool {
        self.worlds.is_empty()
    }
}

impl EngineLightmap for CustomLightmap {
    fn has(&self, world: i32) -> bool {
        self.worlds.contains_key(&world)
    }

    fn sample(&self, world: i32, params: &LightmapFrameParams) -> Option<[u8; 16 * 16 * 4]> {
        let map = self.worlds.get(&world)?;
        Some(map.sample_table(&LightmapParams {
            sky_factor: params.sky_factor,
            thunder_flash: params.thunder_flash,
            torch_flicker: params.torch_flicker,
            night_vision: params.night_vision,
            gamma: params.gamma,
            darkness: params.darkness,
            boss_darken: params.boss_darken,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_world0_png_and_samples_custom_lightmap_table() {
        let dir = std::env::temp_dir().join(format!("horizon-lightmap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lm_dir = dir.join("assets/minecraft/optifine/lightmap");
        std::fs::create_dir_all(&lm_dir).unwrap();

        let (w, h) = (3u32, 32u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) as usize) * 4;
                if y < 16 {
                    let sky = (y * 10) as u8;
                    let (r, g, b) = match x {
                        0 => (0, 0, sky),
                        1 => (sky, sky, sky),
                        _ => (255, 255, 255),
                    };
                    rgba[i..i + 4].copy_from_slice(&[r, g, b, 255]);
                } else {
                    let block = ((y - 16) * 8) as u8;
                    rgba[i..i + 4].copy_from_slice(&[block, block / 2, 0, 255]);
                }
            }
        }
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&rgba).unwrap();
        }
        std::fs::write(lm_dir.join("world0.png"), png_bytes).unwrap();

        let loaded = CustomLightmap::load(&ResourceSource::directory(dir.clone()));
        assert!(!loaded.is_empty());
        assert!(loaded.has(0));
        assert!(!loaded.has(-1));

        let table = loaded
            .sample(
                0,
                &LightmapFrameParams {
                    sky_factor: 1.0,
                    ..Default::default()
                },
            )
            .unwrap();
        // sky level 10 (100, 100, 100) + block level 10 (80, 40, 0) = (180, 140, 100)
        let idx = (10 * 16 + 10) * 4;
        assert_eq!(&table[idx..idx + 4], &[180, 140, 100, 255]);
        assert!(loaded.sample(-1, &LightmapFrameParams::default()).is_none());

        std::fs::remove_dir_all(&dir).ok();
    }
}
