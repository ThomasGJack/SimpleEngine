//! `se_pixel` — pixel art de SimpleEngine (phase 14).
//!
//! - [`SpriteDoc`] : sprite éditable (`.sesprite`) avec calques, frames, durées et clips ;
//! - [`Palette`] : palette du projet (`.sepalette`) ;
//! - outils de dessin ([`Brush`], [`DrawOp`]) : crayon, gomme, ligne, rectangle, cercle,
//!   remplissage, pipette, symétrie ;
//! - export en spritesheet + [`AnimSheet`] (`.seanim`), aperçu et pelure d'oignon ;
//! - import Aseprite ([`import_aseprite`]) ;
//! - effets ([`rotsprite`], [`palette_swap`], [`outline`], [`apply_pixel_style`]) ;
//! - animation en jeu : composant [`SpriteAnimation`] et système [`animate_sprites`] ;
//! - état de l'éditeur ([`PixelEditor`]) partagé par le panneau egui.
//!
//! Le crate ne dépend d'aucune bibliothèque graphique : il tourne sur le serveur, dans les
//! tests et derrière le MCP.

mod anim;
mod aseprite;
mod canvas;
mod color;
mod component;
mod draw;
mod editor;
mod effects;
mod error;
mod palette;
mod sprite;

pub use anim::{
    ANIM_EXTENSION, ANIM_VERSION, AnimFrame, AnimSheet, Export, export_sheet, onion_skin, preview,
};
pub use aseprite::import_aseprite;
pub use canvas::{Canvas, MAX_SIZE, check_size};
pub use color::Rgba;
pub use component::{
    ANIM_RELOAD_TICKS, AnimLibrary, SpriteAnimation, animate_sprites, animate_sprites_by,
    register_pixel_components,
};
pub use draw::{Brush, DrawOp, Symmetry, pick};
pub use editor::{PixelEditor, Tool};
pub use editor::{derived_paths, save_command};
pub use effects::{
    apply_pixel_style, normal_map, outline, palette_swap, parse_hex_color, rotsprite, scale2x,
};
pub use error::PixelError;
pub use palette::{PALETTE_EXTENSION, PALETTE_VERSION, Palette};
pub use sprite::{
    Clip, DEFAULT_FRAME_MS, Frame, Layer, PIXEL_ALPHABET, SPRITE_EXTENSION, SPRITE_VERSION,
    SpriteDoc,
};
