//! État dynamique d'un véhicule (composant `VehicleState`), et son encodage binaire exact
//! envoyé au conducteur pour sa prédiction.

use bevy_ecs::component::Component;
use glam::{Quat, Vec3};
use se_ecs::Transform3d;
use serde::{Deserialize, Serialize};

use crate::real::CarState;

/// Le véhicule touche le sol (ou l'eau pour un bateau).
pub const FLAG_GROUNDED: u8 = 1;
/// Le véhicule est dans l'eau (flotte, nage ou est noyé).
pub const FLAG_IN_WATER: u8 = 2;
/// Avion : atterrissage trop dur ; moteur coupé jusqu'au prochain plein gaz.
pub const FLAG_CRASHED: u8 = 4;
/// Cheval : épuisé, pas de galop avant d'avoir récupéré.
pub const FLAG_EXHAUSTED: u8 = 8;

fn is_new(car: &CarState) -> bool {
    *car == CarState::default()
}

/// État dynamique : tout ce que la physique lit et écrit à chaque pas.
///
/// Les angles sont en radians : `yaw` autour de Y (0 = vers −Z, positif = vers la gauche),
/// `pitch` autour de X (positif = nez en haut), `roll` autour de Z (positif = côté droit
/// relevé). C'est l'ordre des angles d'Euler de `Transform3d` (Y, X, Z).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VehicleState {
    /// Position du centre (m).
    pub position: Vec3,
    /// Vitesse dans le monde (m/s).
    pub velocity: Vec3,
    /// Lacet (rad).
    pub yaw: f32,
    /// Tangage (rad).
    pub pitch: f32,
    /// Roulis (rad).
    pub roll: f32,
    /// Vitesse de lacet (rad/s).
    pub yaw_rate: f32,
    /// Braquage actuel des roues (rad, positif = gauche).
    pub steer: f32,
    /// Avion : manette des gaz (0 à 1).
    pub throttle: f32,
    /// Avion : vitesse sur trajectoire (m/s). Cheval : vitesse au sol (m/s).
    pub speed: f32,
    /// Avion : vitesse de chute due au manque de portance (m/s, positive vers le bas).
    pub sink: f32,
    /// Cheval : endurance (0 à 1).
    pub stamina: f32,
    /// Cheval : allure (0 arrêt, 1 pas, 2 trot, 3 galop, 4 recul).
    pub gait: u8,
    /// Drapeaux (`FLAG_GROUNDED`, `FLAG_IN_WATER`, `FLAG_CRASHED`, `FLAG_EXHAUSTED`).
    pub flags: u8,
    /// Boutons du pas précédent (fronts montants : saut).
    pub last_buttons: u8,
    /// Pièces d'une voiture réaliste (régime, températures, usure, dégâts…).
    #[serde(skip_serializing_if = "is_new")]
    pub car: CarState,
}

impl Default for VehicleState {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            yaw_rate: 0.0,
            steer: 0.0,
            throttle: 0.0,
            speed: 0.0,
            sink: 0.0,
            stamina: 1.0,
            gait: 0,
            flags: 0,
            last_buttons: 0,
            car: CarState::default(),
        }
    }
}

/// Taille de [`VehicleState::encode`] (octets), sans les pièces d'une voiture réaliste.
pub const STATE_BYTES: usize = 16 * 4 + 3;

impl VehicleState {
    /// État immobile en `position`, orienté `yaw`.
    #[must_use]
    pub fn at(position: Vec3, yaw: f32) -> Self {
        Self {
            position,
            yaw,
            ..Self::default()
        }
    }

    /// `true` si le drapeau est levé.
    #[must_use]
    pub fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// Vitesse au sol (m/s), sans la composante verticale.
    #[must_use]
    pub fn ground_speed(&self) -> f32 {
        Vec3::new(self.velocity.x, 0.0, self.velocity.z).length()
    }

    /// Orientation en quaternion (Y, X, Z).
    #[must_use]
    pub fn rotation(&self) -> Quat {
        Quat::from_euler(glam::EulerRot::YXZ, self.yaw, self.pitch, self.roll)
    }

    /// `Transform3d` correspondant (l'échelle de `base` est gardée).
    #[must_use]
    pub fn transform(&self, base: &Transform3d) -> Transform3d {
        Transform3d {
            translation: self.position,
            rotation: Vec3::new(
                self.pitch.to_degrees(),
                self.yaw.to_degrees(),
                self.roll.to_degrees(),
            ),
            scale: base.scale,
            ..Transform3d::IDENTITY
        }
    }

    /// Encodage binaire exact (petit-boutiste), pour la prédiction du conducteur.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(STATE_BYTES);
        let floats = [
            self.position.x,
            self.position.y,
            self.position.z,
            self.velocity.x,
            self.velocity.y,
            self.velocity.z,
            self.yaw,
            self.pitch,
            self.roll,
            self.yaw_rate,
            self.steer,
            self.throttle,
            self.speed,
            self.sink,
            self.stamina,
            0.0,
        ];
        for f in floats {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.push(self.gait);
        out.push(self.flags);
        out.push(self.last_buttons);
        // Les autres véhicules n'envoient rien de plus qu'avant.
        if !is_new(&self.car) {
            self.car.encode(&mut out);
        }
        out
    }

    /// Relit [`Self::encode`]. `None` si la taille ne correspond pas.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < STATE_BYTES {
            return None;
        }
        let (bytes, extra) = bytes.split_at(STATE_BYTES);
        let car = if extra.is_empty() {
            CarState::default()
        } else {
            CarState::decode(extra)?
        };
        let f = |i: usize| {
            let mut b = [0u8; 4];
            b.copy_from_slice(&bytes[i * 4..i * 4 + 4]);
            f32::from_le_bytes(b)
        };
        let tail = &bytes[64..];
        Some(Self {
            position: Vec3::new(f(0), f(1), f(2)),
            velocity: Vec3::new(f(3), f(4), f(5)),
            yaw: f(6),
            pitch: f(7),
            roll: f(8),
            yaw_rate: f(9),
            steer: f(10),
            throttle: f(11),
            speed: f(12),
            sink: f(13),
            stamina: f(14),
            gait: tail[0],
            flags: tail[1],
            last_buttons: tail[2],
            car,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_round_trip_is_exact() {
        let s = VehicleState {
            position: Vec3::new(1.0e3 + 0.123_456, -2.5, 7.0),
            velocity: Vec3::new(0.1, 0.2, -33.3),
            yaw: 1.234_567,
            pitch: -0.01,
            roll: 0.3,
            yaw_rate: 0.5,
            steer: -0.2,
            throttle: 0.8,
            speed: 41.0,
            sink: 0.25,
            stamina: 0.6,
            gait: 3,
            flags: FLAG_GROUNDED | FLAG_EXHAUSTED,
            last_buttons: 5,
            ..VehicleState::default()
        };
        let bytes = s.encode();
        assert_eq!(bytes.len(), STATE_BYTES);
        assert_eq!(VehicleState::decode(&bytes), Some(s));
        assert_eq!(VehicleState::decode(&bytes[1..]), None);
        let t = s.transform(&Transform3d::IDENTITY);
        assert!((t.quat().dot(s.rotation()).abs() - 1.0).abs() < 1e-5);
    }
}
