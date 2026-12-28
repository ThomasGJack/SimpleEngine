//! Remorques : chaque remorque est un corps rigide en trois dimensions, accroché au véhicule
//! qui la tire par une boule ou une sellette.
//!
//! L'attelage est une liaison exacte : à chaque petit pas, les efforts des boules sont résolus
//! ensemble (une matrice 3 × 3 par attelage, en chaîne). Rien n'est ajouté pour faire osciller
//! ou plier l'ensemble : la mise en lacet d'une remorque chargée à l'arrière, la mise en
//! portefeuille au freinage et le renversement viennent des pneus et des masses.
//!
//! [`sway`] donne l'amortissement de l'oscillation par le modèle linéaire classique
//! (voiture et remorque à trois degrés de liberté) : il sert de référence et de conseil.

use glam::{EulerRot, Mat3, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::ground::Ground;
use crate::machine::Wheel;
use crate::physics::GRAVITY;
use crate::real::RealCarParams;
use crate::real::params::AIR_DENSITY;
use crate::real::sim::yaw_inertia;
use crate::real::tyre::Tyre;

/// Remorques derrière un véhicule, au plus.
pub const MAX_TRAILERS: usize = 4;
/// Vitesse (m/s) sous laquelle un glissement est rapporté à elle.
const SLIP_SPEED: f32 = 1.0;
/// Dérive (rad) où un pneu de remorque donne toute son adhérence.
pub(crate) const PEAK_ANGLE: f32 = 0.12;
/// Angle (rad) où un attelage bute, en montant ou en descendant : 25°. La norme des boules
/// demande 20° au moins.
const HITCH_PITCH: f32 = 0.436;
/// Part de l'écart d'un attelage rattrapée à chaque petit pas.
const CLOSE: f32 = 0.2;
/// Rayon (m) des disques posés aux coins d'une remorque.
const CORNER: f32 = 0.3;
/// Disques au plus le long d'une remorque pour chercher les murs.
const MAX_DISCS: usize = 12;
/// Passes entre murs et attelages, seulement quand une remorque touche un mur.
const WALL_PASSES: usize = 8;
/// Frottement d'une carrosserie contre un mur.
const WALL_FRICTION: f32 = 0.4;
/// Vitesse (m/s) la plus forte à laquelle une remorque enfoncée ressort d'un mur.
const WALL_EXIT: f32 = 1.5;

/// Remorque prête pour la physique. Les points sont dans le repère de son plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Trailer {
    /// Masse (kg).
    pub mass: f32,
    /// Inertie autour de X, Y, Z au centre de gravité (kg·m²).
    pub inertia: Vec3,
    /// Centre de gravité.
    pub cg: Vec3,
    /// Point accroché au véhicule de devant.
    pub coupling: Vec3,
    /// Point où s'accroche la remorque suivante.
    pub hook: Vec3,
    /// Roues ; `load` est la part du poids de la remorque portée au repos.
    pub wheels: Vec<(Vec3, Wheel)>,
    /// Cx × surface selon X, Y, Z (m²).
    pub drag: Vec3,
    /// Coin bas de la structure.
    pub low: Vec3,
    /// Coin haut de la structure.
    pub high: Vec3,
    /// Sellette de semi-remorque : l'attelage tient aussi le roulis.
    pub saddle: bool,
    /// Milieu de la surface où l'air appuie, dans le repère du plan.
    pub press: Vec3,
    /// Frottement de l'attelage en lacet (N·m par rad/s) : stabilisateur.
    pub damping: f32,
}

impl Trailer {
    /// Poids sur la flèche au repos, en part du poids de la remorque : 0,05 à 0,1 pour une
    /// remorque légère bien chargée, négatif si elle soulève l'attelage.
    #[must_use]
    pub fn nose_weight(&self) -> f32 {
        1.0 - self.wheels.iter().map(|(_, w)| w.load).sum::<f32>()
    }

    /// Distance (m) de l'attelage au milieu des essieux.
    #[must_use]
    pub fn drawbar(&self) -> f32 {
        let n = self.wheels.len().max(1) as f32;
        self.wheels.iter().map(|(at, _)| at.z).sum::<f32>() / n - self.coupling.z
    }

    /// Vent de travers (m/s) qui couche la remorque droite et arrêtée. Elle bascule autour de
    /// la droite qui va de l'attelage à ses roues sous le vent ; une boule ne la retient pas,
    /// une sellette reporte l'effort au sol du tracteur.
    #[must_use]
    pub fn overturn_wind(&self) -> f32 {
        let n = self.wheels.len().max(1) as f32;
        let mut foot = Vec3::new(0.0, f32::MAX, self.coupling.z + self.drawbar());
        for (at, w) in &self.wheels {
            foot.x += at.x.abs() / n;
            foot.y = foot.y.min(at.y - w.radius);
        }
        let front = if self.saddle {
            foot.with_z(self.coupling.z)
        } else {
            self.coupling
        };
        let axis = (foot - front).normalize_or(Vec3::Z);
        // Moment d'un newton de poids, puis d'un newton de vent, autour de cette droite.
        let holds = (self.cg - foot).cross(Vec3::NEG_Y).dot(axis);
        let lays = (self.press - foot).cross(Vec3::X).dot(axis);
        let side = 0.5 * AIR_DENSITY * self.drag.x.max(1e-3);
        (self.mass * GRAVITY * holds / (side * -lays).max(1e-3))
            .max(0.0)
            .sqrt()
    }

    /// Répartit le poids : l'attelage porte ce que les essieux ne portent pas.
    pub fn share_load(&mut self) {
        let bar = self.drawbar();
        let carried = if bar > 0.05 {
            ((self.cg.z - self.coupling.z) / bar).max(0.05)
        } else {
            1.0
        };
        let n = self.wheels.len().max(1) as f32;
        for (_, w) in &mut self.wheels {
            w.load = carried / n;
        }
    }
}

/// Une remorque dans l'état du véhicule.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TowState {
    /// Lacet, tangage et roulis par rapport au corps de devant (rad).
    pub turn: Vec3,
    /// Vitesse de rotation, dans le repère de la remorque (rad/s).
    pub spin: Vec3,
}

impl TowState {
    fn rotation(&self, front: Quat) -> Quat {
        front * Quat::from_euler(EulerRot::YXZ, self.turn.x, self.turn.y, self.turn.z)
    }
}

/// Position et orientation des remorques. `origin` et `rotation` : le véhicule ; `hook` : son
/// point d'attelage, dans son repère.
#[must_use]
pub fn poses(
    trailers: &[Trailer],
    states: &[TowState],
    origin: Vec3,
    rotation: Quat,
    hook: Vec3,
) -> Vec<(Vec3, Quat)> {
    let mut out = Vec::with_capacity(trailers.len());
    let (mut ball, mut front) = (origin + rotation * hook, rotation);
    for (t, s) in trailers.iter().zip(states) {
        let q = s.rotation(front);
        let at = ball - q * t.coupling;
        ball = at + q * t.hook;
        front = q;
        out.push((at, q));
    }
    out
}

/// Le véhicule qui tire, au début d'un petit pas. Tout est dans le monde sauf `inertia` et
/// `hook`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pull {
    pub com: Vec3,
    pub rotation: Quat,
    pub velocity: Vec3,
    pub omega: Vec3,
    pub mass: f32,
    pub inertia: Vec3,
    pub force: Vec3,
    pub moment: Vec3,
    /// Attelage par rapport au centre de gravité.
    pub hook: Vec3,
}

struct Body {
    com: Vec3,
    q: Quat,
    velocity: Vec3,
    omega: Vec3,
    /// Vent du lieu.
    wind: Vec3,
    inverse_mass: f32,
    inverse_inertia: Mat3,
}

#[derive(Clone, Copy)]
struct Spot {
    height: f32,
    climb: f32,
    tyre: Tyre,
}

/// Remorques pendant un pas.
pub(crate) struct Convoy<'a> {
    trailers: &'a [Trailer],
    bodies: Vec<Body>,
    spots: Vec<Vec<Spot>>,
    normals: Vec<Vec3>,
    /// Murs à portée de chaque remorque.
    walls: Vec<Vec<Wall>>,
}

/// Un disque de la carrosserie face à un mur, vu comme un plan pendant le pas.
struct Wall {
    /// Centre du disque depuis le centre de gravité, dans le repère de la remorque.
    arm: Vec3,
    /// Normale horizontale, du mur vers la remorque.
    normal: Vec3,
    /// Position du centre du disque (projetée sur la normale) quand il touche.
    touch: f32,
    /// Impulsions du petit pas : normale et frottement.
    push: f32,
    rub: f32,
}

/// Disques qui couvrent la carrosserie : une rangée de la largeur entière, et un petit à
/// chaque coin, que les grands arrondiraient.
fn discs(t: &Trailer) -> Vec<(Vec3, f32)> {
    let half = (0.5 * (t.high.x - t.low.x)).max(0.2);
    let middle = 0.5 * (t.high.x + t.low.x);
    let at = |x: f32, z: f32| Vec3::new(middle + x, t.cg.y, z);
    let (first, last) = (t.low.z + half, t.high.z - half);
    let mut out = Vec::new();
    if last > first {
        let count = (((last - first) / half).ceil() as usize + 1).clamp(2, MAX_DISCS);
        out.extend((0..count).map(|k| {
            let z = first + (last - first) * k as f32 / (count - 1) as f32;
            (at(0.0, z), half)
        }));
    } else {
        out.push((at(0.0, 0.5 * (t.low.z + t.high.z)), half));
    }
    let small = CORNER.min(half);
    let side = half - small;
    for x in [-side, side] {
        out.extend([t.low.z + small, t.high.z - small].map(|z| (at(x, z), small)));
    }
    out
}

/// Murs que la carrosserie touche, ou qu'elle atteindrait pendant le pas.
fn walls_around(t: &Trailer, b: &Body, level: f32, ground: &dyn Ground, dt: f32) -> Vec<Wall> {
    let mut out = Vec::new();
    for (center, radius) in discs(t) {
        let arm = center - t.cg;
        let reach = b.q * arm;
        let at = b.com + reach;
        let spot = Vec2::new(at.x, at.z);
        let mut wall = |normal: Vec3, touch: f32| {
            out.push(Wall {
                arm,
                normal,
                touch,
                push: 0.0,
                rub: 0.0,
            });
        };
        let d = ground.push_out(spot, radius) - spot;
        if d != Vec2::ZERO && d.is_finite() {
            let normal = Vec3::new(d.x, 0.0, d.y).normalize_or_zero();
            wall(normal, at.dot(normal) + d.length());
            continue;
        }
        // Rapide, il passerait au travers d'un mur mince entre deux pas.
        let mut travel = (b.velocity + b.omega.cross(reach)) * dt;
        travel.y = 0.0;
        if travel.length_squared() < 1e-6 {
            continue;
        }
        let from = Vec3::new(at.x, level, at.z);
        if let Some((fraction, n)) = ground.sweep(from, travel, radius) {
            let normal = Vec3::new(n.x, 0.0, n.z).normalize_or_zero();
            wall(normal, (at + travel * fraction).dot(normal));
        }
    }
    out
}

fn skew(v: Vec3) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(0.0, v.z, -v.y),
        Vec3::new(-v.z, 0.0, v.x),
        Vec3::new(v.y, -v.x, 0.0),
    )
}

fn world_inverse(q: Quat, inertia: Vec3) -> Mat3 {
    let r = Mat3::from_quat(q);
    r * Mat3::from_diagonal(inertia.max(Vec3::splat(1e-3)).recip()) * r.transpose()
}

/// Vitesse au point `to` d'un corps poussé par une impulsion au point `from` (depuis le centre).
fn mobility(b: &Body, to: Vec3, from: Vec3) -> Mat3 {
    Mat3::from_diagonal(Vec3::splat(b.inverse_mass)) - skew(to) * b.inverse_inertia * skew(from)
}

impl<'a> Convoy<'a> {
    /// Lit l'état et le sol. `origin`, `rotation`, `hook` : véhicule, comme pour [`poses`].
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        trailers: &'a [Trailer],
        states: &[TowState],
        (origin, rotation, hook): (Vec3, Quat, Vec3),
        (velocity, omega): (Vec3, Vec3),
        ground: &dyn Ground,
        (wet, snow): (f32, f32),
        dt: f32,
    ) -> Self {
        let mut out = Self {
            trailers,
            bodies: Vec::new(),
            spots: Vec::new(),
            normals: Vec::new(),
            walls: Vec::new(),
        };
        // Vitesse de la boule, de proche en proche.
        let mut ball = velocity + omega.cross(rotation * hook);
        let placed = poses(trailers, states, origin, rotation, hook);
        for ((t, s), (at, q)) in trailers.iter().zip(states).zip(placed) {
            let w = q * s.spin;
            let com = at + q * t.cg;
            let v = ball - w.cross(q * (t.coupling - t.cg));
            ball = v + w.cross(q * (t.hook - t.cg));
            let nominal = t.mass * GRAVITY;
            out.spots.push(
                t.wheels
                    .iter()
                    .map(|(wheel, p)| {
                        let a = at + q * *wheel;
                        let b = a + (v + w.cross(a - com)) * dt;
                        let height = ground.height(a.x, a.z);
                        let on = ground.surface(a.x, a.z).grip(wet, snow, p.winter);
                        Spot {
                            height,
                            climb: (ground.height(b.x, b.z) - height) / dt,
                            tyre: Tyre {
                                mu: (p.grip * on.grip).max(0.01),
                                slide: on.slide,
                                peak_ratio: 0.12 * on.softness,
                                peak_angle: PEAK_ANGLE * on.softness,
                                rolling: 0.01 * on.rolling,
                                nominal: (nominal * p.load).max(1.0),
                                flex: 0.01 * on.rolling,
                                stiff: None,
                            },
                        }
                    })
                    .collect(),
            );
            out.normals.push(ground.normal(com.x, com.z));
            let body = Body {
                com,
                q,
                velocity: v,
                omega: w,
                wind: ground.wind(at + q * t.press),
                inverse_mass: 1.0 / t.mass,
                inverse_inertia: Mat3::IDENTITY,
            };
            let level = ground.height(com.x, com.z);
            out.walls.push(walls_around(t, &body, level, ground, dt));
            out.bodies.push(body);
        }
        out
    }

    /// Forces du poids, de l'air et du sol sur la remorque `i` (monde).
    fn loads(&self, i: usize, brake: f32, time: f32) -> (Vec3, Vec3) {
        let (t, b, normal) = (&self.trailers[i], &self.bodies[i], self.normals[i]);
        let mut force = Vec3::NEG_Y * (t.mass * GRAVITY);
        let mut moment = Vec3::ZERO;
        // L'air appuie au milieu de la caisse, plus haut que son poids : le vent la penche.
        let press = b.q * (t.press - t.cg);
        let air = b.q.inverse() * (b.velocity + b.omega.cross(press) - b.wind);
        let drag = b.q * (air * t.drag) * (-0.5 * AIR_DENSITY * air.length());
        force += drag;
        moment += press.cross(drag);
        let up = b.q * Vec3::Y;
        let upright = up.dot(normal);
        for ((at, w), spot) in t.wheels.iter().zip(&self.spots[i]) {
            if upright < 0.2 {
                break;
            }
            let hub = b.q * (*at - t.cg);
            let mass = t.mass * w.load;
            let omega = std::f32::consts::TAU * w.frequency;
            let ground = spot.height + spot.climb * time;
            let squash = (ground - (b.com.y + hub.y)) * normal.y / upright + w.radius;
            let arm = hub - up * w.radius;
            let slide = b.velocity + b.omega.cross(arm);
            let sink = spot.climb * normal.y - slide.dot(normal);
            let ratio = if sink > 0.0 { w.bump } else { w.rebound };
            let stop = 15.0 * omega * omega * (squash - w.travel).max(0.0);
            let load =
                mass * (GRAVITY + omega * omega * squash + stop + 2.0 * ratio * omega * sink);
            let load = load.clamp(0.0, 12.0 * t.mass * GRAVITY);
            if load <= 0.0 {
                continue;
            }
            let ahead = b.q * Vec3::NEG_Z;
            let ahead = (ahead - normal * ahead.dot(normal)).normalize_or(ahead);
            let right = ahead.cross(normal);
            let (vx, vy) = (slide.dot(ahead), slide.dot(right));
            let base = vx.abs().max(SLIP_SPEED);
            let most = spot.tyre.grip_at(load) * load;
            let hold = brake * w.brake * t.mass * GRAVITY + spot.tyre.rolling * load;
            // Roue bloquée : elle glisse droit devant elle et ne guide plus.
            let locked = !w.abs && hold > most;
            let hold = hold.min(if w.abs { 0.85 * most } else { most });
            let long = -hold * vx / (vx.abs() + 0.2);
            let (long, lat) = if locked {
                let v = Vec2::new(vx, vy);
                let f = -v * (most * spot.tyre.slide / v.length().max(0.5));
                (f.x, f.y)
            } else {
                let f = spot.tyre.force(0.0, vy / base, load, 0.0);
                let room = (most * most - long * long).max(0.0).sqrt();
                (long, f.lat.clamp(-room, room))
            };
            let push = normal * load + ahead * long + right * lat;
            force += push;
            moment += arm.cross(push);
        }
        // Caisse au sol : remorque renversée ou décrochée.
        for k in 0..8 {
            let pick = |bit: usize, a: f32, b: f32| if k & bit == 0 { a } else { b };
            let corner = Vec3::new(
                pick(1, t.low.x, t.high.x),
                pick(2, t.low.y, t.high.y),
                pick(4, t.low.z, t.high.z),
            );
            let arm = b.q * (corner - t.cg);
            let floor = self.spots[i].first().map_or(f32::MIN, |s| s.height);
            let deep = (floor - b.com.y - arm.y) * normal.y;
            if deep > 0.0 {
                let v = b.velocity + b.omega.cross(arm);
                let press = t.mass * (80.0 * deep - 5.0 * v.dot(normal)).max(0.0);
                let flat = v - normal * v.dot(normal);
                let push = normal * press - flat * (0.45 * press / flat.length().max(0.3));
                force += push;
                moment += arm.cross(push);
            }
        }
        (force, moment)
    }

    /// Avance les remorques de `h` secondes et renvoie la force et le moment (monde) que
    /// l'attelage applique au véhicule qui tire.
    pub fn substep(&mut self, h: f32, time: f32, pull: &Pull, brake: f32) -> (Vec3, Vec3) {
        let n = self.bodies.len();
        if n == 0 {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        let mut wrench: Vec<(Vec3, Vec3)> = (0..n).map(|i| self.loads(i, brake, time)).collect();
        let mut extra = Vec3::ZERO;
        for i in 0..n {
            let t = &self.trailers[i];
            let (front_q, front_w) = if i == 0 {
                (pull.rotation, pull.omega)
            } else {
                (self.bodies[i - 1].q, self.bodies[i - 1].omega)
            };
            let b = &self.bodies[i];
            let relative = b.omega - front_w;
            let up = b.q * Vec3::Y;
            let mut torque = -up * (t.damping * relative.dot(up)).clamp(-3e4, 3e4);
            if t.saddle {
                // La sellette tient la semi-remorque droite : ressort dur en roulis.
                let along = b.q * Vec3::NEG_Z;
                let tilt = (front_q * Vec3::Y).cross(up).dot(along);
                let least = t
                    .inertia
                    .z
                    .min(if i == 0 { pull.inertia.z } else { f32::MAX });
                let w = std::f32::consts::TAU * 5.0;
                torque -= along * (least * (w * w * tilt + w * relative.dot(along)));
            }
            // Butée de l'attelage en tangage : sans elle, un choc plie l'ensemble en V et la
            // voiture reste debout sur le nez.
            let along = b.q * Vec3::NEG_Z;
            let front_up = front_q * Vec3::Y;
            let rise = along.dot(front_up).clamp(-1.0, 1.0).asin();
            let past = rise - rise.clamp(-HITCH_PITCH, HITCH_PITCH);
            if past != 0.0 {
                let axis = along.cross(front_up).normalize_or_zero();
                let ahead = if i == 0 {
                    pull.inertia.x
                } else {
                    self.trailers[i - 1].inertia.x
                };
                let least = t.inertia.x.min(ahead);
                let w = std::f32::consts::TAU * 5.0;
                torque -= axis * (least * (w * w * past + w * relative.dot(axis)));
            }
            wrench[i].1 += torque;
            if i == 0 {
                extra -= torque;
            } else {
                wrench[i - 1].1 -= torque;
            }
        }
        // Vitesses sans les attelages.
        for (b, ((force, moment), t)) in
            self.bodies.iter_mut().zip(wrench.iter().zip(self.trailers))
        {
            b.inverse_inertia = world_inverse(b.q, t.inertia);
            let spin = b.q.inverse() * b.omega;
            let gyro = b.q * spin.cross(t.inertia * spin);
            b.velocity += *force * (b.inverse_mass * h);
            b.omega += b.inverse_inertia * (*moment - gyro) * h;
        }
        let mut front = Body {
            com: pull.com,
            q: pull.rotation,
            velocity: pull.velocity + pull.force * (h / pull.mass),
            omega: pull.omega,
            wind: Vec3::ZERO,
            inverse_mass: 1.0 / pull.mass,
            inverse_inertia: world_inverse(pull.rotation, pull.inertia),
        };
        front.omega += front.inverse_inertia * (pull.moment + extra) * h;
        let hook = pull.rotation * pull.hook;
        // Un mur et un attelage se répondent : on les résout tour à tour. Sans mur, une passe
        // suffit, les attelages étant résolus exactement.
        let touching = self.walls.iter().any(|w| !w.is_empty());
        for w in self.walls.iter_mut().flatten() {
            (w.push, w.rub) = (0.0, 0.0);
        }
        let mut total = Vec3::ZERO;
        for _ in 0..if touching { WALL_PASSES } else { 1 } {
            self.press_walls(h);
            total += self.couple(h, &mut front, hook);
        }
        for b in &mut self.bodies {
            b.com += b.velocity * h;
            b.q = (Quat::from_scaled_axis(b.omega * h) * b.q).normalize();
        }
        let force = total / h;
        (force, hook.cross(force) + extra)
    }

    /// Chocs et frottements contre les murs (impulsions cumulées, jamais attirantes).
    fn press_walls(&mut self, h: f32) {
        for (b, walls) in self.bodies.iter_mut().zip(&mut self.walls) {
            for w in walls {
                let arm = b.q * w.arm;
                let gap = (b.com + arm).dot(w.normal) - w.touch;
                let least = if gap > 0.0 {
                    -gap / h
                } else {
                    (-gap * CLOSE / h).min(WALL_EXIT)
                };
                let along = Vec3::Y.cross(w.normal);
                let mut push = |axis: Vec3, wanted: f32, sum: &mut f32, low: f32, high: f32| {
                    let rate = (b.velocity + b.omega.cross(arm)).dot(axis);
                    let ease = axis.dot(mobility(b, arm, arm) * axis).max(1e-9);
                    let next = (*sum + (wanted - rate) / ease).clamp(low, high);
                    let p = axis * (next - *sum);
                    *sum = next;
                    b.velocity += p * b.inverse_mass;
                    b.omega += b.inverse_inertia * arm.cross(p);
                };
                push(w.normal, least, &mut w.push, 0.0, f32::MAX);
                let most = WALL_FRICTION * w.push;
                push(along, 0.0, &mut w.rub, -most, most);
            }
        }
    }

    /// Résout les attelages ensemble et renvoie l'impulsion reçue par le véhicule qui tire.
    fn couple(&mut self, h: f32, front: &mut Body, hook: Vec3) -> Vec3 {
        let n = self.bodies.len();
        // Chaîne d'attelages : élimination de Gauss par blocs.
        let arms: Vec<(Vec3, Vec3)> = (0..n)
            .map(|i| {
                let a = if i == 0 {
                    hook
                } else {
                    let t = &self.trailers[i - 1];
                    self.bodies[i - 1].q * (t.hook - t.cg)
                };
                let t = &self.trailers[i];
                (a, self.bodies[i].q * (t.coupling - t.cg))
            })
            .collect();
        let mut diagonal = Vec::with_capacity(n);
        let mut right = Vec::with_capacity(n);
        for i in 0..n {
            let (a, b) = arms[i];
            let ahead = if i == 0 { &*front } else { &self.bodies[i - 1] };
            let behind = &self.bodies[i];
            let gap = ahead.com + a - behind.com - b;
            let rate =
                ahead.velocity + ahead.omega.cross(a) - behind.velocity - behind.omega.cross(b);
            let mut k = mobility(ahead, a, a) + mobility(behind, b, b);
            let mut r = -rate - gap * (CLOSE / h);
            if i > 0 {
                // Corps commun aux attelages i − 1 et i.
                let cross = mobility(ahead, arms[i - 1].1, a) * -1.0;
                let last: &Mat3 = &diagonal[i - 1];
                let factor = cross.transpose() * last.inverse();
                k -= factor * cross;
                r -= factor * right[i - 1];
            }
            diagonal.push(k);
            right.push(r);
        }
        let mut impulse = vec![Vec3::ZERO; n];
        for i in (0..n).rev() {
            let mut r = right[i];
            if i + 1 < n {
                let cross = mobility(&self.bodies[i], arms[i].1, arms[i + 1].0) * -1.0;
                r -= cross * impulse[i + 1];
            }
            impulse[i] = diagonal[i].inverse() * r;
        }
        for (i, b) in self.bodies.iter_mut().enumerate() {
            let mut push = |at: Vec3, p: Vec3| {
                b.velocity += p * b.inverse_mass;
                b.omega += b.inverse_inertia * at.cross(p);
            };
            push(arms[i].1, -impulse[i]);
            if i + 1 < n {
                push(arms[i + 1].0, impulse[i + 1]);
            }
        }
        front.velocity += impulse[0] * front.inverse_mass;
        front.omega += front.inverse_inertia * hook.cross(impulse[0]);
        impulse[0]
    }

    /// État des remorques à la fin du pas, le véhicule étant orienté `rotation`.
    pub fn finish(&self, rotation: Quat, states: &mut [TowState]) {
        let mut front = rotation;
        for (b, s) in self.bodies.iter().zip(states) {
            let (yaw, pitch, roll) = (front.inverse() * b.q).to_euler(EulerRot::YXZ);
            *s = TowState {
                turn: Vec3::new(yaw, pitch, roll),
                spin: b.q.inverse() * b.omega,
            };
            front = b.q;
        }
    }
}

/// Véhicule qui tire, vu par le modèle linéaire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tower {
    /// Masse (kg).
    pub mass: f32,
    /// Inertie en lacet (kg·m²).
    pub inertia: f32,
    /// Du centre de gravité aux essieux avant et arrière (m).
    pub axles: [f32; 2],
    /// Rigidité de dérive des essieux avant et arrière (N/rad).
    pub stiffness: [f32; 2],
    /// Du centre de gravité à l'attelage (m).
    pub hook: f32,
}

impl Tower {
    /// Voiture réaliste, attelage au point `hook` (repère du véhicule).
    #[must_use]
    pub fn of_car(p: &RealCarParams, hook: Vec3) -> Self {
        let z = p.wheelbase * (0.5 - p.front_weight);
        let stiff =
            |share: f32| 1.5 * p.tyre_grip * p.mass * GRAVITY * share / p.tyre_peak_angle.max(0.01);
        Self {
            mass: p.mass,
            inertia: yaw_inertia(p, p.mass),
            axles: [p.wheelbase * 0.5 + z, p.wheelbase * 0.5 - z],
            stiffness: [stiff(p.front_weight), stiff(1.0 - p.front_weight)],
            hook: hook.z - z,
        }
    }
}

/// Amortissement et pulsation (1/s, rad/s) du mode le moins stable de l'attelage à `speed`
/// m/s : négatif = l'oscillation s'éteint, positif = elle grandit.
#[must_use]
pub fn sway(tower: &Tower, t: &Trailer, speed: f32) -> (f64, f64) {
    let u = f64::from(speed.max(1.0));
    let f = f64::from;
    let (m1, i1, e) = (f(tower.mass), f(tower.inertia), f(tower.hook));
    let [a, b] = tower.axles.map(f);
    let [cf, cr] = tower.stiffness.map(f);
    // La flèche appuie derrière l'essieu arrière : elle le charge et soulage l'avant, et la
    // rigidité d'un pneu suit sa charge.
    let nose = f(t.nose_weight() * t.mass);
    let cf = cf * (1.0 - nose * (e - b) / (m1 * b)).max(0.05);
    let cr = cr * (1.0 + nose * (e + a) / (m1 * a)).max(0.05);
    let (m2, i2) = (f(t.mass), f(t.inertia.y));
    let d = f(t.cg.z - t.coupling.z);
    // Efforts des pneus : lignes y, lacet 1, lacet 2 ; colonnes v, r1, r2, angle d'attelage.
    let mut q = [[0.0f64; 4]; 3];
    let mut axle = |c: f64, row: [f64; 3], slip: [f64; 4]| {
        for (line, r) in q.iter_mut().zip(row) {
            for (cell, s) in line.iter_mut().zip(slip) {
                *cell -= c / u * r * s;
            }
        }
    };
    axle(cf, [1.0, a, 0.0], [1.0, a, 0.0, 0.0]);
    axle(cr, [1.0, -b, 0.0], [1.0, -b, 0.0, 0.0]);
    for (at, w) in &t.wheels {
        let l = f(at.z - t.coupling.z);
        let load = w.load * t.mass * GRAVITY;
        let c = f(1.5 * w.grip * load / PEAK_ANGLE);
        axle(c, [1.0, -e, -l], [1.0, -e, -l, -u]);
    }
    // Masses, puis inversion par la règle de Cramer.
    let m = [
        [m1 + m2, -m2 * e, -m2 * d],
        [-m2 * e, i1 + m2 * e * e, m2 * e * d],
        [-m2 * d, m2 * e * d, i2 + m2 * d * d],
    ];
    let minor = |i: usize, j: usize| {
        let (p, q) = ((i + 1) % 3, (i + 2) % 3);
        let (r, s) = ((j + 1) % 3, (j + 2) % 3);
        m[p][r] * m[q][s] - m[p][s] * m[q][r]
    };
    let det = m[0][0] * minor(0, 0) + m[0][1] * minor(0, 1) + m[0][2] * minor(0, 2);
    let mut s = [[0.0f64; 4]; 4];
    for (i, row) in s.iter_mut().take(3).enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| minor(k, i) / det * q[k][j]).sum();
        }
    }
    s[0][1] -= u;
    s[3] = [0.0, -1.0, 1.0, 0.0];
    worst_root(&s)
}

/// Vitesse (m/s) à partir de laquelle l'attelage oscille de plus en plus fort, si elle est
/// sous `limit`.
#[must_use]
pub fn critical_speed(tower: &Tower, t: &Trailer, limit: f32) -> Option<f32> {
    let unstable = |v: f32| sway(tower, t, v).0 > 0.0;
    let mut high = (1..=(limit * 2.0) as u32)
        .map(|k| k as f32 * 0.5)
        .find(|v| *v > 2.0 && unstable(*v))?;
    let mut low = high - 0.5;
    for _ in 0..12 {
        let middle = 0.5 * (low + high);
        if unstable(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    Some(high)
}

/// Valeur propre de plus grande partie réelle : polynôme caractéristique (Faddeev-Leverrier),
/// puis racines par la méthode de Durand et Kerner.
fn worst_root(s: &[[f64; 4]; 4]) -> (f64, f64) {
    let product = |a: &[[f64; 4]; 4], b: &[[f64; 4]; 4]| {
        let mut out = [[0.0; 4]; 4];
        for (i, row) in out.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = (0..4).map(|k| a[i][k] * b[k][j]).sum();
            }
        }
        out
    };
    let mut c = [1.0, 0.0, 0.0, 0.0, 0.0];
    let mut m = [[0.0; 4]; 4];
    for k in 1..=4 {
        for (i, row) in m.iter_mut().enumerate() {
            row[i] += c[k - 1];
        }
        m = product(s, &m);
        c[k] = -(0..4).map(|i| m[i][i]).sum::<f64>() / k as f64;
    }
    type Complex = (f64, f64);
    let mul = |a: Complex, b: Complex| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let div = |a: Complex, b: Complex| {
        let n = (b.0 * b.0 + b.1 * b.1).max(1e-300);
        ((a.0 * b.0 + a.1 * b.1) / n, (a.1 * b.0 - a.0 * b.1) / n)
    };
    let size = 1.0 + c[1..].iter().fold(0.0f64, |m, v| m.max(v.abs().powf(0.5)));
    let mut z: [Complex; 4] = std::array::from_fn(|i| {
        let angle = 0.4 + i as f64 * std::f64::consts::FRAC_PI_2;
        (size * angle.cos(), size * angle.sin())
    });
    for _ in 0..200 {
        for i in 0..4 {
            let value = c.iter().fold((0.0, 0.0), |acc, k| {
                let p = mul(acc, z[i]);
                (p.0 + k, p.1)
            });
            let others = (0..4).filter(|j| *j != i).fold((1.0, 0.0), |acc, j| {
                mul(acc, (z[i].0 - z[j].0, z[i].1 - z[j].1))
            });
            let step = div(value, others);
            z[i] = (z[i].0 - step.0, z[i].1 - step.1);
        }
    }
    let worst = z
        .iter()
        .fold((f64::MIN, 0.0), |w, r| if r.0 > w.0 { *r } else { w });
    (worst.0, worst.1.abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::SimpleGround;
    use crate::real::sim::step_towing;
    use crate::state::VehicleState;
    use se_net::MoveInput;

    const HOOK: Vec3 = Vec3::new(0.0, -0.1, 2.35);

    /// Remorque à un essieu de 1 400 kg, chargement décalé de `shift` m vers l'arrière.
    fn trailer(shift: f32) -> Trailer {
        let wheel = Wheel {
            retracts: false,
            radius: 0.32,
            frequency: 1.8,
            bump: 0.3,
            rebound: 0.4,
            travel: 0.1,
            steer: 0.0,
            power: 0.0,
            brake: 0.3,
            abs: false,
            grip: 1.0,
            winter: 0.0,
            load: 0.0,
        };
        let mass = 1400.0;
        let mut t = Trailer {
            mass,
            inertia: Vec3::new(2600.0, 2700.0, 700.0),
            cg: Vec3::new(0.0, 0.1, shift),
            coupling: Vec3::new(0.0, -0.1, -3.6),
            hook: Vec3::new(0.0, -0.1, 2.5),
            wheels: vec![
                (Vec3::new(-0.95, -0.23, 0.0), wheel),
                (Vec3::new(0.95, -0.23, 0.0), wheel),
            ],
            drag: Vec3::new(8.0, 6.0, 1.0),
            low: Vec3::new(-0.9, 0.0, -2.3),
            high: Vec3::new(0.9, 1.4, 2.5),
            saddle: false,
            press: Vec3::new(0.0, 0.7, 0.1),
            damping: 0.0,
        };
        t.share_load();
        t
    }

    fn car() -> RealCarParams {
        RealCarParams {
            stability_control: 0.0,
            steer_help: 0.0,
            arcade: 0.0,
            ..RealCarParams::default()
        }
    }

    /// Amplitudes successives de l'oscillation (rad), et leur période (s).
    fn swing(
        t: &Trailer,
        speed: f32,
        seconds: f32,
        input: MoveInput,
    ) -> (Vec<f32>, f32, VehicleState) {
        let p = car();
        let ground = SimpleGround::flat();
        let mut s = VehicleState::at(Vec3::Y * p.ride_height, 0.0);
        s.velocity = Vec3::NEG_Z * speed;
        s.speed = speed;
        s.car.wheel_speed = [speed / p.wheel_radius; 4];
        let trailers = [t.clone()];
        let mut peaks = Vec::new();
        let mut crossings = Vec::new();
        let mut peak = 0.0f32;
        for k in 0..(seconds / 0.05) as u32 {
            if k == 20 {
                s.land.tows[0].spin.y += 0.1;
            }
            let before = s.land.tows[0].turn.x;
            s = step_towing(&p, Some((&trailers, HOOK)), &s, input, &ground, 0.05);
            if k <= 20 {
                continue;
            }
            let now = s.land.tows[0].turn.x;
            if before * now < 0.0 {
                crossings.push(k as f32 * 0.05);
                peaks.push(peak);
                peak = 0.0;
            }
            peak = peak.max(now.abs());
        }
        let period = match (crossings.first(), crossings.last()) {
            (Some(a), Some(b)) if crossings.len() > 1 => {
                2.0 * (b - a) / (crossings.len() - 1) as f32
            }
            _ => 0.0,
        };
        (peaks, period, s)
    }

    #[test]
    fn a_trailer_loaded_at_the_back_starts_to_sway() {
        let tower = Tower::of_car(&car(), HOOK);
        let coast = MoveInput::default();
        // Bien chargée (8 % du poids sur la flèche) : l'oscillation s'éteint à 100 km/h.
        let good = trailer(-0.3);
        assert!((0.05..0.12).contains(&good.nose_weight()));
        let (peaks, _, _) = swing(&good, 27.8, 8.0, coast);
        assert!(peaks[2] < 0.3 * peaks[0], "{peaks:?}");
        // Trop chargée à l'arrière : elle grandit au-delà de la vitesse critique calculée.
        for shift in [0.2, 0.3, 0.4] {
            let bad = trailer(shift);
            let limit = critical_speed(&tower, &bad, 60.0).unwrap_or(f32::MAX);
            let (calm, _, _) = swing(&bad, 0.85 * limit, 8.0, coast);
            let (wild, period, _) = swing(&bad, 1.2 * limit, 8.0, coast);
            let law = std::f64::consts::TAU / sway(&tower, &bad, 1.2 * limit).1;
            println!(
                "flèche {:.0} kg : critique {:.0} km/h ; en dessous {calm:.3?}, au-dessus {wild:.3?}, période {period:.2} s pour {law:.2}",
                bad.nose_weight() * bad.mass,
                limit * 3.6
            );
            assert!(calm[2] < calm[0], "{calm:?}");
            assert!(wild[1] > 1.1 * wild[0], "{wild:?}");
        }
    }

    /// Sol plat balayé par un vent constant.
    struct Windy(SimpleGround, Vec3);

    impl Ground for Windy {
        fn height(&self, x: f32, z: f32) -> f32 {
            self.0.height(x, z)
        }
        fn water_level(&self, x: f32, z: f32) -> Option<f32> {
            self.0.water_level(x, z)
        }
        fn wind(&self, _: Vec3) -> Vec3 {
            self.1
        }
    }

    #[test]
    fn a_side_wind_lays_down_a_tall_empty_trailer() {
        // Fourgon vide de 600 kg : 4,8 m de long, 2,2 m de haut.
        let mut t = trailer(-0.3);
        t.mass = 600.0;
        t.inertia = Vec3::new(1300.0, 1300.0, 500.0);
        t.cg.y = 0.5;
        t.high.y = 2.2;
        t.press = 0.5 * (t.low + t.high);
        t.drag = Vec3::new(11.0, 6.0, 1.5);
        t.share_load();
        let p = car();
        let limit = t.overturn_wind();
        let run = |wind: f32, speed: f32| {
            let ground = Windy(SimpleGround::flat(), Vec3::X * wind);
            let mut s = VehicleState::at(Vec3::Y * p.ride_height, 0.0);
            s.velocity = Vec3::NEG_Z * speed;
            s.speed = speed;
            s.car.wheel_speed = [speed / p.wheel_radius; 4];
            let trailers = [t.clone()];
            for _ in 0..100 {
                let input = MoveInput::default();
                s = step_towing(&p, Some((&trailers, HOOK)), &s, input, &ground, 0.05);
            }
            s
        };
        let rolls: Vec<f32> = [0.0, 0.5, 0.8, 1.05]
            .iter()
            .map(|k| run(k * limit, 0.0).land.tows[0].turn.z.to_degrees())
            .collect();
        println!(
            "couchée par {:.0} km/h de vent ; roulis {rolls:.1?}",
            limit * 3.6
        );
        assert!(rolls[0].abs() < 0.5);
        assert!(rolls[1].abs() > 0.5 && rolls[1].abs() < rolls[2].abs());
        assert!(rolls[2].abs() < 20.0);
        // Vent vers +X : elle se couche à droite.
        assert!(rolls[3] < -60.0);
        // En roulant, elle se met de biais, sans se coucher au vent modéré.
        let s = run(0.4 * limit, 22.0);
        println!(
            "à 80 km/h, vent de {:.0} km/h : {:.1}°",
            0.4 * limit * 3.6,
            s.land.tows[0].turn.x.to_degrees()
        );
        assert!(s.land.tows[0].turn.z.abs() < 0.2);
    }
}
