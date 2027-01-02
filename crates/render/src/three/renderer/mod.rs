//! Moteur de rendu 3D : modèles sur le GPU, passe d'ombre, passe PBR en HDR, post-traitement.

mod bindings;
mod caustics_pass;
mod draw;
mod feeds;
mod flesh_cache;
mod frame;
mod hlod_pass;
mod instance_list;
mod instances;
mod level_change;
mod lights;
mod materials;
mod model;
mod occlusion_pass;
mod origin;
pub(in crate::three) mod parallel;
mod passes;
mod prep_cache;
mod rays;
mod readiness;
mod reference_pass;
mod setup;
mod skin_pass;
mod sky_alone;
mod sort_view;
mod steady;
mod strands_pass;
mod streaming;
mod velocity;
mod views;
mod volumes;

use crate::three::pipelines::RenderPipeline;
use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;
use std::sync::Arc;

use glam::{DVec3, Mat3, Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::three::budget::{BudgetController, apply_level, far_update_period, image_time};
use crate::three::cells::Cells;
use crate::three::crowd_gpu::{CrowdBuilder, CrowdModel, CrowdRenderer};
use crate::three::cull::{CullGrid, Frustum, SizeTest, Sphere, ViewCounts};
use crate::three::effects::{
    DecalInstance, EffectsInput, EffectsRenderer, GroundPatch, Obstacle, ParticleSystem,
    StyleSettings,
};
use crate::three::fineness::Fineness;
use crate::three::grains::{
    GrainFrame, GrainMatter, GrainPool, GrainRenderer, GrainRoom, GrainView,
};
use crate::three::hlod::{self, HlodCache, HlodSource, PendingGrid};
use crate::three::ies::LightProfile;
use crate::three::lamp::{LampTable, LightProfileId, MAX_PROFILES};
use crate::three::lighting::{
    self, CascadeAnchors, MAX_CASCADES, MAX_GI_PROBES, MAX_POINT_LIGHTS, MAX_SHADOWED_POINT_LIGHTS,
    PointLight, ProbeGrid, ReflectionProbe,
};
use crate::three::lights_gpu::{
    ALL_SHADOW_SLOTS, COVER_SLOT, DepthArray, ENV_VIEW_BASE, EnvCube, GI_CAPTURE_SIZE, GI_CHUNK,
    GiCapture, LightsUniform, MAIN_VIEW, OCCLUDER_SLOT, POINT_SHADOWS, PointLightRaw, SH_FORMAT,
    SLOT_STRIDE, SUN_SHADOWS, SUN_TINT_FORMAT, TintArray, VIEW_SLOTS, fullscreen_pipeline,
    gi_view_slot, piece_slot, point_shadow_slot, slot_buffer, write_slots,
};
use crate::three::living::{LivingLook, Nature};
use crate::three::lueur::{
    self, LueurBindings, LueurLayout, LueurLight, LueurRenderer, LueurStats, MeshField,
};
use crate::three::material::{
    MaterialOverride, OverrideGpu, ShaderId, ShadingModel, SurfacePattern,
};
use crate::three::myriade::{self, ClusterLight, MyriadeGpu, MyriadeParams, MyriadeStats};
use crate::three::rubble::{RubbleFrame, RubblePool, RubbleRenderer, RubbleRoom, RubbleView};
use crate::three::silhouette::{is_solid, silhouettes};
use crate::three::simplify::{LodBuild, LodLevel, build_lods};
use crate::three::swarm::SwarmRenderer;
use crate::three::volume::VolumeSystem;

use crate::error::format_ids;
use crate::three::clouds::{CloudRenderer, CloudScene, data_source};
use crate::three::cover::{self, CoverMap, CoverView};
use crate::three::maille::{MailleModelId, MailleRenderer, MailleView};
use crate::three::massive::{FieldId, FieldSettings, MassiveRenderer, ScatterInstance};
use crate::three::nature::{
    FoliageParams, GrassPatch, LiquidKinds, LiquidRenderer, LiquidTargets, NatureRenderer, Reuse,
    SeaEye, Sky, TankSurface, WaterSurface,
};
use crate::three::occlusion::{
    self, ArgEntry, Candidate, INSTANCE_BYTES, Occlusion, OcclusionCounts, OcclusionInput,
};
use crate::three::pipelines::{BackgroundWork, Later};
use crate::three::post::{
    AntiAliasing, HDR_FORMAT, PostFrame, PostProcessor, PostSettings, Quality, SceneWrite,
    ShadowFilter, ViewHistory, scene_targets, taa_jitter,
};
use crate::three::profile::{
    CpuTimer, EARLY_SUBMIT_STAGE, GpuTimer, PassTime, RenderProfile, SUBMIT_STAGE,
};
use crate::three::rain::{RainInput, RainRenderer};
use crate::three::raytrace::{
    HybridOutput, HybridRequest, HybridTracer, NO_SOURCE, PathRequest, RayScene, RayTracer,
    RayTracingStats, RtFrame, TraceInstance,
};
use crate::three::reference::{
    Background, MeshMaps, MeshSurface, ReferenceStats, ReferenceTracer, SceneInstance, SceneLight,
    SceneMaps, SceneMesh, SkyTable, TracePrograms, TraceRequest,
};
use crate::three::residency::{
    ModelNeed, ResidencyAction, ResidencyLimits, ResidencyPlanner, StreamingStats, image_pyramid,
};
use crate::three::shadow_cache::{
    CachePolicy, ShadowCache, ShadowDecision, ShadowKind, ShadowRequest, Signature,
};
use crate::three::shadow_pages::{Caster, PAGE, PageMap, PageStep, PageWindow, PageWork, Redraw};
use crate::three::upscale::{UpscaleMode, Upscaler, Upscaling};
use crate::three::vault::{SkyGroups, Vault, VaultInput};
use crate::three::wind_map::{WindBuffer, WindMap};
use crate::three::{
    AlphaMode, Camera3d, CrowdAgent, CrowdModelId, DetailVertex, DirectionalLight, ModelData,
    Skeleton, SkinVertex, Vertex3d,
};
use crate::{GpuContext, ImageData, RenderError};

pub(crate) use bindings::CLOUD_BINDINGS;
use bindings::*;
pub use frame::*;
pub use instance_list::{InstanceList, Unchanged};
use instances::WantedPose;
use lights::*;
use materials::*;
pub(crate) use materials::{noted_source, pbr_source};
use model::*;
pub use model::{MAX_MORPH_TARGETS, ModelPrep, PartDetail};
pub(crate) use model::{MaterialUniform, upload_rgba_format};
pub use origin::{ORIGIN_REACH, ORIGIN_STEP, render_origin};
pub(crate) use parallel::BackgroundJob;
use parallel::*;
use passes::*;
use rays::*;
pub(crate) use reference_pass::reference_batch;
pub use sky_alone::SkyRender;
pub use sort_view::{Fate, SortReport};
pub use streaming::ModelMemory;
pub use velocity::Mover;
use velocity::VelocityPass;
pub(crate) use velocity::{MotionHistory, VELOCITY_FORMAT};
use views::*;

/// Format du tampon de profondeur (caméra et carte d'ombre).
pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Côté par défaut d'une cascade d'ombre du soleil, en pixels (réglable par
/// `PostSettings::shadows.resolution`).
pub const SHADOW_MAP_SIZE: u32 = 2048;

/// Phase 97 : avec la soumission anticipée, l'écart entre le lot de Lueur et le lot
/// principal est du temps où le GPU attend le CPU, pas du travail : il ne compte pas dans
/// le temps GPU de l'image (il reste visible dans les passes).
fn busy_gpu_ms(passes: &[PassTime], total: f32) -> f32 {
    let idle: f32 = passes
        .iter()
        .filter(|p| p.name == EARLY_WAIT_PASS || p.name == HALF_WAIT_PASS)
        .map(|p| p.ms)
        .sum();
    (total - idle).max(0.0)
}

/// Nom de la marque qui suit le lot soumis en avance (attente du CPU).
const EARLY_WAIT_PASS: &str = "attente du CPU (Lueur soumis en avance)";
use super::profile::HALF_WAIT_PASS;

/// Rendu 3D : PBR étendu (phase 23), une lumière directionnelle avec ombre, pipeline HDR
/// et post-traitement (phase 19).
pub struct Renderer3d {
    /// Ombres des matières découpées (statique, avec squelette), créées avec la première.
    cut_shadow: Option<[RenderPipeline; 2]>,
    /// Un modèle chargé a des cartes ou des couleurs de sommets.
    detail_used: bool,
    /// Un modèle chargé a de la peau, des yeux ou des cheveux (phase 193).
    living_used: bool,
    /// Un modèle chargé a un relief creusé.
    relief_used: bool,
    /// Les réglages de l'image montrent ce relief.
    relief_on: bool,
    map_sampler: wgpu::Sampler,
    base_module: wgpu::ShaderModule,
    /// Pipelines PBR du moteur.
    base: PbrSets,
    /// Coques de contour (statique, avec squelette) par nombre d'échantillons MSAA.
    outlines: Vec<(u32, [RenderPipeline; 2])>,
    post: PostProcessor,
    detected: Quality,
    pbr_layout: wgpu::PipelineLayout,
    target_format: wgpu::TextureFormat,
    custom: HashMap<ShaderId, CustomShader>,
    overrides: wgpu::Buffer,
    override_capacity: usize,
    /// Cartes d'usure des objets (phase 206), au début de `overrides`.
    wear: super::wear::WearArena,
    effects: EffectsRenderer,
    /// Phase 144 : créé au premier panneau d'interface placé dans la scène.
    panels: Option<crate::three::PanelRenderer>,
    /// Tampons des caméras montrées dans les panneaux, dans l'ordre des panneaux.
    feed_histories: Vec<ViewHistory>,
    style_target: Option<StyleTarget>,
    upscaler: Upscaler,
    shadow_pipeline: RenderPipeline,
    skinned_shadow_pipeline: RenderPipeline,
    /// Ombre d'un maillage à blend shapes : sans os, avec os.
    morph_shadow_pipelines: [RenderPipeline; 2],
    pbr_morph_layout: wgpu::PipelineLayout,
    /// Phase 75 : scène + matériau + groupe 2 de Vitrail (pipelines transparents).
    pbr_glass_layout: wgpu::PipelineLayout,
    /// Phase 75 : transparence sans tri.
    vitrail: crate::three::vitrail::Vitrail,
    /// Phase 123 : fumée et feu volumétriques.
    volumes: crate::three::volume::VolumeRenderer,
    /// Lumières des flammes de l'image.
    volume_lights: Vec<PointLight>,
    morph_layout: wgpu::BindGroupLayout,
    morph_weights: wgpu::Buffer,
    morph_weight_capacity: usize,
    scene_layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    joints: wgpu::Buffer,
    /// Peaux déformées déjà calculées, rangées après les os.
    flesh: flesh_cache::FleshCache,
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
    /// Teinte du soleil derrière les objets transparents (1×1 : aucun, ou ombres par rayons).
    sun_tint: TintArray,
    sun_tint_pipelines: [RenderPipeline; 2],
    /// Vident un morceau de carte, d'ombre puis de teinte, avant de le redessiner.
    shadow_wipes: [RenderPipeline; 2],
    /// Cascades du soleil dans `sun_shadows`. Avec les ombres par rayons, autant de couches
    /// suivent : les objets animés seuls, que les rayons ne voient pas.
    sun_cascades: u32,
    point_shadows: DepthArray,
    /// Ce qui abrite de la pluie et de la neige.
    cover: CoverMap,
    /// Phase 194 : pluie et gerbes.
    rain: RainRenderer,
    sh_view: wgpu::TextureView,
    /// Lumière précalculée du décor.
    baked: crate::three::baked::BakedGpu,
    _sh_texture: wgpu::Texture,
    env: Option<EnvCube>,
    dummy_cube: wgpu::TextureView,
    _dummy_cube_texture: wgpu::Texture,
    env_sampler: wgpu::Sampler,
    /// Pipelines PBR des captures de sondes (statique, avec squelette) : une seule cible
    /// HDR, sans MSAA.
    capture_pipelines: [Later<RenderPipeline>; 2],
    gi_capture: Option<GiCapture>,
    gi_project: RenderPipeline,
    gi_project_layout: wgpu::BindGroupLayout,
    gi_params: wgpu::Buffer,
    env_mip: RenderPipeline,
    env_mip_layout: wgpu::BindGroupLayout,
    gi_grid: Option<ProbeGrid>,
    /// Phase 121 : numéro de forme de chaque lampe de l'image.
    lamp_shapes: Vec<u32>,
    /// Profils mesurés chargés.
    light_profiles: Vec<LightProfile>,
    gi_cursor: u32,
    env_position: Option<Vec3>,
    /// Place demandée pour la sonde, avant de l'écarter des objets, et boîtes qui la contiennent.
    env_wanted: Vec3,
    env_boxes: u32,
    env_cursor: usize,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    _white_texture: wgpu::Texture,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    models: Vec<GpuModel>,
    /// Chemin foule (phase 33), créé au premier modèle de foule.
    crowd: Option<CrowdRenderer>,
    /// Nuées et bancs (phase 199).
    swarm: Option<SwarmRenderer>,
    /// Phase 176 : grains de sable, de neige et de boue près du joueur.
    grains: Option<GrainRenderer>,
    /// Phase 174 : gravats calculés par la carte graphique.
    rubble: Option<RubbleRenderer>,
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
    /// Phase 151 : la dernière image a été entièrement éclairée par rayons, sans objet inconnu.
    path_covers: bool,
    /// Vue posée en « ultra » : empreinte de ce que les rayons ne voient pas, et images de suite
    /// où elle n'a pas changé.
    unseen: Option<(u64, u32)>,
    /// Phase 97 : Lueur est parti au GPU dans un lot à part dans la dernière image.
    early_submitted: bool,
    massive: MassiveRenderer,
    /// Géométries à envoyer ensemble, entre `open_parcel` et `send_parcel`.
    parcel: Option<model::Parcel>,
    /// Phase 105 : un modèle vient d'être chargé, les rangs sont à refaire.
    ranks_dirty: bool,
    /// Phase 92 : carrés lointains fusionnés (HLOD) et leurs modèles.
    hlod: HlodCache,
    /// Phase 105 : tampons du tri des instances, gardés d'une image à l'autre.
    instance_scratch: InstanceScratch,
    /// Ce qui est su des objets depuis l'image d'avant.
    steady: steady::Steady,
    /// Phase 92 : carrés fusionnés dessinés et objets qu'ils remplacent (dernière image).
    hlod_stats: (u32, u32),
    /// Rendu hors écran : attend tout ce qui se prépare (pipelines, fusions du décor lointain),
    /// pour que les mêmes images donnent le même résultat. Une fenêtre n'attend rien.
    pub(crate) patient: bool,
    /// Éditeur : tant que les pipelines du décor lui-même manquent, la vue reste vide au lieu de
    /// figer la fenêtre. [`Self::waits_shaders`] dit que des objets attendent.
    pub show_when_ready: bool,
    /// Des objets de la dernière image attendent leurs pipelines.
    objects_wait: bool,
    /// Phase 220 : plus grande échelle de rendu permise, pour borner la durée d'une image. Le
    /// reste est agrandi jusqu'à la taille demandée.
    pub scale_cap: Option<f32>,
    /// Phase 173 : un rendu hors écran compile aussi l'éclairage ultra taillé pour la scène avant
    /// de la dessiner (jusqu'à quelques minutes la première fois) ; sinon, il garde le programme
    /// général, dont l'image est la même. Pour les bancs qui mesurent des temps.
    pub fit_light_now: bool,
    /// Phase 72 : géométrie virtualisée.
    maille: MailleRenderer,
    /// Phase 73 : doubles des modèles Maille (champ de Lueur, géométrie du ray tracing).
    maille_proxies: BTreeMap<u32, MailleRays>,
    nature: NatureRenderer,
    /// Phase 159 : nuages du ciel vivant et leur ombre.
    clouds: CloudRenderer,
    /// Phase 106 : ciel et nuages repris d'une image à l'autre.
    vault: Vault,
    /// Vent local (phase 158).
    wind: WindBuffer,
    /// Phase 153 : créé à la première image qui contient un liquide.
    liquid: Option<LiquidRenderer>,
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
    /// Ce que les cascades de cette image suivent en plus de la caméra.
    cascade_anchors: CascadeAnchors,
    /// Phase 95 : lumière (position, portée) de chaque emplacement d'ombre ponctuelle à
    /// l'image précédente (une lumière garde son emplacement, donc son cache).
    point_slots: [Option<(Vec3, f32)>; MAX_SHADOWED_POINT_LIGHTS],
    /// Phase 93 : occlusion Hi-Z et dessin indirect (GPU avec calcul et dessin indirect).
    occlusion: Option<Occlusion>,
    /// Tri montré d'ailleurs (`sort_view`) : créé à la première demande.
    sort_occlusion: Option<Box<Occlusion>>,
    /// Phase 93 : pré-passe de profondeur des occulteurs (sans biais), par nombre
    /// d'échantillons MSAA.
    occluder_pipelines: Vec<(u32, RenderPipeline)>,
    /// Profondeur seule des objets opaques, par nombre d'échantillons (`Culling::depth_first`).
    /// Dans l'ordre : objets pleins, feuillages découpés (`fs_cut`), peau et mèches sur leurs os, visages
    /// à expressions, vêtements.
    depth_pipelines: Vec<(u32, [RenderPipeline; 5])>,
    shadow_shader: wgpu::ShaderModule,
    shadow_pipeline_layout: wgpu::PipelineLayout,
    /// Phase 120 : MSAA pour lequel tous les pipelines sont prêts ou prévus.
    prepared_msaa: Option<u32>,
    /// Pipelines prévus : matières à cartes, nombre de shaders du jeu.
    prepared_kinds: (bool, bool, usize, bool),
    /// Pipelines créés à côté du jeu ; `background_planned` : il en reste à lancer.
    background: BackgroundWork,
    background_planned: bool,
    /// Variantes des matières que la scène ne montrait pas à l'ouverture (`readiness`) ;
    /// `spare_planned` : elles restent à lancer.
    spare: BackgroundWork,
    spare_planned: bool,
    /// Réglages dont les variantes utiles sont lancées, avec celles des modèles chargés à ce
    /// moment-là, et MSAA dont tous les liquides le sont.
    spare_sources: Vec<(readiness::Source, readiness::Kinds)>,
    spare_liquids: Vec<u32>,
    /// La dernière image a dessiné ses matières avec les ombres par rayons. Le réglage ne suffit
    /// pas : la nuit, sans ombre du soleil ni d'une lampe, elles s'en passent.
    drawn_rays: bool,
    /// La dernière image a cherché le soleil renvoyé par les vitres ([`RtState::pane_pipelines`]).
    drawn_panes: bool,
    /// Pipelines de l'image d'avant, et les réglages qui les ont choisis.
    drawn_source: Option<(
        readiness::Source,
        crate::RayTracingSettings,
        crate::Relief,
        u32,
    )>,
    /// Phase 120 : image de chargement (première image, capture) : compiler y est normal.
    loading_frame: bool,
    /// Image de préparation ([`Self::warm_up`]) : elle a le droit de compiler.
    warming: bool,
    /// Morceaux finis de cette image de préparation.
    warm_parts: Vec<wgpu::CommandBuffer>,
    /// Première moitié de l'image, à envoyer à part pour montrer la précédente au milieu.
    first_half: Option<wgpu::CommandBuffer>,
    /// Couper en deux l'image qui s'enregistre.
    halving: bool,
    /// L'image créée s'ajoute après [`Self::draw`] : la mesure finit à l'envoi.
    more_to_come: bool,
    /// Travail de cette première moitié (ms), d'après la dernière image mesurée ; 0 : inconnu.
    first_half_ms: f32,
    /// Phase 120 : images continues figées par une création de pipeline.
    pipeline_stutters: u32,
    /// Phase 93 : images continues restantes sans occlusion (elle ne cachait presque rien).
    occlusion_pause: u32,
    /// Phase 94 : mémoire vidéo des modèles sous budget.
    residency: ResidencyPlanner,
    /// Phase 94 : copie en mémoire vive de chaque modèle (pour le renvoyer au GPU après
    /// un déchargement) ; `None` = modèle chargé sans streaming (jamais déchargé).
    sources: Vec<Option<ModelSource>>,
    /// Phase 172 : images communes à plusieurs modèles.
    shared_images: model::SharedImages,
    /// Phase 94 : streaming actif à la dernière image (garde les copies des modèles
    /// chargés ensuite).
    streaming_on: bool,
    /// Images compressées déjà reprises (voir `lighten_models`).
    lightened: u64,
    /// Phase 94 : horloge des images (somme des `dt`), en secondes.
    clock: f64,
    /// Phase 94 : budget de mémoire vidéo des modèles de la dernière image, en octets
    /// (sert aux modèles chargés avant l'image suivante).
    stream_budget: u64,
    /// Phase 94 : qualité automatique selon le budget de temps.
    budget: BudgetController,
    /// Phase 184 : palier montré, et textures du suivant.
    level_change: level_change::LevelChange,
    /// Phase 131 : vue d'écran partagé en cours et nombre de vues de l'image.
    split: (usize, usize),
    /// Les liquides arrêtés gardent leur couleur d'une image à l'autre.
    keeps_liquids: bool,
    /// Caméra d'un panneau en cours de dessin, dans une partie : elle est éclairée par ce que
    /// l'image principale a déjà calculé (Lueur, sondes), sans rien y changer.
    borrows_light: bool,
    /// L'image principale tient à jour les sondes de lumière, et la sonde de reflets. Sinon (tout
    /// lancer de rayons), les caméras des panneaux tiennent les leurs.
    main_probes: [bool; 2],
    /// Phase 131 : historique des vues qui ne sont pas en cours (vide sans écran partagé).
    view_histories: Vec<ViewHistory>,
    /// Phase 124 : passe de vitesse des objets.
    velocity: Option<VelocityPass>,
    /// Images créées entre deux vraies, si le jeu en demande.
    between: Option<crate::three::between::Between>,
    /// Étalement sous la peau (phase 193), créé au premier visage proche.
    skin: Option<skin_pass::SkinPass>,
    /// Cheveux éclairés une fois par pixel (phase 193), créés aux premières mèches.
    strands: Option<strands_pass::StrandsPass>,
    /// Phase 113 : origine de la dernière image.
    origin: DVec3,
}

impl Renderer3d {
    /// Prépare (ou oublie) la création d'images entre deux vraies. Les vitesses des objets sont
    /// alors calculées à chaque image, même sans anticrénelage temporel.
    pub fn set_frame_creation(&mut self, gpu: &GpuContext, on: bool) {
        if on != self.between.is_some() {
            self.between =
                on.then(|| crate::three::between::Between::new(&gpu.device, self.target_format));
        }
    }

    /// Images créées demandées par [`Self::set_frame_creation`].
    #[must_use]
    pub fn creates_frames(&self) -> bool {
        self.between.is_some()
    }

    /// Texture où dessiner la vraie image qui commence, quand des images sont créées : la donner à
    /// [`Self::draw`] à la place de l'écran.
    pub fn real_target(&mut self, gpu: &GpuContext, size: (u32, u32)) -> Option<wgpu::TextureView> {
        let between = self.between.as_mut()?;
        Some(between.target(&gpu.device, size))
    }

    /// Coupe en deux le travail de la prochaine image : voir [`Self::take_first_half`].
    pub fn cut_in_half(&mut self) {
        self.halving = true;
        self.more_to_come = true;
    }

    /// Première moitié de l'image que [`Self::draw`] vient d'enregistrer, demandée par
    /// [`Self::cut_in_half`] : à envoyer à la carte graphique avant le reste ([`Self::submit`]). Une image
    /// présentée entre les deux s'affiche au milieu du travail, même si la carte ne s'arrête jamais.
    /// Rend aussi le temps que la carte devrait y passer (ms, 0 si inconnu).
    pub fn take_first_half(&mut self) -> Option<(wgpu::CommandBuffer, f32)> {
        self.halving = false;
        self.first_half.take().map(|h| (h, self.first_half_ms))
    }

    /// Dessine dans `target` l'image du milieu entre les deux dernières vraies. `false` si elles ne
    /// se suivent pas : rien n'est dessiné.
    pub fn draw_created(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
    ) -> bool {
        self.between
            .as_ref()
            .is_some_and(|b| b.create(&gpu.device, encoder, target))
    }

    /// Copie la dernière vraie image dans `target`.
    pub fn draw_real(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
    ) {
        if let Some(between) = &self.between {
            between.copy(&gpu.device, encoder, target);
        }
    }

    /// Phase 121 : charge la répartition de lumière d'un luminaire (fichier IES) ; `None` quand
    /// [`MAX_PROFILES`] profils sont déjà chargés.
    pub fn add_light_profile(
        &mut self,
        gpu: &GpuContext,
        profile: LightProfile,
    ) -> Option<LightProfileId> {
        let id = LightProfileId(self.light_profiles.len() as u32);
        if self.light_profiles.len() == MAX_PROFILES {
            return None;
        }
        self.myriade.write_profile(&gpu.queue, id, &profile.table);
        self.light_profiles.push(profile);
        Some(id)
    }

    /// Numéro de ce moteur de rendu : celui qui le remplace après une panne de la carte graphique
    /// n'a plus aucune carte d'usure.
    #[must_use]
    pub fn wear_id(&self) -> u64 {
        self.wear.id
    }

    /// Écrit la carte d'usure de la place `slot` (phase 206), que
    /// [`crate::MaterialOverride::wear`] désigne. Une place est gardée jusqu'à la prochaine
    /// écriture ; les numéros se suivent depuis 0 et se réutilisent.
    pub fn set_wear(&mut self, slot: u32, skin: &super::wear::WearSkin) {
        self.wear.set(slot, skin);
    }

    /// Remplace un profil déjà chargé (fichier modifié).
    pub fn set_light_profile(
        &mut self,
        gpu: &GpuContext,
        id: LightProfileId,
        profile: LightProfile,
    ) {
        if let Some(slot) = self.light_profiles.get_mut(id.0 as usize) {
            self.myriade.write_profile(&gpu.queue, id, &profile.table);
            *slot = profile;
        }
    }

    /// Profil chargé par [`Self::add_light_profile`].
    #[must_use]
    pub fn light_profile(&self, id: LightProfileId) -> Option<&LightProfile> {
        self.light_profiles.get(id.0 as usize)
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

    /// Ce que la dernière image a fait de la lumière précalculée, et pourquoi.
    #[must_use]
    pub fn baked_status(&self) -> &crate::three::BakedStatus {
        &self.baked.status
    }

    /// Phase 70 : champ de distance calculé au chargement d'un modèle (`None` : modèle
    /// animé ou sans triangle).
    #[must_use]
    pub fn lueur_field(&self, id: ModelId) -> Option<&crate::three::lueur::MeshField> {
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

    /// Phase 131 : choisit la vue d'écran partagé que le prochain [`Self::draw`] dessine.
    /// Chaque vue garde son historique (TAA, exposition, flou de mouvement). `count` = 1 :
    /// plein écran, les historiques des autres vues sont libérés.
    ///
    /// À plus d'une vue, ce qui suit une seule caméra est remplacé : Lueur laisse la place aux
    /// sondes de lumière de la scène (communes à tous), et les cartes d'ombre du soleil sont
    /// redessinées pour chaque vue. Soumettre chaque vue à part : les tampons sont partagés.
    pub fn select_view(&mut self, index: usize, count: usize) {
        let count = count.max(1);
        let index = index.min(count - 1);
        let (current, before) = self.split;
        if current != index {
            let len = count.max(before).max(current + 1);
            self.view_histories.resize_with(len, ViewHistory::default);
            self.post.swap_history(&mut self.view_histories[current]);
            self.post.swap_history(&mut self.view_histories[index]);
        }
        if count == 1 {
            self.view_histories.clear();
        } else {
            self.view_histories.truncate(count);
        }
        self.vault.keep_views(count.max(2));
        if before != count || current != index {
            // Pyramide de profondeur, cartes d'ombre : elles suivaient l'autre caméra.
            self.maille.invalidate_hzb();
            self.shadow_cache.clear();
        }
        self.split = (index, count);
    }

    /// Phase 144 : dessine le contenu d'un panneau placé dans la scène (nouveau si `id` est
    /// absent). À appeler quand il change ; il est ensuite posé par
    /// [`super::Frame3d::panels`]. `renderer` : moteur de sprites de la même cible.
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si un sprite référence une texture non chargée.
    pub fn update_panel(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut crate::SpriteRenderer,
        id: Option<crate::three::PanelId>,
        size: (u32, u32),
        content: (&crate::Camera2d, &[crate::Sprite]),
    ) -> Result<crate::three::PanelId, RenderError> {
        let format = self.target_format;
        self.panels
            .get_or_insert_with(|| crate::three::PanelRenderer::new(&gpu.device, format))
            .update(gpu, renderer, id, size, content)
    }

    /// Phase 210 : ouverture, pose, sensibilité et mise au point de la dernière image, si elle a
    /// été prise par un appareil réel ([`PostSettings::camera`]). Attend la carte graphique.
    #[must_use]
    pub fn camera_reading(&self, gpu: &GpuContext) -> Option<crate::CameraReading> {
        self.post.camera_reading(gpu)
    }

    /// Réglages de post-traitement réellement appliqués à la dernière image (après bornage
    /// et ajustement du MSAA aux capacités du GPU).
    #[must_use]
    pub fn last_post_settings(&self) -> &PostSettings {
        &self.post.last_settings
    }

    /// Phase 124 : marge des hautes lumières sur un écran HDR, en multiples du blanc de
    /// l'interface. Sans effet si le moteur n'a pas été créé pour une cible `Rgba16Float`.
    pub fn set_hdr_headroom(&mut self, headroom: f32) {
        self.post.set_headroom(headroom);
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
        self.crowd_or_new(gpu).load_model(gpu, name, lods)
    }

    /// De quoi préparer des modèles de foule sur un autre fil, sans figer l'image.
    pub fn crowd_builder(&mut self, gpu: &GpuContext) -> CrowdBuilder {
        let builder = self.crowd_or_new(gpu).builder();
        if self.prepared_msaa.is_none() {
            // Avant la première image, c'est du chargement, pas une saccade.
            crate::three::pipelines::take();
        }
        builder
    }

    /// Ajoute un modèle préparé avec [`Self::crowd_builder`].
    pub fn add_crowd_model(&mut self, gpu: &GpuContext, model: CrowdModel) -> CrowdModelId {
        self.crowd_or_new(gpu).add_model(model)
    }

    fn crowd_or_new(&mut self, gpu: &GpuContext) -> &mut CrowdRenderer {
        self.crowd
            .get_or_insert_with(|| CrowdRenderer::new(gpu, &self.scene_layout, &self.shadow_layout))
    }

    /// Phase 176 : avance d'une image les grains de la zone `key` et les montre jusqu'à
    /// [`Self::drop_grains`]. Faux si cette carte graphique ne peut pas les calculer, ou tant que
    /// ses shaders se préparent : le sol reste alors un simple relief.
    pub fn advance_grains(
        &mut self,
        gpu: &GpuContext,
        key: u64,
        (matter, room): (GrainMatter, GrainRoom),
        view: &GrainView,
        frame: &GrainFrame<'_>,
    ) -> bool {
        let samples = self.prepared_msaa.unwrap_or(1);
        let grains = self.grains.get_or_insert_with(|| {
            GrainRenderer::new(&gpu.device, &self.scene_layout, &self.material_layout)
        });
        grains.ensure_samples(&gpu.device, samples);
        let wait = self.patient || self.loading_frame;
        if !wait {
            let mut jobs = Vec::new();
            grains.plan(&mut jobs);
            self.spare.first(jobs);
        }
        grains.advance(gpu, (key, wait), (matter, room), view, frame)
    }

    /// Phase 188 : montre des grains déjà placés (un essai enregistré), de volume `volume` (m³),
    /// jusqu'à [`Self::drop_grains`]. `places` part de `view.corner` ; `None` : rien n'a bougé.
    pub fn place_grains(
        &mut self,
        gpu: &GpuContext,
        key: u64,
        volume: f32,
        view: &GrainView,
        places: Option<&[Vec3]>,
    ) {
        let samples = self.prepared_msaa.unwrap_or(1);
        let grains = self.grains.get_or_insert_with(|| {
            GrainRenderer::new(&gpu.device, &self.scene_layout, &self.material_layout)
        });
        grains.ensure_samples(&gpu.device, samples);
        grains.place(gpu, key, volume, view, places);
    }

    /// Phase 188 : garde l'état présent des grains de la zone `key`, une seule fois.
    pub fn remember_grains(&mut self, gpu: &GpuContext, key: u64) {
        if let Some(pool) = self.grains.as_mut().and_then(|g| g.pool_mut(key)) {
            pool.remember(gpu);
        }
    }

    /// Ramène les grains de la zone `key` à l'état gardé. Faux si aucun ne l'est.
    pub fn rewind_grains(&mut self, gpu: &GpuContext, key: u64) -> bool {
        let pool = self.grains.as_mut().and_then(|g| g.pool_mut(key));
        pool.is_some_and(|pool| pool.rewind(gpu))
    }

    /// Oublie les grains de la zone `key`.
    pub fn drop_grains(&mut self, key: u64) {
        if let Some(grains) = &mut self.grains {
            grains.drop_pool(key);
        }
    }

    /// Grains de la zone `key`, pour les essais et les mesures.
    #[must_use]
    pub fn grains(&self, key: u64) -> Option<&GrainPool> {
        self.grains.as_ref()?.pool(key)
    }

    /// Phase 174 : avance d'une image le tas de gravats `key` et le montre jusqu'à
    /// [`Self::drop_rubble`]. Faux si cette carte graphique ne peut pas le calculer, ou tant que
    /// ses shaders se préparent : les naissances de `frame` sont alors à redonner.
    pub fn advance_rubble(
        &mut self,
        gpu: &GpuContext,
        key: u64,
        room: RubbleRoom,
        view: &RubbleView,
        frame: &RubbleFrame<'_>,
    ) -> bool {
        let samples = self.prepared_msaa.unwrap_or(1);
        let rubble = self.rubble.get_or_insert_with(|| {
            RubbleRenderer::new(
                &gpu.device,
                [
                    &self.scene_layout,
                    &self.material_layout,
                    &self.shadow_layout,
                ],
                setup::SHADOW_BIAS,
            )
        });
        rubble.ensure_samples(&gpu.device, samples);
        let wait = self.patient || self.loading_frame;
        if !wait {
            let mut jobs = Vec::new();
            rubble.plan(&mut jobs);
            self.spare.first(jobs);
        }
        rubble.advance(gpu, (key, wait), room, view, frame)
    }

    /// Oublie le tas de gravats `key`.
    pub fn drop_rubble(&mut self, key: u64) {
        if let Some(rubble) = &mut self.rubble {
            rubble.drop_pool(key);
        }
    }

    /// Tas de gravats `key`, pour les essais et les mesures.
    #[must_use]
    pub fn rubble(&self, key: u64) -> Option<&RubblePool> {
        self.rubble.as_ref()?.pool(key)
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
            rt.memory.forget();
            if let Some(light) = rt.light.as_mut() {
                light.forget();
            }
        }
        if let Some(crowd) = self.crowd.as_mut() {
            crowd.forget_levels();
        }
    }

    /// Finit `encoder` (celui qui a reçu [`Self::draw`]) et le remet au GPU, en comptant ce
    /// temps dans le profil de l'image : wgpu y vérifie toutes les ressources utilisées, ce
    /// qui peut coûter plus que l'enregistrement lui-même.
    pub fn submit(&mut self, gpu: &GpuContext, mut encoder: wgpu::CommandEncoder) {
        if std::mem::take(&mut self.more_to_come) {
            self.timer.mark(&mut encoder, "image créée");
            self.timer.end_frame(&mut encoder);
        }
        let start = crate::clock::Instant::now();
        let first = self.take_first_half().map(|(half, _)| half);
        gpu.queue
            .submit(first.into_iter().chain(std::iter::once(encoder.finish())));
        let ms = start.elapsed().as_secs_f32() * 1000.0;
        self.profile.submit_ms += ms;
        self.profile.cpu_ms += ms;
        self.profile.cpu_stages.push(PassTime {
            name: SUBMIT_STAGE.to_owned(),
            ms,
        });
    }

    /// Fin de la passe `label`. Une image de préparation y coupe aussi ses commandes : `wgpu` les
    /// enregistre sous un verrou dont la fenêtre a besoin, et un pilote qui vient de compiler y
    /// passe plus de 100 ms.
    pub(super) fn mark_pass(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        label: &'static str,
    ) {
        self.timer.mark(encoder, label);
        if self.warming {
            let next = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("se_render.warm_up_part"),
                });
            self.warm_parts
                .push(std::mem::replace(encoder, next).finish());
        } else if self.more_to_come && self.timer.is_half(label) && self.halving {
            self.halving = false;
            let next = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("se_render.second_half"),
                });
            self.first_half = Some(std::mem::replace(encoder, next).finish());
            self.first_half_ms = self.timer.until(label);
            // Ce que la carte attend entre les deux n'est pas du travail.
            self.timer.mark(encoder, HALF_WAIT_PASS);
        }
    }

    /// Profil de la dernière image : temps CPU, temps GPU par passe (deux images de
    /// retard, s'il y a des horodatages), objets dessinés et écartés par vue.
    #[must_use]
    pub fn profile(&self) -> &RenderProfile {
        &self.profile
    }

    /// Mesure le passage de chaque image sur la carte, et plus d'une sur deux ou trois
    /// (bancs d'essai) ; [`Self::take_gpu_images`] les donne.
    pub fn follow_gpu_images(&mut self, gpu: &GpuContext) {
        self.timer.follow(&gpu.device);
    }

    /// Numéro de la dernière image commencée, celui de [`crate::GpuImage::image`].
    #[must_use]
    pub fn gpu_image(&self) -> u64 {
        self.timer.image
    }

    /// Passages sur la carte relus depuis le dernier appel, dans l'ordre. Vide sans
    /// [`Self::follow_gpu_images`] ou si la carte n'horodate pas.
    pub fn take_gpu_images(&mut self) -> Vec<crate::GpuImage> {
        self.timer.images.drain(..).collect()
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

    /// État de Vitrail (transparence sans tri, phase 75) à la dernière image avec des
    /// objets transparents.
    #[must_use]
    pub fn vitrail_stats(&self) -> crate::three::VitrailStats {
        self.vitrail.stats()
    }

    /// Nombre d'émetteurs de particules gardés sur le GPU.
    #[must_use]
    pub fn particle_emitter_count(&self) -> usize {
        self.effects.emitter_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_layered_or_styled_objects_use_the_full_pipelines() {
        let key = |material: Option<MaterialOverride>| {
            let mut i = ModelInstance::new(ModelId(0), Mat4::IDENTITY);
            i.material = material;
            pack_key(draw_key(&i), 7) >> 32
        };
        let plain = MaterialOverride::default();
        let styled = MaterialOverride {
            npr: crate::three::material::NprStyle::Ink,
            ..plain
        };
        let glass = MaterialOverride {
            shading: ShadingModel::Glass,
            ..plain
        };
        assert!(glass.is_transparent());
        for (material, transparent, full) in [
            (None, false, false),
            (Some(plain), false, false),
            (Some(styled), false, true),
            (Some(glass), true, false),
        ] {
            let k = key(material);
            assert_eq!(
                (key_transparent(k), key_layers_and_style(k)),
                (transparent, full),
                "{material:?}"
            );
        }
        // Une teinte à demi effacée suffit.
        let mut faded = ModelInstance::new(ModelId(0), Mat4::IDENTITY);
        faded.tint[3] = 0.5;
        assert!(key_transparent(pack_key(draw_key(&faded), 7) >> 32));
        // Les transparents restent après tous les opaques, styles compris.
        assert!(key(Some(glass)) > key(Some(styled)));
    }

    #[test]
    fn gpu_layouts_have_expected_sizes() {
        assert_eq!(std::mem::size_of::<Vertex3d>(), 32);
        assert_eq!(std::mem::size_of::<InstanceRaw>(), 144);
        assert_eq!(std::mem::size_of::<SkinVertex>(), 32);
        assert_eq!(std::mem::size_of::<SceneUniform>(), 208);
        assert_eq!(std::mem::size_of::<MaterialUniform>(), 224);
        // Un emplacement de vue (décalage dynamique) par passe.
        assert_eq!(std::mem::size_of::<SceneUniform>(), 208);
        assert!(std::mem::size_of::<SceneUniform>() as u64 <= SLOT_STRIDE);
        assert_eq!(std::mem::size_of::<MorphInfo>(), 272);
    }

    #[test]
    fn shadow_faces_nobody_sees_can_wait() {
        let camera = Camera3d::look_at(Vec3::new(0.0, 1.7, 0.0), Vec3::new(0.0, 1.7, -10.0));
        let frustum = Frustum::from_view_proj(camera.projection(1.6) * camera.view());
        let lamp = PointLight {
            position: Vec3::new(0.0, 4.0, -12.0),
            range: 10.0,
            ..PointLight::default()
        };
        let seen = |p: &PointLight| [0, 1, 2, 3, 4, 5].map(|face| face_matters(p, face, &frustum));
        assert_eq!(seen(&lamp), [true; 6]);
        // Derrière la caméra, seule la face tournée vers le champ compte (−Z).
        let behind = PointLight {
            position: Vec3::new(0.0, 4.0, 5.0),
            ..lamp
        };
        assert_eq!(seen(&behind), [false, false, false, false, false, true]);
        // Un projecteur baissé n'éclaire que ce qui est sous lui.
        let spot = PointLight {
            shape: crate::LampShape {
                axis: Vec3::NEG_Y,
                ..crate::LampShape::spot(20.0, 60.0)
            },
            ..lamp
        };
        assert_eq!(seen(&spot), [false, false, false, true, false, false]);
        let wide = PointLight {
            shape: crate::LampShape {
                axis: Vec3::NEG_Y,
                ..crate::LampShape::spot(60.0, 120.0)
            },
            ..lamp
        };
        assert_eq!(seen(&wide), [true, true, false, true, true, true]);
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
