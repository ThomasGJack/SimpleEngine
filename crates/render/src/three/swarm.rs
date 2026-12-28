//! Nuées et bancs (phase 199) : cinq mille oiseaux en un seul dessin. Un individu tient en 32
//! octets ; la carte graphique l'oriente et mélange les poses de son battement (`swarm.wgsl`).
//! Le tri des objets, l'occlusion, les ombres et les rayons ne le voient pas.

use std::ops::Range;

use glam::Vec3;
use wgpu::util::DeviceExt;

use super::cull::{Frustum, Side};
use super::flocking::{FLOCK_POSES, SWARM_MODELS, flocking};
use super::pipelines::{Job, Later, RenderPipeline};
use super::post::{SceneWrite, scene_targets};
use crate::GpuContext;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Places de `swarm_kinds` dans le shader.
const KINDS: usize = 8;
const _: () = assert!(SWARM_MODELS.len() <= KINDS);

/// Espèce qu'une nuée sait dessiner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwarmKind(u32);

impl SwarmKind {
    /// Espèce dont les modèles commencent par `model` (`@etourneau`, `@sardine`…).
    #[must_use]
    pub fn named(model: &str) -> Option<Self> {
        let at = SWARM_MODELS.iter().position(|name| *name == model)?;
        Some(Self(at as u32))
    }
}

/// Un oiseau ou un poisson d'une nuée.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SwarmBody {
    /// Place, depuis l'origine de l'image.
    at: [f32; 3],
    beat: f32,
    ahead: [f32; 3],
    kind: u32,
}

impl SwarmBody {
    /// Un individu en `at` qui avance vers `ahead` (de longueur quelconque), à la part `beat` de
    /// son battement.
    #[must_use]
    pub fn new(kind: SwarmKind, at: Vec3, ahead: Vec3, beat: f32) -> Self {
        Self {
            at: at.to_array(),
            beat,
            ahead: ahead.normalize_or(Vec3::NEG_Z).to_array(),
            kind: kind.0,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Point {
    position: [f32; 4],
    normal: [f32; 4],
    color: [f32; 4],
}

/// Toutes les espèces à la suite : points, triangles, et où commence chacune.
struct Shapes {
    points: Vec<Point>,
    indices: Vec<u32>,
    kinds: [[u32; 4]; KINDS],
    ranges: Vec<Range<u32>>,
}

fn shapes() -> Shapes {
    let mut out = Shapes {
        points: Vec::new(),
        indices: Vec::new(),
        kinds: [[0, 0, 1, 0]; KINDS],
        ranges: Vec::new(),
    };
    for (name, kind) in SWARM_MODELS.iter().zip(&mut out.kinds) {
        let (first, start) = (out.points.len() as u32, out.indices.len() as u32);
        for pose in 0..FLOCK_POSES {
            let Some(model) = flocking(&format!("{name}{pose}")) else {
                continue;
            };
            let base = out.points.len() as u32;
            for mesh in &model.meshes {
                let Some(look) = model.materials.get(mesh.material) else {
                    continue;
                };
                // Toutes les poses ont les mêmes triangles : ceux de la première suffisent.
                if pose == 0 {
                    let shift = out.points.len() as u32 - base;
                    (out.indices).extend(mesh.indices.iter().map(|i| shift + i));
                }
                let [r, g, b, _] = look.base_color;
                out.points.extend(mesh.vertices.iter().map(|v| {
                    let ([x, y, z], [nx, ny, nz]) = (v.position, v.normal);
                    Point {
                        position: [x, y, z, look.roughness],
                        normal: [nx, ny, nz, look.metallic],
                        color: [r, g, b, 1.0],
                    }
                }));
            }
        }
        let each = (out.points.len() as u32 - first) / FLOCK_POSES as u32;
        *kind = [first, each, FLOCK_POSES as u32, 0];
        out.ranges.push(start..out.indices.len() as u32);
    }
    out
}

fn body_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.swarm_bodies"),
        size: (capacity * std::mem::size_of::<SwarmBody>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Dessin des nuées, créé à la première qui se voit.
pub(crate) struct SwarmRenderer {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    pipelines: Vec<(u32, Later<RenderPipeline>)>,
    group: wgpu::BindGroup,
    indices: wgpu::Buffer,
    ranges: Vec<Range<u32>>,
    bodies: wgpu::Buffer,
    capacity: usize,
    /// (espèce, individus) de l'image préparée.
    draws: Vec<(u32, Range<u32>)>,
}

impl SwarmRenderer {
    pub(crate) fn new(gpu: &GpuContext, scene: &wgpu::BindGroupLayout) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.swarm_shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}\n{}",
                    super::renderer::pbr_source(None, false),
                    include_str!("swarm.wgsl")
                )
                .into(),
            ),
        });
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
            label: Some("se_render.swarm_layout"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Storage { read_only: true }),
                entry(1, wgpu::BufferBindingType::Uniform),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.swarm_pipeline_layout"),
            bind_group_layouts: &[Some(scene), Some(&own)],
            immediate_size: 0,
        });
        let shapes = shapes();
        let init = |label: &str, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let points = init(
            "se_render.swarm_points",
            bytemuck::cast_slice(&shapes.points),
            wgpu::BufferUsages::STORAGE,
        );
        let kinds = init(
            "se_render.swarm_kinds",
            bytemuck::cast_slice(&shapes.kinds),
            wgpu::BufferUsages::UNIFORM,
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.swarm_group"),
            layout: &own,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: points.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: kinds.as_entire_binding(),
                },
            ],
        });
        let indices = init(
            "se_render.swarm_indices",
            bytemuck::cast_slice(&shapes.indices),
            wgpu::BufferUsages::INDEX,
        );
        let capacity = 1024;
        Self {
            module,
            layout,
            pipelines: Vec::new(),
            group,
            indices,
            ranges: shapes.ranges,
            bodies: body_buffer(device, capacity),
            capacity,
            draws: Vec::new(),
        }
    }

    /// Crée au besoin le pipeline pour `samples` échantillons par pixel.
    pub(crate) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if self.pipelines.iter().any(|(n, _)| *n == samples) {
            return;
        }
        let (device, layout, module) = (device.clone(), self.layout.clone(), self.module.clone());
        let made = Later::new(move || pipeline(&device, &layout, &module, samples));
        self.pipelines.push((samples, made));
    }

    /// Ajoute à `jobs` les pipelines pas encore créés.
    pub(crate) fn plan(&self, jobs: &mut Vec<Job>) {
        for (_, pipeline) in &self.pipelines {
            pipeline.plan(jobs);
        }
    }

    /// Envoie les nuées de l'image ; celles hors du champ ne sont pas dessinées.
    pub(crate) fn prepare(&mut self, gpu: &GpuContext, bodies: &[SwarmBody], view: &Frustum) {
        self.draws.clear();
        // Une suite d'individus de la même espèce fait un dessin.
        let mut start = 0;
        for run in bodies.chunk_by(|a, b| a.kind == b.kind) {
            let range = start..start + run.len() as u32;
            start = range.end;
            let (lo, hi) = (run.iter().map(|b| Vec3::from(b.at)))
                .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p), hi.max(p))
                });
            // Marge : le plus grand de ces corps.
            let radius = 0.5 * (hi - lo).length() + 2.0;
            if view.sphere(0.5 * (lo + hi), radius) != Side::Outside {
                self.draws.push((run[0].kind, range));
            }
        }
        if self.draws.is_empty() {
            return;
        }
        if bodies.len() > self.capacity {
            self.capacity = bodies.len().next_power_of_two();
            self.bodies = body_buffer(&gpu.device, self.capacity);
        }
        (gpu.queue).write_buffer(&self.bodies, 0, bytemuck::cast_slice(bodies));
    }

    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scene_group: &wgpu::BindGroup,
        samples: u32,
    ) {
        let Some((_, pipeline)) = self.pipelines.iter().find(|(n, _)| *n == samples) else {
            return;
        };
        if self.draws.is_empty() {
            return;
        }
        // Emplacement 0 : vue de la caméra principale.
        pass.set_bind_group(0, scene_group, &[0]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_pipeline(pipeline.get());
        pass.set_vertex_buffer(0, self.bodies.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (kind, bodies) in &self.draws {
            if let Some(range) = self.ranges.get(*kind as usize) {
                pass.draw_indexed(range.clone(), 0, bodies.clone());
            }
        }
    }
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    samples: u32,
) -> RenderPipeline {
    const BODY: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x3, 3 => Uint32];
    super::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some("se_render.swarm_pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_swarm"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<SwarmBody>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &BODY,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                // Comme les modèles ordinaires, qui montrent leurs deux faces.
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("fs_swarm"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &scene_targets(None, SceneWrite::Surface),
            }),
            multiview_mask: None,
            cache: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pose_of_a_kind_shares_its_triangles() {
        for name in SWARM_MODELS {
            let shape = |pose: usize| {
                let model = flocking(&format!("{name}{pose}")).unwrap();
                (model.meshes.iter())
                    .map(|m| (m.vertices.len(), m.indices.clone(), m.material))
                    .collect::<Vec<_>>()
            };
            assert!((1..FLOCK_POSES).all(|p| shape(p) == shape(0)), "{name}");
        }
        let shapes = shapes();
        for (kind, range) in shapes.kinds.iter().zip(&shapes.ranges) {
            let used = &shapes.indices[range.start as usize..range.end as usize];
            assert!(!used.is_empty() && used.iter().all(|i| *i < kind[1]));
        }
    }
}
