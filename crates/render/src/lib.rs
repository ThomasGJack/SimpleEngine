//! `se_render` — rendu wgpu de SimpleEngine : sprites, batching, caméra, capture d'écran.
//!
//! Phase 1 : contexte GPU, rendu de sprites PNG dans une fenêtre `winit` ou hors écran,
//! caméra 2D orthographique (Y vers le haut, 1 unité = 1 mètre), filtrage `nearest` / `linear`.
//!
//! Point d'entrée habituel : [`WindowRenderer`] pour une fenêtre, [`OffscreenRenderer`]
//! pour les tests et le mode sans fenêtre.

mod camera;
mod error;
mod filter;
mod gpu;
mod offscreen;
mod sprite;
mod texture;
mod window;

pub use camera::Camera2d;
pub use error::RenderError;
pub use filter::TextureFilter;
pub use gpu::GpuContext;
pub use offscreen::OffscreenRenderer;
pub use sprite::{Sprite, SpriteRenderer};
pub use texture::{ImageData, TextureId};
pub use window::{FrameStatus, WindowRenderer};
