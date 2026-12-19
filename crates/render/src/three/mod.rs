//! Rendu 3D (phase 17) : modèles `.glb`, caméra perspective, lumière directionnelle,
//! matériaux PBR simples et ombres.
//! Phase 18 : animations squelettiques (peaux glTF, clips, déformation sur le GPU).
//!
//! Phase 19 : pipeline HDR et post-traitement ([`PostSettings`], préréglages [`Quality`]).

mod animation;
mod camera;
mod light;
mod model;
mod post;
mod renderer;

pub use animation::{
    AnimChannel, AnimProperty, AnimationClip, Interpolation, NodeData, Skeleton, SkinData,
};
pub use camera::Camera3d;
pub use light::DirectionalLight;
pub use model::{MaterialData, MeshData, ModelData, SkinVertex, Vertex3d};
pub use post::{
    AntiAliasing, Bloom, ColorGrading, DepthOfField, EFFECT_NAMES, Exposure, MotionBlur,
    PostSettings, Quality, SimpleEffect, Ssao, Ssr, Tonemap, Vignette,
};
pub use renderer::{AnimationPose, Frame3d, ModelId, ModelInstance, Renderer3d, SHADOW_MAP_SIZE};
