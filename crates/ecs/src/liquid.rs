//! Phase 153 : liquides réels posés dans la scène.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

use crate::EntityId;

/// Un liquide dans une cuve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidLayer {
    /// Liquide de la bibliothèque `se_matter` (`water`, `honey`, `sunflower_oil`).
    pub liquid: String,
    /// Volume en m³ (1 litre = 0,001).
    pub volume: f64,
}

/// Tube horizontal par lequel une cuve se vide.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidOutlet {
    /// Diamètre intérieur (m).
    pub diameter: f32,
    /// Longueur (m).
    pub length: f32,
    /// Hauteur au-dessus du fond (m).
    #[serde(default)]
    pub height: f32,
    /// `false` : robinet fermé.
    #[serde(default = "LiquidOutlet::default_open")]
    pub open: bool,
    /// Cuve qui reçoit le liquide ; absente : il est perdu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<EntityId>,
}

impl LiquidOutlet {
    fn default_open() -> bool {
        true
    }
}

/// Cuve, verre ou aquarium rectangulaire. Le `Transform3d` place le **centre du fond** ; les
/// côtés restent alignés sur X et Z (rotation et échelle ignorées).
///
/// ```json
/// "LiquidTank": { "size": [1, 1, 1], "layers": [ { "liquid": "water", "volume": 0.5 } ] }
/// ```
///
/// Les liquides se superposent du plus dense au plus léger. Ils ne se mélangent pas entre eux.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidTank {
    /// Taille intérieure (X, hauteur, Z) en mètres.
    pub size: [f32; 3],
    /// Contenu, rangé du fond vers la surface par la simulation.
    #[serde(default)]
    pub layers: Vec<LiquidLayer>,
    /// Tube de sortie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outlet: Option<LiquidOutlet>,
    /// Hauteur du haut de chaque couche (m), objets plongés compris. Écrite par la simulation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<f32>,
    /// `false` : parois invisibles, pour un liquide posé dans un autre modèle.
    #[serde(default = "LiquidTank::default_glass")]
    pub glass: bool,
}

impl LiquidTank {
    fn default_glass() -> bool {
        true
    }

    /// Surface du fond (m²).
    #[must_use]
    pub fn base_area(&self) -> f64 {
        f64::from(self.size[0]) * f64::from(self.size[2])
    }

    /// Hauteur du haut de chaque couche au-dessus du fond (m) : celle de la simulation, ou
    /// celle des volumes seuls si elle n'a pas encore tourné.
    #[must_use]
    pub fn tops(&self) -> Vec<f32> {
        if self.levels.len() == self.layers.len() {
            return self.levels.clone();
        }
        let area = self.base_area().max(f64::MIN_POSITIVE);
        let mut height = 0.0;
        self.layers
            .iter()
            .map(|l| {
                height += l.volume / area;
                (height as f32).min(self.size[1])
            })
            .collect()
    }

    /// Volume contenu (m³).
    #[must_use]
    pub fn volume(&self) -> f64 {
        self.layers.iter().map(|l| l.volume).sum()
    }
}

/// Film de liquide resté sur un objet mouillé (posé et retiré par la simulation).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WetFilm {
    /// Liquide qui a mouillé l'objet.
    pub liquid: String,
    /// Temps de séchage restant (s), une fois sorti du liquide ; absent : il ne sèche pas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
}
