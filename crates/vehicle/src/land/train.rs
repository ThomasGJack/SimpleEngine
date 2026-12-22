//! Trains : une file de véhicules sur une voie, reliés par des attelages qui ont du jeu.
//!
//! - Chaque véhicule a sa masse et avance le long de la voie ; un attelage est un ressort
//!   amorti qui ne travaille qu'une fois son jeu rattrapé, d'où les secousses au démarrage.
//! - Frein à air : la dépression court dans la conduite à [`BRAKE_WAVE`] m/s, puis chaque
//!   cylindre se remplit. La queue freine donc après la tête.
//! - Résistance : roulement, air, courbes (formule de Röckl) et pente.
//! - Adhérence de la locomotive : formule de Curtius et Kniffler.
//!
//! [`Train::stopping_distance`] est la distance calculée à la main que les tests comparent à
//! la simulation.

use std::sync::Arc;

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::rail::Rail;
use crate::physics::GRAVITY;
use crate::real::params::AIR_DENSITY;

/// Véhicules d'un train, locomotive comprise, au plus.
pub const MAX_CARS: usize = 32;
/// Vitesse de propagation du freinage dans la conduite générale (m/s).
pub const BRAKE_WAVE: f32 = 250.0;
/// Petit pas (s).
const SUBSTEP: f32 = 0.0025;
/// Masse apparente des essieux qui tournent.
const ROTATING: f32 = 1.05;
/// Roulement acier sur acier (part du poids).
const ROLLING: f32 = 0.0015;
/// Distance (m) à laquelle un train se pose sur une voie.
const REACH: f32 = 4.0;

/// Un véhicule du train. Les longueurs sont dans le repère de son plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RailCar {
    /// Masse (kg).
    pub mass: f32,
    /// Attelages avant et arrière (z, en m).
    pub ends: [f32; 2],
    /// Pivots des bogies avant et arrière (z, en m).
    pub bogies: [f32; 2],
    /// Bas des roues (y, en m).
    pub ground: f32,
    /// Hauteur du centre de gravité au-dessus du rail (m).
    pub cg_height: f32,
    /// Puissance (W).
    pub power: f32,
    /// Part du poids sur les essieux moteurs.
    pub driven: f32,
    /// Effort de freinage maximal (N).
    pub brake: f32,
    /// Cx × surface (m²).
    pub drag: f32,
}

impl RailCar {
    /// Longueur entre attelages (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.ends[1] - self.ends[0]
    }
}

/// Train prêt pour la physique.
#[derive(Debug, Clone, PartialEq)]
pub struct Train {
    /// Véhicules, de la tête à la queue.
    pub cars: Vec<RailCar>,
    /// Jeu d'un attelage (m).
    pub slack: f32,
    /// Raideur d'un attelage (N/m).
    pub stiffness: f32,
    /// Durée de remplissage des cylindres de frein (s) : 4 voyageurs, 25 marchandises.
    pub fill_time: f32,
}

/// Un véhicule dans l'état du train, arrondi pour tenir dans un paquet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CarOnRail {
    /// Écartement de l'attelage de devant (0,1 mm).
    pub gap: i16,
    /// Vitesse par rapport à la locomotive (mm/s).
    pub speed: i16,
    /// Freinage demandé qui a atteint ce véhicule (sur 65 535).
    pub pipe: u16,
    /// Freinage appliqué (sur 65 535).
    pub brake: u16,
}

/// État d'un train sur sa voie.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RailState {
    /// Voie ([`Rail::id`]), 0 = pas encore posé.
    pub rail: u32,
    /// Il avance vers les abscisses décroissantes.
    pub backward: bool,
    /// Abscisse de l'attelage avant de la locomotive (m).
    pub at: f32,
    /// Commande de traction qui suit la demande (−1 à 1).
    pub gas: f32,
    /// Il a déraillé : angle de couchage (rad), positif vers la gauche.
    pub tipped: f32,
    /// Véhicules.
    pub cars: [CarOnRail; MAX_CARS],
}

/// Ce que demande le mécanicien.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrainInput {
    /// Traction (−1 à 1, négatif : marche arrière).
    pub gas: f32,
    /// Frein (0 à 1).
    pub brake: f32,
}

/// Adhérence d'un essieu moteur à `speed` m/s : Curtius et Kniffler.
#[must_use]
pub fn adhesion(speed: f32) -> f32 {
    0.161 + 7.5 / (speed.abs() * 3.6 + 44.0)
}

/// Résistance d'une courbe de `radius` mètres, en part du poids (Röckl, voie normale).
#[must_use]
pub fn curve_resistance(radius: f32) -> f32 {
    if radius >= 300.0 {
        0.65 / (radius - 55.0)
    } else {
        0.5 / (radius - 30.0).max(20.0)
    }
}

impl Train {
    /// Masse totale (kg).
    #[must_use]
    pub fn mass(&self) -> f32 {
        self.cars.iter().map(|c| c.mass).sum()
    }

    /// Longueur (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.cars.iter().map(RailCar::length).sum()
    }

    /// Effort de freinage d'un véhicule (N) : jamais plus que l'adhérence des roues.
    fn full_brake(car: &RailCar) -> f32 {
        car.brake.min(0.15 * car.mass * GRAVITY)
    }

    /// Distance d'arrêt (m) en palier droit : temps mort de la conduite, montée régulière de
    /// l'effort, puis décélération constante, résistances moyennes comprises.
    #[must_use]
    pub fn stopping_distance(&self, speed: f32) -> f32 {
        let mass = self.mass() * ROTATING;
        let force: f32 = self.cars.iter().map(Self::full_brake).sum();
        if force <= 0.0 {
            return f32::MAX;
        }
        // Retard moyen de la conduite, pondéré par l'effort de chaque véhicule.
        let (mut along, mut delay) = (0.0, 0.0);
        for c in &self.cars {
            delay += Self::full_brake(c) * along / BRAKE_WAVE;
            along += c.length();
        }
        delay /= force;
        let drag: f32 = self.cars.iter().map(|c| c.drag).sum();
        // L'air suit v² : sa moyenne pendant une décélération constante est la moitié.
        let resist = self.mass() * GRAVITY * ROLLING + 0.25 * AIR_DENSITY * drag * speed * speed;
        let (coast, full) = (resist / mass, (force + resist) / mass);
        let rise = self.fill_time;
        // Temps mort, puis effort qui monte de `coast` à `full` en `rise` secondes.
        let v1 = speed - coast * delay;
        let d1 = speed * delay - 0.5 * coast * delay * delay;
        let jerk = (full - coast) / rise.max(1e-3);
        let speed_at = |t: f32| v1 - coast * t - 0.5 * jerk * t * t;
        if speed_at(rise) <= 0.0 {
            // Arrêté avant le plein effort.
            let t = ((coast * coast + 2.0 * jerk * v1).sqrt() - coast) / jerk;
            return d1 + v1 * t - 0.5 * coast * t * t - jerk * t * t * t / 6.0;
        }
        let v2 = speed_at(rise);
        let d2 = v1 * rise - 0.5 * coast * rise * rise - jerk * rise.powi(3) / 6.0;
        d1 + d2 + v2 * v2 / (2.0 * full)
    }

    /// Vitesse (m/s) où le véhicule le plus haut se renverse dans une courbe sans dévers.
    #[must_use]
    pub fn overturn_speed(&self, radius: f32, gauge: f32) -> f32 {
        let tall = self.cars.iter().fold(0.1f32, |m, c| m.max(c.cg_height));
        (GRAVITY * radius * 0.5 * gauge / tall).sqrt()
    }

    /// Position et orientation du véhicule `i`, dont l'attelage avant est à l'abscisse `s`.
    fn pose(&self, i: usize, rail: &Rail, s: f32, way: f32, tipped: f32) -> (Vec3, Quat) {
        let c = &self.cars[i];
        let point = |z: f32| rail.at(s - way * (z - c.ends[0]));
        let (front, back) = (point(c.bogies[0]), point(c.bogies[1]));
        let ahead = (front - back).normalize_or(Vec3::NEG_Z);
        let right = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(ahead);
        let q = Quat::from_mat3(&Mat3::from_cols(right, up, -ahead)).normalize();
        // Couché, il pivote autour du rail extérieur.
        let pivot = right * (-tipped.signum() * 0.5 * rail.gauge);
        let lie = Quat::from_axis_angle(-ahead, tipped);
        let foot = q * Vec3::new(0.0, c.ground, c.bogies[0]);
        let at = front - foot;
        if tipped == 0.0 {
            return (at, q);
        }
        let hinge = front + pivot;
        (hinge + lie * (at - hinge), (lie * q).normalize())
    }

    /// Positions et orientations de tous les véhicules.
    #[must_use]
    pub fn poses(&self, rail: &Rail, s: &RailState) -> Vec<(Vec3, Quat)> {
        let way = if s.backward { -1.0 } else { 1.0 };
        let mut at = s.at;
        (0..self.cars.len())
            .map(|i| {
                if i > 0 {
                    let gap = f32::from(s.cars[i].gap) * 1e-4;
                    at -= way * (self.cars[i - 1].length() + gap);
                }
                self.pose(i, rail, at, way, s.tipped)
            })
            .collect()
    }

    /// Véhicules en file derrière la locomotive, loin de toute voie.
    #[must_use]
    pub fn in_line(&self, position: Vec3, rotation: Quat) -> Vec<(Vec3, Quat)> {
        let Some(first) = self.cars.first() else {
            return Vec::new();
        };
        let mut back = first.ends[0];
        self.cars
            .iter()
            .map(|c| {
                let at = Vec3::new(0.0, first.ground - c.ground, back - c.ends[0]);
                back += c.length();
                (position + rotation * at, rotation)
            })
            .collect()
    }

    /// Pose le train sur la voie la plus proche de sa locomotive.
    #[must_use]
    pub fn place(&self, rails: &[Arc<Rail>], position: Vec3, rotation: Quat) -> Option<RailState> {
        let c = self.cars.first()?;
        let middle = 0.5 * (c.bogies[0] + c.bogies[1]);
        let foot = position + rotation * Vec3::new(0.0, c.ground, middle);
        let (rail, (s, gap)) = rails
            .iter()
            .map(|r| (r, r.nearest(foot)))
            .min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
        if gap > REACH {
            return None;
        }
        let backward = rail.tangent(s).dot(rotation * Vec3::NEG_Z) < 0.0;
        let way = if backward { -1.0 } else { 1.0 };
        let mut at = s + way * (middle - c.ends[0]);
        if !rail.closed {
            // Tout le train tient sur la voie, si elle est assez longue.
            let (low, high) = if backward {
                (0.0, rail.length - self.length())
            } else {
                (self.length(), rail.length)
            };
            at = at.max(low.min(high)).min(high.max(low));
        }
        Some(RailState {
            rail: rail.id,
            backward,
            at,
            ..RailState::default()
        })
    }

    /// Avance le train de `dt` secondes. `speed` : vitesse de la locomotive dans son sens de
    /// marche (m/s). Renvoie l'état, la vitesse et la plus grande force d'attelage (N).
    #[must_use]
    pub fn step(
        &self,
        rail: &Rail,
        s: &RailState,
        speed: f32,
        input: &TrainInput,
        dt: f32,
    ) -> (RailState, f32, f32) {
        let n = self.cars.len().min(MAX_CARS);
        let mut next = *s;
        if n == 0 {
            return (next, 0.0, 0.0);
        }
        let way = if s.backward { -1.0 } else { 1.0 };
        let mut v: Vec<f32> = (0..n)
            .map(|i| speed + f32::from(s.cars[i].speed) * 1e-3)
            .collect();
        let mut gap: Vec<f32> = (0..n).map(|i| f32::from(s.cars[i].gap) * 1e-4).collect();
        let unit = |x: u16| f32::from(x) / 65_535.0;
        let mut pipe: Vec<f32> = (0..n).map(|i| unit(s.cars[i].pipe)).collect();
        let mut brake: Vec<f32> = (0..n).map(|i| unit(s.cars[i].brake)).collect();
        next.gas += (input.gas.clamp(-1.0, 1.0) - s.gas).clamp(-0.5 * dt, 0.5 * dt);
        if input.gas == 0.0 || input.brake > 0.0 {
            next.gas = 0.0;
        }

        // Voie sous chaque véhicule : pente, courbe et bouts.
        let mut at = s.at;
        let mut slope = vec![0.0f32; n];
        let mut bend = vec![0.0f32; n];
        for i in 0..n {
            if i > 0 {
                at -= way * (self.cars[i - 1].length() + gap[i]);
            }
            let middle = at - way * 0.5 * self.cars[i].length();
            slope[i] = rail.tangent(middle).y * way;
            let k = rail.curvature(middle);
            let radius = 1.0 / k.abs().max(1e-6);
            bend[i] = curve_resistance(radius);
            let limit = GRAVITY * 0.5 * rail.gauge / self.cars[i].cg_height;
            if v[i] * v[i] * k.abs() > limit && next.tipped == 0.0 {
                // Il verse vers l'extérieur du virage.
                next.tipped = -k.signum() * way * 1e-3;
            }
        }
        let tail = at - way * self.cars[n - 1].length();
        if next.tipped != 0.0 {
            next.tipped = (next.tipped.abs() + 1.6 * dt)
                .min(1.4)
                .copysign(next.tipped);
            next.gas = 0.0;
        }

        let steps = (dt / SUBSTEP).ceil().max(1.0);
        let h = dt / steps;
        let mut moved = 0.0f32;
        let mut most = 0.0f32;
        for _ in 0..steps as u32 {
            let mut force = vec![0.0f32; n];
            for i in 0..n {
                let c = &self.cars[i];
                // Conduite : le freinage passe d'un véhicule au suivant.
                let ahead = if i == 0 { input.brake } else { pipe[i - 1] };
                let length = if i == 0 {
                    5.0
                } else {
                    self.cars[i - 1].length()
                };
                pipe[i] += (ahead - pipe[i]) * (BRAKE_WAVE / length * h).min(1.0);
                let rate = h / self.fill_time.max(0.1);
                brake[i] += (pipe[i] - brake[i]).clamp(-2.0 * rate, rate);
                force[i] -= c.mass * GRAVITY * slope[i];
                if i == 0 || c.power > 0.0 {
                    let grip = adhesion(v[i]) * c.driven * c.mass * GRAVITY;
                    force[i] += next.gas * (c.power / v[i].abs().max(1.0)).min(grip);
                }
            }
            for i in 1..n {
                let (free, soft) = (0.5 * self.slack, self.stiffness);
                let e = gap[i];
                let stretch = e - e.clamp(-free, free);
                if stretch != 0.0 {
                    let m = self.cars[i].mass.min(self.cars[i - 1].mass);
                    let damp = 0.5 * (soft * m).sqrt();
                    let f = soft * stretch + damp * (v[i - 1] - v[i]);
                    // Un attelage tendu ne pousse pas, un tampon comprimé ne tire pas.
                    let f = if stretch > 0.0 {
                        f.max(0.0)
                    } else {
                        f.min(0.0)
                    };
                    force[i - 1] -= f;
                    force[i] += f;
                    most = most.max(f.abs());
                }
            }
            if !rail.closed {
                // Heurtoirs aux deux bouts.
                let (head, tail) = (s.at + way * moved, tail + way * moved);
                let mut stop = |i: usize, over: f32, side: f32| {
                    if over > 0.0 {
                        let m = self.cars[i].mass;
                        force[i] -= side * m * (60.0 * over + 8.0 * (v[i] * side).max(0.0));
                    }
                };
                let front_out = if way > 0.0 { head - rail.length } else { -head };
                let back_out = if way > 0.0 { -tail } else { tail - rail.length };
                stop(0, front_out, 1.0);
                stop(n - 1, back_out, -1.0);
            }
            for i in 0..n {
                let c = &self.cars[i];
                let weight = c.mass * GRAVITY;
                let mut hold = Self::full_brake(c) * brake[i] + weight * (ROLLING + bend[i]);
                if next.tipped != 0.0 {
                    hold += 0.4 * weight;
                }
                let air = 0.5 * AIR_DENSITY * c.drag * v[i] * v[i].abs();
                let mass = c.mass * ROTATING;
                let mut now = v[i] + (force[i] - air) / mass * h;
                // Les freins arrêtent sans jamais faire repartir en arrière.
                now -= (hold / mass * h).min(now.abs()).copysign(now);
                v[i] = now;
            }
            for i in 1..n {
                gap[i] += (v[i - 1] - v[i]) * h;
            }
            moved += v[0] * h;
        }
        next.at = s.at + way * moved;
        if rail.closed {
            next.at = rail.wrap(next.at);
        }
        for i in 0..n {
            let round = |x: f32, scale: f32| {
                (x * scale)
                    .round()
                    .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
            };
            let part = |x: f32| (x.clamp(0.0, 1.0) * 65_535.0).round() as u16;
            next.cars[i] = CarOnRail {
                gap: round(gap[i], 1e4),
                speed: round(v[i] - v[0], 1e3),
                pipe: part(pipe[i]),
                brake: part(brake[i]),
            };
        }
        (next, v[0], most)
    }
}

#[cfg(test)]
mod tests {
    use super::super::rail::RailTrack;
    use super::*;

    const DT: f32 = 0.05;

    fn car(mass: f32, length: f32) -> RailCar {
        RailCar {
            mass,
            ends: [-0.5 * length, 0.5 * length],
            bogies: [-0.32 * length, 0.32 * length],
            ground: -1.0,
            cg_height: 1.8,
            power: 0.0,
            driven: 0.0,
            brake: 0.09 * mass * GRAVITY,
            drag: 1.5,
        }
    }

    fn train(wagons: usize) -> Train {
        let engine = RailCar {
            power: 4.0e6,
            driven: 1.0,
            drag: 9.0,
            ..car(88_000.0, 19.0)
        };
        let mut cars = vec![engine];
        cars.extend(std::iter::repeat_n(car(60_000.0, 14.0), wagons));
        Train {
            cars,
            slack: 0.04,
            stiffness: 2.0e7,
            fill_time: 5.0,
        }
    }

    fn straight(length: f32, rise: f32) -> Rail {
        let end = Vec3::new(0.0, rise, -length);
        let track = RailTrack::new(vec![Vec3::ZERO, end * 0.5, end], false, 1.435);
        Rail::new(&track.unwrap_or_else(|e| panic!("{e}")))
    }

    fn on(t: &Train, rail: &Rail, at: f32) -> RailState {
        let mut s = RailState {
            rail: rail.id,
            at,
            ..RailState::default()
        };
        assert!(t.cars.len() <= MAX_CARS);
        s.cars[0].speed = 0;
        s
    }

    #[test]
    fn a_twenty_wagon_train_stops_where_the_formula_says() {
        let rail = straight(4000.0, 0.0);
        for (wagons, speed) in [(20, 22.2), (20, 33.3), (5, 27.8)] {
            let t = train(wagons);
            let mut s = on(&t, &rail, 1000.0);
            let mut v = speed;
            let stop = TrainInput {
                gas: 0.0,
                brake: 1.0,
            };
            let mut time = 0.0;
            let mut force = 0.0f32;
            while v > 0.01 && time < 300.0 {
                let f;
                (s, v, f) = t.step(&rail, &s, v, &stop, DT);
                force = force.max(f);
                time += DT;
            }
            let (metres, law) = (s.at - 1000.0, t.stopping_distance(speed));
            println!(
                "{wagons} wagons à {:.0} km/h : arrêt en {metres:.0} m pour {law:.0} m, {time:.0} s, attelage {:.0} kN",
                speed * 3.6,
                force / 1000.0
            );
            assert!((metres / law - 1.0).abs() < 0.05, "{metres} contre {law}");
        }
    }

    #[test]
    fn slack_runs_out_car_after_car() {
        let rail = straight(4000.0, 0.0);
        let t = train(20);
        let mut s = on(&t, &rail, 1000.0);
        let mut v = 0.0;
        let pull = TrainInput {
            gas: 0.6,
            brake: 0.0,
        };
        let mut started = [0.0f32; 21];
        for k in 0..1200 {
            (s, v, _) = t.step(&rail, &s, v, &pull, DT);
            for (i, t0) in started.iter_mut().enumerate() {
                if *t0 == 0.0 && v + f32::from(s.cars[i].speed) * 1e-3 > 0.05 {
                    *t0 = k as f32 * DT;
                }
            }
        }
        println!("départs : {started:.2?}, vitesse {:.1} km/h", v * 3.6);
        assert!(started[20] > started[10] && started[10] > started[1]);
        assert!(started[20] - started[0] > 0.5);
        // 60 s de traction : la vitesse suit l'effort, moins les résistances.
        assert!(v > 3.0, "{v}");
    }

    #[test]
    fn a_curve_taken_too_fast_derails_at_the_computed_speed() {
        let points = (0..36)
            .map(|k| {
                let a = k as f32 * std::f32::consts::TAU / 36.0;
                Vec3::new(200.0 * a.cos(), 0.0, 200.0 * a.sin())
            })
            .collect();
        let rail =
            Rail::new(&RailTrack::new(points, true, 1.435).unwrap_or_else(|e| panic!("{e}")));
        assert!((rail.length / (std::f32::consts::TAU * 200.0) - 1.0).abs() < 0.01);
        let radius = 1.0 / rail.curvature(300.0).abs();
        assert!((radius / 200.0 - 1.0).abs() < 0.05, "{radius}");
        let t = train(3);
        let limit = t.overturn_speed(200.0, 1.435);
        let run = |speed: f32| {
            let mut s = on(&t, &rail, 400.0);
            let mut v = speed;
            for _ in 0..40 {
                (s, v, _) = t.step(&rail, &s, v, &TrainInput::default(), DT);
            }
            s.tipped
        };
        println!("renversement calculé à {:.0} km/h", limit * 3.6);
        assert_eq!(run(0.93 * limit), 0.0);
        assert!(run(1.07 * limit).abs() > 1.0);
        // Les véhicules suivent la voie, sans se chevaucher.
        let s = on(&t, &rail, 400.0);
        let poses = t.poses(&rail, &s);
        for (at, _) in &poses {
            let r = Vec3::new(at.x, 0.0, at.z).length();
            assert!((r - 200.0).abs() < 0.6, "{r}");
        }
    }

    #[test]
    fn a_steep_slope_holds_only_with_the_brakes() {
        let rail = straight(3000.0, 90.0);
        let t = train(10);
        let run = |input: TrainInput| {
            let mut s = on(&t, &rail, 1000.0);
            s.cars.iter_mut().for_each(|c| {
                c.brake = (input.brake * 65_535.0) as u16;
                c.pipe = c.brake;
            });
            let mut v = 0.0;
            for _ in 0..400 {
                (s, v, _) = t.step(&rail, &s, v, &input, DT);
            }
            v
        };
        let rolling = run(TrainInput::default());
        // g × (pente − roulement) pendant 20 s.
        let law = -GRAVITY * (0.03 - ROLLING) / ROTATING * 20.0;
        assert!((rolling / law - 1.0).abs() < 0.05, "{rolling} contre {law}");
        let held = run(TrainInput {
            gas: 0.0,
            brake: 1.0,
        });
        assert!(held.abs() < 0.01, "{held}");
    }
}
