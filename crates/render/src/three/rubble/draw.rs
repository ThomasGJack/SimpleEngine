//! Dessin des gravats, dans la passe de la scène et dans les ombres du soleil.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::Vec3;

use super::{Engine, RubbleFrame, RubblePool, RubbleRoom};
use crate::GpuContext;
use crate::three::ModelId;
use crate::three::pipelines::{Job, Later, RenderPipeline};
use crate::three::post::{SceneWrite, scene_targets};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Sommets d'un morceau : six faces de deux triangles.
const VERTICES: u32 = 36;

/// Où sont les morceaux dans l'image, et ce qu'ils montrent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RubbleView {
    /// Coin de la zone, depuis l'origine de l'image (m).
    pub corner: Vec3,
    /// Modèle dont ils prennent la première matière.
    pub look: ModelId,
    /// Côté réel d'une image de cette matière (m).
    pub patch: f32,
    /// Coins cassés, de 0 (caisse) à 1 (éclat de pierre).
    pub broken: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LookUniform {
    corner: [f32; 4],
    broken: [f32; 4],
}

struct Seen {
    pool: RubblePool,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    look: ModelId,
}

/// Tas de toutes les zones, et de quoi les dessiner.
pub(crate) struct RubbleRenderer {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    own: wgpu::BindGroupLayout,
    engine: Later<Arc<Engine>>,
    pipelines: Vec<(u32, Later<RenderPipeline>)>,
    shadow: Later<RenderPipeline>,
    pools: BTreeMap<u64, Seen>,
}

fn depth(bias: wgpu::DepthBiasState) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::LessEqual),
        stencil: wgpu::StencilState::default(),
        bias,
    }
}

impl RubbleRenderer {
    /// `scene` et `material` : dispositions des groupes de la passe PBR ; `shadow` : celle de la
    /// passe d'ombre.
    pub(crate) fn new(
        device: &wgpu::Device,
        [scene, material, shadow]: [&wgpu::BindGroupLayout; 3],
        shadow_bias: wgpu::DepthBiasState,
    ) -> Self {
        let source = |parts: &[&str]| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("se_render.rubble_draw"),
                source: wgpu::ShaderSource::Wgsl(parts.join("\n").into()),
            })
        };
        let common = include_str!("draw.wgsl");
        let shader = source(&[
            &crate::three::renderer::pbr_source(None, false),
            common,
            include_str!("light.wgsl"),
        ]);
        let shadow_shader = source(&[common, include_str!("shadow.wgsl")]);
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let own = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rubble_draw_layout"),
            entries: &[
                entry(6, wgpu::BufferBindingType::Storage { read_only: true }),
                entry(7, wgpu::BufferBindingType::Uniform),
            ],
        });
        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.rubble_draw"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let shadow_layout = layout(&[Some(shadow), Some(&own)]);
        let maker = device.clone();
        // Dans le navigateur, wgpu reste sur un seul fil : ses types n'y sont pas `Send`.
        #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
        let engine = Later::new(move || Arc::new(Engine::new(&maker)));
        let maker = device.clone();
        let shadow = Later::new(move || {
            crate::three::pipelines::render(
                &maker,
                &wgpu::RenderPipelineDescriptor {
                    label: Some("se_render.rubble_shadow"),
                    layout: Some(&shadow_layout),
                    vertex: wgpu::VertexState {
                        module: &shadow_shader,
                        entry_point: Some("vs_piece_shadow"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: Some(depth(shadow_bias)),
                    multisample: wgpu::MultisampleState::default(),
                    fragment: None,
                    multiview_mask: None,
                    cache: None,
                },
            )
        });
        Self {
            shader,
            layout: layout(&[Some(scene), Some(material), Some(&own)]),
            own,
            engine,
            pipelines: Vec::new(),
            shadow,
            pools: BTreeMap::new(),
        }
    }

    /// Crée au besoin le pipeline pour `samples` échantillons.
    pub(crate) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if self.pipelines.iter().any(|(n, _)| *n == samples) {
            return;
        }
        let (device, layout, shader) = (device.clone(), self.layout.clone(), self.shader.clone());
        let make = move || {
            crate::three::pipelines::render(
                &device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some("se_render.rubble_draw"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_piece"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: Some(wgpu::Face::Back),
                        ..Default::default()
                    },
                    depth_stencil: Some(depth(wgpu::DepthBiasState::default())),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_piece"),
                        compilation_options: Default::default(),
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
        self.shadow.plan(jobs);
        for (_, pipeline) in &self.pipelines {
            pipeline.plan(jobs);
        }
    }

    /// Avance le tas `key` d'une image. Faux s'il ne peut pas être calculé, ou pas encore : ses
    /// naissances sont alors à redonner.
    pub(crate) fn advance(
        &mut self,
        gpu: &GpuContext,
        (key, wait): (u64, bool),
        room: RubbleRoom,
        view: &RubbleView,
        frame: &RubbleFrame<'_>,
    ) -> bool {
        if !RubblePool::fits(gpu, &room) || !(wait || self.engine.ready()) {
            return false;
        }
        if self.pools.get(&key).is_none_or(|s| s.pool.room != room) {
            let pool = RubblePool::on(gpu, Arc::clone(self.engine.get()), room);
            let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rubble.look"),
                size: size_of::<LookUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rubble.look"),
                layout: &self.own,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: pool.bodies.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            });
            let seen = Seen {
                pool,
                uniform,
                group,
                look: view.look,
            };
            self.pools.insert(key, seen);
        }
        let Some(seen) = self.pools.get_mut(&key) else {
            return false;
        };
        seen.look = view.look;
        let look = LookUniform {
            corner: view.corner.extend(view.patch.max(1e-3)).to_array(),
            broken: [view.broken.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
        };
        gpu.queue
            .write_buffer(&seen.uniform, 0, bytemuck::bytes_of(&look));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rubble"),
            });
        seen.pool.advance(gpu, &mut encoder, frame);
        gpu.queue.submit([encoder.finish()]);
        true
    }

    /// Oublie le tas `key`.
    pub(crate) fn drop_pool(&mut self, key: u64) {
        self.pools.remove(&key);
    }

    /// Tas `key`, pour les essais et les mesures.
    pub(crate) fn pool(&self, key: u64) -> Option<&RubblePool> {
        self.pools.get(&key).map(|s| &s.pool)
    }

    /// Vrai si des morceaux font de l'ombre : ils bougent sans prévenir personne.
    pub(crate) fn casts_shadows(&self) -> bool {
        self.pools.values().any(|s| s.pool.alive > 0)
    }

    /// Dessine les ombres dans une cascade du soleil.
    pub(crate) fn draw_shadow(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (shadow, offset): (&wgpu::BindGroup, u32),
    ) {
        if !self.casts_shadows() {
            return;
        }
        pass.set_pipeline(self.shadow.get());
        pass.set_bind_group(0, shadow, &[offset]);
        for seen in self.pools.values() {
            pass.set_bind_group(1, &seen.group, &[]);
            pass.draw(0..VERTICES, 0..seen.pool.alive);
        }
    }

    /// Dessine les morceaux ; `material` donne la matière d'un modèle.
    pub(crate) fn draw<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (scene, offset): (&wgpu::BindGroup, u32),
        material: impl Fn(ModelId) -> Option<&'a wgpu::BindGroup>,
        samples: u32,
    ) {
        let found = self.pipelines.iter().find(|(n, _)| *n == samples);
        let Some((_, pipeline)) = found.filter(|_| !self.pools.is_empty()) else {
            return;
        };
        pass.set_pipeline(pipeline.get());
        pass.set_bind_group(0, scene, &[offset]);
        for seen in self.pools.values() {
            let Some(material) = material(seen.look) else {
                continue;
            };
            pass.set_bind_group(1, material, &[]);
            pass.set_bind_group(2, &seen.group, &[]);
            pass.draw(0..VERTICES, 0..seen.pool.alive);
        }
    }
}
