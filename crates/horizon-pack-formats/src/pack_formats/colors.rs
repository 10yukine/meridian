//! Polytone's custom colours (`horizon_polytone::colors`, `colors.json` or `color.properties`)
//! as the engine's pack colours ([`horizon_client_render::pack_palette::PackColors`]).
use horizon_client_render::resource_source::ResourceSource;

use horizon_polytone::colors::PackColors;

use horizon_client_render::block_entity_render::DYES;
use horizon_client_render::pack_palette::{self, Environment};

fn fluid(fog: horizon_polytone::colors::FluidFog) -> pack_palette::FluidFog {
    pack_palette::FluidFog {
        color: fog.color,
        radius: fog.radius,
        fade: fog.fade,
    }
}

/// The colours of every namespace's file under the pack overlay at `root`.
pub fn read(root: &ResourceSource) -> pack_palette::PackColors {
    let colors = PackColors::from_files(root.namespaces("assets").into_iter().map(|ns| {
        let base = format!("assets/{ns}/polytone");
        (
            root.read_to_string(&format!("{base}/color.properties"))
                .ok(),
            root.read_to_string(&format!("{base}/colors.json")).ok(),
        )
    }));
    let fogs = horizon_polytone::colors::FluidFogs::from_files(
        root.list_under("assets", &["polytone/fluid_modifiers"])
            .into_iter()
            .filter(|p| p.ends_with(".json"))
            .filter_map(|p| root.read_to_string(&p).ok().map(|text| (p, text))),
    );
    let optifine = horizon_optifine::color::ColorProperties::load_source(root);
    let optifine_redstone = [
        "assets/minecraft/optifine/colormap/redstone.png",
        "assets/minecraft/mcpatcher/colormap/redstone.png",
    ]
    .into_iter()
    .find_map(|path| {
        let bytes = root.read(path).ok()?;
        let (w, h, rgba) = horizon_client_render::hud::decode_image_bytes(&bytes).ok()?;
        horizon_optifine::color::sample_redstone_colormap(&rgba, w, h)
    });

    let optifine_dye_idx = |name: &str| horizon_optifine::color::DYES.iter().position(|d| *d == name);
    let mut effects = colors.effects();
    for (id, color) in &optifine.potions {
        let short = id.strip_prefix("minecraft:").unwrap_or(id.as_str());
        if !effects.iter().any(|(existing, _)| existing == id || existing == short) {
            effects.push((short.to_owned(), *color));
        }
    }
    let xp_polytone = colors.xp_bar();
    let env = colors.env;
    pack_palette::PackColors {
        dye_diffuse: std::array::from_fn(|i| {
            let name = DYES[i].0;
            colors.dye(name, "diffuse").or_else(|| {
                let idx = optifine_dye_idx(name)?;
                optifine.dye[idx].or(optifine.collar[idx])
            })
        }),
        dye_text: std::array::from_fn(|i| colors.dye(DYES[i].0, "text")),
        sheep: std::array::from_fn(|i| {
            let name = DYES[i].0;
            colors
                .sheep(name)
                .or_else(|| optifine.sheep[optifine_dye_idx(name)?])
        }),
        redstone: std::array::from_fn(|i| {
            colors
                .redstone(i as u8)
                .or_else(|| optifine_redstone.map(|tbl| tbl[i]))
        }),
        effects,
        entity_shadows: colors.entity_shadows(),
        xp_bar: [xp_polytone[0].or(optifine.text_xpbar), xp_polytone[1]],
        env: Environment {
            powder_snow_fog: env.powder_snow_fog,
            blindness_fog_distance: env.blindness_fog_distance,
            darkness_fog_distance: env.darkness_fog_distance,
            boss_fog_distance: env.boss_fog_distance,
            water_fog_brightening: env.water_fog_brightening,
            water_fog_brightening_time: env.water_fog_brightening_time,
            horizon_height: env.horizon_height,
        },
        fluid_fog: pack_palette::FluidFogs {
            water: fogs.water.map(fluid),
            lava: fogs.lava.map(fluid),
        },
        text_sign: optifine.text_sign,
        text_boss: optifine.text_boss,
        text_codes: optifine.text_codes,
        fog_nether: optifine.fog_nether,
        fog_end: optifine.fog_end,
        sky_end: optifine.sky_end,
        lilypad: optifine.lilypad,
        particle_water: optifine.particle_water,
        particle_portal: optifine.particle_portal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_client_render::pack_palette::{diffuse, redstone, sheep_wool, text};

    #[test]
    fn a_pack_recolours_only_what_it_names() {
        // Dyes no other test draws: the table is process-wide.
        let dir = std::env::temp_dir().join(format!("pack-dyes-{}", std::process::id()));
        let polytone = dir.join("assets/obs/polytone");
        std::fs::create_dir_all(&polytone).unwrap();
        std::fs::write(
            polytone.join("colors.json"),
            r#"{"dye": {"cyan": {"diffuse": "00ff00", "text": "0000ff"}}, "sheep": {"pink": "2040ff"}, "redstone": {"7": "0x123456"}}"#,
        )
        .unwrap();
        let fluids = polytone.join("fluid_modifiers/nested");
        std::fs::create_dir_all(&fluids).unwrap();
        std::fs::write(
            fluids.join("water.json"),
            r#"{"targets":["minecraft:water"],"fog_colormap":"abcdef","fog_radius":0.3}"#,
        )
        .unwrap();
        let colors = read(&ResourceSource::directory(dir.clone()));
        let water = colors.fluid_fog.water.unwrap();
        assert_eq!(water.color, Some(0xabcdef));
        assert_eq!(water.radius, 0.3);
        assert_eq!(colors.fluid_fog.lava, None);
        horizon_client_render::pack_palette::set(&colors);
        let (cyan, pink, purple) = (9, 6, 10);
        assert_eq!(diffuse(cyan), 0x00ff00);
        assert_eq!(text(cyan), 0x0000ff);
        assert_eq!(sheep_wool(pink as u8), 0x2040ff);
        // Wool reads vanilla's dye, not the pack's diffuse: 75% of 0x169C9C.
        assert_eq!(sheep_wool(cyan as u8), 0x107575);
        assert_eq!(diffuse(purple), 0x8932B8);
        assert_eq!(text(purple), 0xA020F0);
        assert_eq!((redstone(7), redstone(15)), (Some(0x123456), None));
        horizon_client_render::pack_palette::set(&Default::default());
        assert_eq!(redstone(7), None);
        assert_eq!(diffuse(cyan), 0x169C9C);
        assert_eq!(sheep_wool(pink as u8), 0xB6687F);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn merges_optifine_color_properties_and_redstone_with_polytone_precedence() {
        let dir = std::env::temp_dir().join(format!("pack-optifine-colors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let optifine = dir.join("assets/minecraft/optifine");
        let colormap = optifine.join("colormap");
        let polytone = dir.join("assets/obs/polytone");
        std::fs::create_dir_all(&colormap).unwrap();
        std::fs::create_dir_all(&polytone).unwrap();
        std::fs::write(
            optifine.join("color.properties"),
            "lilypad=208030\nfog.nether=330707\nsky.end=010203\ntext.xpbar=80ff20\n\
             sheep.pink=112233\ndye.cyan=445566\npotion.speed=778899\ntext.code.4=ff0000\n",
        )
        .unwrap();

        let mut redstone_png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut redstone_png, 16, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let mut px = Vec::with_capacity(16 * 4);
            for i in 0..16u8 {
                px.extend_from_slice(&[i * 10, 0x20, 0x30, 255]);
            }
            writer.write_image_data(&px).unwrap();
        }
        std::fs::write(colormap.join("redstone.png"), redstone_png).unwrap();

        // Polytone overrides sheep.pink and redstone power 3; OptiFine provides everything else.
        std::fs::write(
            polytone.join("colors.json"),
            r#"{"sheep":{"pink":"abcdef"},"redstone":{"3":"0x654321"}}"#,
        )
        .unwrap();

        let colors = read(&ResourceSource::directory(dir.clone()));
        assert_eq!(colors.lilypad, Some(0x208030));
        assert_eq!(colors.fog_nether, Some(0x330707));
        assert_eq!(colors.sky_end, Some(0x010203));
        assert_eq!(colors.xp_bar, [Some(0x80ff20), None]);
        assert_eq!(colors.text_codes[4], Some(0xff0000));
        assert_eq!(colors.sheep[6], Some(0xabcdef)); // Polytone wins
        assert_eq!(colors.dye_diffuse[9], Some(0x445566)); // OptiFine fills
        assert_eq!(colors.redstone[0], Some(0x002030)); // OptiFine redstone.png
        assert_eq!(colors.redstone[3], Some(0x654321)); // Polytone wins power 3
        assert!(colors.effects.contains(&("speed".to_owned(), 0x778899)));

        std::fs::remove_dir_all(&dir).ok();
    }
}
