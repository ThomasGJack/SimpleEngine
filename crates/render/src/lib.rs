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
//! Phase 21 : géométrie massive ([`MassiveRenderer`]) — culling GPU, instancing, LOD auto,
//! imposteurs, streaming par cellules. Accessible par [`Renderer3d::massive_mut`].

mod camera;
mod error;
mod filter;
mod gpu;
pub mod ktx2;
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
    AnimChannel, AnimProperty, AnimationClip, AnimationPose, BUILTIN_MODELS, Camera3d,
    DirectionalLight, FieldId, FieldSettings, Frame3d, Interpolation, LodChain, LodMesh, LodVertex,
    MassiveRenderer, MassiveStats, MaterialData, MeshData, ModelData, ModelId, ModelInstance,
    NodeData, Renderer3d, SHADOW_MAP_SIZE, ScatterInstance, ScatterSettings, Skeleton, SkinData,
    SkinVertex, Vertex3d,
};
pub use three::{
    BAKE_FPS, BakedAnimation, BakedClip, CROWD_LEVELS, CrowdAgent, CrowdConfig, CrowdFrameStats,
    CrowdModelId, CrowdPlanner, CrowdRenderer, CrowdShape, DEBUG_FRIEND_COLOR, DEBUG_LEVEL_COLORS,
    IMPOSTOR_ANGLES, IMPOSTOR_FRAMES, IMPOSTOR_LEVEL, IMPOSTOR_TILE, PlannedInstance,
    impostor_fade, joint_names, quantize_time, select_level,
};
pub use window::{FrameStatus, WindowRenderer};

/// Dessin fourni par un autre crate (ex. `se_render2d`) : reçoit le contexte GPU,
/// l'encodeur de l'image, la vue de la cible et sa taille en pixels.
pub type CustomDraw<'a> = dyn FnMut(
        &GpuContext,
        &mut wgpu::CommandEncoder,
        &wgpu::TextureView,
        (u32, u32),
    ) -> Result<(), RenderError>
    + 'a;
