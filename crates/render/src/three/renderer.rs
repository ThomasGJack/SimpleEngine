//! Moteur de rendu 3D : modèles sur le GPU, passe d'ombre, passe PBR en HDR, post-traitement.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;

use glam::{Mat3, Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::budget::{BudgetController, apply_level, far_update_period};
use super::crowd_gpu::CrowdRenderer;
use super::cull::{CullGrid, Frustum, SizeTest, Sphere, ViewCounts};
use super::effects::{DecalInstance, EffectsRenderer, ParticleSystem, StyleSettings};
use super::hlod::{self, HlodCache, HlodSource, PendingGrid};
use super::lighting::{
    self, CascadeAnchors, MAX_CASCADES, MAX_GI_PROBES, MAX_POINT_LIGHTS, MAX_SHADOWED_POINT_LIGHTS,
    PointLight, ProbeGrid, ReflectionProbe,
};
use super::lights_gpu::{
    DepthArray, ENV_VIEW_BASE, EnvCube, GI_CAPTURE_SIZE, GI_CHUNK, GiCapture, LightsUniform,
    MAIN_VIEW, OCCLUDER_SLOT, PointLightRaw, SH_FORMAT, SHADOW_SLOTS, SLOT_STRIDE, VIEW_SLOTS,
    fullscreen_pipeline, gi_view_slot, point_shadow_slot, slot_buffer, write_slots,
};
use super::lueur::{self, LueurBindings, LueurLayout, LueurLight, LueurRenderer, LueurStats};
use super::material::{MaterialOverride, OverrideGpu, ShaderId, ShadingModel, SurfacePattern};
use super::myriade::{self, ClusterLight, MyriadeGpu, MyriadeParams, MyriadeStats};
use super::simplify::{LodBuild, build_lods};

use super::maille::{MailleModelId, MailleRenderer, MailleView};
use super::massive::{FieldId, FieldSettings, MassiveRenderer, ScatterInstance};
use super::nature::{FoliageParams, GrassPatch, NatureRenderer, Sky, WaterSurface};
use super::occlusion::{
    self, ArgEntry, Candidate, INSTANCE_BYTES, Occlusion, OcclusionCounts, OcclusionInput,
};
use super::post::{
    AntiAliasing, HDR_FORMAT, NORMAL_FORMAT, PostFrame, PostProcessor, PostSettings, Quality,
    ShadowFilter, TargetLayout, taa_jitter,
};
use super::profile::{
    CpuTimer, EARLY_SUBMIT_STAGE, GpuTimer, PassTime, RenderProfile, SUBMIT_STAGE,
};
use super::raytrace::{
    GBuffer, HybridOutput, HybridRequest, HybridTracer, NO_SOURCE, PathRequest, RayTracer,
    RayTracingStats, RtFrame, TraceInstance,
};
use super::reference::{
    Background, MeshSurface, ReferenceStats, ReferenceTracer, SceneInstance, SceneLight, SceneMesh,
};
use super::residency::{
    ModelNeed, ResidencyAction, ResidencyLimits, ResidencyPlanner, StreamingStats, image_pyramid,
};
use super::shadow_cache::{
    CachePolicy, ShadowCache, ShadowDecision, ShadowKind, ShadowRequest, Signature,
};
use super::upscale::{UpscaleMode, Upscaler, Upscaling};
use super::{
    Camera3d, CrowdAgent, CrowdModelId, DirectionalLight, ModelData, Skeleton, SkinVertex, Vertex3d,
};
use crate::error::format_ids;
use crate::{GpuContext, ImageData, RenderError};

/// Format du tampon de profondeur (caméra et carte d'ombre).
pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Côté par défaut d'une cascade d'ombre du soleil, en pixels (réglable par
/// `PostSettings::shadows.resolution`).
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
    /// Matériau qui remplace ceux du modèle (phase 23) ; `None` = matériaux du modèle.
    pub material: Option<MaterialOverride>,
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
            material: None,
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

/// Phase 84 : image d'un œil d'un rendu stéréo (casque VR). Les deux yeux sont dessinés
/// l'un après l'autre par le même [`Renderer3d`], chacun dans son propre lot de commandes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StereoEye {
    /// Caméra commune aux deux yeux (milieu des yeux, champ englobant) : les ombres et
    /// Lueur la suivent, donc elles sont identiques dans les deux yeux.
    pub center: Camera3d,
    /// Second œil : garde l'éclairage global calculé pour le premier.
    pub second: bool,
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
    /// `true` si cette image suit la précédente (fenêtre) : TAA, flou de mouvement et
    /// adaptation de l'exposition utilisent l'historique. `false` pour une capture isolée.
    pub continuous: bool,
    /// Matrices d'os calculées hors du moteur de rendu, désignées par
    /// [`ModelInstance::joints`].
    pub joint_palette: &'a [Mat4],
    /// Personnages de foule (phase 33) : animation sur GPU, LOD, imposteurs ; voir
    /// [`Renderer3d::load_crowd_model`].
    pub crowd: &'a [CrowdAgent],
    /// Poids de blend shapes désignés par [`ModelInstance::morph_weights`].
    pub morph_weights: &'a [f32],
    /// Ciel physique, nuages, brouillard, pluie / neige, vent et saison (phase 22).
    pub sky: Option<Sky>,
    /// Étendues d'eau (dessinées seulement avec un `sky`).
    pub water: &'a [WaterSurface],
    /// Zones d'herbe dense (dessinées seulement avec un `sky`).
    pub grass: &'a [GrassPatch],
    /// Temps en secondes (particules, shaders animés, grain).
    pub time: f32,
    /// Émetteurs de particules (phase 23).
    pub particles: &'a [ParticleSystem],
    /// Décals projetés (phase 23).
    pub decals: &'a [DecalInstance],
    /// Style de l'image (phase 23).
    pub style: StyleSettings,
    /// Phase 24 : rendu à résolution réduite puis agrandi (FSR 1). Désactivé par défaut.
    pub upscaling: Upscaling,
    /// Phase 24 : ombres du soleil ray tracées (ignoré sur un GPU sans ray tracing).
    pub ray_traced_shadows: bool,
    /// Lumières ponctuelles (phase 20) : les [`MAX_POINT_LIGHTS`] premières sont utilisées,
    /// les [`MAX_SHADOWED_POINT_LIGHTS`] premières avec `shadows` projettent des ombres.
    pub point_lights: &'a [PointLight],
    /// Position de la sonde de réflexion (phase 20) ; `None` : au centre de la scène.
    pub reflection_probe: Option<ReflectionProbe>,
    /// Phase 84 : œil d'un rendu stéréo (`None` : image ordinaire).
    pub stereo: Option<StereoEye>,
}

impl<'a> Frame3d<'a> {
    /// Caméra que suivent les effets communs à toute l'image (ombres du soleil, Lueur) :
    /// celle du milieu des yeux en stéréo, sinon la caméra.
    fn shared_camera(&self) -> &Camera3d {
        self.stereo.as_ref().map_or(&self.camera, |s| &s.center)
    }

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
            continuous: false,
            joint_palette: &[],
            crowd: &[],
            morph_weights: &[],
            sky: None,
            water: &[],
            grass: &[],
            time: 0.0,
            particles: &[],
            decals: &[],
            style: StyleSettings::default(),
            upscaling: Upscaling::default(),
            ray_traced_shadows: false,
            point_lights: &[],
            reflection_probe: None,
            stereo: None,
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
    /// x : premier os de l'instance dans le tampon des os ; y : premier poids de blend shape ; z : matériau remplacé (phase 23, 0 = aucun).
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
    /// Couleur de base vue par les reflets ray tracés (phase 24).
    base_color: [f32; 4],
    /// Matériau complet (image de référence, phase 149).
    surface: MeshSurface,
}

/// Phase 92 : niveau de détail simplifié d'un modèle (maillages statiques seulement).
struct GpuLod {
    meshes: Vec<GpuMesh>,
    /// Écart avec le modèle complet, en mètres dans le repère du modèle.
    error: f32,
}

struct GpuModel {
    /// Phase 105 : rang de dessin, tiré du nom du modèle et non de son ordre de chargement
    /// (voir [`Renderer3d::rank_models`]).
    rank: u32,
    origin: String,
    meshes: Vec<GpuMesh>,
    /// Niveaux de détail simplifiés, du plus fin au plus grossier (phase 92).
    lods: Vec<GpuLod>,
    /// Demi-diagonale de la boîte du modèle (passage du rayon d'une instance à son échelle).
    radius: f32,
    /// Géométrie apportée aux HLOD (`None` : modèle animé, trop lourd ou déjà fusionné).
    hlod_source: Option<HlodSource>,
    morph_names: Vec<String>,
    materials: Vec<wgpu::BindGroup>,
    bounds: (Vec3, Vec3),
    skeleton: Option<Skeleton>,
    /// Textures du modèle (vides quand il est déchargé, phase 94).
    textures: Vec<wgpu::Texture>,
}

/// Phase 105 : rayons d'ombre par pixel d'une image isolée (une image continue en lance un
/// ou deux et compte sur le TAA).
const STILL_SHADOW_RAYS: u32 = 32;

/// Rang du premier carré fusionné (HLOD) : au-dessus de tous les modèles du jeu.
const HLOD_RANK: u32 = 1 << 31;

/// Sorte de modèle envoyé au GPU.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UploadKind {
    /// Modèle chargé par le jeu.
    Normal,
    /// Carré fusionné (HLOD), dans l'emplacement donné s'il y en a un.
    Hlod(Option<ModelId>),
}

impl GpuModel {
    /// Maillages du niveau `lod` (0 = modèle complet).
    fn level(&self, lod: u8) -> &[GpuMesh] {
        match lod.checked_sub(1) {
            Some(i) => self
                .lods
                .get(usize::from(i))
                .map_or(&self.meshes[..], |l| &l.meshes[..]),
            None => &self.meshes,
        }
    }

    /// Niveau le plus simple dont l'écart reste sous `tolerance` (même unité que
    /// `error_scale` × l'écart en mètres du modèle).
    fn pick_lod(&self, error_scale: f32, tolerance: f32) -> u8 {
        let mut lod = 0;
        for (i, level) in self.lods.iter().enumerate() {
            if level.error * error_scale > tolerance {
                break;
            }
            lod = i as u8 + 1;
        }
        lod
    }
}

/// Morceau de la passe tardive (phase 75 : le verre de Vitrail s'intercale).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LatePart {
    /// Décals, verre et particules d'une traite (pas de transparents).
    All,
    /// Décals seulement (l'image MSAA est gardée).
    Decals,
    /// Composition de Vitrail puis particules.
    Rest,
}

/// Pipelines PBR d'un shader (celui du moteur ou un shader de matériau personnalisé).
struct PbrSet {
    opaque: wgpu::RenderPipeline,
    skinned: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    glass_skinned: wgpu::RenderPipeline,
    /// Maillages à blend shapes (phase 32), opaques seulement.
    morph: wgpu::RenderPipeline,
    morph_skinned: wgpu::RenderPipeline,
}

impl PbrSet {
    fn get(&self, transparent: bool, skinned: bool) -> &wgpu::RenderPipeline {
        match (transparent, skinned) {
            (false, false) => &self.opaque,
            (false, true) => &self.skinned,
            (true, false) => &self.glass,
            (true, true) => &self.glass_skinned,
        }
    }
}

/// Shader de matériau personnalisé chargé.
struct CustomShader {
    name: String,
    module: wgpu::ShaderModule,
    /// Pipelines par nombre d'échantillons MSAA.
    pipelines: Vec<(u32, PbrSet)>,
}

/// Pipelines d'un nombre d'échantillons dans une liste `(échantillons, pipelines)`.
fn for_samples<T>(list: &[(u32, T)], samples: u32) -> Option<&T> {
    list.iter().find(|(n, _)| *n == samples).map(|(_, p)| p)
}

/// Image intermédiaire quand un style est appliqué.
struct StyleTarget {
    size: (u32, u32),
    view: wgpu::TextureView,
}

/// Groupe de dessin : instances contiguës qui partagent modèle, shader et passe.
#[derive(Debug, Clone, PartialEq)]
struct DrawGroup {
    model: ModelId,
    shader: Option<ShaderId>,
    transparent: bool,
    outline: bool,
    /// Niveau de détail (0 = modèle complet, phase 92).
    lod: u8,
    range: std::ops::Range<u32>,
}

/// Liaison de la TLAS dans le groupe 0 des pipelines à ombres RT (après celles de la scène).
const RT_TLAS_BINDING: u32 = 12;
/// Phase 104 : réglages des ombres RT douces (cône du soleil, rayons, image).
const RT_SHADOW_PARAMS_BINDING: u32 = 30;

/// Phase 73 : distance (m) jusqu'à laquelle les modèles Maille entrent dans les ombres, les
/// reflets et le path tracing par rayons.
const MAILLE_RAY_DISTANCE: f32 = 150.0;
/// Bit qui distingue un modèle Maille d'un [`ModelId`] dans les structures de ray tracing.
const MAILLE_RAY_KEY: u32 = 1 << 31;

/// Phase 73 : géométrie d'un modèle Maille pour le ray tracing (sommets, indices ; absente
/// sans RT) et sa couleur moyenne.
struct MailleRays {
    buffers: Option<(wgpu::Buffer, wgpu::Buffer)>,
    color: [f32; 3],
}

/// Ray tracing matériel : structures d'accélération, pipelines PBR à ombres RT (par nombre
/// d'échantillons MSAA), path tracer.
struct RtState {
    tracer: RayTracer,
    scene_layout: wgpu::BindGroupLayout,
    module: wgpu::ShaderModule,
    layouts: (
        wgpu::PipelineLayout,
        wgpu::PipelineLayout,
        wgpu::PipelineLayout,
    ),
    pipelines: Vec<(u32, PbrSet)>,
    /// Phase 149 : path tracer de référence, créé à la première demande.
    reference: Option<ReferenceTracer>,
    /// Phase 104 : reflets, AO, path tracing temps réel et débruitage.
    hybrid: HybridTracer,
    /// Phase 104 : uniforme des ombres RT douces.
    shadow_params: wgpu::Buffer,
}

/// Phase 97 : avec la soumission anticipée, l'écart entre le lot de Lueur et le lot
/// principal est du temps où le GPU attend le CPU, pas du travail : il ne compte pas dans
/// le temps GPU de l'image (il reste visible dans les passes).
fn busy_gpu_ms(passes: &[PassTime], total: f32) -> f32 {
    let idle: f32 = passes
        .iter()
        .filter(|p| p.name == EARLY_WAIT_PASS)
        .map(|p| p.ms)
        .sum();
    (total - idle).max(0.0)
}

/// Nom de la marque qui suit le lot soumis en avance (attente du CPU).
const EARLY_WAIT_PASS: &str = "attente du CPU (Lueur soumis en avance)";

/// Rendu 3D : PBR étendu (phase 23), une lumière directionnelle avec ombre, pipeline HDR
/// et post-traitement (phase 19).
pub struct Renderer3d {
    base_module: wgpu::ShaderModule,
    /// Pipelines PBR du moteur par nombre d'échantillons MSAA.
    base: Vec<(u32, PbrSet)>,
    /// Coques de contour (statique, avec squelette) par nombre d'échantillons MSAA.
    outlines: Vec<(u32, [wgpu::RenderPipeline; 2])>,
    post: PostProcessor,
    detected: Quality,
    pbr_layout: wgpu::PipelineLayout,
    target_format: wgpu::TextureFormat,
    custom: HashMap<ShaderId, CustomShader>,
    overrides: wgpu::Buffer,
    override_capacity: usize,
    effects: EffectsRenderer,
    style_target: Option<StyleTarget>,
    upscaler: Upscaler,
    shadow_pipeline: wgpu::RenderPipeline,
    skinned_shadow_pipeline: wgpu::RenderPipeline,
    pbr_morph_layout: wgpu::PipelineLayout,
    /// Phase 75 : scène + matériau + groupe 2 de Vitrail (pipelines transparents).
    pbr_glass_layout: wgpu::PipelineLayout,
    /// Phase 75 : transparence sans tri.
    vitrail: super::vitrail::Vitrail,
    morph_layout: wgpu::BindGroupLayout,
    morph_weights: wgpu::Buffer,
    morph_weight_capacity: usize,
    scene_layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    joints: wgpu::Buffer,
    joint_capacity: usize,
    material_layout: wgpu::BindGroupLayout,
    /// Vues des passes (caméra principale, faces des sondes) : un [`SceneUniform`] par
    /// emplacement, à décalage dynamique.
    view_buffer: wgpu::Buffer,
    lights_buffer: wgpu::Buffer,
    /// Matrices des passes d'ombre (cascades, faces des lumières ponctuelles).
    shadow_buffer: wgpu::Buffer,
    groups: Groups,
    groups_dirty: bool,
    sun_shadows: DepthArray,
    /// Cascades du soleil dans `sun_shadows`. Avec les ombres par rayons, autant de couches
    /// suivent : les objets animés seuls, que les rayons ne voient pas.
    sun_cascades: u32,
    point_shadows: DepthArray,
    sh_view: wgpu::TextureView,
    _sh_texture: wgpu::Texture,
    env: Option<EnvCube>,
    dummy_cube: wgpu::TextureView,
    _dummy_cube_texture: wgpu::Texture,
    env_sampler: wgpu::Sampler,
    /// Pipelines PBR des captures de sondes (statique, avec squelette) : une seule cible
    /// HDR, sans MSAA.
    capture_pipelines: [wgpu::RenderPipeline; 2],
    gi_capture: Option<GiCapture>,
    gi_project: wgpu::RenderPipeline,
    gi_project_layout: wgpu::BindGroupLayout,
    gi_params: wgpu::Buffer,
    env_mip: wgpu::RenderPipeline,
    env_mip_layout: wgpu::BindGroupLayout,
    gi_grid: Option<ProbeGrid>,
    gi_cursor: u32,
    env_position: Option<Vec3>,
    env_cursor: usize,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    _white_texture: wgpu::Texture,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    models: Vec<GpuModel>,
    /// Chemin foule (phase 33), créé au premier modèle de foule.
    crowd: Option<CrowdRenderer>,
    /// Phase 24 : ray tracing matériel (GPU compatibles seulement).
    rt: Option<RtState>,
    /// Ombres RT dans la dernière image.
    rt_used: bool,
    /// Phase 104 : état du ray tracing après la dernière image.
    rt_stats: RayTracingStats,
    /// Phase 149 : garder l'accumulation de la référence d'un dessin au suivant.
    reference_hold: bool,
    /// Phase 149 : pourquoi la dernière image n'a pas pu être path tracée.
    reference_error: Option<String>,
    /// Phase 97 : Lueur est parti au GPU dans un lot à part dans la dernière image.
    early_submitted: bool,
    massive: MassiveRenderer,
    /// Phase 105 : un modèle vient d'être chargé, les rangs sont à refaire.
    ranks_dirty: bool,
    /// Phase 92 : carrés lointains fusionnés (HLOD) et leurs modèles.
    hlod: HlodCache,
    /// Phase 92 : carrés fusionnés dessinés et objets qu'ils remplacent (dernière image).
    hlod_stats: (u32, u32),
    /// Phase 92 : données HLOD par instance, mémoire gardée d'une image à l'autre.
    hlod_scratch: Vec<Option<HlodInfo>>,
    /// Phase 72 : géométrie virtualisée.
    maille: MailleRenderer,
    /// Phase 73 : doubles des modèles Maille (champ de Lueur, géométrie du ray tracing).
    maille_proxies: BTreeMap<u32, MailleRays>,
    nature: NatureRenderer,
    /// Phase 70 : éclairage global dynamique.
    lueur: LueurRenderer,
    /// Phase 71 : tampons de Myriade et état de la dernière image.
    myriade: MyriadeGpu,
    myriade_stats: MyriadeStats,
    /// Phase 91 : horodatages GPU entre les passes.
    timer: GpuTimer,
    /// Phase 91 : profil de la dernière image.
    profile: RenderProfile,
    /// Phase 91 : grille de tri des instances (réutilisée d'une image à l'autre).
    cull_grid: CullGrid,
    /// Phase 91 : avertissement « tampon d'instances plein » déjà affiché.
    warned_instances: bool,
    /// Phase 95 : cartes d'ombre gardées d'une image à l'autre.
    shadow_cache: ShadowCache,
    /// Phase 95 : centres des cascades lointaines stabilisées.
    cascade_anchors: CascadeAnchors,
    /// Phase 95 : lumière (position, portée) de chaque emplacement d'ombre ponctuelle à
    /// l'image précédente (une lumière garde son emplacement, donc son cache).
    point_slots: [Option<(Vec3, f32)>; MAX_SHADOWED_POINT_LIGHTS],
    /// Phase 93 : occlusion Hi-Z et dessin indirect (GPU avec calcul et dessin indirect).
    occlusion: Option<Occlusion>,
    /// Phase 93 : pré-passe de profondeur des occulteurs (sans biais), par nombre
    /// d'échantillons MSAA.
    occluder_pipelines: Vec<(u32, wgpu::RenderPipeline)>,
    shadow_shader: wgpu::ShaderModule,
    shadow_pipeline_layout: wgpu::PipelineLayout,
    /// Phase 120 : MSAA pour lequel tous les pipelines sont prêts.
    prepared_msaa: Option<u32>,
    /// Phase 120 : image de chargement (première image, capture) : compiler y est normal.
    loading_frame: bool,
    /// Phase 120 : images continues figées par une création de pipeline.
    pipeline_stutters: u32,
    /// Phase 93 : images continues restantes sans occlusion (elle ne cachait presque rien).
    occlusion_pause: u32,
    /// Phase 94 : mémoire vidéo des modèles sous budget.
    residency: ResidencyPlanner,
    /// Phase 94 : copie en mémoire vive de chaque modèle (pour le renvoyer au GPU après
    /// un déchargement) ; `None` = modèle chargé sans streaming (jamais déchargé).
    sources: Vec<Option<ModelSource>>,
    /// Phase 94 : streaming actif à la dernière image (garde les copies des modèles
    /// chargés ensuite).
    streaming_on: bool,
    /// Phase 94 : horloge des images (somme des `dt`), en secondes.
    clock: f64,
    /// Phase 94 : budget de mémoire vidéo des modèles de la dernière image, en octets
    /// (sert aux modèles chargés avant l'image suivante).
    stream_budget: u64,
    /// Phase 94 : qualité automatique selon le budget de temps.
    budget: BudgetController,
}

/// Phase 94 : poses des instances lointaines, partagées dans une image.
struct PoseCache {
    eye: Vec3,
    far: f32,
    /// (modèle, clip, temps arrondi, boucle) → premier os dans le tampon des os.
    shared: HashMap<(u32, u32, u32, bool), u32>,
    hits: u32,
}

/// Phase 94 : copie CPU d'un modèle et pyramide de ses images (niveaux 1, 2…).
struct ModelSource {
    data: ModelData,
    pyramids: Vec<Vec<ImageData>>,
}

impl ModelSource {
    /// Image `index` au niveau `level` (le plus petit disponible au-delà).
    fn image(&self, index: usize, level: u8) -> Option<&ImageData> {
        let base = self.data.images.get(index)?;
        if level == 0 {
            return Some(base);
        }
        let pyramid = self.pyramids.get(index)?;
        pyramid
            .get(level as usize - 1)
            .or_else(|| pyramid.last())
            .or(Some(base))
    }

    /// Octets des textures par niveau (indice = niveau).
    fn texture_bytes(&self) -> Vec<u64> {
        let levels = 1 + self.pyramids.iter().map(Vec::len).max().unwrap_or(0);
        (0..levels as u8)
            .map(|l| {
                (0..self.data.images.len())
                    .filter_map(|i| self.image(i, l))
                    .map(image_bytes)
                    .sum()
            })
            .collect()
    }
}

/// Phase 94 : vérifie un modèle sans l'envoyer (mêmes erreurs que l'envoi).
fn validate_model(gpu: &GpuContext, model: &ModelData) -> Result<(), RenderError> {
    let max = gpu.max_texture_size();
    for image in &model.images {
        if image.width() > max || image.height() > max {
            return Err(RenderError::InvalidImageSize {
                width: image.width(),
                height: image.height(),
                max,
            });
        }
    }
    for material in &model.materials {
        if let Some(index) = material.base_color_texture
            && index >= model.images.len()
        {
            return Err(RenderError::Model {
                origin: model.origin.clone(),
                message: format!(
                    "le matériau « {} » utilise l'image n° {index} ; images présentes : {}",
                    material.name,
                    format_ids(0..model.images.len() as u32)
                ),
            });
        }
    }
    for mesh in model.meshes.iter().filter(|m| !m.indices.is_empty()) {
        if mesh.material >= model.materials.len() {
            return Err(RenderError::Model {
                origin: model.origin.clone(),
                message: format!(
                    "le maillage « {} » utilise le matériau n° {} ; matériaux : {}",
                    mesh.name,
                    mesh.material,
                    format_ids(0..model.materials.len() as u32)
                ),
            });
        }
    }
    Ok(())
}

/// Octets d'une texture RGBA8 sans mips.
fn image_bytes(image: &ImageData) -> u64 {
    u64::from(image.width()) * u64::from(image.height()) * 4
}

/// Octets des maillages d'un modèle en mémoire vidéo (sommets, indices, peau, blend shapes).
fn mesh_bytes(model: &ModelData) -> u64 {
    model
        .meshes
        .iter()
        .filter(|m| !m.indices.is_empty())
        .map(|m| {
            let v = m.vertices.len() as u64;
            v * std::mem::size_of::<Vertex3d>() as u64
                + m.indices.len() as u64 * 4
                + std::mem::size_of_val(m.skin.as_slice()) as u64
                + m.morph_targets.len() as u64 * v * 32
        })
        .sum()
}

/// Phase 91 — Tamis : groupes de dessin de chaque vue, après le tri.
#[derive(Default)]
struct CulledViews {
    /// Phase 94 : instances (indices dans l'ordre trié) vues par la caméra.
    visible: Vec<u32>,
    /// Phase 95 : cartes d'ombre gardées de l'image précédente (emplacement → matrice
    /// avec laquelle elles ont été dessinées) : pas de passe cette image.
    reused: HashMap<u32, Mat4>,
    /// Caméra principale.
    main: Vec<DrawGroup>,
    /// Passes d'ombre, par emplacement (cascades puis faces des lumières ponctuelles).
    shadows: HashMap<u32, Vec<DrawGroup>>,
    /// Faces des sondes (GI et reflets), par emplacement de vue.
    captures: HashMap<u32, Vec<DrawGroup>>,
    /// Phase 93 : occlusion de la caméra (vide sans occlusion).
    occlusion: Option<MainOcclusion>,
}

/// Phase 93 : travail d'occlusion de la caméra pour une image.
struct MainOcclusion {
    /// Par groupe de `CulledViews::main` : première entrée de dessin indirect et nombre
    /// d'entrées (groupes opaques testés sur le GPU), `None` pour les autres (verre).
    first_entry: Vec<Option<(u32, u32)>>,
    candidates: Vec<Candidate>,
    group_starts: Vec<u32>,
    /// Premier candidat de chaque groupe testé.
    group_first: Vec<u32>,
    /// Par groupe testé : (instances, triangles par instance).
    group_sizes: Vec<(u32, u64)>,
    entries: Vec<ArgEntry>,
    /// Occulteurs de la pré-passe (segment à part du tampon d'instances).
    occluders: Vec<DrawGroup>,
    /// Instances du segment de la caméra (au début du tampon d'instances).
    main_len: u32,
}

/// Phase 93 : l'occlusion se met en pause quand elle cache moins d'une instance testée
/// sur `OCCLUSION_MIN_SHARE` (scène dense sans grand mur : la pré-passe coûte plus qu'elle
/// ne rapporte), pendant `OCCLUSION_PAUSE_FRAMES` images continues, puis réessaie.
const OCCLUSION_MIN_SHARE: u32 = 10;
const OCCLUSION_PAUSE_FRAMES: u32 = 120;

/// Phase 93 : occulteurs au plus par image (les plus gros à l'écran).
const MAX_OCCLUDERS: usize = 1024;
/// Phase 93 : diamètre minimal à l'écran d'un occulteur, en pixels de l'image de sortie.
const OCCLUDER_MIN_PX: f32 = 48.0;

impl CulledViews {
    fn shadow(&self, slot: u32) -> &[DrawGroup] {
        self.shadows.get(&slot).map_or(&[], Vec::as_slice)
    }

    fn capture(&self, slot: u32) -> &[DrawGroup] {
        self.captures.get(&slot).map_or(&[], Vec::as_slice)
    }
}

/// Une vue à trier : emplacement, pyramide, seuil de taille.
struct CullView {
    kind: ViewKind,
    slot: u32,
    frustum: Frustum,
    size: SizeTest,
    /// Choix du niveau de détail dans cette vue (phase 92).
    lod: LodMetric,
}

/// Phase 92 : comment l'écart d'un niveau de détail se mesure dans une vue.
#[derive(Clone, Copy)]
enum LodMetric {
    /// Toujours le modèle complet.
    Full,
    /// Perspective : pixels = écart × focale / distance ; seuil en pixels.
    Perspective {
        eye: Vec3,
        focal: f32,
        tolerance: f32,
    },
    /// Orthographique (cascades) : texels = écart / taille d'un texel ; seuil en texels.
    Ortho { texel: f32, tolerance: f32 },
}

impl LodMetric {
    fn pick(&self, model: &GpuModel, sphere: &Sphere) -> u8 {
        if model.lods.is_empty() || sphere.radius < 0.0 {
            return 0;
        }
        let scale = sphere.radius / model.radius.max(1e-4);
        match *self {
            Self::Full => 0,
            Self::Perspective {
                eye,
                focal,
                tolerance,
            } => {
                let distance = (sphere.center.distance(eye) - sphere.radius).max(0.05);
                model.pick_lod(scale * focal / distance, tolerance)
            }
            Self::Ortho { texel, tolerance } => model.pick_lod(scale / texel.max(1e-6), tolerance),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewKind {
    Main,
    Shadow,
    Capture,
}

/// Phase 95 — Tamis : lumières ponctuelles qui reçoivent une carte d'ombre, avec leur
/// importance (1 = la plus proche, 0 = la plus lointaine) ; l'emplacement est l'indice dans
/// la liste. Seules les lumières dont la sphère d'influence touche le champ de la caméra
/// comptent ; les plus proches gagnent ; une lumière déjà ombrée garde son emplacement
/// (`slots`, mis à jour), donc sa carte en cache.
fn select_shadowed_lights(
    points: &[(usize, &PointLight)],
    (eye, camera): (Vec3, &Frustum),
    max_maps: usize,
    slots: &mut [Option<(Vec3, f32)>; MAX_SHADOWED_POINT_LIGHTS],
) -> Vec<(usize, f32)> {
    let mut candidates: Vec<(usize, f32)> = points
        .iter()
        .enumerate()
        .filter(|(_, (_, p))| {
            p.shadows && camera.sphere(p.position, p.range) != super::cull::Side::Outside
        })
        .map(|(i, (_, p))| (i, (p.position.distance(eye) - p.range).max(0.0)))
        .collect();
    candidates.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    candidates.truncate(max_maps.min(MAX_SHADOWED_POINT_LIGHTS));
    let n = candidates.len();
    let importance = |rank: usize| {
        if n <= 1 {
            1.0
        } else {
            1.0 - rank as f32 / (n - 1) as f32
        }
    };
    let same = |p: &PointLight, (pos, range): (Vec3, f32)| {
        p.position.distance(pos) < 1e-3 && (p.range - range).abs() < 1e-3
    };
    let mut out: Vec<Option<(usize, f32)>> = vec![None; n];
    let mut free: Vec<usize> = Vec::new();
    let mut placed = vec![false; n];
    // Lumières qui gardent leur emplacement.
    for (slot, out_slot) in out.iter_mut().enumerate() {
        let Some(prev) = slots[slot] else {
            free.push(slot);
            continue;
        };
        match candidates
            .iter()
            .enumerate()
            .find(|(k, (i, _))| !placed[*k] && same(points[*i].1, prev))
        {
            Some((k, &(i, _))) => {
                placed[k] = true;
                *out_slot = Some((i, importance(k)));
            }
            None => free.push(slot),
        }
    }
    // Les autres prennent les emplacements libres.
    let mut free = free.into_iter();
    for (k, &(i, _)) in candidates.iter().enumerate() {
        if !placed[k]
            && let Some(slot) = free.next()
        {
            out[slot] = Some((i, importance(k)));
        }
    }
    let out: Vec<(usize, f32)> = out.into_iter().flatten().collect();
    *slots = [None; MAX_SHADOWED_POINT_LIGHTS];
    for (slot, &(i, _)) in out.iter().enumerate() {
        slots[slot] = Some((points[i].1.position, points[i].1.range));
    }
    out
}

/// Clé de tri des instances : opaques puis transparentes, par shader, contour, modèle.
fn draw_key(i: &ModelInstance) -> (bool, Option<ShaderId>, bool, ModelId) {
    let m = i.material.as_ref();
    (
        m.is_some_and(MaterialOverride::is_transparent),
        m.and_then(|m| m.shader),
        m.is_some_and(|m| m.outline > 0.0),
        i.model,
    )
}

/// Phase 91 : clé compacte, sphère et boîte monde d'une instance.
/// Phase 92 : carré, empreinte, centre et rayon d'une instance fusionnable.
type HlodInfo = ((i32, i32), u64, Vec3, f32);

type Prepared = (u128, Sphere, Option<(Vec3, Vec3)>);

/// Phase 91 : clé de tri compacte (`draw_key` sur les bits 32 à 127, le modèle par son rang ;
/// les 32 bits bas reçoivent l'indice de l'instance).
fn pack_key(
    (transparent, shader, outline, _): (bool, Option<ShaderId>, bool, ModelId),
    rank: u32,
) -> u128 {
    (u128::from(transparent) << 98)
        | (shader.map_or(0, |s| u128::from(s.0) + 1) << 65)
        | (u128::from(outline) << 64)
        | (u128::from(rank) << 32)
}

/// Phase 91 : la clé compacte (sans indice) désigne-t-elle un objet transparent ?
fn key_transparent(key: u128) -> bool {
    (key >> 66) & 1 == 1
}

/// Phase 91 : sphère englobante (tri des vues) et boîte monde exacte d'une instance.
fn instance_bounds(i: &ModelInstance, model: &GpuModel) -> (Sphere, Option<(Vec3, Vec3)>) {
    let (lo, hi) = model.bounds;
    if !(lo.cmple(hi).all() && lo.is_finite() && hi.is_finite()) {
        return (Sphere::unknown(), None);
    }
    // Os et blend shapes peuvent sortir de la boîte de repos.
    let deformable = model.skeleton.is_some() || !model.morph_names.is_empty();
    let sphere = Sphere::of_box(&i.transform, (lo, hi), if deformable { 1.5 } else { 1.0 });
    (sphere, Some(world_box(&i.transform, (lo, hi))))
}

/// Boîte monde exacte d'une boîte locale : centre transformé, demi-taille par la matrice
/// absolue.
fn world_box(transform: &Mat4, (lo, hi): (Vec3, Vec3)) -> (Vec3, Vec3) {
    let m = Mat3::from_mat4(*transform);
    let center = transform.transform_point3((lo + hi) * 0.5);
    let half = (hi - lo) * 0.5;
    let half = Vec3::new(
        m.row(0).abs().dot(half),
        m.row(1).abs().dot(half),
        m.row(2).abs().dot(half),
    );
    (center - half, center + half)
}

/// Navigateur (phase 38) : pas de fils en wasm32, et les objets `wgpu` WebGPU ne sont pas
/// `Sync` ; même résultat, en séquentiel.
#[cfg(target_arch = "wasm32")]
fn par_map<T, F: Fn(usize) -> T>(n: usize, f: F) -> Vec<T> {
    (0..n).map(f).collect()
}

/// Phase 91 : `f(0..n)` en parallèle par blocs (fils du système) au-delà de quelques
/// dizaines de milliers d'éléments ; même résultat, dans le même ordre, qu'en séquentiel.
#[cfg(not(target_arch = "wasm32"))]
fn par_map<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    const MIN_PER_THREAD: usize = 8192;
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(8)
        .min(n / MIN_PER_THREAD)
        .max(1);
    if threads == 1 {
        return (0..n).map(f).collect();
    }
    let chunk = n.div_ceil(threads);
    let f = &f;
    let parts: Vec<Vec<T>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let range = (t * chunk).min(n)..((t + 1) * chunk).min(n);
                scope.spawn(move || range.map(f).collect::<Vec<T>>())
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut out = Vec::with_capacity(n);
    for part in parts {
        out.extend(part);
    }
    out
}

/// Navigateur (phase 38) : comme [`par_fill`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
fn par_fill<T: Copy + Default, F: Fn(usize) -> T>(out: &mut Vec<T>, n: usize, f: F) {
    out.clear();
    out.extend((0..n).map(f));
}

/// Navigateur (phase 38) : comme [`par_chunks`] natif, en un seul bloc.
#[cfg(target_arch = "wasm32")]
fn par_chunks<T, R, F: Fn(&[T], usize) -> R>(items: &[T], f: F) -> Vec<R> {
    vec![f(items, 0)]
}

/// Phase 92 : comme [`par_map`], mais écrit dans `out` (sa mémoire est gardée d'une
/// image à l'autre : pas de nouvelles pages à chaque image sur de grosses scènes).
#[cfg(not(target_arch = "wasm32"))]
fn par_fill<T: Copy + Send + Default, F: Fn(usize) -> T + Sync>(out: &mut Vec<T>, n: usize, f: F) {
    out.clear();
    out.resize(n, T::default());
    const MIN_PER_THREAD: usize = 8192;
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(8)
        .min(n / MIN_PER_THREAD)
        .max(1);
    let chunk = n.div_ceil(threads).max(1);
    let f = &f;
    if threads == 1 {
        for (k, slot) in out.iter_mut().enumerate() {
            *slot = f(k);
        }
        return;
    }
    std::thread::scope(|scope| {
        for (c, part) in out.chunks_mut(chunk).enumerate() {
            scope.spawn(move || {
                for (k, slot) in part.iter_mut().enumerate() {
                    *slot = f(c * chunk + k);
                }
            });
        }
    });
}

/// Phase 92 : `f(bloc, début du bloc)` sur des blocs de `items` répartis entre les fils
/// (comme [`par_map`]) ; résultats dans l'ordre des blocs.
#[cfg(not(target_arch = "wasm32"))]
fn par_chunks<T: Sync, R: Send, F: Fn(&[T], usize) -> R + Sync>(items: &[T], f: F) -> Vec<R> {
    const MIN_PER_THREAD: usize = 8192;
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(8)
        .min(items.len() / MIN_PER_THREAD)
        .max(1);
    if threads == 1 {
        return vec![f(items, 0)];
    }
    let chunk = items.len().div_ceil(threads);
    let f = &f;
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .enumerate()
            .map(|(k, part)| scope.spawn(move || f(part, k * chunk)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

/// Navigateur (phase 38) : comme [`par_jobs`] natif, en séquentiel.
#[cfg(target_arch = "wasm32")]
fn par_jobs<T, F: Fn(usize) -> T>(n: usize, f: F) -> Vec<T> {
    (0..n).map(f).collect()
}

/// Phase 105 : `f(0..n)` pour quelques tâches lourdes, un fil par tâche ; résultats dans
/// l'ordre.
#[cfg(not(target_arch = "wasm32"))]
fn par_jobs<T: Send, F: Fn(usize) -> T + Sync>(n: usize, f: F) -> Vec<T> {
    if n < 2 {
        return (0..n).map(f).collect();
    }
    let f = &f;
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..n).map(|k| scope.spawn(move || f(k))).collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

/// Phase 91 : dans chaque groupe de dessin de `list`, opaques de l'avant vers l'arrière
/// (le test de profondeur rejette les pixels cachés avant l'éclairage), transparents de
/// l'arrière vers l'avant.
fn sort_by_depth(keys: &[u128], spheres: &[Sphere], eye: Vec3, list: &mut [u32]) {
    let mut start = 0;
    while start < list.len() {
        let key = keys[list[start] as usize];
        let mut end = start + 1;
        while end < list.len() && keys[list[end] as usize] == key {
            end += 1;
        }
        let run = &mut list[start..end];
        let depth = |i: &u32| spheres[*i as usize].center.distance_squared(eye);
        if key_transparent(key) {
            run.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
        } else {
            run.sort_by(|a, b| depth(a).total_cmp(&depth(b)));
        }
        start = end;
    }
}

/// Groupes consécutifs de `list` (indices triés dans `order`), placés à partir de `start`
/// dans le tampon d'instances.
fn groups_of(
    order: &[&ModelInstance],
    keys: &[u128],
    (list, lods): (&[u32], &[u8]),
    start: u32,
) -> Vec<DrawGroup> {
    let mut groups: Vec<DrawGroup> = Vec::new();
    let mut last_key = None;
    for (k, &i) in list.iter().enumerate() {
        let index = start + k as u32;
        let key = keys[i as usize];
        let lod = lods.get(k).copied().unwrap_or(0);
        match groups.last_mut() {
            Some(g) if last_key == Some(key) && g.lod == lod && g.range.end == index => {
                g.range.end = index + 1;
            }
            _ => {
                let (transparent, shader, outline, model) = draw_key(order[i as usize]);
                groups.push(DrawGroup {
                    model,
                    shader,
                    transparent,
                    outline,
                    lod,
                    range: index..index + 1,
                });
                last_key = Some(key);
            }
        }
    }
    groups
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

/// Entrée de texture de profondeur.
fn depth(binding: u32, view_dimension: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    texture_entry(binding, wgpu::TextureSampleType::Depth, view_dimension)
}

/// Liaisons du groupe 0 de la passe PBR (la variante RT ajoute la TLAS en liaison 12).
fn scene_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = vec![
        dynamic_entry(
            0,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            std::mem::size_of::<SceneUniform>() as u64,
        ),
        depth(1, wgpu::TextureViewDimension::D2),
        sampler_entry(2, wgpu::SamplerBindingType::Comparison),
        storage_entry(3),
        storage_entry(4),
        storage_entry_for(5, wgpu::ShaderStages::VERTEX_FRAGMENT),
        // Phase 20 : lumières, cascades, ombres ponctuelles, sondes, reflets.
        uniform_entry(6, wgpu::ShaderStages::FRAGMENT),
        depth(7, wgpu::TextureViewDimension::D2Array),
        depth(8, wgpu::TextureViewDimension::D2Array),
        texture_entry(
            9,
            wgpu::TextureSampleType::Float { filterable: false },
            wgpu::TextureViewDimension::D2,
        ),
        texture_entry(
            10,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::Cube,
        ),
        sampler_entry(11, wgpu::SamplerBindingType::Filtering),
    ];
    // Phase 70 : Lueur.
    entries.extend(lueur::pbr_layout_entries());
    // Phase 71 : Myriade.
    entries.extend(myriade::layout_entries());
    entries
}

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    storage_entry_for(binding, wgpu::ShaderStages::VERTEX)
}

fn storage_entry_for(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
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
fn make_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (shader, vs_entry): (&wgpu::ShaderModule, &str),
    (skinned, samples): (bool, u32),
    fragment: Option<wgpu::FragmentState<'_>>,
    (bias, depth_write, cull_mode): (wgpu::DepthBiasState, bool, Option<wgpu::Face>),
) -> wgpu::RenderPipeline {
    let layouts = vertex_layouts();
    let buffers = if skinned { &layouts[..] } else { &layouts[..2] };
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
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
                // Pas d'élimination par défaut : les plans à une face exportés de Blender restent
                // visibles des deux côtés (le shader retourne la normale des faces arrière). Les
                // coques de contour éliminent les faces avant.
                cull_mode,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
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

/// Pipeline transparent de Vitrail (phase 75) : un échantillon, sans profondeur attachée,
/// faces arrière comprises.
fn make_oit_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (shader, vs_entry): (&wgpu::ShaderModule, &str),
    skinned: bool,
    fragment: Option<wgpu::FragmentState<'_>>,
) -> wgpu::RenderPipeline {
    let layouts = vertex_layouts();
    let buffers = if skinned { &layouts[..] } else { &layouts[..2] };
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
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
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment,
            multiview_mask: None,
            cache: None,
        },
    )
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

/// Uniforme à décalage dynamique (un emplacement de `size` octets par passe).
fn dynamic_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    size: u64,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: NonZeroU64::new(size),
        },
        count: None,
    }
}

fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32, ty: wgpu::SamplerBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(ty),
        count: None,
    }
}

/// Liaison d'un emplacement de `size` octets d'un tampon à décalage dynamique.
fn slot_binding(buffer: &wgpu::Buffer, size: u64) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: 0,
        size: NonZeroU64::new(size),
    })
}

/// Décalage dynamique de l'emplacement `slot`.
fn slot_offset(slot: u32) -> u32 {
    slot * SLOT_STRIDE as u32
}

/// Groupes de liaison de la passe PBR, des captures de sondes et des passes d'ombre.
struct Groups {
    scene: wgpu::BindGroup,
    /// Comme `scene`, mais avec une cubemap vide (on ne lit pas la sonde qu'on dessine).
    capture: wgpu::BindGroup,
    shadow: wgpu::BindGroup,
}

/// Ce que les groupes de liaison référencent.
struct GroupInputs<'a> {
    scene_layout: &'a wgpu::BindGroupLayout,
    shadow_layout: &'a wgpu::BindGroupLayout,
    view_buffer: &'a wgpu::Buffer,
    lights_buffer: &'a wgpu::Buffer,
    shadow_buffer: &'a wgpu::Buffer,
    joints: &'a wgpu::Buffer,
    morph_weights: &'a wgpu::Buffer,
    overrides: &'a wgpu::Buffer,
    sun_shadows: &'a DepthArray,
    /// Cascades du soleil (les couches suivantes ne servent qu'aux ombres par rayons).
    sun_cascades: u32,
    point_shadows: &'a wgpu::TextureView,
    shadow_sampler: &'a wgpu::Sampler,
    sh: &'a wgpu::TextureView,
    env: &'a wgpu::TextureView,
    dummy_cube: &'a wgpu::TextureView,
    env_sampler: &'a wgpu::Sampler,
    /// Phase 70 : Lueur (liaisons 13 à 19).
    lueur: LueurBindings<'a>,
    /// Phase 71 : Myriade (liaisons 20 à 22).
    myriade: &'a MyriadeGpu,
}

/// Liaisons du groupe 0 de la passe PBR (`env` : cubemap de la sonde de réflexion).
fn scene_group_entries<'a>(
    i: &GroupInputs<'a>,
    env: &'a wgpu::TextureView,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    // Liaison 1 : dernière cascade seule (ombre simple des modèles Maille).
    let last_cascade = i
        .sun_shadows
        .layer_views
        .get(i.sun_cascades.saturating_sub(1) as usize)
        .unwrap_or(&i.sun_shadows.view);
    let texture = wgpu::BindingResource::TextureView;
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: slot_binding(i.view_buffer, std::mem::size_of::<SceneUniform>() as u64),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: texture(last_cascade),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::Sampler(i.shadow_sampler),
        },
        wgpu::BindGroupEntry {
            binding: 3,
            resource: i.joints.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 4,
            resource: i.morph_weights.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 5,
            resource: i.overrides.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 6,
            resource: i.lights_buffer.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 7,
            resource: texture(&i.sun_shadows.view),
        },
        wgpu::BindGroupEntry {
            binding: 8,
            resource: texture(i.point_shadows),
        },
        wgpu::BindGroupEntry {
            binding: 9,
            resource: texture(i.sh),
        },
        wgpu::BindGroupEntry {
            binding: 10,
            resource: texture(env),
        },
        wgpu::BindGroupEntry {
            binding: 11,
            resource: wgpu::BindingResource::Sampler(i.env_sampler),
        },
        wgpu::BindGroupEntry {
            binding: 13,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: i.lueur.params,
                offset: 0,
                size: wgpu::BufferSize::new(std::mem::size_of::<lueur::LueurParams>() as u64),
            }),
        },
        wgpu::BindGroupEntry {
            binding: 14,
            resource: texture(i.lueur.field),
        },
        wgpu::BindGroupEntry {
            binding: 15,
            resource: texture(i.lueur.cache),
        },
        wgpu::BindGroupEntry {
            binding: 16,
            resource: texture(i.lueur.irr),
        },
        wgpu::BindGroupEntry {
            binding: 17,
            resource: texture(i.lueur.vis),
        },
        wgpu::BindGroupEntry {
            binding: 18,
            resource: i.lueur.probes.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 19,
            resource: wgpu::BindingResource::Sampler(i.lueur.sampler),
        },
    ];
    entries.extend(i.myriade.bind_entries());
    entries
}

/// Groupes de liaison de la scène (passe PBR), des captures et des passes d'ombre.
fn make_groups(device: &wgpu::Device, i: &GroupInputs<'_>) -> Groups {
    let scene_group = |label: &str, env| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: i.scene_layout,
            entries: &scene_group_entries(i, env),
        })
    };
    let shadow = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.shadow_group"),
        layout: i.shadow_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: slot_binding(i.shadow_buffer, 64),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: i.joints.as_entire_binding(),
            },
        ],
    });
    Groups {
        scene: scene_group("se_render.scene3d_group", i.env),
        capture: scene_group("se_render.capture3d_group", i.dummy_cube),
        shadow,
    }
}

/// Texture cube 1×1 noire (liaison quand la sonde de réflexion est éteinte).
fn dummy_cube(device: &wgpu::Device) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.dummy_cube"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 6,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    });
    (texture, view)
}

/// Texture des harmoniques sphériques des sondes (colonne = sonde, 3 lignes R, G, B).
fn sh_texture(device: &wgpu::Device) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.gi_sh"),
        size: wgpu::Extent3d {
            width: MAX_GI_PROBES,
            height: 3,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

/// Une passe de dessin de la scène vers une face de sonde.
struct CapturePass<'a> {
    color: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
    view_slot: u32,
}

/// La grille de sondes doit-elle être refaite (scène agrandie ou déplacée) ?
fn grid_changed(old: Option<&ProbeGrid>, new: &ProbeGrid) -> bool {
    match old {
        None => true,
        Some(old) => {
            let tolerance = old.spacing.min_element() * 0.25;
            old.counts != new.counts
                || (old.origin - new.origin).abs().max_element() > tolerance
                || (old.spacing - new.spacing).abs().max_element() > tolerance
        }
    }
}

/// Pipelines des captures de sondes (statique, avec squelette) : couleur HDR seule, sans
/// MSAA (les sondes ne passent pas par le post-traitement).
fn capture_set(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> [wgpu::RenderPipeline; 2] {
    let targets = [
        Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        }),
        None,
    ];
    let make = |label: &str, vs: &str, skinned: bool| {
        make_pipeline(
            device,
            label,
            layout,
            (shader, vs),
            (skinned, 1),
            Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            (wgpu::DepthBiasState::default(), true, None),
        )
    };
    [
        make("se_render.probe_capture", "vs_main", false),
        make("se_render.probe_capture_skinned", "vs_skinned", true),
    ]
}

/// Éclairage préparé pour une image (phase 20).
struct LightingPlan {
    uniform: LightsUniform,
    /// (emplacement, matrice) des passes d'ombre.
    shadow_views: Vec<(u32, [[f32; 4]; 4])>,
    cascade_count: u32,
    /// Matrice de la dernière cascade (ombre simple des foules).
    last_cascade: Mat4,
    /// (couche de la carte des lumières ponctuelles, emplacement de la matrice).
    point_passes: Vec<(u32, u32)>,
    /// Phase 95 : (centre, demi-côté) de chaque cascade, première cascade lointaine.
    cascade_info: Vec<(Vec3, f32)>,
    far_from: usize,
    /// Phase 95 : (position, portée, importance 0..1) de chaque lumière ombrée, par
    /// emplacement.
    point_info: Vec<(Vec3, f32, f32)>,
    gi_on: bool,
    /// Sondes à recapturer, triées.
    gi_probes: Vec<u32>,
    /// Constante d'hystérésis (part de l'ancienne valeur).
    gi_blend: f32,
    /// Remise à zéro des sondes avant la mise à jour.
    gi_reset: bool,
    env_faces: Vec<usize>,
    /// Indices (dans `Frame3d::point_lights`) des lumières ombrées par cubemap.
    shadow_mapped: Vec<usize>,
}

fn override_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.material_overrides"),
        size: (capacity.max(1) * std::mem::size_of::<OverrideGpu>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Source WGSL du PBR : fonction `surface` donnée (ou celle par défaut), et ombres par
/// requête de rayon si `ray_traced` (phase 24).
pub(crate) fn pbr_source(surface: Option<&str>, ray_traced: bool) -> String {
    let composed = se_shader::compose(&super::brdf::material_source(), surface).replacen(
        "//#lueur",
        &lueur::pbr_block(),
        1,
    );
    if ray_traced {
        format!(
            "enable wgpu_ray_query;\n{}",
            composed.replacen("//#raytrace", include_str!("raytrace/shadow_rt.wgsl"), 1)
        )
    } else {
        composed.replacen(
            "//#raytrace",
            "fn rt_shadow(p: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>) -> f32 {\n    return -1.0;\n}",
            1,
        )
    }
}

/// Matériau `index` du modèle, tel que lu par l'image de référence.
fn mesh_surface(model: &ModelData, index: usize) -> MeshSurface {
    let default = super::model::MaterialData::default();
    let m = model.materials.get(index).unwrap_or(&default);
    MeshSurface {
        base_color: m.base_color,
        metallic: m.metallic,
        roughness: m.roughness,
        emissive: m.emissive,
        texture: m.base_color_texture,
    }
}

/// Échantillons par pixel d'un envoi au GPU : assez peu pour qu'il réponde en moins d'une
/// seconde (au-delà de 2 s, Windows réinitialise le pilote).
pub(crate) fn reference_batch(size: (u32, u32)) -> u32 {
    let pixels = u64::from(size.0.max(1)) * u64::from(size.1.max(1));
    (8_000_000 / pixels).clamp(1, 64) as u32
}

/// Shader PBR du moteur avec la fonction `surface` donnée (ou celle par défaut).
fn pbr_module(device: &wgpu::Device, label: &str, surface: Option<&str>) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(pbr_source(surface, false).into()),
    })
}

/// Cibles de la passe HDR : couleur + normales ; `normals = false` laisse les normales
/// intactes (verre, contours).
fn scene_targets(
    blend: Option<wgpu::BlendState>,
    normals: bool,
) -> [Option<wgpu::ColorTargetState>; 2] {
    [
        Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(wgpu::ColorTargetState {
            format: NORMAL_FORMAT,
            blend: None,
            write_mask: if normals {
                wgpu::ColorWrites::ALL
            } else {
                wgpu::ColorWrites::empty()
            },
        }),
    ]
}

/// Les pipelines PBR (opaque / verre, avec ou sans squelette, blend shapes) d'un shader,
/// pour `samples` échantillons MSAA, vers les cibles HDR + normales.
fn pbr_set(
    device: &wgpu::Device,
    (layout, morph_layout, glass_layout): (
        &wgpu::PipelineLayout,
        &wgpu::PipelineLayout,
        &wgpu::PipelineLayout,
    ),
    shader: &wgpu::ShaderModule,
    samples: u32,
) -> PbrSet {
    let opaque_targets = scene_targets(Some(wgpu::BlendState::ALPHA_BLENDING), true);
    // Phase 75 (Vitrail) : les transparents vont dans les cibles de la transparence sans
    // tri (un seul échantillon, profondeur opaque relue par le shader).
    let glass_targets = super::vitrail::oit_targets();
    let make = |label: &str, vs: &str, skinned: bool, transparent: bool| {
        let layout = if transparent {
            glass_layout
        } else if vs.starts_with("vs_morph") {
            morph_layout
        } else {
            layout
        };
        let fragment = Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if transparent { "fs_oit" } else { "fs_main" }),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: if transparent {
                &glass_targets
            } else {
                &opaque_targets
            },
        });
        if transparent {
            make_oit_pipeline(device, label, layout, (shader, vs), skinned, fragment)
        } else {
            make_pipeline(
                device,
                label,
                layout,
                (shader, vs),
                (skinned, samples),
                fragment,
                (wgpu::DepthBiasState::default(), true, None),
            )
        }
    };
    PbrSet {
        opaque: make("se_render.pbr", "vs_main", false, false),
        skinned: make("se_render.pbr_skinned", "vs_skinned", true, false),
        glass: make("se_render.pbr_glass", "vs_main", false, true),
        glass_skinned: make("se_render.pbr_glass_skinned", "vs_skinned", true, true),
        morph: make("se_render.pbr_morph", "vs_morph", false, false),
        morph_skinned: make(
            "se_render.pbr_morph_skinned",
            "vs_morph_skinned",
            true,
            false,
        ),
    }
}

/// Cible couleur de la passe HDR : la texture multiéchantillonnée `ms` résolue dans
/// `single`, ou `single` directement sans MSAA.
fn scene_attachment<'a>(
    ms: Option<&'a wgpu::TextureView>,
    single: &'a wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    store: wgpu::StoreOp,
) -> Option<wgpu::RenderPassColorAttachment<'a>> {
    let (view, resolve_target) = match ms {
        Some(ms) => (ms, Some(single)),
        None => (single, None),
    };
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target,
        ops: wgpu::Operations { load, store },
    })
}

/// Coques de contour (statique, avec squelette) pour `samples` échantillons.
fn outline_set(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    samples: u32,
) -> [wgpu::RenderPipeline; 2] {
    let targets = scene_targets(None, false);
    let outline = |label: &str, vs: &str, skinned: bool| {
        make_pipeline(
            device,
            label,
            layout,
            (shader, vs),
            (skinned, samples),
            Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_outline"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            (
                wgpu::DepthBiasState::default(),
                true,
                Some(wgpu::Face::Front),
            ),
        )
    };
    [
        outline("se_render.outline", "vs_outline", false),
        outline("se_render.outline_skinned", "vs_outline_skinned", true),
    ]
}

impl Renderer3d {
    /// Crée les pipelines pour une cible de couleur au format `target_format`.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] seulement si le GPU ne peut pas créer une texture 1×1
    /// (ne devrait jamais arriver).
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        let device = &gpu.device;
        let shader = pbr_module(device, "se_render.pbr_shader", None);
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.shadow_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });

        let gi_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.gi_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("gi.wgsl").into()),
        });
        let env_mip_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.env_mip_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("env_mip.wgsl").into()),
        });
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.scene3d_layout"),
            entries: &scene_entries(),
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
                dynamic_entry(0, wgpu::ShaderStages::VERTEX, 64),
                storage_entry(1),
            ],
        });
        let gi_project_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.gi_project_layout"),
            entries: &[
                dynamic_entry(0, wgpu::ShaderStages::FRAGMENT, 16),
                texture_entry(
                    1,
                    wgpu::TextureSampleType::Float { filterable: false },
                    wgpu::TextureViewDimension::D2Array,
                ),
            ],
        });
        let env_mip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.env_mip_layout"),
            entries: &[
                texture_entry(
                    0,
                    wgpu::TextureSampleType::Float { filterable: true },
                    wgpu::TextureViewDimension::D2,
                ),
                sampler_entry(1, wgpu::SamplerBindingType::Filtering),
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
        let vitrail = super::vitrail::Vitrail::new(device);
        let glass_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.pbr_glass_pipeline_layout"),
                bind_group_layouts: &[
                    Some(&scene_layout),
                    Some(&material_layout),
                    Some(vitrail.glass_layout()),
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
            (shadow_bias, true, None),
        );
        let skinned_shadow_pipeline = make_pipeline(
            device,
            "se_render.shadow_skinned_pipeline",
            &shadow_pipeline_layout,
            (&shadow_shader, "vs_shadow_skinned"),
            (true, 1),
            None,
            (shadow_bias, true, None),
        );
        // Hystérésis : nouvelle valeur × (1 − h) + ancienne × h, h = constante de mélange.
        let hysteresis = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::OneMinusConstant,
            dst_factor: wgpu::BlendFactor::Constant,
            operation: wgpu::BlendOperation::Add,
        };
        let gi_project = fullscreen_pipeline(
            device,
            "se_render.gi_project",
            &gi_project_layout,
            (&gi_shader, "fs_project"),
            wgpu::ColorTargetState {
                format: SH_FORMAT,
                blend: Some(wgpu::BlendState {
                    color: hysteresis,
                    alpha: hysteresis,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        let env_mip = fullscreen_pipeline(
            device,
            "se_render.env_mip",
            &env_mip_layout,
            (&env_mip_shader, "fs_downsample"),
            wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        let view_buffer = slot_buffer(device, "se_render.views3d", VIEW_SLOTS);
        // Phase 93 : un emplacement de plus pour la pré-passe des occulteurs.
        let shadow_buffer = slot_buffer(device, "se_render.shadow_views", SHADOW_SLOTS + 1);
        let gi_params = slot_buffer(device, "se_render.gi_params", MAX_GI_PROBES / GI_CHUNK);
        let lights_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.lights3d"),
            size: std::mem::size_of::<LightsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sun_shadows = DepthArray::new(device, "se_render.sun_shadows", 1, 1);
        let point_shadows = DepthArray::new(device, "se_render.point_shadows", 1, 6);
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.shadow_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.env_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let (sh_texture, sh_view) = sh_texture(device);
        let (dummy_cube_texture, dummy_cube) = dummy_cube(device);
        let joint_capacity = 256;
        let joints = joint_buffer(device, joint_capacity);
        let override_capacity = 64;
        let overrides = override_buffer(device, override_capacity);
        let morph_weight_capacity = 1024;
        let morph_weights = weight_buffer(device, morph_weight_capacity);
        let lueur = LueurRenderer::new(gpu, gpu.ray_tracing().ray_query);
        let myriade = MyriadeGpu::new(device);
        let groups = make_groups(
            device,
            &GroupInputs {
                scene_layout: &scene_layout,
                shadow_layout: &shadow_layout,
                view_buffer: &view_buffer,
                lights_buffer: &lights_buffer,
                shadow_buffer: &shadow_buffer,
                joints: &joints,
                morph_weights: &morph_weights,
                overrides: &overrides,
                sun_shadows: &sun_shadows,
                sun_cascades: 1,
                point_shadows: &point_shadows.view,
                shadow_sampler: &shadow_sampler,
                sh: &sh_view,
                env: &dummy_cube,
                dummy_cube: &dummy_cube,
                env_sampler: &env_sampler,
                lueur: lueur.bindings(),
                myriade: &myriade,
            },
        );
        let rt = {
            let support = gpu.ray_tracing();
            support.ray_query.then(|| {
                let mut entries = scene_entries();
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: RT_TLAS_BINDING,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                });
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: RT_SHADOW_PARAMS_BINDING,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                });
                let rt_scene = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("se_render.scene3d_rt_layout"),
                    entries: &entries,
                });
                let layout = |label: &str, group2: Option<&wgpu::BindGroupLayout>| {
                    let mut groups = vec![Some(&rt_scene), Some(&material_layout)];
                    if let Some(g) = group2 {
                        groups.push(Some(g));
                    }
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &groups,
                        immediate_size: 0,
                    })
                };
                let plain = layout("se_render.pbr_rt_layout", None);
                let morph = layout("se_render.pbr_rt_morph_layout", Some(&morph_layout));
                let glass = layout(
                    "se_render.pbr_rt_glass_layout",
                    Some(vitrail.glass_layout()),
                );
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("se_render.pbr_rt_shader"),
                    source: wgpu::ShaderSource::Wgsl(pbr_source(None, true).into()),
                });
                RtState {
                    tracer: RayTracer::new(support.vertex_return),
                    module,
                    layouts: (plain, morph, glass),
                    pipelines: Vec::new(),
                    scene_layout: rt_scene,
                    reference: None,
                    hybrid: HybridTracer::new(gpu, support.vertex_return, HDR_FORMAT),
                    shadow_params: device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("se_render.rt_shadow_params"),
                        size: 16,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                }
            })
        };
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
        let base = vec![(
            1,
            pbr_set(
                device,
                (
                    &pipeline_layout,
                    &morph_pipeline_layout,
                    &glass_pipeline_layout,
                ),
                &shader,
                1,
            ),
        )];
        let outlines = vec![(1, outline_set(device, &pipeline_layout, &shader, 1))];
        let capture_pipelines = capture_set(device, &pipeline_layout, &shader);
        let post = PostProcessor::new(gpu, target_format)?;
        let maille = MailleRenderer::new(gpu, &scene_layout, &shadow_layout);
        Ok(Self {
            base_module: shader,
            base,
            outlines,
            post,
            detected: Quality::detect(&gpu.adapter.get_info()),
            pbr_layout: pipeline_layout,
            target_format,
            custom: HashMap::new(),
            overrides,
            override_capacity,
            effects: EffectsRenderer::new(gpu, target_format),
            style_target: None,
            upscaler: Upscaler::new(gpu, target_format),
            shadow_pipeline,
            skinned_shadow_pipeline,
            pbr_morph_layout: morph_pipeline_layout,
            pbr_glass_layout: glass_pipeline_layout,
            vitrail,
            morph_layout,
            morph_weights,
            morph_weight_capacity,
            scene_layout,
            shadow_layout,
            shadow_sampler,
            joints,
            joint_capacity,
            material_layout,
            view_buffer,
            lights_buffer,
            shadow_buffer,
            groups,
            groups_dirty: false,
            sun_shadows,
            sun_cascades: 1,
            point_shadows,
            sh_view,
            _sh_texture: sh_texture,
            env: None,
            dummy_cube,
            _dummy_cube_texture: dummy_cube_texture,
            env_sampler,
            capture_pipelines,
            gi_capture: None,
            gi_project,
            gi_project_layout,
            gi_params,
            env_mip,
            env_mip_layout,
            gi_grid: None,
            gi_cursor: 0,
            env_position: None,
            env_cursor: 0,
            sampler,
            white,
            _white_texture: white_texture,
            instances,
            instance_capacity,
            models: Vec::new(),
            crowd: None,
            rt,
            rt_used: false,
            rt_stats: RayTracingStats::default(),
            reference_hold: false,
            reference_error: None,
            early_submitted: false,
            massive: MassiveRenderer::new(gpu),
            maille,
            maille_proxies: BTreeMap::new(),
            ranks_dirty: false,
            hlod: HlodCache::default(),
            hlod_stats: (0, 0),
            hlod_scratch: Vec::new(),
            nature: NatureRenderer::new(gpu),
            lueur,
            timer: GpuTimer::new(&gpu.device, &gpu.queue),
            profile: RenderProfile::default(),
            cull_grid: CullGrid::default(),
            warned_instances: false,
            residency: ResidencyPlanner::default(),
            sources: Vec::new(),
            streaming_on: true,
            clock: 0.0,
            stream_budget: u64::from(super::post::Streaming::default().budget_mb) * 1024 * 1024,
            budget: BudgetController::default(),
            shadow_cache: ShadowCache::default(),
            cascade_anchors: CascadeAnchors::default(),
            point_slots: [None; MAX_SHADOWED_POINT_LIGHTS],
            occlusion: occlusion::supported(&gpu.adapter).then(|| Occlusion::new(device)),
            occluder_pipelines: Vec::new(),
            shadow_shader,
            shadow_pipeline_layout,
            occlusion_pause: 0,
            prepared_msaa: None,
            loading_frame: true,
            pipeline_stutters: 0,
            myriade,
            myriade_stats: MyriadeStats::default(),
        })
    }

    /// Refait les groupes de liaison (après le changement d'une texture ou d'un tampon).
    fn rebuild_groups(&mut self, device: &wgpu::Device) {
        self.groups = make_groups(device, &self.group_inputs());
        self.groups_dirty = false;
    }

    /// Ressources des groupes de liaison de la scène.
    fn group_inputs(&self) -> GroupInputs<'_> {
        GroupInputs {
            scene_layout: &self.scene_layout,
            shadow_layout: &self.shadow_layout,
            view_buffer: &self.view_buffer,
            lights_buffer: &self.lights_buffer,
            shadow_buffer: &self.shadow_buffer,
            joints: &self.joints,
            morph_weights: &self.morph_weights,
            overrides: &self.overrides,
            sun_shadows: &self.sun_shadows,
            sun_cascades: self.sun_cascades,
            point_shadows: &self.point_shadows.view,
            shadow_sampler: &self.shadow_sampler,
            sh: &self.sh_view,
            env: self.env.as_ref().map_or(&self.dummy_cube, |e| &e.cube_view),
            dummy_cube: &self.dummy_cube,
            env_sampler: &self.env_sampler,
            lueur: self.lueur.bindings(),
            myriade: &self.myriade,
        }
    }

    /// Phase 71 : état de Myriade après la dernière image (lumières, grappes, ombres).
    #[must_use]
    pub fn myriade_stats(&self) -> &MyriadeStats {
        &self.myriade_stats
    }

    /// Phase 70 : état de Lueur après la dernière image (mode de traçage, volumes, sondes).
    #[must_use]
    pub fn lueur_stats(&self) -> &LueurStats {
        self.lueur.stats()
    }

    /// Phase 70 : champ de distance calculé au chargement d'un modèle (`None` : modèle
    /// animé ou sans triangle).
    #[must_use]
    pub fn lueur_field(&self, id: ModelId) -> Option<&super::lueur::MeshField> {
        self.lueur.field(id.0)
    }

    /// Phase 70, diagnostic : rayons de la sonde la plus proche de `p` (cascade 0).
    #[doc(hidden)]
    pub fn lueur_debug_rays(&self, gpu: &GpuContext, p: Vec3) -> Vec<[f32; 4]> {
        self.lueur.debug_rays(gpu, p)
    }

    /// Phase 70 : RT matériel utilisable par Lueur sur ce GPU.
    #[must_use]
    pub fn lueur_hardware_available(&self) -> bool {
        self.lueur.hardware_available()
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

    /// Phase 120 : crée d'avance tous les pipelines qu'une partie peut demander avec
    /// `settings` : passes à l'échantillonnage MSAA choisi et sans MSAA (dernier palier de la
    /// qualité automatique), ciel, herbe et eau, foule, Maille. Appelé tout seul avant la
    /// première image continue ; sans effet ensuite tant que les réglages ne changent pas.
    /// À appeler pendant un écran de chargement pour choisir le moment.
    pub fn prepare_pipelines(&mut self, gpu: &GpuContext, settings: &PostSettings) {
        let msaa = self.post.msaa_for(settings.msaa);
        if self.prepared_msaa == Some(msaa) {
            return;
        }
        self.prepared_msaa = Some(msaa);
        self.crowd.get_or_insert_with(|| {
            CrowdRenderer::new(gpu, &self.scene_layout, &self.shadow_layout)
        });
        for samples in [msaa, 1] {
            self.ensure_samples(&gpu.device, samples);
            self.nature.ensure_samples(&gpu.device, samples);
        }
    }

    /// Crée au besoin les pipelines (moteur, contours, shaders de matériau, effets, massif)
    /// pour `samples` échantillons MSAA.
    fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        let layouts = (
            &self.pbr_layout,
            &self.pbr_morph_layout,
            &self.pbr_glass_layout,
        );
        self.vitrail.ensure_samples(device, samples);
        if for_samples(&self.base, samples).is_none() {
            let set = pbr_set(device, layouts, &self.base_module, samples);
            self.base.push((samples, set));
            let outlines = outline_set(device, &self.pbr_layout, &self.base_module, samples);
            self.outlines.push((samples, outlines));
        }
        for custom in self.custom.values_mut() {
            if for_samples(&custom.pipelines, samples).is_none() {
                let set = pbr_set(device, layouts, &custom.module, samples);
                custom.pipelines.push((samples, set));
            }
        }
        if let Some(rt) = self.rt.as_mut()
            && for_samples(&rt.pipelines, samples).is_none()
        {
            let layouts = (&rt.layouts.0, &rt.layouts.1, &rt.layouts.2);
            let set = pbr_set(device, layouts, &rt.module, samples);
            rt.pipelines.push((samples, set));
        }
        if self.occlusion.is_some() && for_samples(&self.occluder_pipelines, samples).is_none() {
            // Phase 105 : mêmes échantillons que la scène, sinon un bord d'occulteur cache
            // un objet encore visible dans une partie du pixel.
            let pipeline = make_pipeline(
                device,
                "se_render.occluder_pipeline",
                &self.shadow_pipeline_layout,
                (&self.shadow_shader, "vs_occluder"),
                (false, samples),
                None,
                (wgpu::DepthBiasState::default(), true, None),
            );
            self.occluder_pipelines.push((samples, pipeline));
        }
        self.effects.ensure_samples(device, samples);
        self.massive.ensure_samples(device, samples);
        self.maille.ensure_samples(device, samples);
        if let Some(crowd) = self.crowd.as_mut() {
            crowd.ensure_samples(device, samples);
        }
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.instances3d"),
            size: (capacity * std::mem::size_of::<InstanceRaw>()) as wgpu::BufferAddress,
            // Phase 93 : lu par le tri sur le GPU (occlusion Hi-Z).
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        })
    }

    /// Envoie les textures (images `images`, une par image du modèle) et crée les groupes
    /// de matériaux d'un modèle.
    fn upload_materials(
        &self,
        gpu: &GpuContext,
        model: &ModelData,
        images: &[&ImageData],
    ) -> Result<(Vec<wgpu::Texture>, Vec<wgpu::BindGroup>), RenderError> {
        let device = &gpu.device;
        let mut textures = Vec::with_capacity(images.len());
        for (i, image) in images.iter().enumerate() {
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
        Ok((textures, materials))
    }

    /// Envoie les maillages d'un modèle (sommets, indices, peau, blend shapes).
    fn upload_meshes(
        &self,
        gpu: &GpuContext,
        model: &ModelData,
        morph_names: &[String],
        material_count: usize,
    ) -> Result<Vec<GpuMesh>, RenderError> {
        let device = &gpu.device;
        let rt_usage = if self.rt.is_some() {
            // COPY_SRC : géométrie relue par l'image de référence (phase 149).
            wgpu::BufferUsages::BLAS_INPUT | wgpu::BufferUsages::COPY_SRC
        } else {
            wgpu::BufferUsages::empty()
        };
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
            if mesh.material >= material_count {
                return Err(RenderError::Model {
                    origin: model.origin.clone(),
                    message: format!(
                        "le maillage « {} » utilise le matériau n° {} ; matériaux : {}",
                        mesh.name,
                        mesh.material,
                        format_ids(0..material_count as u32)
                    ),
                });
            }
            meshes.push(GpuMesh {
                vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.mesh_vertices"),
                    contents: bytemuck::cast_slice(&mesh.vertices),
                    // STORAGE + COPY_DST : maillages déformés hors du moteur de rendu (tissu
                    // simulé en calcul GPU, phase 32).
                    // BLAS_INPUT : géométrie des structures d'accélération (phase 24).
                    usage: wgpu::BufferUsages::VERTEX
                        | wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_DST
                        | rt_usage,
                }),
                indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.mesh_indices"),
                    contents: bytemuck::cast_slice(&mesh.indices),
                    usage: wgpu::BufferUsages::INDEX | rt_usage,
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
                base_color: model
                    .materials
                    .get(mesh.material)
                    .map_or([0.8; 4], |m| m.base_color),
                surface: mesh_surface(model, mesh.material),
            });
        }
        Ok(meshes)
    }

    /// Envoie un modèle au GPU et renvoie son identifiant.
    ///
    /// # Errors
    /// [`RenderError::Model`] si un matériau référence une image absente,
    /// [`RenderError::InvalidImageSize`] pour une texture trop grande.
    ///
    /// Phase 94 : avec le streaming actif (réglage `streaming`, actif par défaut), une copie
    /// du modèle reste en mémoire vive pour le renvoyer au GPU après un déchargement.
    pub fn load_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(gpu, model, UploadKind::Normal)
    }

    /// Envoie un modèle au GPU. Un modèle fusionné (HLOD, phase 92) n'a ni niveaux de
    /// détail ni champ de Lueur, et peut réutiliser un emplacement ; il a une structure de
    /// rayons, sinon ses objets manqueraient dans les ombres et reflets ray tracés ;
    /// il reste toujours en mémoire vidéo (phase 94).
    fn upload_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        kind: UploadKind,
    ) -> Result<ModelId, RenderError> {
        let normal = kind == UploadKind::Normal;
        let device = &gpu.device;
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
        // Phase 94 : avec le streaming, un modèle qui ferait dépasser le budget n'est pas
        // envoyé tout de suite : il le sera quand une vue le demandera.
        let full = mesh_bytes(model) + model.images.iter().map(image_bytes).sum::<u64>();
        let deferred = normal
            && self.streaming_on
            && self.residency.resident_bytes() + full > self.stream_budget;
        let (textures, materials, meshes) = if deferred {
            validate_model(gpu, model)?;
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let images: Vec<&ImageData> = model.images.iter().collect();
            let (textures, materials) = self.upload_materials(gpu, model, &images)?;
            let mut meshes = self.upload_meshes(gpu, model, &morph_names, materials.len())?;
            if !normal {
                // Les rayons ne lisent pas la palette : couleur moyenne du carré.
                let color = hlod::mean_color(model);
                for mesh in &mut meshes {
                    mesh.base_color = color;
                }
            }
            (textures, materials, meshes)
        };
        let id = match kind {
            UploadKind::Hlod(Some(slot)) if (slot.0 as usize) < self.models.len() => slot,
            _ => ModelId(self.models.len() as u32),
        };
        if let Some(rt) = self.rt.as_mut() {
            // Maillages statiques seulement : squelette et blend shapes gardent la carte d'ombre.
            for (index, mesh) in model.meshes.iter().enumerate() {
                if mesh.skin.is_empty() && mesh.morph_targets.is_empty() && !mesh.indices.is_empty()
                {
                    rt.tracer.add_mesh(
                        &gpu.device,
                        (id.0, index),
                        mesh.vertices.len() as u32,
                        mesh.indices.len() as u32,
                    );
                }
            }
        }
        // Phase 70 : champ de distance du modèle (scène simplifiée de Lueur).
        if normal {
            self.lueur.add_model(id.0, model);
        }
        // Phase 92 : niveaux de détail simplifiés (maillages statiques seulement).
        let levels = if normal {
            build_lods(model, LodBuild::default())
        } else {
            Vec::new()
        };
        // Phase 92 : géométrie apportée aux HLOD (niveau le plus simple), modèles statiques.
        let hlod_source = (normal && !model.is_skinned())
            .then(|| HlodSource::new(model, levels.last().map(|l| &l.meshes[..])))
            .flatten();
        let lods = levels
            .into_iter()
            .map(|level| GpuLod {
                meshes: level
                    .meshes
                    .iter()
                    .map(|mesh| GpuMesh {
                        vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("se_render.lod_vertices"),
                            contents: bytemuck::cast_slice(&mesh.vertices),
                            usage: wgpu::BufferUsages::VERTEX,
                        }),
                        indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("se_render.lod_indices"),
                            contents: bytemuck::cast_slice(&mesh.indices),
                            usage: wgpu::BufferUsages::INDEX,
                        }),
                        index_count: mesh.indices.len() as u32,
                        material: mesh.material,
                        skin: None,
                        morph: None,
                        base_color: model
                            .materials
                            .get(mesh.material)
                            .map_or([0.8; 4], |m| m.base_color),
                        surface: mesh_surface(model, mesh.material),
                    })
                    .collect(),
                error: level.error,
            })
            .collect();
        let bounds = model.bounds().unwrap_or((Vec3::ZERO, Vec3::ZERO));
        let gpu_model = GpuModel {
            // Carrés fusionnés : après tous les modèles du jeu.
            rank: HLOD_RANK | id.0,
            origin: if normal {
                model.origin.clone()
            } else {
                String::new()
            },
            meshes,
            lods,
            hlod_source,
            radius: (bounds.1 - bounds.0).length() * 0.5,
            morph_names,
            materials,
            bounds,
            skeleton: model.is_skinned().then(|| model.skeleton.clone()),
            textures,
        };
        match self.models.get_mut(id.0 as usize) {
            Some(slot) => *slot = gpu_model,
            None => {
                self.models.push(gpu_model);
                // Phase 94 : un modèle fusionné (HLOD) est suivi mais épinglé.
                if normal {
                    self.ranks_dirty = true;
                    self.track_model(model, !deferred);
                } else {
                    self.track_pinned(model);
                }
            }
        }
        Ok(id)
    }

    /// Phase 105 : classe les modèles du jeu par nom. À profondeur égale, le dernier dessiné
    /// gagne le pixel : avec le numéro de chargement comme clé, la même scène rechargée dans
    /// un autre ordre donnait une image un peu différente.
    fn rank_models(&mut self) {
        if !std::mem::take(&mut self.ranks_dirty) {
            return;
        }
        let mut ids: Vec<usize> = (0..self.models.len())
            .filter(|&i| !self.models[i].origin.is_empty())
            .collect();
        ids.sort_by(|&a, &b| {
            self.models[a]
                .origin
                .cmp(&self.models[b].origin)
                .then(a.cmp(&b))
        });
        for (rank, i) in ids.into_iter().enumerate() {
            self.models[i].rank = rank as u32;
        }
    }

    /// Phase 94 : suit un modèle juste chargé (résident au niveau 0) et garde sa copie CPU
    /// si le streaming est actif.
    fn track_model(&mut self, model: &ModelData, resident: bool) {
        let source = self.streaming_on.then(|| ModelSource {
            pyramids: model.images.iter().map(image_pyramid).collect(),
            data: model.clone(),
        });
        let side = model
            .images
            .iter()
            .map(|i| i.width().max(i.height()))
            .max()
            .unwrap_or(0);
        let tex = match &source {
            Some(src) => src.texture_bytes(),
            None => vec![model.images.iter().map(image_bytes).sum()],
        };
        let pinned = source.is_none();
        self.residency
            .add((mesh_bytes(model), tex, side), pinned, resident);
        self.sources.push(source);
    }

    /// Phase 94 : suit un modèle toujours résident (HLOD), sans copie CPU.
    fn track_pinned(&mut self, model: &ModelData) {
        let tex = vec![model.images.iter().map(image_bytes).sum()];
        self.residency.add((mesh_bytes(model), tex, 0), true, true);
        self.sources.push(None);
    }

    /// Phase 94 : note ce que l'image demande à chaque modèle (vus par la caméra, proches).
    fn note_model_needs(
        &mut self,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        (order, spheres, visible): (&[&ModelInstance], &[Sphere], &[u32]),
        focal: f32,
    ) {
        let st = &settings.streaming;
        let eye = frame.camera.position;
        let pixels = |s: &Sphere| {
            let d = (s.center.distance(eye) - s.radius).max(0.05);
            focal * s.radius.max(0.0) / d
        };
        for &i in visible {
            let (Some(instance), Some(sphere)) = (order.get(i as usize), spheres.get(i as usize))
            else {
                continue;
            };
            self.residency.need(
                instance.model.0,
                ModelNeed {
                    visible: true,
                    pixels: pixels(sphere),
                },
            );
        }
        // Proches mais hors champ : gardés ou préchargés (demi-tour, approche).
        let near = st.prefetch_m;
        if near > 0.0 {
            for (instance, sphere) in order.iter().zip(spheres) {
                if sphere.radius >= 0.0 && sphere.center.distance(eye) - sphere.radius < near {
                    self.residency.need(
                        instance.model.0,
                        ModelNeed {
                            visible: false,
                            pixels: pixels(sphere),
                        },
                    );
                }
            }
        }
    }

    /// Phase 94 : planifie et applique les envois et déchargements sous le budget ;
    /// streaming coupé : tout revient. Un modèle renvoyé après le tri a plus de maillages
    /// que d'entrées indirectes (phase 93) : celles qui manquent sont sautées au dessin.
    ///
    /// Image isolée (`continuous` faux) : pas d'image suivante pour affiner, donc tout ce qui
    /// tient dans le budget est envoyé tout de suite, en pleine résolution.
    fn apply_streaming(&mut self, gpu: &GpuContext, settings: &PostSettings, continuous: bool) {
        let st = &settings.streaming;
        let actions = if st.enabled {
            let budget = u64::from(st.budget_mb) * 1024 * 1024;
            let limits = ResidencyLimits {
                budget,
                upload_per_frame: if continuous {
                    (st.upload_mb * 1024.0 * 1024.0) as u64
                } else {
                    u64::MAX
                },
                keep_seconds: f64::from(st.keep_seconds),
            };
            let mut actions = self.residency.plan(self.clock, limits);
            if !continuous && self.residency.total_full_bytes() <= budget {
                actions = self.residency.restore_all();
            }
            actions
        } else if self.streaming_on {
            self.residency.restore_all()
        } else {
            Vec::new()
        };
        for action in actions {
            match self.apply_residency(gpu, action) {
                Ok(()) => self.residency.applied(action),
                Err(e) => eprintln!("[rendu] streaming du modèle impossible : {e}"),
            }
        }
    }

    /// Phase 94 : applique une action du planificateur sur le GPU.
    fn apply_residency(
        &mut self,
        gpu: &GpuContext,
        action: ResidencyAction,
    ) -> Result<(), RenderError> {
        match action {
            ResidencyAction::Evict { model } => {
                if let Some(m) = self.models.get_mut(model as usize) {
                    m.meshes.clear();
                    m.materials.clear();
                    m.textures.clear();
                }
                Ok(())
            }
            ResidencyAction::Load { model, level } => {
                let Some(Some(source)) = self.sources.get(model as usize) else {
                    return Ok(());
                };
                let images: Vec<&ImageData> = (0..source.data.images.len())
                    .filter_map(|i| source.image(i, level))
                    .collect();
                let (textures, materials) = self.upload_materials(gpu, &source.data, &images)?;
                let meshes = match self.models.get(model as usize) {
                    Some(m) if m.meshes.is_empty() => Some(self.upload_meshes(
                        gpu,
                        &source.data,
                        &m.morph_names,
                        materials.len(),
                    )?),
                    _ => None,
                };
                if let Some(m) = self.models.get_mut(model as usize) {
                    m.textures = textures;
                    m.materials = materials;
                    if let Some(meshes) = meshes {
                        m.meshes = meshes;
                    }
                }
                Ok(())
            }
        }
    }

    /// Charge un personnage de foule (phase 33) : `lods[0]` complet (équipements fusionnés
    /// par [`ModelData::merge_parts`]), puis jusqu'à 2 niveaux simplifiés (générés s'ils
    /// manquent). Les instances se passent dans [`Frame3d::crowd`].
    ///
    /// # Errors
    /// Voir [`CrowdRenderer::load_model`] (squelette absent ou différent entre niveaux…).
    pub fn load_crowd_model(
        &mut self,
        gpu: &GpuContext,
        name: &str,
        lods: &[ModelData],
    ) -> Result<CrowdModelId, RenderError> {
        let crowd = self.crowd.get_or_insert_with(|| {
            CrowdRenderer::new(gpu, &self.scene_layout, &self.shadow_layout)
        });
        crowd.load_model(gpu, name, lods)
    }

    /// Chemin foule (réglages, statistiques), s'il a été créé.
    #[must_use]
    pub fn crowd(&self) -> Option<&CrowdRenderer> {
        self.crowd.as_ref()
    }

    /// Chemin foule modifiable (réglages), s'il a été créé.
    pub fn crowd_mut(&mut self) -> Option<&mut CrowdRenderer> {
        self.crowd.as_mut()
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
    pub fn mesh_vertex_buffer(&mut self, id: ModelId, mesh: usize) -> Option<&wgpu::Buffer> {
        // Phase 94 : tampon écrit hors du moteur de rendu : le modèle n'est plus déchargé.
        self.residency.pin(id.0);
        Some(&self.models.get(id.0 as usize)?.meshes.get(mesh)?.vertices)
    }

    /// Remplace les sommets du maillage `mesh` du modèle `id` (même nombre de sommets).
    ///
    /// # Errors
    /// [`RenderError::Model`] si le modèle ou le maillage n'existe pas ou si le nombre de
    /// sommets diffère.
    pub fn update_mesh_vertices(
        &mut self,
        gpu: &GpuContext,
        id: ModelId,
        mesh: usize,
        vertices: &[Vertex3d],
    ) -> Result<(), RenderError> {
        let fail = |message: String| RenderError::Model {
            origin: format!("modèle {}", id.0),
            message,
        };
        // Phase 94 : sommets modifiés hors du moteur de rendu : plus de déchargement.
        self.residency.pin(id.0);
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

    /// Phase 72 : géométrie virtualisée (modèles découpés en clusters, LOD continu).
    #[must_use]
    pub fn maille(&self) -> &MailleRenderer {
        &self.maille
    }

    /// Géométrie virtualisée, modifiable (ajouter un modèle, changer ses occurrences…).
    pub fn maille_mut(&mut self) -> &mut MailleRenderer {
        &mut self.maille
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

    /// Enregistre dans `encoder` le dessin de `frame` vers `final_target` (taille
    /// `target_size`) : ombre, scène HDR, puis toute la chaîne de post-traitement de
    /// `frame.post`, et enfin le style de l'image (phase 23) s'il est actif.
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`] si une instance référence un modèle non chargé.
    pub fn draw(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        final_target: &wgpu::TextureView,
        target_size: (u32, u32),
        frame: &Frame3d<'_>,
    ) -> Result<(), RenderError> {
        self.check_models(frame.instances)?;
        self.check_shaders(frame.instances)?;
        let cpu_start = crate::clock::Instant::now();
        let mut cpu = CpuTimer::start();
        let mut early_submit_ms = 0.0;
        self.timer.begin_frame(&gpu.device);
        if let Some(occlusion) = self.occlusion.as_mut() {
            occlusion.poll(&gpu.device);
        }
        let mut settings = frame.post.sanitized();
        // Phase 24 : l'agrandissement (FSR 1 ou bilinéaire) fixe l'échelle de rendu.
        if frame.upscaling.is_active() {
            settings.render_scale = frame.upscaling.scale;
        }
        // Phase 94 : budget de temps. Mesure = temps GPU (deux images de retard) s'il y a
        // des horodatages : les paliers allègent surtout le GPU, une image limitée par le
        // CPU ne doit pas faire baisser la qualité pour rien. Sinon : temps entre deux images.
        let dt = if frame.dt.is_finite() {
            frame.dt.max(0.0)
        } else {
            0.0
        };
        self.clock += f64::from(dt);
        let measured = if self.profile.gpu_timing {
            self.profile.gpu_ms
        } else {
            dt * 1000.0
        };
        // Image isolée (capture MCP, rendu hors écran) : même numéro d'image à chaque fois,
        // sinon le bruit qui en dépend (ombres douces, Myriade, gigue) change d'une capture à
        // l'autre selon le nombre d'images rendues avant (~520 px d'écart en 480×270 sur RTX).
        if !frame.continuous {
            self.forget_history();
        }
        // Une capture montre les réglages demandés, sans la baisse de qualité automatique.
        let budget_level = if frame.continuous {
            self.budget.update(&settings.budget, measured, dt)
        } else {
            0
        };
        apply_level(&mut settings, budget_level);
        // Phase 97 : lot de commandes à part pour Lueur (et la TLAS), soumis dès qu'il est
        // prêt, avant le tri des vues. Seulement en images continues (une capture isolée
        // reste un seul lot, déterministe).
        self.early_submitted = false;
        let mut early = (settings.cadence.early_submit
            && settings.lueur.enabled
            && frame.continuous
            && !(frame.instances.is_empty() && self.maille.is_empty()))
        .then(|| {
            gpu.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("se_render.early"),
                })
        });
        self.timer
            .mark(early.as_mut().unwrap_or(&mut *encoder), "début");
        settings.msaa = self.post.msaa_for(settings.msaa);
        let msaa = settings.msaa;
        let out_size = (target_size.0.max(1), target_size.1.max(1));
        let fsr = frame.upscaling.is_active() && frame.upscaling.mode == UpscaleMode::Fsr1;
        // Phase 96 : l'upscaling temporel passe par la TAA, qui sort à la taille de l'écran.
        if frame.upscaling.is_active() && frame.upscaling.mode == UpscaleMode::Temporal {
            settings.anti_aliasing = AntiAliasing::Taa;
        }
        let scale = settings.render_scale;
        let size = (
            ((out_size.0 as f32 * scale).round() as u32).clamp(1, gpu.max_texture_size()),
            ((out_size.1 as f32 * scale).round() as u32).clamp(1, gpu.max_texture_size()),
        );
        // TAA à échelle réduite (sans FSR) = TAAU : historique et passes suivantes à la
        // taille de sortie.
        let temporal =
            settings.anti_aliasing == AntiAliasing::Taa && !fsr && size != out_size && scale < 1.0;
        self.post.ensure_targets(
            &gpu.device,
            TargetLayout {
                size,
                post_size: if temporal { out_size } else { size },
                msaa,
                bloom_levels: settings.bloom.levels,
                half_res: settings.half_res_effects,
            },
        );
        // Tout ce qui précède est du chargement ; la suite ne doit plus rien compiler.
        let first = self.prepared_msaa.is_none();
        if frame.continuous {
            self.prepare_pipelines(gpu, &settings);
        }
        self.ensure_samples(&gpu.device, msaa);
        self.loading_frame = first || !frame.continuous;
        // Style (phase 23) : appliqué après le post-traitement, sur l'image finale (LDR).
        let styled = frame.style.is_active();
        if styled
            && self
                .style_target
                .as_ref()
                .is_none_or(|t| t.size != out_size)
        {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("se_render.style_source"),
                size: wgpu::Extent3d {
                    width: out_size.0,
                    height: out_size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.style_target = Some(StyleTarget {
                size: out_size,
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            });
        }

        cpu.mark("cibles et réglages");
        // Instances triées : opaques puis transparentes, par shader, contour, modèle.
        // Phase 91 : une seule passe (en parallèle sur les grosses scènes) calcule la clé
        // compacte, la sphère et la boîte de chaque instance ; puis tri instable avec
        // l'indice : même ordre qu'un tri stable, bien plus rapide.
        // Phase 92 : les objets immobiles des carrés lointains cèdent la place à leur HLOD.
        let focal = out_size.1 as f32 * 0.5 / (frame.camera.fov_y * 0.5).tan().max(1e-4);
        let (kept, hlod_instances) = self.hlod_pass(gpu, frame, &settings, focal)?;
        let all: Vec<&ModelInstance> = match &kept {
            Some(kept) => kept
                .iter()
                .map(|&i| &frame.instances[i as usize])
                .chain(hlod_instances.iter())
                .collect(),
            None => frame.instances.iter().collect(),
        };
        cpu.mark("HLOD");
        self.rank_models();
        let models = &self.models;
        let prepared: Vec<Prepared> = par_map(all.len(), |index| {
            let i = all[index];
            let model = models.get(i.model.0 as usize);
            let key = pack_key(draw_key(i), model.map_or(u32::MAX, |m| m.rank));
            match model {
                Some(model) => {
                    let (sphere, aabb) = instance_bounds(i, model);
                    (key, sphere, aabb)
                }
                None => (key, Sphere::unknown(), None),
            }
        });
        let mut keyed: Vec<(u128, u32)> = prepared
            .iter()
            .enumerate()
            .map(|(index, p)| (p.0 | index as u128, index as u32))
            .collect();
        keyed.sort_unstable_by_key(|k| k.0);
        let order: Vec<&ModelInstance> = keyed
            .iter()
            .map(|&(_, index)| all[index as usize])
            .collect();
        let keys: Vec<u128> = keyed.iter().map(|k| k.0 >> 32).collect();
        let spheres: Vec<Sphere> = keyed
            .iter()
            .map(|&(_, index)| prepared[index as usize].1)
            .collect();
        // Phase 93 : en pause, l'occlusion reste active pour les captures isolées.
        if frame.continuous {
            self.occlusion_pause = self.occlusion_pause.saturating_sub(1);
        }
        let occlusion_on = settings.culling.enabled
            && settings.culling.occlusion
            && self.occlusion.is_some()
            && (self.occlusion_pause == 0 || !frame.continuous);
        let mut bounds: Option<(Vec3, Vec3)> = None;
        for (_, _, aabb) in &prepared {
            if let Some((a, b)) = *aabb {
                bounds = Some(bounds.map_or((a, b), |(lo, hi)| (lo.min(a), hi.max(b))));
            }
        }
        drop(prepared);
        cpu.mark("tri des instances et bornes");

        let aspect = out_size.0 as f32 / out_size.1 as f32;
        let light = &frame.light;
        let mut crowd_shadows = false;
        if let Some(crowd) = self.crowd.as_mut() {
            crowd.prepare(gpu, frame, aspect)?;
            crowd_shadows = crowd.casts_shadows();
            if let Some((lo, hi)) = crowd.bounds() {
                bounds = Some(bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
            }
        } else if !frame.crowd.is_empty() {
            return Err(RenderError::UnknownModel {
                requested: frame.crowd[0].model.0,
                existing: "aucun modèle de foule (Renderer3d::load_crowd_model)".to_owned(),
            });
        }
        // Phase 73 : les modèles Maille comptent pour le volume des ombres.
        if let Some((lo, hi)) = self.maille.bounds() {
            bounds = Some(bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
        }
        cpu.mark("foules");
        let empty = order.is_empty() && self.maille.is_empty();
        // Phase 70 : Lueur remplace les sondes de la phase 20 (qui restent le repli).
        let lueur_on = settings.lueur.enabled && !empty;
        if lueur_on {
            settings.gi.enabled = false;
        }
        let view = frame.camera.view();
        let proj = frame.camera.projection(aspect);
        // TAA : décalage sous-pixel de la projection, différent à chaque image.
        let taa = settings.anti_aliasing == AntiAliasing::Taa && frame.continuous;
        let jitter_px = if taa {
            let phases = if temporal {
                ((8.0 / (scale * scale)).ceil() as u32).clamp(8, 32)
            } else {
                8
            };
            taa_jitter(self.post.frame_index(), phases)
        } else {
            [0.0, 0.0]
        };
        let jitter_ndc = Mat4::from_translation(Vec3::new(
            jitter_px[0] * 2.0 / size.0 as f32,
            -jitter_px[1] * 2.0 / size.1 as f32,
            0.0,
        ));

        // Phase 20 : cascades, lumières ponctuelles, sondes de GI et de réflexion.
        let mut plan = self.plan_lighting(
            gpu,
            frame,
            &settings,
            (aspect, bounds, empty && !crowd_shadows),
        );
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        // Phase 24 : TLAS de la scène pour les ombres ray tracées (et Lueur en RT matériel).
        self.rt_used = false;
        let sun_shadows = plan.uniform.sun_dir[3] > 0.5;
        // Les rayons ne voient pas les objets animés : leurs cartes d'ombre complètent.
        if sun_shadows
            && self.sun_shadows.layers > plan.cascade_count
            && (crowd_shadows
                || order.iter().any(|i| {
                    i.morph_weights.is_some()
                        || self
                            .models
                            .get(i.model.0 as usize)
                            .is_some_and(|m| m.skeleton.is_some())
                }))
        {
            plan.uniform.sun_dir[3] = 2.0;
        }
        // Phase 104 : ray tracing complet (réglage `ray_tracing`, préréglages haut / ultra).
        let rts = settings.ray_tracing;
        let rt_shadows = (frame.ray_traced_shadows || rts.wants_shadows()) && sun_shadows;
        let rt_path = rts.wants_path_tracing() && !empty && self.rt.is_some();
        let rt_hybrid = rts.wants_hybrid() && !empty && self.rt.is_some();
        let lueur_hw = lueur_on && self.lueur.wants_hardware(&settings.lueur);
        // Phase 91 : pour Lueur seule, la TLAS ne garde que les objets à portée de ses
        // volumes (les ombres RT, les reflets, l'AO et le path tracing gardent toute la scène).
        let reach = (lueur_hw && !rt_shadows && !rt_hybrid && !rt_path).then(|| {
            LueurLayout::around(
                frame.shared_camera().position,
                settings.lueur.voxel_size,
                settings.lueur.cascades,
            )
            .reach()
        });
        // Phase 73 : arbres et modèles Maille proches, vus par Lueur et par les rayons.
        let rays = rt_shadows || rt_hybrid || rt_path;
        if lueur_on || rays {
            let eye = frame.camera.position;
            let lueur_radius = if lueur_on {
                let (lo, hi) =
                    LueurLayout::around(eye, settings.lueur.voxel_size, settings.lueur.cascades)
                        .reach();
                (eye - lo).max(hi - eye).max_element()
            } else {
                0.0
            };
            let radius = if rays {
                lueur_radius.max(MAILLE_RAY_DISTANCE)
            } else {
                lueur_radius
            };
            self.sync_maille_proxies(gpu);
            self.maille.update_near(eye, radius);
        }
        let tlas_built = (rt_shadows || lueur_hw || rt_hybrid || rt_path)
            && self
                .build_tlas(
                    gpu,
                    early.as_mut().unwrap_or(&mut *encoder),
                    &order,
                    &spheres,
                    reach,
                    // Le path tracing dessine la scène avec ces rayons : rien n'y manque.
                    !rt_path,
                )
                .is_some();
        if rt_shadows && let Some(rt) = self.rt.as_ref() {
            let cone = if rts.enabled {
                (rts.shadow_softness.to_radians() * 0.5).tan()
            } else {
                0.0
            };
            let samples = if rts.enabled && cone > 0.0 {
                // Image isolée (capture) : pas d'images suivantes pour lisser la pénombre.
                if frame.continuous {
                    rts.shadow_samples
                } else {
                    rts.shadow_samples.max(STILL_SHADOW_RAYS)
                }
            } else {
                1
            };
            gpu.queue.write_buffer(
                &rt.shadow_params,
                0,
                bytemuck::cast_slice(&[cone, samples as f32, self.post.frame_index() as f32, 0.0]),
            );
        }
        // Phase 70 : Lueur (champ de la scène, cache monde, cache de radiance).
        // Phase 84 : le second œil garde le résultat du premier.
        if lueur_on && frame.stereo.is_some_and(|s| s.second) {
            // Rien à recalculer.
        } else if lueur_on {
            let lueur_light = LueurLight {
                sun_dir: light.direction,
                sun_color: light.color * light.intensity.max(0.0),
                sun_on: light.intensity > 0.0,
                // Ciel physique : lumière qu'il apporte vraiment (l'horizon affiché est dix
                // fois trop clair pour éclairer la scène). 0,883 : moyenne du dégradé de
                // `lueur_sky`.
                sky: frame.sky.map_or(
                    Vec3::new(
                        plan.uniform.sky[0],
                        plan.uniform.sky[1],
                        plan.uniform.sky[2],
                    ),
                    |s| s.diffuse_light() / 0.883,
                ),
                points: frame
                    .point_lights
                    .iter()
                    .filter(|p| p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite())
                    .take(MAX_POINT_LIGHTS)
                    .map(|p| (p.position, p.range, p.color * p.intensity))
                    .collect(),
            };
            let tlas = if lueur_hw && tlas_built {
                self.rt.as_ref().and_then(|rt| rt.tracer.tlas())
            } else {
                None
            };
            if self.lueur.prepare(
                gpu,
                early.as_mut().unwrap_or(&mut *encoder),
                &settings.lueur,
                frame.shared_camera().position,
                &lueur_light,
                (&order, &spheres),
                self.maille.near(),
                (frame.dt, frame.continuous, settings.cadence.spread_lueur),
                tlas,
            ) {
                self.groups_dirty = true;
            }
        } else {
            let reason = if settings.lueur.enabled {
                "scène vide"
            } else {
                "désactivé (réglage « lueur » ; repli : sondes « gi » de la phase 20)"
            };
            self.lueur.disable(&gpu.queue, reason);
        }
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        // Phase 71 : Myriade (grappes de lumières, ombres par rayon).
        self.prepare_myriade(
            gpu,
            frame,
            &settings,
            (view, proj, size),
            (&plan.shadow_mapped, !empty, taa),
        );
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        // Phase 97 : soumission anticipée. Le GPU calcule la TLAS et Lueur pendant que le
        // CPU trie les vues et enregistre la scène (wgpu n'a qu'une file : c'est la forme
        // portable du calcul asynchrone). Les écritures de tampons faites ensuite partent
        // avec le lot principal, soumis après celui-ci.
        if let Some(mut early) = early.take() {
            self.timer.mark(&mut early, "Lueur (GI dynamique)");
            cpu.mark("Lueur et TLAS");
            gpu.queue.submit(std::iter::once(early.finish()));
            early_submit_ms = cpu.mark(EARLY_SUBMIT_STAGE);
            self.early_submitted = true;
            self.timer.mark(encoder, EARLY_WAIT_PASS);
        } else {
            self.timer.mark(encoder, "Lueur (GI dynamique)");
            cpu.mark("Lueur et TLAS");
        }
        let main_view_proj = jitter_ndc * proj * view;
        let main_view = SceneUniform {
            view_proj: main_view_proj.to_cols_array_2d(),
            light_view_proj: plan.last_cascade.to_cols_array_2d(),
            // w : 0 pour la caméra principale, 1 pendant la capture d'une sonde.
            camera_pos: frame.camera.position.extend(0.0).to_array(),
            light_dir: plan.uniform.sun_dir,
            light_color: (light.color * light.intensity.max(0.0))
                .extend(1.0)
                .to_array(),
            ambient: light.ambient.extend(1.0).to_array(),
            shadow: [
                1.0 / self.sun_shadows.size as f32,
                frame.sky.map_or(0.0, |s| s.snow_cover),
                frame.time,
                0.0,
            ],
        };
        let capture_view = |view_proj: Mat4, position: Vec3| SceneUniform {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: position.extend(1.0).to_array(),
            ..main_view
        };
        let mut views = vec![(MAIN_VIEW, main_view)];
        if let Some(grid) = &self.gi_grid {
            for &probe in &plan.gi_probes {
                let position = grid.position(probe);
                let faces = lighting::cube_faces(position, 0.05, 200.0);
                for (face, vp) in faces.iter().enumerate() {
                    views.push((
                        gi_view_slot(probe, face as u32),
                        capture_view(*vp, position),
                    ));
                }
            }
        }
        if let Some(position) = self.env_position {
            let faces = lighting::cube_faces(position, 0.05, 500.0);
            for &face in &plan.env_faces {
                views.push((
                    ENV_VIEW_BASE + face as u32,
                    capture_view(faces[face], position),
                ));
            }
        }
        views.sort_by_key(|(slot, _)| *slot);
        write_slots(&gpu.queue, &self.shadow_buffer, &plan.shadow_views);

        cpu.mark("plan d'éclairage et vues");
        // Phase 91 — Tamis : instances utiles à chaque vue, puis tampon d'instances.
        // Seuil de taille en pixels de l'image de sortie (indépendant de l'échelle de rendu).
        let cull_views = self.cull_views(frame, &settings, &plan, &views, (proj * view, focal));
        let culled = self.upload_instances(
            gpu,
            frame,
            (&order, &keys, &spheres),
            (&settings, &plan, crowd_shadows),
            (&cull_views, occlusion_on.then_some(focal)),
        );
        // Phase 94 : modèles en mémoire vidéo sous budget (avant les passes de dessin).
        if settings.streaming.enabled {
            self.note_model_needs(frame, &settings, (&order, &spheres, &culled.visible), focal);
        }
        self.apply_streaming(gpu, &settings, frame.continuous);
        self.streaming_on = settings.streaming.enabled;
        self.stream_budget = u64::from(settings.streaming.budget_mb) * 1024 * 1024;
        self.profile.streaming = if self.streaming_on {
            self.residency.stats()
        } else {
            StreamingStats::default()
        };
        self.profile.budget = self.budget.stats(&settings.budget);
        self.fill_occlusion_profile();
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        // Phase 95 : une carte gardée se lit avec la matrice qui l'a dessinée.
        Self::apply_reused_shadows(&mut plan, &culled.reused, &mut views);
        write_slots(&gpu.queue, &self.view_buffer, &views);
        gpu.queue
            .write_buffer(&self.lights_buffer, 0, bytemuck::bytes_of(&plan.uniform));
        self.timer.mark(encoder, "préparation (CPU → GPU)");
        cpu.mark("tri par vue, poses et envoi des instances");

        // Maille d'abord : ses clusters retenus pour la caméra projettent aussi leur ombre.
        let foliage = frame.sky.as_ref().map(FoliageParams::from);
        self.maille.prepare(
            gpu,
            encoder,
            &MailleView {
                camera: &frame.camera,
                size,
                light: &frame.light,
                wind: foliage.map_or((glam::Vec2::ZERO, frame.time), |f| (f.wind, f.time)),
            },
        );
        self.timer
            .mark(encoder, "Maille (parcours et rastérisation logicielle)");
        self.shadow_passes(encoder, &culled, &plan, crowd_shadows);
        self.timer.mark(encoder, "ombres");
        self.gi_passes(gpu, encoder, frame, &culled, &plan);
        self.timer.mark(encoder, "sondes GI");
        self.env_passes(gpu, encoder, frame, &culled, &plan);
        self.timer.mark(encoder, "sonde de reflets");
        cpu.mark("ombres et sondes (enregistrement)");

        let rt_group = if rt_shadows && tlas_built {
            self.rt_scene_group(gpu)
        } else {
            None
        };
        self.rt_used = rt_group.is_some();
        self.massive.prepare(
            gpu,
            encoder,
            (&frame.camera, aspect),
            &frame.light,
            foliage,
            frame.continuous,
        );
        if let Some(sky) = &frame.sky {
            self.nature.ensure_samples(&gpu.device, msaa);
            self.nature
                .prepare(gpu, sky, &frame.camera, aspect, frame.water, frame.grass);
        }
        self.effects.set_far_update(settings.budget.far_update_m);
        self.effects.prepare(
            gpu,
            encoder,
            (&frame.camera, aspect, size),
            frame.time,
            frame.particles,
            frame.decals,
        );

        if fsr {
            self.upscaler.scene_target(gpu, size);
        }
        self.timer
            .mark(encoder, "préparation (massif, nature, effets)");
        cpu.mark("massif, nature, effets");
        // Phase 93 : pré-passe des occulteurs, pyramide Hi-Z, tri sur le GPU.
        if culled.occlusion.is_some() {
            self.record_occlusion(gpu, encoder, &culled, main_view_proj, (size, msaa));
            self.timer.mark(encoder, "pré-passe et occlusion (Hi-Z)");
        }
        let has_glass = culled.main.iter().any(|g| g.transparent);
        let late = self.effects.has_late_work() || has_glass;
        self.draw_scene(
            encoder,
            frame,
            (&culled.main, culled.occlusion.as_ref()),
            order.is_empty(),
            (msaa, late),
            rt_group.as_ref(),
        );
        self.timer.mark(encoder, "scène (opaques, ciel, foules)");
        // Passe tardive : décals (profondeur lue), verre et particules (profondeur testée).
        // Maille relit aussi la profondeur (pyramide pour l'image suivante).
        let depth_copied = late || (msaa > 1 && !self.maille.is_empty());
        if depth_copied {
            self.post.copy_depth(&gpu.device, encoder);
        }
        // Phase 75 : le verre passe par Vitrail (transparence sans tri) entre les décals et
        // les particules.
        if late {
            if has_glass {
                let transparent = culled.main.iter().filter(|g| g.transparent).count() as u32;
                if let Some(depth) = self.post.scene_views().map(|(d, _)| d) {
                    self.vitrail.prepare(
                        gpu,
                        encoder,
                        size,
                        &settings.transparency,
                        depth,
                        transparent,
                    );
                }
                self.draw_late(gpu, encoder, LatePart::Decals, msaa);
                if let Some((mut pass, group)) = self.vitrail.begin_accumulate(encoder) {
                    pass.set_bind_group(2, group, &[]);
                    let groups = (culled.main.as_slice(), None);
                    self.draw_groups(&mut pass, groups, true, rt_group.as_ref(), msaa);
                }
                self.draw_late(gpu, encoder, LatePart::Rest, msaa);
            } else {
                self.draw_late(gpu, encoder, LatePart::All, msaa);
            }
            self.timer
                .mark(encoder, "passe tardive (verre, décals, particules)");
        }
        if frame.stereo.is_some() {
            // L'image suivante est celle de l'autre œil : une pyramide faite ici y cacherait
            // des objets visibles de lui seul.
            self.maille.invalidate_hzb();
        } else if let Some(targets) = self.post.targets.as_ref() {
            self.maille.build_hzb(
                &gpu.device,
                encoder,
                (targets.post_depth(), targets.msaa > 1, size),
            );
        }
        // Brouillard et pluie relisent la profondeur de la scène (copiée en R32Float si MSAA).
        if frame.sky.is_some() {
            if !depth_copied {
                self.post.copy_depth(&gpu.device, encoder);
            }
            if let Some((depth, hdr)) = self.post.scene_views() {
                self.nature.draw_post(gpu, encoder, hdr, depth);
            }
            self.timer.mark(encoder, "brouillard et pluie");
        }

        // Phase 104 : reflets / AO ray tracés depuis le G-buffer, ou image path tracée.
        let rt_frame = RtFrame {
            view_proj: jitter_ndc * proj * view,
            camera: frame.camera.position,
            sun_dir: light.direction,
            sun_color: light.color * light.intensity.max(0.0),
            sun_on: light.intensity > 0.0,
            sky: [0.35, 0.55, 0.9, (light.ambient.length() * 2.0).max(0.3)],
            reset: !frame.continuous,
        };
        let (hybrid_out, path_done) = if tlas_built && (rt_hybrid || rt_path) {
            if !late && frame.sky.is_none() {
                self.post.copy_depth(&gpu.device, encoder);
            }
            // Phase 149 : le path tracing lit la scène entière (matériaux, textures, lampes).
            self.reference_error = None;
            if rt_path
                && let Err(e) =
                    self.prepare_reference(gpu, encoder, frame, &order, rts.shadow_softness)
            {
                self.reference_error = Some(e);
            }
            let path = rt_path && self.reference_error.is_none();
            self.run_ray_traced(gpu, encoder, &rts, &rt_frame, (rt_hybrid, path), frame)
        } else {
            if let Some(rt) = self.rt.as_mut() {
                rt.hybrid.idle();
            }
            (None, false)
        };
        self.rt_stats = self.ray_tracing_report(
            gpu,
            &settings,
            (rt_shadows && self.rt_used, hybrid_out.as_ref(), path_done),
            sun_shadows,
        );
        self.post.set_ray_traced(hybrid_out, path_done);

        let post_frame = PostFrame {
            view,
            proj,
            dt: frame.dt,
            time: frame.time,
            reset: !frame.continuous,
            jitter_uv: [jitter_px[0] / size.0 as f32, jitter_px[1] / size.1 as f32],
            light_dir: light.direction,
            contact_shadows: (settings.contact_shadows.enabled
                && light.intensity > 0.0
                && light.direction.y < 0.0)
                .then_some((
                    settings.contact_shadows.length,
                    settings.contact_shadows.intensity,
                )),
            gi_strength: if lueur_on {
                settings.lueur.intensity
            } else if plan.gi_on {
                settings.gi.intensity
            } else {
                0.0
            },
            // Fond transparent (`clear_color` d'alpha < 1, sans ciel) : l'alpha est gardé.
            keep_alpha: frame.clear_color[3] < 1.0 && frame.sky.is_none(),
        };
        // Sortie du style (image finale avant style) ; avec FSR 1, le post-traitement
        // s'arrête à la taille de rendu et l'agrandissement écrit vers cette sortie.
        let styled_out = match (&self.style_target, styled) {
            (Some(t), true) => &t.view,
            _ => final_target,
        };
        match (fsr, self.upscaler.scene_view()) {
            (true, Some(scene)) => {
                self.post.run(
                    gpu,
                    encoder,
                    scene,
                    size,
                    &settings,
                    &post_frame,
                    Some(&mut self.timer),
                );
                self.upscaler
                    .upscale(gpu, encoder, styled_out, (size, out_size), &frame.upscaling);
            }
            _ => self.post.run(
                gpu,
                encoder,
                styled_out,
                out_size,
                &settings,
                &post_frame,
                Some(&mut self.timer),
            ),
        }
        if let (Some(source), true) = (&self.style_target, styled)
            && let Some((depth, _)) = self.post.scene_views()
        {
            self.effects.apply_style(
                gpu,
                encoder,
                (&source.view, depth),
                final_target,
                out_size,
                &frame.camera,
                &frame.style,
            );
        }
        self.timer.mark(encoder, "agrandissement FSR et style");
        self.timer.end_frame(encoder);
        cpu.mark("scène et post-traitement (enregistrement)");
        self.profile.cpu_stages = cpu.stages;
        self.profile.cpu_ms = cpu_start.elapsed().as_secs_f32() * 1000.0;
        self.profile.submit_ms = early_submit_ms;
        let (created, ms) = super::pipelines::take();
        if created > 0 && !self.loading_frame {
            self.pipeline_stutters += 1;
        }
        self.profile.pipelines_created = created;
        self.profile.pipelines_ms = ms;
        self.profile.pipeline_stutters = self.pipeline_stutters;
        self.profile.gpu_timing = self.timer.available();
        self.profile.passes.clone_from(&self.timer.last);
        self.profile.gpu_ms = busy_gpu_ms(&self.timer.last, self.timer.last_total);
        self.profile.early_submit = self.early_submitted;
        self.profile.lueur_cascades_updated = self.lueur.stats().cascades_updated;
        self.profile.far_particles_skipped = self.effects.far_skipped();
        Ok(())
    }

    /// Phase 105 : une image isolée (capture) ne garde rien des images précédentes. Deux
    /// captures de la même scène sont identiques, quoi qu'on ait rendu entre les deux.
    fn forget_history(&mut self) {
        // Le bruit (ombres douces, Myriade, gigue, rayons) dépend du numéro d'image.
        self.post.reset_frame_index();
        self.lueur.forget();
        self.maille.invalidate_hzb();
        self.shadow_cache.clear();
        self.cascade_anchors = CascadeAnchors::default();
        self.point_slots = [None; MAX_SHADOWED_POINT_LIGHTS];
        self.gi_grid = None;
        self.env_position = None;
        if let Some(rt) = self.rt.as_mut() {
            rt.hybrid.forget();
        }
        if let Some(crowd) = self.crowd.as_mut() {
            crowd.forget_levels();
        }
    }

    /// Phase 71 : range les lumières dans les grappes de la caméra et envoie le tout au GPU.
    fn prepare_myriade(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        (view, proj, size): (Mat4, Mat4, (u32, u32)),
        (shadow_mapped, has_scene, taa): (&[usize], bool, bool),
    ) {
        let m = &settings.myriade;
        let valid: Vec<(usize, &PointLight)> = frame
            .point_lights
            .iter()
            .enumerate()
            .filter(|(_, p)| p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite())
            .collect();
        let active = m.enabled && has_scene;
        let ray_field = self.lueur.stats().active;
        let rays = if ray_field { m.shadow_rays } else { 0 };
        let mut lights: Vec<ClusterLight> = valid
            .iter()
            .copied()
            .filter(|(i, _)| !shadow_mapped.contains(i))
            .map(|(_, p)| ClusterLight {
                position: p.position,
                range: p.range,
                color: p.color * p.intensity,
                ray_shadows: p.shadows,
            })
            .collect();
        let camera = frame.camera.position;
        lights
            .sort_by(|a, b| myriade::priority(b, camera).total_cmp(&myriade::priority(a, camera)));
        lights.truncate(myriade::MAX_MYRIADE_LIGHTS);
        let near = frame.camera.near.max(1e-4);
        let far = frame.camera.far.max(near * 2.0);
        let clusters = if active {
            myriade::build_clusters(view, proj, near, far, &lights)
        } else {
            myriade::Clusters::default()
        };
        let stochastic = m.stochastic && taa;
        let flags = u32::from(active)
            | (u32::from(stochastic) << 1)
            | (u32::from(rays > 0) << 2)
            | (u32::from(!m.half_res) << 3)
            | (u32::from(std::env::var("SE_MYRIADE_DEBUG").as_deref() == Ok("1")) << 4);
        let params = MyriadeParams {
            grid: [
                myriade::CLUSTER_X,
                myriade::CLUSTER_Y,
                myriade::CLUSTER_Z,
                flags,
            ],
            screen: [
                size.0 as f32,
                size.1 as f32,
                near,
                myriade::CLUSTER_Z as f32 / (far / near).ln(),
            ],
            shadow: [
                rays,
                m.ray_steps,
                self.post.frame_index(),
                lights.len() as u32,
            ],
        };
        self.myriade.upload(&gpu.queue, &params, &lights, &clusters);
        self.myriade_stats = MyriadeStats {
            active,
            lights: valid.len() as u32,
            clustered: if active { lights.len() as u32 } else { 0 },
            visible: clusters.visible,
            shadow_mapped: shadow_mapped.len() as u32,
            ray_shadowed: if active && rays > 0 {
                lights.iter().filter(|l| l.ray_shadows).count() as u32
            } else {
                0
            },
            shadow_rays: if active { rays } else { 0 },
            stochastic: active && stochastic && rays > 0,
            half_res: active && rays > 0 && m.half_res,
            ray_field,
            clusters_used: clusters.used,
            max_per_cluster: clusters.max_per_cluster,
            dropped: clusters.dropped,
        };
    }

    /// Prépare l'éclairage de l'image : cascades, lumières ponctuelles, textures d'ombre,
    /// sondes à mettre à jour, uniforme des lumières.
    fn plan_lighting(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        (aspect, bounds, empty): (f32, Option<(Vec3, Vec3)>, bool),
    ) -> LightingPlan {
        let device = &gpu.device;
        let light = &frame.light;
        let sh = &settings.shadows;
        let (min, max) = bounds.unwrap_or((Vec3::splat(-5.0), Vec3::splat(5.0)));
        let center = (min + max) * 0.5;
        let radius = ((max - min).length() * 0.5).max(1.0);
        let sun_dir = light.direction.normalize_or(Vec3::NEG_Y);

        // Soleil : cascades.
        let sun_on = sh.enabled && light.shadows && !empty && light.intensity > 0.0;
        // Phase 95 : cascades stabilisées (agrandies de 20 %, centre gardé tant que la vue
        // y tient) pour que leur carte puisse rester en cache ; les lointaines peuvent en
        // plus attendre quelques images (`far_cascade_interval`).
        let far_from = match sh.cascades {
            0 | 1 => MAX_CASCADES,
            2 => 1,
            _ => 2,
        };
        if sh.cache {
            // Seule la première cascade suit la caméra au texel près : les autres sont
            // stabilisées (une caméra qui marche ne redessine que la plus proche).
            self.cascade_anchors.from = far_from.min(1);
            self.cascade_anchors.margin = 1.2;
        } else {
            self.cascade_anchors = CascadeAnchors::default();
        }
        let cascades = if sun_on {
            lighting::cascades_anchored(
                frame.shared_camera(),
                aspect,
                sun_dir,
                (sh.distance, sh.cascades as usize, sh.resolution),
                radius,
                &mut self.cascade_anchors,
            )
        } else {
            Vec::new()
        };
        let ray_traced =
            self.rt.is_some() && (frame.ray_traced_shadows || settings.ray_tracing.wants_shadows());
        self.sun_cascades = if sun_on { sh.cascades } else { 1 };
        let sun_size = if sun_on {
            (sh.resolution, sh.cascades * if ray_traced { 2 } else { 1 })
        } else {
            (1, 1)
        };
        if (self.sun_shadows.size, self.sun_shadows.layers) != sun_size {
            self.sun_shadows =
                DepthArray::new(device, "se_render.sun_shadows", sun_size.0, sun_size.1);
            self.groups_dirty = true;
            self.shadow_cache.clear();
        }

        // Lumières ponctuelles : les premières avec `shadows` reçoivent une cubemap d'ombre.
        // Phase 71 : avec Myriade et beaucoup de lumières, les plus importantes vues de la
        // caméra d'abord (cartes d'ombre pour les proches, rayons pour les autres).
        let mut valid: Vec<(usize, &PointLight)> = frame
            .point_lights
            .iter()
            .enumerate()
            .filter(|(_, p)| p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite())
            .collect();
        if settings.myriade.enabled && valid.len() > MAX_POINT_LIGHTS {
            let camera = frame.camera.position;
            let key = |p: &PointLight| {
                myriade::priority(
                    &ClusterLight {
                        position: p.position,
                        range: p.range,
                        color: p.color * p.intensity,
                        ray_shadows: p.shadows,
                    },
                    camera,
                )
            };
            valid.sort_by(|a, b| key(b.1).total_cmp(&key(a.1)));
        }
        let points: Vec<(usize, &PointLight)> = valid.into_iter().take(MAX_POINT_LIGHTS).collect();
        let max_maps = if settings.myriade.enabled {
            (settings.myriade.shadow_maps as usize).min(MAX_SHADOWED_POINT_LIGHTS)
        } else {
            4
        };
        let point_shadows_on = sh.enabled && sh.point_shadows && !empty;
        // Phase 95 : les lumières ombrées sont choisies par importance (les plus proches
        // de la caméra, parmi celles qui touchent le champ), et gardent leur emplacement.
        let shadowed = if point_shadows_on {
            let camera_frustum =
                Frustum::from_view_proj(frame.camera.projection(aspect) * frame.camera.view());
            select_shadowed_lights(
                &points,
                (frame.camera.position, &camera_frustum),
                max_maps,
                &mut self.point_slots,
            )
        } else {
            self.point_slots = [None; MAX_SHADOWED_POINT_LIGHTS];
            Vec::new()
        };
        let shadow_mapped: Vec<usize> = shadowed.iter().map(|&(i, _)| points[i].0).collect();
        let mut raw_points = [PointLightRaw::default(); MAX_POINT_LIGHTS];
        for (i, (_, p)) in points.iter().enumerate() {
            let slot = shadowed
                .iter()
                .position(|&(index, _)| index == i)
                .map_or(-1.0, |slot| slot as f32);
            raw_points[i] = PointLightRaw {
                pos_range: p.position.extend(p.range).to_array(),
                color_shadow: (p.color * p.intensity).extend(slot).to_array(),
            };
        }
        let point_size = if shadowed.is_empty() {
            (1, 6)
        } else {
            (sh.point_resolution, shadowed.len() as u32 * 6)
        };
        if (self.point_shadows.size, self.point_shadows.layers) != point_size {
            self.point_shadows = DepthArray::new(
                device,
                "se_render.point_shadows",
                point_size.0,
                point_size.1,
            );
            self.groups_dirty = true;
            self.shadow_cache.clear();
        }
        let mut point_vp = [[[0.0; 4]; 4]; MAX_SHADOWED_POINT_LIGHTS * 6];
        let mut shadow_views: Vec<(u32, [[f32; 4]; 4])> = cascades
            .iter()
            .enumerate()
            .map(|(i, c)| (i as u32, c.view_proj.to_cols_array_2d()))
            .collect();
        let mut point_passes = Vec::new();
        let mut point_info = Vec::with_capacity(shadowed.len());
        for (slot, &(index, priority)) in shadowed.iter().enumerate() {
            let p = points[index].1;
            point_info.push((p.position, p.range, priority));
            for (face, vp) in lighting::point_faces(p.position, p.range)
                .iter()
                .enumerate()
            {
                let cols = vp.to_cols_array_2d();
                point_vp[slot * 6 + face] = cols;
                shadow_views.push((point_shadow_slot(slot, face), cols));
                point_passes.push(((slot * 6 + face) as u32, point_shadow_slot(slot, face)));
            }
        }

        // GI par sondes : grille ajustée à la scène, mise à jour progressive.
        let gi_on = settings.gi.enabled && !empty;
        let mut gi_probes = Vec::new();
        let mut gi_blend = 0.0;
        let mut gi_reset = false;
        if gi_on {
            let grid = ProbeGrid::fit(min, max, settings.gi.probe_spacing);
            let changed = grid_changed(self.gi_grid.as_ref(), &grid);
            if changed {
                self.gi_grid = Some(grid);
                self.gi_cursor = 0;
            }
            let count = self.gi_grid.map_or(0, |g| g.len());
            if changed || !frame.continuous {
                gi_probes = (0..count).collect();
                gi_reset = true;
            } else {
                let n = settings.gi.probes_per_frame.clamp(1, count.max(1));
                gi_probes = (0..n).map(|i| (self.gi_cursor + i) % count).collect();
                gi_probes.sort_unstable();
                gi_probes.dedup();
                self.gi_cursor = (self.gi_cursor + n) % count;
                gi_blend = settings.gi.hysteresis;
            }
            if self.gi_capture.is_none() {
                self.gi_capture = Some(GiCapture::new(device));
            }
        } else {
            self.gi_grid = None;
        }

        // Sonde de réflexion.
        let reflections_on = settings.reflections.enabled && !empty;
        let mut env_faces = Vec::new();
        if reflections_on {
            let size = settings.reflections.resolution.clamp(8, 1024);
            if self.env.as_ref().is_none_or(|e| e.size != size) {
                self.env = Some(EnvCube::new(device, size));
                self.groups_dirty = true;
            }
            let position = frame
                .reflection_probe
                .map_or(Vec3::new(center.x, min.y + 1.5, center.z), |p| p.position);
            let moved = self
                .env_position
                .is_none_or(|old| old.distance(position) > 0.25);
            if moved {
                self.env_position = Some(position);
            }
            let all_captured = self
                .env
                .as_ref()
                .is_some_and(|e| e.captured.iter().all(|c| *c));
            if moved || !frame.continuous || !all_captured {
                env_faces = (0..6).collect();
            } else {
                env_faces = vec![self.env_cursor];
                self.env_cursor = (self.env_cursor + 1) % 6;
            }
        } else if self.env.is_some() {
            self.env = None;
            self.env_position = None;
            self.groups_dirty = true;
        }

        // Repère du choix des cascades : la caméra qui les a placées.
        let shared = frame.shared_camera();
        let forward = (shared.target - shared.position).normalize_or(Vec3::NEG_Z);
        let mut cascade_vp = [[[0.0; 4]; 4]; MAX_CASCADES];
        let mut cascade_far = [0.0; 4];
        let mut cascade_texel = [0.0; 4];
        for (i, c) in cascades.iter().enumerate() {
            cascade_vp[i] = c.view_proj.to_cols_array_2d();
            cascade_far[i] = c.far;
            cascade_texel[i] = c.texel;
        }
        let grid = self.gi_grid.filter(|_| gi_on);
        // Couleur du ciel (reflets sans sonde) : brouillard du ciel physique, sinon le fond.
        let [r, g, b] = frame.sky.map_or(
            [
                frame.clear_color[0] as f32,
                frame.clear_color[1] as f32,
                frame.clear_color[2] as f32,
            ],
            |s| s.fog_color().to_array(),
        );
        let uniform = LightsUniform {
            sun_dir: sun_dir.extend(f32::from(u8::from(sun_on))).to_array(),
            sun_color: (light.color * light.intensity.max(0.0))
                .extend(1.0)
                .to_array(),
            ambient: light
                .ambient
                .extend(f32::from(u8::from(grid.is_some())))
                .to_array(),
            sky: [
                r,
                g,
                b,
                if reflections_on {
                    settings.reflections.intensity
                } else {
                    0.0
                },
            ],
            main_cam_pos: shared.position.extend(cascades.len() as f32).to_array(),
            main_cam_fwd: forward
                .extend(if sh.filter == ShadowFilter::Pcss {
                    1.0
                } else {
                    0.0
                })
                .to_array(),
            cascade_vp,
            cascade_far,
            cascade_texel,
            shadow: [
                1.0 / self.sun_shadows.size as f32,
                sh.softness,
                points.len() as f32,
                1.0 / self.point_shadows.size as f32,
            ],
            points: raw_points,
            point_vp,
            gi_origin: grid
                .map_or(Vec3::ZERO, |g| g.origin)
                .extend(settings.gi.intensity)
                .to_array(),
            gi_spacing: grid.map_or(Vec3::ONE, |g| g.spacing).extend(0.0).to_array(),
            gi_counts: {
                let [x, y, z] = grid.map_or([1, 1, 1], |g| g.counts);
                [x as f32, y as f32, z as f32, 0.0]
            },
            probe: self
                .env_position
                .unwrap_or(Vec3::ZERO)
                .extend(self.env.as_ref().map_or(0.0, |e| (e.mips - 1) as f32))
                .to_array(),
            brdf_table: super::brdf::table_rows(),
        };
        LightingPlan {
            uniform,
            shadow_views,
            cascade_count: cascades.len() as u32,
            last_cascade: cascades.last().map_or(Mat4::IDENTITY, |c| c.view_proj),
            point_passes,
            cascade_info: cascades.iter().map(|c| (c.center, c.radius)).collect(),
            far_from,
            point_info,
            gi_on: grid.is_some(),
            gi_probes,
            gi_blend,
            gi_reset,
            env_faces,
            shadow_mapped,
        }
    }

    /// Phase 91 — Tamis : vues de l'image (caméra, cascades, faces des lumières et des
    /// sondes) avec leur pyramide et leur seuil de taille.
    fn cull_views(
        &self,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        plan: &LightingPlan,
        views: &[(u32, SceneUniform)],
        (main_vp, focal): (Mat4, f32),
    ) -> Vec<CullView> {
        let c = &settings.culling;
        let lod_on = c.enabled && c.lod_error_px > 0.0;
        let coarse = c.lod_error_px * c.shadow_lod_scale;
        let mut out = vec![CullView {
            kind: ViewKind::Main,
            slot: MAIN_VIEW,
            frustum: Frustum::from_view_proj(main_vp),
            size: if c.min_screen_px > 0.0 {
                SizeTest::Perspective {
                    eye: frame.camera.position,
                    focal,
                    min_pixels: c.min_screen_px,
                }
            } else {
                SizeTest::None
            },
            lod: if lod_on {
                LodMetric::Perspective {
                    eye: frame.camera.position,
                    focal,
                    tolerance: c.lod_error_px,
                }
            } else {
                LodMetric::Full
            },
        }];
        for (i, (slot, cols)) in plan.shadow_views.iter().enumerate() {
            let size = if (i as u32) < plan.cascade_count && c.shadow_min_texels > 0.0 {
                SizeTest::Ortho {
                    min_size: plan.uniform.cascade_texel[i.min(3)] * c.shadow_min_texels,
                }
            } else {
                SizeTest::None
            };
            // Cascades : texels de la carte ; faces des lumières ponctuelles : modèle complet.
            let lod = if lod_on && (i as u32) < plan.cascade_count {
                LodMetric::Ortho {
                    texel: plan.uniform.cascade_texel[i.min(3)],
                    tolerance: coarse,
                }
            } else {
                LodMetric::Full
            };
            out.push(CullView {
                kind: ViewKind::Shadow,
                slot: *slot,
                frustum: Frustum::from_view_proj(Mat4::from_cols_array_2d(cols)),
                size,
                lod,
            });
        }
        let env_size = self.env.as_ref().map_or(64, |e| e.size);
        for (slot, uniform) in views.iter().filter(|(slot, _)| *slot != MAIN_VIEW) {
            let res = if *slot >= ENV_VIEW_BASE {
                env_size
            } else {
                GI_CAPTURE_SIZE
            };
            let [x, y, z, _] = uniform.camera_pos;
            out.push(CullView {
                kind: ViewKind::Capture,
                slot: *slot,
                frustum: Frustum::from_view_proj(Mat4::from_cols_array_2d(&uniform.view_proj)),
                // Faces à 90° : tan(45°) = 1, demi-côté en pixels = focale.
                size: SizeTest::Perspective {
                    eye: Vec3::new(x, y, z),
                    focal: res as f32 * 0.5,
                    min_pixels: 1.0,
                },
                lod: if lod_on {
                    LodMetric::Perspective {
                        eye: Vec3::new(x, y, z),
                        focal: res as f32 * 0.5,
                        tolerance: coarse,
                    }
                } else {
                    LodMetric::Full
                },
            });
        }
        out
    }

    /// Phase 91 — Tamis : trie les instances pour chaque vue, prépare leurs données
    /// (poses, matériaux, blend shapes) une seule fois, et écrit le tampon d'instances :
    /// un segment par vue. Remplit les compteurs du profil.
    fn upload_instances(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        (order, keys, spheres): (&[&ModelInstance], &[u128], &[Sphere]),
        (settings, plan, crowd_shadows): (&PostSettings, &LightingPlan, bool),
        (views, occlusion_focal): (&[CullView], Option<f32>),
    ) -> CulledViews {
        let cull = settings.culling.enabled;
        self.cull_grid.build(spheres);
        let queries: Vec<(Frustum, SizeTest)> = views.iter().map(|v| (v.frustum, v.size)).collect();
        let mut lists: Vec<(Vec<u32>, ViewCounts)> =
            self.cull_grid.query_many(spheres, &queries, cull);
        // Données d'instance des seules instances vues au moins une fois.
        let mut slot_of = vec![u32::MAX; order.len()];
        for (list, _) in &lists {
            for &i in list {
                slot_of[i as usize] = 0;
            }
        }
        let mut pose: Vec<Mat4> = vec![Mat4::IDENTITY];
        let mut overrides: Vec<OverrideGpu> = vec![OverrideGpu::none()];
        let mut weights: Vec<f32> = vec![0.0; MAX_MORPH_TARGETS];
        weights.extend_from_slice(frame.morph_weights);
        // Matrices (dont la normale, inversée) en parallèle, puis os et matériaux dans
        // l'ordre (leurs tampons se remplissent à la suite).
        let needed: Vec<u32> = (0..order.len() as u32)
            .filter(|&i| slot_of[i as usize] != u32::MAX)
            .collect();
        let mut base: Vec<InstanceRaw> = par_map(needed.len(), |k| {
            InstanceRaw::from_instance(order[needed[k] as usize])
        });
        // Phase 94 : poses lointaines quantifiées et partagées.
        let mut poses = PoseCache {
            eye: frame.camera.position,
            far: settings.budget.far_update_m,
            shared: HashMap::new(),
            hits: 0,
        };
        for (k, &index) in needed.iter().enumerate() {
            slot_of[index as usize] = k as u32;
            self.finish_instance_raw(
                &mut base[k],
                order[index as usize],
                frame,
                (&mut pose, &mut poses),
                &mut overrides,
            );
        }
        let poses_shared = poses.hits;
        let mut regroup = false;
        if pose.len() > self.joint_capacity {
            self.joint_capacity = pose.len().next_power_of_two();
            self.joints = joint_buffer(&gpu.device, self.joint_capacity);
            regroup = true;
        }
        if overrides.len() > self.override_capacity {
            self.override_capacity = overrides.len().next_power_of_two();
            self.overrides = override_buffer(&gpu.device, self.override_capacity);
            regroup = true;
        }
        if weights.len() > self.morph_weight_capacity {
            self.morph_weight_capacity = weights.len().next_power_of_two();
            self.morph_weights = weight_buffer(&gpu.device, self.morph_weight_capacity);
            regroup = true;
        }
        if regroup {
            self.groups_dirty = true;
        }
        gpu.queue
            .write_buffer(&self.morph_weights, 0, bytemuck::cast_slice(&weights));
        let pose_cols: Vec<[[f32; 4]; 4]> = pose.iter().map(Mat4::to_cols_array_2d).collect();
        gpu.queue
            .write_buffer(&self.joints, 0, bytemuck::cast_slice(&pose_cols));
        gpu.queue
            .write_buffer(&self.overrides, 0, bytemuck::cast_slice(&overrides));

        // Phase 95 : cartes d'ombre inchangées gardées de l'image précédente.
        let reused = self.decide_shadows(
            frame,
            (order, &base, &slot_of),
            (&lists, views),
            (settings, plan, crowd_shadows),
        );
        // Un segment par vue dans le tampon d'instances.
        let total: usize = lists
            .iter()
            .zip(views)
            .filter(|(_, v)| !reused.contains_key(&v.slot) || v.kind != ViewKind::Shadow)
            .map(|((l, _), _)| l.len())
            .sum();
        let mut raw: Vec<InstanceRaw> = Vec::with_capacity(total);
        let mut culled = CulledViews {
            reused,
            ..CulledViews::default()
        };
        let mut profile = RenderProfile {
            instances: order.len() as u32,
            far_poses_shared: poses_shared,
            hlod_cells: self.hlod_stats.0,
            hlod_merged: self.hlod_stats.1,
            ..RenderProfile::default()
        };
        // Taille maximale du tampon d'instances : au-delà, les vues secondaires (ombres,
        // sondes) qui ne tiennent plus sont sautées plutôt que de planter.
        let max_raw = (gpu.device.limits().max_buffer_size
            / std::mem::size_of::<InstanceRaw>() as u64) as usize;
        // Segments déjà écrits (vues secondaires de même contenu : un seul segment).
        let mut written: Vec<(usize, u32)> = Vec::new();
        let mut lods_of: Vec<Vec<u8>> = vec![Vec::new(); views.len()];
        for (index, v) in views.iter().enumerate() {
            let (before, rest) = lists.split_at_mut(index);
            let Some((list, counts)) = rest.first_mut() else {
                break;
            };
            let counts = *counts;
            if v.kind == ViewKind::Shadow && culled.reused.contains_key(&v.slot) {
                continue;
            }
            if v.kind == ViewKind::Main {
                sort_by_depth(keys, spheres, frame.camera.position, list);
            }
            // Phase 92 : niveau de détail de chaque instance dans cette vue ; dans chaque
            // suite de même clé, les instances sont regroupées par niveau (tri stable : la
            // vue principale garde son ordre de profondeur à l'intérieur d'un niveau).
            let lods = self.view_lods(order, keys, spheres, v.lod, list);
            let same = (v.kind != ViewKind::Main)
                .then(|| {
                    written
                        .iter()
                        .find(|(w, _)| {
                            views[*w].kind != ViewKind::Main
                                && before[*w].0 == *list
                                && lods_of[*w] == lods
                        })
                        .map(|&(_, start)| start)
                })
                .flatten();
            let start = match same {
                Some(start) => start,
                None if raw.len() + list.len() > max_raw && v.kind != ViewKind::Main => {
                    if !self.warned_instances {
                        eprintln!(
                            "[rendu] tampon d'instances plein ({} instances au plus) : des vues d'ombre ou de sonde sont sautées",
                            max_raw
                        );
                        self.warned_instances = true;
                    }
                    continue;
                }
                None => {
                    let start = raw.len() as u32;
                    raw.extend(list.iter().map(|&i| base[slot_of[i as usize] as usize]));
                    written.push((index, start));
                    start
                }
            };
            let groups = groups_of(order, keys, (list, &lods), start);
            if v.kind == ViewKind::Main {
                profile.main_lod = lods.iter().filter(|&&l| l > 0).count() as u32;
            }
            lods_of[index] = lods;
            match v.kind {
                ViewKind::Main => {
                    profile.main_drawn = counts.kept;
                    profile.main_outside = counts.outside;
                    profile.main_small = counts.small;
                    for g in &groups {
                        if let Some(model) = self.models.get(g.model.0 as usize) {
                            let n = g.range.len() as u64;
                            let calls = if g.outline && !g.transparent { 2 } else { 1 };
                            let meshes = model.level(g.lod);
                            profile.draw_calls += meshes.len() as u32 * calls;
                            profile.triangles += meshes
                                .iter()
                                .map(|m| u64::from(m.index_count / 3) * n)
                                .sum::<u64>();
                        }
                    }
                    // Phase 93 : candidats du tri GPU et occulteurs de la pré-passe.
                    let fits = list.len() as u64 * INSTANCE_BYTES
                        <= gpu.device.limits().max_storage_buffer_binding_size;
                    if let Some(focal) = occlusion_focal.filter(|_| fits && start == 0) {
                        let work = self.main_occlusion(
                            (order, keys, spheres),
                            (list, &groups),
                            (frame.camera.position, focal),
                            (&mut raw, &base, &slot_of),
                            max_raw,
                        );
                        profile.occlusion = true;
                        profile.occluders =
                            work.occluders.iter().map(|g| g.range.len() as u32).sum();
                        culled.occlusion = Some(work);
                    }
                    culled.main = groups;
                    culled.visible.clone_from(list);
                }
                ViewKind::Shadow => {
                    profile.shadow_drawn += counts.kept;
                    profile.shadow_culled += counts.outside + counts.small;
                    culled.shadows.insert(v.slot, groups);
                }
                ViewKind::Capture => {
                    profile.capture_drawn += counts.kept;
                    profile.capture_culled += counts.outside + counts.small;
                    culled.captures.insert(v.slot, groups);
                }
            }
        }
        profile.views = views.len() as u32;
        let cache = self.shadow_cache.counts;
        profile.shadow_maps_rendered = cache.rendered;
        profile.shadow_maps_reused = cache.reused;
        profile.shadow_maps_deferred = cache.deferred;
        if raw.len() > self.instance_capacity {
            self.instance_capacity = raw.len().next_power_of_two();
            self.instances = Self::create_instance_buffer(&gpu.device, self.instance_capacity);
        }
        if !raw.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&raw));
        }
        self.profile = profile;
        culled
    }

    /// Phase 95 — Tamis : signature de chaque carte d'ombre (matrice, modèles et positions
    /// des objets dessinés) et décision du cache. Renvoie les cartes gardées de l'image
    /// précédente avec la matrice qui les a dessinées.
    fn decide_shadows(
        &mut self,
        frame: &Frame3d<'_>,
        (order, base, slot_of): (&[&ModelInstance], &[InstanceRaw], &[u32]),
        (lists, views): (&[(Vec<u32>, ViewCounts)], &[CullView]),
        (settings, plan, crowd_shadows): (&PostSettings, &LightingPlan, bool),
    ) -> HashMap<u32, Mat4> {
        let sh = &settings.shadows;
        let shadow_views: Vec<usize> = (0..views.len())
            .filter(|&v| views[v].kind == ViewKind::Shadow)
            .collect();
        if shadow_views.is_empty() {
            self.shadow_cache.counts = Default::default();
            return HashMap::new();
        }
        let models = &self.models;
        let signatures: Vec<Option<u64>> = par_map(shadow_views.len(), |k| {
            let v = shadow_views[k];
            let slot = views[v].slot;
            if slot < plan.cascade_count && (crowd_shadows || self.maille.casts_shadows()) {
                return None; // foule animée dans les cascades
            }
            let mut sig = Signature::default();
            for &i in &lists[v].0 {
                let instance = order[i as usize];
                let animated = instance.morph_weights.is_some()
                    || models
                        .get(instance.model.0 as usize)
                        .is_some_and(|m| m.skeleton.is_some());
                if animated {
                    return None;
                }
                sig.add(instance.model.0);
                sig.add_matrix(&base[slot_of[i as usize] as usize].model);
            }
            Some(sig.finish())
        });
        let requests: Vec<ShadowRequest> = shadow_views
            .iter()
            .zip(&signatures)
            .filter_map(|(&v, &signature)| {
                let slot = views[v].slot;
                let (_, cols) = plan.shadow_views.iter().find(|(s, _)| *s == slot)?;
                let kind = if slot < plan.cascade_count {
                    let (center, radius) = *plan.cascade_info.get(slot as usize)?;
                    ShadowKind::Cascade {
                        index: slot as usize,
                        center,
                        radius,
                    }
                } else {
                    let layer = plan.point_passes.iter().find(|(_, s)| *s == slot)?.0;
                    let (position, range, priority) = *plan.point_info.get(layer as usize / 6)?;
                    ShadowKind::PointFace {
                        priority,
                        position,
                        range,
                    }
                };
                Some(ShadowRequest {
                    slot,
                    kind,
                    view_proj: Mat4::from_cols_array_2d(cols),
                    signature,
                })
            })
            .collect();
        let policy = CachePolicy {
            enabled: sh.cache,
            far_from: plan.far_from,
            far_interval: sh.far_cascade_interval,
            point_faces_per_frame: sh.point_faces_per_frame,
        };
        let decisions = self
            .shadow_cache
            .decide(&requests, policy, frame.continuous);
        requests
            .iter()
            .zip(decisions)
            .filter_map(|(r, d)| match d {
                ShadowDecision::Reuse(m) => Some((r.slot, m)),
                ShadowDecision::Render => None,
            })
            .collect()
    }

    /// Phase 95 : remplace dans l'uniforme des lumières (et dans les vues, pour la
    /// dernière cascade) la matrice des cartes gardées par celle qui les a dessinées.
    fn apply_reused_shadows(
        plan: &mut LightingPlan,
        reused: &HashMap<u32, Mat4>,
        views: &mut [(u32, SceneUniform)],
    ) {
        if reused.is_empty() {
            return;
        }
        for (&slot, m) in reused {
            let cols = m.to_cols_array_2d();
            if slot < plan.cascade_count {
                plan.uniform.cascade_vp[slot as usize] = cols;
                if slot + 1 == plan.cascade_count {
                    plan.last_cascade = *m;
                }
            } else if let Some(&(layer, _)) = plan.point_passes.iter().find(|(_, s)| *s == slot)
                && let Some(vp) = plan.uniform.point_vp.get_mut(layer as usize)
            {
                *vp = cols;
            }
        }
        let last = plan.last_cascade.to_cols_array_2d();
        for (_, v) in views.iter_mut() {
            v.light_view_proj = last;
        }
    }

    /// Phase 93 : candidats du tri GPU (instances opaques de la caméra, segment au début du
    /// tampon), appels indirects par maillage, et occulteurs (les plus gros objets opaques
    /// et rigides à l'écran) ajoutés en segment à part.
    fn main_occlusion(
        &self,
        (order, keys, spheres): (&[&ModelInstance], &[u128], &[Sphere]),
        (list, groups): (&[u32], &[DrawGroup]),
        (eye, focal): (Vec3, f32),
        (raw, base, slot_of): (&mut Vec<InstanceRaw>, &[InstanceRaw], &[u32]),
        max_raw: usize,
    ) -> MainOcclusion {
        let mut first_entry = Vec::with_capacity(groups.len());
        let mut candidates = Vec::with_capacity(list.len());
        let mut group_starts = Vec::new();
        let mut group_first = Vec::new();
        let mut group_sizes = Vec::new();
        let mut entries = Vec::new();
        let mut occluders: Vec<(f32, u32, u8)> = Vec::new();
        for g in groups {
            let Some(model) = self
                .models
                .get(g.model.0 as usize)
                .filter(|_| !g.transparent)
            else {
                first_entry.push(None);
                continue;
            };
            let gpu_group = group_starts.len() as u32;
            group_starts.push(g.range.start);
            group_first.push(candidates.len() as u32);
            // Phase 92 : les appels indirects dessinent le niveau de détail du groupe.
            let meshes = model.level(g.lod);
            group_sizes.push((
                g.range.len() as u32,
                meshes
                    .iter()
                    .map(|m| u64::from(m.index_count / 3))
                    .sum::<u64>(),
            ));
            first_entry.push(Some((entries.len() as u32, meshes.len() as u32)));
            entries.extend(meshes.iter().map(|m| ArgEntry {
                group: gpu_group,
                index_count: m.index_count,
            }));
            // Boîte de test : exacte pour un modèle rigide, celle de la sphère (agrandie
            // pour les os et blend shapes) sinon ; lo > hi : bornes inconnues, gardé.
            let deformable = model.skeleton.is_some() || !model.morph_names.is_empty();
            let (lo, hi) = model.bounds;
            // Coque de contour : elle dépasse de la boîte du modèle, donc jamais écartée.
            let exact = !deformable && lo.cmple(hi).all() && lo.is_finite() && hi.is_finite();
            // Un occulteur doit cacher exactement sa forme : ni os, ni blend shapes, ni
            // shader de matériau (qui pourrait jeter des pixels).
            let rigid = g.shader.is_none() && !deformable;
            for slot in g.range.clone() {
                let Some(&i) = list.get(slot as usize) else {
                    continue;
                };
                let sphere = spheres[i as usize];
                let (lo, hi) = if g.outline {
                    (Vec3::ONE, Vec3::ZERO)
                } else if exact {
                    world_box(&order[i as usize].transform, model.bounds)
                } else if sphere.radius >= 0.0 {
                    (
                        sphere.center - Vec3::splat(sphere.radius),
                        sphere.center + Vec3::splat(sphere.radius),
                    )
                } else {
                    (Vec3::ONE, Vec3::ZERO)
                };
                candidates.push(Candidate {
                    lo: lo.to_array(),
                    group: gpu_group,
                    hi: hi.to_array(),
                    src: slot,
                });
                if rigid && sphere.radius > 0.0 {
                    let distance = sphere.center.distance(eye).max(sphere.radius);
                    let pixels = 2.0 * sphere.radius * focal / distance;
                    if pixels >= OCCLUDER_MIN_PX {
                        occluders.push((pixels, i, g.lod));
                    }
                }
            }
        }
        if occluders.len() > MAX_OCCLUDERS {
            occluders.select_nth_unstable_by(MAX_OCCLUDERS - 1, |a, b| b.0.total_cmp(&a.0));
            occluders.truncate(MAX_OCCLUDERS);
        }
        // Même niveau de détail que la passe principale : le modèle complet peut dépasser du
        // modèle simplifié et cacher un objet que l'image montre.
        let mut occluder_list: Vec<(u32, u8)> = occluders.iter().map(|o| (o.1, o.2)).collect();
        if raw.len() + occluder_list.len() > max_raw {
            occluder_list.clear();
        }
        occluder_list.sort_unstable_by_key(|&(i, lod)| (keys[i as usize], lod, i));
        let (occluder_list, occluder_lods): (Vec<u32>, Vec<u8>) = occluder_list.into_iter().unzip();
        let start = raw.len() as u32;
        raw.extend(
            occluder_list
                .iter()
                .map(|&i| base[slot_of[i as usize] as usize]),
        );
        MainOcclusion {
            first_entry,
            candidates,
            group_starts,
            group_first,
            group_sizes,
            entries,
            occluders: groups_of(order, keys, (&occluder_list, &occluder_lods), start),
            main_len: list.len() as u32,
        }
    }

    /// Phase 93 : pré-passe des occulteurs puis pyramide, tri GPU et arguments indirects.
    fn record_occlusion(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        culled: &CulledViews,
        view_proj: Mat4,
        (size, samples): ((u32, u32), u32),
    ) {
        let (Some(mut occlusion), Some(work)) = (self.occlusion.take(), culled.occlusion.as_ref())
        else {
            return;
        };
        occlusion.ensure_targets(&gpu.device, size, samples);
        gpu.queue.write_buffer(
            &self.shadow_buffer,
            u64::from(OCCLUDER_SLOT) * SLOT_STRIDE,
            bytemuck::bytes_of(&view_proj.to_cols_array_2d()),
        );
        occlusion.prepare(
            gpu,
            &OcclusionInput {
                candidates: &work.candidates,
                group_starts: &work.group_starts,
                group_first: &work.group_first,
                group_sizes: &work.group_sizes,
                entries: &work.entries,
                view_proj,
                test: true,
            },
            work.main_len,
        );
        if let Some(depth) = occlusion.depth_view()
            && let Some(pipeline) = for_samples(&self.occluder_pipelines, samples)
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.occluder_prepass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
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
            pass.set_bind_group(0, &self.groups.shadow, &[slot_offset(OCCLUDER_SLOT)]);
            self.draw_models(&mut pass, &work.occluders, [pipeline, pipeline], false);
        }
        occlusion.record(&gpu.device, encoder, &self.instances, work.main_len);
        self.occlusion = Some(occlusion);
    }

    /// Phase 93 : compteurs d'occlusion lus sur le GPU (deux images de retard) dans le
    /// profil ; met l'occlusion en pause quand elle ne cache presque rien.
    fn fill_occlusion_profile(&mut self) {
        let Some(occlusion) = self.occlusion.as_mut() else {
            return;
        };
        if let Some(c) = occlusion.take_fresh()
            && c.tested > 0
            && (c.tested - c.visible.min(c.tested)) * OCCLUSION_MIN_SHARE < c.tested
        {
            self.occlusion_pause = OCCLUSION_PAUSE_FRAMES;
        }
        self.profile.occlusion_paused = self.occlusion_pause > 0;
        if !self.profile.occlusion {
            return;
        }
        if let Some(OcclusionCounts {
            tested,
            visible,
            triangles_hidden,
        }) = occlusion.last_counts()
        {
            self.profile.main_tested = tested;
            self.profile.main_occluded = tested.saturating_sub(visible);
            self.profile.triangles_occluded = triangles_hidden;
        }
    }

    /// Phase 92 : HLOD. Met à jour les carrés (signature, stabilité), fusionne au plus
    /// [`hlod::BUILDS_PER_FRAME`] carrés lointains par image, et renvoie les indices des
    /// instances encore dessinées une à une (`None` = toutes) et les instances des carrés
    /// fusionnés.
    fn hlod_pass(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        focal: f32,
    ) -> Result<(Option<Vec<u32>>, Vec<ModelInstance>), RenderError> {
        let distance = settings.culling.hlod_distance;
        self.hlod_stats = (0, 0);
        self.hlod.pending = PendingGrid::default();
        // Image isolée : objets d'origine. Les carrés fusionnés dépendent des images d'avant
        // (stabilité, distance de fusion) ; la capture en dépendrait aussi.
        if !frame.continuous {
            return Ok((None, Vec::new()));
        }
        if !settings.culling.enabled || distance <= 0.0 {
            let HlodCache { cells, free, .. } = &mut self.hlod;
            free.extend(
                cells
                    .drain()
                    .filter_map(|(_, c)| c.built.map(|(_, id)| id))
                    .filter(|id| *id != hlod::EMPTY),
            );
            return Ok((None, Vec::new()));
        }
        let models = &self.models;
        // Carré, empreinte et rayon de chaque instance (None : jamais fusionnée).
        let mut info = std::mem::take(&mut self.hlod_scratch);
        par_fill(&mut info, frame.instances.len(), |index| {
            let i = &frame.instances[index];
            let (transparent, shader, outline, _) = draw_key(i);
            let model = models.get(i.model.0 as usize)?;
            if transparent
                || shader.is_some()
                || outline
                || i.pose.is_some()
                || i.joints.is_some()
                || i.morph_weights.is_some()
                || model.hlod_source.is_none()
                || i.material.as_ref().is_some_and(|m| {
                    m.shading != ShadingModel::Standard
                        || m.pattern != SurfacePattern::None
                        || m.toon
                        || m.has_layers_or_style()
                        || m.emissive != [0.0; 3]
                })
            {
                return None;
            }
            let center = i
                .transform
                .transform_point3((model.bounds.0 + model.bounds.1) * 0.5);
            let scale = i
                .transform
                .x_axis
                .truncate()
                .length()
                .max(i.transform.y_axis.truncate().length())
                .max(i.transform.z_axis.truncate().length());
            Some((
                hlod::hlod_cell(center),
                hlod::instance_hash(i),
                center,
                model.radius * scale,
            ))
        });
        // Cumul par carré dans une grille dense (bien plus rapide qu'une table de hachage
        // sur des centaines de milliers d'objets) ; au-delà de 4 M de carrés, pas de HLOD.
        let (mut min, mut max) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for (lo, hi) in par_chunks(&info, |part, _| {
            let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
            for (cell, ..) in part.iter().flatten() {
                lo = (lo.0.min(cell.0), lo.1.min(cell.1));
                hi = (hi.0.max(cell.0), hi.1.max(cell.1));
            }
            (lo, hi)
        }) {
            min = (min.0.min(lo.0), min.1.min(lo.1));
            max = (max.0.max(hi.0), max.1.max(hi.1));
        }
        let width = i64::from(max.0) - i64::from(min.0) + 1;
        let depth = i64::from(max.1) - i64::from(min.1) + 1;
        if min.0 > max.0 || width * depth > 1 << 22 {
            self.hlod_scratch = info;
            return Ok((None, Vec::new()));
        }
        let width = width as usize;
        let slot = |cell: (i32, i32)| (cell.0 - min.0) as usize + (cell.1 - min.1) as usize * width;
        let empty = (0_u64, Vec3::splat(f32::MAX), Vec3::splat(f32::MIN), 0_u32);
        let cells_count = width * depth as usize;
        self.hlod.pending = PendingGrid::new(min, (width, depth as usize));
        let mut grid: Vec<(u64, Vec3, Vec3, u32)> = vec![empty; cells_count];
        for part in par_chunks(&info, |part, _| {
            let mut local = vec![empty; cells_count];
            for (cell, hash, center, radius) in part.iter().flatten() {
                let e = &mut local[slot(*cell)];
                e.0 = e.0.wrapping_add(*hash);
                e.1 = e.1.min(*center - Vec3::splat(*radius));
                e.2 = e.2.max(*center + Vec3::splat(*radius));
                e.3 += 1;
            }
            local
        }) {
            for (e, l) in grid.iter_mut().zip(part) {
                e.0 = e.0.wrapping_add(l.0);
                e.1 = e.1.min(l.1);
                e.2 = e.2.max(l.2);
                e.3 += l.3;
            }
        }
        let seen: HashMap<(i32, i32), (u64, Vec3, Vec3, u32)> = grid
            .iter()
            .enumerate()
            .filter(|(_, e)| e.3 > 0)
            .map(|(k, e)| {
                let cell = (min.0 + (k % width) as i32, min.1 + (k / width) as i32);
                (cell, *e)
            })
            .collect();
        // Carrés disparus : leurs modèles fusionnés sont libérés.
        let HlodCache {
            cells,
            free,
            pending,
        } = &mut self.hlod;
        cells.retain(|key, c| {
            let keep = seen.contains_key(key);
            if !keep
                && let Some((_, id)) = c.built
                && id != hlod::EMPTY
            {
                free.push(id);
            }
            keep
        });
        let eye = frame.camera.position;
        let mut active: Vec<(i32, i32)> = Vec::new();
        let mut to_build: Vec<(i32, i32)> = Vec::new();
        for (key, (signature, lo, hi, count)) in &seen {
            let cell = cells.entry(*key).or_default();
            if cell.signature == *signature {
                cell.stable = cell.stable.saturating_add(1);
            } else {
                cell.signature = *signature;
                cell.stable = 0;
            }
            cell.bounds = (*lo, *hi);
            let d = eye.clamp(*lo, *hi).distance(eye);
            if d <= distance || *count < 2 || cell.stable < hlod::STABLE_FRAMES {
                continue;
            }
            match cell.built {
                // Fusion à jour ; refaite si la caméra a beaucoup bougé (gardée en attendant).
                Some((built, _)) if built == *signature => {
                    active.push(*key);
                    if !cell.fits(d) {
                        to_build.push(*key);
                    }
                }
                _ => {
                    to_build.push(*key);
                    pending.set(*key, true);
                }
            }
        }
        // Nouveaux carrés d'abord, puis les plus proches : ce sont ceux qui coûtent le plus
        // en objets séparés.
        let rank = |k: &(i32, i32)| {
            let (lo, hi) = cells.get(k).map_or((eye, eye), |c| c.bounds);
            let refresh = active.contains(k);
            (refresh, eye.clamp(lo, hi).distance_squared(eye))
        };
        to_build.sort_by(|a, b| {
            let (ra, rb) = (rank(a), rank(b));
            ra.0.cmp(&rb.0).then(ra.1.total_cmp(&rb.1))
        });
        to_build.truncate(hlod::BUILDS_PER_FRAME);
        // Objets des carrés choisis, en un seul parcours, puis une fusion par fil.
        let mut members: Vec<Vec<&ModelInstance>> = vec![Vec::new(); to_build.len()];
        if !to_build.is_empty() {
            for (i, instance) in info.iter().zip(frame.instances) {
                if let Some(i) = i
                    && let Some(k) = to_build.iter().position(|key| *key == i.0)
                {
                    members[k].push(instance);
                }
            }
        }
        // Distance de la caméra à chaque carré, qui fixe la taille d'un pixel : les objets de
        // moins de `min_screen_px` y disparaissent, ceux de moins de 3 pixels deviennent des
        // boîtes.
        let distances: Vec<f32> = to_build
            .iter()
            .map(|key| {
                cells.get(key).map_or(distance, |c| {
                    eye.clamp(c.bounds.0, c.bounds.1).distance(eye)
                })
            })
            .collect();
        let models = &self.models;
        let min_screen_px = settings.culling.min_screen_px;
        let merged = par_jobs(to_build.len(), |k| {
            let key = to_build[k];
            let origin = Vec3::new(
                (key.0 as f32 + 0.5) * hlod::HLOD_CELL,
                0.0,
                (key.1 as f32 + 0.5) * hlod::HLOD_CELL,
            );
            let pixel = distances[k] / focal.max(1.0);
            let sizes = hlod::MergeSizes {
                drop_below: min_screen_px * pixel,
                box_below: 3.0 * pixel,
            };
            hlod::merge_cell(
                &members[k],
                |id| models.get(id.0 as usize)?.hlod_source.clone(),
                origin,
                sizes,
            )
        });
        for ((key, d), merged) in to_build.into_iter().zip(distances).zip(merged) {
            self.hlod.pending.set(key, false);
            let Some(merged) = merged else {
                // Rien de visible à cette distance : carré vide, ses objets sont écartés.
                if let Some(cell) = self.hlod.cells.get_mut(&key) {
                    if let Some((_, old)) = cell.built
                        && old != hlod::EMPTY
                    {
                        self.hlod.free.push(old);
                    }
                    cell.built = Some((cell.signature, hlod::EMPTY));
                    cell.built_distance = d;
                    if !active.contains(&key) {
                        active.push(key);
                    }
                }
                continue;
            };
            let slot = self
                .hlod
                .cells
                .get(&key)
                .and_then(|c| c.built.map(|(_, id)| id))
                .filter(|id| *id != hlod::EMPTY)
                .or_else(|| self.hlod.free.pop());
            let id = self.upload_model(gpu, &merged, UploadKind::Hlod(slot))?;
            if let Some(cell) = self.hlod.cells.get_mut(&key) {
                cell.built = Some((cell.signature, id));
                cell.built_distance = d;
                if !active.contains(&key) {
                    active.push(key);
                }
            }
        }
        if active.is_empty() {
            self.hlod_scratch = info;
            return Ok((None, Vec::new()));
        }
        let mut active_grid = vec![false; grid.len()];
        for key in &active {
            active_grid[slot(*key)] = true;
        }
        let kept: Vec<u32> = par_chunks(&info, |part, start| {
            part.iter()
                .enumerate()
                .filter(|(_, i)| i.as_ref().is_none_or(|i| !active_grid[slot(i.0)]))
                .map(|(k, _)| (start + k) as u32)
                .collect::<Vec<u32>>()
        })
        .concat();
        let merged_count = frame.instances.len() - kept.len();
        let instances: Vec<ModelInstance> = active
            .iter()
            .filter_map(|key| {
                let (_, id) = self.hlod.cells.get(key)?.built?;
                (id != hlod::EMPTY).then_some(())?;
                Some(ModelInstance::new(
                    id,
                    Mat4::from_translation(Vec3::new(
                        (key.0 as f32 + 0.5) * hlod::HLOD_CELL,
                        0.0,
                        (key.1 as f32 + 0.5) * hlod::HLOD_CELL,
                    )),
                ))
            })
            .collect();
        self.hlod_stats = (instances.len() as u32, merged_count as u32);
        self.hlod_scratch = info;
        Ok((Some(kept), instances))
    }

    /// Phase 92 : niveau de détail de chaque instance de `list` dans une vue ; réordonne
    /// `list` pour que, dans chaque suite de même clé, les niveaux se suivent.
    fn view_lods(
        &self,
        order: &[&ModelInstance],
        keys: &[u128],
        spheres: &[Sphere],
        metric: LodMetric,
        list: &mut [u32],
    ) -> Vec<u8> {
        if matches!(metric, LodMetric::Full) {
            return vec![0; list.len()];
        }
        let pick = |i: u32| {
            self.models
                .get(order[i as usize].model.0 as usize)
                .map_or(0, |m| metric.pick(m, &spheres[i as usize]))
        };
        let mut lods: Vec<u8> = list.iter().map(|&i| pick(i)).collect();
        if lods.iter().all(|&l| l == 0) {
            return lods;
        }
        let mut start = 0;
        let mut pairs: Vec<(u8, u32)> = Vec::new();
        while start < list.len() {
            let key = keys[list[start] as usize];
            let mut end = start + 1;
            while end < list.len() && keys[list[end] as usize] == key {
                end += 1;
            }
            if lods[start..end].iter().any(|&l| l != lods[start]) {
                pairs.clear();
                pairs.extend(
                    lods[start..end]
                        .iter()
                        .copied()
                        .zip(list[start..end].iter().copied()),
                );
                pairs.sort_by_key(|&(l, _)| l);
                for (k, (l, i)) in pairs.iter().enumerate() {
                    lods[start + k] = *l;
                    list[start + k] = *i;
                }
            }
            start = end;
        }
        lods
    }

    /// Complète les données GPU d'une instance : os (ajoutés à `pose`), matériau (ajouté à
    /// `overrides`), blend shapes.
    fn finish_instance_raw(
        &self,
        r: &mut InstanceRaw,
        instance: &ModelInstance,
        frame: &Frame3d<'_>,
        (pose, poses): (&mut Vec<Mat4>, &mut PoseCache),
        overrides: &mut Vec<OverrideGpu>,
    ) {
        if let Some(material) = &instance.material {
            r.joints[2] = overrides.len() as u32;
            let extent = || {
                let (lo, hi) = self
                    .model_bounds(instance.model)
                    .unwrap_or((Vec3::ZERO, Vec3::ONE));
                (lo.y, hi.y)
            };
            OverrideGpu::push(material, extent, overrides);
        }
        let model = self.models.get(instance.model.0 as usize);
        let morph_count = model.map_or(0, |m| m.morph_names.len());
        if let Some([start, n]) = instance.morph_weights
            && n as usize == morph_count
            && (start + n) as usize <= frame.morph_weights.len()
        {
            r.joints[1] = MAX_MORPH_TARGETS as u32 + start;
        }
        if let Some(skeleton) = model.and_then(|m| m.skeleton.as_ref()) {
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
                return;
            }
            let p = instance.pose.unwrap_or(AnimationPose {
                clip: None,
                time: 0.0,
                looping: true,
            });
            // Phase 94 : au loin, temps arrondi à 15 puis 7,5 Hz et pose partagée entre les
            // instances du même clip au même instant.
            let distance = instance.transform.w_axis.truncate().distance(poses.eye);
            let period = far_update_period(distance, poses.far);
            if period > 0.0 && p.time.is_finite() {
                let time = (p.time / period).floor() * period;
                let key = (
                    instance.model.0,
                    p.clip.map_or(u32::MAX, |c| c as u32),
                    time.to_bits(),
                    p.looping,
                );
                if let Some(&start) = poses.shared.get(&key) {
                    r.joints[0] = start;
                    poses.hits += 1;
                    return;
                }
                poses.shared.insert(key, r.joints[0]);
                skeleton.sample_pose(p.clip, time, p.looping, pose);
                return;
            }
            skeleton.sample_pose(p.clip, p.time, p.looping, pose);
        }
    }

    /// Finit `encoder` (celui qui a reçu [`Self::draw`]) et le remet au GPU, en comptant ce
    /// temps dans le profil de l'image : wgpu y vérifie toutes les ressources utilisées, ce
    /// qui peut coûter plus que l'enregistrement lui-même.
    pub fn submit(&mut self, gpu: &GpuContext, encoder: wgpu::CommandEncoder) {
        let start = crate::clock::Instant::now();
        gpu.queue.submit(std::iter::once(encoder.finish()));
        let ms = start.elapsed().as_secs_f32() * 1000.0;
        self.profile.submit_ms += ms;
        self.profile.cpu_ms += ms;
        self.profile.cpu_stages.push(PassTime {
            name: SUBMIT_STAGE.to_owned(),
            ms,
        });
    }

    /// Profil de la dernière image : temps CPU, temps GPU par passe (deux images de
    /// retard, s'il y a des horodatages), objets dessinés et écartés par vue.
    #[must_use]
    pub fn profile(&self) -> &RenderProfile {
        &self.profile
    }

    /// Attend les temps GPU de la dernière image soumise (bancs d'essai) et les range
    /// dans [`Self::profile`].
    pub fn collect_profile(&mut self, gpu: &GpuContext) -> &RenderProfile {
        self.timer.collect_blocking(&gpu.device);
        if let Some(occlusion) = self.occlusion.as_mut() {
            occlusion.wait(&gpu.device);
        }
        self.fill_occlusion_profile();
        self.profile.gpu_timing = self.timer.available();
        self.profile.passes.clone_from(&self.timer.last);
        self.profile.gpu_ms = busy_gpu_ms(&self.timer.last, self.timer.last_total);
        &self.profile
    }

    /// Dessine les maillages des groupes (ombres : sans matériau ; captures : opaques).
    fn draw_models(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        groups: &[DrawGroup],
        [pipeline, skinned]: [&wgpu::RenderPipeline; 2],
        materials: bool,
    ) {
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for g in groups.iter().filter(|g| !materials || !g.transparent) {
            let Some(model) = self.models.get(g.model.0 as usize) else {
                continue;
            };
            for mesh in model.level(g.lod) {
                match &mesh.skin {
                    Some(skin) => {
                        pass.set_pipeline(skinned);
                        pass.set_vertex_buffer(2, skin.slice(..));
                    }
                    None => pass.set_pipeline(pipeline),
                }
                if materials {
                    let Some(material) = model.materials.get(mesh.material) else {
                        continue;
                    };
                    pass.set_bind_group(1, material, &[]);
                }
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, g.range.clone());
            }
        }
    }

    /// Cartes d'ombre : une passe par cascade du soleil (foule comprise) et par face de
    /// lumière ponctuelle.
    fn shadow_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        culled: &CulledViews,
        plan: &LightingPlan,
        crowd_shadows: bool,
    ) {
        // Couches des objets animés seuls (ombres par rayons).
        let animated = self
            .rt
            .as_ref()
            .filter(|_| plan.cascade_count > 0 && self.sun_shadows.layers > plan.cascade_count);
        let sun = (0..self.sun_shadows.layers.min(plan.cascade_count * 2)).filter_map(|layer| {
            let view = self.sun_shadows.layer_views.get(layer as usize)?;
            let first = layer < plan.cascade_count;
            (first || animated.is_some()).then(|| {
                let slot = if first {
                    layer
                } else {
                    layer - plan.cascade_count
                };
                (view, slot, true, first)
            })
        });
        let points = plan.point_passes.iter().map(|&(layer, slot)| {
            (
                &self.point_shadows.layer_views[layer as usize],
                slot,
                false,
                true,
            )
        });
        for (view, slot, is_sun, all) in sun.chain(points) {
            if culled.reused.contains_key(&slot) {
                continue;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view,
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
            pass.set_bind_group(0, &self.groups.shadow, &[slot_offset(slot)]);
            let pipelines = [&self.shadow_pipeline, &self.skinned_shadow_pipeline];
            let groups = culled.shadow(slot);
            if let (false, Some(rt)) = (all, animated) {
                let unseen: Vec<DrawGroup> = groups
                    .iter()
                    .filter(|g| {
                        self.models.get(g.model.0 as usize).is_some_and(|m| {
                            (0..m.meshes.len()).any(|i| !rt.tracer.has_mesh((g.model.0, i)))
                        })
                    })
                    .cloned()
                    .collect();
                self.draw_models(&mut pass, &unseen, pipelines, false);
            } else {
                self.draw_models(&mut pass, groups, pipelines, false);
            }
            if is_sun
                && crowd_shadows
                && let Some(crowd) = &self.crowd
            {
                crowd.draw_shadow(&mut pass, (&self.groups.shadow, slot_offset(slot)));
            }
            if is_sun && all {
                self.maille
                    .draw_shadow(&mut pass, (&self.groups.shadow, slot_offset(slot)));
            }
        }
    }

    /// Dessine la scène vers une face de sonde (couleur HDR seule).
    fn capture_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        groups: &[DrawGroup],
        target: &CapturePass<'_>,
    ) {
        // Fond vu par les sondes : couleur du ciel physique (brouillard) s'il y en a un.
        let [r, g, b, a] = frame.sky.map_or(frame.clear_color, |sky| {
            let c = sky.fog_color().as_dvec3();
            [c.x, c.y, c.z, 1.0]
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.probe_capture"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: target.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                None,
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.groups.capture, &[slot_offset(target.view_slot)]);
        let [pipeline, skinned] = &self.capture_pipelines;
        self.draw_models(&mut pass, groups, [pipeline, skinned], true);
    }

    /// Sondes de GI : capture des 6 faces par lots, puis projection en harmoniques sphériques.
    fn gi_passes(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        culled: &CulledViews,
        plan: &LightingPlan,
    ) {
        let Some(capture) = self.gi_capture.as_ref().filter(|_| plan.gi_on) else {
            return;
        };
        if plan.gi_reset {
            // Repart de zéro : rendu déterministe (une capture isolée ne dépend pas des
            // images précédentes).
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.gi_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.sh_view,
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
        }
        // Lots de sondes consécutives (une colonne SH par sonde, une couche par face).
        let mut chunks: Vec<&[u32]> = Vec::new();
        let mut start = 0;
        for i in 1..=plan.gi_probes.len() {
            let split = i == plan.gi_probes.len()
                || plan.gi_probes[i] != plan.gi_probes[i - 1] + 1
                || i - start == GI_CHUNK as usize;
            if split {
                chunks.push(&plan.gi_probes[start..i]);
                start = i;
            }
        }
        chunks.truncate((MAX_GI_PROBES / GI_CHUNK) as usize);
        let params: Vec<(u32, [u32; 4])> = chunks
            .iter()
            .enumerate()
            .map(|(i, chunk)| (i as u32, [chunk[0], GI_CAPTURE_SIZE, 0, 0]))
            .collect();
        write_slots(&gpu.queue, &self.gi_params, &params);
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.gi_project_group"),
            layout: &self.gi_project_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: slot_binding(&self.gi_params, 16),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&capture.array_view),
                },
            ],
        });
        for (chunk_index, chunk) in chunks.iter().enumerate() {
            // Les sondes d'un lot doivent être consécutives (une colonne par sonde).
            let first = chunk[0];
            for &probe in chunk.iter() {
                for face in 0..6 {
                    let layer = ((probe - first) * 6 + face) as usize;
                    let Some(color) = capture.layer_views.get(layer) else {
                        continue;
                    };
                    self.capture_pass(
                        encoder,
                        frame,
                        culled.capture(gi_view_slot(probe, face)),
                        &CapturePass {
                            color,
                            depth: &capture.depth,
                            view_slot: gi_view_slot(probe, face),
                        },
                    );
                }
            }
            let last = chunk[chunk.len() - 1];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.gi_project"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.sh_view,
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
            pass.set_pipeline(&self.gi_project);
            pass.set_blend_constant(wgpu::Color {
                r: f64::from(plan.gi_blend),
                g: f64::from(plan.gi_blend),
                b: f64::from(plan.gi_blend),
                a: f64::from(plan.gi_blend),
            });
            pass.set_bind_group(0, &group, &[slot_offset(chunk_index as u32)]);
            pass.set_viewport(first as f32, 0.0, (last - first + 1) as f32, 3.0, 0.0, 1.0);
            pass.draw(0..3, 0..1);
        }
    }

    /// Sonde de réflexion : capture des faces demandées puis chaîne de mips de ces faces.
    fn env_passes(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        culled: &CulledViews,
        plan: &LightingPlan,
    ) {
        let Some(env) = self.env.as_ref() else {
            return;
        };
        for &face in &plan.env_faces {
            self.capture_pass(
                encoder,
                frame,
                culled.capture(ENV_VIEW_BASE + face as u32),
                &CapturePass {
                    color: &env.face_mips[face][0],
                    depth: &env.depth,
                    view_slot: ENV_VIEW_BASE + face as u32,
                },
            );
            for mip in 1..env.mips as usize {
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("se_render.env_mip_group"),
                    layout: &self.env_mip_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &env.face_mips[face][mip - 1],
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.env_sampler),
                        },
                    ],
                });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("se_render.env_mip"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &env.face_mips[face][mip],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.env_mip);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        if let Some(env) = self.env.as_mut() {
            for &face in &plan.env_faces {
                env.captured[face] = true;
            }
        }
    }

    /// Cibles couleur HDR + normales de la scène (multiéchantillonnées si MSAA, avec leur
    /// résolution) ; `clear` : effacées, sinon rechargées. `keep` : garder les tampons MSAA
    /// pour une passe suivante.
    fn scene_attachments(
        &self,
        clear: Option<[f64; 4]>,
        keep: bool,
    ) -> Option<[Option<wgpu::RenderPassColorAttachment<'_>>; 2]> {
        let targets = self.post.targets.as_ref()?;
        let msaa = targets.hdr_ms.is_some();
        let store = if msaa && !keep {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        };
        let [r, g, b, a] = clear.unwrap_or([0.0; 4]);
        let load = |color| {
            if clear.is_some() {
                wgpu::LoadOp::Clear(color)
            } else {
                wgpu::LoadOp::Load
            }
        };
        Some([
            scene_attachment(
                targets.hdr_ms.as_ref(),
                &targets.hdr[0],
                load(wgpu::Color { r, g, b, a }),
                store,
            ),
            scene_attachment(
                targets.normal_ms.as_ref(),
                &targets.normal,
                load(wgpu::Color {
                    r: 0.0,
                    g: 1.0,
                    b: 0.0,
                    a: 1.0,
                }),
                store,
            ),
        ])
    }

    /// Passe principale : ciel, géométrie massive, objets opaques, eau et herbe vers le
    /// tampon HDR + normales.
    fn draw_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
        empty: bool,
        (msaa, keep): (u32, bool),
        rt_group: Option<&wgpu::BindGroup>,
    ) {
        let Some(targets) = self.post.targets.as_ref() else {
            return;
        };
        let Some(attachments) = self.scene_attachments(Some(frame.clear_color), keep) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.pbr_pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    // Brouillard, décals, verre, particules et style relisent la profondeur.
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
        self.maille.draw(&mut pass, &self.groups.scene, msaa);
        if let Some(crowd) = &self.crowd {
            crowd.draw_main(&mut pass, &self.groups.scene, msaa);
        }
        if !empty {
            self.draw_groups(&mut pass, (groups, indirect), false, rt_group, msaa);
        }
        if frame.sky.is_some() {
            self.nature
                .draw_surfaces(&mut pass, frame.water, frame.grass, msaa);
        }
    }

    /// Passe tardive : décals, verre et particules, par-dessus la scène HDR.
    fn draw_late(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        part: LatePart,
        msaa: u32,
    ) {
        let Some(targets) = self.post.targets.as_ref() else {
            return;
        };
        // Entre les deux moitiés, l'image MSAA doit être gardée.
        let keep = part == LatePart::Decals;
        let Some(attachments) = self.scene_attachments(None, keep) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.late_pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if part != LatePart::Rest {
            self.effects
                .draw_decals(gpu, &mut pass, targets.post_depth(), msaa);
        }
        if part == LatePart::Rest {
            self.vitrail.composite(&mut pass, msaa);
        }
        if part != LatePart::Decals {
            self.effects.draw_particles(&mut pass, msaa);
        }
    }

    /// Phase 73 : prépare le double (champ de Lueur, BLAS) des nouveaux modèles Maille et
    /// oublie celui des modèles retirés.
    fn sync_maille_proxies(&mut self, gpu: &GpuContext) {
        let ids = self.maille.model_ids();
        let removed: Vec<u32> = self
            .maille_proxies
            .keys()
            .copied()
            .filter(|id| !ids.contains(&MailleModelId(*id)))
            .collect();
        for id in removed {
            self.maille_proxies.remove(&id);
            self.lueur.set_maille_field(id, None);
            if let Some(rt) = self.rt.as_mut() {
                rt.tracer.remove_mesh((MAILLE_RAY_KEY | id, 0));
            }
        }
        for id in ids {
            if self.maille_proxies.contains_key(&id.0) {
                continue;
            }
            let Some((mesh, foliage)) = self.maille.source(id) else {
                continue;
            };
            let proxy = mesh.proxy(foliage);
            self.lueur.set_maille_field(id.0, proxy.field);
            let buffers = self
                .rt
                .as_mut()
                .filter(|_| !proxy.indices.is_empty())
                .map(|rt| {
                    rt.tracer.add_mesh(
                        &gpu.device,
                        (MAILLE_RAY_KEY | id.0, 0),
                        proxy.vertices.len() as u32,
                        proxy.indices.len() as u32,
                    );
                    let init = |label: &str, contents: &[u8]| {
                        gpu.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some(label),
                                contents,
                                usage: wgpu::BufferUsages::BLAS_INPUT
                                    | wgpu::BufferUsages::COPY_SRC,
                            })
                    };
                    (
                        init(
                            "se_render.maille_ray_vertices",
                            bytemuck::cast_slice(&proxy.vertices),
                        ),
                        init(
                            "se_render.maille_ray_indices",
                            bytemuck::cast_slice(&proxy.indices),
                        ),
                    )
                });
            self.maille_proxies.insert(
                id.0,
                MailleRays {
                    buffers,
                    color: proxy.color,
                },
            );
        }
    }

    /// Construit les BLAS en attente et la TLAS des `instances` ; `None` sans ray tracing.
    fn build_tlas(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[&ModelInstance],
        spheres: &[Sphere],
        reach: Option<(Vec3, Vec3)>,
        defer_pending: bool,
    ) -> Option<()> {
        let rt = self.rt.as_mut()?;
        let models = &self.models;
        // Phase 105 : pendant la fusion du décor lointain, les objets en attente entrent
        // dans la TLAS avec leur carré fusionné, pas un par un.
        let pending = (defer_pending
            && instances.len() > hlod::DEFER_RAYS_ABOVE
            && !self.hlod.pending.is_empty())
        .then_some(&self.hlod.pending);
        let mut list = Vec::with_capacity(instances.len());
        for (k, instance) in instances.iter().enumerate() {
            if let (Some((lo, hi)), Some(s)) = (reach, spheres.get(k))
                && s.radius >= 0.0
                && s.center.clamp(lo, hi).distance_squared(s.center) > s.radius * s.radius
            {
                continue;
            }
            if let (Some(pending), Some(s)) = (pending, spheres.get(k))
                && pending.contains(hlod::hlod_cell(s.center))
            {
                continue;
            }
            let Some(model) = models.get(instance.model.0 as usize) else {
                continue;
            };
            for (index, mesh) in model.meshes.iter().enumerate() {
                if !rt.tracer.has_mesh((instance.model.0, index)) {
                    continue;
                }
                let base = instance
                    .material
                    .as_ref()
                    .map_or(mesh.base_color, |m| m.base_color);
                let t = instance.tint;
                list.push(TraceInstance {
                    model: instance.model.0,
                    mesh: index,
                    transform: instance.transform,
                    color: [base[0] * t[0], base[1] * t[1], base[2] * t[2], 1.0],
                    transparent: instance
                        .material
                        .as_ref()
                        .is_some_and(MaterialOverride::is_transparent),
                    source: k as u32,
                });
            }
        }
        // Phase 73 : occurrences Maille proches de la caméra (maillage grossier).
        for near in self.maille.near().0 {
            let Some(rays) = self.maille_proxies.get(&near.model) else {
                continue;
            };
            let [r, g, b] = rays.color;
            list.push(TraceInstance {
                model: MAILLE_RAY_KEY | near.model,
                mesh: 0,
                transform: near.transform,
                color: [r, g, b, 1.0],
                transparent: false,
                source: NO_SOURCE,
            });
        }
        let proxies = &self.maille_proxies;
        rt.tracer.build(
            &gpu.device,
            encoder,
            &list,
            |m, i| {
                if m & MAILLE_RAY_KEY != 0 {
                    let (vertices, indices) =
                        proxies.get(&(m & !MAILLE_RAY_KEY))?.buffers.as_ref()?;
                    return Some((vertices, indices));
                }
                let mesh = models.get(m as usize)?.meshes.get(i)?;
                Some((&mesh.vertices, &mesh.indices))
            },
            std::mem::size_of::<Vertex3d>() as u64,
        );
        Some(())
    }

    /// Groupe 0 des pipelines à ombres RT (liaisons de la scène + TLAS).
    fn rt_scene_group(&self, gpu: &GpuContext) -> Option<wgpu::BindGroup> {
        let rt = self.rt.as_ref()?;
        let tlas = rt.tracer.tlas()?;
        let inputs = self.group_inputs();
        let mut entries = scene_group_entries(&inputs, inputs.env);
        entries.push(wgpu::BindGroupEntry {
            binding: RT_TLAS_BINDING,
            resource: wgpu::BindingResource::AccelerationStructure(tlas),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: RT_SHADOW_PARAMS_BINDING,
            resource: rt.shadow_params.as_entire_binding(),
        });
        Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.scene3d_rt_group"),
            layout: &rt.scene_layout,
            entries: &entries,
        }))
    }

    /// Phase 104 : passe hybride (reflets, AO) ou path tracing temps réel de l'image.
    fn run_ray_traced(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        rts: &super::post::RayTracingSettings,
        f: &RtFrame,
        (hybrid, path): (bool, bool),
        frame: &Frame3d<'_>,
    ) -> (Option<HybridOutput>, bool) {
        let (Some(rt), Some((depth, normal, hdr, size))) = (self.rt.as_mut(), self.post.gbuffer())
        else {
            return (None, false);
        };
        let Some(tlas) = rt.tracer.tlas() else {
            return (None, false);
        };
        let g = GBuffer {
            depth,
            normal,
            hdr,
            size,
        };
        // Capture (image unique) : plus de rayons d'un coup, faute d'historique.
        let capture = !frame.continuous;
        if path {
            let req = PathRequest {
                bounces: rts.path_bounces,
                max_samples: rts.path_max_samples,
                denoise: rts.denoise,
                samples_per_frame: if capture { reference_batch(size) } else { 1 },
                // En temps réel, un échantillon très lumineux isolé reste visible longtemps :
                // il est borné. L'image de référence ne l'est jamais.
                clamp: if capture { 0.0 } else { 64.0 },
                keep: self.reference_hold,
            };
            let Some(reference) = rt.reference.as_ref() else {
                return (None, false);
            };
            let done = rt
                .hybrid
                .run_path(gpu, encoder, (tlas, reference), &g, f, &req, hdr);
            return (None, done);
        }
        if !hybrid {
            return (None, false);
        }
        let req = HybridRequest {
            reflections: rts.reflections,
            ao: rts.ao,
            half_resolution: rts.half_resolution,
            denoise: rts.denoise,
            ao_radius: rts.ao_radius,
            ao_samples: rts.ao_samples,
            reflection_roughness: rts.reflection_roughness,
            rays_multiplier: if capture { 8 } else { 1 },
        };
        let out = rt
            .hybrid
            .run_hybrid(gpu, encoder, (tlas, &rt.tracer.colors), &g, f, &req);
        (out, false)
    }

    /// Phase 104 : ce que le ray tracing a fait à cette image, et les replis utilisés.
    fn ray_tracing_report(
        &self,
        gpu: &GpuContext,
        settings: &PostSettings,
        (shadows, hybrid, path): (bool, Option<&HybridOutput>, bool),
        sun_shadows: bool,
    ) -> RayTracingStats {
        let support = gpu.ray_tracing();
        let rts = &settings.ray_tracing;
        let mut fallbacks = Vec::new();
        let status = if !support.ray_query {
            if rts.enabled {
                fallbacks.push(
                    "ombres : carte d'ombre ; reflets : SSR + sonde ; occlusion : SSAO".to_owned(),
                );
            }
            format!("repli sans ray tracing : {}", support.reason)
        } else if !rts.enabled {
            "ray tracing disponible mais coupé par le réglage (préréglages haut et ultra l'activent)"
                .to_owned()
        } else {
            if rts.path_tracing && !path {
                fallbacks.push(format!(
                    "path tracing : {}",
                    self.reference_error.as_deref().unwrap_or("scène vide")
                ));
            }
            if rts.shadows && !sun_shadows {
                fallbacks.push("ombres : pas de soleil ombré dans la scène".to_owned());
            }
            "ray tracing matériel actif".to_owned()
        };
        let (instances, path_samples, vertex_return) =
            self.rt.as_ref().map_or((0, 0, false), |rt| {
                (
                    rt.tracer.instance_count,
                    rt.hybrid.path_samples(),
                    rt.hybrid.vertex_return(),
                )
            });
        RayTracingStats {
            supported: support.ray_query,
            vertex_return,
            status,
            shadows,
            reflections: hybrid.is_some_and(|h| h.reflections.is_some()),
            ao: hybrid.is_some_and(|h| h.ao.is_some()),
            path_tracing: path,
            denoise: (hybrid.is_some() || path) && rts.denoise,
            trace_size: match (hybrid, path) {
                (Some(h), _) => {
                    let s = self.post.internal_size();
                    if h.half {
                        [s.0.div_ceil(2), s.1.div_ceil(2)]
                    } else {
                        [s.0, s.1]
                    }
                }
                (None, true) => {
                    let s = self.post.internal_size();
                    [s.0, s.1]
                }
                _ => [0, 0],
            },
            instances,
            path_samples: if path { path_samples } else { 0 },
            fallbacks,
        }
    }

    /// Phase 104 : état du ray tracing après la dernière image (outil MCP `get_ray_tracing`).
    #[must_use]
    pub fn ray_tracing_stats(&self) -> &RayTracingStats {
        &self.rt_stats
    }

    /// Phase 24 : vrai si la dernière image a utilisé les ombres ray tracées.
    #[must_use]
    pub fn ray_traced_last_frame(&self) -> bool {
        self.rt_used
    }

    /// Phase 149 : range la scène de l'image de référence dans les tampons du GPU.
    fn prepare_reference(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        order: &[&ModelInstance],
        sun_degrees: f32,
    ) -> Result<(), String> {
        let Some(rt) = self.rt.as_mut() else {
            return Err("ray tracing matériel absent".to_owned());
        };
        let mut list = Vec::with_capacity(rt.tracer.placed.len());
        for placed in &rt.tracer.placed {
            if placed.source == NO_SOURCE {
                let Some((vertices, indices)) = self
                    .maille_proxies
                    .get(&(placed.model & !MAILLE_RAY_KEY))
                    .and_then(|p| p.buffers.as_ref())
                else {
                    return Err(format!("modèle Maille {} sans maillage", placed.model));
                };
                list.push(SceneInstance {
                    mesh: SceneMesh {
                        key: (placed.model, placed.mesh),
                        vertices,
                        indices,
                        texture: None,
                        surface: MeshSurface {
                            base_color: placed.color,
                            metallic: 0.0,
                            roughness: 0.9,
                            emissive: [0.0; 3],
                            texture: None,
                        },
                    },
                    transform: placed.transform,
                    tint: [1.0; 4],
                    material: None,
                    transparent: false,
                    radius: 0.0,
                });
                continue;
            }
            let (Some(instance), Some(model)) = (
                order.get(placed.source as usize),
                self.models.get(placed.model as usize),
            ) else {
                return Err(format!("modèle {} absent de la scène", placed.model));
            };
            let Some(mesh) = model.meshes.get(placed.mesh) else {
                return Err(format!(
                    "maillage {} du modèle {} déchargé de la mémoire vidéo",
                    placed.mesh, placed.model
                ));
            };
            list.push(SceneInstance {
                mesh: SceneMesh {
                    key: (placed.model, placed.mesh),
                    vertices: &mesh.vertices,
                    indices: &mesh.indices,
                    texture: mesh.surface.texture.and_then(|t| model.textures.get(t)),
                    surface: mesh.surface,
                },
                transform: placed.transform,
                tint: instance.tint,
                // Un style par objet peut garder l'aspect du modèle (phase 76).
                material: instance
                    .material
                    .as_ref()
                    .filter(|m| !m.keep_model_color)
                    .map(OverrideGpu::from),
                transparent: placed.transparent,
                radius: model.radius
                    * placed
                        .transform
                        .to_scale_rotation_translation()
                        .0
                        .abs()
                        .max_element(),
            });
        }
        let reference = rt
            .reference
            .get_or_insert_with(|| ReferenceTracer::new(gpu));
        reference.stats.skipped = order
            .iter()
            .filter(|i| {
                self.models.get(i.model.0 as usize).is_some_and(|m| {
                    (0..m.meshes.len()).any(|k| !rt.tracer.has_mesh((i.model.0, k)))
                })
            })
            .count() as u32;
        reference.stats.simplified = order
            .iter()
            .filter_map(|i| i.material.as_ref())
            .filter(|m| !m.matches_reference())
            .count() as u32;
        let background = match &frame.sky {
            Some(_) => Background::Sky(self.nature.uniform(), self.nature.sky_key()),
            None => {
                let [r, g, b, _] = frame.clear_color.map(|c| c as f32);
                Background::Color([r, g, b])
            }
        };
        reference.prepare(
            gpu,
            encoder,
            &list,
            &SceneLight {
                sun: frame.light,
                sun_degrees,
                points: frame.point_lights,
                background,
                snow: frame.sky.map_or(0.0, |s| s.snow_cover),
                time: frame.time,
            },
            rt.tracer.revision(),
        )
    }

    /// Phase 149 : prochaine image dessinée = image de référence, calculée en plusieurs envois
    /// (l'accumulation est gardée d'un dessin à l'autre). À refermer avec `false`.
    pub(crate) fn hold_reference(&mut self, on: bool) {
        self.reference_hold = on;
    }

    /// Phase 149 : ajoute `samples` échantillons à l'image de référence en cours ; vrai s'il en
    /// reste à tracer.
    pub(crate) fn accumulate_reference(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        samples: u32,
    ) -> bool {
        let Some(rt) = self.rt.as_mut() else {
            return false;
        };
        let (Some(reference), Some(tlas)) = (rt.reference.as_ref(), rt.tracer.tlas()) else {
            return false;
        };
        rt.hybrid.accumulate(gpu, encoder, reference, tlas, samples)
    }

    /// Phase 149 : image de référence accumulée (HDR linéaire, RGBA32F).
    pub(crate) fn reference_texture(&self) -> Option<&wgpu::Texture> {
        self.rt.as_ref()?.hybrid.accumulated()
    }

    /// Phase 149 : contenu de la dernière image de référence, ou pourquoi elle manque.
    ///
    /// # Errors
    /// Raison lisible si la scène n'a pas pu être tracée.
    pub fn reference_stats(&self) -> Result<ReferenceStats, String> {
        if let Some(e) = &self.reference_error {
            return Err(e.clone());
        }
        self.rt
            .as_ref()
            .and_then(|rt| rt.reference.as_ref())
            .map(|r| r.stats)
            .ok_or_else(|| "aucune image de référence calculée".to_owned())
    }

    /// Dessine les groupes opaques (`transparent == false`) ou transparents, et les coques
    /// de contour des groupes opaques.
    /// `rt_group` : groupe 0 avec la TLAS ; les groupes du shader du moteur utilisent alors
    /// les pipelines à ombres ray tracées (phase 24).
    fn draw_groups(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
        transparent: bool,
        rt_group: Option<&wgpu::BindGroup>,
        msaa: u32,
    ) {
        let (Some(base), Some([outline, outline_skinned])) = (
            for_samples(&self.base, msaa),
            for_samples(&self.outlines, msaa),
        ) else {
            return;
        };
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let mut compacted = false;
        // Groupe 0 relié seulement quand il change : à chaque liaison de la TLAS, wgpu
        // revérifie toutes ses instances à l'envoi (105 ms par image à 200 000 objets).
        let offset = [slot_offset(MAIN_VIEW)];
        let mut scene_bound: Option<bool> = None;
        let mut bind_scene = |pass: &mut wgpu::RenderPass<'_>, rt: Option<&wgpu::BindGroup>| {
            if scene_bound != Some(rt.is_some()) {
                pass.set_bind_group(0, rt.unwrap_or(&self.groups.scene), &offset);
                scene_bound = Some(rt.is_some());
            }
        };
        for (index, g) in groups
            .iter()
            .enumerate()
            .filter(|(_, g)| g.transparent == transparent)
        {
            let Some(model) = self.models.get(g.model.0 as usize) else {
                continue;
            };
            // Phase 93 : groupe trié sur le GPU → instances compactées, dessin indirect.
            let gpu_drawn = indirect
                .and_then(|w| w.first_entry.get(index).copied().flatten())
                .zip(self.occlusion.as_ref());
            match gpu_drawn {
                Some((_, occlusion)) => {
                    pass.set_vertex_buffer(
                        1,
                        occlusion
                            .instances()
                            .slice(u64::from(g.range.start) * INSTANCE_BYTES..),
                    );
                    compacted = true;
                }
                None if compacted => {
                    pass.set_vertex_buffer(1, self.instances.slice(..));
                    compacted = false;
                }
                None => {}
            }
            let draw = |pass: &mut wgpu::RenderPass<'_>, mesh_index: usize, index_count: u32| {
                match gpu_drawn {
                    // Phase 94 : modèle renvoyé au GPU après le tri, sans entrée indirecte :
                    // dessiné directement depuis le tampon complet (sans occlusion).
                    Some(((_, count), occlusion)) if mesh_index as u32 >= count => {
                        pass.set_vertex_buffer(1, self.instances.slice(..));
                        pass.draw_indexed(0..index_count, 0, g.range.clone());
                        pass.set_vertex_buffer(
                            1,
                            occlusion
                                .instances()
                                .slice(u64::from(g.range.start) * INSTANCE_BYTES..),
                        );
                    }
                    Some(((first, _), occlusion)) => pass.draw_indexed_indirect(
                        occlusion.args(),
                        u64::from(first + mesh_index as u32) * 20,
                    ),
                    None => pass.draw_indexed(0..index_count, 0, g.range.clone()),
                }
            };
            let rt = match (rt_group, &self.rt, g.shader) {
                (Some(group), Some(rt), None) => {
                    for_samples(&rt.pipelines, msaa).map(|set| (group, set))
                }
                _ => None,
            };
            let set = match rt {
                Some((_, set)) => set,
                None => g
                    .shader
                    .and_then(|id| self.custom.get(&id))
                    .and_then(|c| for_samples(&c.pipelines, msaa))
                    .unwrap_or(base),
            };
            for (mesh_index, mesh) in model.level(g.lod).iter().enumerate() {
                let skinned = mesh.skin.is_some();
                if let Some(skin) = &mesh.skin {
                    pass.set_vertex_buffer(2, skin.slice(..));
                }
                // Blend shapes : pipelines « morph » (opaques) ; le verre les ignore.
                let morph = mesh.morph.as_ref().filter(|_| !transparent);
                if let Some(group) = morph {
                    pass.set_bind_group(2, group, &[]);
                }
                let Some(material) = model.materials.get(mesh.material) else {
                    continue;
                };
                bind_scene(pass, rt.map(|(group, _)| group));
                pass.set_bind_group(1, material, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_pipeline(match (morph, skinned) {
                    (Some(_), false) => &set.morph,
                    (Some(_), true) => &set.morph_skinned,
                    (None, _) => set.get(transparent, skinned),
                });
                draw(pass, mesh_index, mesh.index_count);
                if g.outline && !transparent {
                    bind_scene(pass, None);
                    pass.set_pipeline(if skinned { outline_skinned } else { outline });
                    draw(pass, mesh_index, mesh.index_count);
                }
            }
        }
    }

    /// État de Vitrail (transparence sans tri, phase 75) à la dernière image avec des
    /// objets transparents.
    #[must_use]
    pub fn vitrail_stats(&self) -> super::VitrailStats {
        self.vitrail.stats()
    }

    /// Charge (ou recharge à chaud) un shader de matériau : `source` définit
    /// `fn surface(s: Surface) -> Surface`. Un même `name` garde le même identifiant.
    ///
    /// # Errors
    /// [`RenderError::Shader`] : WGSL invalide (ligne et colonne dans le fichier). L'ancienne
    /// version du shader reste alors en service.
    pub fn set_material_shader(
        &mut self,
        gpu: &GpuContext,
        name: &str,
        source: &str,
    ) -> Result<ShaderId, RenderError> {
        se_shader::check(source).map_err(|e| RenderError::Shader {
            name: name.to_owned(),
            message: e.to_string(),
        })?;
        let module = pbr_module(
            &gpu.device,
            &format!("se_render.material:{name}"),
            Some(source),
        );
        // Un jeu de pipelines pour chaque nombre d'échantillons déjà utilisé.
        let pipelines = self
            .base
            .iter()
            .map(|(samples, _)| {
                let set = pbr_set(
                    &gpu.device,
                    (
                        &self.pbr_layout,
                        &self.pbr_morph_layout,
                        &self.pbr_glass_layout,
                    ),
                    &module,
                    *samples,
                );
                (*samples, set)
            })
            .collect();
        let id = self
            .custom
            .iter()
            .find(|(_, c)| c.name == name)
            .map_or(ShaderId(self.custom.len() as u32 + 1), |(id, _)| *id);
        self.custom.insert(
            id,
            CustomShader {
                name: name.to_owned(),
                module,
                pipelines,
            },
        );
        Ok(id)
    }

    /// Identifiant d'un shader de matériau déjà chargé.
    #[must_use]
    pub fn material_shader(&self, name: &str) -> Option<ShaderId> {
        self.custom
            .iter()
            .find(|(_, c)| c.name == name)
            .map(|(id, _)| *id)
    }

    /// Nombre d'émetteurs de particules gardés sur le GPU.
    #[must_use]
    pub fn particle_emitter_count(&self) -> usize {
        self.effects.emitter_count()
    }

    fn check_shaders(&self, instances: &[ModelInstance]) -> Result<(), RenderError> {
        for instance in instances {
            if let Some(id) = instance.material.and_then(|m| m.shader)
                && !self.custom.contains_key(&id)
            {
                let mut names: Vec<&str> = self.custom.values().map(|c| c.name.as_str()).collect();
                names.sort_unstable();
                return Err(RenderError::Shader {
                    name: format!("#{}", id.0),
                    message: format!(
                        "shader non chargé ; shaders chargés : {}",
                        if names.is_empty() {
                            "aucun".to_owned()
                        } else {
                            names.join(", ")
                        }
                    ),
                });
            }
        }
        Ok(())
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
        // Un emplacement de vue (décalage dynamique) par passe.
        assert_eq!(std::mem::size_of::<SceneUniform>(), 208);
        assert!(std::mem::size_of::<SceneUniform>() as u64 <= SLOT_STRIDE);
        assert_eq!(std::mem::size_of::<MorphInfo>(), 272);
    }

    #[test]
    fn shadowed_lights_keep_their_slot_and_nearest_win() {
        let light = |x: f32| PointLight {
            position: Vec3::new(x, 2.0, 0.0),
            range: 5.0,
            ..PointLight::default()
        };
        let camera = Camera3d::look_at(Vec3::new(0.0, 5.0, 60.0), Vec3::ZERO);
        let frustum = Frustum::from_view_proj(camera.projection(1.0) * camera.view());
        let mut slots = [None; MAX_SHADOWED_POINT_LIGHTS];
        let all: Vec<PointLight> = [-25.0, -10.0, 0.0, 10.0, 20.0].map(light).to_vec();
        let refs: Vec<(usize, &PointLight)> = all.iter().enumerate().collect();
        let first = select_shadowed_lights(&refs, (camera.position, &frustum), 4, &mut slots);
        assert_eq!(first.len(), 4);
        // La plus proche (x = 0) a l'importance maximale ; la plus lointaine (x = −25)
        // est laissée sans ombre.
        assert!(first.iter().any(|&(i, p)| i == 2 && (p - 1.0).abs() < 1e-6));
        assert!(!first.iter().any(|&(i, _)| i == 0));
        // Liste réordonnée : chaque lumière garde son emplacement.
        let mut shuffled = refs.clone();
        shuffled.reverse();
        let second = select_shadowed_lights(&shuffled, (camera.position, &frustum), 4, &mut slots);
        for (slot, &(i, _)) in first.iter().enumerate() {
            let (j, _) = second[slot];
            assert_eq!(
                refs[i].1.position, shuffled[j].1.position,
                "emplacement {slot}"
            );
        }
    }
}
