//! Partie GPU de Maille : tampons par modèle, parcours hiérarchique en compute, rastérisation
//! logicielle des petits triangles, dessin indirect des gros clusters, streaming des niveaux.

use crate::three::pipelines::{ComputePipeline, RenderPipeline};
use crate::three::renderer::CLOUD_BINDINGS;
use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use super::hzb::Hzb;
use super::proxy::{NearCache, NearGrid, NearInstance};
use super::{MailleMesh, NEAR_LIMIT};
use crate::error::format_ids;
use crate::three::post::{SceneWrite, scene_targets};
use crate::{Camera3d, DirectionalLight, GpuContext, RenderError};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Compteurs par modèle (voir `common.wgsl`).
const COUNTERS: usize = 24;
const COUNTER_TEMPLATE: [u32; COUNTERS] = [
    0, 0, 0, 0, 384, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 384, 0, 0, 0,
];
/// Stockages par étape exigés par Maille (au-delà des 4 garantis partout).
pub const REQUIRED_STORAGE_BUFFERS: u32 = 9;

/// Identifiant d'un modèle Maille.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MailleModelId(pub u32);

/// Une occurrence : transformation (rotation, échelle uniforme, translation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MailleInstance {
    /// Repère du modèle → monde.
    pub transform: Mat4,
}

impl MailleInstance {
    /// Occurrence en `position`, tournée de `yaw` autour de Y, d'échelle `scale`.
    #[must_use]
    pub fn new(position: Vec3, yaw: f32, scale: f32) -> Self {
        Self {
            transform: Mat4::from_scale_rotation_translation(
                Vec3::splat(scale),
                glam::Quat::from_rotation_y(yaw),
                position,
            ),
        }
    }
}

/// Réglages d'un modèle Maille.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MailleSettings {
    /// Erreur projetée tolérée, en pixels (1 = pas de saut visible).
    pub threshold: f32,
    /// Rayon à l'écran (px) sous lequel un cluster passe en rastérisation logicielle
    /// (0 = tout en matériel).
    pub software_radius: f32,
    /// Streaming des niveaux fins selon la distance (sinon tout est résident).
    pub streaming: bool,
    /// Clusters visibles au plus par liste (matérielle, logicielle).
    pub visible_capacity: u32,
    /// Phase 73 : force du vent (0 = rigide). Le balancement croît avec le carré de la
    /// hauteur rapportée à [`Self::wind_height`].
    pub wind: f32,
    /// Phase 73 : hauteur de référence du balancement (mètres, repère du modèle).
    pub wind_height: f32,
    /// Deux faces (feuilles, tissus) ; sinon les faces arrière sont éliminées (deux fois
    /// moins de triangles pour un objet fermé).
    pub double_sided: bool,
    /// Phase 73 : le modèle projette son ombre (soleil).
    pub shadows: bool,
    /// Phase 73 : rayon à l'écran (px) sous lequel une occurrence entière est remplacée par
    /// son niveau le plus haut (volume des modèles faits par
    /// [`MailleMesh::from_lod_mesh_with_volume`]) ; 0 = jamais (erreur stricte).
    pub volume_radius: f32,
    /// Phase 73 : nœuds et clusters cachés derrière la profondeur de l'image précédente
    /// éliminés (pyramide de profondeur).
    pub occlusion: bool,
    /// Phase 73 : au-delà de cette distance (mètres, position de l'occurrence), l'occurrence
    /// n'est pas dessinée (forêt hybride : imposteurs de la phase 21 plus loin, voir
    /// `FieldSettings::near_cutoff`). 0 = sans limite.
    pub max_distance: f32,
}

impl Default for MailleSettings {
    fn default() -> Self {
        Self {
            threshold: 1.0,
            software_radius: 10.0,
            streaming: true,
            visible_capacity: 1 << 18,
            wind: 0.0,
            wind_height: 1.0,
            double_sided: false,
            shadows: true,
            volume_radius: 0.0,
            occlusion: true,
            max_distance: 0.0,
        }
    }
}

/// Bilan de Maille.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MailleStats {
    /// Modèles chargés.
    pub models: usize,
    /// Occurrences au total.
    pub instances: usize,
    /// Triangles de la scène à pleine précision (occurrences × triangles du niveau 0).
    pub scene_triangles: u64,
    /// Octets de géométrie présents sur le GPU (sommets + indices résidents).
    pub resident_bytes: u64,
    /// Octets de géométrie de tous les niveaux (si tout était résident).
    pub total_bytes: u64,
    /// Niveau résident le plus fin, par modèle.
    pub resident_levels: Vec<u32>,
    /// Dernière image (relue par [`MailleRenderer::read_frame_stats`]) : triangles dessinés.
    pub drawn_triangles: u64,
    /// Dernière image : triangles rastérisés en logiciel.
    pub software_triangles: u64,
    /// Dernière image : clusters dessinés en matériel.
    pub hardware_clusters: u64,
    /// Dernière image : clusters rastérisés en logiciel.
    pub software_clusters: u64,
    /// Dernière image : nœuds de la coupe.
    pub nodes: u64,
    /// Dernière image : une file ou une liste a débordé (précision réduite).
    pub overflow: bool,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    planes: [[f32; 4]; 6],
    view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    lod: [f32; 4],
    screen: [f32; 4],
    info: [u32; 4],
    info2: [u32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    ambient: [f32; 4],
    wind: [f32; 4],
    flags: [u32; 4],
    prev_view_proj: [[f32; 4]; 4],
    occlusion: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuNode {
    sphere: [f32; 4],
    error: f32,
    level: u32,
    first_child: u32,
    child_count: u32,
    first_cluster: u32,
    cluster_count: u32,
    pad: [u32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuCluster {
    sphere: [f32; 4],
    first_index: u32,
    triangles: u32,
    level: u32,
    pad: u32,
}

/// Vue de la scène pour une image.
#[derive(Debug, Clone, Copy)]
pub struct MailleView<'a> {
    /// Caméra.
    pub camera: &'a Camera3d,
    /// Taille de l'image rendue (pixels).
    pub size: (u32, u32),
    /// Soleil.
    pub light: &'a DirectionalLight,
    /// Vent (X, Z) en m/s et temps (secondes), phase 73.
    pub wind: (glam::Vec2, f32),
}

struct Model {
    mesh: Arc<MailleMesh>,
    settings: MailleSettings,
    instances: Vec<MailleInstance>,
    instance_buffer: wgpu::Buffer,
    nodes: wgpu::Buffer,
    clusters: wgpu::Buffer,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    resident_level: u32,
    counters: wgpu::Buffer,
    indirect: wgpu::Buffer,
    visible: wgpu::Buffer,
    params: wgpu::Buffer,
    sw_base: u32,
    groups: Option<ModelGroups>,
    /// Boîte englobante des occurrences (monde).
    bounds: Option<(Vec3, Vec3)>,
    /// Caméra et échelle du dernier calcul de streaming (refait seulement si la caméra bouge).
    streamed_from: Option<(Vec3, f32)>,
    /// Grille des occurrences (recherche de celles proches de la caméra).
    grid: NearGrid,
}

struct ModelGroups {
    cull: [wgpu::BindGroup; 2],
    args: [wgpu::BindGroup; 2],
    raster: wgpu::BindGroup,
    draw: wgpu::BindGroup,
}

struct Pipelines {
    init: ComputePipeline,
    args: ComputePipeline,
    traverse: ComputePipeline,
    finalize: ComputePipeline,
    raster_depth: ComputePipeline,
    raster_id: ComputePipeline,
}

/// Géométrie virtualisée (voir le module).
pub struct MailleRenderer {
    supported: bool,
    pipelines: Option<Pipelines>,
    draw_shader: Option<wgpu::ShaderModule>,
    draw_layout: Option<wgpu::PipelineLayout>,
    /// Pipelines (matériel une face, matériel deux faces, résolution) par nombre
    /// d'échantillons MSAA.
    draw_pipelines: Vec<(u32, [RenderPipeline; 3])>,
    /// Phase 73 : passe d'ombre du soleil.
    shadow_pipeline: Option<RenderPipeline>,
    cull_layout: Option<wgpu::BindGroupLayout>,
    args_layout: Option<wgpu::BindGroupLayout>,
    raster_layout: Option<wgpu::BindGroupLayout>,
    draw_group_layout: Option<wgpu::BindGroupLayout>,
    dirs: [wgpu::Buffer; 2],
    queues: [wgpu::Buffer; 2],
    queue_capacity: u32,
    counter_template: wgpu::Buffer,
    vis: wgpu::Buffer,
    /// Vent local (phase 158).
    wind: wgpu::Buffer,
    vis_size: (u32, u32),
    models: Vec<(MailleModelId, Model)>,
    next_id: u32,
    active: bool,
    /// Change quand un modèle ou ses occurrences changent (Lueur, ray tracing).
    version: u64,
    near: NearCache,
    /// Phase 73 : pyramide de profondeur de l'image précédente.
    hzb: Option<Hzb>,
    /// Vue-projection de l'image en cours (pour la pyramide construite après elle).
    frame_view_proj: Mat4,
}

fn storage(
    binding: u32,
    read_only: bool,
    stages: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn uniform(binding: u32, stages: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// Vent local et balancement des modèles, pour un shader qui place des sommets.
fn wind_block(group: u32, binding: u32) -> String {
    format!(
        "{}\n{}",
        super::super::wind_map::shader_block(group, binding),
        include_str!("wind.wgsl")
    )
}

fn entries<'a>(buffers: &[&'a wgpu::Buffer]) -> Vec<wgpu::BindGroupEntry<'a>> {
    buffers
        .iter()
        .enumerate()
        .map(|(i, b)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: b.as_entire_binding(),
        })
        .collect()
}

fn shader(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    let source = format!("{}\n{}", include_str!("common.wgsl"), body);
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

fn compute(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> ComputePipeline {
    crate::three::pipelines::compute(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: Some("se_render.maille_compute"),
            layout: Some(layout),
            module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        },
    )
}

/// Plans du cône de vue (normales vers l'intérieur, normalisées), profondeur 0..1.
fn frustum_planes(view_proj: Mat4) -> [[f32; 4]; 6] {
    let r0 = view_proj.row(0);
    let r1 = view_proj.row(1);
    let r2 = view_proj.row(2);
    let r3 = view_proj.row(3);
    [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2].map(|p: Vec4| {
        let len = p.truncate().length().max(1e-6);
        (p / len).to_array()
    })
}

fn pack_vertices(mesh: &MailleMesh, end: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(end * 5);
    for v in &mesh.vertices[..end] {
        let n = Vec3::from(v.normal);
        let q = ((n * 0.5 + 0.5).clamp(Vec3::ZERO, Vec3::ONE) * 1023.0)
            .round()
            .as_uvec3();
        out.extend([
            v.position[0].to_bits(),
            v.position[1].to_bits(),
            v.position[2].to_bits(),
            q.x | (q.y << 10) | (q.z << 20),
            u32::from_le_bytes(v.color),
        ]);
    }
    out
}

impl MailleRenderer {
    /// Crée les pipelines si le GPU offre assez de tampons de stockage par étape
    /// ([`REQUIRED_STORAGE_BUFFERS`]) ; sinon Maille reste désactivé (voir
    /// [`Self::is_supported`]).
    /// `scene_layout` / `shadow_layout` sont ceux du `Renderer3d` (soleil + carte d'ombre,
    /// passe d'ombre).
    #[must_use]
    pub(crate) fn new(
        gpu: &GpuContext,
        scene_layout: &wgpu::BindGroupLayout,
        shadow_layout: &wgpu::BindGroupLayout,
        wind: &wgpu::Buffer,
    ) -> Self {
        let device = &gpu.device;
        let limits = device.limits();
        let supported = limits.max_storage_buffers_per_shader_stage >= REQUIRED_STORAGE_BUFFERS
            && std::env::var("SE_MAILLE").map_or(true, |v| v != "off");
        let small = |label: &str, contents: &[u8], usage: wgpu::BufferUsages| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let dirs = [
            small(
                "se_render.maille_dir_a",
                bytemuck::cast_slice(&[1u32, 0, 0, 0]),
                wgpu::BufferUsages::UNIFORM,
            ),
            small(
                "se_render.maille_dir_b",
                bytemuck::cast_slice(&[0u32, 1, 0, 0]),
                wgpu::BufferUsages::UNIFORM,
            ),
        ];
        let queue_capacity: u32 = 1 << 20;
        let queue = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: if supported {
                    u64::from(queue_capacity) * 8
                } else {
                    16
                },
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let queues = [
            queue("se_render.maille_queue_a"),
            queue("se_render.maille_queue_b"),
        ];
        let counter_template = small(
            "se_render.maille_counter_template",
            bytemuck::cast_slice(&COUNTER_TEMPLATE),
            wgpu::BufferUsages::COPY_SRC,
        );
        let vis = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.maille_vis"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut renderer = Self {
            supported,
            pipelines: None,
            draw_shader: None,
            draw_layout: None,
            draw_pipelines: Vec::new(),
            shadow_pipeline: None,
            cull_layout: None,
            args_layout: None,
            raster_layout: None,
            draw_group_layout: None,
            dirs,
            queues,
            queue_capacity,
            counter_template,
            vis,
            wind: wind.clone(),
            vis_size: (0, 0),
            models: Vec::new(),
            next_id: 0,
            active: false,
            version: 0,
            near: NearCache::default(),
            hzb: None,
            frame_view_proj: Mat4::IDENTITY,
        };
        if supported {
            renderer.create_pipelines(device, scene_layout, shadow_layout);
        }
        renderer
    }

    fn create_pipelines(
        &mut self,
        device: &wgpu::Device,
        scene_layout: &wgpu::BindGroupLayout,
        shadow_layout: &wgpu::BindGroupLayout,
    ) {
        let c = wgpu::ShaderStages::COMPUTE;
        let cull_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.maille_cull_layout"),
            entries: &[
                uniform(0, c),
                storage(1, true, c),
                storage(2, true, c),
                storage(3, true, c),
                storage(4, true, c),
                storage(5, false, c),
                storage(6, false, c),
                storage(7, false, c),
                uniform(8, c),
            ],
        });
        let args_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.maille_args_layout"),
            entries: &[
                uniform(0, c),
                storage(6, false, c),
                uniform(8, c),
                storage(9, false, c),
            ],
        });
        let raster_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.maille_raster_layout"),
            entries: &[
                uniform(0, c),
                storage(1, true, c),
                storage(2, true, c),
                storage(3, true, c),
                storage(4, true, c),
                storage(5, true, c),
                storage(6, true, c),
                storage(7, false, c),
                uniform(8, c),
            ],
        });
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let draw_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.maille_draw_layout"),
            entries: &[
                uniform(0, vf),
                storage(1, true, vf),
                storage(2, true, vf),
                storage(3, true, vf),
                storage(4, true, vf),
                storage(5, true, vf),
                storage(6, true, wgpu::ShaderStages::FRAGMENT),
                uniform(7, vf),
            ],
        });
        let layout = |l: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.maille_pipeline_layout"),
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            })
        };
        let hzb = Hzb::new(device);
        let cull_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.maille_cull_pipeline_layout"),
            bind_group_layouts: &[Some(&cull_layout), Some(&hzb.cull_layout)],
            immediate_size: 0,
        });
        let args_pl = layout(&args_layout);
        let raster_pl = layout(&raster_layout);
        let cull_shader = shader(device, "se_render.maille_cull", include_str!("cull.wgsl"));
        let raster_shader = shader(
            device,
            "se_render.maille_raster",
            &format!(
                "{}\n{}",
                wind_block(0, 8),
                concat!(include_str!("raster.wgsl"), include_str!("vertex.wgsl"))
            ),
        );
        self.pipelines = Some(Pipelines {
            init: compute(device, &cull_pl, &cull_shader, "init_main"),
            args: compute(device, &args_pl, &cull_shader, "args_main"),
            traverse: compute(device, &cull_pl, &cull_shader, "traverse_main"),
            finalize: compute(device, &args_pl, &cull_shader, "finalize_main"),
            raster_depth: compute(device, &raster_pl, &raster_shader, "raster_depth"),
            raster_id: compute(device, &raster_pl, &raster_shader, "raster_id"),
        });
        self.draw_shader = Some(shader(
            device,
            "se_render.maille_draw",
            &format!(
                "{}\n{}\n{}\n{}\n{}\n{}",
                crate::three::baked::scene_light_source(),
                super::super::lueur::pbr_block(),
                crate::three::clouds::data_source(0, CLOUD_BINDINGS),
                wind_block(1, 7),
                include_str!("draw.wgsl"),
                include_str!("vertex.wgsl")
            ),
        ));
        self.draw_layout = Some(
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.maille_draw_pipeline_layout"),
                bind_group_layouts: &[Some(scene_layout), Some(&draw_group_layout)],
                immediate_size: 0,
            }),
        );
        let shadow_shader = shader(
            device,
            "se_render.maille_shadow",
            &format!(
                "{}\n{}",
                wind_block(1, 7),
                concat!(include_str!("shadow.wgsl"), include_str!("vertex.wgsl"))
            ),
        );
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.maille_shadow_layout"),
            bind_group_layouts: &[Some(shadow_layout), Some(&draw_group_layout)],
            immediate_size: 0,
        });
        self.shadow_pipeline = Some(crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.maille_shadow"),
                layout: Some(&shadow_layout),
                vertex: wgpu::VertexState {
                    module: &shadow_shader,
                    entry_point: Some("vs_shadow"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            },
        ));
        self.hzb = Some(hzb);
        self.cull_layout = Some(cull_layout);
        self.args_layout = Some(args_layout);
        self.raster_layout = Some(raster_layout);
        self.draw_group_layout = Some(draw_group_layout);
        self.ensure_samples(device, 1);
    }

    /// Maille fonctionne sur ce GPU (sinon les modèles ne sont pas dessinés ; l'appelant
    /// garde le chemin classique).
    #[must_use]
    pub fn is_supported(&self) -> bool {
        self.supported
    }

    /// Prépare les pipelines pour une passe à `samples` échantillons MSAA.
    pub fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        let (Some(module), Some(layout)) = (&self.draw_shader, &self.draw_layout) else {
            return;
        };
        if self.draw_pipelines.iter().any(|(n, _)| *n == samples) {
            return;
        }
        let targets = scene_targets(None, SceneWrite::Surface);
        let depth = wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        };
        let make = |vs: &str, fs: &str, cull: Option<wgpu::Face>| {
            crate::three::pipelines::render(
                device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some("se_render.maille_draw"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some(vs),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: cull,
                        ..wgpu::PrimitiveState::default()
                    },
                    depth_stencil: Some(depth.clone()),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some(fs),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let one = make("vs_hw", "fs_hw", Some(wgpu::Face::Back));
        let two = make("vs_hw", "fs_hw", None);
        let resolve = make("vs_resolve", "fs_resolve", None);
        self.draw_pipelines.push((samples, [one, two, resolve]));
    }

    /// Ajoute un modèle découpé et ses occurrences.
    ///
    /// # Errors
    /// [`RenderError::Model`] si Maille n'est pas disponible sur ce GPU ou si le modèle n'a
    /// aucun nœud.
    pub fn add_model(
        &mut self,
        gpu: &GpuContext,
        mesh: Arc<MailleMesh>,
        instances: Vec<MailleInstance>,
        settings: MailleSettings,
    ) -> Result<MailleModelId, RenderError> {
        if !self.supported {
            return Err(RenderError::Model {
                origin: mesh.origin.clone(),
                message: format!(
                    "Maille indisponible : le GPU offre moins de {REQUIRED_STORAGE_BUFFERS} \
                     tampons de stockage par étape (ou SE_MAILLE=off)"
                ),
            });
        }
        if mesh.nodes.is_empty() {
            return Err(RenderError::Model {
                origin: mesh.origin.clone(),
                message: "modèle Maille vide (aucun nœud)".into(),
            });
        }
        let device = &gpu.device;
        let nodes: Vec<GpuNode> = mesh
            .nodes
            .iter()
            .map(|n| GpuNode {
                sphere: n.center.extend(n.radius).to_array(),
                error: n.error,
                level: n.level,
                first_child: n.first_child,
                child_count: n.child_count,
                first_cluster: n.first_cluster,
                cluster_count: n.cluster_count,
                pad: [0; 2],
            })
            .collect();
        let clusters: Vec<GpuCluster> = mesh
            .clusters
            .iter()
            .map(|c| GpuCluster {
                sphere: c.center.extend(c.radius).to_array(),
                first_index: c.first_index,
                triangles: c.triangles,
                level: c.level,
                pad: 0,
            })
            .collect();
        let init = |label: &str, contents: &[u8], usage: wgpu::BufferUsages| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let resident_level = if settings.streaming {
            mesh.top_level()
        } else {
            0
        };
        let (vertices, indices) = upload_levels(device, &mesh, resident_level);
        let capacity = settings.visible_capacity.max(64);
        let sw_base = self
            .models
            .iter()
            .map(|(_, m)| m.sw_base + m.settings.visible_capacity.max(64))
            .max()
            .unwrap_or(0);
        if u64::from(sw_base) + u64::from(capacity) >= 1 << 25 {
            return Err(RenderError::Model {
                origin: mesh.origin.clone(),
                message: "trop de modèles Maille (identifiants logiciels épuisés)".into(),
            });
        }
        let model = Model {
            instance_buffer: instance_buffer(device, &instances),
            nodes: init(
                "se_render.maille_nodes",
                bytemuck::cast_slice(&nodes),
                wgpu::BufferUsages::STORAGE,
            ),
            clusters: init(
                "se_render.maille_clusters",
                bytemuck::cast_slice(&clusters),
                wgpu::BufferUsages::STORAGE,
            ),
            vertices,
            indices,
            resident_level,
            counters: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.maille_counters"),
                size: (COUNTERS * 4) as u64,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::INDIRECT
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            indirect: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.maille_indirect"),
                size: 32,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
                mapped_at_creation: false,
            }),
            visible: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.maille_visible"),
                size: u64::from(capacity) * 2 * 8,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.maille_params"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sw_base,
            groups: None,
            streamed_from: None,
            grid: NearGrid::default(),
            bounds: instance_bounds(&mesh, &instances),
            mesh,
            settings: MailleSettings {
                visible_capacity: capacity,
                ..settings
            },
            instances,
        };
        let id = MailleModelId(self.next_id);
        self.next_id += 1;
        self.models.push((id, model));
        self.version += 1;
        self.invalidate_hzb();
        Ok(id)
    }

    /// Remplace les occurrences d'un modèle.
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`] si le modèle n'existe pas.
    pub fn set_instances(
        &mut self,
        gpu: &GpuContext,
        id: MailleModelId,
        instances: Vec<MailleInstance>,
    ) -> Result<(), RenderError> {
        let unknown = self.unknown_model(id);
        let model = self.model_mut(id).ok_or(unknown)?;
        model.instance_buffer = instance_buffer(&gpu.device, &instances);
        model.bounds = instance_bounds(&model.mesh, &instances);
        model.instances = instances;
        model.groups = None;
        model.streamed_from = None;
        model.grid = NearGrid::default();
        self.version += 1;
        self.invalidate_hzb();
        Ok(())
    }

    /// Retire un modèle ; `false` s'il n'existait pas.
    pub fn remove_model(&mut self, id: MailleModelId) -> bool {
        let before = self.models.len();
        self.models.retain(|(m, _)| *m != id);
        self.version += 1;
        self.invalidate_hzb();
        self.models.len() != before
    }

    /// Modèles chargés.
    #[must_use]
    pub fn model_ids(&self) -> Vec<MailleModelId> {
        self.models.iter().map(|(id, _)| *id).collect()
    }

    /// Boîte englobante de toutes les occurrences (volume des ombres du soleil).
    #[must_use]
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.models
            .iter()
            .filter_map(|(_, m)| m.bounds)
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// Aucun modèle.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    /// Au moins un modèle projette son ombre : les cascades du soleil sont alors redessinées à
    /// chaque image (les clusters suivent la caméra et le vent, phase 95).
    #[must_use]
    pub fn casts_shadows(&self) -> bool {
        self.supported && self.models.iter().any(|(_, m)| m.settings.shadows)
    }

    /// Au moins un modèle a du feuillage, que le vent agite.
    pub(crate) fn has_foliage(&self) -> bool {
        self.models.iter().any(|(_, m)| m.settings.double_sided)
    }

    /// Découpage et réglage « deux faces » d'un modèle.
    pub(crate) fn source(&self, id: MailleModelId) -> Option<(&Arc<MailleMesh>, bool)> {
        let (_, m) = self.models.iter().find(|(m, _)| *m == id)?;
        Some((&m.mesh, m.settings.double_sided))
    }

    /// Cherche les occurrences à moins de `radius` m de l'œil (lues par [`Self::near`]).
    pub(crate) fn update_near(&mut self, eye: Vec3, radius: f32) {
        self.near.update(
            eye,
            radius,
            self.version,
            self.models
                .iter_mut()
                .map(|(id, m)| (id.0, m.mesh.bounds, &m.instances[..], &mut m.grid)),
        );
    }

    /// Occurrences proches et version de l'ensemble des modèles.
    pub(crate) fn near(&self) -> (&[NearInstance], u64) {
        (self.near.list(), self.version)
    }

    fn model_mut(&mut self, id: MailleModelId) -> Option<&mut Model> {
        self.models
            .iter_mut()
            .find(|(m, _)| *m == id)
            .map(|(_, m)| m)
    }

    /// Erreur lisible pour un modèle inconnu.
    #[must_use]
    pub fn unknown_model(&self, id: MailleModelId) -> RenderError {
        RenderError::UnknownModel {
            requested: id.0,
            existing: format_ids(self.models.iter().map(|(m, _)| m.0)),
        }
    }

    /// Bilan sans relecture GPU (les champs « dernière image » restent à 0).
    #[must_use]
    pub fn stats(&self) -> MailleStats {
        let mut s = MailleStats {
            models: self.models.len(),
            ..MailleStats::default()
        };
        for (_, m) in &self.models {
            s.instances += m.instances.len();
            s.scene_triangles += m.instances.len() as u64 * m.mesh.triangle_count() as u64;
            s.resident_bytes += m.vertices.size() + m.indices.size();
            s.total_bytes += (m.mesh.vertices.len() * 20 + m.mesh.indices.len() * 4) as u64;
            s.resident_levels.push(m.resident_level);
        }
        s
    }

    /// Streaming + parcours + rastérisation logicielle : à appeler avant la passe HDR qui
    /// dessine les modèles ([`Self::draw`]).
    pub fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        view: &MailleView<'_>,
    ) {
        self.active = false;
        if !self.supported || self.models.is_empty() {
            return;
        }
        let (width, height) = (view.size.0.max(1), view.size.1.max(1));
        let device = &gpu.device;
        if self.vis_size != (width, height) {
            self.vis = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.maille_vis"),
                size: u64::from(width) * u64::from(height) * 8,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vis_size = (width, height);
            for (_, m) in &mut self.models {
                m.groups = None;
            }
        }
        let camera = view.camera;
        let aspect = width as f32 / height as f32;
        let view_proj = camera.view_projection(aspect);
        let planes = frustum_planes(view_proj);
        let pixels_per_radian = height as f32 / (2.0 * (camera.fov_y * 0.5).tan());
        let near = camera.near.max(NEAR_LIMIT);
        let light = view.light;

        // Streaming : les niveaux fins manquants arrivent tout de suite (une capture ne doit
        // jamais montrer un modèle grossier), on n'en libère qu'un par image, avec hystérésis.
        for (_, m) in &mut self.models {
            if !m.settings.streaming || m.instances.is_empty() {
                continue;
            }
            // Un million d'arbres : on ne refait le calcul que si la caméra a bougé.
            if let Some((from, ppr)) = m.streamed_from
                && from.distance(camera.position) < 0.5
                && (ppr - pixels_per_radian).abs() < 1.0
            {
                continue;
            }
            m.streamed_from = Some((camera.position, pixels_per_radian));
            let mut needed = m.mesh.top_level();
            for inst in &m.instances {
                let t = &inst.transform;
                let center = t.transform_point3(m.mesh.bounds.0);
                let level = m.mesh.needed_level(
                    center.distance(camera.position),
                    t.x_axis.truncate().length(),
                    pixels_per_radian,
                    m.settings.threshold,
                    near,
                );
                needed = needed.min(level);
                if needed == 0 {
                    break;
                }
            }
            let target = if needed < m.resident_level {
                Some(needed)
            } else if needed > m.resident_level + 1 {
                // Hystérésis : on ne libère que deux niveaux plus loin.
                Some(m.resident_level + 1)
            } else {
                None
            };
            if let Some(level) = target {
                let (v, i) = upload_levels(device, &m.mesh, level);
                m.vertices = v;
                m.indices = i;
                m.resident_level = level;
                m.groups = None;
                // Libération progressive : on refait le calcul à l'image suivante.
                m.streamed_from = None;
            }
        }

        let (Some(cull_layout), Some(args_layout), Some(raster_layout), Some(draw_layout)) = (
            &self.cull_layout,
            &self.args_layout,
            &self.raster_layout,
            &self.draw_group_layout,
        ) else {
            return;
        };
        self.frame_view_proj = view_proj;
        let (hzb_mips, hzb_view_proj) = self
            .hzb
            .as_ref()
            .map_or((0, Mat4::IDENTITY), |h| (h.cull_binding().1, h.view_proj));
        for (_, m) in &mut self.models {
            if m.groups.is_none() {
                m.groups = Some(make_groups(
                    device,
                    m,
                    [cull_layout, args_layout, raster_layout, draw_layout],
                    (&self.queues, &self.dirs, &self.vis, &self.wind),
                ));
            }
            let params = Params {
                planes,
                view_proj: view_proj.to_cols_array_2d(),
                camera: camera.position.extend(pixels_per_radian).to_array(),
                lod: [
                    m.settings.threshold.max(0.05),
                    m.settings.software_radius,
                    near,
                    view.wind.1,
                ],
                screen: [width as f32, height as f32, view.wind.0.x, view.wind.0.y],
                info: [
                    m.mesh.roots,
                    m.instances.len() as u32,
                    m.resident_level,
                    self.queue_capacity,
                ],
                info2: [
                    m.settings.visible_capacity,
                    width * height,
                    width,
                    m.sw_base,
                ],
                light_dir: light
                    .direction
                    .normalize_or(Vec3::NEG_Y)
                    .extend(0.0)
                    .to_array(),
                light_color: (light.color * light.intensity).extend(1.0).to_array(),
                ambient: light.ambient.extend(1.0).to_array(),
                wind: [
                    m.settings.wind,
                    m.settings.wind_height,
                    m.settings.volume_radius,
                    m.mesh.top_level() as f32,
                ],
                flags: [u32::from(m.settings.double_sided), 0, 0, 0],
                prev_view_proj: hzb_view_proj.to_cols_array_2d(),
                occlusion: [
                    if m.settings.occlusion {
                        hzb_mips as f32
                    } else {
                        0.0
                    },
                    m.settings.max_distance.max(0.0),
                    0.0,
                    0.0,
                ],
            };
            gpu.queue
                .write_buffer(&m.params, 0, bytemuck::bytes_of(&params));
            encoder.copy_buffer_to_buffer(
                &self.counter_template,
                0,
                &m.counters,
                0,
                (COUNTERS * 4) as u64,
            );
        }
        encoder.clear_buffer(&self.vis, 0, None);
        let (Some(p), Some(hzb)) = (&self.pipelines, &self.hzb) else {
            return;
        };
        let hzb_group = hzb.cull_binding().0;
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.maille_cull_pass"),
            timestamp_writes: None,
        });
        for (_, m) in &self.models {
            let Some(groups) = &m.groups else {
                continue;
            };
            let threads = m.mesh.roots * m.instances.len() as u32;
            if threads == 0 {
                continue;
            }
            // Racines → file A (groupe 0 : entrée B, sortie A).
            pass.set_pipeline(&p.init);
            pass.set_bind_group(0, &groups.cull[0], &[]);
            pass.set_bind_group(1, hzb_group, &[]);
            let wg = threads.div_ceil(64);
            let x = wg.min(65_535);
            pass.dispatch_workgroups(x, wg.div_ceil(x), 1);
            // Un niveau par tour : A → B, B → A…
            let rounds = m.mesh.top_level().saturating_sub(m.resident_level);
            for round in 0..rounds {
                let d = 1 - (round as usize % 2);
                pass.set_pipeline(&p.args);
                pass.set_bind_group(0, &groups.args[d], &[]);
                pass.dispatch_workgroups(1, 1, 1);
                pass.set_pipeline(&p.traverse);
                pass.set_bind_group(0, &groups.cull[d], &[]);
                pass.set_bind_group(1, hzb_group, &[]);
                pass.dispatch_workgroups_indirect(&m.indirect, 0);
            }
            pass.set_pipeline(&p.finalize);
            pass.set_bind_group(0, &groups.args[0], &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        for pipeline in [&p.raster_depth, &p.raster_id] {
            pass.set_pipeline(pipeline);
            for (_, m) in &self.models {
                let Some(groups) = &m.groups else {
                    continue;
                };
                if m.settings.software_radius <= 0.0 {
                    continue;
                }
                pass.set_bind_group(0, &groups.raster, &[]);
                pass.dispatch_workgroups_indirect(&m.indirect, 16);
            }
        }
        drop(pass);
        self.active = true;
    }

    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`.
    pub(crate) fn move_origin(&mut self, delta: glam::DVec3) {
        let moved = glam::DMat4::from_translation(delta);
        self.frame_view_proj = (self.frame_view_proj.as_dmat4() * moved).as_mat4();
        for model in self.models.iter_mut().map(|(_, m)| m) {
            if let Some((from, _)) = model.streamed_from.as_mut() {
                *from -= delta.as_vec3();
            }
        }
    }

    /// La pyramide ne sert plus : modèles changés, ou image suivante vue d'ailleurs (VR, écran partagé).
    pub(crate) fn invalidate_hzb(&mut self) {
        if let Some(hzb) = &mut self.hzb {
            hzb.invalidate();
        }
    }

    /// Phase 73 : construit la pyramide de profondeur à partir de la profondeur de la passe
    /// principale qui vient d'être dessinée (`float` : copie R32Float, sinon texture de
    /// profondeur ; `size` : sa taille). Elle sert au parcours de l'image suivante.
    pub(crate) fn build_hzb(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: (&wgpu::TextureView, bool, (u32, u32)),
    ) {
        if !self.active || !self.models.iter().any(|(_, m)| m.settings.occlusion) {
            return;
        }
        if let Some(hzb) = &mut self.hzb {
            hzb.build(device, encoder, depth, self.frame_view_proj);
        }
    }

    /// Dessine les modèles dans la passe HDR (`samples` échantillons, préparés par
    /// [`Self::ensure_samples`]).
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scene_group: &wgpu::BindGroup,
        samples: u32,
    ) {
        if !self.active {
            return;
        }
        let Some((_, [one, two, resolve])) =
            self.draw_pipelines.iter().find(|(n, _)| *n == samples)
        else {
            return;
        };
        // Emplacement 0 : vue de la caméra principale.
        pass.set_bind_group(0, scene_group, &[0]);
        for (_, m) in &self.models {
            if let Some(groups) = &m.groups {
                pass.set_pipeline(if m.settings.double_sided { two } else { one });
                pass.set_bind_group(1, &groups.draw, &[]);
                pass.draw_indirect(&m.counters, 4 * 4);
            }
        }
        pass.set_pipeline(resolve);
        for (_, m) in &self.models {
            if let Some(groups) = &m.groups
                && m.settings.software_radius > 0.0
            {
                pass.set_bind_group(1, &groups.draw, &[]);
                pass.draw(0..3, 0..1);
            }
        }
    }

    /// Phase 73 : dessine dans une carte d'ombre du soleil les clusters retenus pour la
    /// caméra (matériels et logiciels). À appeler après [`Self::prepare`].
    pub(crate) fn draw_shadow(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (shadow_group, offset): (&wgpu::BindGroup, u32),
    ) {
        let Some(pipeline) = &self.shadow_pipeline else {
            return;
        };
        if !self.active {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, shadow_group, &[offset]);
        for (_, m) in &self.models {
            if let Some(groups) = &m.groups
                && m.settings.shadows
            {
                pass.set_bind_group(1, &groups.draw, &[]);
                pass.draw_indirect(&m.counters, 4 * 4);
                pass.draw_indirect(&m.counters, 20 * 4);
            }
        }
    }

    /// Bilan complet de la dernière image (relit les compteurs du GPU : bloquant, pour les
    /// tests et les outils).
    ///
    /// # Errors
    /// [`RenderError::Readback`] si la relecture échoue.
    pub fn read_frame_stats(&self, gpu: &GpuContext) -> Result<MailleStats, RenderError> {
        let mut stats = self.stats();
        if self.models.is_empty() || !self.supported {
            return Ok(stats);
        }
        let size = (COUNTERS * 4) as u64;
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.maille_counters_readback"),
            size: size * self.models.len() as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.maille_readback"),
            });
        for (i, (_, m)) in self.models.iter().enumerate() {
            encoder.copy_buffer_to_buffer(&m.counters, 0, &staging, size * i as u64, size);
        }
        gpu.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        rx.recv()
            .map_err(|e| RenderError::Readback(e.to_string()))?
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        let data = staging
            .get_mapped_range(..)
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        let words: &[u32] = bytemuck::cast_slice(&data);
        for c in words.chunks(COUNTERS) {
            stats.software_clusters += u64::from(c[2]);
            stats.overflow |= c[3] != 0;
            stats.hardware_clusters += u64::from(c[5]);
            stats.drawn_triangles += u64::from(c[16]);
            stats.nodes += u64::from(c[17]);
            stats.software_triangles += u64::from(c[18]);
        }
        Ok(stats)
    }
}

fn instance_bounds(mesh: &MailleMesh, instances: &[MailleInstance]) -> Option<(Vec3, Vec3)> {
    instances
        .iter()
        .map(|i| {
            let c = i.transform.transform_point3(mesh.bounds.0);
            let r = mesh.bounds.1 * i.transform.x_axis.truncate().length();
            (c - Vec3::splat(r), c + Vec3::splat(r))
        })
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
}

fn instance_buffer(device: &wgpu::Device, instances: &[MailleInstance]) -> wgpu::Buffer {
    let mut data: Vec<[[f32; 4]; 4]> = instances
        .iter()
        .map(|i| i.transform.to_cols_array_2d())
        .collect();
    if data.is_empty() {
        data.push(Mat4::IDENTITY.to_cols_array_2d());
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("se_render.maille_instances"),
        contents: bytemuck::cast_slice(&data),
        usage: wgpu::BufferUsages::STORAGE,
    })
}

/// Sommets et indices des niveaux ≥ `level` (préfixe des tampons).
fn upload_levels(
    device: &wgpu::Device,
    mesh: &MailleMesh,
    level: u32,
) -> (wgpu::Buffer, wgpu::Buffer) {
    let l = mesh.levels[level as usize];
    let vertices = pack_vertices(mesh, l.vertex_end);
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("se_render.maille_vertices"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("se_render.maille_indices"),
        contents: bytemuck::cast_slice(&mesh.indices[..l.index_end]),
        usage: wgpu::BufferUsages::STORAGE,
    });
    (vertices, indices)
}

fn make_groups(
    device: &wgpu::Device,
    m: &Model,
    [cull, args, raster, draw]: [&wgpu::BindGroupLayout; 4],
    (queues, dirs, vis, wind): (
        &[wgpu::Buffer; 2],
        &[wgpu::Buffer; 2],
        &wgpu::Buffer,
        &wgpu::Buffer,
    ),
) -> ModelGroups {
    // Groupe 0 : entrée B, sortie A (dir_a : in = 1, out = 0) ; groupe 1 : entrée A, sortie B.
    let cull_group = |input: &wgpu::Buffer, output: &wgpu::Buffer, dir: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.maille_cull_group"),
            layout: cull,
            entries: &entries(&[
                &m.params,
                &m.nodes,
                &m.clusters,
                &m.instance_buffer,
                input,
                output,
                &m.counters,
                &m.visible,
                dir,
            ]),
        })
    };
    let args_group = |dir: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.maille_args_group"),
            layout: args,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: m.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: m.counters.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: dir.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: m.indirect.as_entire_binding(),
                },
            ],
        })
    };
    ModelGroups {
        cull: [
            cull_group(&queues[1], &queues[0], &dirs[0]),
            cull_group(&queues[0], &queues[1], &dirs[1]),
        ],
        args: [args_group(&dirs[0]), args_group(&dirs[1])],
        raster: device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.maille_raster_group"),
            layout: raster,
            entries: &entries(&[
                &m.params,
                &m.counters,
                &m.visible,
                &m.clusters,
                &m.instance_buffer,
                &m.vertices,
                &m.indices,
                vis,
                wind,
            ]),
        }),
        draw: device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.maille_draw_group"),
            layout: draw,
            entries: &entries(&[
                &m.params,
                &m.visible,
                &m.clusters,
                &m.instance_buffer,
                &m.vertices,
                &m.indices,
                vis,
                wind,
            ]),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_sizes_match_wgsl() {
        assert_eq!(std::mem::size_of::<Params>(), 96 + 64 + 16 * 10 + 64 + 16);
        assert_eq!(std::mem::size_of::<GpuNode>(), 48);
        assert_eq!(std::mem::size_of::<GpuCluster>(), 32);
    }
}
