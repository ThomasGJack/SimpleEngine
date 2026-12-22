//! Banc d'essai : mesure une voiture sur un sol plat, avec les mêmes entrées qu'un joueur,
//! et compare aux lois du mouvement.

use glam::Vec2;
use serde::Serialize;

use super::params::RealCarParams;
use super::sim::brake_heat_factor;
use crate::controls::drive_input;
use crate::ground::SimpleGround;
use crate::params::VehicleParams;
use crate::physics::{GRAVITY, initial_state, step};
use crate::state::VehicleState;
use crate::surface::Surface;

/// Pas du banc (s) : celui du serveur.
pub const TICK: f32 = 0.05;

/// Route d'un essai.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Road {
    /// Revêtement.
    pub surface: Surface,
    /// Eau (0 à 1).
    pub wet: f32,
    /// Neige tombée (0 à 1).
    pub snow: f32,
}

/// Un point d'une courbe : temps (s), distance (m), vitesse (km/h).
pub type Sample = [f32; 3];

/// Essai en ligne droite.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StraightRun {
    /// Durée (s), `None` si la vitesse visée n'est jamais atteinte.
    pub seconds: Option<f32>,
    /// Distance (m).
    pub metres: f32,
    /// Courbe, un point par dixième de seconde.
    pub curve: Vec<Sample>,
}

/// Virage à la limite.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Cornering {
    /// Vitesse moyenne pendant la mesure (km/h).
    pub speed_kmh: f32,
    /// Accélération latérale (en g).
    pub lateral_g: f32,
    /// Rayon parcouru (m).
    pub radius: f32,
}

/// Un freinage d'une série.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Stop {
    /// Distance d'arrêt (m).
    pub metres: f32,
    /// Température du disque avant le plus chaud (°C).
    pub disc: f32,
    /// Force restante des freins avant (1 = neufs).
    pub brakes: f32,
}

/// Banc d'une voiture.
#[derive(Debug, Clone)]
pub struct Bench {
    /// Réglages essayés.
    pub params: RealCarParams,
    /// Route.
    pub road: Road,
}

impl Bench {
    /// Banc de `params` sur `road`.
    #[must_use]
    pub fn new(params: RealCarParams, road: Road) -> Self {
        Self { params, road }
    }

    fn ground(&self) -> SimpleGround {
        SimpleGround::flat().with_surface(self.road.surface)
    }

    fn at_rest(&self) -> VehicleState {
        let params = VehicleParams::RealCar(self.params);
        let mut s = initial_state(&params, &self.ground(), Vec2::ZERO, None, 0.0);
        s.car.wet = self.road.wet;
        s.car.snow = self.road.snow;
        // Pneus déjà chauds, comme après quelques kilomètres.
        s.car.tyre_temp = [self.params.tyre_best_temp; 4];
        s
    }

    /// Voiture lancée tout droit à `kmh`, dans le bon rapport.
    #[must_use]
    pub fn rolling(&self, kmh: f32) -> VehicleState {
        self.launched(self.at_rest(), kmh)
    }

    fn launched(&self, mut s: VehicleState, kmh: f32) -> VehicleState {
        let v = kmh / 3.6;
        let (sin, cos) = s.yaw.sin_cos();
        s.velocity = glam::Vec3::new(-sin * v, 0.0, -cos * v);
        s.speed = v;
        s.car.wheel_speed = [v / self.params.wheel_radius; 4];
        s.car.haste = 1.0;
        for _ in 0..8 {
            super::engine::shift(&self.params, &mut s.car, v, false, 10.0);
        }
        s.car.shift = 0.0;
        s.car.haste = 1.0;
        s
    }

    fn advance(&self, s: &VehicleState, throttle: i8, steer: i8) -> VehicleState {
        let params = VehicleParams::RealCar(self.params);
        let input = drive_input(throttle, steer, 0);
        step(&params, s, input, &self.ground(), TICK)
    }

    /// Pleins gaz depuis l'arrêt jusqu'à `kmh`, 90 s au plus.
    #[must_use]
    pub fn accelerate(&self, kmh: f32) -> StraightRun {
        self.straight(self.at_rest(), 1, |s| s.speed * 3.6 >= kmh, 90.0)
    }

    /// Freinage à fond depuis `kmh` jusqu'à l'arrêt.
    #[must_use]
    pub fn brake(&self, kmh: f32) -> StraightRun {
        self.stop(self.rolling(kmh)).0
    }

    fn stop(&self, from: VehicleState) -> (StraightRun, VehicleState) {
        let mut last = from;
        let run = self.straight(
            from,
            -1,
            |s| {
                last = *s;
                s.speed < 0.3
            },
            120.0,
        );
        (run, last)
    }

    fn straight(
        &self,
        from: VehicleState,
        throttle: i8,
        mut done: impl FnMut(&VehicleState) -> bool,
        limit: f32,
    ) -> StraightRun {
        let mut s = from;
        let mut curve = vec![[0.0, 0.0, s.speed * 3.6]];
        let mut time = 0.0;
        for tick in 1.. {
            let next = self.advance(&s, throttle, 0);
            time += TICK;
            s = next;
            let metres = Vec2::new(
                s.position.x - from.position.x,
                s.position.z - from.position.z,
            )
            .length();
            let end = done(&s);
            if tick % 2 == 0 || end {
                curve.push([time, metres, s.speed * 3.6]);
            }
            if end || time > limit {
                return StraightRun {
                    seconds: end.then_some(time),
                    metres,
                    curve,
                };
            }
        }
        unreachable!("la boucle s'arrête à la limite de temps")
    }

    /// Virage à fond, lancé à `kmh` : mesure prise une fois l'appui établi.
    #[must_use]
    pub fn corner(&self, kmh: f32) -> Cornering {
        let mut s = self.rolling(kmh);
        let (mut speed, mut lateral) = (0.0, 0.0);
        let (from, to) = (24, 44);
        for tick in 0..to {
            // Gaz par petites touches : la vitesse reste celle demandée.
            let throttle = i8::from(s.speed * 3.6 < kmh);
            let old = Vec2::new(s.velocity.x, s.velocity.z);
            s = self.advance(&s, throttle, 1);
            if tick >= from {
                // Vitesse à laquelle la trajectoire tourne, et non la voiture : un tête-à-queue
                // n'est pas un virage.
                let new = Vec2::new(s.velocity.x, s.velocity.z);
                speed += new.length();
                lateral += new.length() * old.angle_to(new).abs() / TICK;
            }
        }
        let n = (to - from) as f32;
        let (speed, lateral) = (speed / n, (lateral / n).max(1e-3));
        Cornering {
            speed_kmh: speed * 3.6,
            lateral_g: lateral / GRAVITY,
            radius: speed * speed / lateral,
        }
    }

    /// `count` freinages de suite depuis `kmh`, la voiture repartant pleins gaz entre deux.
    #[must_use]
    pub fn repeated_stops(&self, kmh: f32, count: usize) -> Vec<Stop> {
        let mut s = self.rolling(kmh);
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let from = self.launched(s, kmh);
            let (run, end) = self.stop(from);
            let disc = end.car.brake_temp[0].max(end.car.brake_temp[1]);
            out.push(Stop {
                metres: run.metres,
                disc,
                brakes: brake_heat_factor(disc, self.params.brake_fade_temp),
            });
            s = end;
            // Relance pleins gaz : c'est elle qui laisse refroidir les freins.
            for _ in 0..1200 {
                s = self.advance(&s, 1, 0);
                if s.speed * 3.6 >= kmh {
                    break;
                }
            }
        }
        out
    }

    /// Distance d'arrêt (m) que donne la loi du mouvement : `v² / (2 µ g)`, avec
    /// l'adhérence du revêtement et la gomme à sa meilleure température.
    #[must_use]
    pub fn ideal_stop(&self, kmh: f32) -> f32 {
        let v = kmh / 3.6;
        v * v / (2.0 * self.grip() * GRAVITY)
    }

    /// Adhérence de la voiture sur cette route.
    #[must_use]
    pub fn grip(&self) -> f32 {
        let on = self
            .road
            .surface
            .grip(self.road.wet, self.road.snow, self.params.tyre_winter);
        self.params.tyre_grip * on.grip
    }
}
