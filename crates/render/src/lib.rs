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

mod camera;
mod error;
mod filter;
mod gpu;
mod offscreen;
mod sprite;
mod texture;
mod three;
mod window;

pub use camera::Camera2d;
pub use error::RenderError;
pub use filter::TextureFilter;
pub use gpu::GpuContext;
pub use offscreen::OffscreenRenderer;
pub use sprite::{Sprite, SpriteRenderer};
pub use texture::{ImageData, TextureId};
pub use three::{
    AnimChannel, AnimProperty, AnimationClip, AnimationPose, Camera3d, DirectionalLight, Frame3d,
    Interpolation, MaterialData, MeshData, ModelData, ModelId, ModelInstance, NodeData, Renderer3d,
    SHADOW_MAP_SIZE, Skeleton, SkinData, SkinVertex, Vertex3d,
};
pub use three::{
    BAKE_FPS, BakedAnimation, BakedClip, CROWD_LEVELS, CrowdAgent, CrowdConfig, CrowdFrameStats,
    CrowdModelId, CrowdPlanner, CrowdRenderer, CrowdShape, DEBUG_FRIEND_COLOR, DEBUG_LEVEL_COLORS,
    IMPOSTOR_ANGLES, IMPOSTOR_FRAMES, IMPOSTOR_LEVEL, IMPOSTOR_TILE, PlannedInstance,
    impostor_fade, joint_names, quantize_time, select_level,
};
pub use window::{FrameStatus, WindowRenderer};
