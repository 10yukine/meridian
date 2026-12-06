//! `Wolf.mobInteract` for the owner of a tame wolf (26.4): another collar
//! color dyes the collar and consumes the dye without toggling sit, while a
//! dye matching the current collar color or any other non-food item falls
//! through to toggle sitting.
use super::*;
use horizon_client::chunk::Chunk;
use horizon_client::mobs::Mob;
use horizon_core::position::ChunkPos;
use std::sync::Arc;

const WOLF: u32 = 50;

fn game<'a>(resources: &'a mut Option<std::sync::Arc<crate::game::Resources>>) -> Game<'a> {
    let root = std::path::PathBuf::from(
        std::env::var_os("HORIZON_TEST_RESOURCES")
            .expect("set HORIZON_TEST_RESOURCES to prepared resources"),
    );
    let settings = Settings::default();
    let loaded = load_resources(
        horizon_assets::resource_source::ResourceRoot::directory(root.clone()),
        Vec::new(),
        None,
        &root,
        &settings,
        std::time::Instant::now(),
        false,
        crate::game::execution_role::ExecutionRole::IntegratedServer,
        &Progress::new(),
        &mut |_, _| unreachable!(),
    )
    .unwrap();
    let mut options = Options::parse(std::iter::empty()).unwrap().unwrap();
    options.resources = root.clone();
    options.execution_role = crate::game::execution_role::ExecutionRole::IntegratedServer;
    let res = resources.insert(loaded.resources);
    let mut game = Game::new(
        res,
        loaded.pack,
        loaded.gui.unwrap(),
        options,
        settings,
        Audio::silent(&horizon_assets::resource_source::ResourceSource::directory(
            root.clone(),
        )),
        None,
    )
    .unwrap();
    game.build_registries();
    game.set_allow_commands(true);
    game.world
        .chunks
        .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
    game.block_ticks
        .add_empty_chunk(ChunkPos::new(0, 0))
        .unwrap();
    assert!(game.run_command("fill 0 63 0 15 63 15 stone"));
    game.player = Some(PlayerMotion::new(game.motion, Vec3::new(0.5, 64.0, 0.5)).unwrap());
    game.screen = Screen::Playing;
    game.selected = 0;
    game.set_mode_id(0);
    let kind = game.res.mob_types().get("minecraft:wolf").unwrap().clone();
    let mut wolf = Mob::new(WOLF, kind, Vec3::new(0.5, 64.0, 2.0), 0.0);
    horizon_client::mobs::tame::set_tame(&mut wolf, true);
    wolf.extra.owner = Some(game.acting_player_uuid());
    wolf.on_ground = true;
    game.mobs.push(wolf);
    game
}

fn use_on_wolf(game: &mut Game<'_>, item: &str) -> (bool, u8, u32) {
    game.inventory[0] = Some(ItemStack::new(item, 1));
    let target = Some(InteractTarget {
        id: WOLF as i32,
        location: [0.0, 0.5, 0.0],
    });
    game.interact_mob(target).unwrap();
    let wolf = game.mobs.iter().find(|m| m.id == WOLF).unwrap();
    let left = game.inventory[0].as_ref().map_or(0, |s| s.count);
    (wolf.extra.sitting, wolf.extra.color, left)
}

#[test]
#[ignore = "daily"]
fn wolf_collar_dye_uses_different_color_and_falls_through_same_color() {
    let mut resources = None;
    let mut game = game(&mut resources);
    let red = game.mobs[0].extra.color;
    assert_eq!(
        horizon_client::mobs::render::DYE_NAMES[usize::from(red)],
        "red",
        "a tamed wolf's collar starts red"
    );
    // The colour it already has: falls through to sitting and keeps the dye.
    assert_eq!(use_on_wolf(&mut game, "minecraft:red_dye"), (true, red, 1));
    // Another colour dyes the collar and is used up; the wolf keeps sitting.
    let (sitting, color, left) = use_on_wolf(&mut game, "minecraft:blue_dye");
    assert!(sitting);
    assert_eq!(
        horizon_client::mobs::render::DYE_NAMES[usize::from(color)],
        "blue"
    );
    assert_eq!(left, 0);
    // Same collar colour again falls through and makes a sitting wolf stand.
    assert_eq!(use_on_wolf(&mut game, "minecraft:blue_dye"), (false, color, 1));
    // Any other item still makes the owner's wolf sit.
    assert!(use_on_wolf(&mut game, "minecraft:stick").0);
}
