//! État dynamique d'un véhicule (composant `VehicleState`), et son encodage binaire exact
//! envoyé au conducteur pour sa prédiction.

use glam::{DVec3, Quat, Vec3};
use se_ecs::component::Component;
use se_ecs::{Transform3d, join_position, split_position};
use serde::{Deserialize, Serialize};

use crate::land::LandState;
use crate::machine::hull::MAX_CELLS;
use crate::real::CarState;
use crate::real::rubber::{RUBBER_BYTES, Rubber};
use crate::real::state::CAR_STATE_BYTES;

/// Le véhicule touche le sol (ou l'eau pour un bateau).
pub const FLAG_GROUNDED: u8 = 1;
/// Le véhicule est dans l'eau (flotte, nage ou est noyé).
pub const FLAG_IN_WATER: u8 = 2;
/// Avion : atterrissage trop dur ; moteur coupé jusqu'au prochain plein gaz.
pub const FLAG_CRASHED: u8 = 4;
/// Aéronef : moteur coupé par le pilote.
pub const FLAG_ENGINE_OFF: u8 = 16;
/// Aéronef : les ailes décrochent (alarme).
pub const FLAG_STALL: u8 = 32;
/// Voiture : aides à la conduite coupées (antiblocage, antipatinage, correcteur de trajectoire).
pub const FLAG_AIDS_OFF: u8 = 64;
/// Cheval : épuisé, pas de galop avant d'avoir récupéré.
pub const FLAG_EXHAUSTED: u8 = 8;

fn is_zero(v: &Vec3) -> bool {
    *v == Vec3::ZERO
}

fn is_new(car: &CarState) -> bool {
    *car == CarState::default()
}

/// Pièces d'un véhicule assemblé, au plus.
pub const MAX_PARTS: usize = 32;

/// État propre au vol (phase 169).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlightState {
    /// Régime des rotors, 1 au régime nominal.
    pub rotor: f32,
    /// Volets, de 0 (rentrés) à 1.
    pub flaps: f32,
    /// Train, de 0 (rentré) à 1.
    pub gear: f32,
    /// Givre, de 0 à 1.
    pub ice: f32,
    /// Ouverture du parachute, de 0 à 1.
    pub canopy: f32,
    /// Montgolfière : écart (K) à la température qui la porte au niveau de la mer.
    pub heat: f32,
    /// Manette de configuration : 0 lisse, 1 décollage, 2 atterrissage ou parachute.
    pub lever: u8,
}

impl Default for FlightState {
    fn default() -> Self {
        Self {
            rotor: 1.0,
            flaps: 0.0,
            gear: 1.0,
            ice: 0.0,
            canopy: 0.0,
            heat: 0.0,
            lever: 1,
        }
    }
}

/// Place d'un [`FlightState`] encodé (octets).
const FLIGHT_BYTES: usize = 6 * 4 + 1;

impl FlightState {
    fn encode(&self, out: &mut Vec<u8>) {
        for f in [
            self.rotor,
            self.flaps,
            self.gear,
            self.ice,
            self.canopy,
            self.heat,
        ] {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.push(self.lever);
    }

    fn decode(bytes: &[u8; FLIGHT_BYTES]) -> Self {
        let f = |i: usize| {
            let mut b = [0u8; 4];
            b.copy_from_slice(&bytes[i * 4..i * 4 + 4]);
            f32::from_le_bytes(b)
        };
        Self {
            rotor: f(0),
            flaps: f(1),
            gear: f(2),
            ice: f(3),
            canopy: f(4),
            heat: f(5),
            lever: bytes[FLIGHT_BYTES - 1],
        }
    }
}

/// État des pièces d'un véhicule assemblé (phase 166).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineState {
    /// Vitesse de rotation (rad/s, repère du véhicule).
    pub spin: Vec3,
    /// Moment d'équilibrage tenu par le pilote automatique (N·m).
    pub trim: Vec3,
    /// Commande de poussée, qui suit la demande (−1 à 1).
    pub gas: f32,
    /// Remplissage des ballasts (0 à 1).
    pub ballast: f32,
    /// Part du carburant consommée (0 à 1).
    pub used: f32,
    /// Usage des pièces (s à pleine charge).
    pub run: f32,
    /// État de chaque pièce (%), dans l'ordre du véhicule assemblé.
    pub health: [u8; MAX_PARTS],
    /// Eau dans chaque compartiment de coque (0 à 1).
    pub water: [f32; MAX_CELLS],
    /// Voie d'eau de chaque compartiment ([`crate::machine::breach_area`]).
    pub breach: [u8; MAX_CELLS],
    /// Part de l'air comprimé des ballasts déjà dépensée (0 à 1).
    pub air: f32,
    /// Vol.
    pub flight: FlightState,
}

impl Default for MachineState {
    fn default() -> Self {
        Self {
            spin: Vec3::ZERO,
            trim: Vec3::ZERO,
            gas: 0.0,
            ballast: 0.0,
            used: 0.0,
            run: 0.0,
            health: [100; MAX_PARTS],
            water: [0.0; MAX_CELLS],
            breach: [0; MAX_CELLS],
            air: 0.0,
            flight: FlightState::default(),
        }
    }
}

/// Ce qui suit la partie commune d'un état encodé.
const HAS_CAR: u32 = 1;
const HAS_MACHINE: u32 = 2;
const HAS_FLIGHT: u32 = 4;
const HAS_FINE: u32 = 8;
const HAS_LAND: u32 = 16;
const HAS_RUBBER: u32 = 32;

impl MachineState {
    fn is_new(&self) -> bool {
        *self == Self::default()
    }

    /// `true` si seul le vol a pu changer.
    fn parts_are_new(&self) -> bool {
        Self {
            flight: FlightState::default(),
            ..*self
        }
        .is_new()
    }

    /// Un paquet de conduite est limité à 255 octets : seules les valeurs non nulles et les
    /// pièces abîmées voyagent, derrière deux masques.
    fn encode(&self, out: &mut Vec<u8>) {
        let (s, t) = (self.spin, self.trim);
        let floats = [
            s.x,
            s.y,
            s.z,
            t.x,
            t.y,
            t.z,
            self.gas,
            self.ballast,
            self.used,
            self.run,
            self.air,
        ];
        let mut moving = 0u16;
        for (i, f) in floats.iter().enumerate() {
            // Au bit près : « −0 » voyage aussi.
            moving |= u16::from(f.to_bits() != 0) << i;
        }
        let mut worn = 0u32;
        for (i, h) in self.health.iter().enumerate() {
            worn |= u32::from(*h != 100) << i;
        }
        let mut holed = 0u16;
        for (i, (w, b)) in self.water.iter().zip(&self.breach).enumerate() {
            holed |= u16::from(w.to_bits() != 0) << i | u16::from(*b != 0) << (i + 8);
        }
        // Dernier bit : le masque des coques suit.
        moving |= u16::from(holed != 0) << 15;
        out.extend_from_slice(&moving.to_le_bytes());
        out.extend_from_slice(&worn.to_le_bytes());
        if holed != 0 {
            out.extend_from_slice(&holed.to_le_bytes());
        }
        for f in floats.iter().filter(|f| f.to_bits() != 0) {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend(self.health.iter().filter(|h| **h != 100));
        for w in self.water.iter().filter(|w| w.to_bits() != 0) {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend(self.breach.iter().filter(|b| **b != 0));
    }

    /// Pièces lues, et ce qui reste du paquet.
    fn decode(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let (moving, rest) = bytes.split_first_chunk::<2>()?;
        let (worn, mut rest) = rest.split_first_chunk::<4>()?;
        let (moving, worn) = (u16::from_le_bytes(*moving), u32::from_le_bytes(*worn));
        let mut holed = 0;
        if moving & (1 << 15) != 0 {
            let (mask, after) = rest.split_first_chunk::<2>()?;
            holed = u16::from_le_bytes(*mask);
            rest = after;
        }
        let mut f = [0.0f32; 11];
        for (i, v) in f.iter_mut().enumerate() {
            if moving & (1 << i) != 0 {
                let (word, after) = rest.split_first_chunk::<4>()?;
                *v = f32::from_le_bytes(*word);
                rest = after;
            }
        }
        let mut health = [100u8; MAX_PARTS];
        for (i, h) in health.iter_mut().enumerate() {
            if worn & (1 << i) != 0 {
                let (value, after) = rest.split_first()?;
                *h = *value;
                rest = after;
            }
        }
        let mut water = [0.0; MAX_CELLS];
        for (i, w) in water.iter_mut().enumerate() {
            if holed & (1 << i) != 0 {
                let (word, after) = rest.split_first_chunk::<4>()?;
                *w = f32::from_le_bytes(*word);
                rest = after;
            }
        }
        let mut breach = [0; MAX_CELLS];
        for (i, b) in breach.iter_mut().enumerate() {
            if holed & (1 << (i + 8)) != 0 {
                let (value, after) = rest.split_first()?;
                *b = *value;
                rest = after;
            }
        }
        let state = Self {
            spin: Vec3::new(f[0], f[1], f[2]),
            trim: Vec3::new(f[3], f[4], f[5]),
            gas: f[6],
            ballast: f[7],
            used: f[8],
            run: f[9],
            health,
            water,
            breach,
            air: f[10],
            flight: FlightState::default(),
        };
        Some((state, rest))
    }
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
    /// Reste de `position`, loin du centre du monde (phase 113, voir [`Self::exact`]).
    #[serde(skip_serializing_if = "is_zero")]
    pub fine: Vec3,
    /// Pièces d'un véhicule assemblé.
    #[serde(skip_serializing_if = "MachineState::is_new")]
    pub machine: MachineState,
    /// Moto, remorques, chenilles, bras et train.
    #[serde(skip_serializing_if = "LandState::is_new")]
    pub land: LandState,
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
            fine: Vec3::ZERO,
            machine: MachineState::default(),
            land: LandState::default(),
        }
    }
}

/// Taille de [`VehicleState::encode`] (octets), sans le reste de la position
/// ni les pièces d'une voiture réaliste.
pub const STATE_BYTES: usize = 16 * 4 + 3;

/// Vitesse (m/s) et rotation (rad/s) au-delà desquelles un état est une erreur de saisie, pas un
/// véhicule.
const FASTEST: (f32, f32) = (1e5, 500.0);

impl VehicleState {
    /// Le même état, sans vitesse ni réglage impossible : un nombre fou ne doit pas arrêter le
    /// calcul de tous les véhicules. Ne change rien à un état normal.
    pub(crate) fn tamed(mut self) -> Self {
        let calm = |v: Vec3, most: f32| {
            if v.is_finite() && v.abs().max_element() <= most {
                v
            } else {
                Vec3::ZERO
            }
        };
        self.velocity = calm(self.velocity, FASTEST.0);
        self.machine.spin = calm(self.machine.spin, FASTEST.1);
        let flight = &mut self.machine.flight;
        flight.rotor = flight.rotor.clamp(0.0, 10.0);
        flight.ice = flight.ice.clamp(0.0, 1.0);
        self
    }

    /// État immobile en `position`, orienté `yaw`.
    #[must_use]
    pub fn at(position: Vec3, yaw: f32) -> Self {
        Self {
            position,
            yaw,
            ..Self::default()
        }
    }

    /// Position exacte (m), même loin du centre du monde.
    #[must_use]
    pub fn exact(&self) -> DVec3 {
        join_position(self.position, self.fine)
    }

    /// Place le véhicule sans perdre de précision loin du centre.
    pub fn set_exact(&mut self, position: DVec3) {
        (self.position, self.fine) = split_position(position);
    }

    /// Le même état, mesuré depuis `origin` : de petits nombres, donc un calcul précis.
    #[must_use]
    pub fn seen_from(&self, origin: DVec3) -> Self {
        Self {
            position: (self.exact() - origin).as_vec3(),
            fine: Vec3::ZERO,
            ..*self
        }
    }

    /// Contraire de [`Self::seen_from`].
    #[must_use]
    pub fn placed_from(mut self, origin: DVec3) -> Self {
        self.set_exact(origin + self.exact());
        self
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
            fine: self.fine,
            rotation: Vec3::new(
                self.pitch.to_degrees(),
                self.yaw.to_degrees(),
                self.roll.to_degrees(),
            ),
            scale: base.scale,
        }
    }

    /// Encodage binaire exact (petit-boutiste), pour la prédiction du conducteur.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(STATE_BYTES);
        // Le reste de la position ne voyage que loin du centre.
        let far = !is_zero(&self.fine);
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
        ];
        // Les autres véhicules n'envoient rien de plus que la partie commune.
        let (car, machine) = (!is_new(&self.car), !self.machine.parts_are_new());
        let flight = self.machine.flight != FlightState::default();
        let land = !self.land.is_new();
        let rubber = !self.car.rubber.is_new();
        let follows = u32::from(car) * HAS_CAR
            + u32::from(machine) * HAS_MACHINE
            + u32::from(flight) * HAS_FLIGHT
            + u32::from(far) * HAS_FINE
            + u32::from(land) * HAS_LAND
            + u32::from(rubber) * HAS_RUBBER;
        for f in floats {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&follows.to_le_bytes());
        out.push(self.gait);
        out.push(self.flags);
        out.push(self.last_buttons);
        if far {
            for f in self.fine.to_array() {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
        if car {
            self.car.encode(&mut out);
        }
        if rubber {
            self.car.rubber.encode(&mut out);
        }
        if machine {
            self.machine.encode(&mut out);
        }
        if flight {
            self.machine.flight.encode(&mut out);
        }
        if land {
            self.land.encode(&mut out);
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
        let read = |from: &[u8], i: usize| {
            let mut b = [0u8; 4];
            b.copy_from_slice(&from[i * 4..i * 4 + 4]);
            f32::from_le_bytes(b)
        };
        let (_, follows) = bytes[..64].split_last_chunk::<4>()?;
        let follows = u32::from_le_bytes(*follows);
        let mut rest = extra;
        let mut fine = Vec3::ZERO;
        if follows & HAS_FINE != 0 {
            let (at, after) = rest.split_at_checked(12)?;
            fine = Vec3::new(read(at, 0), read(at, 1), read(at, 2));
            rest = after;
        }
        let mut car = if follows & HAS_CAR != 0 {
            let (car, after) = rest.split_at_checked(CAR_STATE_BYTES)?;
            rest = after;
            CarState::decode(car)?
        } else {
            CarState::default()
        };
        if follows & HAS_RUBBER != 0 {
            let (rubber, after) = rest.split_at_checked(RUBBER_BYTES)?;
            rest = after;
            car.rubber = Rubber::decode(rubber)?;
        }
        let mut machine = if follows & HAS_MACHINE != 0 {
            let (machine, after) = MachineState::decode(rest)?;
            rest = after;
            machine
        } else {
            MachineState::default()
        };
        if follows & HAS_FLIGHT != 0 {
            let (flight, after) = rest.split_first_chunk::<FLIGHT_BYTES>()?;
            rest = after;
            machine.flight = FlightState::decode(flight);
        }
        let land = if follows & HAS_LAND != 0 {
            let (land, after) = LandState::decode(rest)?;
            rest = after;
            land
        } else {
            LandState::default()
        };
        if !rest.is_empty() || follows >= 2 * HAS_RUBBER {
            return None;
        }
        let f = |i: usize| read(bytes, i);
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
            fine,
            machine,
            land,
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
        // Loin du centre, le reste de la position suit, avec les pièces de la voiture.
        let mut far = s;
        far.car.rpm = 3000.0;
        far.set_exact(DVec3::new(100_000.001_25, 3.0, -99_999.123_4));
        let bytes = far.encode();
        assert_eq!(VehicleState::decode(&bytes), Some(far));
        assert_eq!(VehicleState::decode(&bytes[..STATE_BYTES + 5]), None);
        assert_eq!(
            far.transform(&Transform3d::IDENTITY).position(),
            far.exact()
        );
        let mut m = s;
        m.machine.spin = Vec3::new(0.1, 0.2, 0.3);
        m.machine.health[3] = 42;
        assert_eq!(VehicleState::decode(&m.encode()), Some(m));
        m.car.rpm = 900.0;
        assert_eq!(VehicleState::decode(&m.encode()), Some(m));
        // Le pire cas tient dans un paquet : voiture au plein usage, toutes pièces abîmées ;
        // ou machine sans roues, tous ses états en mouvement.
        m.machine = MachineState {
            used: 0.5,
            run: 12.0,
            health: [7; MAX_PARTS],
            ..MachineState::default()
        };
        // Des pneus mesurés, et quatre remorques derrière la voiture.
        m.car.rubber.core = [50.0; 4];
        for t in &mut m.land.tows {
            t.turn = Vec3::ONE;
            t.spin = Vec3::ONE;
        }
        assert!(m.encode().len() <= se_net::CONTROL_STATE_MAX);
        // Loin du centre aussi, avec le reste de la position.
        let mut away = m;
        away.set_exact(DVec3::new(100_000.001_25, 3.0, -99_999.123_4));
        assert!(away.encode().len() <= se_net::CONTROL_STATE_MAX);
        assert_eq!(VehicleState::decode(&away.encode()), Some(away));
        assert_eq!(VehicleState::decode(&m.encode()), Some(m));
        m.car = CarState::default();
        m.machine.spin = Vec3::ONE;
        m.machine.trim = Vec3::ONE;
        m.machine.gas = 1.0;
        m.machine.ballast = 1.0;
        m.machine.water = [0.5; MAX_CELLS];
        m.machine.breach = [9; MAX_CELLS];
        m.machine.air = 0.5;
        m.land.wheels = [1.0; 2];
        m.land.arm.links = [1.0; 4];
        assert!(m.encode().len() <= se_net::CONTROL_STATE_MAX);
        let mut away = m;
        away.set_exact(DVec3::new(100_000.001_25, 3.0, -99_999.123_4));
        assert!(away.encode().len() <= se_net::CONTROL_STATE_MAX);
        assert_eq!(VehicleState::decode(&away.encode()), Some(away));
        assert_eq!(VehicleState::decode(&m.encode()), Some(m));
        // Un train de trente-deux véhicules, tous en mouvement et usés.
        let mut train = s;
        train.machine.health = [7; MAX_PARTS];
        train.machine.run = 12.0;
        train.land.rail.rail = 1;
        for c in &mut train.land.rail.cars {
            c.speed = -5;
        }
        assert!(train.encode().len() <= se_net::CONTROL_STATE_MAX);
        assert_eq!(VehicleState::decode(&train.encode()), Some(train));
        let t = s.transform(&Transform3d::IDENTITY);
        assert!((t.quat().dot(s.rotation()).abs() - 1.0).abs() < 1e-5);
    }
}
