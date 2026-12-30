//! The night sky's stars, built once into a static vertex buffer as
//! `SkyRenderer.buildStars` does, and drawn each frame with one small uniform
//! (the sky's rotation and the star brightness) instead of being regenerated
//! and uploaded every frame.
use glam::{Mat4, Vec3};
use horizon_core::random::RandomSource;
use mod_api::{__private::listened, HookId, StarMeshEdit};
use wgpu::util::DeviceExt;

/// `SkyRenderer.buildStars` with its fixed seed: up to 1500 quads on a
/// sphere of radius 100, each turned to face the centre and spun about its
/// own axis, as triangles (two per quad).
pub(super) fn star_triangles() -> Vec<[f32; 3]> {
    let mut random = horizon_core::random::LegacyRandom::new(10842);
    let mut out = Vec::with_capacity(1500 * 6);
    for _ in 0..1500 {
        let x = random.next_float() * 2.0 - 1.0;
        let y = random.next_float() * 2.0 - 1.0;
        let z = random.next_float() * 2.0 - 1.0;
        let size = 0.15 + random.next_float() * 0.1;
        let l = x * x + y * y + z * z;
        if l <= 0.010_000_001 || l >= 1.0 {
            continue;
        }
        let center = Vec3::new(x, y, z).normalize() * 100.0;
        let z_rot = (random.next_double() * std::f64::consts::TAU) as f32;
        // Matrix3f.rotateTowards(-center, up).rotateZ(-zRot).
        let forward = -center.normalize();
        let right = Vec3::Y.cross(forward).normalize_or(Vec3::X);
        let up = forward.cross(right);
        let (s, c) = (-z_rot).sin_cos();
        let (r2, u2) = (right * c + up * s, up * c - right * s);
        let corner = |a: f32, b: f32| (center + r2 * a + u2 * b).to_array();
        let quad = [
            corner(size, -size),
            corner(size, size),
            corner(-size, size),
            corner(-size, -size),
        ];
        out.extend([quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]);
    }
    out
}

/// Native build hook, after the stock geometry and before its one upload.
#[inline(never)]
pub fn native_build_stars(mesh: &mut StarMeshEdit<'_>) {
    mod_api::dispatch_build_stars(mesh);
}

/// Native bridge for the renderer's visible star draw, shared with `core/stars`.
#[inline(never)]
pub fn native_render_stars(
    angle_degrees: f32,
    brightness: f32,
    sky_from_stars: [[f32; 4]; 4],
    cancel: &mut bool,
) {
    mod_api::dispatch_render_stars(angle_degrees, brightness, sky_from_stars, cancel);
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    clip_from_sky: [[f32; 4]; 4],
    color: [f32; 4],
    hdr_settings: [f32; 4],
    hdr_light: [f32; 4],
}

pub(super) struct Stars {
    pipeline: wgpu::RenderPipeline,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    linear: bool,
    pipeline_after_solid: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    vertices: Option<wgpu::Buffer>,
    count: u32,
    needs_mesh: bool,
    use_after_solid: bool,
}

impl Stars {
    fn with_pipeline_descriptor<R>(
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        linear: bool,
        label: &str,
        entry_point: &str,
        depth_compare: wgpu::CompareFunction,
        build: impl FnOnce(&wgpu::RenderPipelineDescriptor<'_>) -> R,
    ) -> R {
        let attributes = wgpu::vertex_attr_array![0 => Float32x3];
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attributes,
        })];
        let constants = super::linear_blend::frame_constants(format, linear);
        let targets = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let descriptor = wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(depth_compare),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_stars"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    ..Default::default()
                },
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        };
        build(&descriptor)
    }

    /// The stars onto a frame of `format`, holding linear light when `linear`.
    pub(super) fn new(
        device: &wgpu::Device,
        (format, linear): (wgpu::TextureFormat, bool),
    ) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Stars rotation and brightness"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Stars bindings"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Stars resources"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Stars shader"),
            source: wgpu::ShaderSource::Wgsl(
                (super::wgsl_prefix::HDR_LIGHT.to_owned() + include_str!("stars.wgsl")).into(),
            ),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Stars layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = Self::with_pipeline_descriptor(
            &pipeline_layout,
            &shader,
            format,
            linear,
            "Stars",
            "vs_stars",
            wgpu::CompareFunction::Always,
            |descriptor| device.create_render_pipeline(descriptor),
        );
        let pipeline_after_solid = Self::with_pipeline_descriptor(
            &pipeline_layout,
            &shader,
            format,
            linear,
            "Stars (after solid)",
            "vs_stars",
            wgpu::CompareFunction::Equal,
            |descriptor| device.create_render_pipeline(descriptor),
        );
        Self {
            pipeline,
            shader,
            pipeline_layout,
            linear,
            pipeline_after_solid,
            group,
            uniform,
            vertices: None,
            count: 0,
            needs_mesh: true,
            use_after_solid: false,
        }
    }

    /// The stars at the far plane, for the sky drawn after solid terrain (`late_sky`). None
    /// where the device refuses it.
    pub(super) fn late_pipeline(
        &self,
        kept: &super::reuse::On<'_>,
        format: wgpu::TextureFormat,
    ) -> Option<wgpu::RenderPipeline> {
        Self::with_pipeline_descriptor(
            &self.pipeline_layout,
            &self.shader,
            format,
            self.linear,
            "Late stars",
            "vs_stars_late",
            wgpu::CompareFunction::GreaterEqual,
            |descriptor| kept.try_create_render_pipeline(descriptor),
        )
    }

    fn build_mesh(&mut self, device: &wgpu::Device) {
        let mut triangles = star_triangles();
        if listened(HookId::BuildStars) {
            native_build_stars(&mut StarMeshEdit::new(&mut triangles));
        }
        if !triangles.is_empty() {
            self.vertices = Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Stars vertex buffer"),
                    contents: bytemuck::cast_slice(&triangles),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
            );
        }
        self.count = triangles.len() as u32;
        self.needs_mesh = false;
    }

    /// This frame's sky rotation (camera-relative world from star space,
    /// times the view projection) and star brightness. When `pin_to_far` is
    /// true, pins clip depth to reversed-Z `z = 0.0` and selects the
    /// depth-equal pipeline for [`Self::draw`].
    pub(super) fn prepare(
        &mut self,
        uploads: &mut super::upload::Uploads,
        encoder: &mut wgpu::CommandEncoder,
        clip_from_sky: Mat4,
        brightness: f32,
        globals: &super::Globals,
        pin_to_far: bool,
    ) {
        self.use_after_solid = pin_to_far;
        let b = brightness.clamp(0.0, 1.0);
        let clip_from_sky = if pin_to_far {
            super::zero_z_row(clip_from_sky)
        } else {
            clip_from_sky.to_cols_array_2d()
        };
        let uniform = Uniform {
            clip_from_sky,
            color: [b; 4],
            hdr_settings: globals.hdr_settings,
            hdr_light: globals.hdr_light,
        };
        uploads.buffer(encoder, &self.uniform, 0, bytemuck::bytes_of(&uniform));
    }

    /// Once the renderer really reaches the star stage, run the build with client setup
    /// complete. Loading renderers never need star geometry. Both pipelines use this same mesh.
    pub(super) fn draw_stage(
        &mut self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass<'_>,
        core: Option<&super::core_sky::CoreSky>,
        sky_from_stars: impl FnOnce() -> Mat4,
        angle_degrees: f32,
        brightness: f32,
    ) -> bool {
        self.draw_stage_with(
            device,
            pass,
            core,
            None,
            sky_from_stars,
            angle_degrees,
            brightness,
        )
    }

    /// `draw_stage`, drawing through `pipeline` where one is given and no core sky draws them
    /// (the late sky's far-plane stars, `late_sky`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_stage_with(
        &mut self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass<'_>,
        core: Option<&super::core_sky::CoreSky>,
        pipeline: Option<&wgpu::RenderPipeline>,
        sky_from_stars: impl FnOnce() -> Mat4,
        angle_degrees: f32,
        brightness: f32,
    ) -> bool {
        if self.needs_mesh {
            self.build_mesh(device);
        }
        let Some(vertices) = &self.vertices else {
            return false;
        };
        if listened(HookId::RenderStars) {
            let mut cancel = false;
            native_render_stars(
                angle_degrees,
                brightness.clamp(0.0, 1.0),
                sky_from_stars().to_cols_array_2d(),
                &mut cancel,
            );
            if cancel {
                return false;
            }
        }
        match core {
            Some(core) => core.draw_stars(pass, vertices, self.count),
            None => match pipeline {
                Some(pipeline) => self.draw_through(pass, pipeline),
                None => self.draw(pass),
            },
        }
        true
    }

    #[horizon_mod_api_macros::replaceable]
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_through(
            pass,
            if self.use_after_solid {
                &self.pipeline_after_solid
            } else {
                &self.pipeline
            },
        );
    }

    /// `draw` with `pipeline`: the late sky's far-plane stars (`late_sky`).
    pub(super) fn draw_through(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
    ) {
        let Some(vertices) = &self.vertices else {
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.draw(0..self.count, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_lie_on_the_sky_sphere_as_whole_quads() {
        let triangles = star_triangles();
        // About 52% of the cube's random points fall inside the unit ball.
        assert!((700 * 6..1500 * 6).contains(&triangles.len()));
        assert_eq!(triangles.len() % 6, 0);
        for p in &triangles {
            let r = Vec3::from_array(*p).length();
            assert!((99.9..100.1).contains(&r), "{r}");
        }
        assert_eq!(triangles, star_triangles());
    }
}
