//! Trains : une file de véhicules sur une voie, reliés par des attelages qui ont du jeu.
//!
//! - Chaque véhicule a sa masse et avance le long de la voie ; un attelage est un ressort
//!   amorti qui ne travaille qu'une fois son jeu rattrapé, d'où les secousses au démarrage.
//! - Frein à air : la dépression court dans la conduite à [`BRAKE_WAVE`] m/s, puis chaque
//!   cylindre se remplit. La queue freine donc après la tête.
//! - Résistance : roulement, air, courbes (formule de Röckl) et pente.
//! - Vent : il freine ou pousse, et appuie sur le flanc ; avec la force centrifuge, il peut
//!   coucher un véhicule léger.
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
    /// Cx × surface de face (m²).
    pub drag: f32,
    /// Cx × surface de côté (m²).
    pub side: f32,
    /// Hauteur au-dessus du rail où le vent appuie sur le flanc (m).
    pub press: f32,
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
    /// Voies où roule encore l'arrière du train, de la plus récente à la plus ancienne.
    pub links: [Link; MAX_TURNOUTS],
    /// Véhicules.
    pub cars: [CarOnRail; MAX_CARS],
}

/// Aiguillages franchis sous un même train, au plus.
pub const MAX_TURNOUTS: usize = 4;

/// Aiguillage que le train est en train de franchir.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    /// Voie de l'arrière ([`Rail::id`]), 0 = pas d'aiguillage.
    pub rail: u32,
    /// Le train y avance vers les abscisses décroissantes.
    pub backward: bool,
    /// Abscisse de l'aiguille sur la voie de devant (m).
    pub join: f32,
    /// Abscisse de l'aiguille sur la voie de l'arrière (m).
    pub left: f32,
}

/// Tronçon de voie sous le train.
struct Stretch<'a> {
    rail: &'a Rail,
    way: f32,
    /// Abscisse du bout avant (m).
    front: f32,
    /// Longueur jusqu'à l'aiguille (m) ; infinie pour le dernier.
    run: f32,
}

/// Chemin suivi par le train, mesuré vers l'arrière depuis l'attelage avant.
struct Route<'a>(Vec<Stretch<'a>>);

fn way_of(backward: bool) -> f32 {
    if backward { -1.0 } else { 1.0 }
}

/// Longueur parcourue entre l'aiguille `join` et `front`. Négative : revenu en deçà.
fn run_from(rail: &Rail, way: f32, front: f32, join: f32) -> f32 {
    let d = way * (front - join);
    if rail.closed {
        let d = d.rem_euclid(rail.length);
        // Le train vient de repasser l'aiguille en reculant.
        if d > rail.length - 10.0 {
            d - rail.length
        } else {
            d
        }
    } else {
        d
    }
}

impl<'a> Route<'a> {
    fn new(rails: &'a [Arc<Rail>], s: &RailState) -> Option<Self> {
        let find = |id: u32| rails.iter().find(|r| r.id == id).map(AsRef::as_ref);
        let mut out = vec![Stretch {
            rail: find(s.rail)?,
            way: way_of(s.backward),
            front: s.at,
            run: f32::INFINITY,
        }];
        for link in s.links.iter().take_while(|l| l.rail != 0) {
            // Voie retirée de la scène : l'arrière reste dans le prolongement.
            let (Some(rail), Some(last)) = (find(link.rail), out.last_mut()) else {
                break;
            };
            last.run = run_from(last.rail, last.way, last.front, link.join);
            out.push(Stretch {
                rail,
                way: way_of(link.backward),
                front: link.left,
                run: f32::INFINITY,
            });
        }
        Some(Self(out))
    }

    /// Tronçon à `back` mètres derrière l'attelage avant, et distance depuis son bout avant.
    fn stretch(&self, back: f32) -> (&Stretch<'a>, f32) {
        let mut left = back;
        for (i, t) in self.0.iter().enumerate() {
            if left <= t.run || i + 1 == self.0.len() {
                return (t, left);
            }
            left -= t.run;
        }
        (&self.0[0], back)
    }

    fn at(&self, back: f32) -> Vec3 {
        let (t, d) = self.stretch(back);
        t.rail.at(t.front - t.way * d)
    }

    /// Direction de marche.
    fn tangent(&self, back: f32) -> Vec3 {
        (self.at(back - 0.5) - self.at(back + 0.5)).normalize_or(Vec3::NEG_Z)
    }

    /// Courbure (1/m), positive quand la voie tourne à gauche dans le sens de la marche.
    fn curvature(&self, back: f32) -> f32 {
        const REACH: f32 = 6.0;
        let flat = |d: f32| self.tangent(d).with_y(0.0);
        let (a, b) = (flat(back + REACH), flat(back - REACH));
        a.cross(b).y.atan2(a.dot(b)) / (2.0 * REACH)
    }

    fn gauge(&self) -> f32 {
        self.0[0].rail.gauge
    }
}

/// Ce que demande le mécanicien.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrainInput {
    /// Traction (−1 à 1, négatif : marche arrière).
    pub gas: f32,
    /// Frein (0 à 1).
    pub brake: f32,
    /// Côté choisi au prochain aiguillage : 1 à gauche, −1 à droite, 0 comme il est posé.
    pub hand: i8,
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

    /// Vent de travers (m/s) qui couche le premier véhicule à céder, en ligne droite, à `speed`
    /// m/s. En roulant, l'air de la marche s'ajoute au vent et appuie plus fort.
    #[must_use]
    pub fn overturn_wind(&self, speed: f32, gauge: f32) -> f32 {
        let need = |c: &RailCar| {
            // ½ρ S V·w h = m g e/2, avec V² = v² + w².
            let k = c.mass * GRAVITY * gauge / (AIR_DENSITY * c.side.max(1e-3) * c.press.max(0.1));
            let v2 = speed * speed;
            (0.5 * ((v2 * v2 + 4.0 * k * k).sqrt() - v2)).sqrt()
        };
        self.cars.iter().map(need).fold(f32::MAX, f32::min)
    }

    /// Position et orientation du véhicule `i`, dont l'attelage avant est `back` mètres derrière
    /// la tête du train.
    fn pose(&self, i: usize, route: &Route<'_>, back: f32, tipped: f32) -> (Vec3, Quat) {
        let c = &self.cars[i];
        let point = |z: f32| route.at(back + z - c.ends[0]);
        let (front, back) = (point(c.bogies[0]), point(c.bogies[1]));
        let ahead = (front - back).normalize_or(Vec3::NEG_Z);
        let right = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(ahead);
        let q = Quat::from_mat3(&Mat3::from_cols(right, up, -ahead)).normalize();
        // Couché, il pivote autour du rail extérieur.
        let pivot = right * (-tipped.signum() * 0.5 * route.gauge());
        let lie = Quat::from_axis_angle(-ahead, tipped);
        let foot = q * Vec3::new(0.0, c.ground, c.bogies[0]);
        let at = front - foot;
        if tipped == 0.0 {
            return (at, q);
        }
        let hinge = front + pivot;
        (hinge + lie * (at - hinge), (lie * q).normalize())
    }

    /// Positions et orientations de tous les véhicules ; vide si la voie n'existe plus.
    #[must_use]
    pub fn poses(&self, rails: &[Arc<Rail>], s: &RailState) -> Vec<(Vec3, Quat)> {
        let Some(route) = Route::new(rails, s) else {
            return Vec::new();
        };
        let mut back = 0.0;
        (0..self.cars.len())
            .map(|i| {
                if i > 0 {
                    let gap = f32::from(s.cars[i].gap) * 1e-4;
                    back += self.cars[i - 1].length() + gap;
                }
                self.pose(i, &route, back, s.tipped)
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

    /// Retrouve la place d'un train vu de loin : `known` est la voie de sa tête quand il
    /// franchit un aiguillage, `shown` donne alors les voies de l'arrière.
    pub(super) fn seen(
        &self,
        rails: &[Arc<Rail>],
        known: Option<&Arc<Rail>>,
        position: Vec3,
        rotation: Quat,
        shown: &RailState,
    ) -> Option<RailState> {
        let mut state = if let Some(rail) = known {
            let c = self.cars.first()?;
            let middle = 0.5 * (c.bogies[0] + c.bogies[1]);
            let (s, _) = rail.nearest(position + rotation * Vec3::new(0.0, c.ground, middle));
            RailState {
                rail: rail.id,
                backward: shown.backward,
                at: s + way_of(shown.backward) * (middle - c.ends[0]),
                links: shown.links,
                ..RailState::default()
            }
        } else {
            self.place(rails, position, rotation)?
        };
        state.tipped = shown.tipped;
        Some(state)
    }

    /// Avance le train de `dt` secondes. `speed` : vitesse de la locomotive dans son sens de
    /// marche (m/s). Renvoie l'état, la vitesse et la plus grande force d'attelage (N). Sans
    /// voie connue, rien ne bouge. `wind` : vent (m/s) en un point du monde.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &self,
        rails: &[Arc<Rail>],
        s: &RailState,
        speed: f32,
        input: &TrainInput,
        wind: &dyn Fn(Vec3) -> Vec3,
        dt: f32,
    ) -> (RailState, f32, f32) {
        let n = self.cars.len().min(MAX_CARS);
        let mut next = *s;
        let route = Route::new(rails, s);
        let (Some(route), true) = (route, n > 0) else {
            return (next, 0.0, 0.0);
        };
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
        let mut back = 0.0;
        let mut slope = vec![0.0f32; n];
        let mut bend = vec![0.0f32; n];
        // Vent dans le sens de la marche, et vers la gauche.
        let mut gust = vec![(0.0f32, 0.0f32); n];
        for i in 0..n {
            if i > 0 {
                back += self.cars[i - 1].length() + gap[i];
            }
            let middle = back + 0.5 * self.cars[i].length();
            let ahead = route.tangent(middle);
            slope[i] = ahead.y;
            let air = wind(route.at(middle) + Vec3::Y * self.cars[i].press);
            let left = Vec3::Y.cross(ahead).normalize_or_zero();
            gust[i] = (air.dot(ahead), air.dot(left));
            let k = route.curvature(middle);
            let radius = 1.0 / k.abs().max(1e-6);
            bend[i] = curve_resistance(radius);
            // Moment qui le couche vers la gauche : vent sur le flanc, moins force centrifuge.
            let c = &self.cars[i];
            let (along, across) = gust[i];
            let flow = (v[i] - along).hypot(across);
            let push = 0.5 * AIR_DENSITY * c.side * flow * across * c.press
                - c.mass * v[i] * v[i] * k * c.cg_height;
            if push.abs() > c.mass * GRAVITY * 0.5 * route.gauge() && next.tipped == 0.0 {
                next.tipped = push.signum() * 1e-3;
            }
        }
        let long = back + self.cars[n - 1].length();
        // Heurtoirs : distance qui reste devant la tête et derrière la queue.
        let room = |t: &Stretch<'_>, d: f32, way: f32| {
            let s = t.front - t.way * d;
            if t.rail.goes_on(way) {
                f32::INFINITY
            } else if way > 0.0 {
                t.rail.length - s
            } else {
                s
            }
        };
        let head_room = room(&route.0[0], 0.0, route.0[0].way);
        let (last, d) = route.stretch(long);
        let tail_room = room(last, d, -last.way);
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
            // Heurtoirs aux deux bouts.
            for (i, over, side) in [
                (0, moved - head_room, 1.0),
                (n - 1, -moved - tail_room, -1.0),
            ] {
                if over > 0.0 {
                    let m = self.cars[i].mass;
                    force[i] -= side * m * (60.0 * over + 8.0 * (v[i] * side).max(0.0));
                }
            }
            for i in 0..n {
                let c = &self.cars[i];
                let weight = c.mass * GRAVITY;
                let mut hold = Self::full_brake(c) * brake[i] + weight * (ROLLING + bend[i]);
                if next.tipped != 0.0 {
                    hold += 0.4 * weight;
                }
                let met = v[i] - gust[i].0;
                let air = 0.5 * AIR_DENSITY * c.drag * met * met.hypot(gust[i].1);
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
        let longer: f32 = (1..n)
            .map(|i| gap[i] - f32::from(s.cars[i].gap) * 1e-4)
            .sum();
        follow(rails, &mut next, moved, (long, long + longer), input.hand);
        // Ce que l'arrondi des vitesses ôte ou ajoute, rendu à tout le train : sans cela, une
        // force faible et constante se perdrait en partie à chaque pas.
        let (head, mut lost) = (v[0], 0.0);
        for i in 0..n {
            let round = |x: f32, scale: f32| {
                (x * scale)
                    .round()
                    .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
            };
            let part = |x: f32| (x.clamp(0.0, 1.0) * 65_535.0).round() as u16;
            let speed = round(v[i] - head, 1e3);
            lost += self.cars[i].mass * (v[i] - head - f32::from(speed) * 1e-3);
            next.cars[i] = CarOnRail {
                gap: round(gap[i], 1e4),
                speed,
                pipe: part(pipe[i]),
                brake: part(brake[i]),
            };
        }
        (next, head + lost / self.mass(), most)
    }
}

/// Avance la tête de `moved` mètres et choisit les voies aux aiguillages. `long` : longueur du
/// train avant et après le pas ; `hand` : voir [`TrainInput::hand`].
fn follow(rails: &[Arc<Rail>], s: &mut RailState, moved: f32, long: (f32, f32), hand: i8) {
    let find = |id: u32| rails.iter().find(|r| r.id == id).map(AsRef::as_ref);
    let count = |s: &RailState| s.links.iter().take_while(|l| l.rail != 0).count();
    // Tête, en avant : la voie quittée passe sous l'arrière.
    let mut left = moved;
    while let Some(rail) = find(s.rail) {
        let way = way_of(s.backward);
        let taken = if left > 0.0 {
            rail.turnout(s.at, way, left, hand)
        } else {
            None
        };
        let Some((d, join)) = taken else {
            s.at += way * left;
            break;
        };
        s.links.rotate_right(1);
        s.links[0] = Link {
            rail: s.rail,
            backward: s.backward,
            join: join.to_at,
            left: join.at,
        };
        (s.rail, s.backward, s.at) = (join.to, join.to_way < 0.0, join.to_at);
        left -= d;
    }
    // Tête, en arrière : elle retourne sur la voie d'où elle venait.
    while let (Some(rail), true) = (find(s.rail), s.links[0].rail != 0) {
        let link = s.links[0];
        let run = run_from(rail, way_of(s.backward), s.at, link.join);
        if run >= 0.0 {
            break;
        }
        (s.rail, s.backward) = (link.rail, link.backward);
        s.at = link.left + way_of(link.backward) * run;
        s.links.rotate_left(1);
        s.links[MAX_TURNOUTS - 1] = Link::default();
    }
    if let Some(rail) = find(s.rail)
        && rail.closed
    {
        s.at = rail.wrap(s.at);
    }
    // Queue : elle quitte les voies dépassées, ou choisit la sienne en reculant.
    let Some(route) = Route::new(rails, s) else {
        return;
    };
    let mut before = 0.0;
    for (k, t) in route.0.iter().enumerate() {
        if before + t.run > long.1 {
            for link in s.links.iter_mut().skip(k) {
                *link = Link::default();
            }
            break;
        }
        before += t.run;
    }
    let mut back = (long.1 - long.0) - moved;
    let Some(route) = Route::new(rails, s) else {
        return;
    };
    let (mut last, d) = route.stretch(long.1);
    let mut from = last.front - last.way * (d - back.max(0.0));
    let mut other;
    while back > 0.0 && count(s) < MAX_TURNOUTS {
        let Some((d, join)) = last.rail.turnout(from, -last.way, back, hand) else {
            break;
        };
        let Some(rail) = find(join.to) else {
            break;
        };
        let k = count(s);
        s.links[k] = Link {
            rail: join.to,
            backward: join.to_way > 0.0,
            join: join.at,
            left: join.to_at,
        };
        back -= d;
        from = join.to_at;
        other = Stretch {
            rail,
            way: -join.to_way,
            front: join.to_at,
            run: f32::INFINITY,
        };
        last = &other;
    }
}

#[cfg(test)]
mod tests {
    use super::super::rail::RailTrack;
    use super::*;

    const DT: f32 = 0.05;

    fn calm(_: Vec3) -> Vec3 {
        Vec3::ZERO
    }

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
            side: 0.0,
            press: 2.0,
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

    fn straight(length: f32, rise: f32) -> [Arc<Rail>; 1] {
        let end = Vec3::new(0.0, rise, -length);
        let track = RailTrack::new(vec![Vec3::ZERO, end * 0.5, end], false, 1.435);
        [Arc::new(Rail::new(
            &track.unwrap_or_else(|e| panic!("{e}")),
        ))]
    }

    fn on(t: &Train, rails: &[Arc<Rail>], at: f32) -> RailState {
        let mut s = RailState {
            rail: rails[0].id,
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
                hand: 0,
            };
            let mut time = 0.0;
            let mut force = 0.0f32;
            while v > 0.01 && time < 300.0 {
                let f;
                (s, v, f) = t.step(&rail, &s, v, &stop, &calm, DT);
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
            hand: 0,
        };
        let mut started = [0.0f32; 21];
        for k in 0..1200 {
            (s, v, _) = t.step(&rail, &s, v, &pull, &calm, DT);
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
        let track = RailTrack::new(points, true, 1.435).unwrap_or_else(|e| panic!("{e}"));
        let rail = [Arc::new(Rail::new(&track))];
        assert!((rail[0].length / (std::f32::consts::TAU * 200.0) - 1.0).abs() < 0.01);
        let radius = 1.0 / rail[0].curvature(300.0).abs();
        assert!((radius / 200.0 - 1.0).abs() < 0.05, "{radius}");
        let t = train(3);
        let limit = t.overturn_speed(200.0, 1.435);
        let run = |speed: f32| {
            let mut s = on(&t, &rail, 400.0);
            let mut v = speed;
            for _ in 0..40 {
                (s, v, _) = t.step(&rail, &s, v, &TrainInput::default(), &calm, DT);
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
                (s, v, _) = t.step(&rail, &s, v, &input, &calm, DT);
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
            hand: 0,
        });
        assert!(held.abs() < 0.01, "{held}");
    }

    /// Voie droite et voie déviée à gauche, qui la rejoint plus loin.
    fn siding(switched: bool) -> Vec<Arc<Rail>> {
        let main = vec![Vec3::ZERO, Vec3::new(0.0, 0.0, -1500.0)];
        let side = [
            (0.0, -400.0),
            (0.0, -412.0),
            (-5.0, -470.0),
            (-8.0, -520.0),
            (-8.0, -900.0),
            (-5.0, -950.0),
            (0.0, -1008.0),
            (0.0, -1020.0),
        ]
        .map(|(x, z)| Vec3::new(x, 0.0, z));
        let mut rails: Vec<Rail> = [main, side.to_vec()]
            .into_iter()
            .map(|p| RailTrack::new(p, false, 1.435).unwrap_or_else(|e| panic!("{e}")))
            .map(|t| Rail::new(&t))
            .collect();
        super::super::rail::connect(&mut rails, &[[false; 2], [switched; 2]]);
        rails.into_iter().map(Arc::new).collect()
    }

    /// Avance ou recule jusqu'à `until`, en vérifiant que la rame reste entière.
    fn ride(
        t: &Train,
        rails: &[Arc<Rail>],
        s: &mut RailState,
        speed: f32,
        hand: i8,
        until: impl Fn(&[(Vec3, Quat)]) -> bool,
    ) {
        let input = TrainInput {
            hand,
            ..TrainInput::default()
        };
        let mut last = t.poses(rails, s);
        for _ in 0..3000 {
            (*s, _, _) = t.step(rails, s, speed, &input, &calm, DT);
            let now = t.poses(rails, s);
            for (k, (a, b)) in last.iter().zip(&now).enumerate() {
                let moved = a.0.distance(b.0);
                assert!(
                    (moved - speed.abs() * DT).abs() < 0.12,
                    "véhicule {k} : {moved} m en un pas"
                );
                assert!(a.1.angle_between(b.1) < 0.05, "véhicule {k} : à-coup");
            }
            for (k, pair) in now.windows(2).enumerate() {
                let gap = pair[0].0.distance(pair[1].0);
                let wanted = 0.5 * (t.cars[k].length() + t.cars[k + 1].length());
                assert!((gap - wanted).abs() < 0.2, "attelage {k} : {gap} m");
            }
            if until(&now) {
                return;
            }
            last = now;
        }
        panic!("jamais arrivé : {:?}", last[0]);
    }

    #[test]
    fn a_whole_train_follows_the_switch() {
        let t = train(8);
        // Vers la gauche : la voie déviée est du côté des x négatifs.
        for (switched, hand, side) in [
            (false, 0, false),
            (true, 0, true),
            (false, 1, true),
            (true, -1, false),
        ] {
            let rails = siding(switched);
            let mut s = on(&t, &rails, 350.0);
            ride(&t, &rails, &mut s, 15.0, hand, |p| p[8].0.z < -600.0);
            let xs: Vec<f32> = t.poses(&rails, &s).iter().map(|p| p.0.x).collect();
            assert!(
                xs.iter()
                    .all(|x| (*x < -7.5) == side && (*x > -0.1) != side),
                "{switched} {hand} : {xs:?}"
            );
            assert_eq!(s.links, [Link::default(); MAX_TURNOUTS]);
            // Au bout de la voie déviée, il retrouve la voie principale.
            ride(&t, &rails, &mut s, 15.0, 0, |p| p[8].0.z < -1100.0);
            assert_eq!(s.rail, rails[0].id);
            assert!(t.poses(&rails, &s).iter().all(|p| p.0.x.abs() < 0.05));
            // Et il revient en marche arrière par la voie posée.
            ride(&t, &rails, &mut s, -10.0, 0, |p| p[0].0.z > -700.0);
            let x = t.poses(&rails, &s)[0].0.x;
            assert_eq!(x < -7.5, switched, "{x}");
            ride(&t, &rails, &mut s, -10.0, 0, |p| p[0].0.z > -300.0);
            assert_eq!(s.rail, rails[0].id);
        }
    }

    #[test]
    fn a_train_that_stops_on_the_switch_goes_back_the_way_it_came() {
        let (t, rails) = (train(8), siding(true));
        let mut s = on(&t, &rails, 350.0);
        ride(&t, &rails, &mut s, 12.0, 0, |p| p[0].0.z < -480.0);
        assert_eq!((s.rail, s.links[0].rail), (rails[1].id, rails[0].id));
        ride(&t, &rails, &mut s, -12.0, 0, |p| p[0].0.z > -300.0);
        assert_eq!((s.rail, s.links[0].rail), (rails[0].id, 0));
    }

    #[test]
    fn a_side_wind_lays_down_an_empty_wagon_at_the_computed_speed() {
        let rail = straight(4000.0, 0.0);
        let mut t = train(3);
        // Wagon couvert vide : 14 t, 14 m sur 3 m de haut.
        t.cars[2] = RailCar {
            mass: 14_000.0,
            side: 42.0,
            press: 2.6,
            ..t.cars[2]
        };
        let run = |speed: f32, wind: f32| {
            let mut s = on(&t, &rail, 1000.0);
            let mut v = speed;
            for _ in 0..40 {
                (s, v, _) = t.step(
                    &rail,
                    &s,
                    v,
                    &TrainInput::default(),
                    &|_| Vec3::X * wind,
                    DT,
                );
            }
            s.tipped
        };
        let mut last = f32::MAX;
        for speed in [0.0, 22.2, 33.3] {
            let limit = t.overturn_wind(speed, 1.435);
            println!(
                "à {:.0} km/h : {:.0} km/h de vent",
                speed * 3.6,
                limit * 3.6
            );
            assert_eq!(run(speed, 0.96 * limit), 0.0);
            // Vers la droite, puis vers la gauche.
            assert!(run(speed, 1.04 * limit) < -1.0);
            assert!(run(speed, -1.04 * limit) > 1.0);
            assert!(limit < last);
            last = limit;
        }
    }

    #[test]
    fn a_head_wind_slows_a_train_as_much_as_its_drag_says() {
        let rail = straight(4000.0, 0.0);
        let t = train(5);
        let run = |wind: f32| {
            let (mut s, mut v) = (on(&t, &rail, 1000.0), 25.0);
            for _ in 0..200 {
                (s, v, _) = t.step(
                    &rail,
                    &s,
                    v,
                    &TrainInput::default(),
                    &|_| Vec3::Z * wind,
                    DT,
                );
            }
            // Vitesse d'ensemble : les attelages ont du jeu.
            let spread: f32 = (t.cars.iter().zip(&s.cars))
                .map(|(c, now)| c.mass * f32::from(now.speed) * 1e-3)
                .sum();
            v + spread / t.mass()
        };
        let (still, head, tail) = (run(0.0), run(15.0), run(-15.0));
        let drag: f32 = t.cars.iter().map(|c| c.drag).sum();
        let law = 0.5 * AIR_DENSITY * drag * (40.0f32.powi(2) - 25.0f32.powi(2)) * 10.0
            / (t.mass() * ROTATING);
        assert!(
            ((still - head) / law - 1.0).abs() < 0.05,
            "{} {law}",
            still - head
        );
        assert!(tail > still);
        // Arrêté, ses frottements le tiennent : le vent ne le fait pas partir.
        let s = on(&t, &rail, 1000.0);
        let (_, v, _) = t.step(
            &rail,
            &s,
            0.0,
            &TrainInput::default(),
            &|_| Vec3::Z * 10.0,
            DT,
        );
        assert_eq!(v, 0.0);
    }
}
