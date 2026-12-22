//! Sonar (phase 168) : équation du sonar, vitesse et absorption du son dans la mer, force de
//! l'écho d'une coque, bruit des hélices et de la houle. Lecture seule du monde : le serveur
//! décide de ce qui est entendu.
//!
//! Niveaux en décibels, référence 1 µPa à 1 m, comme dans Urick, « Principles of Underwater
//! Sound ».

use bevy_ecs::prelude::*;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_ecs::{Name, Transform3d};
use serde::Serialize;

use crate::components::Vehicle;
use crate::ground::Ground;
use crate::machine::Core;
use crate::params::VehicleParams;
use crate::seats::vehicle_of;
use crate::solid::WorldGround;
use crate::state::VehicleState;
use crate::workshop::PartKind;

/// Salinité de la mer (g/kg).
const SALINITY: f32 = 35.0;
/// Température de l'eau (°C).
const TEMPERATURE: f32 = 12.0;
/// Écart au-dessus du bruit pour entendre un écho (dB).
const ECHO_THRESHOLD: f32 = 10.0;
/// Fréquence d'écoute passive (kHz).
const LISTENING: f32 = 1.0;
/// Au-delà, un sonar ne cherche plus (m).
pub const FARTHEST: f32 = 40_000.0;

/// Vitesse du son dans l'eau (m/s) à `temperature` °C, `salinity` g/kg et `depth` m : formule
/// de Medwin, à 0,2 m/s près jusqu'à 1 000 m.
#[must_use]
pub fn sound_speed(temperature: f32, salinity: f32, depth: f32) -> f32 {
    let t = temperature;
    1449.2 + 4.6 * t - 0.055 * t * t
        + 0.000_29 * t * t * t
        + (1.34 - 0.01 * t) * (salinity - 35.0)
        + 0.016 * depth
}

/// Son absorbé par l'eau de mer (dB/km) à `khz` : formule de Thorp.
#[must_use]
pub fn absorption(khz: f32) -> f32 {
    let f2 = khz * khz;
    0.11 * f2 / (1.0 + f2) + 44.0 * f2 / (4100.0 + f2) + 2.75e-4 * f2 + 0.003
}

/// Perte de `range` m de trajet (dB) : le son s'étale en sphère et s'absorbe.
#[must_use]
pub fn transmission_loss(range: f32, khz: f32) -> f32 {
    let r = range.max(1.0);
    20.0 * r.log10() + absorption(khz) * r / 1000.0
}

/// Bruit de la mer (dB dans 1 Hz) à `khz`, sous un vent de `wind` m/s : courbes de Knudsen,
/// 17 dB de moins par décade, puis l'agitation thermique de l'eau.
#[must_use]
pub fn sea_noise(khz: f32, wind: f32) -> f32 {
    let waves = 44.0 + 23.0 * (wind.max(0.0) + 1.0).log10() - 17.0 * khz.max(0.1).log10();
    let heat = -15.0 + 20.0 * khz.max(0.1).log10();
    10.0 * (10f32.powf(waves / 10.0) + 10f32.powf(heat / 10.0)).log10()
}

/// Bruit rayonné (dB dans 1 Hz, à 1 m) par un navire de `tons` tonnes à `speed` m/s : formule
/// de Ross, qui baisse de 20 dB par décade.
#[must_use]
pub fn radiated_noise(speed: f32, tons: f32, khz: f32) -> f32 {
    let knots = (speed / 0.514_44).max(0.1);
    let whole = 134.0 + 60.0 * (knots / 10.0).log10() + 9.0 * tons.max(0.1).log10();
    // Le total au-dessus de 100 Hz, ramené à 1 Hz à la fréquence écoutée.
    whole + 20.0 - 20.0 * (khz * 1000.0).max(100.0).log10()
}

/// Force de l'écho (dB) d'une coque vue comme un ellipsoïde de demi-axes `half` (m), le son
/// arrivant selon `along` (repère de la coque, unitaire). Une sphère de 2 m de rayon : 0 dB.
#[must_use]
pub fn target_strength(half: Vec3, along: Vec3) -> f32 {
    let a = half.max(Vec3::splat(0.05));
    let across = (a * along).length_squared();
    let product = a.x * a.y * a.z;
    10.0 * (product * product / (4.0 * across * across)).log10()
}

/// Gain d'une antenne qui n'écoute que dans un cône de `beam` degrés (dB).
#[must_use]
pub fn directivity(beam: f32) -> f32 {
    let half = (beam.clamp(1.0, 360.0) * 0.5).to_radians();
    -10.0 * (0.5 * (1.0 - half.cos())).max(1e-5).log10()
}

/// Façon de chercher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Émet et attend l'écho : distance exacte, mais tout le monde l'entend.
    Active,
    /// Écoute seulement : une direction, jamais de distance.
    Passive,
}

impl Mode {
    /// # Errors
    /// Mode inconnu.
    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "" | "active" => Ok(Self::Active),
            "passive" => Ok(Self::Passive),
            _ => Err(format!("mode « {name} » inconnu ; choix : active, passive")),
        }
    }
}

/// Réglages d'une antenne.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Antenna {
    /// Niveau d'émission (dB).
    pub power: f32,
    /// Fréquence (kHz).
    pub khz: f32,
    /// Ouverture (degrés).
    pub beam: f32,
}

impl Antenna {
    /// Marge (dB) de l'écho d'une cible d'indice `strength` à `range` m : positive, on
    /// l'entend.
    #[must_use]
    pub fn echo_margin(&self, range: f32, strength: f32, wind: f32) -> f32 {
        self.power - 2.0 * transmission_loss(range, self.khz) + strength
            - (sea_noise(self.khz, wind) + 10.0 * 100f32.log10() - directivity(self.beam))
            - ECHO_THRESHOLD
    }

    /// Marge (dB) du bruit `level` (dB dans 1 Hz) d'un navire à `range` m.
    #[must_use]
    pub fn noise_margin(&self, range: f32, level: f32, wind: f32) -> f32 {
        level - transmission_loss(range, LISTENING) - sea_noise(LISTENING, wind)
            + directivity(self.beam)
    }

    /// Distance (m) où la marge `margin` tombe à zéro.
    #[must_use]
    pub fn reach(margin: impl Fn(f32) -> f32) -> f32 {
        let (mut near, mut far) = (1.0, FARTHEST);
        if margin(near) <= 0.0 {
            return 0.0;
        }
        if margin(far) > 0.0 {
            return FARTHEST;
        }
        for _ in 0..30 {
            let middle = 0.5 * (near + far);
            if margin(middle) > 0.0 {
                near = middle;
            } else {
                far = middle;
            }
        }
        near
    }
}

/// Un navire entendu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Contact {
    /// Identifiant du véhicule.
    pub id: u64,
    /// Nom, s'il en a un.
    pub name: Option<String>,
    /// Gisement (degrés) : 0 devant, positif à droite.
    pub bearing_deg: f32,
    /// Marge au-dessus du seuil (dB).
    pub margin_db: f32,
    /// Écho : distance (m).
    pub range_m: Option<f32>,
    /// Écho : profondeur du centre de la coque (m).
    pub depth_m: Option<f32>,
    /// Écho : temps aller et retour (s).
    pub echo_s: Option<f32>,
    /// Écho : vitesse de rapprochement (m/s), par effet Doppler.
    pub closing_ms: Option<f32>,
}

/// Ce que rend un sonar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Façon de chercher.
    pub mode: Mode,
    /// L'antenne est sous l'eau ; dehors, elle n'entend rien.
    pub under_water: bool,
    /// Vitesse du son autour de l'antenne (m/s).
    pub sound_speed_ms: f32,
    /// Eau sous l'antenne (m).
    pub below_m: f32,
    /// Portée (m) sur un navire de même taille, à la même vitesse.
    pub reach_m: f32,
    /// Navires entendus, du plus net au plus faible.
    pub contacts: Vec<Contact>,
    /// Émission : véhicules munis d'un sonar qui l'ont entendue.
    pub heard_by: Vec<u64>,
}

/// Une coque dans l'eau.
struct Ship {
    entity: Entity,
    id: u64,
    name: Option<String>,
    at: Vec3,
    turn: glam::Quat,
    velocity: Vec3,
    half: Vec3,
    tons: f32,
    antenna: Option<(Vec3, Antenna)>,
}

fn antenna_of(params: &VehicleParams, state: &VehicleState) -> Option<(Vec3, Antenna)> {
    let built = params.built()?;
    let part = built
        .design
        .parts
        .iter()
        .find(|p| p.kind == PartKind::Sonar)?;
    let works = built
        .fitted
        .iter()
        .zip(state.machine.health)
        .find(|(f, _)| f.kind == PartKind::Sonar)
        .is_none_or(|(_, health)| health > 0);
    works.then(|| {
        (
            Vec3::from_array(part.position),
            Antenna {
                power: part.get("power_db"),
                khz: part.get("frequency_khz"),
                beam: part.get("beam"),
            },
        )
    })
}

fn ships(world: &mut World) -> Vec<Ship> {
    let mut query = world.query::<(
        Entity,
        &EntityId,
        &Vehicle,
        &Transform3d,
        Option<&VehicleState>,
        Option<&Name>,
    )>();
    query
        .iter(world)
        .filter_map(|(entity, id, v, t, state, name)| {
            let (half, tons) = match &v.params {
                VehicleParams::Built(b) => match &b.core {
                    Core::Machine(m) => {
                        let (low, high) = m.hull_bounds()?;
                        (0.5 * (high - low), m.mass / 1000.0)
                    }
                    Core::Car(_) => return None,
                },
                VehicleParams::Boat(p) => (
                    Vec3::new(0.175 * p.length, 0.5 * p.draft, 0.5 * p.length),
                    p.length * p.length * p.draft * 0.175,
                ),
                _ => return None,
            };
            let state = state.copied().unwrap_or_default();
            Some(Ship {
                entity,
                id: id.0,
                name: name.map(|n| n.0.clone()),
                at: t.translation,
                turn: t.quat(),
                velocity: state.velocity,
                half,
                tons,
                antenna: antenna_of(&v.params, &state),
            })
        })
        .collect()
}

/// `true` si rien n'arrête le son : ni fond, ni mur.
fn open_water(ground: &WorldGround<'_>, from: Vec3, to: Vec3) -> bool {
    let way = to - from;
    // Un relief d'une dizaine de mètres ne passe pas entre deux points.
    let steps = (way.length() / 10.0).clamp(8.0, 256.0) as u32;
    let bed = (1..steps).all(|i| {
        let p = from + way * (i as f32 / steps as f32);
        ground.height(p.x, p.z) < p.y
    });
    bed && ground
        .sweep(from, way, 0.05)
        .is_none_or(|(part, _)| part > 0.99)
}

/// Écoute depuis le véhicule `id`.
///
/// # Errors
/// Véhicule inconnu, ou sans sonar en état.
pub fn listen(world: &mut World, id: EntityId, mode: Mode) -> Result<Report, String> {
    let (entity, vehicle, state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let Some((mount, antenna)) = antenna_of(&vehicle.params, &state) else {
        return Err(format!(
            "le véhicule {id} n'a pas de sonar en état : lui en ajouter un (pièce « sonar »), ou le réparer"
        ));
    };
    let ships = ships(world);
    let Some(own) = ships.iter().find(|s| s.entity == entity) else {
        return Err(format!(
            "le véhicule {id} n'a pas de coque : un sonar écoute sous l'eau"
        ));
    };
    let ground = WorldGround::new(world, Some(entity));
    let ear = own.at + own.turn * mount;
    let Some(surface) = ground.water_level(ear.x, ear.z).filter(|w| *w > ear.y) else {
        return Ok(Report {
            mode,
            under_water: false,
            sound_speed_ms: 0.0,
            below_m: 0.0,
            reach_m: 0.0,
            contacts: Vec::new(),
            heard_by: Vec::new(),
        });
    };
    let speed = sound_speed(TEMPERATURE, SALINITY, surface - ear.y);
    let wind = {
        let w = ground.wind(Vec3::new(ear.x, surface + 10.0, ear.z));
        Vec2::new(w.x, w.z).length()
    };
    let own_noise = radiated_noise(own.velocity.length(), own.tons, LISTENING);
    let reach = Antenna::reach(|r| match mode {
        Mode::Active => antenna.echo_margin(r, target_strength(own.half, Vec3::X), wind),
        Mode::Passive => antenna.noise_margin(r, own_noise, wind),
    });
    let ahead = own.turn * Vec3::NEG_Z;
    let mut contacts = Vec::new();
    let mut heard_by = Vec::new();
    for ship in ships.iter().filter(|s| s.entity != entity) {
        let way = ship.at - ear;
        let range = way.length().max(0.1);
        if range > FARTHEST {
            continue;
        }
        // Un navire hors de l'eau ne s'entend pas.
        let Some(level) = ground.water_level(ship.at.x, ship.at.z) else {
            continue;
        };
        if ship.at.y - ship.half.y > level {
            continue;
        }
        let toward = way / range;
        // Le centre d'une coque à flot peut être au-dessus de l'eau : on vise sa carène.
        let aim = Vec3::new(ship.at.x, ship.at.y.min(level - 0.1), ship.at.z);
        let off_axis = toward.angle_between(ahead).to_degrees();
        let margin = match mode {
            Mode::Active => {
                let along = ship.turn.inverse() * toward;
                antenna.echo_margin(range, target_strength(ship.half, along), wind)
            }
            Mode::Passive => antenna.noise_margin(
                range,
                radiated_noise(ship.velocity.length(), ship.tons, LISTENING),
                wind,
            ),
        };
        let in_beam = off_axis <= 0.5 * antenna.beam;
        let pinged = mode == Mode::Active && in_beam && ship.antenna.is_some();
        if !(in_beam && margin > 0.0 || pinged) || !open_water(&ground, ear, aim) {
            continue;
        }
        if pinged {
            let level = antenna.power
                - transmission_loss(range, antenna.khz)
                - sea_noise(antenna.khz, wind)
                - 10.0 * 100f32.log10();
            if level > 0.0 {
                heard_by.push(ship.id);
            }
        }
        if margin <= 0.0 {
            continue;
        }
        let right = own.turn * Vec3::X;
        let bearing = toward.dot(right).atan2(toward.dot(ahead)).to_degrees();
        let echo = mode == Mode::Active;
        contacts.push(Contact {
            id: ship.id,
            name: echo.then(|| ship.name.clone()).flatten(),
            bearing_deg: bearing,
            margin_db: margin,
            range_m: echo.then_some(range),
            depth_m: echo.then_some(level - ship.at.y),
            echo_s: echo.then_some(2.0 * range / speed),
            closing_ms: echo.then(|| (own.velocity - ship.velocity).dot(toward)),
        });
    }
    contacts.sort_by(|a, b| b.margin_db.total_cmp(&a.margin_db));
    Ok(Report {
        mode,
        under_water: true,
        sound_speed_ms: speed,
        below_m: ear.y - ground.height(ear.x, ear.z),
        reach_m: reach,
        contacts,
        heard_by,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_values_are_found_again() {
        // Medwin : 1 500 m/s vers 13,5 °C, 35 g/kg, en surface.
        assert!((sound_speed(13.5, 35.0, 0.0) - 1502.0).abs() < 2.0);
        assert!((sound_speed(0.0, 35.0, 1000.0) - 1465.2).abs() < 0.5);
        // Thorp : environ 1 dB/km à 10 kHz, 30 dB/km et plus à 100 kHz.
        assert!(
            (absorption(10.0) - 1.19).abs() < 0.1,
            "{}",
            absorption(10.0)
        );
        assert!((absorption(100.0) - 34.0).abs() < 2.0);
        // Knudsen : mer 1 à 1 kHz vers 55 dB, tempête vers 70 dB.
        assert!((sea_noise(1.0, 2.0) - 55.0).abs() < 2.0);
        assert!((sea_noise(1.0, 14.0) - 71.0).abs() < 2.0);
        // Ross : un cargo de 10 000 t à 15 nœuds rayonne 180 dB en tout.
        let whole = radiated_noise(15.0 * 0.514_44, 10_000.0, 0.1) + 20.0;
        assert!((whole - 180.6).abs() < 1.0, "{whole}");
        // Une sphère de 2 m de rayon renvoie autant qu'elle reçoit : 0 dB.
        assert!(target_strength(Vec3::splat(2.0), Vec3::Z).abs() < 1e-3);
        // Un sous-marin : 25 dB par le travers, 10 dB ou moins par l'avant.
        let hull = Vec3::new(4.0, 4.0, 35.0);
        assert!((target_strength(hull, Vec3::X) - 25.0).abs() < 2.0);
        assert!(target_strength(hull, Vec3::Z) < 10.0);
        assert!(directivity(360.0).abs() < 1e-3);
        assert!((directivity(180.0) - 3.01).abs() < 0.01);
    }

    #[test]
    fn the_reach_is_where_the_echo_is_lost() {
        let a = Antenna {
            power: 210.0,
            khz: 10.0,
            beam: 360.0,
        };
        let reach = Antenna::reach(|r| a.echo_margin(r, 0.0, 5.0));
        assert!(a.echo_margin(reach * 0.99, 0.0, 5.0) > 0.0);
        assert!(a.echo_margin(reach * 1.01, 0.0, 5.0) < 0.0);
        // Plus aigu, l'eau absorbe plus ; par gros temps, la mer couvre l'écho.
        let high = Antenna { khz: 40.0, ..a };
        assert!(Antenna::reach(|r| high.echo_margin(r, 0.0, 5.0)) < 0.7 * reach);
        assert!(Antenna::reach(|r| a.echo_margin(r, 0.0, 20.0)) < reach);
        println!("portée {reach:.0} m");
    }
}
