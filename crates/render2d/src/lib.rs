//! `se_render2d` — rendu 2D avancé de SimpleEngine (phase 25).
//!
//! - [`Renderer2d`] : sprites instanciés avec **normal maps**, **lumières 2D** (point et
//!   spot, jusqu'à [`MAX_LIGHTS`] par image) et **ombres** projetées par des occulteurs
//!   (masque + marche de rayon dans le shader). Sans éclairage, rendu identique au moteur de
//!   sprites de base.
//! - [`parallax_sprites`], [`weather_sprites`] : décors en parallax et météo 2D
//!   déterministes ; [`generate_normal_map`] : normal map tirée d'une image.
//!
//! - [`billboard_model`], [`billboard_matrix`] : mode 2.5D, sprites dans le monde 3D,
//!   éclairés par le soleil et projetant une ombre à la forme exacte de leurs pixels.
//!
//! Se branche sur une fenêtre ou une cible hors écran de `se_render` via
//! `WindowRenderer::render_custom` / `OffscreenRenderer::render_custom`.

mod billboard;
mod effects;
mod renderer;

pub use billboard::{ALPHA_CUTOFF, Facing, billboard_matrix, billboard_model};
pub use effects::{
    MAX_WEATHER_PARTICLES, Weather, WeatherKind, generate_normal_map, parallax_sprites,
    weather_sprites,
};
pub use renderer::{DrawStats, Frame2d, Light2d, MAX_LIGHTS, Occluder, Renderer2d, Sprite2d};
