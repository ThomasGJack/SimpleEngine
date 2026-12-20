//! Moteur de rendu 3D : modèles sur le GPU, passe d'ombre, passe PBR en HDR, post-traitement.

use glam::{Mat3, Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::massive::{FieldId, FieldSettings, MassiveRenderer, ScatterInstance};
use super::nature::{FoliageParams, GrassPatch, NatureRenderer, Sky, WaterSurface};
use super::post::{
    AntiAliasing, HDR_FORMAT, NORMAL_FORMAT, PostFrame, PostProcessor, PostSettings, Quality,
    taa_jitter,
};
use super::{Camera3d, DirectionalLight, ModelData, Skeleton, SkinVertex, Vertex3d};
use crate::error::format_ids;
use crate::{GpuContext, ImageData, RenderError};

/// Format du tampon de profondeur (caméra et carte d'ombre).
pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Côté de la carte d'ombre, en pixels.
pub const SHADOW_MAP_SIZE: u32 = 2048;

/// Identifiant d'un modèle chargé dans un [`Renderer3d`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModelId(pub u32);

/// Une occurrence d'un modèle dans le monde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelInstance {
    /// Modèle à dessiner.
    pub model: ModelId,
    /// Placement (modèle → monde).
    pub transform: Mat4,
    /// Teinte RGBA multipliée à la couleur des matériaux.
    pub tint: [f32; 4],
    /// Pose d'animation (modèles à squelette) ; `None` = pose de repos.
    pub pose: Option<AnimationPose>,
    /// Matrices d'os déjà calculées (mélanges, IK, ragdoll… phase 31) : `[début, nombre]`
    /// dans [`Frame3d::joint_palette`]. Prioritaires sur [`Self::pose`] quand le nombre égale
    /// [`Skeleton::joint_count`].
    pub joints: Option<[u32; 2]>,
    /// Poids des blend shapes (phase 32) : `[début, nombre]` dans [`Frame3d::morph_weights`],
    /// dans l'ordre de [`Renderer3d::morph_names`] ; ignoré si le nombre diffère. `None` = 0.
    pub morph_weights: Option<[u32; 2]>,
}

impl ModelInstance {
    /// Instance sans teinte, en pose de repos.
    #[must_use]
    pub fn new(model: ModelId, transform: Mat4) -> Self {
        Self {
            model,
            transform,
            tint: [1.0; 4],
            pose: None,
            joints: None,
            morph_weights: None,
        }
    }
}

/// Instant d'un clip d'animation à afficher.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationPose {
    /// Indice du clip (voir [`Renderer3d::clip_index`]) ; `None` = pose de repos.
    pub clip: Option<usize>,
    /// Temps dans le clip, en secondes.
    pub time: f32,
    /// Rejoue en boucle (sinon reste sur la dernière image).
    pub looping: bool,
}

/// Tout ce qu'il faut pour dessiner une image 3D.
#[derive(Debug, Clone)]
pub struct Frame3d<'a> {
    /// Point de vue.
    pub camera: Camera3d,
    /// Soleil + ambiante.
    pub light: DirectionalLight,
    /// Objets à dessiner.
    pub instances: &'a [ModelInstance],
    /// Couleur du fond (ciel), RGBA linéaire. Ignorée si `sky` est donné.
    pub clear_color: [f64; 4],
    /// Réglages HDR et post-traitement (phase 19).
    pub post: PostSettings,
    /// Temps écoulé depuis l'image précédente, en secondes (exposition auto, flou).
    pub dt: f32,
    /// Horloge en secondes (grain animé).
    pub time: f32,
    /// `true` si cette image suit la précédente (fenêtre) : TAA, flou de mouvement et
    /// adaptation de l'exposition utilisent l'historique. `false` pour une capture isolée.
    pub continuous: bool,
    /// Matrices d'os calculées hors du moteur de rendu, désignées par
    /// [`ModelInstance::joints`].
    pub joint_palette: &'a [Mat4],
    /// Poids de blend shapes désignés par [`ModelInstance::morph_weights`].
    pub morph_weights: &'a [f32],
    /// Ciel physique, nuages, brouillard, pluie / neige, vent et saison (phase 22).
    pub sky: Option<Sky>,
    /// Étendues d'eau (dessinées seulement avec un `sky`).
    pub water: &'a [WaterSurface],
    /// Zones d'herbe dense (dessinées seulement avec un `sky`).
    pub grass: &'a [GrassPatch],
}

impl<'a> Frame3d<'a> {
    /// Image avec la lumière et le fond par défaut.
    #[must_use]
    pub fn new(camera: Camera3d, instances: &'a [ModelInstance]) -> Self {
        Self {
            camera,
            light: DirectionalLight::default(),
            instances,
            clear_color: [0.32, 0.45, 0.62, 1.0],
            post: PostSettings::default(),
            dt: 1.0 / 60.0,
            time: 0.0,
            continuous: false,
            joint_palette: &[],
            morph_weights: &[],
            sky: None,
            water: &[],
            grass: &[],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneUniform {
    view_proj: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    ambient: [f32; 4],
    shadow: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MaterialUniform {
    base_color: [f32; 4],
    emissive: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct InstanceRaw {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    tint: [f32; 4],
    /// x : premier os de l'instance dans le tampon des os ; y : premier poids de blend shape.
    joints: [u32; 4],
}

impl InstanceRaw {
    fn from_instance(instance: &ModelInstance) -> Self {
        let n = Mat3::from_mat4(instance.transform).inverse().transpose();
        let n = if n.is_finite() { n } else { Mat3::IDENTITY };
        Self {
            model: instance.transform.to_cols_array_2d(),
            normal: [
                n.x_axis.extend(0.0),
                n.y_axis.extend(0.0),
                n.z_axis.extend(0.0),
            ]
            .map(|c| c.to_array()),
            tint: instance.tint,
            joints: [0; 4],
        }
    }
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    material: usize,
    skin: Option<wgpu::Buffer>,
    /// Blend shapes du maillage (groupe de liaison 2 des pipelines « morph »).
    morph: Option<wgpu::BindGroup>,
}

struct GpuModel {
    meshes: Vec<GpuMesh>,
    morph_names: Vec<String>,
    materials: Vec<wgpu::BindGroup>,
    bounds: (Vec3, Vec3),
    skeleton: Option<Skeleton>,
    _textures: Vec<wgpu::Texture>,
}

/// Rendu 3D : PBR simple, une lumière directionnelle avec ombre, pipeline HDR.
pub struct Renderer3d {
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    morph_pipeline_layout: wgpu::PipelineLayout,
    /// Pipelines PBR par nombre d'échantillons MSAA.
    pipelines: Vec<(u32, PbrPipelines)>,
    post: PostProcessor,
    detected: Quality,
    shadow_pipeline: wgpu::RenderPipeline,
    skinned_shadow_pipeline: wgpu::RenderPipeline,
    morph_layout: wgpu::BindGroupLayout,
    morph_weights: wgpu::Buffer,
    morph_weight_capacity: usize,
    scene_layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    joints: wgpu::Buffer,
    joint_capacity: usize,
    material_layout: wgpu::BindGroupLayout,
    scene_buffer: wgpu::Buffer,
    scene_group: wgpu::BindGroup,
    shadow_buffer: wgpu::Buffer,
    shadow_group: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    _white_texture: wgpu::Texture,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    models: Vec<GpuModel>,
    massive: MassiveRenderer,
    nature: NatureRenderer,
}

fn vertex_layouts() -> [Option<wgpu::VertexBufferLayout<'static>>; 3] {
    const VERTEX: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
    const INSTANCE: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
        7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Uint32x4
    ];
    const SKIN: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![12 => Uint32x4, 13 => Float32x4];
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex3d>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRaw>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE,
        }),
        // Seulement pour les pipelines « skinned ».
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &SKIN,
        }),
    ]
}

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// Nombre maximal de blend shapes par modèle.
pub const MAX_MORPH_TARGETS: usize = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MorphInfo {
    /// x : nombre de sommets ; y : nombre de blend shapes du maillage.
    counts: [u32; 4],
    /// Indice, dans les poids du modèle, de chaque blend shape du maillage.
    map: [[u32; 4]; MAX_MORPH_TARGETS / 4],
}

fn weight_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.morph_weights"),
        size: (capacity.max(1) * 4) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn joint_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.joints"),
        size: (capacity.max(1) * std::mem::size_of::<Mat4>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Pipeline PBR ou d'ombre, statique ou « skinned » (os).
/// Pipelines PBR pour un nombre d'échantillons MSAA donné (cibles HDR + normales).
struct PbrPipelines {
    plain: wgpu::RenderPipeline,
    skinned: wgpu::RenderPipeline,
    morph: wgpu::RenderPipeline,
    morph_skinned: wgpu::RenderPipeline,
}

impl PbrPipelines {
    fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        (layout, morph_layout): (&wgpu::PipelineLayout, &wgpu::PipelineLayout),
        samples: u32,
    ) -> Self {
        let targets = [
            Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: NORMAL_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        let fragment = || {
            Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            })
        };
        let no_bias = wgpu::DepthBiasState::default();
        let make = |label: &str, layout: &wgpu::PipelineLayout, vs: &str, skinned: bool| {
            make_pipeline(
                device,
                label,
                layout,
                (shader, vs),
                (skinned, samples),
                fragment(),
                no_bias,
            )
        };
        Self {
            plain: make("se_render.pbr_pipeline", layout, "vs_main", false),
            skinned: make("se_render.pbr_skinned_pipeline", layout, "vs_skinned", true),
            morph: make(
                "se_render.pbr_morph_pipeline",
                morph_layout,
                "vs_morph",
                false,
            ),
            morph_skinned: make(
                "se_render.pbr_morph_skinned_pipeline",
                morph_layout,
                "vs_morph_skinned",
                true,
            ),
        }
    }
}

fn make_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (shader, vs_entry): (&wgpu::ShaderModule, &str),
    (skinned, samples): (bool, u32),
    fragment: Option<wgpu::FragmentState<'_>>,
    bias: wgpu::DepthBiasState,
) -> wgpu::RenderPipeline {
    let layouts = vertex_layouts();
    let buffers = if skinned { &layouts[..] } else { &layouts[..2] };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            // Pas d'élimination : les plans à une face exportés de Blender restent visibles
            // des deux côtés (le shader retourne la normale des faces arrière).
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
    })
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn depth_texture(device: &wgpu::Device, label: &str, size: (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn upload_rgba(
    gpu: &GpuContext,
    label: &str,
    image: &ImageData,
) -> Result<wgpu::Texture, RenderError> {
    upload_rgba_format(gpu, label, image, wgpu::TextureFormat::Rgba8UnormSrgb)
}

/// Envoie une image RGBA au GPU dans le format `format`.
pub(crate) fn upload_rgba_format(
    gpu: &GpuContext,
    label: &str,
    image: &ImageData,
    format: wgpu::TextureFormat,
) -> Result<wgpu::Texture, RenderError> {
    let max = gpu.max_texture_size();
    if image.width() > max || image.height() > max {
        return Err(RenderError::InvalidImageSize {
            width: image.width(),
            height: image.height(),
            max,
        });
    }
    Ok(gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: image.width(),
                height: image.height(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        image.rgba(),
    ))
}

/// Groupes de liaison de la scène (passe PBR) et de la passe d'ombre.
fn make_groups(
    device: &wgpu::Device,
    (scene_layout, shadow_layout): (&wgpu::BindGroupLayout, &wgpu::BindGroupLayout),
    (scene_buffer, shadow_buffer, joints, morph_weights): (
        &wgpu::Buffer,
        &wgpu::Buffer,
        &wgpu::Buffer,
        &wgpu::Buffer,
    ),
    (shadow_view, shadow_sampler): (&wgpu::TextureView, &wgpu::Sampler),
) -> (wgpu::BindGroup, wgpu::BindGroup) {
    let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.scene3d_group"),
        layout: scene_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: scene_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: joints.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: morph_weights.as_entire_binding(),
            },
        ],
    });
    let shadow = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.shadow_group"),
        layout: shadow_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: joints.as_entire_binding(),
            },
        ],
    });
    (scene, shadow)
}

impl Renderer3d {
    /// Crée les pipelines pour une cible de couleur au format `target_format`.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] seulement si le GPU ne peut pas créer une texture 1×1
    /// (ne devrait jamais arriver).
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.pbr_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pbr.wgsl").into()),
        });
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.shadow_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });

        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.scene3d_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                storage_entry(3),
                storage_entry(4),
            ],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.material_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let morph_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.morph_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX),
                storage_entry(1),
            ],
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.shadow_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX),
                storage_entry(1),
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.pbr_pipeline_layout"),
            bind_group_layouts: &[Some(&scene_layout), Some(&material_layout)],
            immediate_size: 0,
        });
        let morph_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.pbr_morph_pipeline_layout"),
                bind_group_layouts: &[
                    Some(&scene_layout),
                    Some(&material_layout),
                    Some(&morph_layout),
                ],
                immediate_size: 0,
            });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.shadow_pipeline_layout"),
                bind_group_layouts: &[Some(&shadow_layout)],
                immediate_size: 0,
            });
        let shadow_bias = wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.0,
            clamp: 0.0,
        };
        let shadow_pipeline = make_pipeline(
            device,
            "se_render.shadow_pipeline",
            &shadow_pipeline_layout,
            (&shadow_shader, "vs_shadow"),
            (false, 1),
            None,
            shadow_bias,
        );
        let skinned_shadow_pipeline = make_pipeline(
            device,
            "se_render.shadow_skinned_pipeline",
            &shadow_pipeline_layout,
            (&shadow_shader, "vs_shadow_skinned"),
            (true, 1),
            None,
            shadow_bias,
        );

        let scene_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.scene3d_uniform"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.shadow_uniform"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_texture = depth_texture(
            device,
            "se_render.shadow_map",
            (SHADOW_MAP_SIZE, SHADOW_MAP_SIZE),
        );
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.shadow_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let joint_capacity = 256;
        let joints = joint_buffer(device, joint_capacity);
        let morph_weight_capacity = 1024;
        let morph_weights = weight_buffer(device, morph_weight_capacity);
        let (scene_group, shadow_group) = make_groups(
            device,
            (&scene_layout, &shadow_layout),
            (&scene_buffer, &shadow_buffer, &joints, &morph_weights),
            (&shadow_view, &shadow_sampler),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.material_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white_texture = upload_rgba(
            gpu,
            "se_render.white",
            &ImageData::from_rgba(1, 1, vec![255; 4])?,
        )?;
        let white = white_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let instance_capacity = 64;
        let instances = Self::create_instance_buffer(device, instance_capacity);
        let pipelines = PbrPipelines::new(
            device,
            &shader,
            (&pipeline_layout, &morph_pipeline_layout),
            1,
        );
        let post = PostProcessor::new(gpu, target_format)?;
        Ok(Self {
            shader,
            pipeline_layout,
            morph_pipeline_layout,
            pipelines: vec![(1, pipelines)],
            post,
            detected: Quality::detect(&gpu.adapter.get_info()),
            shadow_pipeline,
            skinned_shadow_pipeline,
            morph_layout,
            morph_weights,
            morph_weight_capacity,
            scene_layout,
            shadow_layout,
            shadow_sampler,
            joints,
            joint_capacity,
            material_layout,
            scene_buffer,
            scene_group,
            shadow_buffer,
            shadow_group,
            shadow_view,
            sampler,
            white,
            _white_texture: white_texture,
            instances,
            instance_capacity,
            models: Vec::new(),
            massive: MassiveRenderer::new(gpu),
            nature: NatureRenderer::new(gpu),
        })
    }

    /// Niveau de qualité conseillé pour le GPU courant (détection automatique).
    #[must_use]
    pub fn detected_quality(&self) -> Quality {
        self.detected
    }

    /// Réglages de post-traitement réellement appliqués à la dernière image (après bornage
    /// et ajustement du MSAA aux capacités du GPU).
    #[must_use]
    pub fn last_post_settings(&self) -> &PostSettings {
        &self.post.last_settings
    }

    /// Chemin de la LUT d'étalonnage chargée.
    #[must_use]
    pub fn lut_key(&self) -> Option<&str> {
        self.post.lut_key()
    }

    /// Charge la LUT d'étalonnage `image` (bande de N tuiles N×N), identifiée par `key`
    /// (son chemin) ; `None` la retire.
    ///
    /// # Errors
    /// [`RenderError::InvalidLut`] si l'image n'a pas la forme attendue.
    pub fn set_lut(
        &mut self,
        gpu: &GpuContext,
        key: Option<&str>,
        image: Option<&ImageData>,
    ) -> Result<(), RenderError> {
        self.post.set_lut(gpu, key, image)
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.instances3d"),
            size: (capacity * std::mem::size_of::<InstanceRaw>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Envoie un modèle au GPU et renvoie son identifiant.
    ///
    /// # Errors
    /// [`RenderError::Model`] si un matériau référence une image absente,
    /// [`RenderError::InvalidImageSize`] pour une texture trop grande.
    pub fn load_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
    ) -> Result<ModelId, RenderError> {
        let device = &gpu.device;
        let mut textures = Vec::with_capacity(model.images.len());
        for (i, image) in model.images.iter().enumerate() {
            textures.push(upload_rgba(
                gpu,
                &format!("se_render.model_texture_{i}"),
                image,
            )?);
        }
        let views: Vec<wgpu::TextureView> = textures
            .iter()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();
        let mut materials = Vec::with_capacity(model.materials.len());
        for material in &model.materials {
            let view = match material.base_color_texture {
                Some(index) => views.get(index).ok_or_else(|| RenderError::Model {
                    origin: model.origin.clone(),
                    message: format!(
                        "le matériau « {} » utilise l'image n° {index} ; images présentes : {}",
                        material.name,
                        format_ids(0..views.len() as u32)
                    ),
                })?,
                None => &self.white,
            };
            let uniform = MaterialUniform {
                base_color: material.base_color,
                emissive: [
                    material.emissive[0],
                    material.emissive[1],
                    material.emissive[2],
                    0.0,
                ],
                params: [
                    material.metallic,
                    material.roughness,
                    if material.base_color_texture.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                    0.0,
                ],
            };
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("se_render.material_uniform"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            materials.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.material_group"),
                layout: &self.material_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            }));
        }
        let morph_names = model.morph_names();
        if morph_names.len() > MAX_MORPH_TARGETS {
            return Err(RenderError::Model {
                origin: model.origin.clone(),
                message: format!(
                    "{} blend shapes ; {MAX_MORPH_TARGETS} au plus par modèle",
                    morph_names.len()
                ),
            });
        }
        let mut meshes = Vec::with_capacity(model.meshes.len());
        for mesh in &model.meshes {
            if mesh.indices.is_empty() {
                continue;
            }
            let morph = (!mesh.morph_targets.is_empty()).then(|| {
                let mut info = MorphInfo {
                    counts: [
                        mesh.vertices.len() as u32,
                        mesh.morph_targets.len() as u32,
                        0,
                        0,
                    ],
                    map: [[0; 4]; MAX_MORPH_TARGETS / 4],
                };
                let mut deltas: Vec<[f32; 4]> =
                    Vec::with_capacity(mesh.morph_targets.len() * mesh.vertices.len() * 2);
                for (t, target) in mesh.morph_targets.iter().enumerate() {
                    let global = morph_names
                        .iter()
                        .position(|n| *n == target.name)
                        .unwrap_or_default();
                    info.map[t / 4][t % 4] = global as u32;
                    for (p, n) in target.positions.iter().zip(&target.normals) {
                        deltas.push([p[0], p[1], p[2], 0.0]);
                        deltas.push([n[0], n[1], n[2], 0.0]);
                    }
                }
                let info_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.morph_info"),
                    contents: bytemuck::bytes_of(&info),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let delta_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.morph_deltas"),
                    contents: bytemuck::cast_slice(&deltas),
                    usage: wgpu::BufferUsages::STORAGE,
                });
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("se_render.morph_group"),
                    layout: &self.morph_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: info_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: delta_buffer.as_entire_binding(),
                        },
                    ],
                })
            });
            if mesh.material >= materials.len() {
                return Err(RenderError::Model {
                    origin: model.origin.clone(),
                    message: format!(
                        "le maillage « {} » utilise le matériau n° {} ; matériaux : {}",
                        mesh.name,
                        mesh.material,
                        format_ids(0..materials.len() as u32)
                    ),
                });
            }
            meshes.push(GpuMesh {
                vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.mesh_vertices"),
                    contents: bytemuck::cast_slice(&mesh.vertices),
                    // STORAGE + COPY_DST : maillages déformés hors du moteur de rendu (tissu
                    // simulé en calcul GPU, phase 32).
                    usage: wgpu::BufferUsages::VERTEX
                        | wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_DST,
                }),
                indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.mesh_indices"),
                    contents: bytemuck::cast_slice(&mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
                index_count: mesh.indices.len() as u32,
                material: mesh.material,
                skin: (!mesh.skin.is_empty()).then(|| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("se_render.mesh_skin"),
                        contents: bytemuck::cast_slice(&mesh.skin),
                        usage: wgpu::BufferUsages::VERTEX,
                    })
                }),
                morph,
            });
        }
        let id = ModelId(self.models.len() as u32);
        self.models.push(GpuModel {
            meshes,
            morph_names,
            materials,
            bounds: model.bounds().unwrap_or((Vec3::ZERO, Vec3::ZERO)),
            skeleton: model.is_skinned().then(|| model.skeleton.clone()),
            _textures: textures,
        });
        Ok(id)
    }

    /// Noms des blend shapes du modèle `id` (ordre des poids de
    /// [`ModelInstance::morph_weights`]) ; vide si le modèle n'en a pas ou n'existe pas.
    #[must_use]
    pub fn morph_names(&self, id: ModelId) -> &[String] {
        self.models
            .get(id.0 as usize)
            .map_or(&[], |m| m.morph_names.as_slice())
    }

    /// Tampon de sommets ([`Vertex3d`], usages `VERTEX | STORAGE | COPY_DST`) du maillage
    /// `mesh` du modèle `id` : un shader de calcul peut y écrire directement (tissu simulé).
    #[must_use]
    pub fn mesh_vertex_buffer(&self, id: ModelId, mesh: usize) -> Option<&wgpu::Buffer> {
        Some(&self.models.get(id.0 as usize)?.meshes.get(mesh)?.vertices)
    }

    /// Remplace les sommets du maillage `mesh` du modèle `id` (même nombre de sommets).
    ///
    /// # Errors
    /// [`RenderError::Model`] si le modèle ou le maillage n'existe pas ou si le nombre de
    /// sommets diffère.
    pub fn update_mesh_vertices(
        &self,
        gpu: &GpuContext,
        id: ModelId,
        mesh: usize,
        vertices: &[Vertex3d],
    ) -> Result<(), RenderError> {
        let fail = |message: String| RenderError::Model {
            origin: format!("modèle {}", id.0),
            message,
        };
        let model = self.models.get(id.0 as usize).ok_or_else(|| {
            fail(format!(
                "introuvable ; modèles chargés : {}",
                format_ids(0..self.models.len() as u32)
            ))
        })?;
        let gpu_mesh = model.meshes.get(mesh).ok_or_else(|| {
            fail(format!(
                "maillage {mesh} introuvable ; maillages : {}",
                format_ids(0..model.meshes.len() as u32)
            ))
        })?;
        let expected = gpu_mesh.vertices.size() as usize / std::mem::size_of::<Vertex3d>();
        if vertices.len() != expected {
            return Err(fail(format!(
                "{} sommets fournis pour le maillage {mesh} qui en a {expected}",
                vertices.len()
            )));
        }
        gpu.queue
            .write_buffer(&gpu_mesh.vertices, 0, bytemuck::cast_slice(vertices));
        Ok(())
    }

    /// Remplace la boîte englobante d'un modèle (maillage déformé : cadrage, ombres).
    pub fn set_model_bounds(&mut self, id: ModelId, bounds: (Vec3, Vec3)) {
        if let Some(model) = self.models.get_mut(id.0 as usize) {
            model.bounds = bounds;
        }
    }

    /// Géométrie massive (phase 21) : champs d'occurrences dessinés à chaque image.
    #[must_use]
    pub fn massive(&self) -> &MassiveRenderer {
        &self.massive
    }

    /// Géométrie massive, modifiable (retirer un champ…).
    pub fn massive_mut(&mut self) -> &mut MassiveRenderer {
        &mut self.massive
    }

    /// Ajoute un champ d'occurrences massif (forêt, rochers…), dessiné à chaque image.
    ///
    /// # Errors
    /// [`RenderError::Model`] si le modèle est vide.
    pub fn add_field(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        instances: Vec<ScatterInstance>,
        settings: FieldSettings,
    ) -> Result<FieldId, RenderError> {
        self.massive.add_field(gpu, model, instances, settings)
    }

    /// Nombre de modèles chargés.
    #[must_use]
    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// Squelette (nœuds, peaux, clips) du modèle `id`, s'il en a un.
    #[must_use]
    pub fn skeleton(&self, id: ModelId) -> Option<&Skeleton> {
        self.models.get(id.0 as usize)?.skeleton.as_ref()
    }

    /// Indice du clip d'animation `name` du modèle `id`.
    ///
    /// # Errors
    /// [`RenderError::Model`] avec la liste des clips existants si `name` est inconnu ou
    /// si le modèle n'a pas de squelette.
    pub fn clip_index(&self, id: ModelId, name: &str) -> Result<usize, RenderError> {
        let skeleton = self
            .models
            .get(id.0 as usize)
            .and_then(|m| m.skeleton.as_ref());
        match skeleton {
            Some(skeleton) => skeleton.clip_index(name).ok_or_else(|| RenderError::Model {
                origin: format!("modèle {}", id.0),
                message: format!(
                    "animation « {name} » introuvable ; animations : {}",
                    skeleton.clip_names().join(", ")
                ),
            }),
            None => Err(RenderError::Model {
                origin: format!("modèle {}", id.0),
                message: format!("pas de squelette : impossible de jouer « {name} »"),
            }),
        }
    }

    /// Boîte englobante d'un modèle (repère du modèle).
    #[must_use]
    pub fn model_bounds(&self, id: ModelId) -> Option<(Vec3, Vec3)> {
        self.models.get(id.0 as usize).map(|m| m.bounds)
    }

    /// Boîte englobante (monde) de toutes les instances ; `None` si la liste est vide.
    #[must_use]
    pub fn scene_bounds(&self, instances: &[ModelInstance]) -> Option<(Vec3, Vec3)> {
        let mut acc: Option<(Vec3, Vec3)> = None;
        for instance in instances {
            let Some((lo, hi)) = self.model_bounds(instance.model) else {
                continue;
            };
            for i in 0..8 {
                let corner = Vec3::new(
                    if i & 1 == 0 { lo.x } else { hi.x },
                    if i & 2 == 0 { lo.y } else { hi.y },
                    if i & 4 == 0 { lo.z } else { hi.z },
                );
                let p = instance.transform.transform_point3(corner);
                acc = Some(match acc {
                    None => (p, p),
                    Some((min, max)) => (min.min(p), max.max(p)),
                });
            }
        }
        acc
    }

    fn check_models(&self, instances: &[ModelInstance]) -> Result<(), RenderError> {
        if let Some(bad) = instances
            .iter()
            .find(|i| i.model.0 as usize >= self.models.len())
        {
            return Err(RenderError::UnknownModel {
                requested: bad.model.0,
                existing: format_ids(0..self.models.len() as u32),
            });
        }
        Ok(())
    }

    /// Enregistre dans `encoder` le dessin de `frame` vers `target` (taille `target_size`) :
    /// ombre, scène HDR, puis toute la chaîne de post-traitement de `frame.post`.
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`] si une instance référence un modèle non chargé.
    pub fn draw(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        frame: &Frame3d<'_>,
    ) -> Result<(), RenderError> {
        self.check_models(frame.instances)?;
        let mut settings = frame.post.sanitized();
        settings.msaa = self.post.msaa_for(settings.msaa);
        let out_size = (target_size.0.max(1), target_size.1.max(1));
        let scale = settings.render_scale;
        let size = (
            ((out_size.0 as f32 * scale).round() as u32).clamp(1, gpu.max_texture_size()),
            ((out_size.1 as f32 * scale).round() as u32).clamp(1, gpu.max_texture_size()),
        );
        self.post
            .ensure_targets(&gpu.device, size, settings.msaa, settings.bloom.levels);
        if !self.pipelines.iter().any(|(n, _)| *n == settings.msaa) {
            let pipelines = PbrPipelines::new(
                &gpu.device,
                &self.shader,
                (&self.pipeline_layout, &self.morph_pipeline_layout),
                settings.msaa,
            );
            self.pipelines.push((settings.msaa, pipelines));
        }

        // Instances regroupées par modèle : un appel de dessin par (modèle, maillage).
        let mut order: Vec<&ModelInstance> = frame.instances.iter().collect();
        order.sort_by_key(|i| i.model);
        // Poses des modèles animés : matrices d'os à la suite, l'instance garde son décalage.
        let mut pose: Vec<Mat4> = vec![Mat4::IDENTITY];
        let mut raw: Vec<InstanceRaw> = Vec::with_capacity(order.len());
        // Poids de blend shapes : un bloc de zéros (instances sans poids) puis ceux de l'image.
        let mut weights: Vec<f32> = vec![0.0; MAX_MORPH_TARGETS];
        weights.extend_from_slice(frame.morph_weights);
        for instance in &order {
            let mut r = InstanceRaw::from_instance(instance);
            let morph_count = self
                .models
                .get(instance.model.0 as usize)
                .map_or(0, |m| m.morph_names.len());
            if let Some([start, n]) = instance.morph_weights
                && n as usize == morph_count
                && (start + n) as usize <= frame.morph_weights.len()
            {
                r.joints[1] = MAX_MORPH_TARGETS as u32 + start;
            }
            if let Some(skeleton) = self
                .models
                .get(instance.model.0 as usize)
                .and_then(|m| m.skeleton.as_ref())
            {
                r.joints[0] = pose.len() as u32;
                if let Some(joints) = instance
                    .joints
                    .filter(|[_, n]| *n as usize == skeleton.joint_count())
                    .and_then(|[start, n]| {
                        frame
                            .joint_palette
                            .get(start as usize..(start as usize + n as usize))
                    })
                {
                    pose.extend_from_slice(joints);
                    raw.push(r);
                    continue;
                }
                let p = instance.pose.unwrap_or(AnimationPose {
                    clip: None,
                    time: 0.0,
                    looping: true,
                });
                skeleton.sample_pose(p.clip, p.time, p.looping, &mut pose);
            }
            raw.push(r);
        }
        if pose.len() > self.joint_capacity {
            self.joint_capacity = pose.len().next_power_of_two();
            self.joints = joint_buffer(&gpu.device, self.joint_capacity);
            (self.scene_group, self.shadow_group) = make_groups(
                &gpu.device,
                (&self.scene_layout, &self.shadow_layout),
                (
                    &self.scene_buffer,
                    &self.shadow_buffer,
                    &self.joints,
                    &self.morph_weights,
                ),
                (&self.shadow_view, &self.shadow_sampler),
            );
        }
        if weights.len() > self.morph_weight_capacity {
            self.morph_weight_capacity = weights.len().next_power_of_two();
            self.morph_weights = weight_buffer(&gpu.device, self.morph_weight_capacity);
            (self.scene_group, self.shadow_group) = make_groups(
                &gpu.device,
                (&self.scene_layout, &self.shadow_layout),
                (
                    &self.scene_buffer,
                    &self.shadow_buffer,
                    &self.joints,
                    &self.morph_weights,
                ),
                (&self.shadow_view, &self.shadow_sampler),
            );
        }
        gpu.queue
            .write_buffer(&self.morph_weights, 0, bytemuck::cast_slice(&weights));
        let pose_cols: Vec<[[f32; 4]; 4]> = pose.iter().map(Mat4::to_cols_array_2d).collect();
        gpu.queue
            .write_buffer(&self.joints, 0, bytemuck::cast_slice(&pose_cols));
        let mut groups: Vec<(ModelId, std::ops::Range<u32>)> = Vec::new();
        for (index, instance) in order.iter().enumerate() {
            let index = index as u32;
            match groups.last_mut() {
                Some((model, range)) if *model == instance.model => range.end = index + 1,
                _ => groups.push((instance.model, index..index + 1)),
            }
        }
        if raw.len() > self.instance_capacity {
            self.instance_capacity = raw.len().next_power_of_two();
            self.instances = Self::create_instance_buffer(&gpu.device, self.instance_capacity);
        }
        if !raw.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&raw));
        }

        let aspect = out_size.0 as f32 / out_size.1 as f32;
        let light = &frame.light;
        let (center, radius) = self
            .scene_bounds(frame.instances)
            .map_or((Vec3::ZERO, 10.0), |(min, max)| {
                ((min + max) * 0.5, (max - min).length() * 0.5)
            });
        let light_vp = light.shadow_view_projection(center, radius);
        let shadows = light.shadows && !raw.is_empty();
        let view = frame.camera.view();
        let proj = frame.camera.projection(aspect);
        // TAA : décalage sous-pixel de la projection, différent à chaque image.
        let taa = settings.anti_aliasing == AntiAliasing::Taa && frame.continuous;
        let jitter_px = if taa {
            taa_jitter(self.frame_counter())
        } else {
            [0.0, 0.0]
        };
        let jitter_ndc = Mat4::from_translation(Vec3::new(
            jitter_px[0] * 2.0 / size.0 as f32,
            -jitter_px[1] * 2.0 / size.1 as f32,
            0.0,
        ));
        let uniform = SceneUniform {
            view_proj: (jitter_ndc * proj * view).to_cols_array_2d(),
            light_view_proj: light_vp.to_cols_array_2d(),
            camera_pos: frame.camera.position.extend(1.0).to_array(),
            light_dir: light
                .direction
                .normalize_or(Vec3::NEG_Y)
                .extend(if shadows { 1.0 } else { 0.0 })
                .to_array(),
            light_color: (light.color * light.intensity).extend(1.0).to_array(),
            ambient: light.ambient.extend(1.0).to_array(),
            shadow: [
                1.0 / SHADOW_MAP_SIZE as f32,
                frame.sky.map_or(0.0, |s| s.snow_cover),
                0.0,
                0.0,
            ],
        };
        gpu.queue
            .write_buffer(&self.scene_buffer, 0, bytemuck::bytes_of(&uniform));
        gpu.queue.write_buffer(
            &self.shadow_buffer,
            0,
            bytemuck::bytes_of(&light_vp.to_cols_array_2d()),
        );

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if shadows {
                pass.set_bind_group(0, &self.shadow_group, &[]);
                pass.set_vertex_buffer(1, self.instances.slice(..));
                for (model, range) in &groups {
                    if let Some(model) = self.models.get(model.0 as usize) {
                        for mesh in &model.meshes {
                            match &mesh.skin {
                                Some(skin) => {
                                    pass.set_pipeline(&self.skinned_shadow_pipeline);
                                    pass.set_vertex_buffer(2, skin.slice(..));
                                }
                                None => pass.set_pipeline(&self.shadow_pipeline),
                            }
                            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                            pass.set_index_buffer(
                                mesh.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(0..mesh.index_count, 0, range.clone());
                        }
                    }
                }
            }
        }

        // Géométrie massive (phase 21) : culling GPU, puis dessin dans la passe HDR.
        let foliage = frame.sky.as_ref().map(FoliageParams::from);
        self.massive.ensure_samples(&gpu.device, settings.msaa);
        self.massive
            .prepare(gpu, encoder, &frame.camera, aspect, &frame.light, foliage);
        // Ciel, eau, herbe (phase 22), dessinés eux aussi dans la passe HDR.
        if let Some(sky) = &frame.sky {
            self.nature.ensure_samples(&gpu.device, settings.msaa);
            self.nature
                .prepare(gpu, sky, &frame.camera, aspect, frame.water, frame.grass);
        }
        self.draw_scene(encoder, frame, &groups, raw.is_empty(), settings.msaa);
        // Brouillard et pluie relisent la profondeur de la scène (copiée en R32Float si MSAA).
        if frame.sky.is_some() {
            self.post.copy_depth(&gpu.device, encoder);
            if let Some((depth, hdr)) = self.post.scene_views() {
                self.nature.draw_post(gpu, encoder, hdr, depth);
            }
        }

        let post_frame = PostFrame {
            view,
            proj,
            dt: frame.dt,
            time: frame.time,
            reset: !frame.continuous,
            jitter_uv: [jitter_px[0] / size.0 as f32, jitter_px[1] / size.1 as f32],
            light_dir: light.direction,
            contact_shadows: None,
            gi_strength: 0.0,
        };
        self.post
            .run(gpu, encoder, target, out_size, &settings, &post_frame);
        Ok(())
    }

    fn frame_counter(&self) -> u32 {
        self.post.frame_index()
    }

    /// Passe principale : scène PBR vers le tampon HDR + normales.
    fn draw_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        groups: &[(ModelId, std::ops::Range<u32>)],
        empty: bool,
        msaa: u32,
    ) {
        let Some(targets) = self.post.targets.as_ref() else {
            return;
        };
        let Some((_, pipelines)) = self.pipelines.iter().find(|(n, _)| *n == msaa) else {
            return;
        };
        let [r, g, b, a] = frame.clear_color;
        let (color_view, color_resolve) = match targets.hdr_ms.as_ref() {
            Some(ms) => (ms, Some(&targets.hdr[0])),
            None => (&targets.hdr[0], None),
        };
        let (normal_view, normal_resolve) = match targets.normal_ms.as_ref() {
            Some(ms) => (ms, Some(&targets.normal)),
            None => (&targets.normal, None),
        };
        let store_ms = if msaa > 1 {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.pbr_pass"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: color_resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: store_ms,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: normal_view,
                    depth_slice: None,
                    resolve_target: normal_resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 1.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: store_ms,
                    },
                }),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if frame.sky.is_some() {
            self.nature.draw_sky(&mut pass, msaa);
        }
        self.massive.draw(&mut pass, msaa);
        if !empty {
            pass.set_bind_group(0, &self.scene_group, &[]);
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (model, range) in groups {
                if let Some(model) = self.models.get(model.0 as usize) {
                    for mesh in &model.meshes {
                        match (&mesh.skin, &mesh.morph) {
                            (Some(skin), Some(morph)) => {
                                pass.set_pipeline(&pipelines.morph_skinned);
                                pass.set_vertex_buffer(2, skin.slice(..));
                                pass.set_bind_group(2, morph, &[]);
                            }
                            (Some(skin), None) => {
                                pass.set_pipeline(&pipelines.skinned);
                                pass.set_vertex_buffer(2, skin.slice(..));
                            }
                            (None, Some(morph)) => {
                                pass.set_pipeline(&pipelines.morph);
                                pass.set_bind_group(2, morph, &[]);
                            }
                            (None, None) => pass.set_pipeline(&pipelines.plain),
                        }
                        if let Some(material) = model.materials.get(mesh.material) {
                            pass.set_bind_group(1, material, &[]);
                            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                            pass.set_index_buffer(
                                mesh.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(0..mesh.index_count, 0, range.clone());
                        }
                    }
                }
            }
        }
        if frame.sky.is_some() {
            self.nature
                .draw_surfaces(&mut pass, frame.water, frame.grass, msaa);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_layouts_have_expected_sizes() {
        assert_eq!(std::mem::size_of::<Vertex3d>(), 32);
        assert_eq!(std::mem::size_of::<InstanceRaw>(), 144);
        assert_eq!(std::mem::size_of::<SkinVertex>(), 32);
        assert_eq!(std::mem::size_of::<SceneUniform>(), 208);
        assert_eq!(std::mem::size_of::<MaterialUniform>(), 48);
        assert_eq!(std::mem::size_of::<MorphInfo>(), 272);
    }
}
