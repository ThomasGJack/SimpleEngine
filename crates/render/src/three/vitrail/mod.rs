//! Phase 75 — Vitrail : transparence indépendante de l'ordre (OIT).
//!
//! Les objets transparents (verre, eau, fumée, feuillage translucide) ne sont plus triés :
//! chacun est dessiné une fois par `fs_oit` (`pbr.wgsl`) dans une passe sans profondeur
//! attachée (la profondeur opaque est relue à la main), puis [`Vitrail`] compose le
//! résultat sur l'image HDR.
//!
//! - **Exact** (préréglages moyen et plus) : chaque fragment est ajouté à la liste chaînée
//!   de son pixel (tampon de têtes + réserve de fragments, compteur atomique). La
//!   composition trie les `max_layers` plus proches et les mélange d'avant en arrière :
//!   l'ordre est juste au pixel près, même quand des objets se traversent.
//! - **Approché** (« weighted blended », préréglage bas, et ce qui dépasse la réserve du
//!   mode exact) : somme pondérée par la distance + produit des transmissions, une seule
//!   passe, mémoire fixe.

use super::post::{Transparency, TransparencyMode};
use crate::GpuContext;
use crate::three::pipelines::RenderPipeline;

/// Format de la somme pondérée (rgb × a × poids, a × poids).
const ACCUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Format du produit des transmissions (rgb : par couleur, a : sans la teinte du verre).
const REVEAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Taille d'un fragment de la liste (3 × u32 : RGB9E5, alpha + profondeur, suivant).
const NODE_BYTES: u64 = 12;

/// État de Vitrail après la dernière image (outil MCP `get_render_settings`, bancs d'essai).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VitrailStats {
    /// Mode utilisé à la dernière image avec des transparents.
    pub mode: TransparencyMode,
    /// Groupes d'instances transparentes dessinés.
    pub transparent_groups: u32,
    /// Fragments que peut garder la réserve du mode exact.
    pub capacity: u32,
    /// Couches gardées par pixel à la composition.
    pub max_layers: u32,
}

impl VitrailStats {
    /// Représentation JSON (journal, MCP).
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode.name(),
            "transparent_groups": self.transparent_groups,
            "capacity": self.capacity,
            "max_layers": self.max_layers,
        })
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    info: [u32; 4],
    extra: [u32; 4],
}

/// Ressources d'une taille d'image.
struct Targets {
    size: (u32, u32),
    capacity: u32,
    accum: wgpu::TextureView,
    reveal: wgpu::TextureView,
    heads: wgpu::Buffer,
    nodes: wgpu::Buffer,
}

/// Transparence sans tri : ressources, pipelines de composition, groupes de l'image.
pub(crate) struct Vitrail {
    glass_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    composite_module: wgpu::ShaderModule,
    composite_pipeline_layout: wgpu::PipelineLayout,
    /// Par nombre d'échantillons : teinte du fond, puis composition.
    composite: Vec<(u32, [RenderPipeline; 2])>,
    params: wgpu::Buffer,
    targets: Option<Targets>,
    /// Groupe 2 des pipelines `fs_oit` et groupe de composition de l'image en cours.
    groups: Option<(wgpu::BindGroup, wgpu::BindGroup)>,
    stats: VitrailStats,
    /// Un verre coloré est affiché : sa teinte demande une passe de plus.
    pub(crate) tinted: bool,
}

fn buffer_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// Liaisons propres aux objets transparents (groupe 2).
pub(crate) fn glass_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
    [
        texture_entry(2),
        buffer_entry(3, false),
        buffer_entry(4, false),
        uniform_entry(5),
    ]
}

impl Vitrail {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let glass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.vitrail_glass_layout"),
            entries: &glass_entries(),
        });
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.vitrail_composite_layout"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                buffer_entry(2, true),
                buffer_entry(3, true),
                uniform_entry(4),
                texture_entry(5),
            ],
        });
        let composite_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.vitrail_composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
        });
        let composite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.vitrail_composite_pipeline_layout"),
                bind_group_layouts: &[Some(&composite_layout)],
                immediate_size: 0,
            });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.vitrail_params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            glass_layout,
            composite_layout,
            composite_module,
            composite_pipeline_layout,
            composite: Vec::new(),
            params,
            targets: None,
            groups: None,
            stats: VitrailStats::default(),
            tinted: false,
        }
    }

    /// Groupe 2 des pipelines transparents (`fs_oit`).
    pub(crate) fn glass_layout(&self) -> &wgpu::BindGroupLayout {
        &self.glass_layout
    }

    /// État de la dernière image avec des transparents.
    pub(crate) fn stats(&self) -> VitrailStats {
        self.stats
    }

    /// Pipeline de composition pour `samples` échantillons MSAA (même attaches que la
    /// passe tardive : HDR + normales, profondeur en lecture).
    pub(crate) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if self.composite.iter().any(|(s, _)| *s == samples) {
            return;
        }
        let premultiplied = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        // Teinte : fond × couleur, alpha gardé ; la normale n'est pas touchée.
        let filtered = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let mut filter_targets =
            super::post::scene_targets(Some(filtered), super::post::SceneWrite::Veil);
        for (k, target) in filter_targets.iter_mut().enumerate() {
            if let Some(t) = target {
                t.blend = Some(filtered);
                if k == 1 {
                    t.blend = None;
                    t.write_mask = wgpu::ColorWrites::empty();
                }
            }
        }
        let veil = super::post::scene_targets(Some(premultiplied), super::post::SceneWrite::Veil);
        let pipelines =
            [("fs_filter", filter_targets), ("fs_composite", veil)].map(|(entry, targets)| {
                crate::three::pipelines::render(
                    device,
                    &wgpu::RenderPipelineDescriptor {
                        label: Some("se_render.vitrail_composite"),
                        layout: Some(&self.composite_pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &self.composite_module,
                            entry_point: Some("vs_full"),
                            compilation_options: wgpu::PipelineCompilationOptions::default(),
                            buffers: &[],
                        },
                        primitive: wgpu::PrimitiveState::default(),
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: super::renderer::DEPTH_FORMAT,
                            depth_write_enabled: Some(false),
                            depth_compare: Some(wgpu::CompareFunction::Always),
                            stencil: wgpu::StencilState::default(),
                            bias: wgpu::DepthBiasState::default(),
                        }),
                        multisample: wgpu::MultisampleState {
                            count: samples,
                            ..Default::default()
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &self.composite_module,
                            entry_point: Some(entry),
                            compilation_options: wgpu::PipelineCompilationOptions::default(),
                            targets: &targets,
                        }),
                        multiview_mask: None,
                        cache: None,
                    },
                )
            });
        self.composite.push((samples, pipelines));
    }

    /// Prépare l'image : (ré)alloue les cibles, vide les listes, écrit les réglages et
    /// crée les groupes. `depth` : profondeur opaque lisible (copie R32Float en MSAA).
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        size: (u32, u32),
        settings: &Transparency,
        depth: &wgpu::TextureView,
        transparent_groups: u32,
    ) {
        let device = &gpu.device;
        let (w, h) = (size.0.max(1), size.1.max(1));
        let pixels = u64::from(w) * u64::from(h);
        let limit = device
            .limits()
            .max_storage_buffer_binding_size
            .min(device.limits().max_buffer_size);
        let wanted = pixels * u64::from(settings.fragments_per_pixel.clamp(1, 16));
        let capacity = wanted.min(limit / NODE_BYTES).min(u64::from(u32::MAX - 1)) as u32;
        let rebuild = self
            .targets
            .as_ref()
            .is_none_or(|t| t.size != (w, h) || t.capacity != capacity);
        if rebuild {
            self.targets = Some(Self::create_targets(device, (w, h), capacity));
        }
        let Some(t) = self.targets.as_ref() else {
            return;
        };
        let exact = settings.mode == TransparencyMode::Exact;
        if exact {
            encoder.clear_buffer(&t.heads, 0, None);
        } else {
            // Seuls les compteurs sont lus en mode approché (aucune liste écrite).
            encoder.clear_buffer(&t.heads, 0, Some(8));
        }
        let params = Params {
            info: [u32::from(exact), w, h, capacity],
            extra: [settings.max_layers.clamp(4, 32), 0, 0, 0],
        };
        gpu.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let glass = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.vitrail_glass_group"),
            layout: &self.glass_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: t.heads.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: t.nodes.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.params.as_entire_binding(),
                },
            ],
        });
        let composite = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.vitrail_composite_group"),
            layout: &self.composite_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&t.accum),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&t.reveal),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: t.heads.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: t.nodes.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
            ],
        });
        self.groups = Some((glass, composite));
        self.stats = VitrailStats {
            mode: settings.mode,
            transparent_groups,
            capacity,
            max_layers: params.extra[0],
        };
    }

    fn create_targets(device: &wgpu::Device, (w, h): (u32, u32), capacity: u32) -> Targets {
        let texture = |label: &str, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let buffer = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(16),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Targets {
            size: (w, h),
            capacity,
            accum: texture("se_render.vitrail_accum", ACCUM_FORMAT),
            reveal: texture("se_render.vitrail_reveal", REVEAL_FORMAT),
            heads: buffer(
                "se_render.vitrail_heads",
                (2 + u64::from(w) * u64::from(h)) * 4,
            ),
            nodes: buffer("se_render.vitrail_nodes", u64::from(capacity) * NODE_BYTES),
        }
    }

    /// Passe d'accumulation des transparents (cibles vidées : somme 0, transmission 1).
    /// `None` si [`Self::prepare`] n'a pas été appelé.
    pub(crate) fn begin_accumulate<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
    ) -> Option<(wgpu::RenderPass<'a>, &'a wgpu::BindGroup)> {
        let t = self.targets.as_ref()?;
        let (glass, _) = self.groups.as_ref()?;
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.vitrail_accumulate"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: &t.accum,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: &t.reveal,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        Some((pass, glass))
    }

    /// Compose les transparents sur l'image (dans la passe tardive).
    pub(crate) fn composite(&self, pass: &mut wgpu::RenderPass<'_>, samples: u32) {
        let Some((_, group)) = self.groups.as_ref() else {
            return;
        };
        let Some((_, [filter, blend])) = self.composite.iter().find(|(s, _)| *s == samples) else {
            return;
        };
        pass.set_bind_group(0, group, &[]);
        if self.tinted {
            pass.set_pipeline(filter);
            pass.draw(0..3, 0..1);
        }
        pass.set_pipeline(blend);
        pass.draw(0..3, 0..1);
    }
}

/// Pipeline qui verse des fragments dans Vitrail (sans profondeur attachée).
pub(crate) fn oit_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (module, vs, fs): (&wgpu::ShaderModule, &str, &str),
    cull_mode: Option<wgpu::Face>,
) -> RenderPipeline {
    super::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(vs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &oit_targets(),
            }),
            multiview_mask: None,
            cache: None,
        },
    )
}

/// Cibles des pipelines transparents `fs_oit` (somme pondérée, transmission).
pub(crate) fn oit_targets() -> [Option<wgpu::ColorTargetState>; 2] {
    let add = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    let multiply = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::OneMinusSrc,
        operation: wgpu::BlendOperation::Add,
    };
    [
        Some(wgpu::ColorTargetState {
            format: ACCUM_FORMAT,
            blend: Some(wgpu::BlendState {
                color: add,
                alpha: add,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(wgpu::ColorTargetState {
            format: REVEAL_FORMAT,
            blend: Some(wgpu::BlendState {
                color: multiply,
                alpha: multiply,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        }),
    ]
}
