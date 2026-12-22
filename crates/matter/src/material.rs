use std::collections::BTreeMap;

use serde::Serialize;

use crate::{Property, Quantity};

/// Couleur diffuse d'un matériau opaque (sRVB linéaire).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Color {
    /// Rouge, vert, bleu linéaires, de 0 à 1.
    pub value: [f32; 3],
    /// Source.
    pub source: String,
    /// `true` : couleur choisie pour l'affichage, jamais mesurée.
    pub estimated: bool,
    /// Remarque.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Part du son absorbée par la surface, par bande d'octave.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BandAbsorption {
    /// Coefficients de 0 à 1 à 125, 250, 500, 1000, 2000, 4000 et parfois 8000 Hz.
    pub value: Vec<f32>,
    /// Source.
    pub source: String,
    /// Paroi mesurée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Absorption ou diffusion par mètre traversé, en rouge, vert et bleu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Coefficients {
    /// Coefficients (1/m) dans le rouge, le vert et le bleu.
    pub value: [f64; 3],
    /// Source.
    pub source: String,
    /// `true` : choisis pour l'affichage, jamais mesurés.
    pub estimated: bool,
    /// Remarque.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Matériau réel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Material {
    /// Identifiant (`steel`, `wood_oak_white_white`).
    pub id: String,
    /// Famille (`metal`, `wood`, `stone`…).
    pub family: String,
    /// Nom français.
    pub name_fr: String,
    /// Nom anglais.
    pub name_en: String,
    /// Autres noms acceptés.
    pub aliases: Vec<String>,
    /// Nom latin d'une essence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latin: Option<String>,
    /// Numéro atomique d'un élément pur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<u8>,
    /// Matières plus générales, de la plus précise à la plus large (frottement, rouille…).
    pub tags: Vec<String>,
    /// Finition habituelle.
    pub finish: String,
    /// Modèle d'éclairage (`standard`, `glass`, `cloth`, `subsurface`, `hair`).
    pub shading: String,
    /// Motif (`none`, `wood`, `marble`, `noise`).
    pub pattern: String,
    /// Spectre optique (voir [`crate::Library::spectrum`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spectrum: Option<String>,
    /// Pourquoi ce spectre, s'il vient d'une matière voisine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spectrum_note: Option<String>,
    /// Couleur, absente si elle se calcule depuis le spectre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Absorption de la lumière dans la masse d'un liquide sans spectre mesuré.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub absorption: Option<Coefficients>,
    /// Diffusion réduite de la lumière dans la masse (lait, sang).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scattering: Option<Coefficients>,
    /// Absorption acoustique, absente si jamais mesurée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_absorption: Option<BandAbsorption>,
    /// Grandeurs mesurées. Une propriété absente est inconnue.
    #[serde(skip)]
    pub properties: BTreeMap<Property, Quantity>,
}

impl Material {
    /// Grandeur mesurée, ou `None` si elle est inconnue.
    #[must_use]
    pub fn get(&self, property: Property) -> Option<&Quantity> {
        self.properties.get(&property)
    }

    /// Valeur seule, ou `None` si elle est inconnue.
    #[must_use]
    pub fn value(&self, property: Property) -> Option<f64> {
        self.get(property).map(|q| q.value)
    }

    /// `true` si le matériau est de cette matière plus générale (`metal`, `wood`…).
    #[must_use]
    pub fn is(&self, tag: &str) -> bool {
        self.id == tag || self.tags.iter().any(|t| t == tag)
    }

    /// `true` si la lumière le traverse.
    #[must_use]
    pub fn is_transparent(&self) -> bool {
        self.shading == "glass"
    }

    /// `true` pour un liquide.
    #[must_use]
    pub fn is_liquid(&self) -> bool {
        self.is("liquid")
    }

    /// `true` pour un gaz.
    #[must_use]
    pub fn is_gas(&self) -> bool {
        self.is("gas")
    }

    /// Classes cherchées dans les tables de contact, de la plus précise à la plus large.
    pub(crate) fn classes(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.id.as_str()).chain(self.tags.iter().map(String::as_str))
    }
}
