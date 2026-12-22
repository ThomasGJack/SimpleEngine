//! Phase 131 : caméra d'un joueur local. Plusieurs `PlayerView` dans la scène = écran partagé.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Cette entité est la caméra d'un joueur de l'écran.
///
/// En 3D elle accompagne une `Camera3d` ; en 2D, son `Transform` est le centre de la vue. La
/// vue d'un joueur absent (numéro au-dessus du nombre de joueurs) n'est pas affichée.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerView {
    /// Numéro du joueur, à partir de 1.
    pub player: u8,
    /// Place à l'écran : gauche, haut, largeur, hauteur, en part de l'écran (0 à 1). Sans
    /// `rect`, l'écran est partagé en parts égales entre les joueurs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rect: Option<[f32; 4]>,
    /// En 2D : hauteur de la vue en mètres.
    pub view_height: f32,
}

impl Default for PlayerView {
    fn default() -> Self {
        Self {
            player: 1,
            rect: None,
            view_height: 12.0,
        }
    }
}

impl PlayerView {
    /// Vue du joueur `player`, placée automatiquement.
    #[must_use]
    pub fn new(player: u8) -> Self {
        Self {
            player,
            ..Self::default()
        }
    }
}
