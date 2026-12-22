//! Chenilles : deux bandes qui frottent sur le sol. L'engin tourne en les faisant avancer à
//! des vitesses différentes ; ses patins ripent alors de côté.
//!
//! Chaque chenille appuie par plusieurs galets. Sous chacun, le frottement s'oppose au
//! glissement du patin sur le sol, dans toutes les directions à la fois. Le moment qu'il faut
//! pour pivoter sur place en découle : `μ W L / 4` (Merritt), que les tests vérifient.

use glam::{Vec2, Vec3};

/// Galets porteurs simulés par chenille.
pub const ROLLERS: usize = 7;
/// Glissement (m/s) où le frottement atteint 63 % de sa valeur.
const SHEAR: f32 = 0.08;

/// Une chenille.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// Longueur au sol (m).
    pub length: f32,
    /// Largeur de la bande (m).
    pub width: f32,
    /// Du centre de la pièce au sol (m).
    pub radius: f32,
    /// Raideur des galets (Hz).
    pub frequency: f32,
    /// Vitesse maximale de la bande (m/s).
    pub top: f32,
    /// Puissance reçue (W).
    pub power: f32,
    /// Adhérence.
    pub grip: f32,
    /// Part du poids portée à l'arrêt.
    pub load: f32,
}

impl Track {
    /// Position du galet `i` le long de la chenille (z, depuis son centre). Les galets
    /// découpent la longueur en parts égales : leur bras moyen est bien `L / 4`.
    #[must_use]
    pub fn roller(&self, i: usize) -> f32 {
        ((i as f32 + 0.5) / ROLLERS as f32 - 0.5) * self.length
    }

    /// Pression au sol (Pa) d'un engin de `mass` kg.
    #[must_use]
    pub fn ground_pressure(&self, mass: f32) -> f32 {
        self.load * mass * crate::physics::GRAVITY / (self.length * self.width).max(0.01)
    }
}

/// Moment (N·m) qui résiste au pivotement : `μ W L / 4`.
#[must_use]
pub fn turning_moment(grip: f32, weight: f32, length: f32) -> f32 {
    0.25 * grip * weight * length
}

/// Frottement (N) sous un patin : `slide` est la vitesse du patin sur le sol (vers l'avant,
/// vers la droite).
#[must_use]
pub fn shear(slide: Vec2, grip: f32, load: f32) -> Vec2 {
    let speed = slide.length();
    if speed < 1e-6 {
        return Vec2::ZERO;
    }
    -slide / speed * (grip * load * (1.0 - (-speed / SHEAR).exp()))
}

/// Vitesses voulues des bandes gauche et droite pour avancer à `speed` en tournant à `turn`
/// rad/s (positif à gauche), les centres des bandes étant écartés de `apart` m.
#[must_use]
pub fn belts(speed: f32, turn: f32, apart: f32, top: f32) -> [f32; 2] {
    let half = 0.5 * turn * apart;
    let (left, right) = (speed - half, speed + half);
    // Au-delà du maximum, on garde le virage et on ralentit.
    let over = (left.abs().max(right.abs()) - top).max(0.0) * speed.signum();
    [
        (left - over).clamp(-top, top),
        (right - over).clamp(-top, top),
    ]
}

/// Nouvelle vitesse d'une bande qui vise `goal`, freinée par le sol avec `drag` newtons (déjà
/// comptés positifs quand le sol la retient).
#[must_use]
pub fn belt_step(track: &Track, belt: f32, goal: f32, drag: f32, power: f32, dt: f32) -> f32 {
    let mut next = belt + (goal - belt).clamp(-3.0 * dt, 3.0 * dt);
    // Plus de puissance demandée que le moteur n'en donne : la bande ralentit.
    let used = drag * belt;
    let available = track.power * power;
    if used > available && next.abs() > 0.02 {
        next *= 1.0 - (6.0 * dt * (used / available.max(1.0) - 1.0)).min(0.5);
    }
    next
}

/// Point de contact du galet `i`, depuis le centre de la chenille.
#[must_use]
pub fn contact(track: &Track, i: usize) -> Vec3 {
    Vec3::new(0.0, -track.radius, track.roller(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivoting_needs_merritts_moment() {
        let track = Track {
            length: 4.0,
            width: 0.6,
            radius: 0.5,
            frequency: 4.0,
            top: 1.5,
            power: 5.0e4,
            grip: 0.7,
            load: 0.5,
        };
        // Pivot sur place, bandes assez lentes pour que tout le glissement soit de côté.
        let (weight, turn) = (200_000.0, 2.0);
        let load = weight * track.load / ROLLERS as f32;
        let moment: f32 = 2.0
            * (0..ROLLERS)
                .map(|i| {
                    let z = track.roller(i);
                    shear(Vec2::new(0.0, turn * z), track.grip, load).y * -z
                })
                .sum::<f32>();
        let law = turning_moment(track.grip, weight, track.length);
        assert!((moment / law - 1.0).abs() < 0.05, "{moment} contre {law}");
        assert_eq!(belts(1.0, 0.0, 2.0, 1.5), [1.0, 1.0]);
        let spin = belts(0.0, 0.5, 2.0, 1.5);
        assert_eq!(spin, [-0.5, 0.5]);
        // À fond, tourner ralentit la bande intérieure.
        assert_eq!(belts(1.5, 0.5, 2.0, 1.5), [0.5, 1.5]);
    }
}
