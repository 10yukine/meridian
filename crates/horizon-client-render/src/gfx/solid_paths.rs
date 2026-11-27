// Copyright (c) 2026 Ludovic Marie and the Horizon contributors.
// SPDX-License-Identifier: MIT
// Adapted from Starling v0.9.0 / Vasysik/horizon-android; see THIRD_PARTY_NOTICES.md and LICENSE.
//! Solid terrain through cheaper shaders on Adreno's Vulkan (and single-pass settled cutouts on
//! Mali Vulkan) in frames whose instances prove they draw the same pixels.

use super::adreno::TerrainModule;

/// One solid pass's pipeline for both kinds of section draw.
pub(super) struct Pass {
    sections: wgpu::RenderPipeline,
    /// None without flat draws.
    flat: Option<wgpu::RenderPipeline>,
}

struct Source<'a, 'b> {
    layouts: (&'a wgpu::PipelineLayout, Option<&'a wgpu::PipelineLayout>),
    buffers: (
        &'a [Option<wgpu::VertexBufferLayout<'b>>],
        &'a [Option<wgpu::VertexBufferLayout<'b>>],
    ),
    vertex: (&'static str, &'static str),
}

impl Pass {
    fn new(
        terrain: &TerrainModule<'_>,
        source: &Source<'_, '_>,
        (label, flat_label): (&str, &str),
        part: &str,
        fragment: &str,
    ) -> Option<Self> {
        let back = Some(wgpu::Face::Back);
        let (vertex, flat_vertex) = source.vertex;
        let (buffers, flat_buffers) = source.buffers;
        let sections = terrain.pipeline(
            source.layouts.0,
            label,
            &format!("{vertex}_{part}"),
            fragment,
            buffers,
            back,
            true,
            None,
        )?;
        let flat = match source.layouts.1 {
            Some(layout) => Some(terrain.pipeline(
                layout,
                flat_label,
                &format!("{flat_vertex}_{part}"),
                fragment,
                flat_buffers,
                back,
                true,
                None,
            )?),
            None => None,
        };
        Some(Self { sections, flat })
    }

    fn get(&self, flat: bool) -> Option<&wgpu::RenderPipeline> {
        if flat {
            self.flat.as_ref()
        } else {
            Some(&self.sections)
        }
    }
}

/// What a frame's solid passes draw through in place of the usual pipelines.
#[derive(Clone, Copy, Default)]
pub(super) struct FramePasses<'a> {
    opaque: Option<&'a Pass>,
    cutout: Option<&'a Pass>,
}

impl FramePasses<'_> {
    pub fn opaque(&self, flat: bool) -> Option<&wgpu::RenderPipeline> {
        self.opaque.and_then(|pass| pass.get(flat))
    }

    pub fn cutout(&self, flat: bool) -> Option<&wgpu::RenderPipeline> {
        self.cutout.and_then(|pass| pass.get(flat))
    }
}

pub(super) struct SolidPaths {
    static_cutout: Pass,
    pub static_cutout_on: bool,
    settled: Option<[Pass; 2]>,
    pub settled_on: bool,
}

impl SolidPaths {
    pub fn new(
        terrain: &TerrainModule<'_>,
        cutout_fragment: &str,
        bindings: &wgpu::BindGroupLayout,
        layout: &wgpu::PipelineLayout,
        flat_bindings: Option<&wgpu::BindGroupLayout>,
        buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
        pulled: bool,
    ) -> Option<Self> {
        let flat_layout = flat_bindings.map(|flat| {
            terrain
                .kept
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Flat terrain layout"),
                    bind_group_layouts: &[Some(bindings), Some(flat)],
                    ..Default::default()
                })
        });
        let origins = [None, buffers.get(1).cloned().flatten()];
        let source = match &flat_layout {
            Some(pages) if pulled => Source {
                layouts: (pages, Some(pages)),
                buffers: (&origins, &[]),
                vertex: ("vs_section", "vs_section_flat"),
            },
            _ => Source {
                layouts: (layout, flat_layout.as_ref()),
                buffers: (buffers, &buffers[..1]),
                vertex: ("vs_terrain", "vs_terrain_flat"),
            },
        };
        let constants: Vec<_> = terrain
            .constants
            .iter()
            .copied()
            .chain([("SETTLED_TERRAIN", 1.0)])
            .collect();
        let settled_module = TerrainModule {
            constants: &constants,
            ..*terrain
        };
        let settled_opaque = Pass::new(
            &settled_module,
            &source,
            ("Settled terrain opaque", "Settled terrain opaque (flat)"),
            "opaque",
            "fs_opaque",
        );
        let settled_cutout = Pass::new(
            &settled_module,
            &source,
            ("Settled terrain cutout", "Settled terrain cutout (flat)"),
            "cutout",
            cutout_fragment,
        );
        Some(Self {
            settled: settled_opaque.zip(settled_cutout).map(<[Pass; 2]>::from),
            settled_on: true,
            static_cutout: Pass::new(
                terrain,
                &source,
                (
                    "Terrain cutout without fades",
                    "Terrain cutout without fades (flat)",
                ),
                "cutout",
                cutout_fragment,
            )?,
            static_cutout_on: true,
        })
    }

    pub fn for_frame(&self, origins: &[[f32; 4]], filtering: u32) -> FramePasses<'_> {
        if !self.static_cutout_on || !origins.iter().all(|origin| unfaded(origin[3])) {
            return FramePasses::default();
        }
        let settled = self
            .settled
            .as_ref()
            .filter(|_| self.settled_on && can_use_settled(origins, filtering));
        match settled {
            Some([opaque, cutout]) => FramePasses {
                opaque: Some(opaque),
                cutout: Some(cutout),
            },
            None => FramePasses {
                opaque: None,
                cutout: Some(&self.static_cutout),
            },
        }
    }
}

/// `Options.textureFiltering`'s RGSS, which settled terrain doesn't take.
const RGSS: u32 = 1;

fn unfaded(w: f32) -> bool {
    w >= 0.0
}

fn settled(w: f32) -> bool {
    w == 1.0 / crate::mesher::UV_STEPS
}

pub(super) fn can_use_settled(origins: &[[f32; 4]], filtering: u32) -> bool {
    filtering != RGSS && origins.iter().all(|origin| settled(origin[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_gate_rejects_rgss_and_fading_instances() {
        let step = 1.0 / crate::mesher::UV_STEPS;
        assert!(can_use_settled(&[[0.0, 0.0, 0.0, step]], 0));
        assert!(!can_use_settled(&[[0.0, 0.0, 0.0, step]], RGSS));
        assert!(!can_use_settled(&[[0.0, 0.0, 0.0, -1.0]], 0));
        assert!(!can_use_settled(&[[0.0, 0.0, 0.0, step * 0.5]], 0));
    }
}
