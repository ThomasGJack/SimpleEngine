//! Bruit d'un pas : le talon se pose, la pointe suit, et le poids du corps pousse le sol.

use std::f32::consts::PI;

use super::strike::{FAST, decibels, energy, normalize, pulse};
use super::{Partial, RATE, Rendered, SoundBody, Strike, strike};

/// Vitesse du talon au contact, à la marche normale (m/s), et vitesse de cette marche.
pub(super) const HEEL_SPEED: f32 = 0.35;
pub(super) const WALK_SPEED: f32 = 1.4;
/// Vitesse du talon au contact d'un marcheur qui avance à `walk` m/s.
pub(crate) fn heel_speed(walk: f32) -> f32 {
    HEEL_SPEED * walk.max(0.2) / WALK_SPEED
}

/// Masse du corps sur masse que le talon arrête.
pub(super) const BODY_SHARE: f32 = 50.0;
/// Entre le talon et la pointe, à la marche normale (s) : le pied est à plat au bout d'un
/// dixième du cycle de marche.
const ROLL: f32 = 0.11;
/// Au-delà de cette vitesse on court : le pied se pose à plat, d'un seul coup (m/s).
const RUN: f32 = 2.5;
/// La pointe se pose plus doucement, sur une surface plus large.
const TOE_SPEED: f32 = 0.5;
/// Le poids arrive sur le sol en 30 ms (*Acta Acustica*, 2021, sur un plancher de bois).
const LOAD_TIME: f32 = 0.03;

/// Masse d'un vrai plancher (solives, isolant, plafond) sur celle de ses seules planches : 40
/// contre 9 kg/m² pour celui de la même étude.
const UNDER: f32 = 4.0;

/// Un pas calculé.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// Choc du talon, poids du corps compris.
    pub heel: Strike,
    /// Choc de la pointe et retard sur le talon (s) ; absent à la course.
    pub toe: Option<(Strike, f32)>,
    /// Niveau à 1 m (dB).
    pub level: f32,
}

/// Pas d'un pied `foot` sur `floor`, le talon arrivant à `speed` m/s.
#[must_use]
pub fn step(foot: &SoundBody, floor: &SoundBody, speed: f32, seed: u32) -> Step {
    let walk = speed / HEEL_SPEED * WALK_SPEED;
    let mut heel = strike(foot, floor, speed, seed);
    // Le poids qui s'installe fait fléchir le sol : seuls les graves le suivent.
    let push = foot.mass * BODY_SHARE * 9.81;
    let sprung = floor.mass.is_infinite() && floor.substance.young > 5e8;
    for mode in floor.modes().iter().filter(|m| sprung && m.hz < 200.0) {
        let velocity = push * pulse(mode.hz, LOAD_TIME) / (2.0 * PI * mode.hz * mode.mass * UNDER);
        heel.partials.push(Partial {
            hz: mode.hz,
            decay: mode.decay,
            pressure: velocity * mode.radiation,
        });
    }
    let toe = (walk < RUN).then(|| {
        let gap = ROLL * (WALK_SPEED / walk.max(0.4)).min(2.5);
        (strike(foot, floor, speed * TOE_SPEED, seed ^ 0x55), gap)
    });
    let heard: f32 = heel.partials.iter().map(|p| energy(p, FAST)).sum::<f32>() / FAST;
    let ground = 10.0_f32.powf(heel.level / 10.0) * 4e-10;
    Step {
        level: decibels(heard.max(ground).sqrt()),
        heel,
        toe,
    }
}

impl Step {
    /// Calcule le son.
    #[must_use]
    pub fn render(&self) -> Rendered {
        normalize(self.pressures(), self.level)
    }

    /// Pression à 1 m (Pa), échantillon par échantillon.
    #[must_use]
    pub fn pressures(&self) -> Vec<f32> {
        let mut samples = self.heel.pressures();
        if let Some((toe, gap)) = &self.toe {
            let late = (gap * RATE as f32) as usize;
            let toe = toe.pressures();
            if samples.len() < late + toe.len() {
                samples.resize(late + toe.len(), 0.0);
            }
            for (s, p) in samples[late..].iter_mut().zip(&toe) {
                *s += p;
            }
        }
        samples
    }
}
