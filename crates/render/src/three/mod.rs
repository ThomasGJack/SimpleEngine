//! Rendu 3D (phase 17) : modèles `.glb`, caméra perspective, lumière directionnelle,
//! matériaux PBR simples et ombres.
//! Phase 33 : foules (animation sur GPU, LOD, imposteurs, fusion des équipements).
//! Phase 18 : animations squelettiques (peaux glTF, clips, déformation sur le GPU).
//!
//! Phase 19 : pipeline HDR et post-traitement ([`PostSettings`], préréglages [`Quality`]).
//! Phase 22 : ciel, nuages, brouillard, pluie / neige, eau, herbe ([`Sky`]).
//! Phase 23 : matériaux étendus ([`MaterialOverride`]), shaders WGSL personnalisés,
//! particules GPU, décals, styles d'image ([`EffectsRenderer`]).
//! Phase 123 : fumée et feu volumétriques ([`VolumeSystem`]), particules éclairées qui
//! rebondissent sur le décor ([`Obstacle`]).
//! Phase 21 : géométrie massive ([`MassiveRenderer`]), modèles intégrés (`@sapin`…).
//!
//! Phase 20 : ombres en cascades (PCF / PCSS), lumières ponctuelles ombrées, ombres de
//! contact, GI temps réel par sondes, sonde de réflexion et cycle jour / nuit.
//! Phase 71 : Myriade, milliers de lumières ombrées ([`MyriadeStats`], réglages [`Myriade`]).
//! Phase 70 : Lueur, éclairage global dynamique ([`LueurStats`], réglages [`Lueur`]).
//! Phase 91 : Tamis, objets écartés avant le dessin ([`Culling`], [`RenderProfile`]).
//! Phase 94 : modèles en mémoire vidéo sous budget ([`Streaming`], [`StreamingStats`]),
//! budget de temps par image ([`FrameBudget`], [`BudgetStats`]).
//! Phase 106 : Voûte, ciel et nuages repris d'une image à l'autre ([`SkyVault`]).
//! Phase 92 : niveaux de détail générés au chargement ([`build_lods`], [`simplify_mesh`]).
//! Phase 72 : Maille, géométrie virtualisée ([`MailleMesh`], [`MailleRenderer`]).

mod animation;
mod baked;
mod between;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use between::{create_copy, full_screen, screen_group};
mod brdf;
mod brdf_table;
mod budget;
mod builtin;
mod camera;
mod caustics;
mod cells;
mod clouds;
mod cordage;
mod cover;
mod crowd;
mod crowd_gpu;
mod cull;
mod dress;
mod effects;
mod fineness;
mod flocking;
mod floors;
mod frozen;
mod furniture;
mod gltf_material;
pub mod grains;
mod hair_model;
mod hlod;
mod ies;
mod keyed;
mod lamp;
mod lamp_grid;
mod lamp_lobe;
mod lamp_lobe_table;
mod light;
mod lighting;
mod lights_gpu;
mod living;
mod lueur;
mod machinery;
mod maille;
mod maps;
mod massive;
mod material;
mod model;
mod myriade;
mod nature;
mod occlusion;
mod panels;
mod panes;
mod pipelines;
mod planet;
mod post;
mod profile;
mod rain;
mod rain_grain;
mod raytrace;
mod reference;
mod renderer;
mod residency;
pub mod rubble;
mod shadow_cache;
mod shadow_pages;
mod silhouette;
mod simplify;
mod swarm;
mod upscale;
mod vault;
mod vitrail;
mod volume;
mod wear;
mod wildlife;
mod wind_map;

pub use animation::{
    AnimChannel, AnimProperty, AnimationClip, Interpolation, NodeData, Skeleton, SkinData,
};
pub use baked::{
    BakeProgress, BakeRequest, BakeSettings, BakeStats, BakedLight, BakedLightFileError,
    BakedStatus, Baker, LampKey, LightKey, Solids,
};
pub use budget::{BudgetController, BudgetStats, MAX_BUDGET_LEVEL, apply_level, far_update_period};
pub use builtin::{BUILTIN_MODELS, MISSING_MODEL, builtin_shape};
pub use camera::Camera3d;
pub use clouds::{
    CloudFlash, CloudMap, CloudScene, GroundTile, GroundWater, MAX_FLASHES, StratusLayer,
    WATER_TILE, WiperArm,
};
pub use cordage::{CABLE_LAY, LINK_PITCH, ROPE_LAY};
pub use crowd::{
    BAKE_FPS, BakedAnimation, BakedClip, CROWD_LEVELS, CrowdAgent, CrowdConfig, CrowdFrameStats,
    CrowdModelId, CrowdPlanner, CrowdShape, DEBUG_FRIEND_COLOR, DEBUG_LEVEL_COLORS,
    IMPOSTOR_ANGLES, IMPOSTOR_FRAMES, IMPOSTOR_LEVEL, PlannedInstance, impostor_fade, joint_names,
    look_slot_of, pack_look_color, quantize_time, select_level,
};
pub use crowd_gpu::{CROWD_TEXTURE_SIZE, CrowdBuilder, CrowdModel, CrowdRenderer, IMPOSTOR_TILE};
pub use cull::{CullGrid, Frustum, Side, SizeTest, Sphere, ViewCounts};
pub use dress::{SurfaceImages, SurfacePlacement};
pub use effects::{
    DecalInstance, DecalKind, EffectsRenderer, EmitterKind, GROUND_PATCH_SIDE, GroundPatch,
    MAX_EFFECT_OBSTACLES, Obstacle, ObstacleShape, ParticleParams, ParticleReport, ParticleSystem,
    StyleMode, StyleSettings,
};
pub use furniture::FURNITURE;
pub use hair_model::{HAIR_BONES, HairModel, skull};
pub use hlod::{HLOD_CELL, hlod_cell};
pub use ies::{IesError, LightProfile, PROFILE_ROWS, PROFILE_STEPS};
pub use lamp::{
    CANDELA_PER_UNIT, LUX_PER_UNIT, LampKind, LampShape, LightProfileId, MAX_PROFILES,
    REAL_DAYLIGHT,
};
pub use light::DirectionalLight;
pub use lighting::{
    MAX_CASCADES, MAX_GI_PROBES, MAX_POINT_LIGHTS, MAX_SHADOWED_POINT_LIGHTS, PointLight,
    ProbeGrid, ReflectionProbe,
};
pub use living::{Folds, LivingLook, Nature};
pub use lueur::{
    FIELD_MAX_RES, LUEUR_CAPTURE_ITERATIONS, LUEUR_FIELD_DIMS, LUEUR_MAX_CASCADES, LUEUR_MAX_RAYS,
    LUEUR_PROBE_DIMS, LUEUR_PROBE_STEP, LueurCascade, LueurLayout, LueurStats, MeshField,
};
pub use machinery::{PartView, has_fixed_side, machine_model};
pub use maille::{
    CLUSTER_TRIANGLES, MAX_LEVELS, MailleCluster, MailleInstance, MailleLevel, MailleMesh,
    MailleModelId, MailleNode, MailleRenderer, MailleSettings, MailleStats, MailleView,
    TreeSettings, projected_error, rock_mesh, tree_mesh,
};
pub(crate) use maps::srgb;
pub use maps::{AlphaMode, AverageMaterial, DetailVertex, MaterialMaps, TextureMap, UvPlace};
pub use massive::{
    FieldId, FieldLook, FieldModel, FieldSettings, LodChain, LodMesh, LodVertex, MAX_LOOKS,
    MassiveRenderer, MassiveStats, PAGE_SIZE, ScatterInstance, ScatterSettings,
};
pub use material::{
    HEAT_POINTS, HeatLook, MAX_SURFACE_LAYERS, MaterialOverride, NITS_PER_UNIT, NprStyle, ShaderId,
    ShadingModel, SurfaceLayer, SurfaceLayerKind, SurfaceLayerMask, SurfacePattern, heat_glow,
};
pub use model::{KTX2_MIME, MaterialData, MeshData, ModelData, MorphTarget, SkinVertex, Vertex3d};
pub use myriade::{
    CLUSTER_COUNT, CLUSTER_INDEX_CAPACITY, CLUSTER_X, CLUSTER_Y, CLUSTER_Z, ClusterLight, Clusters,
    MAX_LIGHTS_PER_CLUSTER, MAX_MYRIADE_LIGHTS, MAX_SHADOW_RAYS, MyriadeStats, build_clusters,
    cluster_index, depth_slice,
};
pub use nature::{
    FlowMesh, FlowVertex, FlowingSurface, FoliageParams, GrassMap, GrassPatch, Heavens,
    LiquidKinds, LiquidLook, MAX_TANK_LAYERS, Meteor, MoonLook, NatureRenderer, OLD_SUN_RADIUS,
    PlanetBelow, PlanetPoint, SeaView, Sky, TankLayer, TankSurface, WakeField, WakeTable,
    WakeTrail, WaterSurface, fold_normal, sky_radiance_cpu, sun_transmittance,
};
pub(crate) use panels::PanelRenderer;
pub use panels::{FEED_RATE, MAX_PANEL_SIZE, Panel3d, PanelFeed, PanelId};
pub use pipelines::{ShaderCount, pipelines_compiled};
#[cfg(not(target_arch = "wasm32"))]
pub use pipelines::{limit_shader_threads, use_pipeline_cache};
pub use post::{
    AntiAliasing, Bloom, Cadence, CameraReading, ColorGrading, ContactShadows, Culling,
    DepthOfField, EFFECT_NAMES, Exposure, FrameBudget, Gi, LightScale, Lueur, LueurMode,
    MotionBlur, Myriade, PhysicalCamera, PostSettings, Quality, RayTracingSettings, Reflections,
    Relief, ShadowFilter, Shadows, SimpleEffect, SkyVault, Ssao, Ssr, Streaming, ThinLens, Tonemap,
    Transparency, TransparencyMode, Vignette, blur_diameter, exact_aperture,
};
pub use profile::{GpuImage, PassTime, RenderProfile};
pub use rain::{MAX_WET_WHEELS, WetWheel};
pub use raytrace::RayTracingStats;
pub use reference::meter::{LightProbe, ProbeLight};
pub use reference::{PathTraceSettings, ReferenceStats, reference_key};
pub(crate) use reference::{meter, reference_post};
pub(crate) use renderer::reference_batch;
pub use renderer::{
    AnimationPose, Fate, FleshCells, FleshLook, Frame3d, InstanceList, MAX_MORPH_TARGETS, ModelId,
    ModelInstance, ModelMemory, ModelPrep, Mover, ORIGIN_REACH, ORIGIN_STEP, PartDetail,
    Renderer3d, SHADOW_MAP_SIZE, SkyRender, SortReport, StereoEye, Unchanged, render_origin,
};
pub use residency::{
    MIN_STREAMED_SIDE, ModelNeed, ResidencyAction, ResidencyLimits, ResidencyPlanner,
    StreamingStats, half_image, image_pyramid,
};
pub use simplify::{LodBuild, LodLevel, build_lods, simplify_mesh};
pub use swarm::{SwarmBody, SwarmKind};
pub use upscale::{DynamicResolution, UpscaleMode, Upscaler, Upscaling};
pub use vitrail::VitrailStats;
pub use volume::{
    AIR_HEAT_CAPACITY, AIR_TEMPERATURE, COARSEST_FINENESS, ENGINE_PER_LUX, FUEL_HEAT, FireSample,
    FireTrial, FireTrialAsk, GasState, MAX_VOLUMES, VOLUME_STEP, VolumeGrid, VolumeParams,
    VolumeRenderer, VolumeReport, VolumeSystem, black_body_luminance, fire_length, fireball,
    flame_height,
};
pub use wear::{WEAR_CELLS, WEAR_SCRATCHES, WearCell, WearScratch, WearSkin};
pub use wildlife::WILDLIFE;
pub use wind_map::WindMap;
