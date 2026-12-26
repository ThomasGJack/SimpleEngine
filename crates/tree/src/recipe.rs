//! La recette d'un arbre : ce qu'on enregistre dans un fichier `.setree`.

use serde::{Deserialize, Serialize};

use crate::math::Dice;
use crate::species::{TreeKind, names, tree};

/// Version du fichier.
pub const VERSION: u32 = 1;
/// Extension du fichier.
pub const EXTENSION: &str = "setree";

/// Ce qui empêche de faire un arbre.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TreeError {
    /// Espèce absente de la liste.
    #[error("arbre « {0} » inconnu ; arbres possibles : {names}", names = names())]
    UnknownSpecies(String),
    /// Aucune espèce dans la phrase.
    #[error(
        "aucun arbre reconnu dans « {0} » ; arbres possibles : {names} (exemple : « un vieux sapin enneigé »)",
        names = names()
    )]
    NoSpecies(String),
    /// Valeur hors limites.
    #[error("{field} = {value} : attendu entre {low} et {high}")]
    OutOfRange {
        /// Champ.
        field: &'static str,
        /// Valeur reçue.
        value: String,
        /// Plus petite valeur.
        low: f32,
        /// Plus grande valeur.
        high: f32,
    },
    /// Fichier illisible.
    #[error("fichier d'arbre illisible : {0}")]
    Unreadable(String),
}

/// Saison de l'arbre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Season {
    /// Jeunes feuilles.
    Spring,
    /// Plein feuillage.
    #[default]
    Summer,
    /// Feuilles qui tournent et tombent.
    Autumn,
    /// Branches nues, sauf les arbres toujours verts.
    Winter,
}

/// Recette d'un arbre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Version du format.
    #[serde(default = "version")]
    pub version: u32,
    /// Phrase d'origine, si l'arbre a été demandé en mots.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub phrase: String,
    /// Espèce (voir [`crate::TREES`]).
    pub species: String,
    /// Âge (années).
    pub age: f32,
    /// Saison.
    #[serde(default)]
    pub season: Season,
    /// Santé : 1 = en pleine forme, 0 = mort.
    #[serde(default = "one")]
    pub health: f32,
    /// Neige tombée (cm).
    #[serde(default)]
    pub snow: f32,
    /// Force du vent dominant qui l'a penché (0 à 1).
    #[serde(default)]
    pub wind: f32,
    /// D'où vient ce vent (degrés, 0 = de -Z, 90 = de +X).
    #[serde(default)]
    pub wind_from: f32,
    /// Hauteur voulue (m) ; absente : celle de l'espèce à cet âge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Graine : une autre graine donne un autre arbre de la même famille.
    #[serde(default)]
    pub seed: u64,
}

fn version() -> u32 {
    VERSION
}

fn one() -> f32 {
    1.0
}

impl Recipe {
    /// Un adulte en bonne santé, en été.
    ///
    /// # Errors
    /// Espèce inconnue.
    pub fn new(species: &str, seed: u64) -> Result<Self, TreeError> {
        let kind = tree(species).ok_or_else(|| TreeError::UnknownSpecies(species.to_owned()))?;
        Ok(Self {
            version: VERSION,
            phrase: String::new(),
            species: kind.name.to_owned(),
            age: kind.ages[1],
            season: Season::Summer,
            health: 1.0,
            snow: 0.0,
            wind: 0.0,
            wind_from: 270.0,
            height: None,
            seed,
        })
    }

    /// Espèce de l'arbre.
    ///
    /// # Errors
    /// Espèce inconnue.
    pub fn kind(&self) -> Result<&'static TreeKind, TreeError> {
        tree(&self.species).ok_or_else(|| TreeError::UnknownSpecies(self.species.clone()))
    }

    /// Vérifie toutes les valeurs.
    ///
    /// # Errors
    /// La première valeur hors limites, ou l'espèce inconnue.
    pub fn validate(&self) -> Result<(), TreeError> {
        let kind = self.kind()?;
        let check = |field, value: f32, low: f32, high: f32| {
            if (low..=high).contains(&value) {
                Ok(())
            } else {
                Err(TreeError::OutOfRange {
                    field,
                    value: value.to_string(),
                    low,
                    high,
                })
            }
        };
        if self.version != VERSION {
            return Err(TreeError::Unreadable(format!(
                "version {} ; ce moteur lit la version {VERSION}",
                self.version
            )));
        }
        check("age", self.age, 1.0, kind.oldest)?;
        check("health", self.health, 0.0, 1.0)?;
        check("snow", self.snow, 0.0, 100.0)?;
        check("wind", self.wind, 0.0, 1.0)?;
        check("wind_from", self.wind_from, -360.0, 360.0)?;
        if let Some(height) = self.height {
            check("height", height, 0.3, 120.0)?;
        }
        Ok(())
    }

    /// Lit un fichier `.setree`.
    ///
    /// # Errors
    /// JSON invalide ou valeur hors limites.
    pub fn from_json(text: &str) -> Result<Self, TreeError> {
        let recipe: Self =
            serde_json::from_str(text).map_err(|e| TreeError::Unreadable(e.to_string()))?;
        recipe.validate()?;
        Ok(recipe)
    }

    /// Texte du fichier `.setree`.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// Le `n`-ième arbre de la même famille : même espèce et même saison, un autre âge à 15 %
    /// près et d'autres branches. Le numéro 0 est l'arbre lui-même.
    #[must_use]
    pub fn variant(&self, n: u32) -> Self {
        if n == 0 {
            return self.clone();
        }
        let mut dice = Dice::new(self.seed, 0xfa_0000 + u64::from(n));
        let mut other = self.clone();
        let oldest = self.kind().map_or(self.age, |k| k.oldest);
        let factor = 1.0 + 0.15 * dice.around();
        other.age = (self.age * factor).clamp(1.0, oldest);
        other.height = self.height.map(|h| h * factor);
        other.seed = self.seed ^ crate::math::scramble(u64::from(n));
        other
    }

    /// Hauteur (m) et diamètre du tronc à 1,30 m (m) de cet arbre-là : sa graine le place dans
    /// la fourchette publiée.
    ///
    /// # Errors
    /// Espèce inconnue.
    pub fn stature(&self) -> Result<(f32, f32), TreeError> {
        let size = self.kind()?.size_at(self.age);
        let mut dice = Dice::new(self.seed, 1);
        let vigor = dice.range(0.35, 0.95) * (0.5 + 0.5 * self.health.max(0.3));
        // Seul dans un pré, un arbre grossit plus que serré dans un peuplement.
        let girth = dice.range(0.7, 1.0);
        let natural = size.height[0] + (size.height[1] - size.height[0]) * vigor;
        let trunk = (size.trunk[0] + (size.trunk[1] - size.trunk[0]) * girth) / 100.0;
        Ok(match self.height {
            Some(h) => (h, trunk * h / natural),
            None => (natural, trunk),
        })
    }
}
