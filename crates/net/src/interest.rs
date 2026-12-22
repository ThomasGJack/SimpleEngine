//! **Intérêt par couches** (phase 100) : dans sa zone d'intérêt (grille AOI de la phase 9),
//! chaque entité est classée pour chaque spectateur dans une couche qui fixe sa cadence
//! d'envoi et le poids de sa priorité.
//!
//! | Couche | Qui | Cadence | Poids |
//! |---|---|---|---|
//! | [`InterestLayer::Near`] | à moins de [`NEAR_RADIUS`] | 20 Hz | 1 |
//! | [`InterestLayer::Visible`] | devant le spectateur (cône de ± [`VIEW_HALF_ANGLE_DEG`]°) ; en 2D, à l'écran ([`VIEW_RADIUS_2D`]) | 20 Hz jusqu'à [`FULL_RATE_DISTANCE`], 10 Hz au-delà | 1 |
//! | [`InterestLayer::Audible`] | entité sonore ([`NetAudible`]) à portée d'oreille | idem | 0,5 |
//! | [`InterestLayer::Peripheral`] | le reste (derrière, silencieux) | idem | 0,25 |
//!
//! La cadence ne descend à 10 Hz qu'au-delà de [`FULL_RATE_DISTANCE`] (comme en phase 9) :
//! plus près, un échantillon tous les 2 ticks laisserait l'interpolation (≈ 100 ms) à court
//! d'échantillons au moindre retard et l'entité se figerait une image. Quand le budget est
//! serré, c'est le **poids** qui fait la différence : les entités derrière soi et
//! silencieuses passent après celles qu'on voit ou qu'on entend.
//!
//! La couche ne change jamais **ce que** le client connaît (l'AOI décide), seulement la
//! fréquence et l'ordre des mises à jour quand le budget est serré. Un joueur qui se
//! retourne voit les entités de derrière rattraper leur retard au tick suivant : leur
//! priorité accumulée les fait passer devant.

use bevy_ecs::component::Component;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Rayon (m) de la couche « proche » : tout y est envoyé à pleine cadence.
pub const NEAR_RADIUS: f32 = 20.0;
/// Demi-angle (degrés) du cône de vue en 3D, large pour couvrir une caméra à la troisième
/// personne qui ne regarde pas exactement où va l'avatar.
pub const VIEW_HALF_ANGLE_DEG: f32 = 75.0;
/// Rayon (m) de la couche « visible » en 2D (vue de dessus : tout l'écran).
pub const VIEW_RADIUS_2D: f32 = 32.0;
/// Distance (m) jusqu'à laquelle une entité visible garde la pleine cadence.
pub const FULL_RATE_DISTANCE: f32 = 50.0;

/// Entité sonore (phase 100) : portée (m) à laquelle on l'entend. Une entité sonore hors du
/// champ de vision reste dans la couche « audible » (poids 0,5) au lieu de
/// « périphérique » : un moteur ou des pas derrière soi se placent bien à l'oreille.
/// `{"NetAudible": 40.0}` dans une scène ou via `set_component`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NetAudible(pub f32);

/// Rayon (m) de ce qui se voit ou s'entend de loin : un grand sol, un lac, le soleil. Le joueur
/// garde l'entité tant qu'il est à moins de ce rayon **en plus** de la zone d'intérêt.
/// `{"NetReach": 400.0}` dans une scène ou via `set_component` ; sinon le serveur le déduit de
/// la taille ([`AutoReach`]).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NetReach(pub f32);

/// Rayon déduit par le serveur, quand [`NetReach`] n'est pas posé. Infini : connue partout.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct AutoReach(pub f32);

/// Rayon `reach` (m) en cellules de `cell_size` mètres.
#[must_use]
pub fn reach_cells(reach: f32, cell_size: f32) -> i32 {
    // Une valeur absurde ne rend jamais l'entité moins visible ; la borne évite tout débordement.
    if reach > 0.0 {
        (reach / cell_size).ceil().min(1e9) as i32
    } else {
        0
    }
}

/// Couche d'intérêt d'une entité pour un spectateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InterestLayer {
    /// Tout près.
    Near,
    /// Dans le champ de vision.
    Visible,
    /// Entendue mais pas vue.
    Audible,
    /// Ni vue ni entendue (dans l'AOI quand même).
    Peripheral,
}

impl InterestLayer {
    /// Toutes les couches, dans l'ordre (index de [`InterestLayer::index`]).
    pub const ALL: [Self; 4] = [Self::Near, Self::Visible, Self::Audible, Self::Peripheral];

    /// Index 0..4 (tableaux de mesures).
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }

    /// Nom court (`near`, `visible`, `audible`, `peripheral`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Near => "near",
            Self::Visible => "visible",
            Self::Audible => "audible",
            Self::Peripheral => "peripheral",
        }
    }

    /// Envoi au plus un tick sur `interval_ticks` (1 = 20 Hz, 2 = 10 Hz).
    #[must_use]
    pub fn interval_ticks(self, distance: f32) -> u32 {
        self.interval_ticks_sq(distance * distance)
    }

    /// Comme [`InterestLayer::interval_ticks`], avec le carré de la distance.
    #[must_use]
    pub fn interval_ticks_sq(self, distance_sq: f32) -> u32 {
        match self {
            Self::Near => 1,
            _ if distance_sq <= FULL_RATE_DISTANCE * FULL_RATE_DISTANCE => 1,
            _ => 2,
        }
    }

    /// Poids appliqué au gain de priorité.
    #[must_use]
    pub fn weight(self) -> f32 {
        match self {
            Self::Near | Self::Visible => 1.0,
            Self::Audible => 0.5,
            Self::Peripheral => 0.25,
        }
    }
}

/// Point de vue d'un spectateur pour le classement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewPoint {
    /// Position dans le plan.
    pub position: Vec2,
    /// Direction du regard (unitaire) en 3D ; `None` en 2D (vue de dessus).
    pub facing: Option<Vec2>,
    /// Cosinus du demi-angle du cône (calculé une fois).
    cos_limit: f32,
}

impl ViewPoint {
    /// Point de vue 2D (vue de dessus, pas de cône).
    #[must_use]
    pub fn top_down(position: Vec2) -> Self {
        Self {
            position,
            facing: None,
            cos_limit: VIEW_HALF_ANGLE_DEG.to_radians().cos(),
        }
    }

    /// Point de vue 3D : `yaw` = lacet du plan (voir [`crate::yaw_towards`]).
    #[must_use]
    pub fn facing_yaw(position: Vec2, yaw: f32) -> Self {
        Self {
            position,
            facing: Some(Vec2::new(-yaw.sin(), yaw.cos())),
            cos_limit: VIEW_HALF_ANGLE_DEG.to_radians().cos(),
        }
    }

    /// Couche d'une entité en `position` (portée sonore `audible`, si elle en a une).
    #[must_use]
    pub fn classify(&self, position: Vec2, audible: Option<f32>) -> InterestLayer {
        let offset = position - self.position;
        self.classify_offset(offset, offset.length_squared(), audible)
    }

    /// Comme [`ViewPoint::classify`], avec l'écart et le **carré** de la distance déjà
    /// calculés (aucune racine carrée : appelé pour chaque entité de chaque spectateur).
    #[must_use]
    pub fn classify_offset(
        &self,
        offset: Vec2,
        distance_sq: f32,
        audible: Option<f32>,
    ) -> InterestLayer {
        if distance_sq <= NEAR_RADIUS * NEAR_RADIUS {
            return InterestLayer::Near;
        }
        let seen = match self.facing {
            None => distance_sq <= VIEW_RADIUS_2D * VIEW_RADIUS_2D,
            Some(facing) => {
                let dot = offset.dot(facing);
                dot >= 0.0 && dot * dot >= self.cos_limit * self.cos_limit * distance_sq
            }
        };
        if seen {
            InterestLayer::Visible
        } else if audible.is_some_and(|r| distance_sq <= r * r) {
            InterestLayer::Audible
        } else {
            InterestLayer::Peripheral
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::yaw_towards;

    #[test]
    fn layers_in_3d() {
        // Regard vers +Y du plan (−Z du monde).
        let view = ViewPoint::facing_yaw(Vec2::ZERO, yaw_towards(Vec2::Y));
        assert_eq!(
            view.classify(Vec2::new(5.0, -5.0), None),
            InterestLayer::Near
        );
        assert_eq!(
            view.classify(Vec2::new(0.0, 80.0), None),
            InterestLayer::Visible
        );
        assert_eq!(
            view.classify(Vec2::new(60.0, 30.0), None),
            InterestLayer::Visible
        );
        assert_eq!(
            view.classify(Vec2::new(0.0, -60.0), None),
            InterestLayer::Peripheral
        );
        assert_eq!(
            view.classify(Vec2::new(0.0, -30.0), Some(40.0)),
            InterestLayer::Audible
        );
        assert_eq!(
            view.classify(Vec2::new(0.0, -60.0), Some(40.0)),
            InterestLayer::Peripheral
        );
    }

    #[test]
    fn layers_in_2d_and_cadence() {
        let view = ViewPoint::top_down(Vec2::ZERO);
        assert_eq!(
            view.classify(Vec2::new(-30.0, 0.0), None),
            InterestLayer::Visible
        );
        assert_eq!(
            view.classify(Vec2::new(-70.0, 0.0), None),
            InterestLayer::Peripheral
        );
        assert_eq!(InterestLayer::Near.interval_ticks(5.0), 1);
        assert_eq!(InterestLayer::Visible.interval_ticks(30.0), 1);
        assert_eq!(InterestLayer::Visible.interval_ticks(90.0), 2);
        assert_eq!(InterestLayer::Peripheral.interval_ticks(30.0), 1);
        assert_eq!(InterestLayer::Peripheral.interval_ticks(80.0), 2);
        assert!(InterestLayer::Audible.weight() > InterestLayer::Peripheral.weight());
    }
}
