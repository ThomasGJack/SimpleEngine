//! Panneaux d'interface placés dans la scène 3D (phase 144) : écran d'ordinateur, enseigne,
//! nom au-dessus d'un personnage.
//!
//! Un panneau est dessiné par le moteur de sprites dans sa propre texture, refaite seulement
//! quand son contenu change, puis posé sur l'image finale : le texte garde ses couleurs et sa
//! netteté (ni flou, ni exposition), et ce qui passe devant le cache.

use glam::Mat4;

use super::Camera3d;
use crate::{Camera2d, GpuContext, RenderError, Sprite, SpriteRenderer};

/// Taille maximale d'un panneau, en pixels par côté.
pub const MAX_PANEL_SIZE: u32 = 2048;

/// Panneau connu du moteur de rendu (voir [`crate::Renderer3d::update_panel`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PanelId(usize);

/// Un panneau à dessiner dans une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panel3d {
    /// Contenu.
    pub id: PanelId,
    /// Carré unité centré sur l'origine, face vers +Z → monde (l'échelle donne la taille).
    pub transform: Mat4,
    /// Opacité (0 à 1).
    pub opacity: f32,
    /// Scène vue par une autre caméra, affichée derrière le contenu (écran de caméra de recul,
    /// rétroviseur, vidéosurveillance).
    pub feed: Option<PanelFeed>,
}

/// Image d'une caméra montrée dans un panneau. Elle est redessinée [`FEED_RATE`] fois par
/// seconde, comme celle d'une vraie petite caméra, sans les effets qui demandent plusieurs images.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelFeed {
    /// Point de vue, dans le même repère que la caméra de l'image.
    pub camera: Camera3d,
    /// Image retournée de gauche à droite, comme dans un rétroviseur.
    pub mirror: bool,
}

/// Images par seconde d'une caméra montrée dans un panneau.
pub const FEED_RATE: f32 = 20.0;
/// Hauteur maximale de l'image d'une caméra, en pixels.
const FEED_HEIGHT: u32 = 480;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PanelUniform {
    mvp: [[f32; 4]; 4],
    params: [f32; 4],
    /// x : 1 si une caméra est affichée ; y : 1 si son image est retournée.
    feed: [f32; 4],
}

/// Dernière image d'une caméra.
struct FeedImage {
    view: wgpu::TextureView,
    size: (u32, u32),
    /// Secondes depuis qu'elle a été dessinée.
    age: f32,
}

struct Slot {
    size: (u32, u32),
    /// Tous les niveaux du contenu.
    all: wgpu::TextureView,
    feed: Option<FeedImage>,
    levels: Vec<wgpu::TextureView>,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
}

pub(crate) struct PanelRenderer {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
    half_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    half: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    /// Image noire des panneaux sans caméra.
    blank: wgpu::TextureView,
    slots: Vec<Slot>,
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

impl PanelRenderer {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.panels"),
            source: wgpu::ShaderSource::Wgsl(include_str!("panels.wgsl").into()),
        });
        let layout_of = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let layout = layout_of(
            "se_render.panel_layout",
            &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1, true),
                sampler_entry(2),
                texture_entry(3, true),
            ],
        );
        let depth_layout = layout_of("se_render.panel_depth_layout", &[texture_entry(0, false)]);
        let half_layout = layout_of(
            "se_render.panel_half_layout",
            &[texture_entry(0, true), sampler_entry(1)],
        );
        let pipe = |label, groups: &[Option<&wgpu::BindGroupLayout>], (vs, fs), blend| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = pipe(
            "se_render.panel_pipeline",
            &[Some(&layout), Some(&depth_layout)],
            ("vs_panel", "fs_panel"),
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let half = pipe(
            "se_render.panel_half_pipeline",
            &[Some(&half_layout)],
            ("vs_half", "fs_half"),
            None,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.panel_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // Net même vu de biais.
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let blank = feed_texture(device, format, (1, 1));
        Self {
            blank,
            format,
            layout,
            depth_layout,
            half_layout,
            pipeline,
            half,
            sampler,
            slots: Vec::new(),
        }
    }

    fn slot(&self, device: &wgpu::Device, size: (u32, u32)) -> Slot {
        let mips = 32 - size.0.max(size.1).leading_zeros();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.panel"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let levels = (0..mips)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.panel_uniform"),
            size: std::mem::size_of::<PanelUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let all = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = self.group(device, &uniform, &all, &self.blank);
        Slot {
            size,
            all,
            feed: None,
            levels,
            uniform,
            group,
        }
    }

    fn group(
        &self,
        device: &wgpu::Device,
        uniform: &wgpu::Buffer,
        content: &wgpu::TextureView,
        feed: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.panel_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(content),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(feed),
                },
            ],
        })
    }

    /// Image à redessiner pour la caméra du panneau `id`, et sa taille ; `None` si la dernière
    /// est encore assez fraîche. `dt` : secondes depuis l'image précédente, `None` pour une
    /// capture isolée, qui la redessine toujours.
    pub(crate) fn feed_target(
        &mut self,
        device: &wgpu::Device,
        id: PanelId,
        dt: Option<f32>,
    ) -> Option<(wgpu::TextureView, (u32, u32))> {
        let slot = self.slots.get(id.0)?;
        let height = slot.size.1.clamp(1, FEED_HEIGHT);
        let width = (u64::from(slot.size.0) * u64::from(height) / u64::from(slot.size.1.max(1)))
            .clamp(1, u64::from(MAX_PANEL_SIZE)) as u32;
        let size = (width, height);
        if slot.feed.as_ref().is_none_or(|f| f.size != size) {
            let view = feed_texture(device, self.format, size);
            let group = self.group(device, &slot.uniform, &slot.all, &view);
            let slot = self.slots.get_mut(id.0)?;
            slot.group = group;
            slot.feed = Some(FeedImage {
                view,
                size,
                age: f32::INFINITY,
            });
        }
        let feed = self.slots.get_mut(id.0)?.feed.as_mut()?;
        feed.age += dt.unwrap_or(f32::INFINITY);
        // Une marge : à 60 images par seconde, une image sur trois exactement.
        if feed.age < 1.0 / FEED_RATE - 0.002 {
            return None;
        }
        feed.age = 0.0;
        Some((feed.view.clone(), size))
    }

    /// Redessine le contenu d'un panneau (nouveau si `id` est absent) dans son propre lot de
    /// commandes : le moteur de sprites réécrit ses tampons à chaque dessin.
    pub(crate) fn update(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut SpriteRenderer,
        id: Option<PanelId>,
        size: (u32, u32),
        (camera, sprites): (&Camera2d, &[Sprite]),
    ) -> Result<PanelId, RenderError> {
        let max = MAX_PANEL_SIZE.min(gpu.max_texture_size());
        let size = (size.0.clamp(1, max), size.1.clamp(1, max));
        let index = id.map_or(self.slots.len(), |id| id.0.min(self.slots.len()));
        if self.slots.get(index).is_none_or(|s| s.size != size) {
            let slot = self.slot(&gpu.device, size);
            match self.slots.get_mut(index) {
                Some(old) => *old = slot,
                None => self.slots.push(slot),
            }
        }
        let Some(slot) = self.slots.get(index) else {
            return Ok(PanelId(index));
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.panel_encoder"),
            });
        let clear = std::mem::replace(&mut renderer.clear_color, [0.0; 4]);
        let drawn = match slot.levels.first() {
            Some(first) => renderer.draw(gpu, &mut encoder, first, size, camera, sprites),
            None => Ok(()),
        };
        renderer.clear_color = clear;
        drawn?;
        for pair in slot.levels.windows(2) {
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.panel_half_group"),
                layout: &self.half_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&pair[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = begin(
                &mut encoder,
                &pair[1],
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            pass.set_pipeline(&self.half);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        Ok(PanelId(index))
    }

    /// Pose les panneaux sur l'image finale, du plus loin au plus proche.
    pub(crate) fn draw(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        (camera, aspect): (&Camera3d, f32),
        panels: &[Panel3d],
    ) {
        let (view, proj) = (camera.view(), camera.projection(aspect));
        let mut order: Vec<&Panel3d> = panels.iter().filter(|p| p.opacity > 0.0).collect();
        if order.is_empty() {
            return;
        }
        let far = |p: &Panel3d| {
            p.transform
                .w_axis
                .truncate()
                .distance_squared(camera.position)
        };
        order.sort_by(|a, b| far(b).total_cmp(&far(a)));
        let depth_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.panel_depth_group"),
            layout: &self.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        });
        let p = proj.to_cols_array_2d();
        let ortho = p[2][3].abs() < 0.5;
        let mut pass = begin(encoder, target, wgpu::LoadOp::Load);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &depth_group, &[]);
        for panel in order {
            let Some(slot) = self.slots.get(panel.id.0) else {
                continue;
            };
            let uniform = PanelUniform {
                mvp: (proj * view * panel.transform).to_cols_array_2d(),
                params: [
                    p[2][2],
                    p[3][2],
                    panel.opacity.min(1.0),
                    if ortho { 1.0 } else { 0.0 },
                ],
                feed: match (panel.feed, &slot.feed) {
                    (Some(feed), Some(_)) => [1.0, if feed.mirror { 1.0 } else { 0.0 }, 0.0, 0.0],
                    _ => [0.0; 4],
                },
            };
            gpu.queue
                .write_buffer(&slot.uniform, 0, bytemuck::bytes_of(&uniform));
            pass.set_bind_group(0, &slot.group, &[]);
            pass.draw(0..6, 0..1);
        }
    }
}

fn feed_texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    size: (u32, u32),
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.panel_feed"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("se_render.panel_pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}
