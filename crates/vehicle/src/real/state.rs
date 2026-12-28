//! État des pièces d'une voiture réaliste, et son encodage exact pour le conducteur.

use serde::{Deserialize, Serialize};

use super::rubber::Rubber;
use crate::mechanics::Health;

/// Nombre de roues : avant gauche, avant droite, arrière gauche, arrière droite.
pub const WHEELS: usize = 4;

/// Température de l'air (°C), et des pièces d'une voiture à l'arrêt.
pub const AIR_TEMPERATURE: f32 = 20.0;

/// [`CarState::asked`] : point mort.
pub const NEUTRAL: i8 = 9;
/// [`CarState::asked`] : moteur coupé.
pub const ENGINE_CUT: i8 = 10;

/// État des pièces. Tout vit ici : la physique ne garde rien ailleurs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarState {
    /// Vitesse de tangage (rad/s).
    pub pitch_rate: f32,
    /// Vitesse de roulis (rad/s).
    pub roll_rate: f32,
    /// Vitesse de rotation de chaque roue (rad/s).
    pub wheel_speed: [f32; WHEELS],
    /// Température de la gomme (°C).
    pub tyre_temp: [f32; WHEELS],
    /// Usure de la gomme (0 neuf, 1 à la corde).
    pub tyre_wear: [f32; WHEELS],
    /// Température des disques ou des tambours (°C).
    pub brake_temp: [f32; WHEELS],
    /// Dégâts : avant, arrière, gauche, droite (0 intact, 1 détruit).
    pub damage: [f32; 4],
    /// Régime du moteur (tr/min).
    pub rpm: f32,
    /// Pédale d'accélérateur (0 à 1).
    pub gas: f32,
    /// Pédale de frein (0 à 1).
    pub brake: f32,
    /// Temps restant du passage de vitesse (s) ; négatif : l'embrayage se referme
    /// ([`super::RealCarParams::flywheel`]).
    pub shift: f32,
    /// Empressement du conducteur (0 à 1) : suit vite l'accélérateur, retombe en quelques secondes.
    pub haste: f32,
    /// Carburant consommé (L) ou énergie consommée (kWh).
    pub fuel_used: f32,
    /// Eau sur la route (0 à 1), donnée par la météo du serveur.
    pub wet: f32,
    /// Neige sur la route (0 à 1), donnée par la météo du serveur.
    pub snow: f32,
    /// Rapport engagé : −1 marche arrière, 0 point mort, 1 à 8.
    pub gear: i8,
    /// Demande à la boîte : 0 automatique, −1 marche arrière, 1 à 8, [`NEUTRAL`] ou [`ENGINE_CUT`].
    /// Écrite par le serveur d'après [`crate::VehicleEquipment`].
    pub asked: i8,
    /// Pneus éclatés (un bit par roue), puis roues arrachées (les quatre bits suivants).
    pub burst: u8,
    /// Part de l'air de départ encore dans chaque pneu (1 = pression réglée).
    pub tyre_air: [f32; WHEELS],
    /// Trou de chaque pneu, en dixièmes de millimètre (0 = intact).
    pub tyre_hole: [u8; WHEELS],
    /// Air dans le collecteur du moteur (0 à 1) : au point mort, il suit la pédale avec retard.
    pub fill: f32,
    /// Pannes et pièces démontées, écrites par le serveur d'après [`crate::VehicleMechanics`].
    pub health: Health,
    /// Chaleur et usure des pneus mesurés ([`super::RealCarParams::tyre_measured`]).
    #[serde(skip_serializing_if = "Rubber::is_new")]
    pub rubber: Rubber,
}

impl Default for CarState {
    fn default() -> Self {
        Self {
            pitch_rate: 0.0,
            roll_rate: 0.0,
            wheel_speed: [0.0; WHEELS],
            tyre_temp: [AIR_TEMPERATURE; WHEELS],
            tyre_wear: [0.0; WHEELS],
            brake_temp: [AIR_TEMPERATURE; WHEELS],
            damage: [0.0; 4],
            rpm: 0.0,
            gas: 0.0,
            brake: 0.0,
            shift: 0.0,
            haste: 0.0,
            fuel_used: 0.0,
            wet: 0.0,
            snow: 0.0,
            gear: 1,
            asked: 0,
            burst: 0,
            tyre_air: [1.0; WHEELS],
            tyre_hole: [0; WHEELS],
            fill: 0.0,
            health: Health::default(),
            rubber: Rubber::default(),
        }
    }
}

const FLOATS: usize = 2 + 5 * WHEELS + 4 + 9;

/// Taille de [`CarState::encode`] (octets).
pub const CAR_STATE_BYTES: usize = FLOATS * 4 + 7 + WHEELS;

impl CarState {
    /// `true` si le pneu `wheel` est éclaté.
    #[must_use]
    pub fn is_burst(&self, wheel: usize) -> bool {
        self.burst >> wheel & 1 != 0
    }

    /// `true` si la roue `wheel` est arrachée.
    #[must_use]
    pub fn is_lost(&self, wheel: usize) -> bool {
        self.burst >> (WHEELS + wheel) & 1 != 0
    }

    /// La roue `wheel` est arrachée : le coin de la voiture traîne par terre.
    pub fn lose_wheel(&mut self, wheel: usize) {
        self.burst |= 0b1_0001 << wheel;
        self.wheel_speed[wheel] = 0.0;
    }

    /// Remet la roue `wheel` si elle manquait, avec un pneu neuf.
    pub fn fit_wheel(&mut self, wheel: usize) {
        if self.is_lost(wheel) {
            self.burst &= !(0b1_0001 << wheel);
            self.tyre_air[wheel] = 1.0;
            self.tyre_hole[wheel] = 0;
            self.tyre_wear[wheel] = 0.0;
            self.rubber.renew(wheel);
        }
    }

    fn floats(&self) -> impl Iterator<Item = f32> {
        [self.pitch_rate, self.roll_rate]
            .into_iter()
            .chain(self.wheel_speed)
            .chain(self.tyre_temp)
            .chain(self.tyre_wear)
            .chain(self.brake_temp)
            .chain(self.damage)
            .chain([
                self.rpm,
                self.gas,
                self.brake,
                self.shift,
                self.haste,
                self.fuel_used,
                self.wet,
                self.snow,
            ])
            .chain(self.tyre_air)
            .chain([self.fill])
    }

    /// Ajoute l'encodage exact à `out`, sans [`Self::rubber`] : peu de voitures en ont l'usage.
    pub fn encode(&self, out: &mut Vec<u8>) {
        for f in self.floats() {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.push(self.gear.to_le_bytes()[0]);
        out.push(self.burst);
        out.extend_from_slice(&self.tyre_hole);
        out.push(self.asked.to_le_bytes()[0]);
        out.extend_from_slice(&self.health.bytes());
    }

    /// Relit [`Self::encode`]. `None` si la taille ne correspond pas.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != CAR_STATE_BYTES {
            return None;
        }
        let (words, _) = bytes.as_chunks::<4>();
        let mut it = words.iter().map(|w| f32::from_le_bytes(*w));
        let mut one = || it.next().unwrap_or_default();
        let pitch_rate = one();
        let roll_rate = one();
        let mut four = || [one(), one(), one(), one()];
        Some(Self {
            pitch_rate,
            roll_rate,
            wheel_speed: four(),
            tyre_temp: four(),
            tyre_wear: four(),
            brake_temp: four(),
            damage: four(),
            rpm: one(),
            gas: one(),
            brake: one(),
            shift: one(),
            haste: one(),
            fuel_used: one(),
            wet: one(),
            snow: one(),
            tyre_air: [one(), one(), one(), one()],
            fill: one(),
            gear: i8::from_le_bytes([bytes[FLOATS * 4]]),
            burst: bytes[FLOATS * 4 + 1],
            tyre_hole: std::array::from_fn(|i| bytes[FLOATS * 4 + 2 + i]),
            asked: i8::from_le_bytes([bytes[FLOATS * 4 + 2 + WHEELS]]),
            health: Health::of_bytes(std::array::from_fn(|i| bytes[FLOATS * 4 + 3 + WHEELS + i])),
            rubber: Rubber::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_is_exact() {
        let s = CarState {
            pitch_rate: 0.1,
            roll_rate: -0.2,
            wheel_speed: [1.0, 2.0, 3.0, 4.0],
            tyre_temp: [70.5, 71.5, 72.5, 73.5],
            tyre_wear: [0.1, 0.2, 0.3, 0.4],
            brake_temp: [300.0, 310.0, 120.0, 130.0],
            damage: [0.5, 0.0, 0.25, 1.0],
            rpm: 5321.0,
            gas: 0.75,
            brake: 0.25,
            shift: 0.05,
            haste: 0.9,
            fuel_used: 12.5,
            wet: 0.6,
            snow: 0.1,
            gear: -1,
            asked: NEUTRAL,
            burst: 0b0101,
            tyre_air: [1.0, 0.5, 0.25, 1.2],
            tyre_hole: [0, 12, 3, 255],
            fill: 0.3,
            health: Health {
                lost: 64,
                flags: 5,
                missing: 0b100,
                chipped: -1,
            },
            rubber: Rubber::default(),
        };
        let mut bytes = Vec::new();
        s.encode(&mut bytes);
        assert_eq!(bytes.len(), CAR_STATE_BYTES);
        assert_eq!(CarState::decode(&bytes), Some(s));
        assert_eq!(CarState::decode(&bytes[1..]), None);
        assert!(s.is_burst(0) && !s.is_burst(1) && s.is_burst(2));
    }
}
