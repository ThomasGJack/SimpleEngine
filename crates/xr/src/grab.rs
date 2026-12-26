//! Saisie à la main : objets que l'on peut prendre, tenir, tendre et donner, décidés par
//! le serveur (le client n'envoie que ses mains et ses poignées).

use glam::Vec3;
use se_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use crate::Hand;

/// Objet que l'on peut prendre (à la main en VR, avec « use » sur PC).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grabbable {
    /// Distance main ↔ centre de l'objet pour le saisir (m).
    pub reach: f32,
}

impl Default for Grabbable {
    fn default() -> Self {
        Self { reach: 0.4 }
    }
}

/// Où l'objet est tenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldSlot {
    /// Dans une main VR.
    Hand(Hand),
    /// Porté devant soi (joueur PC).
    Carry,
}

/// Objet tenu par un joueur (répliqué : tout le monde voit qui le tient).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Held {
    /// `NetId` de l'avatar qui le tient.
    pub holder: u32,
    /// Où.
    pub slot: HoldSlot,
}

/// L'objet porté est entre de vraies mains (phase 201) : c'est l'os qui le mène, pas la place
/// fixe devant l'avatar. Présent seulement sur la machine qui décide.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByHand {
    /// La main va le chercher.
    Asked,
    /// Il est en main.
    Taken,
    /// Aucune main ne peut le prendre : porté devant soi, comme avant.
    Refused,
}

/// `true` si une main peut tenter de prendre l'objet. Une forme pleine (`@cube`…) trop épaisse se
/// voit tout de suite ; un modèle importé peut avoir une anse, la main essaie.
#[must_use]
pub fn may_fit_hand(model: Option<&se_ecs::Model3d>, size: Vec3) -> bool {
    /// Écart le plus grand entre le pouce et les doigts d'un adulte (m).
    const OPENING: f32 = 0.12;
    model.is_some_and(|m| !m.model.starts_with('@') || size.abs().min_element() <= OPENING)
}

/// Portée de « use » pour un joueur PC (m, depuis le haut du corps).
pub const USE_REACH: f32 = 1.8;
/// Distance main VR ↔ objet porté par un joueur PC pour qu'il le lui donne (m).
pub const GIVE_REACH: f32 = 1.0;
/// Hauteur et distance de l'objet porté devant un joueur PC (m).
pub const CARRY_OFFSET: (f32, f32) = (1.0, 0.7);

/// Position d'un objet porté par un avatar à `position`, de cap `yaw_deg` (degrés).
#[must_use]
pub fn carry_position(position: Vec3, yaw_deg: f32) -> Vec3 {
    let yaw = yaw_deg.to_radians();
    let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    position + Vec3::Y * CARRY_OFFSET.0 + forward * CARRY_OFFSET.1
}

/// Le plus proche des `candidates` (position, portée, identifiant) à portée de `point`,
/// avec une portée supplémentaire `extra`. En cas d'égalité, le plus petit identifiant
/// (ordre stable, donc déterministe).
#[must_use]
pub fn nearest_within<T: Copy + Ord>(
    point: Vec3,
    extra: f32,
    candidates: &[(Vec3, f32, T)],
) -> Option<T> {
    candidates
        .iter()
        .filter(|(p, reach, _)| p.distance(point) <= reach + extra)
        .min_by(|a, b| {
            a.0.distance(point)
                .total_cmp(&b.0.distance(point))
                .then(a.2.cmp(&b.2))
        })
        .map(|(_, _, id)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_and_carry() {
        let list = [
            (Vec3::new(1.0, 0.0, 0.0), 0.4, 3u32),
            (Vec3::new(0.3, 0.0, 0.0), 0.4, 9),
            (Vec3::new(0.3, 0.0, 0.0), 0.4, 2),
        ];
        assert_eq!(nearest_within(Vec3::ZERO, 0.0, &list), Some(2));
        assert_eq!(nearest_within(Vec3::new(-1.0, 0.0, 0.0), 0.0, &list), None);
        let c = carry_position(Vec3::ZERO, 90.0);
        assert!(c.distance(Vec3::new(-0.7, 1.0, 0.0)) < 1e-5, "{c}");
    }
}
