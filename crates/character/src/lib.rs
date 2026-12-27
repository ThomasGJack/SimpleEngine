//! `se_character` — personnages modulaires (phase 32), sans GPU : le serveur, le MCP et les
//! tests s'en servent sans fenêtre ; le client les dessine (`client::character_view`).
//!
//! - [`Catalog`] : pièces `.glb` sur l'armature commune de `personnage.glb`
//!   (`assets/characters/catalog.json`).
//! - [`Character`] : composant ECS et contenu d'un `.secharacter` (pièces, couleurs, blend
//!   shapes, proportions), tirage au hasard déterministe, modification partielle validée.
//! - [`LipSync`] : ce qu'un personnage dit ; [`speech`] en tire les lèvres dans treize langues, et cale
//!   un texte sur une voix.
//! - [`Expression`] : ce qu'il ressent ; [`face`] réunit émotions, parole et regard en muscles.
//! - [`say`] : une réplique suffit, bouche et visage se règlent d'après ses mots.
//! - [`Cloth`] : réglage d'un vêtement simulé (calcul dans `se_cloth`, côté client).
//! - [`Figure`] (phase 77) : personnage réaliste (morphologie, visage, peau, cheveux par
//!   mèches, yeux, dents, LOD), créé aussi depuis une description en français.
//! - Miroir (phase 78) : capture faciale locale depuis une vidéo, une webcam ou la voix seule
//!   ([`FaceTracker`], [`analyze_voice`]), clip `.seface` ([`FaceClip`]), [`FaceCapture`].

mod catalog;
mod character;
mod cloth;
mod error;
pub mod face;
mod figure;
mod lipsync;
mod mirror;
mod say;
pub mod speech;

pub use catalog::{
    CATALOG_DIR, CATALOG_VERSION, Catalog, EyeCenters, PartInfo, REQUIRED_SLOTS, SLOTS, SoftPart,
};
pub use character::{
    CHARACTER_EXTENSION, CHARACTER_VERSION, COLOR_KEYS, Character, MOUTH_MORPHS, PROPORTION_RANGE,
    PartDraw, Proportions, Rng, TRAIT_MORPHS, color_key, parse_hex, srgb_to_linear, to_hex,
};
pub use cloth::{CLOTH_SOLVERS, Cloth};
pub use error::CharacterError;
pub use face::{Emotion, Expression, Feeling};
pub use figure::{
    BEARD_STYLES, BODY_SLIDERS, DescriptionReport, Eyes, FACE_PRESETS, FACE_SLIDERS,
    FIGURE_EXTENSION, FIGURE_VERSION, Face, Figure, FigureLod, HAIR_STYLES, Hair, HairStrand,
    Makeup, ORIGINS, OUTFIT_SLOTS, Skin, Teeth,
};
pub use lipsync::{LipSync, Viseme, VisemeKey, advance_lipsync};
pub use mirror::{
    CHANNELS, FACE_CHANNELS, FACE_CLIP_EXTENSION, FACE_CLIP_VERSION, FaceCapture, FaceClip,
    FaceTracker, VOICE_FPS, VideoFrame, advance_face_capture, analyze_voice, combine,
};
pub use say::{Line, express, say, world_time};

use se_core::Engine;
use se_ecs::{ComponentRegistry, EcsError};

/// Enregistre « Character », « LipSync », « Cloth », « Figure », « FaceCapture » et
/// « Expression » dans le registre (scènes, MCP).
///
/// # Errors
/// [`EcsError::DuplicateName`] si déjà enregistrés.
pub fn register_character_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<Character>("Character")?;
    registry.register::<LipSync>("LipSync")?;
    registry.register::<Cloth>("Cloth")?;
    registry.register::<Figure>("Figure")?;
    registry.register::<FaceCapture>("FaceCapture")?;
    registry.register::<Expression>("Expression")
}

/// Installe les personnages : composants + système à pas fixe du lip sync.
///
/// # Errors
/// Voir [`register_character_components`].
pub fn install_character(engine: &mut Engine) -> Result<(), EcsError> {
    register_character_components(&mut engine.registry)?;
    engine.add_fixed_systems((advance_lipsync, advance_face_capture));
    Ok(())
}

/// Fonction d'aperçu PNG d'un personnage et de sa `Figure` (largeur, hauteur), fournie par l'application qui a
/// un GPU (le client) et rangée dans le monde comme ressource non-`Send` : l'outil MCP
/// `character_preview` s'en sert.
pub type PreviewFn =
    Box<dyn FnMut(&Character, Option<&Figure>, u32, u32) -> Result<Vec<u8>, String>>;

/// Ressource non-`Send` : aperçu des personnages (voir [`PreviewFn`]).
pub struct CharacterPreviewer(pub PreviewFn);

/// Lumières d'un portrait.
pub const PORTRAIT_LIGHTS: [&str; 4] = ["contre-jour", "soleil", "ombre", "lampe"];

/// Portrait demandé à [`CharacterPortraitist`].
#[derive(Debug, Clone, PartialEq)]
pub struct PortraitAsk {
    /// Une des [`PORTRAIT_LIGHTS`].
    pub light: String,
    /// Angle de l'œil autour de la tête (degrés, 0 : de face, positif vers sa gauche).
    pub turn: f32,
    /// Largeur et hauteur de chaque image.
    pub size: (u32, u32),
    /// Tirages par pixel de l'image de référence ; 0 : image du jeu seule.
    pub samples: u32,
}

/// Lumière d'une zone du visage dans l'image du jeu et dans la référence (RVB linéaire).
#[derive(Debug, Clone, PartialEq)]
pub struct PortraitZone {
    /// Nom de la zone (« front », « joue droite »…).
    pub name: String,
    /// Dans l'image du jeu.
    pub realtime: [f32; 3],
    /// Dans l'image de référence.
    pub reference: [f32; 3],
    /// Écart relatif de la somme des trois couleurs.
    pub gap: f32,
}

/// Portrait rendu.
#[derive(Debug, Clone, PartialEq)]
pub struct Portrait {
    /// Image PNG : à gauche le jeu, à droite la référence (si elle a été calculée).
    pub png: Vec<u8>,
    /// Écarts par zone visible.
    pub zones: Vec<PortraitZone>,
    /// Écart moyen sur tout le visage, en part de la lumière.
    pub gap: Option<f32>,
    /// Pourquoi la référence manque.
    pub note: Option<String>,
}

/// Fonction qui fait un portrait et le compare à l'image de référence.
pub type PortraitFn =
    Box<dyn FnMut(&Character, Option<&Figure>, &PortraitAsk) -> Result<Portrait, String>>;

/// Ressource non-`Send` : portraits des personnages (outil MCP `character_portrait`), fournis par
/// l'application qui a un GPU.
pub struct CharacterPortraitist(pub PortraitFn);

/// Petit film demandé à [`CharacterFilmer`] : le personnage de près, qui dit sa réplique.
#[derive(Debug, Clone, PartialEq)]
pub struct FilmAsk {
    /// Ce qu'il dit ; `start` compte depuis le début du film.
    pub speech: Option<LipSync>,
    /// Ce qu'il ressent, aux mêmes instants.
    pub expression: Expression,
    /// Largeur et hauteur.
    pub size: (u32, u32),
    /// Angle de l'œil autour de la tête (degrés).
    pub turn: f32,
    /// Instants à dessiner (s).
    pub instants: Vec<f64>,
}

/// Fonction qui filme un personnage : une image RGBA par instant demandé.
pub type FilmFn =
    Box<dyn FnMut(&Character, Option<&Figure>, &FilmAsk) -> Result<Vec<Vec<u8>>, String>>;

/// Ressource non-`Send` : films de visage (outil MCP `face_film`), fournis par l'application qui a un
/// GPU.
pub struct CharacterFilmer(pub FilmFn);
