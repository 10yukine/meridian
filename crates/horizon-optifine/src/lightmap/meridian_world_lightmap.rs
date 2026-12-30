//! Custom lightmaps: `optifine/lightmap/world<N>.png` (or legacy `mcpatcher/lightmap/world<N>.png`),
//! evaluating the 16x16 `(block, sky)` lightmap lookup table for a frame.
//!
//! Written from OptiFine's public documentation of custom lightmaps (`lightmap` format: 32 rows for
//! sky + torch and optional 64 rows with night-vision rows, plus a rightmost lightning column); no
//! OptiFine code was read.

/// Resource paths searched for dimension `world` (`0` Overworld, `-1` Nether, `1` End), in
/// priority order.
pub fn resource_paths(world: i32) -> [String; 2] {
    [
        format!("assets/minecraft/optifine/lightmap/world{world}.png"),
        format!("assets/minecraft/mcpatcher/lightmap/world{world}.png"),
    ]
}

/// Decoded RGBA8 pixels of a custom `world<N>.png` lightmap texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldLightmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl WorldLightmap {
    /// Validates `width >= 2`, `height` of 32 or 64 rows, and exact RGBA8 byte length.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let map = Self {
            width,
            height,
            rgba,
        };
        map.is_valid().then_some(map)
    }

    /// Whether the dimensions and pixel buffer length match the OptiFine lightmap layout.
    pub fn is_valid(&self) -> bool {
        self.width >= 2
            && (self.height == 32 || self.height == 64)
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|px| px.checked_mul(4))
                == Some(self.rgba.len())
    }

    fn pixel_rgb(&self, x: u32, y: u32) -> [f32; 3] {
        let i = ((y * self.width + x) as usize) * 4;
        [
            f32::from(self.rgba[i]) / 255.0,
            f32::from(self.rgba[i + 1]) / 255.0,
            f32::from(self.rgba[i + 2]) / 255.0,
        ]
    }

    fn sample_row(&self, row: u32, x_pos: f32, max_col: u32) -> [f32; 3] {
        let x = x_pos.clamp(0.0, max_col as f32);
        let x0 = (x.floor() as u32).min(max_col);
        let x1 = (x0 + 1).min(max_col);
        let t = x - x0 as f32;
        lerp3(self.pixel_rgb(x0, row), self.pixel_rgb(x1, row), t)
    }

    /// Evaluates the 16x16 `(sky, block)` RGBA8 lightmap table (`(sky * 16 + block) * 4`).
    pub fn sample_table(&self, p: &LightmapParams) -> [u8; 16 * 16 * 4] {
        if !self.is_valid() {
            return [255; 16 * 16 * 4];
        }
        let sky_max_col = self.width - 2;
        let thunder_col = self.width - 1;
        let sky_x = p.sky_factor.clamp(0.0, 1.0) * sky_max_col as f32;
        let flash = p.thunder_flash.clamp(0.0, 1.0);
        let torch_x = (0.5 + p.torch_flicker).clamp(0.0, 1.0) * (self.width - 1) as f32;
        let nv = p.night_vision.clamp(0.0, 1.0);
        let boss = p.boss_darken.clamp(0.0, 1.0);
        let darkness = p.darkness.max(0.0);
        let gamma = p.gamma.clamp(0.0, 1.0);
        let has_nv_rows = self.height == 64;

        let mut sky_rows = [[0.0f32; 3]; 16];
        let mut torch_rows = [[0.0f32; 3]; 16];
        for level in 0..16u32 {
            let mut sky = self.sample_row(level, sky_x, sky_max_col);
            if flash > 0.0 {
                sky = lerp3(sky, self.pixel_rgb(thunder_col, level), flash);
            }
            if has_nv_rows && nv > 0.0 {
                let mut nv_sky = self.sample_row(32 + level, sky_x, sky_max_col);
                if flash > 0.0 {
                    nv_sky = lerp3(nv_sky, self.pixel_rgb(thunder_col, 32 + level), flash);
                }
                sky = lerp3(sky, nv_sky, nv);
            }
            sky_rows[level as usize] = sky;

            let mut torch = self.sample_row(16 + level, torch_x, self.width - 1);
            if has_nv_rows && nv > 0.0 {
                let nv_torch = self.sample_row(48 + level, torch_x, self.width - 1);
                torch = lerp3(torch, nv_torch, nv);
            }
            torch_rows[level as usize] = torch;
        }

        let mut pixels = [255u8; 16 * 16 * 4];
        for s in 0..16usize {
            for b in 0..16usize {
                let sky = sky_rows[s];
                let torch = torch_rows[b];
                let mut color = [
                    (sky[0] + torch[0]).clamp(0.0, 1.0),
                    (sky[1] + torch[1]).clamp(0.0, 1.0),
                    (sky[2] + torch[2]).clamp(0.0, 1.0),
                ];
                if !has_nv_rows && nv > 0.0 {
                    let boost = 0.35 * nv;
                    for ch in &mut color {
                        *ch = (*ch + (1.0 - *ch) * boost).clamp(0.0, 1.0);
                    }
                }
                if boss > 0.0 {
                    let darkened = [color[0] * 0.7, color[1] * 0.6, color[2] * 0.6];
                    color = lerp3(color, darkened, boss);
                }
                if darkness > 0.0 {
                    for ch in &mut color {
                        *ch = (*ch - darkness).clamp(0.0, 1.0);
                    }
                }
                if gamma > 0.0 {
                    let max = color[0].max(color[1]).max(color[2]).max(1e-6);
                    let scaled = 1.0 - (1.0 - max).powi(4);
                    let factor = scaled / max;
                    let not_gamma = [color[0] * factor, color[1] * factor, color[2] * factor];
                    color = lerp3(color, not_gamma, gamma);
                }
                let i = (s * 16 + b) * 4;
                pixels[i] = (color[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                pixels[i + 1] = (color[1].clamp(0.0, 1.0) * 255.0).round() as u8;
                pixels[i + 2] = (color[2].clamp(0.0, 1.0) * 255.0).round() as u8;
                pixels[i + 3] = 255;
            }
        }
        pixels
    }
}

/// Frame parameters driving a [`WorldLightmap`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightmapParams {
    pub sky_factor: f32,
    pub thunder_flash: f32,
    pub torch_flicker: f32,
    pub night_vision: f32,
    pub gamma: f32,
    pub darkness: f32,
    pub boss_darken: f32,
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_lightmap(
        width: u32,
        height: u32,
        mut fill: impl FnMut(u32, u32) -> [u8; 3],
    ) -> WorldLightmap {
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = fill(x, y);
                let i = ((y * width + x) as usize) * 4;
                rgba[i] = r;
                rgba[i + 1] = g;
                rgba[i + 2] = b;
                rgba[i + 3] = 255;
            }
        }
        WorldLightmap::new(width, height, rgba).unwrap()
    }

    fn cell(table: &[u8; 16 * 16 * 4], sky: usize, block: usize) -> [u8; 4] {
        let i = (sky * 16 + block) * 4;
        [table[i], table[i + 1], table[i + 2], table[i + 3]]
    }

    #[test]
    fn resource_paths_and_validation() {
        assert_eq!(
            resource_paths(0),
            [
                "assets/minecraft/optifine/lightmap/world0.png",
                "assets/minecraft/mcpatcher/lightmap/world0.png",
            ]
        );
        assert_eq!(
            resource_paths(-1)[0],
            "assets/minecraft/optifine/lightmap/world-1.png"
        );
        assert_eq!(
            resource_paths(1)[1],
            "assets/minecraft/mcpatcher/lightmap/world1.png"
        );

        assert!(WorldLightmap::new(1, 32, vec![0; 32 * 4]).is_none());
        assert!(WorldLightmap::new(2, 33, vec![0; 2 * 33 * 4]).is_none());
        assert!(WorldLightmap::new(2, 32, vec![0; 8]).is_none());
        assert!(WorldLightmap::new(2, 32, vec![0; 2 * 32 * 4]).is_some());
        assert!(WorldLightmap::new(2, 64, vec![0; 2 * 64 * 4]).is_some());
    }

    #[test]
    fn samples_32_row_sky_torch_flicker_and_night_vision_fallback() {
        // 3 columns: normal sky in 0..=1, thunder in 2; torch across 0..=2.
        let lm = make_lightmap(3, 32, |x, y| {
            if y < 16 {
                let v = (y * 10) as u8;
                match x {
                    0 => [0, 0, v],
                    1 => [v, v, v],
                    _ => [255, 255, 255],
                }
            } else {
                let b = ((y - 16) * 8) as u8;
                match x {
                    0 => [b / 2, 0, 0],
                    1 => [b, b / 2, 0],
                    _ => [b, b, 0],
                }
            }
        });

        let table = lm.sample_table(&LightmapParams {
            sky_factor: 1.0,
            torch_flicker: 0.0, // col 1
            ..Default::default()
        });
        assert_eq!(cell(&table, 10, 0), [100, 100, 100, 255]);
        assert_eq!(cell(&table, 0, 10), [80, 40, 0, 255]);
        assert_eq!(cell(&table, 10, 10), [180, 140, 100, 255]);

        // Flicker shifts torch toward rightmost column.
        let flickered = lm.sample_table(&LightmapParams {
            sky_factor: 0.0,
            torch_flicker: 0.5, // col 2
            ..Default::default()
        });
        assert_eq!(cell(&flickered, 0, 10), [80, 80, 0, 255]);

        // 32-row night vision gently lifts dark cells.
        let nv = lm.sample_table(&LightmapParams {
            night_vision: 1.0,
            ..Default::default()
        });
        assert!(cell(&nv, 0, 0)[0] > 0);
    }

    #[test]
    fn samples_64_row_night_vision_and_thunder_flash() {
        let lm = make_lightmap(4, 64, |x, y| match y {
            0..=15 if x == 3 => [255, 255, 255], // lightning column
            0..=15 => [20, 20, 40],
            16..=31 => [40, 10, 0],
            32..=47 => [120, 140, 160], // NV sky
            _ => [100, 120, 100],       // NV torch
        });

        let half_nv = lm.sample_table(&LightmapParams {
            night_vision: 0.5,
            ..Default::default()
        });
        // Sky (20,20,40)->(120,140,160) at 0.5 = (70,80,100);
        // Torch (40,10,0)->(100,120,100) at 0.5 = (70,65,50);
        // Sum = (140,145,150).
        assert_eq!(cell(&half_nv, 0, 0), [140, 145, 150, 255]);

        let flash = lm.sample_table(&LightmapParams {
            thunder_flash: 1.0,
            ..Default::default()
        });
        assert_eq!(cell(&flash, 0, 0), [255, 255, 255, 255]);
    }

    #[test]
    fn applies_gamma_darkness_and_boss_darken() {
        let lm = make_lightmap(2, 32, |_, y| if y < 16 { [128, 64, 0] } else { [0, 0, 0] });

        let dark = lm.sample_table(&LightmapParams {
            darkness: 0.3,
            ..Default::default()
        });
        // 128/255 ≈ 0.502 -> -0.3 ≈ 0.202 -> ~51; 64/255 ≈ 0.251 -> clamped to 0.
        assert!((50..=53).contains(&cell(&dark, 0, 0)[0]));
        assert_eq!(cell(&dark, 0, 0)[1], 0);
        assert_eq!(cell(&dark, 0, 0)[2], 0);

        let brightened = lm.sample_table(&LightmapParams {
            gamma: 1.0,
            ..Default::default()
        });
        // max ≈ 0.502, scaled = 1 - (1 - 0.502)^4 ≈ 0.938 -> R ≈ 239, G ≈ 120.
        let c = cell(&brightened, 0, 0);
        assert!(c[0] > 230 && c[1] > 110 && c[2] == 0);

        let boss = lm.sample_table(&LightmapParams {
            boss_darken: 1.0,
            ..Default::default()
        });
        let b = cell(&boss, 0, 0);
        // (128 * 0.7, 64 * 0.6, 0) ≈ (90, 38, 0)
        assert!((89..=91).contains(&b[0]));
        assert!((37..=39).contains(&b[1]));
    }
}
