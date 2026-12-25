//! Déplacement réaliste (phase 190) : un corps qui a un poids ralentit avant de tourner, met
//! plusieurs pas à s'arrêter et prend les marches une à une.
//!
//! Lois tirées de la fiche `docs/references-calculees/docs/15_marche.md` : arrêt de course de
//! 2,64 à 0,2 m/s en 1,25 s et 1,60 m, virage de 91° ralenti à 0,55 m/s, escalier à 0,31 m/s.
//! Une touche agit dès le premier pas de temps.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Façon dont un personnage obéit aux touches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharacterMotion {
    /// Nerveux : vitesse et direction voulues tout de suite (ou selon `acceleration` et
    /// `braking`).
    #[default]
    Nervous,
    /// Réaliste : élan, arrêt en plusieurs pas, virages et marches à l'allure d'une personne.
    Realistic,
}

/// Freinage d'un coureur : `BRAKE.0 + BRAKE.1 × vitesse` (m/s²).
const BRAKE: (f32, f32) = (1.247, 0.55);
/// Élan au départ (m/s²) : l'allure de marche en un quart de seconde.
const PUSH: f32 = 4.5;
/// Rotation la plus rapide (rad/s). La hanche en ajoute 40 à 70 degrés par
/// seconde à chaque pas : le corps affiché reste sous 200°/s.
const TURN: f32 = 2.62;
/// Accélération vers l'intérieur d'un virage (m/s²) : les pieds tiennent sans déraper.
const CORNER: f32 = 4.4;
/// Allure dans un virage serré (m/s).
const CORNER_SPEED: f32 = 0.55;
/// Ce qui reste à tourner (degrés) : allure normale en dessous, allure de virage au-dessus.
const SHARP: (f32, f32) = (12.0, 45.0);
/// Presque un demi-tour (degrés) : on s'arrête pour pivoter.
const ABOUT: (f32, f32) = (110.0, 150.0);
/// Ralentissement dans une pente ou un escalier : `1 / (1 + STEEP × pente)`.
const STEEP: f32 = 3.6;

/// Sol regardé devant et derrière (m) pour connaître la pente : deux marches.
pub const LOOK: (f32, f32) = (0.41, 0.15);

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Direction d'un corps tourné vers `from` qui veut aller vers `target` à `speed` m/s, après
/// `dt` secondes. Les deux sont dans le plan du sol, l'axe `up` en sort.
#[must_use]
pub fn turn_toward(from: Vec3, target: Vec3, up: Vec3, speed: f32, dt: f32) -> Vec3 {
    let (Some(from), Some(target)) = (from.try_normalize(), target.try_normalize()) else {
        return target.normalize_or(from.normalize_or_zero());
    };
    let angle = from.cross(target).dot(up).atan2(from.dot(target));
    let most = TURN.min(CORNER / speed.max(0.1)) * dt;
    if angle.abs() <= most {
        return target;
    }
    Quat::from_axis_angle(up, most.copysign(angle)) * from
}

/// Part de l'allure gardée sur une pente `slope` (hauteur par mètre, montée ou descente).
#[must_use]
pub fn on_slope(slope: f32) -> f32 {
    1.0 / (1.0 + STEEP * slope.abs())
}

/// Un pas de temps : vitesse prise pendant ce pas, vitesse à la fin. `moving` : vitesse au
/// début ; `target` : vitesse voulue ; `heading` : direction du corps, déjà tournée.
#[must_use]
pub fn step(moving: Vec3, target: Vec3, heading: Vec3, dt: f32) -> (Vec3, Vec3) {
    let speed = moving.length();
    let wanted = target.length();
    if wanted < 1e-4 {
        let end = braked(speed, dt);
        let way = moving.normalize_or_zero();
        return (way * ((speed + end) * 0.5), way * end);
    }
    let left = heading.angle_between(target).to_degrees();
    let slow = CORNER_SPEED.min(wanted);
    let cap = wanted + (slow - wanted) * smoothstep((left - SHARP.0) / (SHARP.1 - SHARP.0));
    let cap = cap * (1.0 - smoothstep((left - ABOUT.0) / (ABOUT.1 - ABOUT.0)));
    let end = if cap < speed {
        braked(speed, dt).max(cap)
    } else {
        (speed + PUSH * dt).min(cap)
    };
    (heading * end, heading * end)
}

/// Vitesse après `dt` secondes de freinage : solution exacte de la loi, quel que soit le pas.
fn braked(speed: f32, dt: f32) -> f32 {
    let still = BRAKE.0 / BRAKE.1;
    ((speed + still) * (-BRAKE.1 * dt).exp() - still).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.05;

    #[test]
    fn a_runner_needs_a_metre_sixty_to_stop() {
        let mut v = Vec3::NEG_Z * 2.64;
        let (mut far, mut time) = (0.0, 0.0);
        while v.length() > 0.2 {
            let (now, end) = step(v, Vec3::ZERO, Vec3::NEG_Z, DT);
            far += now.length() * DT;
            time += DT;
            v = end;
        }
        assert!((time - 1.25).abs() <= 0.0625 + 1e-3, "{time} s");
        assert!((far - 1.60).abs() <= 0.08, "{far} m");
    }

    #[test]
    fn a_square_corner_slows_the_walker() {
        let (mut v, mut heading) = (Vec3::NEG_Z, Vec3::NEG_Z);
        let target = Quat::from_rotation_y(91f32.to_radians()) * Vec3::NEG_Z;
        let (mut slowest, mut fastest_turn) = (1.0f32, 0.0f32);
        for _ in 0..40 {
            let next = turn_toward(heading, target, Vec3::Y, v.length(), DT);
            fastest_turn = fastest_turn.max(heading.angle_between(next) / DT);
            heading = next;
            v = step(v, target, heading, DT).1;
            slowest = slowest.min(v.length());
        }
        assert!((slowest - 0.55).abs() <= 0.055, "{slowest} m/s");
        assert!(fastest_turn.to_degrees() <= 200.0);
        assert!((v - target).length() < 0.02, "{v}");
    }

    #[test]
    fn a_key_acts_at_once() {
        let (now, _) = step(Vec3::ZERO, Vec3::NEG_Z * 1.1, Vec3::NEG_Z, DT);
        assert!(now.length() > 0.2, "{now}");
        let about = turn_toward(Vec3::NEG_Z, Vec3::Z, Vec3::Y, 0.0, DT);
        assert!(about.angle_between(Vec3::NEG_Z) > 0.1);
        // Un demi-tour exact n'est pas une impasse.
        let mut heading = Vec3::NEG_Z;
        for _ in 0..40 {
            heading = turn_toward(heading, Vec3::Z, Vec3::Y, 0.0, DT);
        }
        assert!((heading - Vec3::Z).length() < 1e-3, "{heading}");
    }

    #[test]
    fn stairs_take_a_third_of_the_pace() {
        // Marches de 20 cm pour 28 cm de giron, à 1,11 m/s sur le plat.
        assert!((1.11 * on_slope(0.2 / 0.28) - 0.31).abs() < 0.0155);
    }
}
