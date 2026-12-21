//! `se_character` — personnages modulaires (phase 32), sans GPU : le serveur, le MCP et les
//! tests s'en servent sans fenêtre ; le client les dessine (`client::character_view`).
//!
//! - [`Catalog`] : pièces `.glb` sur l'armature commune de `personnage.glb`
//!   (`assets/characters/catalog.json`).
//! - [`Character`] : composant ECS et contenu d'un `.secharacter` (pièces, couleurs, blend
//!   shapes, proportions), tirage au hasard déterministe, modification partielle validée.
//! - [`LipSync`] : visèmes depuis un texte français ou une enveloppe audio.
//! - [`Cloth`] : réglage d'un vêtement simulé (calcul dans `se_cloth`, côté client).
//! - [`Figure`] (phase 77) : personnage réaliste (morphologie, visage, peau, cheveux par
//!   mèches, yeux, dents, LOD), créé aussi depuis une description en français.

mod catalog;
mod character;
mod cloth;
mod error;
mod figure;
mod lipsync;

pub use catalog::{CATALOG_DIR, CATALOG_VERSION, Catalog, PartInfo, REQUIRED_SLOTS, SLOTS};
pub use character::{
    CHARACTER_EXTENSION, CHARACTER_VERSION, COLOR_KEYS, Character, MOUTH_MORPHS, PROPORTION_RANGE,
    PartDraw, Proportions, Rng, color_key, parse_hex,
};
pub use cloth::{CLOTH_SOLVERS, Cloth};
pub use error::CharacterError;
pub use figure::{
    BEARD_STYLES, BODY_SLIDERS, DescriptionReport, Eyes, FACE_PRESETS, FACE_SLIDERS,
    FIGURE_EXTENSION, FIGURE_VERSION, Face, Figure, FigureLod, HAIR_STYLES, Hair, HairStrand,
    Makeup, OUTFIT_SLOTS, Skin, Teeth,
};
pub use lipsync::{LipSync, Viseme, VisemeKey, advance_lipsync, phonemes_fr};

use se_core::Engine;
use se_ecs::{ComponentRegistry, EcsError};

/// Enregistre « Character », « LipSync », « Cloth » et « Figure » dans le registre (scènes,
/// MCP).
///
/// # Errors
/// [`EcsError::DuplicateName`] si déjà enregistrés.
pub fn register_character_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<Character>("Character")?;
    registry.register::<LipSync>("LipSync")?;
    registry.register::<Cloth>("Cloth")?;
    registry.register::<Figure>("Figure")
}

/// Installe les personnages : composants + système à pas fixe du lip sync.
///
/// # Errors
/// Voir [`register_character_components`].
pub fn install_character(engine: &mut Engine) -> Result<(), EcsError> {
    register_character_components(&mut engine.registry)?;
    engine.add_fixed_systems(advance_lipsync);
    Ok(())
}

/// Fonction d'aperçu PNG d'un personnage (largeur, hauteur), fournie par l'application qui a
/// un GPU (le client) et rangée dans le monde comme ressource non-`Send` : l'outil MCP
/// `character_preview` s'en sert.
pub type PreviewFn = Box<dyn FnMut(&Character, u32, u32) -> Result<Vec<u8>, String>>;

/// Ressource non-`Send` : aperçu des personnages (voir [`PreviewFn`]).
pub struct CharacterPreviewer(pub PreviewFn);
