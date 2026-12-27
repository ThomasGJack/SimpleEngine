//! Avion léger face à ses performances publiées (phase 208) : décrochage, vitesse, montée,
//! plané, décollage. Le vol se joue comme au clavier, avec la même physique que le jeu.

use glam::Vec3;

use super::bench::{Rig, TICK, trial};
use super::{Built, Core};
use crate::controls::BUTTON_THROTTLE_UP;
use crate::flight::Air;
use crate::physics::GRAVITY;
use crate::real::params::AIR_DENSITY;
use crate::state::FLAG_GROUNDED;

/// Vitesse de meilleure montée du manuel (m/s) : 74 nœuds.
const CLIMB_SPEED: f32 = 38.1;
/// Vitesse où le tableau de décollage du manuel fait quitter le sol (m/s) : 51 nœuds.
const ROTATE: f32 = 26.2;

/// Performances mesurées, au niveau de la mer et à la masse maximale.
#[derive(Debug, Clone, PartialEq)]
pub struct Performance {
    /// Plus petite vitesse qui porte le poids, volets rentrés (m/s).
    pub stall: f32,
    /// Vitesse maximale en palier (m/s).
    pub top: f32,
    /// Montée à plein gaz (m/s).
    pub climb: f32,
    /// Roulement au décollage (m).
    pub roll: f32,
    /// Mètres parcourus par mètre perdu, moteur coupé.
    pub glide: f32,
    /// Montée : temps (s) et altitude (m).
    pub path: Vec<[f32; 2]>,
}

/// Fait voler `built`.
///
/// # Errors
/// Ce n'est pas un avion à moteur.
pub fn fly(built: &Built) -> Result<Performance, String> {
    let Core::Machine(m) = &built.core else {
        return Err("essai en vol : une voiture n'a pas d'ailes".into());
    };
    let Some(stall) = m.stall_speed().filter(|_| m.pushed()) else {
        return Err("essai en vol : il faut des ailes et un moteur".into());
    };
    let rig = Rig::new(built);
    let bench = trial(built, 0.0);
    let found = |name: &str| {
        (bench.checks.iter())
            .find(|c| c.name.starts_with(name))
            .map_or(f32::NAN, |c| c.measured)
    };
    let thin_air = (Air::standard(1000.0).density / AIR_DENSITY).sqrt();

    // Décollage, comme le manuel le décrit.
    let mut s = rig.start(None);
    let from = s.position;
    let mut roll = f32::NAN;
    for _ in 0..1200 {
        let pull = i8::from(s.speed > ROTATE);
        s = rig.drive(&s, pull, 0, BUTTON_THROTTLE_UP);
        if !s.has(FLAG_GROUNDED) && s.speed > 0.9 * stall {
            roll = Vec3::distance(s.position, from);
            break;
        }
    }

    // Montée à vitesse tenue, comptée en énergie : la vitesse gagnée ou perdue ne fausse rien.
    let energy =
        |v: &crate::VehicleState| v.position.y + v.velocity.length_squared() / (2.0 * GRAVITY);
    let mut s = rig.start(Some(100.0));
    let mut path = Vec::new();
    let mut before = 0.0;
    const SETTLE: u32 = 400;
    const LAST: u32 = 1000;
    for i in 0..LAST {
        let pull = i8::from(s.velocity.length() > CLIMB_SPEED);
        s = rig.drive(&s, pull, 0, BUTTON_THROTTLE_UP);
        if i == SETTLE {
            before = energy(&s);
        }
        if i % 20 == 0 {
            path.push([i as f32 * TICK, s.position.y]);
        }
    }
    Ok(Performance {
        stall: found("décrochage en vol") / 3.6 * thin_air,
        top: found("vitesse maximale en palier") / 3.6,
        climb: (energy(&s) - before) / ((LAST - 1 - SETTLE) as f32 * TICK),
        roll,
        glide: found("finesse"),
        path,
    })
}
