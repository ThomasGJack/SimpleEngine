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

/// Un freinage ou un virage mesuré, face à la loi du mouvement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Compared {
    /// Mesure du banc.
    pub measured: f32,
    /// Ce que donne la formule.
    pub law: f32,
}

/// Angles de la caisse sur ses ressorts (degrés).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Lean {
    /// Plongée du nez, freinage à fond.
    pub dive: f32,
    /// Nez qui se lève, pleins gaz depuis l'arrêt.
    pub squat: f32,
    /// Roulis vers l'extérieur, virage à fond.
    pub roll: f32,
}

/// Résultat complet du banc d'essai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BenchReport {
    /// Vitesse d'essai (km/h).
    pub speed_kmh: f32,
    /// Adhérence des pneus sur cette route.
    pub grip: f32,
    /// Vitesse maximale (km/h).
    pub top_speed_kmh: f32,
    /// De 0 à la vitesse d'essai (s), `None` si elle n'est pas atteinte.
    pub acceleration_s: Option<f32>,
    /// Distance d'arrêt (m) ; loi : `v² / (2 µ g)`.
    pub stop_m: Compared,
    /// Accélération latérale du virage à fond (en g) ; loi : [`Bench::ideal_corner`].
    pub corner_g: Compared,
    /// Rayon de ce virage (m) ; loi : `v² / a`, `a` étant l'accélération d'au-dessus.
    pub corner_radius_m: Compared,
    /// Caisse qui plonge, se cabre et penche, une fois l'appui établi.
    pub body_deg: Lean,
    /// Freinages de suite.
    pub repeated_stops: Vec<Stop>,
    /// Courbe du freinage : temps (s), distance (m), vitesse (km/h).
    pub brake_curve: Vec<Sample>,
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

    /// Angles de la caisse au freinage, à l'accélération et en virage, à fond depuis `kmh`.
    #[must_use]
    pub fn lean(&self, kmh: f32) -> Lean {
        // Moyenne de la 0,6e à la 1,2e seconde : l'appui est établi, la voiture roule encore.
        let mean = |mut s: VehicleState, throttle: i8, steer: i8| {
            let (mut pitch, mut roll) = (0.0, 0.0);
            for tick in 0..24 {
                s = self.advance(&s, throttle, steer);
                if tick >= 12 {
                    pitch += s.pitch / 12.0;
                    roll += s.roll / 12.0;
                }
            }
            (pitch.to_degrees(), roll.to_degrees())
        };
        Lean {
            dive: -mean(self.rolling(kmh), -1, 0).0,
            squat: mean(self.at_rest(), 1, 0).0,
            roll: mean(self.rolling(kmh), 0, 1).1.abs(),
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

    /// Tous les essais, à `kmh`, avec `stops` freinages de suite.
    #[must_use]
    pub fn report(&self, kmh: f32, stops: usize) -> BenchReport {
        let brake = self.brake(kmh);
        let corner = self.corner(kmh);
        let grip = self.grip();
        let hold = self.ideal_corner();
        let v = corner.speed_kmh / 3.6;
        BenchReport {
            speed_kmh: kmh,
            grip,
            top_speed_kmh: self.params.top_speed() * 3.6,
            acceleration_s: self.accelerate(kmh).seconds,
            stop_m: Compared {
                measured: brake.metres,
                law: self.ideal_stop(kmh),
            },
            corner_g: Compared {
                measured: corner.lateral_g,
                law: hold,
            },
            corner_radius_m: Compared {
                measured: corner.radius,
                law: v * v / (hold * GRAVITY),
            },
            body_deg: self.lean(kmh),
            repeated_stops: self.repeated_stops(kmh, stops),
            brake_curve: brake.curve,
        }
    }

    /// Distance d'arrêt (m) que donne la loi du mouvement : `v² / (2 µ g)`, avec
    /// l'adhérence du revêtement et la gomme à sa meilleure température.
    #[must_use]
    pub fn ideal_stop(&self, kmh: f32) -> f32 {
        let v = kmh / 3.6;
        v * v / (2.0 * self.grip() * GRAVITY)
    }

    /// Accélération latérale (en g) que donne la loi : µ, moins ce que coûte le report de
    /// charge `t = 2 µ h / voie` d'une roue sur l'autre, un pneu surchargé adhérant 8 %
    /// moins bien quand sa charge double.
    #[must_use]
    pub fn ideal_corner(&self) -> f32 {
        let mu = self.grip();
        let transfer = (2.0 * mu * self.params.cg_height / self.params.track).min(1.0);
        mu * (1.0 - 0.08 * transfer * transfer)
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
