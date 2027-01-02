//! `se_render` — rendu wgpu de SimpleEngine : sprites, batching, caméra, capture d'écran.
//!
//! Phase 1 : contexte GPU, rendu de sprites PNG dans une fenêtre `winit` ou hors écran,
//! caméra 2D orthographique (Y vers le haut, 1 unité = 1 mètre), filtrage `nearest` / `linear`.
//!
//! Point d'entrée habituel : [`WindowRenderer`] pour une fenêtre, [`OffscreenRenderer`]
//! pour les tests et le mode sans fenêtre.
//!
//! Phase 17 : rendu 3D ([`Renderer3d`]) — modèles `.glb` ([`ModelData`]), caméra perspective
//! ([`Camera3d`]), lumière directionnelle avec ombre ([`DirectionalLight`]), PBR simple.
//! [`WindowRenderer::render_3d`] et [`OffscreenRenderer::render_3d`] le branchent.
//!
//! Phase 19 : la scène 3D est rendue en HDR puis post-traitée (bloom, exposition auto, SSAO,
//! SSR, TAA / FXAA / SMAA / MSAA, profondeur de champ, flou de mouvement, LUT…) selon
//! [`PostSettings`] ; préréglages [`Quality`] bas → ultra et détection automatique du GPU.
//!
//! Phase 21 : géométrie massive ([`MassiveRenderer`]) — culling GPU, instancing, LOD auto,
//! imposteurs, streaming par cellules. Accessible par [`Renderer3d::massive_mut`].
//!
//! Phase 22 : ciel physique, nuages volumétriques, brouillard, pluie / neige, eau, herbe dense,
//! vent, neige accumulée, saisons : [`Frame3d::sky`], [`Frame3d::water`], [`Frame3d::grass`].

mod app_icon;
pub mod blocks;
mod cadence;
mod camera;
mod clock;
mod color_filter;
mod compare;
mod error;
mod eye;
mod filter;
mod gpu;
mod gpu_health;
mod gpu_timer;
mod hdr;
mod images;
pub mod ktx2;
mod mirror;
mod offscreen;
pub mod optics;
#[cfg(not(target_arch = "wasm32"))]
mod paced;
mod perf_overlay;
mod prepared;
mod screenshot;
mod split;
mod sprite;
mod texture;
mod three;
mod window;

pub use app_icon::with_app_icon;
pub use cadence::{CadenceSummary, CreatedFrames, FrameLimiter, FrameStats, PresentChoice};
pub use camera::Camera2d;
pub use color_filter::filter_image;
pub use compare::{
    CompareSettings, CompareTarget, Comparison, DiffRegion, HdrImage, compare_images,
};
pub use error::RenderError;
pub use eye::EyeImage;
pub use filter::TextureFilter;
pub use gpu::{GpuContext, RayTracingSupport};
pub use gpu_health::{GPU_STRICT_ENV, GpuHealth, GpuHealthReport, MAX_LOGGED_ERRORS};
pub use gpu_timer::GpuTimer;
pub use hdr::{HdrChoice, HdrRequest, HdrStatus};
pub use images::images_to_lighten;
pub use mirror::MirrorWindow;
pub use offscreen::{
    MeterSettings, OffscreenRenderer, ReferenceImage, ReferenceReport, TextureCopy, read_texture,
};
pub use perf_overlay::{
    ENV_VAR as PERF_OVERLAY_ENV, FrameClock, OverlayImage, PerfOverlay, PerfSample, overlay_font,
    overlay_lines, preset_label, rasterize_lines,
};
pub use prepared::{
    PREPARED_MIN_BYTES, PreparedCacheStats, content_key, decode_png_prepared, prepared_cache_dir,
    prepared_cache_stats, set_prepared_cache_dir,
};
pub use screenshot::ScreenshotRequest;
pub use se_color::{
    ColorFilter, ColorFilterMode, ColorMatrix, IDENTITY as IDENTITY_COLOR_MATRIX,
    apply_color_matrix,
};
pub use split::{MAX_SPLIT_VIEWS, SPLIT_GAP, SplitDraw, SplitView, ViewRect};
pub use sprite::{Sprite, SpriteArc, SpriteRenderer};
pub use texture::{ImageData, TextureId, Upload, decode_hdr_file};
pub use three::builtin_shape;
pub use three::grains;
pub use three::pipelines_compiled;
pub use three::rubble;
pub use three::{
    AIR_HEAT_CAPACITY, AIR_TEMPERATURE, COARSEST_FINENESS, ENGINE_PER_LUX, FUEL_HEAT, FireSample,
    FireTrial, FireTrialAsk, GROUND_PATCH_SIDE, GasState, GroundPatch, MAX_EFFECT_OBSTACLES,
    MAX_VOLUMES, Obstacle, ObstacleShape, ParticleReport, VOLUME_STEP, VolumeGrid, VolumeParams,
    VolumeRenderer, VolumeReport, VolumeSystem, black_body_luminance, fire_length, fireball,
    flame_height, render_origin,
};
pub use three::{
    AlphaMode, AnimChannel, AnimProperty, AnimationClip, AnimationPose, AntiAliasing,
    AverageMaterial, BUILTIN_MODELS, Bloom, CABLE_LAY, Camera3d, ColorGrading, ContactShadows,
    DecalInstance, DecalKind, DepthOfField, DetailVertex, DirectionalLight, EFFECT_NAMES,
    EffectsRenderer, EmitterKind, Exposure, FURNITURE, FieldId, FieldLook, FieldModel,
    FieldSettings, FleshCells, FleshLook, FlowMesh, FlowVertex, FlowingSurface, Folds,
    FoliageParams, Frame3d, Gi, GrassMap, GrassPatch, HAIR_BONES, HEAT_POINTS, HairModel, HeatLook,
    Heavens, InstanceList, Interpolation, KTX2_MIME, LINK_PITCH, LiquidKinds, LiquidLook,
    LivingLook, LodChain, LodMesh, LodVertex, MAX_CASCADES, MAX_GI_PROBES, MAX_LOOKS,
    MAX_MORPH_TARGETS, MAX_POINT_LIGHTS, MAX_SHADOWED_POINT_LIGHTS, MAX_SURFACE_LAYERS,
    MAX_TANK_LAYERS, MISSING_MODEL, MassiveRenderer, MassiveStats, MaterialData, MaterialMaps,
    MaterialOverride, MeshData, Meteor, ModelData, ModelId, ModelInstance, ModelMemory, ModelPrep,
    MoonLook, MorphTarget, MotionBlur, Mover, NITS_PER_UNIT, Nature, NatureRenderer, NodeData,
    NprStyle, OLD_SUN_RADIUS, ORIGIN_REACH, ORIGIN_STEP, PAGE_SIZE, PartDetail, PartView,
    ParticleParams, ParticleSystem, PlanetBelow, PlanetPoint, PointLight, PostSettings, ProbeGrid,
    Quality, ROPE_LAY, RayTracingSettings, RayTracingStats, ReflectionProbe, Reflections, Relief,
    Renderer3d, SHADOW_MAP_SIZE, ScatterInstance, ScatterSettings, SeaView, ShaderId, ShadingModel,
    ShadowFilter, Shadows, SimpleEffect, Skeleton, SkinData, SkinVertex, Sky, SkyVault, Ssao, Ssr,
    StereoEye, StyleMode, StyleSettings, SurfaceImages, SurfaceLayer, SurfaceLayerKind,
    SurfaceLayerMask, SurfacePattern, SurfacePlacement, SwarmBody, SwarmKind, TankLayer,
    TankSurface, TextureMap, Tonemap, UvPlace, Vertex3d, Vignette, WILDLIFE, WakeField, WakeTable,
    WakeTrail, WaterSurface, WindMap, fold_normal, has_fixed_side, heat_glow, machine_model, skull,
    sky_radiance_cpu, sun_transmittance,
};
pub use three::{
    BAKE_FPS, BakedAnimation, BakedClip, CROWD_LEVELS, CROWD_TEXTURE_SIZE, CrowdAgent,
    CrowdBuilder, CrowdConfig, CrowdFrameStats, CrowdModel, CrowdModelId, CrowdPlanner,
    CrowdRenderer, CrowdShape, DEBUG_FRIEND_COLOR, DEBUG_LEVEL_COLORS, IMPOSTOR_ANGLES,
    IMPOSTOR_FRAMES, IMPOSTOR_LEVEL, IMPOSTOR_TILE, PlannedInstance, impostor_fade, joint_names,
    look_slot_of, pack_look_color, quantize_time, select_level,
};
pub use three::{
    BakeProgress, BakeRequest, BakeSettings, BakeStats, BakedLight, BakedLightFileError,
    BakedStatus, Baker, LampKey, LightKey, Solids,
};
pub use three::{
    BudgetController, BudgetStats, FrameBudget, MAX_BUDGET_LEVEL, MIN_STREAMED_SIDE, ModelNeed,
    ResidencyAction, ResidencyLimits, ResidencyPlanner, Streaming, StreamingStats, apply_level,
    far_update_period, half_image, image_pyramid,
};
pub use three::{
    CANDELA_PER_UNIT, CameraReading, IesError, LUX_PER_UNIT, LampKind, LampShape, LightProbe,
    LightProfile, LightProfileId, LightScale, MAX_PROFILES, PROFILE_ROWS, PROFILE_STEPS,
    PhysicalCamera, ProbeLight, REAL_DAYLIGHT, ThinLens, blur_diameter, exact_aperture,
};
pub use three::{
    CLUSTER_COUNT, CLUSTER_INDEX_CAPACITY, CLUSTER_X, CLUSTER_Y, CLUSTER_Z, ClusterLight, Clusters,
    MAX_LIGHTS_PER_CLUSTER, MAX_MYRIADE_LIGHTS, MAX_SHADOW_RAYS, Myriade, MyriadeStats,
    build_clusters, cluster_index, depth_slice,
};
pub use three::{
    CLUSTER_TRIANGLES, Cadence, CullGrid, Culling, Frustum, GpuImage, MAX_LEVELS, MailleCluster,
    MailleInstance, MailleLevel, MailleMesh, MailleModelId, MailleNode, MailleRenderer,
    MailleSettings, MailleStats, MailleView, PassTime, RenderProfile, ShaderCount, Side, SizeTest,
    Sphere, TreeSettings, ViewCounts, projected_error, rock_mesh, tree_mesh,
};
pub use three::{
    CloudFlash, CloudMap, CloudScene, GroundTile, GroundWater, MAX_FLASHES, MAX_WET_WHEELS,
    SkyRender, StratusLayer, WATER_TILE, WetWheel, WiperArm,
};
pub use three::{
    DynamicResolution, PathTraceSettings, ReferenceStats, Unchanged, UpscaleMode, Upscaler,
    Upscaling, VitrailStats, reference_key,
};
pub use three::{FEED_RATE, MAX_PANEL_SIZE, Panel3d, PanelFeed, PanelId};
pub use three::{
    FIELD_MAX_RES, LUEUR_CAPTURE_ITERATIONS, LUEUR_FIELD_DIMS, LUEUR_MAX_CASCADES, LUEUR_MAX_RAYS,
    LUEUR_PROBE_DIMS, LUEUR_PROBE_STEP, Lueur, LueurCascade, LueurLayout, LueurMode, LueurStats,
    MeshField, Transparency, TransparencyMode,
};
pub use three::{Fate, SortReport};
pub use three::{HLOD_CELL, LodBuild, LodLevel, build_lods, hlod_cell, simplify_mesh};
pub use three::{WEAR_CELLS, WEAR_SCRATCHES, WearCell, WearScratch, WearSkin};
#[cfg(not(target_arch = "wasm32"))]
pub use three::{limit_shader_threads, use_pipeline_cache};
pub use window::{FrameStatus, WindowRecovery, WindowRenderer};

/// Dessin fourni par un autre crate (ex. `se_render2d`) : reçoit le contexte GPU,
/// l'encodeur de l'image, la vue de la cible et sa taille en pixels.
pub type CustomDraw<'a> = dyn FnMut(
        &GpuContext,
        &mut wgpu::CommandEncoder,
        &wgpu::TextureView,
        (u32, u32),
    ) -> Result<(), RenderError>
    + 'a;
