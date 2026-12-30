// Copyright (c) 2026 Ludovic Marie and the Horizon contributors.
// SPDX-License-Identifier: MIT
// Adapted from Starling v0.9.0 / Vasysik/horizon-android; see THIRD_PARTY_NOTICES.md and LICENSE.
//! Vanilla sky drawn after solid terrain at the far plane so sky fragment shaders skip
//! sky pixels occluded by terrain. Enabled by default on non-Mali Android Vulkan GPUs (Adreno),
//! and OFF by default on Mali where early sky is faster.

use super::adreno::TerrainModule;

pub(super) fn wanted(info: &wgpu::AdapterInfo) -> bool {
    cfg!(target_os = "android") && info.backend == wgpu::Backend::Vulkan
}

/// Default ON on Adreno/non-Mali Vulkan; default OFF on Mali (per Starling 0.8.1/0.9.0
/// benchmarks where Mali-G57 was 8-11% faster with early sky).
pub(super) fn on_by_default(name: &str) -> bool {
    !name.to_ascii_lowercase().contains("mali")
}

pub(super) struct LateSky {
    pub sky: wgpu::RenderPipeline,
    pub sunrise: wgpu::RenderPipeline,
    pub celestial: wgpu::RenderPipeline,
    pub stars: wgpu::RenderPipeline,
    pub dark_disc: wgpu::RenderPipeline,
}

impl LateSky {
    pub fn new(
        terrain: &TerrainModule<'_>,
        layout: &wgpu::PipelineLayout,
        sunrise: (&[Option<wgpu::VertexBufferLayout<'_>>], wgpu::BlendState),
        celestial: (
            &super::celestial::Celestial,
            &wgpu::PipelineLayout,
            &wgpu::ShaderModule,
            &[Option<wgpu::VertexBufferLayout<'_>>],
        ),
        stars: &super::stars::Stars,
    ) -> Option<Self> {
        let sky = |label, vertex, fragment, buffers, blend| {
            terrain.pipeline(layout, label, vertex, fragment, buffers, None, false, blend)
        };
        Some(Self {
            sky: sky("Late sky", "vs_sky", "fs_sky_base", &[], None)?,
            sunrise: sky(
                "Late sunrise fan",
                "vs_sunrise_depth",
                "fs_sunrise",
                sunrise.0,
                Some(sunrise.1),
            )?,
            celestial: celestial.0.late_pipeline(
                terrain.kept,
                celestial.1,
                celestial.2,
                celestial.3,
                (terrain.format, terrain.linear),
            )?,
            stars: stars.late_pipeline(terrain.kept, terrain.format)?,
            dark_disc: sky(
                "Late dark disc",
                "vs_sky",
                "fs_dark_disc",
                &[],
                Some(wgpu::BlendState::ALPHA_BLENDING),
            )?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mali_defaults_off_and_adreno_defaults_on() {
        assert!(!on_by_default("Mali-G57 MC2"));
        assert!(!on_by_default("ARM Mali-G52 MC2"));
        assert!(on_by_default("Adreno (TM) 710"));
    }
}
