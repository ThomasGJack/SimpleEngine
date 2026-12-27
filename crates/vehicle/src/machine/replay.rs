//! Vols de référence de la NASA, rejoués par le même calcul que les véhicules du jeu : mêmes
//! forces, même intégration, même pas. Seul le pilote change : c'est l'automate publié avec le
//! F-16 des cas d'essai.
//!
//! Le monde du moteur est plat et ne tourne pas ; la Terre de la NASA est un ellipsoïde en
//! rotation. L'écart qui en vient fait partie de la mesure (0,2 % sur trente secondes).

use std::sync::LazyLock;

use glam::{EulerRot, Quat, Vec3};
use serde::Deserialize;

use super::aero::Aero;
use super::sim::{Drive, Flow, Motion, SUBSTEP};
use super::{Element, Machine};
use crate::flight::{Air, Airframe};
use crate::state::FlightState;

/// Un pied (m), un nœud (m/s).
const FOOT: f32 = 0.304_8;
const KNOT: f32 = 0.514_444;
/// Un slug (kg).
const SLUG: f32 = 14.593_903;

/// Point d'une trajectoire : temps (s), est, nord, altitude (m), cap, assiette, inclinaison (°).
pub type Waypoint = [f32; 7];

/// Vol de référence.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    /// Nom court.
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Pesanteur apparente (m/s²).
    pub gravity: f32,
    /// Trajectoire publiée.
    pub path: Vec<Waypoint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flights {
    #[serde(rename = "version")]
    _version: u32,
    flight: Vec<Reference>,
}

static FLIGHTS: LazyLock<Result<Vec<Reference>, String>> = LazyLock::new(|| {
    toml::from_str::<Flights>(include_str!("../../references/nasa_flights.toml"))
        .map(|f| f.flight)
        .map_err(|e| format!("references/nasa_flights.toml : {e}"))
});

/// Vols de référence.
///
/// # Errors
/// Fichier illisible.
pub fn flights() -> Result<&'static [Reference], String> {
    FLIGHTS.as_deref().map_err(Clone::clone)
}

/// Vol rejoué, à côté de sa référence.
#[derive(Debug, Clone, PartialEq)]
pub struct Replay {
    /// Référence.
    pub reference: &'static Reference,
    /// Trajectoire du moteur, aux mêmes instants.
    pub path: Vec<Waypoint>,
    /// Écart de position le plus fort, en part du chemin parcouru depuis le départ.
    pub position: f32,
    /// Écart d'angle le plus fort (degrés). Une boule n'a pas d'assiette : 0.
    pub attitude: f32,
}

impl Replay {
    /// Dans les tolérances de la phase 208 : 1 % en position, 1° en attitude.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.position <= 0.01 && self.attitude <= 1.0
    }
}

/// Écart entre deux angles (degrés).
fn turn_between(a: f32, b: f32) -> f32 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

/// Corps libre : masse, inertie, et une seule pièce au centre de gravité.
fn free(mass: f32, inertia: Vec3, yz: f32, at: Vec3, element: Element) -> Machine {
    Machine {
        mass,
        fuel: 0.0,
        cg: Vec3::ZERO,
        inertia,
        inertia_yz: yz,
        low: Vec3::NEG_ONE,
        high: Vec3::ONE,
        assist: 0.0,
        balance: false,
        wheelbase: 0.0,
        power: 0.0,
        engines: Vec::new(),
        endurance: 0.0,
        elements: vec![(at, 0, element)],
        hydro: None,
        ship: None,
    }
}

/// Boule d'un slug ; `drag` : Cx × surface (m²).
fn ball(drag: f32) -> Machine {
    free(
        SLUG,
        Vec3::splat(4.88),
        0.0,
        Vec3::ZERO,
        Element::Drag {
            area: Vec3::splat(drag),
            reach: 0.0,
        },
    )
}

fn f16() -> Result<Machine, String> {
    let tables = Airframe::numbered(16.0)?;
    let [forward, right, down, cross] = tables.inertia;
    let [centre, measured] = tables.balance;
    Ok(free(
        tables.mass,
        Vec3::new(right, down, forward),
        // Le véhicule a l'avant et le bas à l'opposé de Z et de Y : le produit garde son signe,
        // et la matrice d'inertie prend son opposé.
        -cross,
        Vec3::Z * ((measured - centre) * tables.chord),
        Element::Airframe {
            tables,
            engine: true,
        },
    ))
}

/// Cap, assiette et inclinaison (degrés), à la manière des avions : positifs à droite, nez haut.
fn angles(rotation: Quat) -> [f32; 3] {
    let (yaw, pitch, roll) = rotation.to_euler(EulerRot::YXZ);
    [
        (-yaw).to_degrees().rem_euclid(360.0),
        pitch.to_degrees(),
        (-roll).to_degrees(),
    ]
}

fn facing([yaw, pitch, roll]: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        -yaw.to_radians(),
        pitch.to_radians(),
        -roll.to_radians(),
    )
}

/// Automate du F-16 des cas d'essai : quatre régulateurs autour du vol en palier.
struct Autopilot {
    /// Altitude tenue (m).
    altitude: f32,
}

impl Autopilot {
    /// Vol en palier autour duquel il est réglé : gaz, manche, incidence (°), vitesse (nœuds).
    const THROTTLE: f32 = 0.139_019_11;
    const STICK: f32 = 0.129_638_23;
    const ATTACK: f32 = 2.653_813_5;
    const SPEED: f32 = 287.808_86;

    /// Manche (voir [`Surfaces::of_stick`](crate::flight::Surfaces::of_stick)) et gaz, pour
    /// suivre le cap `heading` (°).
    fn fly(&self, body: &Motion, air: &Air, heading: f32) -> (Vec3, f32) {
        let local = body.rotation.inverse() * body.velocity;
        let (ahead, right, down) = (-local.z, local.x, -local.y);
        let speed = local.length().max(1.0);
        let attack = down.atan2(ahead).to_degrees();
        let slip = (right / speed).asin().to_degrees();
        let [yaw, pitch, roll] = angles(body.rotation);
        let [p, q, r] = [-body.spin.z, body.spin.x, -body.spin.y];
        let quick = speed * air.density_ratio().sqrt() / KNOT - Self::SPEED;

        let climb = -0.05 * (body.at.y - self.altitude) / FOOT;
        let nose = pitch - Self::ATTACK - climb.clamp(-5.0, 5.0);
        let attack = attack - Self::ATTACK;
        let stick = Self::STICK + 0.063_009_074 * quick
            - 0.113_230_403 * attack
            - 10.113_432 * q
            - 3.154_983_3 * nose;
        let gas = Self::THROTTLE - 0.997_260_6 * quick + 0.025_467_712 * attack
            - 1.213_308_5 * q
            - 0.208_744_37 * nose;

        let off = turn_between(yaw + slip, heading);
        let lean = roll - (-10.0 * off).clamp(-30.0, 30.0);
        let side = -(3.078_044 * lean
            + 0.032_365_863 * slip
            + 4.557_858_9 * p
            + 0.589_443_16 * r);
        let pedal = 0.705_817_45 * lean
            + 0.256_362_86 * slip
            + 1.073_666_2 * p
            - 0.822_114_64 * r;
        let side = side.clamp(-1.0, 1.0);
        let pedal = pedal.clamp(-1.0, 1.0);
        // Les ailerons entraînent un peu la dérive.
        let rudder = -30.0 * pedal + 0.008 * (-21.5 * side);
        (
            Vec3::new(stick.clamp(-1.0, 1.0), rudder / 30.0, -side),
            gas.clamp(0.0, 1.0),
        )
    }
}

/// Rejoue le vol de référence `id`.
///
/// # Errors
/// Vol inconnu : le message liste ceux qui existent.
pub fn replay(id: &str) -> Result<Replay, String> {
    let all = flights()?;
    let reference = all.iter().find(|f| f.id == id).ok_or_else(|| {
        let names: Vec<_> = all.iter().map(|f| f.id.as_str()).collect();
        format!(
            "vol de référence « {id} » inconnu ; vols existants : {}",
            names.join(", ")
        )
    })?;
    let ball_area = 0.1 * 0.196_349_5 * FOOT * FOOT;
    let thousand = 1000.0 * FOOT;
    let level = 400.0 * FOOT;
    let (machine, velocity, pilot) = match id {
        "fall" => (ball(0.0), Vec3::ZERO, false),
        "ball_east" => (ball(ball_area), Vec3::new(thousand, thousand, 0.0), false),
        "ball_north" => (ball(ball_area), Vec3::new(0.0, thousand, -thousand), false),
        _ => (f16()?, Vec3::new(level, 0.0, -level), true),
    };
    let first = reference.path.first().copied().unwrap_or_default();
    let mut body = Motion {
        at: Vec3::new(first[1], first[3], -first[2]),
        rotation: facing([first[4], first[5], first[6]]),
        velocity,
        spin: Vec3::ZERO,
    };
    let autopilot = Autopilot { altitude: first[3] };
    let aero = Aero::still(FlightState::default());
    let flow = Flow::default();
    let mut path = Vec::with_capacity(reference.path.len());
    let mut done = 0u32;
    for point in &reference.path {
        let until = (point[0] / SUBSTEP).round() as u32;
        while done < until {
            let mut drive = Drive::default();
            if pilot {
                let time = done as f32 * SUBSTEP;
                let heading = if id == "turn" && time >= 15.0 {
                    first[4] + 15.0
                } else {
                    first[4]
                };
                (drive.turn, drive.gas) =
                    autopilot.fly(&body, &flow.air(body.at.y), heading);
            }
            let mut loads = machine.fluid(&body, flow, &drive, &[], 1.0, &aero);
            let down = body.rotation.inverse() * Vec3::NEG_Y;
            loads.force += down * (machine.mass * reference.gravity);
            machine.advance(&mut body, &loads, machine.mass, SUBSTEP);
            done += 1;
        }
        let [yaw, pitch, roll] = angles(body.rotation);
        path.push([
            point[0], body.at.x, -body.at.z, body.at.y, yaw, pitch, roll,
        ]);
    }
    Ok(compare(reference, path, pilot))
}

fn compare(reference: &'static Reference, path: Vec<Waypoint>, attitude: bool) -> Replay {
    let place = |p: &Waypoint| Vec3::new(p[1], p[3], p[2]);
    let (mut position, mut angle, mut travelled) = (0.0f32, 0.0f32, 0.0f32);
    let mut before = None;
    for (own, real) in path.iter().zip(&reference.path) {
        let there = place(real);
        travelled += before.map_or(0.0, |b: Vec3| b.distance(there));
        before = Some(there);
        if travelled > 0.0 {
            position = position.max(place(own).distance(there) / travelled);
        }
        if attitude {
            for i in 4..7 {
                angle = angle.max(turn_between(own[i], real[i]).abs());
            }
        }
    }
    Replay {
        reference,
        path,
        position,
        attitude: angle,
    }
}

/// Tous les vols, rejoués.
///
/// # Errors
/// Fichier de référence illisible.
pub fn replay_all() -> Result<Vec<Replay>, String> {
    flights()?.iter().map(|f| replay(&f.id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Critère de la phase 208.
    #[test]
    fn the_engine_flies_the_nasa_check_cases() {
        let mut wrong = Vec::new();
        for r in replay_all().unwrap() {
            println!(
                "{} : position {:.3} %, attitude {:.3}°",
                r.reference.id,
                r.position * 100.0,
                r.attitude
            );
            for (own, real) in r.path.iter().zip(&r.reference.path) {
                println!("  {own:.2?}\n  {real:.2?}");
            }
            if !r.ok() {
                wrong.push(r.reference.id.clone());
            }
        }
        assert!(wrong.is_empty(), "hors tolérance : {wrong:?}");
        assert!(replay("lune").unwrap_err().contains("level"));
    }
}
