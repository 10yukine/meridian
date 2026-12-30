use std::time::{Duration, Instant};

use crate::hud::{LauncherCrossfadePage as Page, LauncherPageSnapshot};

const DURATION: Duration = Duration::from_millis(150);
const SNAPSHOT_BUDGET: u64 = 24 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default)]
struct History {
    latest: Option<(Page, usize)>,
    source: Option<(usize, Instant)>,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    source: Option<(usize, f64)>,
    write: usize,
    page: Page,
    start: Option<Instant>,
}

impl History {
    fn sample(self, page: Page, now: Instant) -> Sample {
        let source = self.latest.and_then(|(previous, last)| {
            if previous != page {
                Some((last, now, 1.0))
            } else if let Some((slot, since)) = self.source {
                let t = now.saturating_duration_since(since).as_secs_f64() / DURATION.as_secs_f64();
                // The full, opaque outgoing page fades over the full incoming page.
                // Smoothstep keeps both ends quiet without delaying the first change.
                (t < 1.0).then_some((slot, since, 1.0 - t * t * (3.0 - 2.0 * t)))
            } else {
                None
            }
        });
        Sample {
            source: source.map(|(slot, _, alpha)| (slot, alpha)),
            write: source.map_or(self.latest.map_or(0, |(_, slot)| slot), |(slot, _, _)| {
                1 - slot
            }),
            page,
            // A page change starts on its accepted first frame, not while encoding it.
            start: source.and_then(|(_, since, _)| {
                self.latest
                    .filter(|(previous, _)| *previous == page)
                    .map(|_| since)
            }),
        }
    }

    fn accepted(&mut self, frame: Sample, present: Instant) {
        self.latest = Some((frame.page, frame.write));
        self.source = frame
            .source
            .map(|(slot, _)| (slot, frame.start.unwrap_or(present)));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    width: u32,
    surface_height: u32,
    bottom: u32,
    texture: wgpu::TextureFormat,
    view: wgpu::TextureFormat,
}

struct Snapshot {
    texture: wgpu::Texture,
    binding: wgpu::BindGroup,
}

struct Images {
    pipeline: wgpu::RenderPipeline,
    pages: [Snapshot; 2],
}

impl Images {
    fn new(device: &wgpu::Device, key: Key) -> Self {
        use wgpu as w;
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Launcher page crossfade"),
            source: w::ShaderSource::Wgsl(include_str!("launcher_crossfade.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("Launcher page snapshot"),
            entries: &[w::BindGroupLayoutEntry {
                binding: 0,
                visibility: w::ShaderStages::FRAGMENT,
                ty: w::BindingType::Texture {
                    sample_type: w::TextureSampleType::Float { filterable: false },
                    view_dimension: w::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("Launcher page crossfade"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("Launcher page crossfade"),
            layout: Some(&pipeline_layout),
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState {
                    format: key.view,
                    blend: Some(w::BlendState {
                        color: w::BlendComponent {
                            src_factor: w::BlendFactor::Constant,
                            dst_factor: w::BlendFactor::OneMinusConstant,
                            operation: w::BlendOperation::Add,
                        },
                        // Preserve the window alpha mode. Only RGB is crossfaded.
                        alpha: w::BlendComponent {
                            src_factor: w::BlendFactor::Zero,
                            dst_factor: w::BlendFactor::One,
                            operation: w::BlendOperation::Add,
                        },
                    }),
                    write_mask: w::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let same_view = [key.view];
        let view_formats = if key.texture == key.view {
            &[][..]
        } else {
            &same_view[..]
        };
        let pages = std::array::from_fn(|_| {
            let texture = device.create_texture(&w::TextureDescriptor {
                label: Some("Launcher page snapshot"),
                size: extent(key),
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: key.texture,
                usage: w::TextureUsages::COPY_DST | w::TextureUsages::TEXTURE_BINDING,
                view_formats,
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&w::TextureViewDescriptor {
                format: Some(key.view),
                ..Default::default()
            });
            let binding = device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Launcher page snapshot"),
                layout: &layout,
                entries: &[w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(&view),
                }],
            });
            Snapshot { texture, binding }
        });
        Self { pipeline, pages }
    }

    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        key: Key,
        target: &wgpu::Texture,
        view: &wgpu::TextureView,
        frame: Sample,
    ) {
        if let Some((source, alpha)) = frame.source {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Launcher page crossfade"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_scissor_rect(0, 0, key.width, key.bottom);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.pages[source].binding, &[]);
            pass.set_blend_constant(wgpu::Color {
                r: alpha,
                g: alpha,
                b: alpha,
                a: alpha,
            });
            pass.draw(0..3, 0..1);
        }
        // Store the composed page rather than its raw destination. Reversing a
        // transition can then begin with the exact content currently visible.
        encoder.copy_texture_to_texture(
            target.as_image_copy(),
            self.pages[frame.write].texture.as_image_copy(),
            extent(key),
        );
    }
}

fn extent(key: Key) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: key.width,
        height: key.bottom,
        depth_or_array_layers: 1,
    }
}

#[derive(Default)]
pub(super) struct LauncherCrossfade {
    key: Option<Key>,
    images: Option<Images>,
    history: History,
    pending: Option<Sample>,
}

impl LauncherCrossfade {
    pub(super) fn running(&self) -> bool {
        // Request the final clean frame as well, even if the clock passed the deadline.
        self.history.source.is_some()
    }

    pub(super) fn presented(&mut self, now: Instant) {
        if let Some(sample) = self.pending.take() {
            self.history.accepted(sample, now);
        } else {
            self.history = History::default();
        }
    }

    pub(super) fn begin(&mut self) {
        self.pending = None;
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        view: &wgpu::TextureView,
        view_format: wgpu::TextureFormat,
        request: LauncherPageSnapshot,
    ) {
        let format = target.format();
        let key = Key {
            width: target.width(),
            surface_height: target.height(),
            bottom: request.body_bottom,
            texture: format,
            view: view_format,
        };
        let ordinary_sdr = matches!(
            format.remove_srgb_suffix(),
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
        );
        // Do not add swapchain usages or resize buffers just to support decorative motion.
        if !ordinary_sdr
            || format.remove_srgb_suffix() != view_format.remove_srgb_suffix()
            || !target.usage().contains(wgpu::TextureUsages::COPY_SRC)
            || target.sample_count() != 1
            || key.bottom == 0
            || key.bottom >= key.surface_height
            || u64::from(key.width) * u64::from(key.bottom) * 8 > SNAPSHOT_BUDGET
        {
            self.reset();
            return;
        }
        if self.key != Some(key) {
            self.reset();
            self.key = Some(key);
            self.images = super::frame_targets::made(
                device,
                super::frame_targets::Kind::LauncherCrossfade,
                || Images::new(device, key),
            );
        }
        if let Some(images) = &self.images {
            let sample = self.history.sample(request.page, Instant::now());
            images.encode(encoder, key, target, view, sample);
            self.pending = Some(sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_presented_frame_starts_clock_and_reversal_uses_latest_composite() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut h = History::default();
        h.accepted(h.sample(Page::Home, t), t);
        let staged = h.sample(Page::Search, ms(1));
        assert_eq!(staged.source, Some((0, 1.0)));
        // An abandoned frame spends no fade, and doesn't replace the recently shown Home.
        assert_eq!(h.sample(Page::Search, ms(301)).source, staged.source);
        h.accepted(staged, ms(400));
        let halfway = h.sample(Page::Search, ms(475));
        assert_eq!(halfway.source, Some((0, 0.5)));
        h.accepted(halfway, ms(475));
        let reverse = h.sample(Page::Home, ms(485));
        assert_eq!(reverse.source, Some((1, 1.0)));
        assert_eq!(reverse.write, 0);
        h.accepted(reverse, ms(490));
        assert_eq!(h.sample(Page::Home, ms(640)).source, None);
    }

    #[test]
    fn no_previous_page_means_a_clean_destination() {
        for page in [Page::Home, Page::Search] {
            let t = Instant::now();
            let mut h = History::default();
            assert_eq!(h.sample(page, t).source, None);
            h.accepted(h.sample(page, t), t);
            assert_eq!(h.sample(page, t).source, None);
        }
    }
}
