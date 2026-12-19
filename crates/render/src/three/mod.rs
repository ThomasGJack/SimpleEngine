//! Rendu 3D (phase 17) : modèles `.glb`, caméra perspective, lumière directionnelle,
//! matériaux PBR simples et ombres.

mod camera;
mod light;
mod model;
mod renderer;

pub use camera::Camera3d;
pub use light::DirectionalLight;
pub use model::{MaterialData, MeshData, ModelData, Vertex3d};
pub use renderer::{Frame3d, ModelId, ModelInstance, Renderer3d, SHADOW_MAP_SIZE};
