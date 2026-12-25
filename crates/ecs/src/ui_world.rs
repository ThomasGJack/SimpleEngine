//! Phase 144 : interface reliée au monde. [`MapMarker`] montre une entité sur la minimap et la
//! carte ; [`WorldPanel`] pose un écran `.seui` dans la scène 3D.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Forme d'un repère de carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerShape {
    /// Point rond.
    #[default]
    Dot,
    /// Carré.
    Square,
    /// Losange (objectif).
    Diamond,
    /// Flèche tournée comme l'entité.
    Arrow,
}

/// L'entité apparaît sur les cartes, à sa position.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MapMarker {
    /// Nom écrit sous le repère sur la grande carte.
    pub label: String,
    /// Couleur sRGB (0 à 1) avec alpha.
    pub color: [f32; 4],
    /// Forme.
    pub shape: MarkerShape,
    /// Taille en pixels virtuels (écran de 720 px de haut).
    pub size: f32,
    /// Reste au bord de la minimap quand l'entité en sort (objectif de quête).
    pub edge: bool,
    /// Famille (`shops`, `quests`…) : l'interrupteur `<écran>.layer.<famille>` la masque.
    pub category: String,
    /// Montré.
    pub visible: bool,
}

impl Default for MapMarker {
    fn default() -> Self {
        Self {
            label: String::new(),
            color: [0.95, 0.47, 0.16, 1.0],
            shape: MarkerShape::Dot,
            size: 10.0,
            edge: false,
            category: String::new(),
            visible: true,
        }
    }
}

/// Écran `.seui` posé dans la scène 3D, face vers +Z local : écran d'ordinateur, enseigne,
/// nom au-dessus d'un personnage (avec `billboard`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorldPanel {
    /// Nom de l'écran (`ui/<nom>.seui`).
    pub screen: String,
    /// Largeur et hauteur en mètres.
    pub size: [f32; 2],
    /// Hauteur de l'écran en pixels virtuels ; plus petit = contenu plus gros.
    pub height: f32,
    /// Tourné vers la caméra.
    pub billboard: bool,
    /// Distance d'affichage (m) ; il s'efface sur le dernier quart.
    pub range: f32,
    /// Répond aux clics du joueur.
    pub interactive: bool,
    /// Montré.
    pub visible: bool,
    /// Caméra affichée derrière le contenu de l'écran : nom d'une entité, qui regarde vers son
    /// −Z (caméra de recul, rétroviseur, vidéosurveillance). Vide : aucune. Quand plusieurs
    /// entités ont ce nom, celle qui a le même parent que le panneau.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub camera: String,
    /// Champ de vision vertical de cette caméra, en degrés.
    #[serde(skip_serializing_if = "is_panel_fov")]
    pub camera_fov: f32,
    /// Image de la caméra retournée de gauche à droite, comme dans un rétroviseur.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mirror: bool,
}

/// Champ de vision par défaut d'une caméra de panneau, en degrés.
const PANEL_FOV: f32 = 60.0;

fn is_panel_fov(fov: &f32) -> bool {
    *fov == PANEL_FOV
}

impl Default for WorldPanel {
    fn default() -> Self {
        Self {
            screen: String::new(),
            size: [1.6, 0.9],
            height: 360.0,
            billboard: false,
            range: 40.0,
            interactive: true,
            visible: true,
            camera: String::new(),
            camera_fov: PANEL_FOV,
            mirror: false,
        }
    }
}

/// Hauteurs acceptées d'un panneau, en pixels virtuels.
pub const PANEL_HEIGHT_RANGE: (f32, f32) = (40.0, 1080.0);

impl WorldPanel {
    /// Panneau montrant `screen`.
    #[must_use]
    pub fn new(screen: impl Into<String>) -> Self {
        Self {
            screen: screen.into(),
            ..Self::default()
        }
    }

    /// Taille de l'écran en pixels virtuels, bornée.
    #[must_use]
    pub fn virtual_size(&self) -> [f32; 2] {
        let (lo, hi) = PANEL_HEIGHT_RANGE;
        let height = if self.height.is_finite() {
            self.height.clamp(lo, hi)
        } else {
            Self::default().height
        };
        let [w, h] = self.size.map(|v| v.max(0.01));
        [(height * w / h).clamp(lo, 1920.0), height]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_descriptions_are_enough() {
        let m: MapMarker =
            serde_json::from_str(r#"{"label": "Port", "shape": "diamond"}"#).unwrap();
        assert!(m.visible && m.shape == MarkerShape::Diamond);
        let p: WorldPanel = serde_json::from_str(r#"{"screen": "borne", "size": [2, 1]}"#).unwrap();
        assert_eq!(p.virtual_size(), [720.0, 360.0]);
    }
}
