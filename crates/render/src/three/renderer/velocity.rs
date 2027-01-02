//! Phase 124 : vitesse des objets à l'écran, pour que l'anticrénelage temporel suive une
//! voiture ou un personnage au lieu de laisser une traînée, et que le flou de mouvement les
//! concerne aussi.
//!
//! L'appelant désigne les objets qui bougent ([`Frame3d::movers`]) ; le moteur retient leur
//! placement et leur pose d'une image à l'autre. Une passe redessine ces seuls objets : rien
//! n'est ajouté au coût d'une scène immobile.

use super::frame::FleshLook;
use super::*;
use crate::three::brdf::FLESH_WGSL;
use crate::three::pipelines::RenderPipeline;

/// Format de la vitesse : écart en UV.
pub(crate) const VELOCITY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Objets suivis au plus dans une image (les plus proches d'abord).
const MAX_MOVERS: usize = 8192;
/// Au-delà (m), un objet à squelette suit son mouvement d'ensemble, sans ses membres.
const SKINNED_DISTANCE: f32 = 40.0;

/// Objet qui bouge ou s'anime (phase 124).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mover {
    /// Indice dans [`Frame3d::instances`].
    pub instance: u32,
    /// Identité stable d'une image à l'autre, différente pour chaque instance.
    pub key: u64,
}

/// Ce qu'on retient d'un objet à l'image précédente.
#[derive(Debug, Clone, Copy)]
struct Past {
    model: u32,
    transform: Mat4,
    /// Os dans [`MotionHistory::palette`] : début, nombre (0 = pas de squelette suivi).
    joints: (u32, u32),
    /// Matrices de chair rangées après les os.
    flesh: u32,
    /// Peau déjà calculée.
    skin: Option<flesh_cache::SkinKey>,
}

/// Mouvement des objets, propre à chaque vue d'un écran partagé.
#[derive(Default)]
pub(crate) struct MotionHistory {
    objects: HashMap<u64, Past>,
    crowd: HashMap<u64, Mat4>,
    palette: Vec<Mat4>,
    /// Texture de vitesse de l'image en cours (0 ou 1).
    pub current: usize,
    /// Textures qui contiennent au moins un objet (sinon : zéro partout, non lue).
    pub live: [bool; 2],
}

impl MotionHistory {
    /// Oublie les objets (image isolée, tampons recréés).
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`.
    pub(crate) fn move_origin(&mut self, delta: DVec3) {
        let transforms = self.objects.values_mut().map(|p| &mut p.transform);
        for m in transforms.chain(self.crowd.values_mut()) {
            m.w_axis -= delta.as_vec3().extend(0.0);
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MotionRaw {
    raster: [[f32; 4]; 4],
    still: [[f32; 4]; 4],
    past: [[f32; 4]; 4],
    joints: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BoxRaw {
    lo: [f32; 4],
    hi: [f32; 4],
    eye: [f32; 4],
}

/// Pipelines et tampons de la passe de vitesse.
pub(super) struct VelocityPass {
    layout: wgpu::BindGroupLayout,
    boxes_layout: wgpu::BindGroupLayout,
    rigid: RenderPipeline,
    skinned: RenderPipeline,
    boxes: RenderPipeline,
    params: wgpu::Buffer,
    joints: wgpu::Buffer,
    meshes: wgpu::Buffer,
    box_motions: wgpu::Buffer,
    box_shapes: wgpu::Buffer,
}

/// Matrices d'une vue, en 64 bits : à 300 m, 32 bits décaleraient l'historique d'une fraction
/// de pixel à chaque image (même raison que `reprojection`).
struct ViewMatrices {
    raster: glam::DMat4,
    past: glam::DMat4,
}

impl ViewMatrices {
    fn motion(&self, now: &Mat4, before: &Mat4, joints: [u32; 4]) -> MotionRaw {
        let now = now.as_dmat4();
        MotionRaw {
            raster: (self.raster * now).as_mat4().to_cols_array_2d(),
            still: (self.past * now).as_mat4().to_cols_array_2d(),
            past: (self.past * before.as_dmat4()).as_mat4().to_cols_array_2d(),
            joints,
        }
    }
}

fn storage(device: &wgpu::Device, label: &str, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(256),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Écrit `data`, en agrandissant le tampon au besoin.
fn upload<T: bytemuck::Pod>(gpu: &GpuContext, buffer: &mut wgpu::Buffer, label: &str, data: &[T]) {
    let bytes: &[u8] = bytemuck::cast_slice(data);
    if bytes.is_empty() {
        return;
    }
    if bytes.len() as u64 > buffer.size() {
        *buffer = storage(&gpu.device, label, (bytes.len() as u64).next_power_of_two());
    }
    gpu.queue.write_buffer(buffer, 0, bytes);
}

impl VelocityPass {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let buffer_entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let read_only = wgpu::BufferBindingType::Storage { read_only: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.velocity_layout"),
            entries: &[
                buffer_entry(0, both, wgpu::BufferBindingType::Uniform),
                buffer_entry(1, wgpu::ShaderStages::VERTEX, read_only),
                texture_entry(
                    2,
                    wgpu::TextureSampleType::Float { filterable: false },
                    wgpu::TextureViewDimension::D2,
                ),
                buffer_entry(3, wgpu::ShaderStages::VERTEX, read_only),
            ],
        });
        let boxes_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.velocity_boxes_layout"),
            entries: &[buffer_entry(0, both, read_only)],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.velocity"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("velocity.wgsl")
                    .replacen("//#flesh", FLESH_WGSL, 1)
                    .into(),
            ),
        });
        const POSITION: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
        const SKIN: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![1 => Uint32x4, 2 => Float32x4];
        const MOTION: [wgpu::VertexAttribute; 13] = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
            7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4,
            11 => Float32x4, 12 => Float32x4, 13 => Float32x4, 14 => Float32x4,
            15 => Uint32x4
        ];
        const SHAPE: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let vertex = wgpu::VertexStepMode::Vertex;
        let instance = wgpu::VertexStepMode::Instance;
        let buffer = |stride: usize, step_mode, attributes| {
            Some(wgpu::VertexBufferLayout {
                array_stride: stride as wgpu::BufferAddress,
                step_mode,
                attributes,
            })
        };
        let position = buffer(std::mem::size_of::<Vertex3d>(), vertex, &POSITION);
        let motion = buffer(std::mem::size_of::<MotionRaw>(), instance, &MOTION);
        let skin = buffer(std::mem::size_of::<SkinVertex>(), vertex, &SKIN);
        let shape = buffer(std::mem::size_of::<BoxRaw>(), instance, &SHAPE);
        let pipeline = |label: &str,
                        groups: &[Option<&wgpu::BindGroupLayout>],
                        entries: (&str, &str),
                        buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            });
            crate::three::pipelines::render(
                device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some(entries.0),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers,
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(entries.1),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(VELOCITY_FORMAT.into())],
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let rigid = pipeline(
            "se_render.velocity_rigid",
            &[Some(&layout)],
            ("vs_rigid", "fs_mesh"),
            &[position.clone(), motion.clone()],
        );
        let skinned = pipeline(
            "se_render.velocity_skinned",
            &[Some(&layout)],
            ("vs_skinned", "fs_mesh"),
            &[position, motion, skin],
        );
        let boxes = pipeline(
            "se_render.velocity_boxes",
            &[Some(&layout), Some(&boxes_layout)],
            ("vs_box", "fs_box"),
            &[shape],
        );
        Self {
            rigid,
            skinned,
            boxes,
            layout,
            boxes_layout,
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.velocity_params"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            joints: storage(device, "se_render.velocity_joints", 0),
            meshes: storage(device, "se_render.velocity_meshes", 0),
            box_motions: storage(device, "se_render.velocity_box_motions", 0),
            box_shapes: storage(device, "se_render.velocity_box_shapes", 0),
        }
    }
}

/// Un objet à redessiner en maillage : modèle, niveau de détail, données.
type MeshDraw = (u32, u8, MotionRaw);

/// Objets d'une image : maillages exacts, boîtes (avec leur distance) et os.
type VelocityDraws<'a> = (
    &'a [(f32, MeshDraw)],
    &'a [(f32, MotionRaw, BoxRaw)],
    &'a [Mat4],
);

impl Renderer3d {
    /// Vitesse des objets de `frame` désignés par [`Frame3d::movers`] et des personnages de
    /// foule. `wanted` : un effet de l'image s'en sert (TAA, flou de mouvement).
    pub(super) fn velocity_pass(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        (view, proj, jitter): (Mat4, Mat4, Mat4),
        (metric, wanted): (LodMetric, bool),
    ) {
        self.profile.movers = 0;
        if !wanted {
            self.post.motion.clear();
            return;
        }
        let mut history = std::mem::take(&mut self.post.motion);
        // Sans image précédente, on retient les placements mais rien ne bouge encore.
        let past_view = self.post.previous_view_proj();
        if past_view.is_none() {
            history.clear();
        }
        history.current = 1 - history.current;
        let now = proj.as_dmat4() * view.as_dmat4();
        let matrices = ViewMatrices {
            raster: jitter.as_dmat4() * now,
            past: past_view.map_or(now, |m| m.as_dmat4()),
        };
        let frustum = Frustum::from_view_proj(proj * view);
        let eye = frame.camera.position;

        let mut palette: Vec<Mat4> = Vec::new();
        let mut wanted: Vec<WantedPose> = Vec::new();
        let mut copies: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
        let mut joints: Vec<Mat4> = vec![Mat4::IDENTITY];
        let mut objects = HashMap::with_capacity(frame.movers.len());
        let mut meshes: Vec<(f32, MeshDraw)> = Vec::new();
        let mut boxes: Vec<(f32, MotionRaw, BoxRaw)> = Vec::new();
        let boxed = |now: &Mat4, before: &Mat4, (lo, hi): (Vec3, Vec3)| {
            let local_eye = now.inverse().transform_point3(eye);
            (
                matrices.motion(now, before, [0; 4]),
                BoxRaw {
                    lo: lo.extend(0.0).to_array(),
                    hi: hi.extend(0.0).to_array(),
                    eye: local_eye.extend(0.0).to_array(),
                },
            )
        };
        let perspective = proj.w_axis.w.abs() < 0.5;
        for mover in frame.movers {
            let Some(instance) = frame.instances.get(mover.instance as usize) else {
                continue;
            };
            let Some(model) = self.models.get(instance.model.0 as usize) else {
                continue;
            };
            let before = history
                .objects
                .get(&mover.key)
                .filter(|p| p.model == instance.model.0)
                .copied();
            let (sphere, _) = instance_bounds(instance, model);
            let seen = sphere.radius < 0.0
                || frustum.sphere(sphere.center, sphere.radius) != crate::three::Side::Outside;
            let distance = sphere.center.distance(eye);
            let mut kept = (palette.len() as u32, 0);
            let mut flesh = 0;
            let skin = flesh_cache::SkinKey::of(&self.models, instance);
            let mut ready = None;
            if seen
                && distance < SKINNED_DISTANCE
                && let Some(skeleton) = &model.skeleton
            {
                match instance.joints.and_then(|[start, n]| {
                    (n as usize == skeleton.joint_count()).then(|| {
                        frame
                            .joint_palette
                            .get(start as usize..start as usize + n as usize)
                    })?
                }) {
                    Some(given) => palette.extend_from_slice(given),
                    None => {
                        let pose = instance.pose.unwrap_or(AnimationPose {
                            clip: None,
                            time: 0.0,
                            looping: true,
                        });
                        wanted.push(WantedPose::reserve(
                            instance.model,
                            pose,
                            skeleton,
                            &mut palette,
                        ));
                    }
                }
                kept.1 = palette.len() as u32 - kept.0;
                ready = self.flesh.find(skin);
                if ready.is_none()
                    && let Some((cells, _)) = frame.flesh(instance)
                {
                    palette.extend_from_slice(cells);
                    flesh = cells.len() as u32;
                }
            }
            objects.insert(
                mover.key,
                Past {
                    model: instance.model.0,
                    transform: instance.transform,
                    joints: kept,
                    flesh,
                    skin: ready.map(|_| skin),
                },
            );
            let Some(before) = before.filter(|_| seen) else {
                continue;
            };
            let transparent = instance
                .material
                .as_ref()
                .is_some_and(MaterialOverride::is_transparent);
            let hidden = instance.flesh.is_some_and(|f| f.look == FleshLook::Hidden);
            // Rien de lui n'a bougé : une peau de même clé est la même.
            let same = kept.1 == 0 || (ready.is_some() && before.skin == Some(skin));
            if transparent || hidden || (same && before.transform == instance.transform) {
                continue;
            }
            if model.skeleton.is_some() && kept.1 == 0 {
                // Trop loin pour distinguer les membres : mouvement d'ensemble.
                if perspective {
                    let (motion, shape) =
                        boxed(&instance.transform, &before.transform, model.bounds);
                    boxes.push((distance, motion, shape));
                }
                continue;
            }
            let mut offsets = [0; 4];
            if kept.1 > 0 {
                let range = |(start, n): (u32, u32), flesh: u32| {
                    start as usize..(start + n + flesh) as usize
                };
                let cells = |at: u32, n: u32, flesh: u32| if flesh > 0 { at + n } else { 0 };
                offsets[0] = joints.len() as u32;
                offsets[2] = cells(offsets[0], kept.1, flesh);
                // Pose encore à calculer : recopiée à la fin.
                copies.push((joints.len(), range(kept, flesh)));
                joints.resize(joints.len() + (kept.1 + flesh) as usize, Mat4::IDENTITY);
                offsets[1] = offsets[0];
                offsets[3] = offsets[2];
                if before.joints.1 == kept.1
                    && let Some(old) = history.palette.get(range(before.joints, before.flesh))
                {
                    offsets[1] = joints.len() as u32;
                    offsets[3] = cells(offsets[1], kept.1, before.flesh);
                    joints.extend_from_slice(old);
                }
            }
            if let Some(now) = ready {
                offsets[2] = self.flesh.mark(now);
                offsets[3] = offsets[2];
            }
            // Sans peau calculée à l'image d'avant, ses os et ses cellules sont encore là.
            if let Some(skin) = before.skin {
                let old = self.flesh.find(skin);
                offsets[3] = old.map_or(offsets[2], |at| self.flesh.mark(at));
            } else if before.joints.1 == kept.1 && before.flesh > 0 {
                offsets[3] = offsets[1] + kept.1;
            } else if ready.is_some() {
                offsets[3] = 0;
            }
            let raw = matrices.motion(&instance.transform, &before.transform, offsets);
            let lod = metric.pick(model, (&instance.transform, &sphere), false);
            meshes.push((distance, (instance.model.0, lod, raw)));
        }
        self.fill_poses(&wanted, &mut palette);
        for (at, from) in copies {
            let to = at..at + from.len();
            joints[to].copy_from_slice(&palette[from]);
        }
        let mut crowd = HashMap::with_capacity(frame.crowd.len());
        for agent in frame.crowd {
            let before = history.crowd.get(&agent.key).copied();
            crowd.insert(agent.key, agent.transform);
            let Some(shape) = self.crowd.as_ref().and_then(|c| c.shape(agent.model)) else {
                continue;
            };
            let center = agent.transform.transform_point3(shape.center);
            let Some(before) = before.filter(|b| {
                perspective
                    && *b != agent.transform
                    && frustum.sphere(center, shape.radius) != crate::three::Side::Outside
            }) else {
                continue;
            };
            // Largeur d'un pas ; le bas, relevé de 3 cm, laisse le sol au décor.
            let half = Vec3::new(0.35, 0.5, 0.35) * shape.height;
            let lo = shape.center - half + Vec3::new(0.0, 0.03, 0.0);
            let (motion, raw) = boxed(
                &agent.transform,
                &before,
                (lo, shape.center + half + Vec3::new(0.0, 0.1, 0.0)),
            );
            boxes.push((center.distance(eye), motion, raw));
        }
        history.objects = objects;
        history.crowd = crowd;
        history.palette = palette;

        // Les plus proches d'abord s'il y en a trop, puis par modèle et niveau.
        if meshes.len() > MAX_MOVERS {
            meshes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            meshes.truncate(MAX_MOVERS);
        }
        meshes.sort_by_key(|(_, (model, lod, _))| (*model, *lod));
        // Boîtes : de la plus lointaine à la plus proche (la dernière dessinée l'emporte).
        boxes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        boxes.truncate(MAX_MOVERS);
        boxes.reverse();
        let live = !(meshes.is_empty() && boxes.is_empty());
        history.live[history.current] = live;
        self.profile.movers = (meshes.len() + boxes.len()) as u32;
        if live {
            self.record_velocity(
                gpu,
                encoder,
                proj,
                history.current,
                (&meshes, &boxes, &joints),
            );
        }
        self.post.motion = history;
    }

    fn record_velocity(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        proj: Mat4,
        current: usize,
        (meshes, boxes, joints): VelocityDraws<'_>,
    ) {
        self.post.copy_depth(&gpu.device, encoder);
        let pass = self
            .velocity
            .get_or_insert_with(|| VelocityPass::new(&gpu.device));
        let perspective = f32::from(proj.w_axis.w.abs() < 0.5);
        gpu.queue.write_buffer(
            &pass.params,
            0,
            bytemuck::cast_slice(&[proj.z_axis.z, proj.w_axis.z, perspective, 0.0]),
        );
        let raw: Vec<MotionRaw> = meshes.iter().map(|(_, (_, _, m))| *m).collect();
        upload(gpu, &mut pass.meshes, "se_render.velocity_meshes", &raw);
        let columns: Vec<[[f32; 4]; 4]> = joints.iter().map(Mat4::to_cols_array_2d).collect();
        upload(gpu, &mut pass.joints, "se_render.velocity_joints", &columns);
        let raw: Vec<MotionRaw> = boxes.iter().map(|b| b.1).collect();
        upload(
            gpu,
            &mut pass.box_motions,
            "se_render.velocity_box_motions",
            &raw,
        );
        let raw: Vec<BoxRaw> = boxes.iter().map(|b| b.2).collect();
        upload(
            gpu,
            &mut pass.box_shapes,
            "se_render.velocity_box_shapes",
            &raw,
        );
        let pass = &*pass;
        let Some((target, depth)) = self.post.velocity_target(current) else {
            return;
        };
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.velocity_group"),
            layout: &pass.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pass.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: pass.joints.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.joints.as_entire_binding(),
                },
            ],
        });
        let box_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.velocity_boxes_group"),
            layout: &pass.boxes_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: pass.box_motions.as_entire_binding(),
            }],
        });
        let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.velocity_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        render.set_bind_group(0, &group, &[]);
        if !boxes.is_empty() {
            render.set_pipeline(&pass.boxes);
            render.set_bind_group(1, &box_group, &[]);
            render.set_vertex_buffer(0, pass.box_shapes.slice(..));
            render.draw(0..36, 0..boxes.len() as u32);
        }
        render.set_vertex_buffer(1, pass.meshes.slice(..));
        let mut start = 0;
        for group in meshes.chunk_by(|a, b| (a.1.0, a.1.1) == (b.1.0, b.1.1)) {
            let range = start..start + group.len() as u32;
            start = range.end;
            let (id, lod, _) = &group[0].1;
            let Some(model) = self.models.get(*id as usize) else {
                continue;
            };
            for mesh in model.level(*lod) {
                match &mesh.skin {
                    Some(skin) => {
                        render.set_pipeline(&pass.skinned);
                        render.set_vertex_buffer(2, skin.slice(..));
                    }
                    None => render.set_pipeline(&pass.rigid),
                }
                render.set_vertex_buffer(0, mesh.vertices.all());
                render.set_index_buffer(mesh.indices.all(), wgpu::IndexFormat::Uint32);
                render.draw_indexed(0..mesh.index_count, 0, range.clone());
            }
        }
    }
}
