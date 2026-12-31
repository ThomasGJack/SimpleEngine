//! Phase 104 — Rayons : effets ray tracés temps réel à partir du G-buffer.
//!
//! - reflets (lobe GGX, couleur relue à l'écran quand le point touché est visible, sinon
//!   éclairage direct de la surface touchée) et occlusion ambiante, à pleine ou mi-résolution ;
//! - débruitage : accumulation temporelle reprojetée + filtre « à trous » guidé par la
//!   profondeur et les normales (`denoise.wgsl`) ;
//! - path tracing temps réel : un échantillon par pixel et par image du path tracer de
//!   référence (`three::reference`), accumulé tant que la vue ne bouge pas, débruité tant
//!   qu'il reste peu d'échantillons.
//!
//! Tout passe par des requêtes de rayons wgpu (`EXPERIMENTAL_RAY_QUERY`) : NVIDIA, AMD et
//! Intel avec un pilote Vulkan / DirectX 12 qui les annonce. Rien de ce module n'existe sur un
//! GPU sans ray tracing matériel : le rendu garde SSAO, SSR et la carte d'ombre.

use crate::three::pipelines::{ComputePipeline, Job, Later, RenderPipeline};
use crate::three::profile::GpuTimer;
use glam::{Mat4, Vec3};
use serde::Serialize;

use super::SceneTlas;
use super::glass::GlassMirror;
use crate::GpuContext;
use crate::three::lamp::{LAMP_WGSL, RayLamps};
use crate::three::reference::{ReferenceTracer, SKY_LOOKUP_WGSL, TraceRequest};
use crate::three::{brdf, lueur};

/// Format des textures des effets (lisibles avec filtrage par le post-traitement).
const RT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Format de l'accumulation du path tracing (précision sur des milliers d'échantillons).
const ACCUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// Écart entre deux tranches d'uniformes du débruitage (alignement des décalages dynamiques).
const DENOISE_SLOT: u64 = 512;
/// Lampes vues dans les reflets, les plus proches de la caméra.
pub(crate) const MAX_LAMPS: usize = 256;
/// Rugosité sous laquelle un reflet montre des détails : tracé à pleine résolution, même quand le
/// reste est à mi-résolution.
const SMOOTH: f32 = 0.4;
/// La même limite sur une surface dressée sans vernis ni métal poli : un mur mouillé reste flou.
const SMOOTH_WALL: f32 = 0.24;
/// Plus grand rapport entre les rebonds d'un pixel et ceux des sondes : au-delà, le point est presque
/// noir pour elles et le rapport ne dit plus rien.
const BOUNCE_MAX: f32 = 32.0;
/// Tranches d'uniformes : 1 temporelle + 5 passes à trous au plus.
const DENOISE_SLOTS: u64 = 6;
/// Passes à trous des rebonds : ils demandent un filtre plus large que les reflets et l'occlusion. La
/// dernière ne touche que les pixels tout juste découverts.
const BOUNCE_PASSES: u64 = 5;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TraceParams {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky: [f32; 4],
    ambient: [f32; 4],
    opts: [u32; 4],
    tune: [f32; 4],
    full: [u32; 4],
    moving_lo: [f32; 4],
    moving_hi: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DenoiseParams {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    steady_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    inv_prev_view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    prev_camera: [f32; 4],
    size: [u32; 4],
    tune: [f32; 4],
    full: [u32; 4],
}

/// Ce que la passe hybride doit faire à cette image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HybridRequest {
    pub reflections: bool,
    pub ao: bool,
    /// Lumière des rebonds par pixel, à la place de celle des sondes de Lueur.
    pub bounce: bool,
    pub half_resolution: bool,
    /// Reflets des seules surfaces lisses ([`SMOOTH`]).
    pub smooth_only: bool,
    pub denoise: bool,
    pub ao_radius: f32,
    pub ao_samples: u32,
    pub reflection_roughness: f32,
    /// Rayons par pixel multipliés (capture : image unique, sans historique à accumuler).
    pub rays_multiplier: u32,
}

/// Paramètres du path tracing temps réel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PathRequest {
    pub bounces: u32,
    pub max_samples: u32,
    pub denoise: bool,
    /// Échantillons tracés à cette image (1 en temps réel, plus pour une capture).
    pub samples_per_frame: u32,
    /// Luminance maximale d'un échantillon (0 = aucune limite).
    pub clamp: f32,
    /// Garde l'accumulation même pour une capture (image de référence en plusieurs envois).
    pub keep: bool,
    /// Phase 210 : objectif réel de la caméra.
    pub lens: Option<crate::ThinLens>,
}

/// Vue et lumière de l'image (matrices avec la gigue TAA, comme la scène tramée).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RtFrame {
    pub view_proj: Mat4,
    /// Phase 210 : objectif réel de la caméra, pour le path tracing.
    pub lens: Option<crate::ThinLens>,
    /// La même sans la gigue TAA : suivi des points d'une image à l'autre.
    pub steady_view_proj: Mat4,
    /// Écart d'un modèle simplifié affiché, en part de la distance à la caméra.
    pub lod_gap: f32,
    pub camera: Vec3,
    pub sun_dir: Vec3,
    pub sun_color: Vec3,
    /// Part du soleil qui traverse les nuages : 0, aucun rayon ne le cherche.
    pub sun_left: f32,
    /// Fond uniforme (rgb) ; w = 1 : la table du ciel.
    pub sky: [f32; 4],
    /// Lumière ambiante, sans Lueur.
    pub ambient: Vec3,
    /// Force du jour dans l'unité de la scène ([`crate::Frame3d::drawn_light`]), au moins 1.
    pub daylight: f32,
    /// Historique à oublier (coupure de caméra, capture).
    pub reset: bool,
}

/// Entrées lues dans le G-buffer de la scène (taille interne).
pub(crate) struct GBuffer<'a> {
    pub depth: &'a wgpu::TextureView,
    pub normal: &'a wgpu::TextureView,
    pub hdr: &'a wgpu::TextureView,
    pub specular: &'a wgpu::TextureView,
    pub indirect: &'a wgpu::TextureView,
    /// Vitesse des objets (phase 124), si l'image précédente est connue.
    pub velocity: Option<&'a wgpu::TextureView>,
    pub size: (u32, u32),
}

/// Scène vue par les rayons.
pub(crate) struct RayScene<'a> {
    pub tlas: SceneTlas<'a>,
    pub materials: &'a wgpu::Buffer,
    /// Table du ciel.
    pub sky: &'a wgpu::Buffer,
    /// Lampes : (position, portée), (couleur × intensité, 0).
    pub lamps: &'a RayLamps,
    pub lueur: lueur::LueurBindings<'a>,
}

/// Résultats prêts pour l'éclairage en espace écran : reflets, occlusion, profondeur de vue
/// des pixels tracés (remontée bilatérale à mi-résolution).
#[derive(Clone)]
pub(crate) struct HybridOutput {
    pub reflections: Option<wgpu::TextureView>,
    pub ao: Option<wgpu::TextureView>,
    /// Lumière des rebonds, puis celle des sondes que contient l'image.
    pub bounce: Option<[wgpu::TextureView; 2]>,
    pub meta: wgpu::TextureView,
    pub half: bool,
    /// À mi-résolution : reflets des surfaces lisses, à pleine résolution.
    pub smooth: Option<wgpu::TextureView>,
}

/// État lisible du ray tracing après la dernière image (outil MCP `get_ray_tracing`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RayTracingStats {
    /// Le GPU fait du ray tracing matériel (requêtes de rayons).
    pub supported: bool,
    /// Lecture des sommets touchés (normales exactes, path tracing).
    pub vertex_return: bool,
    /// Explication lisible : actif, coupé par le réglage, ou pourquoi le GPU ne peut pas.
    pub status: String,
    /// Effets réellement ray tracés à la dernière image.
    pub shadows: bool,
    /// Reflets ray tracés.
    pub reflections: bool,
    /// Occlusion ambiante ray tracée.
    pub ao: bool,
    /// Lumière des rebonds calculée pour chaque pixel.
    pub bounce_light: bool,
    /// Éclairage de chaque pixel par les rayons (préréglage ultra).
    pub path_lighting: bool,
    /// Cet éclairage utilise un programme taillé pour la scène (`path_fitted`).
    pub path_fitted: bool,
    /// Lumière concentrée par le verre, l'eau ou le métal poli ajoutée à cette image.
    pub caustics: bool,
    /// Image entière en path tracing.
    pub path_tracing: bool,
    /// Débruitage actif.
    pub denoise: bool,
    /// Taille des textures tracées (mi-résolution ou pleine).
    pub trace_size: [u32; 2],
    /// Instances dans les TLAS (décor immobile et objets mobiles).
    pub instances: u32,
    /// Reconstructions depuis le début : TLAS du décor, TLAS des objets mobiles.
    pub rebuilds: [u64; 2],
    /// Échantillons accumulés par pixel (path tracing).
    pub path_samples: u32,
    /// Replis utilisés à la place (carte d'ombre, SSAO, SSR…).
    pub fallbacks: Vec<String>,
}

impl RayTracingStats {
    /// JSON pour `RenderInfo` / MCP.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

pub(crate) struct Targets {
    size: (u32, u32),
    half: bool,
    path: bool,
    bounce: bool,
    raw_refl: wgpu::TextureView,
    raw_ao: wgpu::TextureView,
    hist_refl: [wgpu::TextureView; 2],
    hist_ao: [wgpu::TextureView; 2],
    meta: [wgpu::TextureView; 2],
    tmp_refl: [wgpu::TextureView; 2],
    tmp_ao: [wgpu::TextureView; 2],
    /// Rebonds : tirage, historique, étapes du filtre.
    raw_bounce: wgpu::TextureView,
    /// Rebonds lus dans les sondes par le shader des surfaces.
    probes: wgpu::TextureView,
    hist_bounce: [wgpu::TextureView; 2],
    tmp_bounce: [wgpu::TextureView; 2],
    accum: [wgpu::TextureView; 2],
}

pub(super) fn storage_texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    // Ces formats peuvent être effacés d'un coup (`renderer/level_change.rs`).
    let cleared = if matches!(format, RT_FORMAT | ACCUM_FORMAT) {
        wgpu::TextureUsages::RENDER_ATTACHMENT
    } else {
        wgpu::TextureUsages::empty()
    };
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | cleared,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Forme des textures d'un tracé.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shape {
    size: (u32, u32),
    half: bool,
    path: bool,
    bounce: bool,
}

impl Shape {
    /// Crée les textures.
    pub(crate) fn build(self, device: &wgpu::Device) -> Targets {
        Targets::new(device, self.size, self.half, self.path, self.bounce)
    }
}

impl Targets {
    /// Toutes les textures.
    pub(crate) fn textures(&self) -> Vec<&wgpu::Texture> {
        let pairs = [
            &self.hist_refl,
            &self.hist_ao,
            &self.meta,
            &self.tmp_refl,
            &self.tmp_ao,
            &self.hist_bounce,
            &self.tmp_bounce,
            &self.accum,
        ];
        let single = [&self.raw_refl, &self.raw_ao, &self.raw_bounce, &self.probes];
        (pairs.into_iter().flatten().chain(single))
            .map(wgpu::TextureView::texture)
            .collect()
    }

    fn shape(&self) -> Shape {
        Shape {
            size: self.size,
            half: self.half,
            path: self.path,
            bounce: self.bounce,
        }
    }

    fn new(device: &wgpu::Device, size: (u32, u32), half: bool, path: bool, bounce: bool) -> Self {
        let t = |label: &str| storage_texture(device, label, size, RT_FORMAT);
        let b = |label: &str| {
            storage_texture(device, label, if bounce { size } else { (1, 1) }, RT_FORMAT)
        };
        let accum_size = if path { size } else { (1, 1) };
        Self {
            size,
            half,
            path,
            bounce,
            probes: b("se_render.rt_probes"),
            raw_bounce: b("se_render.rt_bounce_raw"),
            hist_bounce: [b("se_render.rt_bounce_a"), b("se_render.rt_bounce_b")],
            tmp_bounce: [b("se_render.rt_bounce_t0"), b("se_render.rt_bounce_t1")],
            raw_refl: t("se_render.rt_refl_raw"),
            raw_ao: t("se_render.rt_ao_raw"),
            hist_refl: [t("se_render.rt_refl_a"), t("se_render.rt_refl_b")],
            hist_ao: [t("se_render.rt_ao_a"), t("se_render.rt_ao_b")],
            meta: [t("se_render.rt_meta_a"), t("se_render.rt_meta_b")],
            tmp_refl: [t("se_render.rt_refl_t0"), t("se_render.rt_refl_t1")],
            tmp_ao: [t("se_render.rt_ao_t0"), t("se_render.rt_ao_t1")],
            accum: [
                storage_texture(device, "se_render.rt_accum_a", accum_size, ACCUM_FORMAT),
                storage_texture(device, "se_render.rt_accum_b", accum_size, ACCUM_FORMAT),
            ],
        }
    }
}

pub(super) fn tex(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn storage(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn read_buffer(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn uniform(binding: u32, dynamic: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn view_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

/// Surfaces au reflet détaillé ([`SMOOTH`], [`SMOOTH_WALL`]), en WGSL.
pub(crate) fn smooth_source() -> String {
    format!(
        "fn shows_detail(n: vec3<f32>, roughness: f32) -> bool {{ \
         return roughness < select({SMOOTH:?}, {SMOOTH_WALL:?}, abs(n.y) < 0.2); }}"
    )
}

pub(crate) fn bounce_max_source() -> String {
    format!("const BOUNCE_MAX: f32 = {BOUNCE_MAX:?};")
}

/// Source WGSL du débruitage.
fn denoise_source() -> String {
    include_str!("denoise.wgsl").replacen("//#smooth", &smooth_source(), 1)
}

/// Source WGSL de la passe de tracé selon la lecture des sommets touchés.
pub(crate) fn hybrid_source(vertex_return: bool) -> String {
    let src = &include_str!("hybrid.wgsl")
        .replacen("//#smooth", &smooth_source(), 1)
        .replacen("//#bounce_max", &bounce_max_source(), 1)
        .replacen("//#falloff", brdf::FALLOFF_WGSL, 1)
        .replacen("//#lamp", LAMP_WGSL, 1)
        .replacen("//#transmission", super::TRANSMISSION_WGSL, 1)
        .replacen("//#sky_lookup", SKY_LOOKUP_WGSL, 1)
        .replacen("//#lueur", &lueur::pbr_block(), 1);
    if vertex_return {
        src.replacen(
            "//#vertex_return_enable",
            "enable wgpu_ray_query_vertex_return;",
            1,
        )
        .replacen(
            "//#tlas_binding",
            "@group(0) @binding(1) var tlas: acceleration_structure<vertex_return>;\n\
             @group(0) @binding(11) var tlas_moving: acceleration_structure<vertex_return>;",
            1,
        )
        .replace("RAY_QUERY_TYPE", "ray_query<vertex_return>")
        .replace(
            "//#hit_normal",
            "let v = getCommittedHitVertexPositions(&rq);\n    \
             var nn = normalize(h.object_to_world * vec4<f32>(cross(v[1] - v[0], v[2] - v[0]), 0.0));\n    \
             if dot(nn, dir) > 0.0 {\n        nn = -nn;\n    }\n    \
             out.normal = nn;",
        )
    } else {
        src.replacen("//#vertex_return_enable", "", 1)
            .replacen(
                "//#tlas_binding",
                "@group(0) @binding(1) var tlas: acceleration_structure;\n\
                 @group(0) @binding(11) var tlas_moving: acceleration_structure;",
                1,
            )
            .replace("RAY_QUERY_TYPE", "ray_query")
            // Sans les sommets : la normale est approchée par la direction d'arrivée.
            .replace("//#hit_normal", "out.normal = -dir;")
    }
}

/// Textures, uniformes et historique d'un tracé et de son débruitage.
struct Stage {
    params: wgpu::Buffer,
    denoise_params: wgpu::Buffer,
    targets: Option<Targets>,
    /// Textures créées d'avance, et celles qui ne servent plus.
    spare: Option<Targets>,
    old: Option<Targets>,
    prev_view_proj: Option<Mat4>,
    hist_cur: usize,
}

impl Stage {
    fn new(device: &wgpu::Device) -> Self {
        let uniform = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            params: uniform(
                "se_render.rt_hybrid_params",
                std::mem::size_of::<TraceParams>() as u64,
            ),
            denoise_params: uniform("se_render.rt_denoise_params", DENOISE_SLOT * DENOISE_SLOTS),
            targets: None,
            spare: None,
            old: None,
            prev_view_proj: None,
            hist_cur: 0,
        }
    }
}

/// Passes ray tracées temps réel (reflets, AO, path tracing) et leur débruitage.
pub(crate) struct HybridTracer {
    vertex_return: bool,
    layout: wgpu::BindGroupLayout,
    /// Les deux tracés sont les plus longs à compiler (6 s et 3,5 s sur une RTX) : ils suivent
    /// à côté pendant que les modèles se lisent.
    hybrid: Later<ComputePipeline>,
    /// Le même, pour les seuls reflets nets.
    sharp: Later<ComputePipeline>,
    /// Reflets des vitres : profondeur et normale de la plus proche au groupe 1.
    glass: Later<ComputePipeline>,
    glass_layout: wgpu::BindGroupLayout,
    glass_params: wgpu::Buffer,
    /// Sortie des rebonds quand personne ne les demande.
    unused: [wgpu::TextureView; 2],
    denoise_layout: wgpu::BindGroupLayout,
    temporal: ComputePipeline,
    atrous: ComputePipeline,
    /// Les mêmes pour les reflets nets seuls, sans rien suivre des rebonds.
    temporal_sharp: ComputePipeline,
    atrous_sharp: ComputePipeline,
    blit_layout: wgpu::BindGroupLayout,
    blit: RenderPipeline,
    lamps: wgpu::Buffer,
    /// Reflets et occlusion (ou path tracing).
    stage: Stage,
    /// Reflets des surfaces lisses à pleine résolution, quand `stage` est à mi-résolution.
    smooth: Stage,
    frame: u32,
    /// Path tracing : (empreinte de la vue et de la scène, échantillons accumulés).
    path_state: Option<(u64, u32)>,
    /// Vue de l'image de référence en cours, et échantillons visés.
    path_view: Option<TraceRequest>,
    path_max: u32,
    accum_cur: usize,
}

/// Empreinte d'une vue, de ses réglages et de la scène (relance du path tracing).
fn hash_view(m: Mat4, options: &[f32], scene: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for v in m.to_cols_array() {
        v.to_bits().hash(&mut h);
    }
    for v in options {
        v.to_bits().hash(&mut h);
    }
    scene.hash(&mut h);
    h.finish()
}

impl HybridTracer {
    pub(crate) fn new(
        gpu: &GpuContext,
        vertex_return: bool,
        hdr_format: wgpu::TextureFormat,
    ) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.rt_hybrid"),
            source: wgpu::ShaderSource::Wgsl(hybrid_source(vertex_return).into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rt_hybrid_layout"),
            entries: &[
                uniform(0, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure { vertex_return },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 11,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure { vertex_return },
                    count: None,
                },
                read_buffer(2),
                tex(3),
                tex(4),
                tex(5),
                storage(6, RT_FORMAT),
                storage(7, RT_FORMAT),
                read_buffer(8),
                read_buffer(9),
                tex(10),
                storage(12, RT_FORMAT),
                tex(20),
                storage(21, RT_FORMAT),
                tex(22),
                tex(23),
            ]
            .into_iter()
            .chain(lueur::pbr_layout_entries(wgpu::ShaderStages::COMPUTE))
            .collect::<Vec<_>>(),
        });
        let compute = |label: &'static str,
                       layouts: &[&wgpu::BindGroupLayout],
                       m: &wgpu::ShaderModule,
                       entry: &'static str,
                       constants: &'static [(&'static str, f64)]| {
            let layouts: Vec<_> = layouts.iter().map(|l| Some(*l)).collect();
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &layouts,
                immediate_size: 0,
            });
            let (device, module) = (device.clone(), m.clone());
            move || {
                crate::three::pipelines::compute(
                    &device,
                    &wgpu::ComputePipelineDescriptor {
                        label: Some(label),
                        layout: Some(&pl),
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions {
                            constants,
                            ..Default::default()
                        },
                        cache: None,
                    },
                )
            }
        };
        let hybrid = Later::new(compute(
            "se_render.rt_hybrid_pipeline",
            &[&layout],
            &module,
            "cs_hybrid",
            &[],
        ));
        let sharp = Later::new(compute(
            "se_render.rt_sharp_pipeline",
            &[&layout],
            &module,
            "cs_hybrid",
            &[("SHARP_ONLY", 1.0)],
        ));
        let glass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rt_glass_layout"),
            entries: &[tex(0), tex(1)],
        });
        let glass = Later::new(compute(
            "se_render.rt_glass_pipeline",
            &[&layout, &glass_layout],
            &module,
            "cs_glass",
            &[],
        ));
        let denoise_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.rt_denoise"),
            source: wgpu::ShaderSource::Wgsl(denoise_source().into()),
        });
        let denoise_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rt_denoise_layout"),
            entries: &[
                uniform(0, true),
                tex(1),
                tex(2),
                tex(3),
                tex(4),
                tex(5),
                tex(6),
                tex(7),
                storage(8, RT_FORMAT),
                storage(9, RT_FORMAT),
                storage(10, RT_FORMAT),
                tex(11),
                tex(12),
                tex(13),
                storage(14, RT_FORMAT),
            ],
        });
        let temporal = compute(
            "se_render.rt_temporal_pipeline",
            &[&denoise_layout],
            &denoise_module,
            "cs_temporal",
            &[],
        )();
        let atrous = compute(
            "se_render.rt_atrous_pipeline",
            &[&denoise_layout],
            &denoise_module,
            "cs_atrous",
            &[],
        )();
        let [temporal_sharp, atrous_sharp] = [
            ("se_render.rt_temporal_sharp_pipeline", "cs_temporal"),
            ("se_render.rt_atrous_sharp_pipeline", "cs_atrous"),
        ]
        .map(|(label, entry)| {
            compute(
                label,
                &[&denoise_layout],
                &denoise_module,
                entry,
                &[("SHARP_ONLY", 1.0)],
            )()
        });
        let blit_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.rt_blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rt_blit_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                visibility: wgpu::ShaderStages::FRAGMENT,
                ..tex(0)
            }],
        });
        let blit_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.rt_blit_pipeline_layout"),
            bind_group_layouts: &[Some(&blit_layout)],
            immediate_size: 0,
        });
        let blit = crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.rt_blit_pipeline"),
                layout: Some(&blit_pl),
                vertex: wgpu::VertexState {
                    module: &blit_module,
                    entry_point: Some("vs_blit"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &blit_module,
                    entry_point: Some("fs_blit"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: hdr_format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            },
        );
        Self {
            vertex_return,
            lamps: lamp_buffer(device, 4096),
            layout,
            hybrid,
            sharp,
            glass,
            glass_layout,
            glass_params: Stage::new(device).params,
            unused: ["se_render.rt_unused_a", "se_render.rt_unused_b"]
                .map(|label| storage_texture(device, label, (1, 1), RT_FORMAT)),
            denoise_layout,
            temporal,
            atrous,
            temporal_sharp,
            atrous_sharp,
            blit_layout,
            blit,
            stage: Stage::new(device),
            smooth: Stage::new(device),
            frame: 0,
            path_state: None,
            path_view: None,
            path_max: 0,
            accum_cur: 0,
        }
    }

    /// Ajoute à `jobs` la compilation des tracés qui manque encore.
    pub(crate) fn plan(&self, jobs: &mut Vec<Job>) {
        self.hybrid.plan(jobs);
        self.sharp.plan(jobs);
        self.glass.plan(jobs);
    }

    /// Le tracé des reflets, de l'occlusion et des rebonds est compilé.
    pub(crate) fn ready(&self) -> bool {
        self.hybrid.ready() && self.sharp.ready()
    }

    /// Le tracé des reflets des vitres est compilé.
    pub(crate) fn glass_ready(&self) -> bool {
        self.glass.ready()
    }

    /// Échantillons accumulés par le path tracing temps réel.
    pub(crate) fn path_samples(&self) -> u32 {
        self.path_state.map_or(0, |(_, n)| n)
    }

    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`.
    pub(crate) fn move_origin(&mut self, delta: glam::DVec3) {
        for stage in [&mut self.stage, &mut self.smooth] {
            crate::three::post::move_view(&mut stage.prev_view_proj, delta);
        }
    }

    /// Oublie l'historique (effets coupés : la prochaine activation repart de zéro).
    pub(crate) fn idle(&mut self) {
        self.stage.prev_view_proj = None;
        self.smooth.prev_view_proj = None;
        self.path_state = None;
    }

    /// Formes que prendraient les textures des deux tracés pour une image de `size` pixels, avec
    /// (`bounce`) ou sans la lumière des rebonds, avec (`mirrors`) ou sans les reflets.
    pub(crate) fn shapes(
        &self,
        size: (u32, u32),
        bounce: bool,
        mirrors: bool,
    ) -> [Option<Shape>; 2] {
        let stages = [(&self.stage, bounce, true), (&self.smooth, false, mirrors)];
        stages.map(|(stage, bounce, used)| {
            let now = stage.targets.as_ref().filter(|_| used)?.shape();
            let side = |n: u32| if now.half { n.div_ceil(2) } else { n }.max(1);
            let next = Shape {
                size: (side(size.0), side(size.1)),
                bounce,
                ..now
            };
            (next != now).then_some(next)
        })
    }

    /// Range des textures créées d'avance, et rend celles qui ne servent plus.
    pub(crate) fn exchange(&mut self, spares: [Option<Targets>; 2]) -> [Option<Targets>; 2] {
        let [first, second] = spares;
        [(&mut self.stage, first), (&mut self.smooth, second)].map(|(stage, spare)| {
            stage.spare = spare;
            stage.old.take()
        })
    }

    fn ensure(
        &mut self,
        device: &wgpu::Device,
        size: (u32, u32),
        half: bool,
        path: bool,
        bounce: bool,
    ) {
        let shape = Shape {
            size,
            half,
            path,
            bounce,
        };
        if self
            .stage
            .targets
            .as_ref()
            .is_none_or(|t| t.shape() != shape)
        {
            let next = (self.stage.spare.take())
                .filter(|t| t.shape() == shape)
                .unwrap_or_else(|| shape.build(device));
            self.stage.old = self.stage.targets.replace(next);
            self.stage.prev_view_proj = None;
            self.path_state = None;
        }
    }

    fn trace_params(
        &self,
        f: &RtFrame,
        size: (u32, u32),
        flags: u32,
        tune: [f32; 4],
        full: [u32; 4],
        (lo, hi): (Vec3, Vec3),
    ) -> TraceParams {
        TraceParams {
            inv_view_proj: f.view_proj.inverse().to_cols_array_2d(),
            view_proj: f.view_proj.to_cols_array_2d(),
            camera: f.camera.extend(1.0).to_array(),
            sun_dir: f
                .sun_dir
                .normalize_or(Vec3::NEG_Y)
                .extend(f.sun_left)
                .to_array(),
            sun_color: f.sun_color.extend(1.0).to_array(),
            sky: f.sky,
            ambient: f.ambient.extend(0.0).to_array(),
            opts: [size.0, size.1, self.frame, flags],
            tune,
            full,
            moving_lo: lo.extend(0.0).to_array(),
            moving_hi: hi.extend(0.0).to_array(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn trace_group(
        &self,
        device: &wgpu::Device,
        scene: &RayScene<'_>,
        g: &GBuffer<'_>,
        params: &wgpu::Buffer,
        // Reflets, occlusion et rebonds écrits.
        [refl, ao, bounce, probes]: [&wgpu::TextureView; 4],
        // Rebonds déjà lissés de cette image, et ce qu'en disaient les sondes.
        known: Option<&[wgpu::TextureView; 2]>,
    ) -> wgpu::BindGroup {
        let [lit, guess] = known.map_or([g.indirect; 2], |k| [&k[0], &k[1]]);
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::AccelerationStructure(scene.tlas.still),
            },
            wgpu::BindGroupEntry {
                binding: 11,
                resource: wgpu::BindingResource::AccelerationStructure(scene.tlas.moving),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: scene.materials.as_entire_binding(),
            },
            view_entry(3, g.depth),
            view_entry(4, g.normal),
            view_entry(5, g.hdr),
            view_entry(6, refl),
            view_entry(7, ao),
            wgpu::BindGroupEntry {
                binding: 8,
                resource: self.lamps.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: scene.sky.as_entire_binding(),
            },
            view_entry(10, g.specular),
            view_entry(12, bounce),
            view_entry(20, g.indirect),
            view_entry(21, probes),
            view_entry(22, lit),
            view_entry(23, guess),
        ];
        entries.extend(scene.lueur.entries());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.rt_hybrid_group"),
            layout: &self.layout,
            entries: &entries,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn denoise_group(
        &self,
        device: &wgpu::Device,
        g: &GBuffer<'_>,
        inputs: [&wgpu::TextureView; 7],
        outputs: [&wgpu::TextureView; 4],
    ) -> wgpu::BindGroup {
        let [
            refl_in,
            ao_in,
            bounce_in,
            refl_hist,
            ao_hist,
            bounce_hist,
            meta_hist,
        ] = inputs;
        let [refl_out, ao_out, bounce_out, meta_out] = outputs;
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.rt_denoise_group"),
            layout: &self.denoise_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.stage.denoise_params,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<DenoiseParams>() as u64),
                    }),
                },
                view_entry(1, g.depth),
                view_entry(2, g.normal),
                view_entry(3, refl_in),
                view_entry(4, ao_in),
                view_entry(5, refl_hist),
                view_entry(6, ao_hist),
                view_entry(7, meta_hist),
                view_entry(8, refl_out),
                view_entry(9, ao_out),
                view_entry(10, meta_out),
                view_entry(11, g.velocity.unwrap_or(g.depth)),
                view_entry(12, bounce_in),
                view_entry(13, bounce_hist),
                view_entry(14, bounce_out),
            ],
        })
    }

    fn dispatch(
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &ComputePipeline,
        group: &wgpu::BindGroup,
        offset: Option<u32>,
        size: (u32, u32),
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.rt_pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        match offset {
            Some(o) => pass.set_bind_group(0, group, &[o]),
            None => pass.set_bind_group(0, group, &[]),
        }
        pass.dispatch_workgroups(size.0.div_ceil(8), size.1.div_ceil(8), 1);
    }

    /// Écrit les tranches d'uniformes du débruitage : 0 = temporelle, 1.. = à trous.
    #[allow(clippy::too_many_arguments)]
    fn write_denoise(
        &self,
        gpu: &GpuContext,
        f: &RtFrame,
        t: &Targets,
        g: &GBuffer<'_>,
        // Historique à oublier, taches isolées à retirer (image unique), surfaces lisses seules.
        (reset, still, smooth): (bool, bool, bool),
        path: bool,
        accumulate: bool,
    ) {
        let prev = self.stage.prev_view_proj.unwrap_or(f.steady_view_proj);
        let inv_prev = prev.inverse();
        // L'œil est le point que la projection envoie à l'infini.
        let eye = inv_prev * glam::Vec4::Z;
        let eye = if eye.w.abs() > 1e-6 {
            (eye.truncate() / eye.w).extend(1.0)
        } else {
            glam::Vec4::ZERO
        };
        // Largeur d'un texel à 1 m : la 2e ligne de la projection donne l'ouverture verticale.
        let zoom = f.steady_view_proj.row(1).truncate().length().max(1e-4);
        let texel = 2.0 / (zoom * t.size.1 as f32);
        let mut data = vec![0u8; (DENOISE_SLOT * DENOISE_SLOTS) as usize];
        for slot in 0..DENOISE_SLOTS {
            let step = if slot == 0 {
                0.0
            } else {
                (1u32 << (slot - 1)) as f32
            };
            // Sans débruitage, l'étape temporelle ne fait que recopier (et poser la profondeur).
            let (max_refl, max_ao) = if accumulate { (12.0, 32.0) } else { (1.0, 1.0) };
            let p = DenoiseParams {
                inv_view_proj: f.view_proj.inverse().to_cols_array_2d(),
                view_proj: f.view_proj.to_cols_array_2d(),
                steady_view_proj: f.steady_view_proj.to_cols_array_2d(),
                prev_view_proj: prev.to_cols_array_2d(),
                inv_prev_view_proj: inv_prev.to_cols_array_2d(),
                camera: f.camera.extend(texel).to_array(),
                prev_camera: eye.to_array(),
                size: [
                    t.size.0,
                    t.size.1,
                    if t.half { 2 } else { 1 },
                    u32::from(reset)
                        | (u32::from(still && accumulate) << 1)
                        | (u32::from(t.bounce) << 2),
                ],
                tune: [step, max_refl, max_ao, if path { 1.0 } else { 0.0 }],
                full: [
                    g.size.0,
                    g.size.1,
                    u32::from(g.velocity.is_some()),
                    u32::from(smooth),
                ],
            };
            let start = (slot * DENOISE_SLOT) as usize;
            let bytes = bytemuck::bytes_of(&p);
            data[start..start + bytes.len()].copy_from_slice(bytes);
        }
        gpu.queue.write_buffer(&self.stage.denoise_params, 0, &data);
    }

    /// Phase 105 : oublie les images précédentes (tirage des rayons). L'accumulation de
    /// l'image de référence repart déjà de zéro d'elle-même, sauf quand elle est tenue.
    pub(crate) fn forget(&mut self) {
        self.frame = 0;
        for stage in [&mut self.stage, &mut self.smooth] {
            stage.hist_cur = 0;
            stage.prev_view_proj = None;
        }
    }

    /// Reflets et occlusion ray tracés, débruités. `None` si rien n'est demandé.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_hybrid(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        scene: &RayScene<'_>,
        g: &GBuffer<'_>,
        f: &RtFrame,
        req: &HybridRequest,
        timer: &mut GpuTimer,
    ) -> Option<HybridOutput> {
        let labels = ["rayons : tracé", "rayons : lissage"];
        let mut out = self.run_stage(gpu, encoder, scene, g, f, req, None, (timer, labels))?;
        if req.half_resolution && req.reflections {
            // Une carrosserie ou une vitre montre des détails d'un pixel.
            std::mem::swap(&mut self.stage, &mut self.smooth);
            let sharp = HybridRequest {
                ao: false,
                bounce: false,
                half_resolution: false,
                smooth_only: true,
                ..*req
            };
            let labels = ["reflets nets : tracé", "reflets nets : lissage"];
            out.smooth = self
                .run_stage(
                    gpu,
                    encoder,
                    scene,
                    g,
                    f,
                    &sharp,
                    out.bounce.as_ref(),
                    (timer, labels),
                )
                .and_then(|o| o.reflections);
            std::mem::swap(&mut self.stage, &mut self.smooth);
        }
        Some(out)
    }

    fn write_lamps(&mut self, gpu: &GpuContext, lamps: &RayLamps) {
        let rows = lamps.rows.as_slice();
        let bytes = std::mem::size_of_val(rows) as u64;
        if bytes > self.lamps.size() {
            self.lamps = lamp_buffer(&gpu.device, bytes.next_power_of_two());
        }
        if !rows.is_empty() {
            gpu.queue
                .write_buffer(&self.lamps, 0, bytemuck::cast_slice(rows));
        }
    }

    /// Reflets des vitres déjà dessinées dans `glass` ; `rays` : tirages de lampes par pixel.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_glass(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        scene: &RayScene<'_>,
        g: &GBuffer<'_>,
        f: &RtFrame,
        glass: &GlassMirror,
        rays: u32,
    ) {
        let Some([depth, normal, seen]) = glass.views() else {
            return;
        };
        self.write_lamps(gpu, scene.lamps);
        let params = self.trace_params(
            f,
            g.size,
            1 | (u32::from(scene.tlas.any_moving) << 6),
            [0.0, 1.0, 0.0, f.lod_gap],
            [g.size.0, g.size.1, scene.lamps.count, rays],
            scene.tlas.moving_box,
        );
        gpu.queue
            .write_buffer(&self.glass_params, 0, bytemuck::bytes_of(&params));
        let groups = [
            self.trace_group(
                &gpu.device,
                scene,
                g,
                &self.glass_params,
                [seen, glass.none(), &self.unused[0], &self.unused[1]],
                None,
            ),
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.rt_glass_group"),
                layout: &self.glass_layout,
                entries: &[view_entry(0, depth), view_entry(1, normal)],
            }),
        ];
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.rt_glass_pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(self.glass.get());
        pass.set_bind_group(0, &groups[0], &[]);
        pass.set_bind_group(1, &groups[1], &[]);
        pass.dispatch_workgroups(g.size.0.div_ceil(8), g.size.1.div_ceil(8), 1);
    }

    /// Un tracé et son débruitage, à la résolution demandée.
    #[allow(clippy::too_many_arguments)]
    fn run_stage(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        scene: &RayScene<'_>,
        g: &GBuffer<'_>,
        f: &RtFrame,
        req: &HybridRequest,
        known: Option<&[wgpu::TextureView; 2]>,
        (timer, labels): (&mut GpuTimer, [&'static str; 2]),
    ) -> Option<HybridOutput> {
        if !(req.reflections || req.ao || req.bounce) {
            return None;
        }
        let device = &gpu.device;
        let size = if req.half_resolution {
            (g.size.0.div_ceil(2).max(1), g.size.1.div_ceil(2).max(1))
        } else {
            (g.size.0.max(1), g.size.1.max(1))
        };
        self.ensure(device, size, req.half_resolution, false, req.bounce);
        self.path_state = None;
        self.frame = self.frame.wrapping_add(1);
        let flags = u32::from(req.reflections)
            | (u32::from(req.ao) << 1)
            | (u32::from(req.half_resolution) << 2)
            | (u32::from(req.smooth_only) << 3)
            | (u32::from(req.half_resolution) << 4)
            | (u32::from(req.bounce) << 5)
            | (u32::from(scene.tlas.any_moving) << 6)
            | (u32::from(known.is_some()) << 7);
        self.write_lamps(gpu, scene.lamps);
        let params = self.trace_params(
            f,
            size,
            flags,
            [
                req.ao_radius,
                req.reflection_roughness,
                req.ao_samples as f32,
                f.lod_gap,
            ],
            [
                g.size.0,
                g.size.1,
                scene.lamps.count,
                req.rays_multiplier.clamp(1, 32),
            ],
            scene.tlas.moving_box,
        );
        gpu.queue
            .write_buffer(&self.stage.params, 0, bytemuck::bytes_of(&params));
        let t = self.stage.targets.as_ref()?;
        let trace = self.trace_group(
            device,
            scene,
            g,
            &self.stage.params,
            [&t.raw_refl, &t.raw_ao, &t.raw_bounce, &t.probes],
            known,
        );
        let (tracer, smoothing, spreading) = if req.smooth_only {
            (&self.sharp, &self.temporal_sharp, &self.atrous_sharp)
        } else {
            (&self.hybrid, &self.temporal, &self.atrous)
        };
        Self::dispatch(encoder, tracer.get(), &trace, None, size);
        timer.mark(encoder, labels[0]);

        let reset = f.reset || self.stage.prev_view_proj.is_none();
        let still = req.rays_multiplier > 1;
        self.write_denoise(
            gpu,
            f,
            t,
            g,
            (reset, still, req.smooth_only),
            false,
            req.denoise,
        );
        let prev = self.stage.hist_cur;
        let cur = 1 - prev;
        let temporal = self.denoise_group(
            device,
            g,
            [
                &t.raw_refl,
                &t.raw_ao,
                &t.raw_bounce,
                &t.hist_refl[prev],
                &t.hist_ao[prev],
                &t.hist_bounce[prev],
                &t.meta[prev],
            ],
            [
                &t.hist_refl[cur],
                &t.hist_ao[cur],
                &t.hist_bounce[cur],
                &t.meta[cur],
            ],
        );
        Self::dispatch(encoder, smoothing, &temporal, Some(0), size);
        let (mut refl, mut ao) = (t.hist_refl[cur].clone(), t.hist_ao[cur].clone());
        let mut bounce = t.hist_bounce[cur].clone();
        if req.denoise {
            let mut ping = 0;
            for pass in 1..=if req.bounce { BOUNCE_PASSES } else { 3 } {
                let group = self.denoise_group(
                    device,
                    g,
                    [&refl, &ao, &bounce, &refl, &ao, &bounce, &t.meta[cur]],
                    [
                        &t.tmp_refl[ping],
                        &t.tmp_ao[ping],
                        &t.tmp_bounce[ping],
                        &t.meta[prev],
                    ],
                );
                Self::dispatch(
                    encoder,
                    spreading,
                    &group,
                    Some((pass * DENOISE_SLOT) as u32),
                    size,
                );
                refl = t.tmp_refl[ping].clone();
                ao = t.tmp_ao[ping].clone();
                bounce = t.tmp_bounce[ping].clone();
                ping = 1 - ping;
            }
        }
        timer.mark(encoder, labels[1]);
        let out = HybridOutput {
            reflections: req.reflections.then_some(refl),
            ao: req.ao.then_some(ao),
            bounce: req.bounce.then(|| [bounce, t.probes.clone()]),
            meta: t.meta[cur].clone(),
            half: req.half_resolution,
            smooth: None,
        };
        self.stage.hist_cur = cur;
        self.stage.prev_view_proj = Some(f.steady_view_proj);
        Some(out)
    }

    /// Path tracing temps réel : accumule un échantillon et copie l'image (débruitée tant
    /// qu'elle est jeune) dans `hdr_target`. Faux si le GPU ne peut pas.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_path(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (tlas, reference): (SceneTlas<'_>, &ReferenceTracer),
        g: &GBuffer<'_>,
        f: &RtFrame,
        req: &PathRequest,
        hdr_target: &wgpu::TextureView,
    ) -> bool {
        let device = &gpu.device;
        let size = (g.size.0.max(1), g.size.1.max(1));
        self.ensure(device, size, false, true, false);
        self.stage.prev_view_proj = None;
        let key = hash_view(
            f.view_proj,
            &[
                req.bounces as f32,
                req.clamp,
                req.lens.map_or(0.0, |l| l.radius),
                req.lens.map_or(0.0, |l| l.focus),
                req.lens.map_or(0.0, |l| l.blades as f32 + l.squeeze),
            ],
            reference.scene_key(),
        );
        let samples = match self.path_state {
            Some((k, n)) if k == key && (!f.reset || req.keep) => n,
            _ => 0,
        };
        self.path_state = Some((key, samples));
        self.path_view = Some(TraceRequest {
            view_proj: f.view_proj,
            camera: f.camera,
            size,
            done: samples,
            samples: 0,
            bounces: req.bounces,
            clamp: req.clamp,
            stratified: false,
            cached: false,
            reuse: None,
            guided: false,
            aimed: false,
            lens: req.lens,
        });
        self.path_max = req.max_samples.max(1);
        self.accumulate(gpu, encoder, reference, tlas, req.samples_per_frame);
        let accumulated = self.path_samples();
        let Some(t) = self.stage.targets.as_ref() else {
            return false;
        };
        // Débruitage décroissant : 3 passes au début, aucune une fois l'image convergée.
        let passes = match accumulated {
            _ if !req.denoise => 0,
            0..=3 => 3,
            4..=15 => 2,
            16..=63 => 1,
            _ => 0,
        };
        let mut shown = t.accum[self.accum_cur].clone();
        if passes > 0 {
            self.write_denoise(gpu, f, t, g, (true, false, false), true, false);
            let mut ping = 0;
            for pass in 1..=passes as u64 {
                let group = self.denoise_group(
                    device,
                    g,
                    [
                        &shown,
                        &t.raw_ao,
                        &t.raw_bounce,
                        &shown,
                        &t.raw_ao,
                        &t.raw_bounce,
                        &t.meta[0],
                    ],
                    [
                        &t.tmp_refl[ping],
                        &t.tmp_ao[ping],
                        &t.tmp_bounce[ping],
                        &t.meta[1],
                    ],
                );
                Self::dispatch(
                    encoder,
                    &self.atrous,
                    &group,
                    Some((pass * DENOISE_SLOT) as u32),
                    size,
                );
                shown = t.tmp_refl[ping].clone();
                ping = 1 - ping;
            }
        }
        let blit = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.rt_blit_group"),
            layout: &self.blit_layout,
            entries: &[view_entry(0, &shown)],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.rt_blit_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr_target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blit);
            pass.set_bind_group(0, &blit, &[]);
            pass.draw(0..3, 0..1);
        }
        true
    }

    /// Ajoute jusqu'à `samples` échantillons à l'image de référence en cours ; renvoie vrai
    /// s'il en reste à tracer.
    pub(crate) fn accumulate(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        reference: &ReferenceTracer,
        tlas: SceneTlas<'_>,
        samples: u32,
    ) -> bool {
        let (Some(view), Some((key, done)), Some(t)) =
            (self.path_view, self.path_state, self.stage.targets.as_ref())
        else {
            return false;
        };
        let samples = samples.min(self.path_max.saturating_sub(done));
        if samples == 0 {
            return false;
        }
        let (from, to) = (self.accum_cur, 1 - self.accum_cur);
        reference.dispatch(
            gpu,
            encoder,
            tlas,
            &TraceRequest {
                done,
                samples,
                ..view
            },
            (&t.accum[from], &t.accum[to]),
        );
        self.accum_cur = to;
        self.path_state = Some((key, done + samples));
        done + samples < self.path_max
    }

    /// Image de référence accumulée (HDR linéaire, RGBA32F).
    pub(crate) fn accumulated(&self) -> Option<&wgpu::Texture> {
        self.path_state?;
        self.stage
            .targets
            .as_ref()
            .filter(|t| t.path)
            .map(|t| t.accum[self.accum_cur].texture())
    }

    /// Lecture des sommets touchés (normales exactes).
    pub(crate) fn vertex_return(&self) -> bool {
        self.vertex_return
    }
}

/// Copie d'une image HDR (path tracing) vers le tampon HDR de la scène.
const BLIT: &str = r"
@group(0) @binding(0) var src: texture_2d<f32>;

@vertex
fn vs_blit(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_blit(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(src, vec2<i32>(pos.xy), 0).rgb, 1.0);
}
";

/// Tampon des lampes, de leurs formes et de leurs profils.
fn lamp_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.rt_lamps"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniforms_have_wgsl_sizes() {
        assert_eq!(std::mem::size_of::<TraceParams>(), 288);
        assert_eq!(std::mem::size_of::<DenoiseParams>(), 400);
        assert!(std::mem::size_of::<DenoiseParams>() as u64 <= DENOISE_SLOT);
    }

    fn validate(src: &str) {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
    }

    #[test]
    fn shaders_are_valid_wgsl() {
        for vertex_return in [false, true] {
            let src = hybrid_source(vertex_return);
            assert!(
                !src.contains("RAY_QUERY_TYPE") && !src.contains("//#"),
                "{src}"
            );
            validate(&src);
        }
        validate(&denoise_source());
        validate(BLIT);
        validate(&crate::three::renderer::pbr_source(None, true));
        validate(&crate::three::renderer::pbr_source(None, false));
    }

    #[test]
    fn view_hash_changes_with_camera() {
        let a = hash_view(Mat4::IDENTITY, &[0.0; 2], 1);
        let b = hash_view(Mat4::from_translation(Vec3::X), &[0.0; 2], 1);
        assert_ne!(a, b);
        assert_eq!(a, hash_view(Mat4::IDENTITY, &[0.0; 2], 1));
        assert_ne!(a, hash_view(Mat4::IDENTITY, &[0.0; 2], 2));
    }
}
