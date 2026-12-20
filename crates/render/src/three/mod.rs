//! Rendu 3D (phase 17) : modèles `.glb`, caméra perspective, lumière directionnelle,
//! matériaux PBR simples et ombres.
//! Phase 18 : animations squelettiques (peaux glTF, clips, déformation sur le GPU).
//!
//! Phase 19 : pipeline HDR et post-traitement ([`PostSettings`], préréglages [`Quality`]).
//! Phase 22 : ciel, nuages, brouillard, pluie / neige, eau, herbe ([`Sky`]).
//! Phase 21 : géométrie massive ([`MassiveRenderer`]), modèles intégrés (`@sapin`…).

mod animation;
mod builtin;
mod camera;
mod light;
mod massive;
mod model;
mod nature;
mod post;
mod renderer;

pub use animation::{
    AnimChannel, AnimProperty, AnimationClip, Interpolation, NodeData, Skeleton, SkinData,
};
pub use builtin::BUILTIN_MODELS;
pub use camera::Camera3d;
pub use light::DirectionalLight;
pub use massive::{
    FieldId, FieldSettings, LodChain, LodMesh, LodVertex, MassiveRenderer, MassiveStats,
    ScatterInstance, ScatterSettings,
};
pub use model::{MaterialData, MeshData, ModelData, MorphTarget, SkinVertex, Vertex3d};
pub use nature::{
    FoliageParams, GrassPatch, NatureRenderer, Sky, WaterSurface, sky_radiance_cpu,
    sun_transmittance,
};
pub use post::{
    AntiAliasing, Bloom, ColorGrading, DepthOfField, EFFECT_NAMES, Exposure, MotionBlur,
    PostSettings, Quality, SimpleEffect, Ssao, Ssr, Tonemap, Vignette,
};
pub use renderer::{
    AnimationPose, Frame3d, MAX_MORPH_TARGETS, ModelId, ModelInstance, Renderer3d, SHADOW_MAP_SIZE,
};
