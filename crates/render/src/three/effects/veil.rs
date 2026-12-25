//! Voiles : les bouffées de fumée, de poussière et d'embruns réunies dans une couche à
//! demi-définition, puis posées sur l'image d'un seul coup.
//!
//! Un dérapage soulève un millier de bouffées presque transparentes. Une par une, elles
//! coûtaient des dizaines de couches par pixel et débordaient des listes de Vitrail.

use wgpu::BlendFactor::{One, OneMinusSrcAlpha, Zero};

use super::{depth_binding, effect_pipeline, layout_entry, uniform};
use crate::three::pipelines::RenderPipeline;
use crate::three::post::HDR_FORMAT;

const LAYER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Couche d'une taille d'image.
struct Layer {
    size: (u32, u32),
    accum: wgpu::TextureView,
    depth: wgpu::TextureView,
}

/// Couche des voiles et pipelines qui la remplissent et la posent.
pub(super) struct Veil {
    /// Dessine les bouffées dans la couche.
    pub(super) fill: RenderPipeline,
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    cover_layout: wgpu::PipelineLayout,
    oit: RenderPipeline,
    /// Pose directe, par nombre d'échantillons.
    cover: Vec<(u32, RenderPipeline)>,
    layer: Option<Layer>,
    group: Option<wgpu::BindGroup>,
}

pub(super) fn source() -> String {
    format!(
        "{}\n{}\n{}",
        super::PARTICLES_COMMON,
        include_str!("../vitrail/oit.wgsl"),
        include_str!("veil.wgsl")
    )
}

impl Veil {
    pub(super) fn new(
        device: &wgpu::Device,
        draw: (&wgpu::ShaderModule, &wgpu::PipelineLayout),
        glass_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let add = wgpu::BlendComponent {
            src_factor: One,
            dst_factor: One,
            operation: wgpu::BlendOperation::Add,
        };
        let through = wgpu::BlendComponent {
            src_factor: Zero,
            dst_factor: OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let target = |alpha| {
            Some(wgpu::ColorTargetState {
                format: LAYER_FORMAT,
                blend: Some(wgpu::BlendState { color: add, alpha }),
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let fill = crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.veil_fill"),
                layout: Some(draw.1),
                vertex: wgpu::VertexState {
                    module: draw.0,
                    entry_point: Some("vs_particle"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: draw.0,
                    entry_point: Some("fs_veil"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[target(add), target(through)],
                }),
                multiview_mask: None,
                cache: None,
            },
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.veil"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.veil_layout"),
            entries: &[
                layout_entry(0, fragment, uniform(false)),
                layout_entry(1, fragment, depth_binding()),
                layout_entry(2, fragment, depth_binding()),
                layout_entry(3, fragment, depth_binding()),
            ],
        });
        let cover_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.veil"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let oit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.veil_oit"),
            bind_group_layouts: &[Some(&layout), None, Some(glass_layout)],
            immediate_size: 0,
        });
        let oit = crate::three::vitrail::oit_pipeline(
            device,
            "se_render.veil_oit",
            &oit_layout,
            (&module, "vs_cover", "fs_cover_oit"),
            None,
        );
        Self {
            fill,
            module,
            layout,
            cover_layout,
            oit,
            cover: Vec::new(),
            layer: None,
            group: None,
        }
    }

    pub(super) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if self.cover.iter().all(|(n, _)| *n != samples) {
            let pipeline = effect_pipeline(
                device,
                ("se_render.veil_cover", &self.cover_layout),
                (&self.module, "vs_cover", "fs_cover"),
                Some(super::read_depth(wgpu::CompareFunction::Always)),
                Some(wgpu::BlendState::ALPHA_BLENDING),
                None,
                HDR_FORMAT,
                Some(samples),
            );
            self.cover.push((samples, pipeline));
        }
    }

    /// Rien à poser sur cette image.
    pub(super) fn clear(&mut self) {
        self.group = None;
    }

    /// Ouvre la passe qui remplit la couche d'une image de `size`.
    pub(super) fn begin<'a>(
        &mut self,
        device: &wgpu::Device,
        encoder: &'a mut wgpu::CommandEncoder,
        size: (u32, u32),
        (camera, depth): (&wgpu::Buffer, &wgpu::TextureView),
    ) -> Option<wgpu::RenderPass<'a>> {
        let half = (size.0.div_ceil(2).max(1), size.1.div_ceil(2).max(1));
        if self.layer.as_ref().is_none_or(|l| l.size != half) {
            let texture = |label| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: half.0,
                            height: half.1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: LAYER_FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default())
            };
            self.layer = Some(Layer {
                size: half,
                accum: texture("se_render.veil_accum"),
                depth: texture("se_render.veil_depth"),
            });
        }
        let layer = self.layer.as_ref()?;
        let view = |binding, v| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(v),
        };
        self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.veil"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                view(1, &layer.accum),
                view(2, &layer.depth),
                view(3, depth),
            ],
        }));
        let attachment = |view, clear| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        // Couche vide : aucune couleur, tout traverse.
        Some(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.veil"),
            color_attachments: &[
                attachment(&layer.accum, wgpu::Color::TRANSPARENT),
                attachment(&layer.depth, wgpu::Color::BLACK),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }))
    }

    /// Pose la couche sur l'image.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, samples: u32) {
        let pipeline = self.cover.iter().find(|(n, _)| *n == samples);
        if let (Some(group), Some((_, pipeline))) = (&self.group, pipeline) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Verse la couche dans Vitrail (groupe 2 déjà posé).
    pub(super) fn draw_oit(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(group) = &self.group {
            pass.set_pipeline(&self.oit);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
