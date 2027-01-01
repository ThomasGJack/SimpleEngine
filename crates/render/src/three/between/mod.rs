//! Image créée entre deux vraies, en option.
//!
//! La vraie image est dessinée dans une texture ([`Between::target`]) ; [`Between::keep`] garde sa
//! distance et la vitesse de ses objets ; [`Between::create`] calcule l'image du milieu avec elle et
//! celle d'avant. Une image créée n'est jamais comptée dans les images par seconde : la logique et
//! les gestes du joueur n'y sont pour rien.

use glam::Mat4;

use super::pipelines::{self, ComputePipeline, RenderPipeline};
use crate::GpuContext;

const FIELD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    now_to_past: [[f32; 4]; 4],
    past_to_now: [[f32; 4]; 4],
    proj: [f32; 4],
    size: [f32; 4],
    options: [f32; 4],
}

/// Caméra d'une vraie image.
#[derive(Debug, Clone, Copy)]
struct Seen {
    view_proj: Mat4,
    proj: [f32; 2],
}

/// Ce que [`Between::keep`] lit d'une vraie image.
pub(super) struct RealFrame<'a> {
    pub depth: &'a wgpu::TextureView,
    /// Vitesse des objets ; `None` : rien ne bouge de lui-même.
    pub velocity: Option<&'a wgpu::TextureView>,
    /// Taille de `depth`.
    pub size: (u32, u32),
    pub view_proj: Mat4,
    /// Caméra de l'image d'avant, dans le même repère que `view_proj`.
    pub past: Option<Mat4>,
    pub proj: Mat4,
}

struct Images {
    size: (u32, u32),
    colors: [wgpu::TextureView; 2],
}

struct Maps {
    size: (u32, u32),
    fields: [wgpu::TextureView; 2],
    /// Où arrivent les pixels de la dernière image, et de celle d'avant.
    landed: [wgpu::Buffer; 2],
}

struct Pipelines {
    field: ComputePipeline,
    splat: [ComputePipeline; 2],
    between: RenderPipeline,
    copy: RenderPipeline,
}

/// Création d'images.
pub(super) struct Between {
    pipelines: Pipelines,
    params: wgpu::Buffer,
    sampler: wgpu::Sampler,
    black: wgpu::TextureView,
    format: wgpu::TextureFormat,
    images: Option<Images>,
    maps: Option<Maps>,
    /// Vraie image en cours (0 ou 1).
    current: usize,
    seen: [Option<Seen>; 2],
    /// Les deux dernières vraies images se suivent.
    ready: bool,
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Point de l'écran d'une caméra → le même point du décor vu par l'autre, en 64 bits.
fn between_cameras(to: Mat4, from: Mat4) -> [[f32; 4]; 4] {
    if to == from {
        return Mat4::IDENTITY.to_cols_array_2d();
    }
    let m = (to.as_dmat4() * from.as_dmat4().inverse()).as_mat4();
    if m.is_finite() { m } else { Mat4::IDENTITY }.to_cols_array_2d()
}

impl Between {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = shader(device);
        let compute = |entry: &str| {
            pipelines::compute(
                device,
                &wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                },
            )
        };
        let targets = [Some(format.into())];
        let draw = |entry: &str| {
            pipelines::render(device, &full_screen_pipeline(&module, entry, &targets))
        };
        Self {
            pipelines: Pipelines {
                field: compute("cs_field"),
                splat: [compute("cs_splat_now"), compute("cs_splat_past")],
                between: draw("fs_between"),
                copy: draw("fs_copy"),
            },
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.between_params"),
                size: size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_render.between_sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            }),
            black: texture(
                device,
                "se_render.between_still",
                (1, 1),
                FIELD_FORMAT,
                wgpu::TextureUsages::empty(),
            ),
            format,
            images: None,
            maps: None,
            current: 0,
            seen: [None, None],
            ready: false,
        }
    }

    /// Commence une vraie image : où la dessiner.
    pub fn target(&mut self, device: &wgpu::Device, size: (u32, u32)) -> wgpu::TextureView {
        self.current = 1 - self.current;
        self.seen[self.current] = None;
        self.ready = false;
        if self.images.as_ref().is_none_or(|i| i.size != size) {
            self.seen = [None, None];
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
            self.images = Some(Images {
                size,
                colors: ["se_render.real_a", "se_render.real_b"]
                    .map(|label| texture(device, label, size, self.format, usage)),
            });
        }
        // `images` vient d'être rempli.
        self.images
            .as_ref()
            .map_or_else(|| self.black.clone(), |i| i.colors[self.current].clone())
    }

    /// Garde distance et vitesses de la vraie image qui vient d'être dessinée.
    pub fn keep(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &RealFrame<'_>,
    ) {
        let device = &gpu.device;
        let Some(images) = &self.images else {
            return;
        };
        // Vue sans perspective : la carte des distances n'a pas de sens.
        if frame.proj.w_axis.w.abs() > 0.5 {
            return;
        }
        if self.maps.as_ref().is_none_or(|m| m.size != frame.size) {
            self.seen = [None, None];
            let usage = wgpu::TextureUsages::STORAGE_BINDING;
            let places = u64::from(frame.size.0) * u64::from(frame.size.1) * 4;
            self.maps = Some(Maps {
                size: frame.size,
                fields: ["se_render.field_a", "se_render.field_b"]
                    .map(|label| texture(device, label, frame.size, FIELD_FORMAT, usage)),
                landed: ["se_render.landed_now", "se_render.landed_past"].map(|label| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size: places,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                }),
            });
        }
        let Some(maps) = &self.maps else {
            return;
        };
        let now = Seen {
            view_proj: frame.view_proj,
            proj: [frame.proj.z_axis.z, frame.proj.w_axis.z],
        };
        let before = self.seen[1 - self.current].zip(frame.past);
        let (past_proj, past_view) = before.map_or((now.proj, now.view_proj), |(s, v)| (s.proj, v));
        self.seen[self.current] = Some(now);
        self.ready = before.is_some();
        let [w, h] = [frame.size.0 as f32, frame.size.1 as f32];
        let params = Params {
            now_to_past: between_cameras(past_view, now.view_proj),
            past_to_now: between_cameras(now.view_proj, past_view),
            proj: [now.proj[0], now.proj[1], past_proj[0], past_proj[1]],
            size: [w, h, 1.0 / w, 1.0 / h],
            options: [
                if frame.velocity.is_some() { 1.0 } else { 0.0 },
                images.size.0 as f32,
                images.size.1 as f32,
                0.0,
            ],
        };
        gpu.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.between_field"),
            layout: &self.pipelines.field.get_bind_group_layout(0),
            entries: &[
                entry(0, self.params.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(frame.depth)),
                entry(
                    2,
                    wgpu::BindingResource::TextureView(frame.velocity.unwrap_or(&self.black)),
                ),
                entry(
                    3,
                    wgpu::BindingResource::TextureView(&maps.fields[self.current]),
                ),
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.between_field"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipelines.field);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(frame.size.0.div_ceil(8), frame.size.1.div_ceil(8), 1);
    }

    /// Dessine dans `target` l'image du milieu des deux dernières vraies. `false`, et rien n'est
    /// dessiné, si elles ne se suivent pas (première image, changement de plan ou de taille).
    pub fn create(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
    ) -> bool {
        let (Some(images), Some(maps), true) = (&self.images, &self.maps, self.ready) else {
            return false;
        };
        let (now, past) = (self.current, 1 - self.current);
        for (pipeline, field, landed) in [
            (&self.pipelines.splat[0], now, &maps.landed[0]),
            (&self.pipelines.splat[1], past, &maps.landed[1]),
        ] {
            encoder.clear_buffer(landed, 0, None);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.between_splat"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    entry(0, self.params.as_entire_binding()),
                    entry(4, wgpu::BindingResource::TextureView(&maps.fields[field])),
                    entry(5, landed.as_entire_binding()),
                ],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.between_splat"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(maps.size.0.div_ceil(8), maps.size.1.div_ceil(8), 1);
        }
        let pipeline = &self.pipelines.between;
        let shared = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.between_params"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[entry(0, self.params.as_entire_binding())],
        });
        let view = |v| wgpu::BindingResource::TextureView(v);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.between"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                entry(0, wgpu::BindingResource::Sampler(&self.sampler)),
                entry(1, view(&images.colors[past])),
                entry(2, view(&images.colors[now])),
                entry(3, view(&maps.fields[past])),
                entry(4, view(&maps.fields[now])),
                entry(5, maps.landed[0].as_entire_binding()),
                entry(6, maps.landed[1].as_entire_binding()),
            ],
        });
        full_screen(encoder, target, pipeline, &[(0, &shared), (1, &group)]);
        true
    }

    /// Copie la dernière vraie image dans `target`.
    pub fn copy(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
    ) {
        let Some(images) = &self.images else {
            return;
        };
        let pipeline = &self.pipelines.copy;
        let group = screen_group(device, pipeline, &images.colors[self.current]);
        full_screen(encoder, target, pipeline, &[(1, &group)]);
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// Pipeline qui copie une image de même taille vers une cible de format `format`.
pub(crate) fn create_copy(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = shader(device);
    device.create_render_pipeline(&full_screen_pipeline(
        &module,
        "fs_copy",
        &[Some(format.into())],
    ))
}

/// Image que [`create_copy`] copie.
pub(crate) fn screen_group(
    device: &wgpu::Device,
    copy: &wgpu::RenderPipeline,
    image: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.screen_copy"),
        layout: &copy.get_bind_group_layout(1),
        entries: &[entry(2, wgpu::BindingResource::TextureView(image))],
    })
}

fn shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("se_render.between"),
        source: wgpu::ShaderSource::Wgsl(include_str!("between.wgsl").into()),
    })
}

fn full_screen_pipeline<'a>(
    module: &'a wgpu::ShaderModule,
    entry: &'a str,
    targets: &'a [Option<wgpu::ColorTargetState>],
) -> wgpu::RenderPipelineDescriptor<'a> {
    wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_full"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets,
        }),
        multiview_mask: None,
        cache: None,
    }
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

/// Dessine tout l'écran avec `pipeline`.
pub(crate) fn full_screen(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    groups: &[(u32, &wgpu::BindGroup)],
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("se_render.between"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    for (slot, group) in groups {
        pass.set_bind_group(*slot, *group, &[]);
    }
    pass.draw(0..3, 0..1);
}
