//! Foules (phase 33), partie GPU : modèles de foule (LOD fusionnés en un maillage par niveau,
//! texture d'animation, atlas d'imposteurs pré-rendu par le moteur), tampons d'instances et
//! appels de dessin (un par modèle et par niveau).

use crate::clock::Instant;
use crate::three::pipelines::RenderPipeline;

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::crowd::look_slot_of;
use super::crowd::{
    BakedAnimation, CROWD_LEVELS, CrowdConfig, CrowdFrameStats, CrowdModelId, CrowdPlanner,
    CrowdShape, DEBUG_FRIEND_COLOR, DEBUG_LEVEL_COLORS, IMPOSTOR_ANGLES, IMPOSTOR_LEVEL,
    joint_names,
};
use super::pipelines::{Job, Later};
use super::post::{PostSettings, SceneWrite, Tonemap, scene_targets};
use super::{
    AnimationPose, Camera3d, DirectionalLight, Frame3d, ModelData, ModelInstance, Renderer3d,
};
use crate::error::format_ids;
use crate::{GpuContext, ImageData, RenderError};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Taille d'une case de l'atlas d'imposteurs (largeur, hauteur), en pixels.
pub const IMPOSTOR_TILE: (u32, u32) = (48, 96);
/// Côté des couches de texture des matériaux de foule.
pub const CROWD_TEXTURE_SIZE: u32 = 256;
/// Nombre de niveaux en maillage.
const MESH_LEVELS: usize = 3;

/// Sommet d'un maillage de foule : toutes les pièces et tous les matériaux d'un niveau dans
/// un seul tampon (un seul appel de dessin).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct CrowdVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    joints: [u8; 4],
    material: u32,
    weights: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CrowdInstanceRaw {
    model: [[f32; 4]; 4],
    tint: [f32; 4],
    /// x : mélange entre deux images, y : fondu vers l'imposteur.
    anim: [f32; 4],
    /// x, y : lignes des deux images ; z : ligne de l'atlas d'imposteurs.
    frames: [u32; 4],
    /// Phase 81 : couleurs RGBA8 des emplacements peau, haut, bas, cheveux (0 = modèle).
    colors: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CrowdModelUniform {
    dims: [u32; 4],
    billboard: [f32; 4],
    /// Phase 81 : luminance d'origine de chaque emplacement (recoloration des imposteurs).
    slot_luma: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CrowdMaterialRaw {
    base_color: [f32; 4],
    emissive: [f32; 4],
    params: [f32; 4],
}

struct GpuLod {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

struct CrowdGpuModel {
    name: String,
    lods: Vec<GpuLod>,
    group: wgpu::BindGroup,
    anim: BakedAnimation,
    clip_names: Vec<String>,
    shape: CrowdShape,
    triangles: [u32; MESH_LEVELS],
    _textures: Vec<wgpu::Texture>,
}

/// Rendu des foules : appelé par [`Renderer3d::draw`] quand [`Frame3d::crowd`] n'est pas vide.
pub struct CrowdRenderer {
    /// (échantillons MSAA, pipeline des maillages, pipeline des imposteurs).
    main_pipelines: Vec<(u32, MainPipeline, MainPipeline)>,
    shader: wgpu::ShaderModule,
    main_layout: wgpu::PipelineLayout,
    shadow_pipeline: RenderPipeline,
    model_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    models: Vec<CrowdGpuModel>,
    planner: CrowdPlanner,
    config: CrowdConfig,
    /// (modèle, niveau, plage d'instances) de l'image préparée.
    draws: Vec<(usize, usize, std::ops::Range<u32>)>,
    stats: CrowdFrameStats,
    bounds: Option<(Vec3, Vec3)>,
    shadows: bool,
}

fn crowd_vertex_layouts() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    const VERTEX: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 10 => Uint8x4, 11 => Uint32,
        12 => Float32x4
    ];
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CrowdVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX,
        }),
        Some(instance_layout()),
    ]
}

fn instance_layout() -> wgpu::VertexBufferLayout<'static> {
    const INSTANCE: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
        7 => Float32x4, 8 => Float32x4, 9 => Uint32x4, 13 => Uint32x4
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<CrowdInstanceRaw>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &INSTANCE,
    }
}

fn layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    }
}

/// Pipeline de la passe principale, créé quand une foule paraît ou à côté du jeu.
type MainPipeline = Later<RenderPipeline>;

fn pipeline(
    device: &wgpu::Device,
    (label, samples): (&str, u32),
    layout: &wgpu::PipelineLayout,
    vertex: wgpu::VertexState<'_>,
    fragment: Option<wgpu::FragmentState<'_>>,
    bias: wgpu::DepthBiasState,
) -> RenderPipeline {
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias,
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment,
            multiview_mask: None,
            cache: None,
        },
    )
}

fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.crowd_instances"),
        size: (capacity.max(1) * std::mem::size_of::<CrowdInstanceRaw>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn model_error(origin: &str, message: String) -> RenderError {
    RenderError::Model {
        origin: origin.to_owned(),
        message,
    }
}

/// Aplatit un niveau (toutes pièces) en un seul tampon de sommets ; `material_offset` décale
/// les indices de matériau dans la table du modèle de foule.
fn flatten_lod(
    model: &ModelData,
    material_offset: u32,
) -> Result<(Vec<CrowdVertex>, Vec<u32>), RenderError> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for mesh in &model.meshes {
        let base = vertices.len() as u32;
        for (i, v) in mesh.vertices.iter().enumerate() {
            let (joints, weights) = match mesh.skin.get(i) {
                Some(skin) => {
                    let mut joints = [0u8; 4];
                    for (slot, j) in joints.iter_mut().zip(skin.joints) {
                        *slot = u8::try_from(j).map_err(|_| {
                            model_error(
                                &model.origin,
                                format!(
                                    "« {} » : os n° {j} ; le chemin foule accepte 256 os au plus",
                                    mesh.name
                                ),
                            )
                        })?;
                    }
                    (joints, skin.weights)
                }
                None => ([0; 4], [0.0; 4]),
            };
            vertices.push(CrowdVertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
                joints,
                material: material_offset + mesh.material as u32,
                weights,
            });
        }
        indices.extend(mesh.indices.iter().map(|i| base + i));
    }
    Ok((vertices, indices))
}

/// Redimensionne (au plus proche) une image en `size × size` pour une couche de texture.
fn resize_layer(image: &ImageData, size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let (w, h) = (image.width().max(1), image.height().max(1));
    let rgba = image.rgba();
    for y in 0..size {
        for x in 0..size {
            let sx = (x * w / size).min(w - 1);
            let sy = (y * h / size).min(h - 1);
            let i = ((sy * w + sx) * 4) as usize;
            out.extend_from_slice(rgba.get(i..i + 4).unwrap_or(&[255; 4]));
        }
    }
    out
}

impl CrowdRenderer {
    /// Crée les pipelines (cibles HDR + normales de la passe principale, phase 19) ;
    /// `scene_layout` / `shadow_layout` sont ceux du [`Renderer3d`] (scène, carte d'ombre).
    #[must_use]
    pub(crate) fn new(
        gpu: &GpuContext,
        scene_layout: &wgpu::BindGroupLayout,
        shadow_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let device = &gpu.device;
        let common = include_str!("crowd_common.wgsl");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.crowd_shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}\n{common}\n{}",
                    super::renderer::pbr_source(None, false),
                    include_str!("crowd.wgsl")
                )
                .into(),
            ),
        });
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.crowd_shadow_shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{common}\n{}", include_str!("crowd_shadow.wgsl")).into(),
            ),
        });
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.crowd_model_layout"),
            entries: &[
                layout_entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                layout_entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                layout_entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                layout_entry(
                    3,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                layout_entry(
                    4,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                layout_entry(
                    5,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                layout_entry(
                    6,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
            ],
        });
        let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.crowd_pipeline_layout"),
            bind_group_layouts: &[Some(scene_layout), Some(&model_layout)],
            immediate_size: 0,
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.crowd_shadow_pipeline_layout"),
                bind_group_layouts: &[Some(shadow_layout), Some(&model_layout)],
                immediate_size: 0,
            });
        let layouts = crowd_vertex_layouts();
        let options = wgpu::PipelineCompilationOptions::default;
        let shadow_pipeline = pipeline(
            device,
            ("se_render.crowd_shadow_pipeline", 1),
            &shadow_pipeline_layout,
            wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs_crowd_shadow"),
                compilation_options: options(),
                buffers: &layouts,
            },
            None,
            wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.crowd_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let instance_capacity = 256;
        let mut crowd = Self {
            main_pipelines: Vec::new(),
            shader,
            main_layout,
            shadow_pipeline,
            model_layout,
            sampler,
            instances: instance_buffer(device, instance_capacity),
            instance_capacity,
            models: Vec::new(),
            planner: CrowdPlanner::default(),
            config: CrowdConfig::default(),
            draws: Vec::new(),
            stats: CrowdFrameStats::default(),
            bounds: None,
            shadows: false,
        };
        crowd.ensure_samples(device, 1);
        crowd
    }

    /// Crée au besoin les pipelines de la passe principale pour `samples` échantillons.
    pub(crate) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if self.main_pipelines.iter().any(|(n, _, _)| *n == samples) {
            return;
        }
        let shared = || {
            let (device, layout) = (device.clone(), self.main_layout.clone());
            (device, layout, self.shader.clone())
        };
        let options = wgpu::PipelineCompilationOptions::default;
        let (gpu, layout, shader) = shared();
        let mesh = Later::new(move || {
            pipeline(
                &gpu,
                ("se_render.crowd_mesh_pipeline", samples),
                &layout,
                wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_crowd"),
                    compilation_options: options(),
                    buffers: &crowd_vertex_layouts(),
                },
                Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_crowd"),
                    compilation_options: options(),
                    targets: &scene_targets(
                        Some(wgpu::BlendState::ALPHA_BLENDING),
                        SceneWrite::Surface,
                    ),
                }),
                wgpu::DepthBiasState::default(),
            )
        });
        let (gpu, layout, shader) = shared();
        let impostor = Later::new(move || {
            pipeline(
                &gpu,
                ("se_render.crowd_impostor_pipeline", samples),
                &layout,
                wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_impostor"),
                    compilation_options: options(),
                    buffers: &[Some(instance_layout())],
                },
                Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_impostor"),
                    compilation_options: options(),
                    // Les imposteurs n'ont pas de normale : celles du fond restent.
                    targets: &scene_targets(
                        Some(wgpu::BlendState::ALPHA_BLENDING),
                        SceneWrite::Flat,
                    ),
                }),
                wgpu::DepthBiasState::default(),
            )
        });
        self.main_pipelines.push((samples, mesh, impostor));
    }

    /// Ajoute à `jobs` les pipelines pas encore créés.
    pub(crate) fn plan(&self, jobs: &mut Vec<Job>) {
        for (_, mesh, impostor) in &self.main_pipelines {
            mesh.plan(jobs);
            impostor.plan(jobs);
        }
    }

    /// Réglages courants.
    #[must_use]
    pub fn config(&self) -> &CrowdConfig {
        &self.config
    }

    /// Phase 105 : la prochaine image choisit ses niveaux sans regarder la précédente.
    pub(crate) fn forget_levels(&mut self) {
        self.planner.forget_levels();
    }

    /// Change les réglages (pris en compte à la prochaine image).
    pub fn set_config(&mut self, config: CrowdConfig) {
        self.config = config;
    }

    /// Statistiques de la dernière image préparée.
    #[must_use]
    pub fn stats(&self) -> &CrowdFrameStats {
        &self.stats
    }

    /// Nombre de modèles de foule chargés.
    #[must_use]
    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// Nom du modèle `id` (chemin d'origine).
    #[must_use]
    pub fn model_name(&self, id: CrowdModelId) -> Option<&str> {
        self.models.get(id.0 as usize).map(|m| m.name.as_str())
    }

    /// Triangles des niveaux LOD 0, 1, 2 du modèle `id`.
    #[must_use]
    pub fn lod_triangles(&self, id: CrowdModelId) -> Option<[u32; 3]> {
        self.models.get(id.0 as usize).map(|m| m.triangles)
    }

    /// Indice du clip `name` du modèle `id`.
    ///
    /// # Errors
    /// [`RenderError::Model`] avec les clips existants, ou [`RenderError::UnknownModel`].
    pub fn clip_index(&self, id: CrowdModelId, name: &str) -> Result<usize, RenderError> {
        let model = self.model(id)?;
        model
            .clip_names
            .iter()
            .position(|c| c == name)
            .ok_or_else(|| {
                model_error(
                    &model.name,
                    format!(
                        "animation « {name} » introuvable ; animations : {}",
                        model.clip_names.join(", ")
                    ),
                )
            })
    }

    fn model(&self, id: CrowdModelId) -> Result<&CrowdGpuModel, RenderError> {
        self.models
            .get(id.0 as usize)
            .ok_or_else(|| RenderError::UnknownModel {
                requested: id.0,
                existing: format_ids(0..self.models.len() as u32),
            })
    }

    /// Charge un personnage de foule : `lods[0]` complet (avec ses équipements déjà fusionnés
    /// par [`ModelData::merge_parts`]), puis les niveaux simplifiés. Les niveaux manquants
    /// (jusqu'à 3) sont générés par [`ModelData::simplified`]. Pré-calcule la texture
    /// d'animation et l'atlas d'imposteurs (rendu hors écran par le moteur).
    ///
    /// # Errors
    /// [`RenderError::Model`] : aucun niveau, pas de squelette, squelettes différents entre
    /// niveaux (avec les os de chacun), texture trop grande.
    pub(crate) fn load_model(
        &mut self,
        gpu: &GpuContext,
        name: &str,
        lods: &[ModelData],
    ) -> Result<CrowdModelId, RenderError> {
        let model = self.builder().build(gpu, name, lods)?;
        Ok(self.add_model(model))
    }

    /// De quoi préparer des modèles de foule sur un autre fil que celui de l'image.
    #[must_use]
    pub(crate) fn builder(&self) -> CrowdBuilder {
        CrowdBuilder {
            model_layout: self.model_layout.clone(),
            sampler: self.sampler.clone(),
            photographer: None,
        }
    }

    /// Ajoute un modèle préparé par [`CrowdBuilder::build`] avec le même contexte GPU.
    pub(crate) fn add_model(&mut self, model: CrowdModel) -> CrowdModelId {
        let id = CrowdModelId(self.models.len() as u32);
        self.models.push(model.0);
        id
    }

    /// Choisit les niveaux, remplit le tampon d'instances et prépare les appels de dessin.
    /// Aucune pose n'est calculée sur le CPU.
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`] si un agent référence un modèle non chargé.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        aspect: f32,
    ) -> Result<(), RenderError> {
        let start = Instant::now();
        let poses_before = super::Skeleton::cpu_pose_samples();
        self.draws.clear();
        self.bounds = None;
        let mut stats = CrowdFrameStats::default();
        if let Some(bad) = frame
            .crowd
            .iter()
            .find(|a| a.model.0 as usize >= self.models.len())
        {
            return Err(RenderError::UnknownModel {
                requested: bad.model.0,
                existing: format_ids(0..self.models.len() as u32),
            });
        }
        let models = &self.models;
        let config = self.config;
        let planned = self.planner.plan(
            frame.crowd,
            |id| models.get(id.0 as usize).map(|m| m.shape),
            &frame.camera,
            aspect,
            &config,
            &mut stats,
        );
        // Tri par (modèle, niveau) en un passage : comptage puis placement.
        let buckets = self.models.len() * CROWD_LEVELS;
        let mut counts = vec![0u32; buckets];
        for p in &planned {
            let agent = &frame.crowd[p.agent];
            counts[agent.model.0 as usize * CROWD_LEVELS + p.level as usize] += 1;
        }
        let mut offsets = vec![0u32; buckets];
        let mut acc = 0;
        for (offset, count) in offsets.iter_mut().zip(&counts) {
            *offset = acc;
            acc += count;
        }
        let zero = CrowdInstanceRaw {
            model: [[0.0; 4]; 4],
            tint: [0.0; 4],
            anim: [0.0; 4],
            frames: [0; 4],
            colors: [0; 4],
        };
        let mut raw = vec![zero; planned.len()];
        let mut cursor = offsets.clone();
        let mut bounds: Option<(Vec3, Vec3)> = None;
        for p in &planned {
            let agent = &frame.crowd[p.agent];
            let model = &self.models[agent.model.0 as usize];
            let bucket = agent.model.0 as usize * CROWD_LEVELS + p.level as usize;
            let (f0, f1, blend) = model.anim.frame_rows(agent.clip, p.time, agent.looping);
            let tint = if config.debug_colors {
                let [r, g, b, _] = if agent.priority {
                    DEBUG_FRIEND_COLOR
                } else {
                    DEBUG_LEVEL_COLORS[p.level as usize]
                };
                // Alpha 2 : le shader remplace la couleur des matériaux.
                [r, g, b, 2.0]
            } else {
                agent.tint
            };
            raw[cursor[bucket] as usize] = CrowdInstanceRaw {
                model: agent.transform.to_cols_array_2d(),
                tint,
                anim: [blend, p.fade, 0.0, 0.0],
                frames: [
                    f0,
                    f1,
                    model.anim.impostor_row(agent.clip, p.time, agent.looping),
                    0,
                ],
                colors: if config.debug_colors {
                    [0; 4]
                } else {
                    agent.colors
                },
            };
            cursor[bucket] += 1;
            if (p.level as usize) < IMPOSTOR_LEVEL {
                let c = agent.transform.transform_point3(model.shape.center);
                let r = Vec3::splat(model.shape.radius);
                bounds = Some(match bounds {
                    None => (c - r, c + r),
                    Some((lo, hi)) => (lo.min(c - r), hi.max(c + r)),
                });
            }
        }
        if raw.len() > self.instance_capacity {
            self.instance_capacity = raw.len().next_power_of_two();
            self.instances = instance_buffer(&gpu.device, self.instance_capacity);
        }
        if !raw.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&raw));
        }
        self.shadows = config.shadows && frame.light.shadows && bounds.is_some();
        for (bucket, (&offset, &count)) in offsets.iter().zip(&counts).enumerate() {
            if count == 0 {
                continue;
            }
            let (model, level) = (bucket / CROWD_LEVELS, bucket % CROWD_LEVELS);
            self.draws.push((model, level, offset..offset + count));
            stats.draw_calls += 1;
            if level < IMPOSTOR_LEVEL {
                if self.shadows {
                    stats.draw_calls += 1;
                }
                stats.triangles +=
                    u64::from(self.models[model].triangles[level]) * u64::from(count);
            } else {
                stats.triangles += 2 * u64::from(count);
            }
        }
        self.bounds = bounds;
        stats.cpu_pose_samples = super::Skeleton::cpu_pose_samples() - poses_before;
        stats.cpu_ms = start.elapsed().as_secs_f32() * 1000.0;
        self.stats = stats;
        Ok(())
    }

    /// Boîte englobante (monde) des personnages dessinés en maillage (cadrage de l'ombre).
    #[must_use]
    pub(crate) fn shape(&self, id: CrowdModelId) -> Option<CrowdShape> {
        self.models.get(id.0 as usize).map(|m| m.shape)
    }

    pub(crate) fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.bounds
    }

    /// `true` si des personnages projettent une ombre à cette image.
    #[must_use]
    pub(crate) fn casts_shadows(&self) -> bool {
        self.shadows
    }

    /// Passe d'ombre : un appel par (modèle, niveau en maillage).
    pub(crate) fn draw_shadow(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (shadow_group, offset): (&wgpu::BindGroup, u32),
    ) {
        if !self.shadows {
            return;
        }
        pass.set_pipeline(&self.shadow_pipeline);
        // Décalage dynamique : matrice de la cascade dessinée.
        pass.set_bind_group(0, shadow_group, &[offset]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for (model, level, range) in &self.draws {
            if *level >= IMPOSTOR_LEVEL {
                continue;
            }
            let Some(model) = self.models.get(*model) else {
                continue;
            };
            if let Some(lod) = model.lods.get(*level) {
                pass.set_bind_group(1, &model.group, &[]);
                pass.set_vertex_buffer(0, lod.vertices.slice(..));
                pass.set_index_buffer(lod.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..lod.index_count, 0, range.clone());
            }
        }
    }

    /// Passe principale : maillages (un appel par modèle et par LOD) puis imposteurs (un appel
    /// par modèle).
    pub(crate) fn draw_main(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scene_group: &wgpu::BindGroup,
        samples: u32,
    ) {
        let Some((_, mesh_pipeline, impostor_pipeline)) =
            self.main_pipelines.iter().find(|(n, _, _)| *n == samples)
        else {
            return;
        };
        if self.draws.is_empty() {
            return;
        }
        // Emplacement 0 : vue de la caméra principale.
        pass.set_bind_group(0, scene_group, &[0]);
        for (model, level, range) in &self.draws {
            let Some(model) = self.models.get(*model) else {
                continue;
            };
            pass.set_bind_group(1, &model.group, &[]);
            if *level == IMPOSTOR_LEVEL {
                pass.set_pipeline(impostor_pipeline.get());
                pass.set_vertex_buffer(0, self.instances.slice(..));
                pass.draw(0..6, range.clone());
            } else if let Some(lod) = model.lods.get(*level) {
                pass.set_pipeline(mesh_pipeline.get());
                pass.set_vertex_buffer(0, lod.vertices.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(..));
                pass.set_index_buffer(lod.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..lod.index_count, 0, range.clone());
            }
        }
    }
}

/// Pré-rend l'atlas d'imposteurs : [`IMPOSTOR_ANGLES`] angles × (repos + images de chaque
/// clip), avec un [`Renderer3d`] temporaire (le moteur se photographie lui-même). Renvoie la
/// texture et le cadre du billboard (demi-largeur, bas, haut).
/// Couleurs du masque des emplacements (émissives) : peau rouge, haut vert, bas bleu,
/// cheveux blanc.
const SLOT_MASK: [[f32; 3]; 4] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 1.0, 1.0],
];

/// Copie du modèle où chaque matériau recolorable émet la couleur de son emplacement et les
/// autres restent noirs : l'atlas obtenu dit, pixel par pixel, quel emplacement recolorer.
fn look_mask_model(model: &ModelData) -> ModelData {
    let mut mask = model.clone();
    for m in &mut mask.materials {
        let slot = look_slot_of(&m.name) as usize;
        m.base_color = [0.0, 0.0, 0.0, 1.0];
        m.base_color_texture = None;
        m.metallic = 0.0;
        m.roughness = 1.0;
        m.emissive = slot
            .checked_sub(1)
            .and_then(|i| SLOT_MASK.get(i))
            .copied()
            .unwrap_or([0.0; 3]);
    }
    mask
}

/// Luminance moyenne (linéaire) des matériaux de chaque emplacement ; 0,5 si aucun.
fn slot_luminance(model: &ModelData) -> [f32; 4] {
    let mut sum = [0.0_f32; 4];
    let mut count = [0u32; 4];
    for m in &model.materials {
        if let Some(i) = (look_slot_of(&m.name) as usize).checked_sub(1) {
            let [r, g, b, _] = m.base_color;
            sum[i] += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            count[i] += 1;
        }
    }
    std::array::from_fn(|i| {
        if count[i] == 0 {
            0.5
        } else {
            (sum[i] / count[i] as f32).max(0.02)
        }
    })
}

/// Format des atlas d'imposteurs.
const IMPOSTOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn bake_impostors(
    gpu: &GpuContext,
    renderer: &mut Renderer3d,
    model: &ModelData,
    anim: &BakedAnimation,
    (min, max): (Vec3, Vec3),
) -> Result<(wgpu::Texture, [f32; 4]), RenderError> {
    const FORMAT: wgpu::TextureFormat = IMPOSTOR_FORMAT;
    let (tw, th) = IMPOSTOR_TILE;
    let margin = (max.y - min.y) * 0.06;
    let bottom = min.y - margin;
    let top = max.y + margin;
    let height = top - bottom;
    let half_width = height * tw as f32 / th as f32 * 0.5;
    let rows = anim.impostor_rows.max(1);
    let device = &gpu.device;
    let atlas = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.crowd_impostor_atlas"),
        size: wgpu::Extent3d {
            width: IMPOSTOR_ANGLES * tw,
            height: rows * th,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let tile = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.crowd_impostor_tile"),
        size: wgpu::Extent3d {
            width: tw,
            height: th,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let tile_view = tile.create_view(&wgpu::TextureViewDescriptor::default());
    let id = renderer.load_model(gpu, model)?;
    // (ligne de l'atlas, clip, temps)
    let mut cells: Vec<(u32, Option<usize>, f32)> = vec![(0, None, 0.0)];
    for (index, clip) in anim.clips.iter().enumerate() {
        if let Some(first) = clip.impostor_row {
            for f in 0..super::crowd::IMPOSTOR_FRAMES {
                let t = clip.duration * (f as f32 + 0.5) / super::crowd::IMPOSTOR_FRAMES as f32;
                cells.push((first + f, Some(index), t));
            }
        }
    }
    let distance = 40.0;
    let center = Vec3::new(0.0, (bottom + top) * 0.5, 0.0);
    let base_light = DirectionalLight::default();
    for (row, clip, time) in cells {
        let instance = ModelInstance {
            pose: Some(AnimationPose {
                clip,
                time,
                looping: true,
            }),
            ..ModelInstance::new(id, Mat4::IDENTITY)
        };
        let instances = [instance];
        for angle in 0..IMPOSTOR_ANGLES {
            let azimuth = angle as f32 / IMPOSTOR_ANGLES as f32 * std::f32::consts::TAU;
            let rotation = glam::Quat::from_rotation_y(azimuth);
            let eye = center + rotation * Vec3::Z * distance;
            let camera = Camera3d {
                position: eye,
                target: center,
                up: Vec3::Y,
                fov_y: 2.0 * (height * 0.5 / distance).atan(),
                near: distance - 5.0,
                far: distance + 5.0,
                off_axis: None,
            };
            // La lumière tourne avec la caméra : l'imposteur est éclairé de la même façon
            // quel que soit l'angle de vue.
            let light = DirectionalLight {
                direction: rotation * base_light.direction,
                shadows: false,
                ..base_light
            };
            // Sans post-traitement ni tone mapping : l'atlas garde la couleur linéaire et la
            // transparence du fond ; la passe HDR et le post-traitement de la scène s'en chargent.
            let frame = Frame3d {
                light,
                clear_color: [0.0; 4],
                post: PostSettings {
                    tonemap: Tonemap::None,
                    ..PostSettings::off()
                },
                ..Frame3d::new(camera, &instances)
            };
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.crowd_impostor_bake"),
            });
            renderer.draw(gpu, &mut encoder, &tile_view, (tw, th), &frame)?;
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tile,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &atlas,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: angle * tw,
                        y: row * th,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: tw,
                    height: th,
                    depth_or_array_layers: 1,
                },
            );
            gpu.queue.submit([encoder.finish()]);
        }
    }
    Ok((atlas, [half_width, bottom, top, 0.0]))
}

/// Modèle de foule prêt, à donner à [`Renderer3d::add_crowd_model`].
pub struct CrowdModel(CrowdGpuModel);

/// Prépare des modèles de foule, au besoin sur un autre fil que celui de l'image : lecture des
/// animations, niveaux de détail et images des personnages lointains.
pub struct CrowdBuilder {
    model_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Moteur 3D qui photographie les personnages. Le créer coûte plus que tout le reste : il
    /// sert à tous les modèles.
    photographer: Option<Renderer3d>,
}

impl CrowdBuilder {
    /// Comme [`Self::build`], pendant que le jeu tourne : un quart des cœurs au plus.
    ///
    /// # Errors
    /// Voir [`Self::build`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn build_beside_game(
        &mut self,
        gpu: &GpuContext,
        name: &str,
        lods: &[ModelData],
    ) -> Result<CrowdModel, RenderError> {
        super::pipelines::on_few_threads(|| self.build(gpu, name, lods))
    }

    /// Prépare un modèle de foule ; voir [`Renderer3d::load_crowd_model`].
    ///
    /// # Errors
    /// Les mêmes que [`Renderer3d::load_crowd_model`].
    pub fn build(
        &mut self,
        gpu: &GpuContext,
        name: &str,
        lods: &[ModelData],
    ) -> Result<CrowdModel, RenderError> {
        let Some(full) = lods.first() else {
            return Err(model_error(
                name,
                "aucun niveau de détail fourni (au moins le modèle complet)".to_owned(),
            ));
        };
        let mut levels: Vec<ModelData> = lods.iter().take(MESH_LEVELS).cloned().collect();
        while levels.len() < MESH_LEVELS {
            let ratio = if levels.len() == 1 { 0.3 } else { 0.08 };
            levels.push(full.simplified(ratio));
        }
        let reference = joint_names(&full.skeleton);
        for (level, model) in levels.iter().enumerate().skip(1) {
            let joints = joint_names(&model.skeleton);
            if joints != reference {
                return Err(model_error(
                    &model.origin,
                    format!(
                        "LOD {level} : os [{}] différents de ceux du LOD 0 [{}] ; tous les \
                         niveaux doivent partager le même squelette",
                        joints.join(", "),
                        reference.join(", ")
                    ),
                ));
            }
        }
        let device = &gpu.device;
        let max = gpu.max_texture_size();
        let anim = BakedAnimation::bake(&full.skeleton, max, max / IMPOSTOR_TILE.1)?;

        // Table des matériaux (tous niveaux) et couches de textures.
        let mut materials = Vec::new();
        let mut layers: Vec<u8> = Vec::new();
        let mut layer_count = 0u32;
        let mut gpu_lods = Vec::with_capacity(MESH_LEVELS);
        let mut triangles = [0u32; MESH_LEVELS];
        for (level, model) in levels.iter().enumerate() {
            let layer_offset = layer_count;
            for image in &model.images {
                layers.extend(resize_layer(image, CROWD_TEXTURE_SIZE));
                layer_count += 1;
            }
            let material_offset = materials.len() as u32;
            materials.extend(model.materials.iter().enumerate().map(|(index, m)| {
                // De loin, chaque carte compte pour sa moyenne.
                let average = model.average_material(index);
                CrowdMaterialRaw {
                    base_color: m.base_color,
                    emissive: [
                        average.emissive[0],
                        average.emissive[1],
                        average.emissive[2],
                        m.base_color_texture
                            .map_or(-1.0, |i| (layer_offset + i as u32) as f32),
                    ],
                    params: [
                        average.metallic,
                        average.roughness,
                        look_slot_of(&m.name) as f32,
                        0.0,
                    ],
                }
            }));
            let (vertices, indices) = flatten_lod(model, material_offset)?;
            triangles[level] = (indices.len() / 3) as u32;
            gpu_lods.push(GpuLod {
                vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.crowd_vertices"),
                    contents: bytemuck::cast_slice(&vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.crowd_indices"),
                    contents: bytemuck::cast_slice(&indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
                index_count: indices.len() as u32,
            });
        }
        if layer_count == 0 {
            layers = vec![255; (CROWD_TEXTURE_SIZE * CROWD_TEXTURE_SIZE * 4) as usize];
            layer_count = 1;
        }
        let layer_limit = device.limits().max_texture_array_layers;
        if layer_count > layer_limit {
            return Err(model_error(
                name,
                format!("{layer_count} textures ; le GPU en accepte {layer_limit} par modèle"),
            ));
        }
        let anim_texture = device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("se_render.crowd_anim"),
                size: wgpu::Extent3d {
                    width: anim.width,
                    height: anim.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&anim.texels),
        );
        let material_textures = device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("se_render.crowd_material_textures"),
                size: wgpu::Extent3d {
                    width: CROWD_TEXTURE_SIZE,
                    height: CROWD_TEXTURE_SIZE,
                    depth_or_array_layers: layer_count,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &layers,
        );
        let (bounds_min, bounds_max) = full
            .bounds()
            .unwrap_or((Vec3::ZERO, Vec3::new(0.5, 1.8, 0.5)));
        let photographer = match &mut self.photographer {
            Some(ready) => ready,
            none => none.insert(Renderer3d::new(gpu, IMPOSTOR_FORMAT)?),
        };
        let bounds = (bounds_min, bounds_max);
        let (atlas, billboard) = bake_impostors(gpu, photographer, full, &anim, bounds)?;
        // Masque des emplacements recolorables (phase 81) : même cadrage, matériaux émissifs.
        let mask = look_mask_model(full);
        let (mask_atlas, _) = bake_impostors(gpu, photographer, &mask, &anim, bounds)?;
        let slot_luma = slot_luminance(full);
        let uniform = CrowdModelUniform {
            dims: [
                anim.width,
                anim.joint_count,
                IMPOSTOR_ANGLES,
                anim.impostor_rows,
            ],
            billboard,
            slot_luma,
        };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.crowd_model_uniform"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let materials = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.crowd_materials"),
            contents: bytemuck::cast_slice(&materials),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let views = [
            anim_texture.create_view(&wgpu::TextureViewDescriptor::default()),
            material_textures.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
            atlas.create_view(&wgpu::TextureViewDescriptor::default()),
            mask_atlas.create_view(&wgpu::TextureViewDescriptor::default()),
        ];
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.crowd_model_group"),
            layout: &self.model_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: materials.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&views[2]),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&views[3]),
                },
            ],
        });
        let center = (bounds_min + bounds_max) * 0.5;
        Ok(CrowdModel(CrowdGpuModel {
            name: name.to_owned(),
            lods: gpu_lods,
            group,
            clip_names: full.skeleton.clips.iter().map(|c| c.name.clone()).collect(),
            anim,
            shape: CrowdShape {
                height: (bounds_max.y - bounds_min.y).max(0.1),
                center,
                // Marge pour les membres en mouvement.
                radius: (bounds_max - bounds_min).length() * 0.6,
            },
            triangles,
            _textures: vec![anim_texture, material_textures, atlas],
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn gpu_layouts_have_expected_sizes() {
        assert_eq!(std::mem::size_of::<CrowdVertex>(), 56);
        assert_eq!(std::mem::size_of::<CrowdInstanceRaw>(), 128);
        assert_eq!(std::mem::size_of::<CrowdModelUniform>(), 48);
        assert_eq!(std::mem::size_of::<CrowdMaterialRaw>(), 48);
    }

    /// Un seul moteur photographie tous les personnages : les images sont celles que donnait un
    /// moteur neuf pour chacune, à l'octet près.
    #[test]
    fn one_photographer_gives_the_same_pictures_as_a_new_one_each_time() {
        let Ok(gpu) = GpuContext::new_headless() else {
            assert_ne!(std::env::var("SE_REQUIRE_GPU").as_deref(), Ok("1"));
            eprintln!("pas de GPU : test ignoré");
            return;
        };
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
        let load = |name: &str| ModelData::from_glb_file(assets.join(name)).unwrap();
        let plain = load("personnage_lod0.glb");
        let dressed = plain.merge_parts(&[load("chapeau.glb")]).unwrap();
        let mask = look_mask_model(&dressed);
        let max = gpu.max_texture_size();
        let anim = BakedAnimation::bake(&plain.skeleton, max, max / IMPOSTOR_TILE.1).unwrap();
        let mut shared = Renderer3d::new(&gpu, IMPOSTOR_FORMAT).unwrap();
        for model in [&plain, &mask, &dressed, &plain] {
            let mut fresh = Renderer3d::new(&gpu, IMPOSTOR_FORMAT).unwrap();
            let [a, b] = [&mut shared, &mut fresh].map(|renderer| {
                let bounds = model.bounds().unwrap();
                let (atlas, _) = bake_impostors(&gpu, renderer, model, &anim, bounds).unwrap();
                crate::offscreen::read_texture(&gpu, &atlas).unwrap()
            });
            assert!(a.rgba().iter().any(|v| *v != 0), "atlas vide");
            assert!(a.rgba() == b.rgba(), "image différente");
        }
    }
}
