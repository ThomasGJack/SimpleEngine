//! Caisse qui plonge au freinage, se cabre à l'accélération et prend du roulis en virage.
//!
//! Une voiture réaliste simulée ici penche par sa propre physique ([`crate::real`]). Une
//! voiture arcade n'a pas de ressorts, et celle d'un autre joueur n'envoie que sa place et son
//! lacet : leur assiette se déduit du mouvement affiché, avec les ressorts de la voiture. Rien
//! de plus ne passe sur le réseau et la conduite n'en dépend pas.

use glam::{Mat4, Vec2, Vec3};

use crate::params::{CarParams, VehicleParams};
use crate::physics::GRAVITY;
use crate::real::RealCarParams;

/// Temps de lissage de la vitesse, puis de l'accélération (s) : le réseau donne une place vingt
/// fois par seconde.
const SMOOTH: f32 = 0.09;
/// Accélération (m/s²) au-delà de laquelle la caisse ne penche plus : aucun pneu ne la donne.
const MOST: f32 = 1.4 * GRAVITY;
/// Pas d'intégration le plus long (s).
const STEP: f32 = 1.0 / 120.0;
/// Trou d'affichage (s) au-delà duquel le mouvement passé est oublié.
const GAP: f32 = 0.5;

/// Ressorts d'une caisse, ramenés à deux rotations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Springs {
    /// Tangage par accélération (rad par m/s²).
    pub pitch: f32,
    /// Roulis par accélération latérale (rad par m/s²).
    pub roll: f32,
    /// Pulsation propre du tangage puis du roulis (rad/s).
    pub beat: [f32; 2],
    /// Amortissement (1 = critique).
    pub damping: f32,
}

impl RealCarParams {
    /// Ressorts de la caisse, à l'équilibre : le poids reporté (`m a h`) contre la raideur des
    /// quatre coins et des barres antiroulis.
    #[must_use]
    pub fn body_springs(&self) -> Springs {
        let tau = std::f32::consts::TAU;
        // Raideur d'une roue : ses ressorts portent leur part du poids à la fréquence réglée.
        let front = self.mass * self.front_weight * 0.5 * (tau * self.spring_front).powi(2);
        let rear = self.mass * (1.0 - self.front_weight) * 0.5 * (tau * self.spring_rear).powi(2);
        let ahead = (1.0 - self.front_weight) * self.wheelbase;
        let behind = self.front_weight * self.wheelbase;
        let half = self.track * 0.5;
        let pitch = 2.0 * (front * ahead * ahead + rear * behind * behind);
        let springs = 2.0 * (front + rear) * half * half;
        let roll = springs + (self.antiroll_front + self.antiroll_rear) * self.track * self.track;
        let push = self.mass * self.cg_height;
        let beat = tau * (self.spring_front + self.spring_rear) * 0.5;
        Springs {
            pitch: push / pitch.max(1.0),
            roll: push / roll.max(1.0),
            // La barre antiroulis raidit le roulis seul.
            beat: [beat, beat * (roll / springs.max(1.0)).sqrt()],
            damping: ((self.damper_bump + self.damper_rebound) * 0.5).clamp(0.15, 1.0),
        }
    }
}

impl RealCarParams {
    /// Raidit la suspension : `by` fois plus raide (0,6 = plus souple, 1,7 = plus ferme).
    pub fn stiffen(&mut self, by: f32) {
        let by = by.clamp(0.25, 4.0);
        // La fréquence d'un ressort croît comme la racine de sa raideur.
        self.spring_front *= by.sqrt();
        self.spring_rear *= by.sqrt();
        self.antiroll_front *= by;
        self.antiroll_rear *= by;
        self.suspension_travel /= by.sqrt();
    }
}

impl CarParams {
    /// Ressorts d'une voiture arcade : ceux d'une berline, plus ou moins souples
    /// (`body_lean`).
    #[must_use]
    pub fn body_springs(&self) -> Springs {
        let car = RealCarParams::default().body_springs();
        let soft = self.body_lean.max(0.0);
        // Deux fois plus souple = deux fois plus d'angle, et un rebond plus lent.
        let slower = soft.clamp(0.25, 4.0).sqrt();
        Springs {
            pitch: car.pitch * soft,
            roll: car.roll * soft,
            beat: car.beat.map(|b| b / slower),
            ..car
        }
    }
}

/// Assiette d'une caisse, déduite de son mouvement.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sway {
    /// Tangage (rad, positif = nez en l'air) et sa vitesse.
    pitch: [f32; 2],
    /// Roulis (rad, positif = côté droit en l'air) et sa vitesse.
    roll: [f32; 2],
    velocity: Option<Vec2>,
    acceleration: Vec2,
}

impl Sway {
    /// Avance de `dt` secondes : la voiture, tournée vers `yaw` (rad), s'est déplacée de
    /// `moved` (m). Sans effet sur ce qui n'est pas une voiture.
    pub fn advance(&mut self, params: &VehicleParams, moved: Vec3, yaw: f32, dt: f32) {
        let springs = match params {
            VehicleParams::Car(p) => p.body_springs(),
            VehicleParams::RealCar(p) => p.body_springs(),
            _ => return,
        };
        if !(dt > 0.0 && dt < GAP && moved.is_finite()) {
            // Image isolée, ou retour après une longue absence : la pose reste.
            if dt >= GAP {
                *self = Self::default();
            }
            return;
        }
        let now = Vec2::new(moved.x, moved.z) / dt;
        let blend = 1.0 - (-dt / SMOOTH).exp();
        let old = self.velocity.unwrap_or(now);
        let velocity = old + (now - old) * blend;
        self.velocity = Some(velocity);
        self.acceleration += ((velocity - old) / dt - self.acceleration) * blend;
        let (sin, cos) = yaw.sin_cos();
        let push = self.acceleration.clamp_length_max(MOST);
        let ahead = push.dot(Vec2::new(-sin, -cos));
        let right = push.dot(Vec2::new(cos, -sin));
        let steps = (dt / STEP).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            let axes = [
                (&mut self.pitch, ahead * springs.pitch, springs.beat[0]),
                (&mut self.roll, right * springs.roll, springs.beat[1]),
            ];
            for ([angle, rate], target, beat) in axes {
                let pull = beat * beat * (target - *angle) - 2.0 * springs.damping * beat * *rate;
                *rate += pull * h;
                *angle += *rate * h;
            }
        }
    }

    /// Tangage et roulis (rad).
    #[must_use]
    pub fn angles(&self) -> [f32; 2] {
        [self.pitch[0], self.roll[0]]
    }

    /// Rotation à appliquer à la caisse, dans son repère.
    #[must_use]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_rotation_x(self.pitch[0]) * Mat4::from_rotation_z(self.roll[0])
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Fait suivre `speed(t)` et `turn(t)` à une voiture vue par le réseau : une place toutes
    /// les 50 ms, arrondie au centimètre, reliée tout droit à 60 images par seconde.
    fn watch(
        params: &VehicleParams,
        seconds: f32,
        speed: impl Fn(f32) -> f32,
        turn: f32,
    ) -> [f32; 2] {
        let (mut at, mut yaw) = (Vec3::ZERO, 0.0_f32);
        let mut places = vec![(at, yaw)];
        let round = |p: Vec3| (p * 100.0).round() / 100.0;
        for tick in 0..(seconds * 20.0) as u32 {
            for k in 0..10 {
                let v = speed((tick as f32 + k as f32 / 10.0) / 20.0);
                yaw += turn / 200.0;
                at += Vec3::new(-yaw.sin(), 0.0, -yaw.cos()) * v / 200.0;
            }
            places.push((round(at), yaw));
        }
        let mut sway = Sway::default();
        let mut last = places[0].0;
        for image in 1..(seconds * 60.0) as usize {
            let t = image as f32 / 3.0;
            let (i, f) = ((t as usize).min(places.len() - 2), t.fract());
            let (a, b) = (places[i], places[i + 1]);
            let here = a.0.lerp(b.0, f);
            sway.advance(params, here - last, a.1 + (b.1 - a.1) * f, 1.0 / 60.0);
            last = here;
        }
        sway.angles().map(f32::to_degrees)
    }

    #[test]
    fn a_car_seen_online_dives_squats_and_rolls() {
        let car = VehicleParams::RealCar(RealCarParams::default());
        let [dive, _] = watch(&car, 2.0, |t| 30.0 - 8.0 * t, 0.0);
        assert!((-2.4..-1.0).contains(&dive), "freinage : {dive}°");
        let [squat, _] = watch(&car, 2.0, |t| 4.0 * t, 0.0);
        assert!((0.4..1.4).contains(&squat), "accélération : {squat}°");
        // Virage à gauche : la caisse penche à droite, son côté droit descend.
        let [_, roll] = watch(&car, 3.0, |_| 20.0, 0.4);
        assert!((-3.0..-1.5).contains(&roll), "virage à gauche : {roll}°");
        let [pitch, roll] = watch(&car, 3.0, |_| 25.0, 0.0);
        assert!(pitch.abs() < 0.3 && roll.abs() < 0.3, "{pitch}° {roll}°");
    }

    #[test]
    fn stiffer_cars_lean_less_and_a_rigid_one_not_at_all() {
        let lean = |name: &str| RealCarParams::preset(name).unwrap().body_springs();
        let (sport, family, big) = (lean("sportive"), lean("berline"), lean("muscle"));
        assert!(sport.roll < family.roll && family.roll < big.roll);
        assert!(sport.pitch < family.pitch && family.pitch < big.pitch);
        let rigid = CarParams {
            body_lean: 0.0,
            ..CarParams::default()
        };
        let rigid = VehicleParams::Car(rigid);
        assert_eq!(watch(&rigid, 1.0, |t| 20.0 - 9.0 * t, 0.0), [0.0; 2]);
    }

    #[test]
    fn a_long_gap_or_a_still_image_is_harmless() {
        let car = VehicleParams::Car(CarParams::default());
        let mut sway = Sway::default();
        sway.advance(&car, Vec3::Z * 3.0, 0.0, 0.0);
        sway.advance(&car, Vec3::NAN, 0.0, 0.01);
        sway.advance(&car, Vec3::Z * 3.0, 0.0, -0.1);
        assert_eq!(sway, Sway::default());
        sway.advance(&car, Vec3::Z * 0.3, 0.0, 0.016);
        sway.advance(&car, Vec3::Z * 90.0, 0.0, 3.0);
        assert_eq!(sway, Sway::default());
    }
}
