//! Composants de la foule serrée : la personne, la sortie, l'alarme.

use glam::{DVec3, Vec2, Vec3};
use se_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use super::balance::{FALL_S, RISE_S};
use super::body::{HALF, LYING_HALF, LYING_RADIUS, RADIUS, front};

/// Debout, en train de tomber, au sol ou en train de se relever.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PressStance {
    /// Debout.
    #[default]
    Standing,
    /// Perd l'équilibre.
    Falling,
    /// Au sol.
    Down,
    /// Se relève.
    Rising,
}

/// Ce que fait une personne (écrit par le moteur, pour les scripts et l'IA).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PressState {
    /// Sur place.
    #[default]
    Still,
    /// A entendu l'alarme, ne part pas encore.
    Reacting,
    /// Marche vers son but ou sa sortie.
    Walking,
    /// Ne connaît aucune sortie : cherche ou suit les autres.
    Searching,
    /// Va vers une personne tombée, ou l'aide à se relever.
    Helping,
    /// Est sortie.
    Out,
}

/// Personne d'une foule serrée (phase 203) : elle a des épaules, ralentit quand la place
/// manque, touche et pousse ses voisins, peut tomber et se relever. Avec un `Transform3d` et un
/// `EntityId`. Sur une entité qui a aussi un [`crate::NavAgent`], elle prend la main tant
/// qu'elle est là.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavPress {
    /// Vitesse quand rien ne gêne (m/s).
    pub speed: f32,
    /// Empressement, de 0 (marche tranquille) à 1 (panique : se colle et pousse).
    pub hurry: f32,
    /// Où aller sans alarme (`null` : rester sur place).
    pub goal: Option<Vec3>,
    /// Sorties connues d'avance (`EntityId`). Les sorties principales le sont de tous.
    pub knows: Vec<u64>,
    /// Guide : connaît toutes les sorties, montre la bonne et reste calme.
    pub guide: bool,
    /// Aide une personne tombée près d'elle.
    pub helpful: bool,
    /// État (écrit par le moteur, comme tout ce qui suit).
    pub state: PressState,
    /// Équilibre.
    pub stance: PressStance,
    /// Temps passé dans cet équilibre (s).
    pub since: f32,
    /// Vitesse (m/s).
    pub velocity: Vec2,
    /// Lacet des épaules (rad) et vitesse de rotation.
    pub yaw: f32,
    /// Vitesse de rotation (rad/s).
    pub spin: f32,
    /// Avance du corps sur les pieds (m).
    pub lean: Vec2,
    /// Vitesse des pieds (m/s).
    pub feet: Vec2,
    /// Demi-largeur et rayon du corps, vu de dessus (m).
    pub shape: [f32; 2],
    /// Force des appuis (N), lissée sur une demi-seconde.
    pub force: f32,
    /// Pression : cette force par mètre de tour du corps (N/m).
    pub squeeze: f32,
    /// Mal subi : 1 et plus, blessée, ne se relève pas seule.
    pub harm: f32,
    /// Sortie choisie (`EntityId`, 0 : aucune).
    pub exit: u64,
    /// Sorties trouvées fermées.
    pub blocked: Vec<u64>,
    /// Temps avant de partir (s) ; négatif : partie.
    pub delay: f32,
    /// Personne qu'elle aide (`EntityId`, 0 : personne).
    pub helping: u64,
    /// Nombre de chutes.
    pub falls: u32,
}

impl Default for NavPress {
    fn default() -> Self {
        Self {
            speed: 1.34,
            hurry: 0.0,
            goal: None,
            knows: Vec::new(),
            guide: false,
            helpful: true,
            state: PressState::Still,
            stance: PressStance::Standing,
            since: 0.0,
            velocity: Vec2::ZERO,
            yaw: 0.0,
            spin: 0.0,
            lean: Vec2::ZERO,
            feet: Vec2::ZERO,
            shape: [HALF, RADIUS],
            force: 0.0,
            squeeze: 0.0,
            harm: 0.0,
            exit: 0,
            blocked: Vec::new(),
            delay: 0.0,
            helping: 0,
            falls: 0,
        }
    }
}

impl NavPress {
    /// Part de la chute, de 0 (debout) à 1 (allongée).
    fn fallen(&self) -> f32 {
        let part = |s: f32| (self.since / s).clamp(0.0, 1.0);
        match self.stance {
            PressStance::Standing => 0.0,
            PressStance::Falling => part(FALL_S).powi(2),
            PressStance::Down => 1.0,
            PressStance::Rising => {
                let up = part(RISE_S);
                1.0 - up * up * (3.0 - 2.0 * up)
            }
        }
    }

    /// Pose de l'entité d'une personne qui tombe : tangage (degrés), et décalage de ses pieds
    /// par rapport au milieu du corps allongé (m). Le modèle bascule d'un bloc vers l'avant.
    pub(super) fn pose(&self) -> (f32, Vec3) {
        let fallen = self.fallen();
        let back = -front(self.yaw) * (LYING_HALF + LYING_RADIUS) * fallen;
        // Allongée, l'entité remonte de la demi-épaisseur du corps, qui sinon entre dans le sol.
        (-90.0 * fallen, Vec3::new(back.x, CHEST_M * fallen, back.y))
    }

    /// Milieu du corps au sol, quand son entité est en `at` : allongée, l'entité est à ses pieds.
    #[must_use]
    pub fn center(&self, at: DVec3) -> DVec3 {
        at - self.pose().1.as_dvec3()
    }
}

/// Demi-épaisseur du corps (m).
const CHEST_M: f32 = 0.12;

/// État d'une sortie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExitState {
    /// On passe.
    #[default]
    Open,
    /// Fermée, et tout le monde le sait (hors service, panneau).
    Closed,
    /// Bloquée sans que personne le sache : on le découvre en arrivant devant.
    Blocked,
}

/// Sortie d'une salle, posée au milieu de l'ouverture ; sa largeur suit l'axe X de l'entité.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavExit {
    /// Largeur du passage (m).
    pub width: f32,
    /// Ouverte, fermée ou bloquée.
    pub state: ExitState,
    /// Connue de tous (l'entrée par où l'on est venu). Sinon il faut la voir, la connaître ou
    /// être guidé.
    pub main: bool,
    /// Où vont les gens une fois dehors (`null` : ils quittent la scène).
    pub rally: Option<Vec3>,
    /// Personnes sorties par là (écrit par le moteur).
    pub out: u32,
}

impl Default for NavExit {
    fn default() -> Self {
        Self {
            width: 1.2,
            state: ExitState::Open,
            main: false,
            rally: None,
            out: 0,
        }
    }
}

/// Évacuation : tant qu'elle est active, toutes les [`NavPress`] gagnent une sortie. Une seule
/// entité la porte.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavAlarm {
    /// L'alarme sonne.
    pub active: bool,
    /// Empressement donné à tous, de 0 à 1.
    pub hurry: f32,
    /// Temps de réaction moyen (s) : certains partent aussitôt, d'autres traînent.
    pub reaction: f32,
    /// Temps écoulé (s, écrit par le moteur comme tout ce qui suit).
    pub elapsed: f32,
    /// Personnes présentes au départ.
    pub people: u32,
    /// Personnes sorties.
    pub out: u32,
    /// Chutes.
    pub falls: u32,
    /// Personnes blessées par la pression.
    pub hurt: u32,
    /// Temps auquel la moitié, 95 % et la totalité des gens étaient sortis (s ; 0 : pas encore).
    pub times: [f32; 3],
}

impl Default for NavAlarm {
    fn default() -> Self {
        Self {
            active: false,
            hurry: 0.3,
            reaction: 4.0,
            elapsed: 0.0,
            people: 0,
            out: 0,
            falls: 0,
            hurt: 0,
            times: [0.0; 3],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'entité bascule autour de ses pieds, et l'on retrouve le milieu du corps.
    #[test]
    fn a_fallen_person_lies_on_the_ground() {
        let body = DVec3::new(3.0, 0.0, -2.0);
        for stance in [
            PressStance::Standing,
            PressStance::Falling,
            PressStance::Down,
            PressStance::Rising,
        ] {
            let p = NavPress {
                stance,
                since: 0.4,
                yaw: 0.0,
                ..NavPress::default()
            };
            let (pitch, feet) = p.pose();
            assert!(p.center(body + feet.as_dvec3()).distance(body) < 1e-6);
            match stance {
                PressStance::Standing => assert_eq!((pitch, feet), (0.0, Vec3::ZERO)),
                // Tombe vers l'avant (−Z) : les pieds restent derrière le milieu.
                PressStance::Down => assert!(pitch == -90.0 && (feet.z - 0.85).abs() < 1e-5),
                _ => assert!(pitch < 0.0 && pitch > -90.0),
            }
        }
    }
}
