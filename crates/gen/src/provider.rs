//! Fournisseurs de génération : interfaces communes et générateur intégré (gratuit, local,
//! déterministe). Un service externe (texte → 3D, musique, voix…) s'ajoute en implémentant
//! ces traits ; aucun service payant n'est appelé sans l'accord de Thomas.

use crate::audio::{Mood, SoundKind, generate_babble, generate_music, generate_sound};
use crate::generate::{image_to_model, text_to_model};
use crate::texture::{TextureKind, generate_texture};
use crate::{GenError, Model, StyleGuide};

/// Modèle 3D produit par un fournisseur.
pub struct ProvidedModel {
    /// Modèle brut (avant retopologie, UV, LOD, squelette).
    pub model: Model,
    /// Objet reconnu (pour le manifeste).
    pub object: String,
    /// `true` si c'est un personnage (squelette automatique).
    pub character: bool,
}

/// Génère des modèles 3D.
pub trait ModelProvider: Send {
    /// Nom du fournisseur.
    fn name(&self) -> &str;
    /// Texte → 3D.
    ///
    /// # Errors
    /// [`GenError`] lisible (description non comprise, service indisponible…).
    fn text_to_model(
        &mut self,
        prompt: &str,
        name: &str,
        style: &StyleGuide,
        seed: u64,
    ) -> Result<ProvidedModel, GenError>;
    /// Image → 3D.
    ///
    /// # Errors
    /// [`GenError`] lisible.
    fn image_to_model(
        &mut self,
        png: &[u8],
        name: &str,
        style: &StyleGuide,
    ) -> Result<ProvidedModel, GenError>;
}

/// Génère des textures (PNG).
pub trait TextureProvider: Send {
    /// Nom du fournisseur.
    fn name(&self) -> &str;
    /// Texture décrite par `prompt`.
    ///
    /// # Errors
    /// [`GenError`] lisible.
    fn texture(
        &mut self,
        prompt: &str,
        style: &StyleGuide,
        size: u32,
        seed: u64,
    ) -> Result<Vec<u8>, GenError>;
}

/// Génère des sons, de la musique et des voix (WAV).
pub trait AudioProvider: Send {
    /// Nom du fournisseur.
    fn name(&self) -> &str;
    /// Bruitage décrit par `prompt`.
    ///
    /// # Errors
    /// [`GenError`] lisible.
    fn sound(&mut self, prompt: &str, seed: u64) -> Result<Vec<u8>, GenError>;
    /// Musique d'ambiance décrite par `prompt`, `bars` mesures.
    ///
    /// # Errors
    /// [`GenError`] lisible.
    fn music(&mut self, prompt: &str, bars: u32, seed: u64) -> Result<Vec<u8>, GenError>;
    /// Réplique `text` dite par une voix de hauteur `pitch` (Hz).
    ///
    /// # Errors
    /// [`GenError`] lisible.
    fn voice(&mut self, text: &str, pitch: f32, seed: u64) -> Result<Vec<u8>, GenError>;
}

/// Générateur intégré : recettes de formes, extrusion d'image, textures procédurales,
/// synthèse sonore, voix « babillage ».
#[derive(Debug, Clone, Copy, Default)]
pub struct BuiltinGenerator;

impl ModelProvider for BuiltinGenerator {
    fn name(&self) -> &'static str {
        "intégré"
    }

    fn text_to_model(
        &mut self,
        prompt: &str,
        name: &str,
        style: &StyleGuide,
        seed: u64,
    ) -> Result<ProvidedModel, GenError> {
        let g = text_to_model(prompt, name, style, seed)?;
        Ok(ProvidedModel {
            model: g.model,
            object: g.object.to_owned(),
            character: g.character,
        })
    }

    fn image_to_model(
        &mut self,
        png: &[u8],
        name: &str,
        style: &StyleGuide,
    ) -> Result<ProvidedModel, GenError> {
        Ok(ProvidedModel {
            model: image_to_model(png, name, 1.0, 0.15, style)?,
            object: "image".to_owned(),
            character: false,
        })
    }
}

impl TextureProvider for BuiltinGenerator {
    fn name(&self) -> &'static str {
        "intégré"
    }

    fn texture(
        &mut self,
        prompt: &str,
        style: &StyleGuide,
        size: u32,
        seed: u64,
    ) -> Result<Vec<u8>, GenError> {
        let kind = TextureKind::parse(prompt).map_err(GenError::Request)?;
        generate_texture(kind, style, size, seed)
    }
}

impl AudioProvider for BuiltinGenerator {
    fn name(&self) -> &'static str {
        "intégré"
    }

    fn sound(&mut self, prompt: &str, seed: u64) -> Result<Vec<u8>, GenError> {
        let kind = SoundKind::parse(prompt).map_err(GenError::Request)?;
        Ok(generate_sound(kind, seed))
    }

    fn music(&mut self, prompt: &str, bars: u32, seed: u64) -> Result<Vec<u8>, GenError> {
        Ok(generate_music(Mood::from_text(prompt), bars, seed))
    }

    fn voice(&mut self, text: &str, pitch: f32, seed: u64) -> Result<Vec<u8>, GenError> {
        if text.trim().is_empty() {
            return Err(GenError::Request("réplique vide".to_owned()));
        }
        Ok(generate_babble(text, pitch.clamp(60.0, 600.0), seed))
    }
}
