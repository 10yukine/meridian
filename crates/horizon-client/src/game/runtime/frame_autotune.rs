//! What the settings' automatic modes decide from each rendered frame: GPU Culling's Auto
//! (`autotune`) and Dynamic Resolution (`dynamic_resolution`).

use horizon_client::autotune::GpuCullingAuto;
use horizon_client::dynamic_resolution::{DynamicResolution, Pace};
use horizon_client::gfx::Renderer;
use horizon_client::graphics::{GpuCullingMode, Graphics};
use horizon_client::perf_overlay::FrameGraph;
use horizon_client_render::phone_defaults::{RamClass, auto_shader_scale, light_shader_pack};

/// Pure mobile Auto resolution scale cap for a classic `shaders/` pack, or `None` when
/// unconstrained (no classic pack, saved pack options exist, or pack is marked light).
/// Adapted from Starling v0.9.0 (`5432370d5736`), Copyright (c) 2026 Ludovic Marie and the Horizon contributors, MIT.
pub(super) fn shader_scale_cap(
    pack_name: &str,
    iris_pack_active: bool,
    auto_active: bool,
    ram: RamClass,
) -> Option<u32> {
    (iris_pack_active && auto_active && !light_shader_pack(pack_name))
        .then(|| auto_shader_scale(ram))
}

/// One rendered frame of `r`, its CPU and whole time in milliseconds. `settled`: the player is
/// in a world that has loaded, the only frames either mode counts (a chunk load's slow frames
/// would read as a slow scene).
pub(super) fn observe(
    g: &Graphics,
    settled: bool,
    cap: Option<u32>,
    (culling, dynamic): (&mut GpuCullingAuto, &mut DynamicResolution),
    graph: &mut FrameGraph,
    r: &mut Renderer,
    (cpu_ms, frame_ms): (f32, f32),
) {
    let floor = cap.map_or(g.resolution_scale, |c| g.resolution_scale.min(c));
    // The performance overlay names the scale while it moves on its own.
    graph.dynamic_scale = g
        .dynamic_resolution
        .then(|| cap.map_or(dynamic.scale(floor), |c| dynamic.scale(floor).min(c)));
    if !settled {
        return;
    }
    let gpu_ms = r.gpu_times.last().copied();
    // GPU Culling's Auto, only where it can be switched.
    if g.gpu_culling == GpuCullingMode::Auto
        && horizon_client::graphics::gpu_culling_offer()
            .reason()
            .is_none()
        && let Some(on) = culling.observe(cpu_ms, gpu_ms, frame_ms)
    {
        log::info!(
            "Horizon: GPU Culling Auto turns it {} ({})",
            if on { "on" } else { "off" },
            culling.state()
        );
        if r.set_gpu_culling(on).is_err() {
            culling.reset();
        }
    }
    // Dynamic Resolution: gentle while a shader pack runs (its history starts over at each
    // change), quick for Horizon's own renderer.
    if g.dynamic_resolution {
        let pace = if r.shader_pack_kind().is_some() {
            Pace::Gentle
        } else {
            Pace::Quick
        };
        if let Some(scale) = dynamic.observe(gpu_ms, frame_ms, floor, g.target_fps, pace) {
            let scale = cap.map_or(scale, |c| scale.min(c));
            // Debug only: it changes as often as the scene does, which would flood the log.
            log::debug!("Horizon: Dynamic Resolution sets the world to {scale}%");
            apply_world_post(r, g, scale);
        }
    }
}

/// The world's resolution scale in percent: Dynamic Resolution's where it is on, else the
/// setting's, capped by `cap` when mobile Auto shader scaling applies.
pub(super) fn world_scale(
    g: &Graphics,
    dynamic: &DynamicResolution,
    cap: Option<u32>,
) -> u32 {
    let floor = cap.map_or(g.resolution_scale, |c| g.resolution_scale.min(c));
    let scale = if g.dynamic_resolution {
        dynamic.scale(floor)
    } else {
        floor
    };
    cap.map_or(scale, |c| scale.min(c))
}

/// The world's post-processing settings, at the resolution scale `scale` (percent).
pub(super) fn apply_world_post(r: &mut Renderer, g: &Graphics, scale: u32) {
    r.set_world_post(
        scale as f32 / 100.0,
        g.fxaa,
        g.taa,
        g.upscaling.ratio(),
        g.upscaling_sharpness as f32 / 100.0,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_scale_cap_respects_ram_light_packs_and_manual_override() {
        let mut g = Graphics {
            shader_pack: "Complementary.zip".into(),
            resolution_scale: 75,
            ..Graphics::default()
        };
        assert_eq!(shader_scale_cap(&g.shader_pack, true, true, RamClass::Low), Some(30));
        assert_eq!(shader_scale_cap(&g.shader_pack, true, true, RamClass::Mid), Some(40));
        assert_eq!(shader_scale_cap(&g.shader_pack, true, true, RamClass::High), Some(50));
        assert_eq!(shader_scale_cap(&g.shader_pack, false, true, RamClass::Mid), None);
        assert_eq!(shader_scale_cap(&g.shader_pack, true, false, RamClass::Mid), None);

        g.shader_pack = "MakeUp-UltraFast.zip".into();
        assert_eq!(shader_scale_cap(&g.shader_pack, true, true, RamClass::Mid), None);

        g.shader_pack = "BSL.zip".into();
        let cap = shader_scale_cap(&g.shader_pack, true, true, RamClass::Mid);
        let dyn_res = DynamicResolution::new();
        assert_eq!(world_scale(&g, &dyn_res, cap), 40);
        g.dynamic_resolution = true;
        assert_eq!(world_scale(&g, &dyn_res, cap), 40);
        g.resolution_scale = 25;
        assert_eq!(world_scale(&g, &dyn_res, cap), 25);
        assert_eq!(world_scale(&g, &dyn_res, None), 25);
    }
}
