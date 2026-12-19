//! Rendu 3D (phase 17) : modèles `.glb`, caméra perspective, lumière directionnelle,
//! matériaux PBR simples et ombres.
//! Phase 18 : animations squelettiques (peaux glTF, clips, déformation sur le GPU).

mod animation;
mod camera;
mod light;
mod model;
mod renderer;

pub use animation::{
    AnimChannel, AnimProperty, AnimationClip, Interpolation, NodeData, Skeleton, SkinData,
};
pub use camera::Camera3d;
pub use light::DirectionalLight;
pub use model::{MaterialData, MeshData, ModelData, MorphTarget, SkinVertex, Vertex3d};
pub use renderer::{
    AnimationPose, Frame3d, MAX_MORPH_TARGETS, ModelId, ModelInstance, Renderer3d, SHADOW_MAP_SIZE,
};
