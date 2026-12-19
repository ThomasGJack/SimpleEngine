//! Rendu 3D (phase 17) : modèles `.glb`, caméra perspective, lumière directionnelle,
//! matériaux PBR simples et ombres.
//! Phase 21 : géométrie massive ([`MassiveRenderer`]), modèles intégrés (`@sapin`…).

mod builtin;
mod camera;
mod light;
mod massive;
mod model;
mod renderer;

pub use builtin::BUILTIN_MODELS;
pub use camera::Camera3d;
pub use light::DirectionalLight;
pub use massive::{
    FieldId, FieldSettings, LodChain, LodMesh, LodVertex, MassiveRenderer, MassiveStats,
    ScatterInstance, ScatterSettings,
};
pub use model::{MaterialData, MeshData, ModelData, Vertex3d};
pub use renderer::{Frame3d, ModelId, ModelInstance, Renderer3d, SHADOW_MAP_SIZE};
