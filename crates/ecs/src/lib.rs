//! `se_ecs` — composants de base de SimpleEngine et leur sérialisation.
//!
//! Phase 2 : composants [`Transform`], [`Sprite`],
//! [`Name`] et [`ComponentRegistry`], qui fait le lien entre un nom de composant
//! (celui écrit dans les fichiers `.sescene`) et son type Rust.
//!
//! Phase 17 : composants 3D [`Transform3d`], [`Model3d`], [`Camera3d`], [`DirectionalLight`].
//!
//! Phase 19 : [`RenderSettings`] (préréglage de qualité + surcharges des effets) et
//! [`RenderInfo`] (réglages effectifs, écrits par le rendu).
//! Phase 33 : foules ([`CrowdSettings`], [`CrowdPriority`], [`CrowdOutfit`], [`CrowdStats`]).
//! Phase 21 : [`ScatterField`] (champ d'occurrences massif : forêt d'un million d'arbres
//! en un seul composant).
//! Phase 72 : [`Maille`] (modèle à géométrie virtualisée, LOD continu).
//! Phase 25 : composants 2D avancés ([`Light2d`], [`Occluder2d`], [`Tilemap`],
//! [`ParallaxLayer`], [`Weather2d`], [`PixelStyle`], [`Billboard`]…).
//!
//! Phase 22 : [`Environment`] (heure, météo, vent, saison, neige), [`Water`], [`GrassField`].
//!
//! Phase 23 : [`Material3d`] (peau, tissu, cheveux, verre, motifs, toon, shader WGSL),
//! [`Decal3d`], [`ParticleEmitter`], [`RenderStyle`].
//!
//! Phase 20 : [`PointLight`], [`ReflectionProbe`] et les surcharges ombres / GI / reflets de
//! [`RenderSettings`].
//!
//! Phase 110 : objets attachés ([`Parent`], placement local et monde) et identifiants stables
//! ([`EntityId`]).
//!
//! Phase 196 : mer réelle ([`Sea`], [`SeaState`]).
//!
//! Phase 144 : interface reliée au monde ([`MapMarker`], [`WorldPanel`]).
//!
//! Phase 218 : la porte unique vers l'ECS. Les modules [`component`], [`entity`], [`query`],
//! [`resource`], [`schedule`], [`system`], [`world`]… et les dérivations (`Component`,
//! `Resource`…) viennent d'ici, jamais du crate d'origine (`src/door.rs`).
//!
//! Phase 206 : usure ([`Wear`], [`WearSettings`]).
//!
//! Ce crate ne dépend d'aucune brique graphique : le serveur headless l'utilise tel quel.

// Les dérivations écrivent `::se_ecs::…`, y compris dans ce crate.
extern crate self as se_ecs;

mod aim_target;
mod auto_tune;
mod body;
mod clock;
mod clothes;
mod color_text;
mod components;
mod components2d;
mod components3d;
mod creature;
mod crowd;
mod door;
mod ecs_error;
mod electric;
mod environment;
mod fire_profile;
mod gas;
mod gesture;
mod heat;
mod heavens;
mod hierarchy;
mod id;
mod layers;
mod light_bake;
mod light_meter;
mod lights;
mod links;
mod liquid;
mod liquid_flow;
mod living_sky;
mod loose_debris;
mod loose_ground;
mod machine;
mod maille;
mod material;
mod material_text;
mod patine;
mod photo_camera;
mod player_camera;
mod player_view;
mod real_material;
mod registry;
mod removals;
mod render_settings;
mod rope;
mod scatter;
mod sea;
mod seasons;
mod smoke_fire;
mod smoke_fire_text;
mod trial;
mod turn;
mod ui_label;
mod ui_world;
mod unknown;
mod wear;
mod wind;

pub use aim_target::AimTarget;
pub use auto_tune::{AutoTune, TuneProgress, TuneRequest, TuneView};
pub use body::{
    BoneSocket, GRASP, Grasp, Grip, HandGrip, HandTarget, HandWheel, LOOK_AT, LookAt, REACH, Reach,
    SeatSpace, SeatStyle, Sitting, Thrown, map_body_targets,
};
pub use clock::{LONG_PLAY, add_exact, fold_loop, is_zero};
pub use clothes::{
    Clothes, ClothesReport, ClothesSeen, Covers, FABRICS, Fabric, FabricInfo, GARMENTS, Garment,
    GarmentInfo, MOST_GARMENTS, garment_named,
};
pub use components::{Name, PREFAB_LINK, PrefabLink, Sprite, SpriteFilter, Transform};
pub use components2d::{
    AutoTileRule, Billboard, BillboardMode, Light2d, Light2dKind, Lighting2d, Occluder2d,
    ParallaxLayer, PixelStyle, SpriteNormal, TILE_FLIP_D, TILE_FLIP_H, TILE_FLIP_V, TILE_ID_MASK,
    TileShape, Tilemap, Weather2d, Weather2dKind,
};
pub use components3d::{
    Animator, Camera3d, DirectionalLight, FINE_FROM, LOCAL_STEP, Model3d, MoveLock, Transform3d,
    join_position, local_origin, look_rotation, split_position,
};
pub use creature::{CreaturePose, CreatureTrail, ShownTick, follow_creature_poses};
pub use crowd::{
    CROWD_SETTINGS_FILE, CROWD_SETTINGS_VERSION, CrowdLook, CrowdOutfit, CrowdPriority,
    CrowdPriorityLevel, CrowdSettings, CrowdStats, LOOK_SLOTS,
};
pub use door::{
    archetype, bundle, change_detection, component, entity, error, event, lifecycle, message,
    observer, prelude, query, relationship, resource, schedule, storage, system, world,
};
pub use ecs_error::EcsError;
pub use electric::{
    Bolt, BulbKind, Cable, Device, Electric, ElectricState, Fault, Magnet, Plug, Pole, Power, Shock,
};
pub use environment::{
    Environment, GrassField, GrassGround, RealPlace, Season, Wake, Water, WaterKind, Weather,
    YearClock,
};
pub use fire_profile::{
    FIRE_TRIAL_SECONDS, FireCheck, FirePoint, FireProfile, FireTrials, flame_height,
    plume_temperature, plume_velocity, puffing,
};
pub use gas::{
    GasBlast, GasFlame, GasLink, GasPart, GasPiston, GasPump, GasShape, GasShell, GasVolume,
};
pub use gesture::{GESTURE, Gesture, GestureKind};
pub use heat::{Face, Heat, HeatSource, HeatState, RoomAir, Spray, SprayAgent};
pub use heavens::{Heavens, Moon};
pub use hierarchy::{
    AttachedTo, Attachments, KeepWhenParentRemoved, LocalTransform, PARENT, Parent, attach,
    check_attach, children_of, descendants_of, detach, parent_id, parent_of, parents_first,
    propagate_attachments, refresh_attachments, refresh_children, relink, root_of, set_parent_id,
    world_transform,
};
pub use id::{EntityId, EntityIndex, IdAllocator, assign_ids, ensure_id, find_entity, peek_entity};
pub use layers::{
    LayerKind, LayerMask, Layered, MAX_MATERIAL_LAYERS, MaterialLayer, layered_material_from_text,
};
pub use light_bake::{
    LIGHT_EXTENSION, LightBake, LightBakeOrder, LightBakeQuality, LightBakeState,
};
pub use light_meter::{LightMeter, LightProbeRequest, LightReading};
pub use lights::{BakedLighting, LampKind, PointLight, ReflectionProbe};
pub use links::{EntityMap, each, link_id, link_id_keys, link_id_or_zero, link_ids};
pub use liquid::{LiquidLayer, LiquidOutlet, LiquidTank, WetFilm};
pub use liquid_flow::{
    FlowEdge, FlowPool, FlowSwell, LiquidFlow, LiquidGate, LiquidSource, LiquidSurge,
};
pub use living_sky::{
    CloudCover, DRIFT_ALTITUDES, Fall, LivingSky, WET_MEMORY, WeatherSystem, WeatherSystemKind,
    evaporation, saturation_pressure, wind_aloft,
};
pub use loose_debris::LooseDebris;
pub use loose_ground::{LooseGround, Mound, SoilBench, SoilKind, SoilTrial};
pub use machine::{
    Follow, LinkKind, MachineMotion, MachinePart, MachineState, MachineTurn, PartKind, PartLink,
    Port, Push, ToolKind,
};
pub use maille::Maille;
pub use material::{
    AdvancedRendering, Decal3d, DecalShape, EmitterShape, GpuCapabilities, GpuLossRequest,
    GpuRecoveries, GpuRecoveryStep, HdrMode, HdrOutput, Material3d, MaterialStyle, ParticleBlend,
    ParticleEmitter, PathTraceRequest, Pattern, PresentMode, RayTracing, ReferenceComparison,
    ReferenceRegion, RenderStyle, Shading, Style, Upscaler,
};
pub use material_text::{Parsed, effect_from_text, material_from_text};
pub use patine::{
    PATINE_EXTENSION, Patine, PatinePlacement, PatineSheet, is_patine_file, patine_folder,
};
pub use photo_camera::{
    CameraAdaptation, CameraLens, CameraSensor, PhotoCamera, PhotoPreset, PhotoReading,
    PhotoRequest, PhotoResult,
};
pub use player_camera::{CameraBlur, CameraLook, DriveView, FootView, PlayerCamera};
pub use player_view::PlayerView;
pub use real_material::RealMaterial;
pub use registry::{ComponentRegistry, ComponentWatch, DecodedComponent, SerializedComponents};
pub use removals::{RemovalsForgotten, forget_removals};
pub use render_settings::{
    AntiAliasingMode, BloomOverride, CadenceOverride, ColorGradingOverride, ContactShadowsOverride,
    CullingOverride, DepthOfFieldOverride, ExposureOverride, FrameBudgetOverride, GiOverride,
    LightScaleMode, LueurModeOption, LueurOverride, MotionBlurOverride, MyriadeOverride,
    ProjectRender, RENDER_FILE, RayTracingOverride, ReflectionsOverride, ReliefOverride,
    RenderInfo, RenderQuality, RenderSettings, ShadowFilterMode, ShadowsOverride,
    SimpleEffectOverride, SkyVaultOverride, SsaoOverride, SsrOverride, StreamingOverride,
    TonemapMode, TransparencyModeOption, TransparencyOverride, VignetteOverride, real_light,
};
pub use rope::{Pulley, Rope, RopeKind, RopeLine, RopeState, SuspensionBridge};
pub use scatter::ScatterField;
pub use sea::{Sea, SeaMoment, SeaState, SeaTrain};
pub use seasons::{
    Breed, BurningCell, Climate, Cohort, Flock, Herd, HerdMember, IceCover, PlantLife, PlantView,
    PlantZone, Planting, Snowpack, Soil, Sown, VegetationFire, Wildfire, WildfireView,
};
pub use smoke_fire::{
    EffectPreview, EffectStart, SmokeFire, SmokeFireReport, SmokeFireReports, SparksReport,
};
pub use smoke_fire_text::{FireEffect, fire_from_text, sparks};
pub use trial::PhysicsTrial;
pub use turn::{degrees_from_quat, quat_from_degrees};
pub use ui_label::{LabelAnchor, UiLabel};
pub use ui_world::{MapMarker, MarkerShape, PANEL_HEIGHT_RANGE, WorldPanel};
pub use wear::{
    MAX_SCRATCHES, Scratch, Tarnish, WEAR_CELLS, WEAR_FACE, WEAR_SIDE, Wear, WearMap, WearPlace,
    WearSettings,
};
pub use wind::{ClothPins, WindBlocker, WindCloth, WindSource, WindSourceKind};
