//! Demande et réponse du calcul de la lumière d'un décor fixe, entre ceux qui le veulent (éditeur,
//! outils MCP) et le rendu qui sait suivre la lumière. Sans demande, rien ne tourne.
//!
//! Le calcul avance par tranches : une demande dit combien de secondes y passer, la réponse dit où
//! il en est. Redemander la même chose continue.

use serde::{Deserialize, Serialize};

use crate::prelude::Resource;
use crate::world::World;

/// Extension d'un fichier de lumière précalculée.
pub const LIGHT_EXTENSION: &str = "selight";

/// Finesse d'un calcul de lumière.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightBakeQuality {
    /// Pour se faire une idée : rapide, un peu tacheté.
    Draft,
    /// Pour un jeu.
    #[default]
    Normal,
    /// Pour une version à publier : plusieurs fois plus long.
    Fine,
}

/// Ce qu'il faut calculer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LightBakeOrder {
    /// Fichier `.selight` à écrire, depuis le dossier des assets.
    pub file: String,
    /// Finesse.
    #[serde(default)]
    pub quality: LightBakeQuality,
    /// Mémoire vidéo au plus (Mo).
    pub max_megabytes: f32,
    /// Temps de calcul avant de rendre la main (s).
    pub seconds: f32,
    /// Repartir de zéro au lieu de continuer un calcul commencé.
    #[serde(default)]
    pub restart: bool,
    /// Objets qui bougent sans que le moteur puisse le deviner, par identifiant.
    #[serde(default)]
    pub moving: Vec<u64>,
}

/// Où en est un calcul.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LightBakeState {
    /// Fichier demandé.
    pub file: String,
    /// Avancement, de 0 à 1.
    pub done: f32,
    /// Vrai quand le fichier est écrit.
    pub finished: bool,
    /// Objets du décor fixe éclairés.
    pub still: u32,
    /// Objets laissés de côté parce qu'ils peuvent bouger.
    pub left_out: u32,
    /// Points mesurés.
    pub points: u32,
    /// Mémoire vidéo de la lumière en jeu (Mo), une fois finie.
    pub megabytes: f32,
    /// Temps de calcul passé (s).
    pub seconds: f32,
}

/// Calcul de lumière demandé, et sa dernière réponse.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct LightBake {
    /// Tranche de calcul demandée.
    pub order: Option<LightBakeOrder>,
    /// Où il en est, ou pourquoi il est impossible.
    pub answer: Option<Result<LightBakeState, String>>,
}

impl LightBake {
    /// Vrai si une tranche de calcul attend dans ce monde.
    #[must_use]
    pub fn waiting(world: &World) -> bool {
        (world.get_resource::<Self>()).is_some_and(|b| b.order.is_some())
    }
}
