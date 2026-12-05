//! Custom lightmaps: world-dimension (`0` Overworld, `-1` Nether, `1` End) 16×16 lightmap
//! tables provided by pack formats ([`crate::pack_hooks`]). Without a pack override, the engine
//! computes vanilla's lightmap.

use crate::resource_source::ResourceSource;
use std::sync::Arc;

/// Frame lighting parameters passed to [`CustomLightmap::sample`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightmapFrameParams {
    pub sky_factor: f32,
    pub thunder_flash: f32,
    pub torch_flicker: f32,
    pub night_vision: f32,
    pub gamma: f32,
    pub darkness: f32,
    pub boss_darken: f32,
}

/// Pack-supplied custom lightmap evaluator, indexed by dimension (`0` Overworld, `-1` Nether, `1` End).
pub trait CustomLightmap: Send + Sync {
    /// Whether this pack defines a custom lightmap for `world`.
    fn has(&self, world: i32) -> bool;

    /// Evaluates the 16×16 `(sky, block)` RGBA8 lightmap table for `world`, or `None` if vanilla's
    /// calculation should be used.
    fn sample(&self, world: i32, params: &LightmapFrameParams) -> Option<[u8; 16 * 16 * 4]>;
}

/// Loads custom lightmaps from the overlay at `root` through the installed pack formats.
pub fn load(root: &ResourceSource) -> Option<Arc<dyn CustomLightmap>> {
    crate::pack_hooks::formats().custom_lightmap(root)
}
