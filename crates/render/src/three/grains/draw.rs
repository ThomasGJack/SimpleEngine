//! Dessin des grains, dans la passe de la scène.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Vec2, Vec3};

use super::{Engine, GRAIN, GrainFrame, GrainLaw, GrainMatter, GrainPool, GrainRoom};
use crate::GpuContext;
use crate::three::ModelId;
use crate::three::pipelines::{Job, Later, RenderPipeline};
use crate::three::post::{SceneWrite, scene_targets};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Rayon dessiné, rapporté à celui d'une bille du volume d'un grain : les billes se
/// chevauchent assez pour ne rien laisser voir entre elles.
const COVER: f32 = 1.35;

/// Où sont les grains dans l'image, et ce qu'ils montrent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainView {
    /// Coin de la zone, depuis l'origine de l'image (m).
    pub corner: Vec3,
    /// Modèle dont ils prennent la première matière.
    pub look: ModelId,
    /// Place du coin sur les images de cette matière, en images.
    pub uv: Vec2,
    /// Côté réel d'une image (m).
    pub patch: f32,
    /// Part de la bille dans la normale, de 0 (surface lisse) à 1.
    pub relief: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LookUniform {
    corner: [f32; 4],
    skin: [f32; 4],
    crumble: [f32; 4],
}

struct Seen {
    pool: GrainPool,
    uniform: wgpu::Buffer,
    /// Selon le tampon où sont les grains.
    groups: [wgpu::BindGroup; 2],
    look: ModelId,
}

/// Grains placés par le processeur : un essai enregistré.
struct Still {
    grains: wgpu::Buffer,
    count: u32,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    look: ModelId,
}

/// Grains de toutes les zones, et de quoi les dessiner.
pub(crate) struct GrainRenderer {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    own: wgpu::BindGroupLayout,
    engine: Later<Arc<Engine>>,
    pipelines: Vec<(u32, Later<RenderPipeline>)>,
    pools: BTreeMap<u64, Seen>,
    stills: BTreeMap<u64, Still>,
}

impl GrainRenderer {
    /// `scene` et `material` : dispositions des groupes de la passe PBR.
    pub(crate) fn new(
        device: &wgpu::Device,
        scene: &wgpu::BindGroupLayout,
        material: &wgpu::BindGroupLayout,
    ) -> Self {
        let source = format!(
            "{}\n{}",
            crate::three::renderer::pbr_source(None, false),
            include_str!("draw.wgsl")
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.grains_draw"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let vertex = wgpu::ShaderStages::VERTEX;
        let own = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.grains_draw_layout"),
            entries: &[
                entry(
                    6,
                    vertex,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
                entry(
                    7,
                    vertex | wgpu::ShaderStages::FRAGMENT,
                    wgpu::BufferBindingType::Uniform,
                ),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.grains_draw"),
            bind_group_layouts: &[Some(scene), Some(material), Some(&own)],
            immediate_size: 0,
        });
        let maker = device.clone();
        // Dans le navigateur, wgpu reste sur un seul fil : ses types n'y sont pas `Send`.
        #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
        let engine = Later::new(move || Arc::new(Engine::new(&maker)));
        Self {
            shader,
            layout,
            own,
            engine,
            pipelines: Vec::new(),
            pools: BTreeMap::new(),
            stills: BTreeMap::new(),
        }
    }

    /// Crée au besoin le pipeline pour `samples` échantillons.
    pub(crate) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if self.pipelines.iter().any(|(n, _)| *n == samples) {
            return;
        }
        let (device, layout, shader) = (device.clone(), self.layout.clone(), self.shader.clone());
        let make = move || {
            let options = wgpu::PipelineCompilationOptions::default;
            crate::three::pipelines::render(
                &device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some("se_render.grains_draw"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_grain"),
                        compilation_options: options(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleStrip,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_grain"),
                        compilation_options: options(),
                        targets: &scene_targets(None, SceneWrite::Surface),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        self.pipelines.push((samples, Later::new(make)));
    }

    /// Ajoute à `jobs` les pipelines pas encore créés.
    pub(crate) fn plan(&self, jobs: &mut Vec<Job>) {
        self.engine.plan(jobs);
        for (_, pipeline) in &self.pipelines {
            pipeline.plan(jobs);
        }
    }

    /// Avance la zone `key` d'une image. Faux si elle ne peut pas être calculée, ou pas encore.
    pub(crate) fn advance(
        &mut self,
        gpu: &GpuContext,
        (key, wait): (u64, bool),
        (matter, room): (GrainMatter, GrainRoom),
        view: &GrainView,
        frame: &GrainFrame<'_>,
    ) -> bool {
        if !GrainPool::fits(gpu, &room) || !(wait || self.engine.ready()) {
            return false;
        }
        let same = |s: &Seen| s.pool.matter == matter && s.pool.room == room;
        if !self.pools.get(&key).is_some_and(same) {
            let pool = GrainPool::on(gpu, Arc::clone(self.engine.get()), matter, room);
            let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("grains.look"),
                size: size_of::<LookUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let groups = [0, 1].map(|i: usize| {
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("grains.look"),
                    layout: &self.own,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: pool.grains[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: uniform.as_entire_binding(),
                        },
                    ],
                })
            });
            let seen = Seen {
                pool,
                uniform,
                groups,
                look: view.look,
            };
            self.pools.insert(key, seen);
        }
        let Some(seen) = self.pools.get_mut(&key) else {
            return false;
        };
        seen.look = view.look;
        let ball = (0.75 / std::f32::consts::PI * seen.pool.grain_volume()).cbrt();
        let crumbles = !matches!(matter.law, GrainLaw::Paste { .. });
        let look = LookUniform {
            corner: view.corner.extend(COVER * ball).to_array(),
            skin: [view.uv.x, view.uv.y, view.patch, view.relief],
            crumble: [f32::from(u8::from(crumbles)), 0.0, 0.0, 0.0],
        };
        gpu.queue
            .write_buffer(&seen.uniform, 0, bytemuck::bytes_of(&look));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("grains"),
            });
        seen.pool.advance(gpu, &mut encoder, frame);
        gpu.queue.submit([encoder.finish()]);
        true
    }

    /// Montre des grains déjà placés, de volume `volume` (m³). `None` : les mêmes qu'avant.
    pub(crate) fn place(
        &mut self,
        gpu: &GpuContext,
        key: u64,
        volume: f32,
        view: &GrainView,
        places: Option<&[Vec3]>,
    ) {
        if let Some(places) = places {
            if places.is_empty() {
                self.stills.remove(&key);
                return;
            }
            // La disposition d'un grain calculé : place, le reste à zéro.
            let mut raw = vec![[0.0f32; GRAIN as usize / 4]; places.len()];
            for (row, p) in raw.iter_mut().zip(places) {
                row[..3].copy_from_slice(&p.to_array());
            }
            let bytes: &[u8] = bytemuck::cast_slice(raw.as_flattened());
            let known = self.stills.get_mut(&key);
            match known.filter(|s| s.grains.size() >= bytes.len() as u64) {
                Some(still) => {
                    gpu.queue.write_buffer(&still.grains, 0, bytes);
                    still.count = places.len() as u32;
                }
                None => {
                    let still = self.still(gpu, bytes, places.len() as u32, view.look);
                    self.stills.insert(key, still);
                }
            }
        }
        let Some(still) = self.stills.get_mut(&key) else {
            return;
        };
        still.look = view.look;
        let ball = (0.75 / std::f32::consts::PI * volume).cbrt();
        let look = LookUniform {
            corner: view.corner.extend(COVER * ball).to_array(),
            skin: [view.uv.x, view.uv.y, view.patch, view.relief],
            crumble: [0.0; 4],
        };
        gpu.queue
            .write_buffer(&still.uniform, 0, bytemuck::bytes_of(&look));
    }

    fn still(&self, gpu: &GpuContext, bytes: &[u8], count: u32, look: ModelId) -> Still {
        // Un peu de marge : le nombre de grains visibles change d'une image à l'autre.
        let size = (bytes.len() as u64 * 5 / 4).next_multiple_of(GRAIN);
        let buffer = |label, size, usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let grains = buffer("grains.placed", size, wgpu::BufferUsages::STORAGE);
        gpu.queue.write_buffer(&grains, 0, bytes);
        let uniform = buffer(
            "grains.placed_look",
            size_of::<LookUniform>() as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grains.placed"),
            layout: &self.own,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: grains.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        Still {
            grains,
            count,
            uniform,
            group,
            look,
        }
    }

    /// Oublie la zone `key`.
    pub(crate) fn drop_pool(&mut self, key: u64) {
        self.pools.remove(&key);
        self.stills.remove(&key);
    }

    /// Zone `key`, modifiable.
    pub(crate) fn pool_mut(&mut self, key: u64) -> Option<&mut GrainPool> {
        self.pools.get_mut(&key).map(|s| &mut s.pool)
    }

    /// Zone `key`, pour les essais et les mesures.
    pub(crate) fn pool(&self, key: u64) -> Option<&GrainPool> {
        self.pools.get(&key).map(|s| &s.pool)
    }

    /// Dessine les grains ; `material` donne la matière d'un modèle.
    pub(crate) fn draw<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (scene, offset): (&wgpu::BindGroup, u32),
        material: impl Fn(ModelId) -> Option<&'a wgpu::BindGroup>,
        samples: u32,
    ) {
        let found = self.pipelines.iter().find(|(n, _)| *n == samples);
        let Some((_, pipeline)) =
            found.filter(|_| !self.pools.is_empty() || !self.stills.is_empty())
        else {
            return;
        };
        pass.set_pipeline(pipeline.get());
        pass.set_bind_group(0, scene, &[offset]);
        for seen in self.pools.values() {
            let Some(material) = material(seen.look) else {
                continue;
            };
            pass.set_bind_group(1, material, &[]);
            pass.set_bind_group(2, &seen.groups[seen.pool.current], &[]);
            pass.draw_indirect(&seen.pool.orders, 48);
        }
        for still in self.stills.values() {
            let Some(material) = material(still.look) else {
                continue;
            };
            pass.set_bind_group(1, material, &[]);
            pass.set_bind_group(2, &still.group, &[]);
            pass.draw(0..4, 0..still.count);
        }
    }
}
