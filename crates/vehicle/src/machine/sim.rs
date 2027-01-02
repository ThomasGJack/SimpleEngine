//! Pas de simulation d'un véhicule assemblé : somme des forces de ses pièces.

use glam::{EulerRot, Quat, Vec2, Vec3, Vec3Swizzles};
use se_net::MoveInput;

use super::aero::{self, Aero, Configuration, gentle, spin_rotor};
use super::pilot::{Orders, View, orders};
use super::ship::{Ship, Way};
use super::water::ATMOSPHERE_HEAD;
use super::{
    Built, Element, HULL_AIR_DRAG, Machine, Sail, WATER_DENSITY, Waves, Wheel, Wing, works,
};
use crate::controls::{
    BUTTON_CONFIG, BUTTON_ENGINE, BUTTON_HANDBRAKE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP,
    BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT,
};
use crate::flight::{Air, Surfaces, WingAir};
use crate::ground::Ground;
use crate::land::arm::{Arm, MAX_LINKS, Resistance};
use crate::land::dig::{self, Earth, ToolShape};
use crate::land::tracks::{ROLLERS, Track, belt_step, belts, contact, shear};
use crate::land::trailer::{Convoy, Pull};
use crate::params::VehicleKind;
use crate::physics::GRAVITY;
use crate::soft::{Mire, resist, wheel_tread};
use crate::state::{
    FLAG_CRASHED, FLAG_ENGINE_OFF, FLAG_GROUNDED, FLAG_IN_WATER, FLAG_STALL, VehicleState,
};

/// Petit pas (s).
pub(super) const SUBSTEP: f32 = 0.005;
/// Un pas plus long (s) est celui d'un véhicule lointain, qui avance moins souvent (phase 99).
const FAR_STEP: f32 = 0.06;
/// Durée de recharge de l'air comprimé en surface (s).
const AIR_REFILL: f32 = 120.0;

/// Fluide autour du véhicule.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Flow {
    /// Niveau de l'eau (m), s'il y en a.
    pub water: Option<f32>,
    /// Écart de température avec l'atmosphère standard (K).
    pub warmth: f32,
    /// Humidité qui givre quand il gèle (0 à 1).
    pub icing: f32,
    /// Vent (m/s, dans le monde).
    pub wind: Vec3,
    /// Courant de l'eau (m/s, dans le monde).
    pub stream: Vec3,
    /// Vagues autour du véhicule.
    pub waves: Option<Waves>,
    /// Loin de tout joueur : les ailes se calculent en moins de bandes.
    pub far: bool,
}

impl Flow {
    /// Eau calme au niveau `water`, sans vent ni courant.
    #[must_use]
    pub fn calm(water: Option<f32>) -> Self {
        Self {
            water,
            ..Self::default()
        }
    }

    /// Masse volumique en `p` : eau, ou air de l'atmosphère standard.
    #[must_use]
    pub fn density(&self, p: Vec3) -> f32 {
        if self.water_at(p).is_some_and(|w| p.y < w) {
            WATER_DENSITY
        } else {
            self.air(p.y).density
        }
    }

    /// Air à l'altitude `y` (m).
    #[must_use]
    pub fn air(&self, y: f32) -> Air {
        Air::warmer(y.max(0.0), self.warmth)
    }
}

/// Force et moment au centre de gravité (repère du véhicule).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Loads {
    /// Force (N).
    pub force: Vec3,
    /// Moment (N·m).
    pub moment: Vec3,
    /// Puissance prise par les rotors (W).
    pub shaft: f32,
}

impl Loads {
    pub(super) fn push(&mut self, at: Vec3, force: Vec3) {
        self.force += force;
        self.moment += at.cross(force);
    }
}

/// Position et mouvement d'un corps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Motion {
    pub at: Vec3,
    pub rotation: Quat,
    /// Vitesse dans le monde (m/s).
    pub velocity: Vec3,
    /// Vitesse de rotation (rad/s, repère du véhicule).
    pub spin: Vec3,
}

/// Ce que les pièces reçoivent comme commande.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Drive {
    /// Commandes de rotation autour de X, Y, Z (−1 à 1).
    pub turn: Vec3,
    /// Poussée vers l'avant (−1 à 1).
    pub gas: f32,
    /// Part de la poussée verticale disponible (0 à 1).
    pub lift: f32,
    /// Part des voiles établie (0 à 1).
    pub canvas: f32,
    /// Angle de chaque voile, réglé une fois par pas ; `None` : cherché à chaque calcul.
    pub sheets: [Option<f32>; SHEETS],
    /// Essai des seules commandes : coques et voiles, qui n'en dépendent pas, sont sautées.
    pub probe: bool,
}

/// Voiles dont le réglage est gardé pendant tout un pas.
const SHEETS: usize = 4;

/// Force d'une voile bordée à `angle` ; `None` si elle faseye.
fn sail_at(s: &Sail, v: Vec3, rho: f32, angle: f32) -> Option<Vec3> {
    let air = -v;
    let along = Quat::from_rotation_y(angle) * Vec3::NEG_Z;
    let flat = along.cross(Vec3::Y);
    // La toile se creuse sous le vent.
    let normal = if air.dot(flat) >= 0.0 { flat } else { -flat };
    // Trop près du vent, la toile faseye : elle ne porte rien, elle traîne.
    if air.dot(normal).atan2(air.dot(-along)) < 0.05 {
        return None;
    }
    let wing = Wing {
        area: s.area,
        aspect: s.aspect,
        pair: 1.0,
        along,
        normal,
        incidence: 0.0,
        camber: s.camber,
        control: 0.0,
        flap: 0.0,
        stall: s.stall,
        section: crate::flight::Section::Thin,
        travel: 0.0,
        strips: 1,
    };
    let air = WingAir {
        velocity: v,
        density: rho,
        ..WingAir::default()
    };
    Some(wing.load(Vec3::ZERO, &air).force)
}

/// Angle d'une voile bordée au mieux pour avancer : de bordé plat à perpendiculaire, d'un bord
/// ou de l'autre. `v` : vitesse du mât dans l'air (repère du véhicule).
fn trim_sail(s: &Sail, v: Vec3, rho: f32) -> f32 {
    let (mut best, mut score) = (0.0, 0.0);
    let mut consider = |angle: f32| {
        let Some(force) = sail_at(s, v, rho, angle) else {
            return best;
        };
        let drive = -force.z - 0.05 * force.x.abs();
        if drive > score {
            score = drive;
            best = angle;
        }
        best
    };
    // De loin en loin, puis de plus en plus près du meilleur.
    let mut step = std::f32::consts::FRAC_PI_2 / 8.0;
    let mut near = 0.0;
    for i in 0..=16 {
        near = consider((i as f32 - 8.0) * step);
    }
    for _ in 0..2 {
        step *= 0.5;
        let around = near;
        consider(around - step);
        near = consider(around + step);
    }
    near
}

/// Force d'une voile bordée à `sheet`, ou au mieux. Une voile qui ne peut pas faire avancer le
/// bateau est choquée : elle ne fait que traîner.
fn sail_force(s: &Sail, v: Vec3, rho: f32, sheet: Option<f32>) -> Vec3 {
    let angle = sheet.unwrap_or_else(|| trim_sail(s, v, rho));
    sail_at(s, v, rho, angle)
        .filter(|force| -force.z > 0.05 * force.x.abs())
        .unwrap_or_else(|| v * v.length() * (-0.5 * rho * s.area * 0.1))
}

/// Vitesse au carré, pondérée par la surface vue de chaque axe. Une forme aussi large que longue
/// (une boule, une caisse cubique) freine dans l'axe de sa vitesse, quel que soit son sens
/// (`|v| v S`) ; un corps allongé suit l'écoulement traversier : ce qu'il reçoit de côté ne
/// dépend pas de ce qui file le long.
fn blunt(v: Vec3, area: Vec3) -> Vec3 {
    let square = v * v;
    let round = (area.min_element() / area.max_element().max(1e-9)).powi(2);
    let speed = square + (Vec3::splat(square.element_sum()) - square) * round;
    v * area * Vec3::new(speed.x.sqrt(), speed.y.sqrt(), speed.z.sqrt())
}

/// Moment qu'une commande pleine donne à chaque pièce orientable.
struct Lever {
    /// Moment (N·m) et force (N) d'une commande de 1.
    moment: Vec3,
    force: Vec3,
}

impl Machine {
    pub(super) fn health(&self, health: &[u8], part: u8) -> f32 {
        works(f32::from(health.get(usize::from(part)).copied().unwrap_or(100)) / 100.0)
    }

    /// Vitesse ajoutée par le souffle des hélices sur une gouverne placée derrière. Théorie de
    /// Froude : le disque accélère l'air de w tel que poussée = 2 ρ A w (V + w), et le double loin
    /// derrière.
    fn wash(&self, at: Vec3, v: Vec3, rho: f32, gas: f32) -> Vec3 {
        let mut out = Vec3::ZERO;
        for (from, _, e) in &self.elements {
            let Element::Propeller(p) = e else { continue };
            let away = at - *from;
            let behind = -away.dot(p.axis);
            let aside = (away + p.axis * behind).length();
            if behind > 0.0 && aside < p.radius * 1.2 && gas > 0.0 {
                let speed = v.dot(p.axis).max(0.0);
                let thrust = p.thrust(p.power * gas, rho, speed);
                let disc = 2.0 * rho * std::f32::consts::PI * p.radius * p.radius;
                let half = 0.5 * speed;
                out += p.axis * (2.0 * ((half * half + thrust / disc).sqrt() - half));
            }
        }
        out
    }

    /// Navire à flot, et l'eau qui passe le long de sa carène.
    fn way(&self, body: &Motion, flow: &Flow, local: Vec3) -> Option<(&Ship, Way)> {
        let ship = self.ship.as_ref()?;
        let middle = body.at + body.rotation * ship.middle;
        let deep = flow.water? - (middle.y - 0.5 * ship.size.z);
        // Couché ou sorti de l'eau, ce n'est plus une carène.
        let upright = (body.rotation * Vec3::Y).y.clamp(0.0, 1.0);
        let wet = (deep / ship.size.z).clamp(0.0, 1.0) * upright;
        (wet > 0.0).then(|| (ship, ship.way(local, body.spin, wet)))
    }

    /// Poussée (N) et rayon (m) de l'hélice dont le jet atteint un gouvernail placé en `at`.
    fn race(&self, ship: &Ship, way: &Way, at: Vec3, gas: f32) -> (f32, f32) {
        self.elements
            .iter()
            .filter_map(|(from, _, e)| match e {
                Element::Propeller(p) => Some((*from, p)),
                _ => None,
            })
            .find(|(from, p)| from.z < at.z && (from.x - at.x).abs() < p.radius)
            .map_or((0.0, 0.0), |(_, p)| {
                let (speed, _) = ship.propeller(way);
                (
                    p.thrust(p.power * gas.max(0.0), WATER_DENSITY, speed),
                    p.radius,
                )
            })
    }

    /// Leviers d'une pièce : ce que lui fait une commande de rotation de 1.
    fn levers(&self, at: Vec3, e: &Element, v: Vec3, rho: f32, d: &Drive, k: f32) -> [Lever; 2] {
        let none = || Lever {
            moment: Vec3::ZERO,
            force: Vec3::ZERO,
        };
        let lever = |force: Vec3| Lever {
            moment: at.cross(force),
            force,
        };
        match e {
            Element::Wing(w) if w.control > 0.0 => {
                let u = v.dot(w.along);
                let n = v.dot(w.normal);
                let q = 0.5 * rho * (u * u + n * n) * w.area * u.signum();
                let lift = q / w.area * w.control_lift() * w.travel;
                [lever(w.normal * lift), none()]
            }
            Element::Propeller(p) if p.steer > 0.0 => {
                let thrust = p.thrust(p.power * d.gas.abs() * k, rho, v.dot(p.axis).abs());
                let side = Vec3::X * (thrust * p.steer.sin() * d.gas.signum());
                [lever(side), none()]
            }
            Element::Thruster(t) if t.gimbal > 0.0 => {
                let thrust = t.thrust * d.gas.abs().max(d.lift) * t.gimbal.sin();
                let a = t.axis.any_orthonormal_vector();
                [lever(a * thrust), lever(t.axis.cross(a) * thrust)]
            }
            _ => [none(), none()],
        }
    }

    /// Force de toutes les pièces plongées dans un fluide (tout sauf roues et poids).
    pub(super) fn fluid(
        &self,
        body: &Motion,
        flow: Flow,
        d: &Drive,
        health: &[u8],
        power: f32,
        aero: &Aero,
    ) -> Loads {
        let air = flow.air(body.at.y);
        let mut out = Loads::default();
        let local = body.rotation.inverse() * (body.velocity - flow.stream);
        // Ce que la pièce rencontre dans l'air : sa vitesse, moins le vent.
        let airborne = body.rotation.inverse() * (body.velocity - flow.wind);
        let way = self.way(body, &flow, local);
        let mut slow = Loads::default();
        let mut reaction = 0.0;
        let mut single = 0u32;
        let mut sail = 0;
        for (at, part, e) in &self.elements {
            let k = self.health(health, *part);
            let place = body.at + body.rotation * *at;
            let water = flow.water_at(place).is_some_and(|w| place.y < w);
            let rho = if water { WATER_DENSITY } else { air.density };
            let v = if water { local } else { airborne } + body.spin.cross(*at);
            // Commande d'une pièce : chacune aide selon le moment qu'elle peut donner.
            let command = |l: &Lever| {
                let size = l.moment.length();
                if size > 0.0 {
                    d.turn.dot(l.moment / size).clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            };
            match e {
                Element::Drag { area, reach } => {
                    for end in [-reach, *reach] {
                        let point = *at + Vec3::Z * end;
                        let v = v + body.spin.cross(Vec3::Z * end);
                        let drag = blunt(v, *area) * (-0.25 * rho);
                        let most = 0.5 * gentle(self.mass, v.length());
                        out.push(point, drag.clamp_length_max(most.max(0.5)));
                    }
                }
                Element::Airframe { tables, engine } => {
                    let set = Surfaces::of_stick(d.turn * k);
                    let (force, moment) = tables.load(v, body.spin, rho, set);
                    out.push(*at, force);
                    out.moment += moment;
                    if *engine {
                        let gas = d.gas.clamp(0.0, 1.0);
                        let push = tables.thrust(gas, v.length(), body.at.y, &air);
                        out.push(*at, Vec3::NEG_Z * (push * k * power));
                    }
                }
                Element::Wing(w) => {
                    let v = v + self.wash(*at, v, rho, d.gas * power);
                    let [l, _] = self.levers(*at, e, v, rho, d, k);
                    let c = command(&l) * k;
                    // Les bandes ajoutent elles-mêmes la rotation du véhicule.
                    let straight = v - body.spin.cross(*at);
                    let mut air = aero.wing_air(*at, straight, body, rho);
                    air.control = c * w.travel;
                    air.far = flow.far;
                    let load = w.load(*at, &air);
                    // Une aile trouée porte moins.
                    let mut left = 0.3 + 0.7 * k;
                    if let Some((ship, way)) = &way
                        && water
                        && w.steers()
                    {
                        let push = self.race(ship, way, *at, d.gas * power);
                        let (force, (point, side)) = ship.rudder(way, w, c * w.travel, push);
                        out.push(*at, force * (left * way.share));
                        out.push(point, side * (left * way.share));
                        left *= 1.0 - way.share;
                    }
                    out.force += load.force * left;
                    out.moment += load.moment * left;
                }
                Element::Propeller(p) => {
                    let gas = if d.gas < 0.0 {
                        d.gas * p.reverse
                    } else {
                        d.gas
                    };
                    let (speed, kept) = match &way {
                        Some((ship, way)) if water && gas >= 0.0 && p.steer == 0.0 => {
                            ship.propeller(way)
                        }
                        _ => (v.dot(p.axis) * gas.signum(), 1.0),
                    };
                    let thrust = kept * p.thrust(p.power * gas.abs() * k * power, rho, speed);
                    let [l, _] = self.levers(*at, e, v, rho, d, k * power);
                    let c = command(&l);
                    if water {
                        let drag = 0.5 * rho * p.leg_area() * v.z * v.z.abs();
                        out.push(*at, Vec3::NEG_Z * drag);
                    } else {
                        // Moteur au ralenti, les pales freinent.
                        let idle = 1.0 - (gas.abs() * k * power * 10.0).min(1.0);
                        let along = v.dot(p.axis);
                        let drag = 0.5 * rho * p.idle_area() * along * along.abs() * idle;
                        out.push(*at, -p.axis * drag);
                    }
                    // Une hélice marine hors de l'eau ne pousse presque rien.
                    out.push(
                        *at,
                        p.axis * (thrust * gas.signum() * (1.0 - 0.1 * c.abs())) + l.force * c,
                    );
                }
                Element::Rotor(r) => {
                    if r.spin == 0.0 {
                        // Rotor de queue, entraîné par le rotor principal : tout au palonnier.
                        let most = r.most(rho) * k * aero.flight.rotor.powi(2);
                        let unit = at.cross(r.axis * most);
                        let c = if unit.length() > 0.0 {
                            d.turn.dot(unit.normalize()).clamp(-1.0, 1.0)
                        } else {
                            0.0
                        };
                        let thrust = most * c;
                        out.push(*at, r.axis * thrust);
                        let disc = 2.0 * rho * std::f32::consts::PI * r.radius * r.radius;
                        out.shaft += thrust.abs().powf(1.5) / disc.sqrt() / r.efficiency.max(0.1);
                        continue;
                    }
                    // Plusieurs rotors porteurs : chacun pousse plus ou moins (drone).
                    let arm = at.cross(r.axis);
                    let share = if arm.length() > 0.3 * r.radius {
                        0.4 * d.turn.dot(arm.normalize()).clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                    let (thrust, torque) = self.rotor(
                        r,
                        (*at, single as usize),
                        (v, rho),
                        (d.lift * (1.0 + share), k),
                        aero,
                        &mut out,
                    );
                    // Pas cyclique : le disque s'incline et ses pales tirent sur le moyeu.
                    let hub = thrust * (0.12 * r.radius + at.y.abs() * r.tilt.sin());
                    out.moment += Vec3::new(d.turn.x, 0.0, d.turn.z) * hub;
                    reaction -= r.spin * torque;
                    single += 1;
                    if single > 1 {
                        // Rotors contrarotatifs : le lacet vient de leur écart de couple.
                        out.moment.y += d.turn.y * torque.abs() * 0.6;
                    }
                }
                Element::Hull(_) | Element::Sail(_) if d.probe => {}
                Element::Hull(h) => {
                    if !water {
                        // Le haut de la coque prend le vent.
                        let area = h.form.side() * (0.5 * HULL_AIR_DRAG * rho);
                        out.push(*at, -v * v.abs() * Vec3::new(area.x, 0.0, area.z));
                    }
                    let share = way.map_or(0.0, |(_, way)| way.share);
                    self.float(h, *at, (body, share), &flow, &mut out, &mut slow);
                }
                Element::Ballast { .. } => {}
                Element::Sail(s) => {
                    let sheet = d.sheets.get(sail).copied().flatten();
                    sail += 1;
                    if !water && d.canvas > 0.0 {
                        let force = sail_force(s, v, rho, sheet);
                        out.push(*at, force * (d.canvas * (0.3 + 0.7 * k)));
                    }
                }
                Element::Thruster(t) => {
                    let lifts = t.axis.y > 0.5;
                    let arm = at.cross(t.axis);
                    let share = if lifts && arm.length() > 0.2 {
                        0.5 * d.turn.dot(arm.normalize()).clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                    let part = if lifts {
                        d.lift * (1.0 + share)
                    } else {
                        // Un propulseur ne pousse que dans son sens : avant ou arrière.
                        d.gas * -t.axis.z.signum()
                    };
                    let thrust = t.push(part.clamp(0.0, 1.0), v.dot(t.axis), &air) * k * power;
                    out.push(*at, t.axis * thrust);
                    for l in self.levers(*at, e, v, rho, d, k) {
                        let c = command(&l) * k * power;
                        out.push(*at, l.force * c);
                    }
                    if lifts && arm.length() > 0.2 {
                        // Petites tuyères de lacet.
                        out.moment.y += d.turn.y * thrust * 0.05 * arm.length();
                    }
                }
                Element::Wheel(w) if w.retracts => {
                    let area = 1.6 * w.radius * w.radius * aero.flight.gear;
                    out.push(*at, v * v.length() * (-0.5 * rho * area));
                }
                Element::Wheel(_) | Element::Track(_) => {}
                Element::Canopy(c) => {
                    let brake = (-d.gas).clamp(0.0, 1.0);
                    let before = out.force;
                    aero::sail(
                        c,
                        *at,
                        v,
                        (aero.flight.canopy * k, brake),
                        rho,
                        self.mass,
                        &mut out,
                    );
                    // Tirer une commande freine un côté de la toile.
                    out.moment.y += d.turn.y * (out.force - before).length() * 0.3;
                }
                Element::Balloon(b) => {
                    let up = body.rotation.inverse() * Vec3::Y;
                    let inside = self.balloon_heat(b, &aero.flight);
                    aero::envelope(b, *at, v, up, inside, &air, &mut out);
                    // Soupapes de rotation.
                    out.moment.y += d.turn.y * self.mass * 0.5;
                }
            }
        }
        out.moment.y += reaction;
        if let Some((ship, way)) = &way
            && !d.probe
        {
            let (force, turn) = ship.hull(way);
            out.push(ship.middle, force);
            out.moment.y += turn;
        }
        let slow = self.tame(slow, body);
        out.force += slow.force;
        out.moment += slow.moment;
        out
    }

    /// Meilleur angle de chaque voile.
    fn sheets(&self, body: &Motion, flow: &Flow) -> [Option<f32>; SHEETS] {
        let air = body.rotation.inverse() * (body.velocity - flow.wind);
        let mut out = [None; SHEETS];
        let sails = self.elements.iter().filter_map(|(at, _, e)| match e {
            Element::Sail(s) => Some((*at, s)),
            _ => None,
        });
        for (sheet, (at, s)) in out.iter_mut().zip(sails) {
            let rho = flow.density(body.at + body.rotation * at);
            *sheet = Some(trim_sail(s, air + body.spin.cross(at), rho));
        }
        out
    }

    /// Moment disponible autour de chaque axe pour une commande de 1.
    fn authority(
        &self,
        body: &Motion,
        flow: Flow,
        d: &Drive,
        health: &[u8],
        power: f32,
        aero: &Aero,
    ) -> Vec3 {
        let probe = |turn: Vec3| {
            self.fluid(
                body,
                flow,
                &Drive {
                    turn,
                    probe: true,
                    ..*d
                },
                health,
                power,
                aero,
            )
            .moment
        };
        Vec3::new(
            probe(Vec3::X).x - probe(Vec3::NEG_X).x,
            probe(Vec3::Y).y - probe(Vec3::NEG_Y).y,
            probe(Vec3::Z).z - probe(Vec3::NEG_Z).z,
        ) * 0.5
    }

    /// Avance un corps de masse `mass` de `h` secondes sous ces forces.
    pub(super) fn advance(&self, body: &mut Motion, loads: &Loads, mass: f32, h: f32) {
        let [ahead, aside, turn] = self.ship.map_or([0.0; 3], |s| s.added.map(|a| a * s.fit));
        let mut force = loads.force;
        let mut weight = Vec3::splat(mass);
        if aside > 0.0 {
            // L'eau entraînée a sa propre inertie, dans le repère de la coque.
            let v = body.rotation.inverse() * body.velocity;
            let apart = (aside - ahead) * body.spin.y;
            force += Vec3::new(v.z, 0.0, v.x) * apart;
            weight += Vec3::new(aside, 0.0, ahead);
        }
        body.spin += self.accelerate(body.spin, loads.moment, mass / self.mass, turn) * h;
        body.spin = body.spin.clamp_length_max(20.0);
        body.velocity += body.rotation * (force / weight) * h;
        body.at += body.velocity * h;
        let q = Quat::from_scaled_axis(body.rotation * body.spin * h);
        body.rotation = (q * body.rotation).normalize();
    }

    fn accelerate(&self, spin: Vec3, moment: Vec3, scale: f32, water: f32) -> Vec3 {
        let i = self.inertia * scale + Vec3::Y * water;
        let yz = self.inertia_yz * scale;
        let turning = Vec3::new(
            i.x * spin.x,
            i.y * spin.y + yz * spin.z,
            yz * spin.y + i.z * spin.z,
        );
        let m = moment - spin.cross(turning);
        let det = (i.y * i.z - yz * yz).max(1e-6);
        Vec3::new(
            m.x / i.x,
            (m.y * i.z - m.z * yz) / det,
            (m.z * i.y - m.y * yz) / det,
        )
    }
}

/// Sol sous un point : hauteur au début du pas et vitesse de montée.
#[derive(Debug, Clone, Copy, Default)]
struct Spot {
    height: f32,
    climb: f32,
    grip: f32,
    /// Ce que le sable, la neige ou la boue retient (N).
    mire: f32,
}

impl Spot {
    /// Le même sol, dans lequel on s'enfonce.
    fn soaked(mut self, mire: Option<Mire>, dt: f32) -> Self {
        if let Some(m) = mire {
            self.height -= m.sink[0];
            self.climb -= (m.sink[1] - m.sink[0]) / dt;
            self.grip = self.grip.min(m.grip);
            self.mire = m.drag;
        }
        self
    }
}

/// Bras pendant un pas, dans le repère du centre de gravité.
struct Hung<'a> {
    arm: &'a Arm,
    /// Poids mobiles, voir [`Arm::weights`].
    weights: Vec<(Vec3, Vec3, f32)>,
    tip: Vec3,
    /// Charge au bout (kg).
    payload: f32,
    /// Milieu du godet.
    bucket: Vec3,
    /// Terre soulevée (kg).
    soil: f32,
    /// Sens où l'outil se remplit (monde).
    bite: Vec3,
}

struct Road {
    normal: Vec3,
    /// Sol sous les galets de chaque chenille.
    tracks: Vec<[Spot; ROLLERS]>,
    /// Sol sous le bout du bras (m).
    tip: f32,
    /// Profondeur du bout du bras sous ce sol (m), négative au-dessus.
    deep: f32,
    /// Ce sol, s'il se creuse.
    earth: Option<&'static Earth>,
    wheels: Vec<Spot>,
    floor: Spot,
    /// Hauteur du sol sous le véhicule, même en vol.
    below: f32,
}

/// Contact d'une roue : force dans le monde et point d'application (repère du véhicule).
#[allow(clippy::too_many_arguments)]
fn roll(
    m: &Machine,
    w: &Wheel,
    at: Vec3,
    body: &Motion,
    ground: (f32, f32, Vec3, f32),
    o: &Orders,
    angle: f32,
    power: f32,
    k: f32,
) -> Option<(Vec3, Vec3)> {
    let (height, climb, normal, grip) = ground;
    let centre = body.at + body.rotation * at;
    // Une roue cassée traîne sur sa jante.
    let radius = w.radius * (0.7 + 0.3 * k);
    let gap = (centre.y - height) * normal.y - radius;
    let mass = w.load * m.mass;
    let omega = std::f32::consts::TAU * w.frequency;
    let static_sag = GRAVITY / (omega * omega);
    let sag = static_sag - gap;
    if sag <= 0.0 {
        return None;
    }
    let contact = at + body.rotation.inverse() * (-normal * radius);
    let v = body.velocity + body.rotation * body.spin.cross(contact) - Vec3::Y * climb;
    let sink = -v.dot(normal);
    let ratio = if sink > 0.0 { w.bump } else { w.rebound };
    let mut load = mass * (omega * omega * sag + 2.0 * ratio * omega * sink);
    let over = sag - static_sag - w.travel;
    if over > 0.0 {
        load += mass * (omega * omega * 8.0 * over + 2.0 * omega * sink.max(0.0));
    }
    let load = load.clamp(0.0, 12.0 * m.mass * GRAVITY);
    let ahead = body.rotation * Quat::from_rotation_y(angle) * Vec3::NEG_Z;
    let ahead = (ahead - normal * ahead.dot(normal)).normalize_or(Vec3::NEG_Z);
    let side = ahead.cross(normal);
    let (vx, vy) = (v.dot(ahead), v.dot(side));
    let mu = grip * (0.4 + 0.6 * k);
    let most = mu * load;
    // Un pneu délesté dérive moins : sa rigidité suit la charge à la puissance 0,4.
    let peak = 0.08 * (load / (mass * GRAVITY)).clamp(0.05, 3.0).powf(0.6);
    let slip = vy / (peak * vx.abs() + 0.25);
    let mut across = -most * slip / (1.0 + slip * slip).sqrt();
    let push = w.power * power * k * o.gas / vx.abs().max(2.5) * 0.92;
    // Antipatinage : l'aide garde de l'adhérence pour tenir la trajectoire.
    let push = push.clamp(-grip_left(m, most), grip_left(m, most));
    let hold = o.brake * w.brake * k * m.mass * GRAVITY + 0.012 * load;
    let mut along = push - hold * vx / (vx.abs() + 0.2);
    let limit = if w.abs { 0.75 } else { 0.8 } * most;
    let locked = !w.abs && o.brake > 0.0 && along.abs() > most;
    along = along.clamp(-limit, limit);
    if locked {
        across *= 0.3;
    }
    let total = (along * along + across * across).sqrt();
    if total > most {
        along *= most / total;
        across *= most / total;
    }
    Some((normal * load + ahead * along + side * across, contact))
}

/// Chenille au sol : force, moment (repère du véhicule), retenue de la bande (N) et part du
/// poids portée.
fn crawl(
    m: &Machine,
    t: &Track,
    at: Vec3,
    body: &Motion,
    (spots, normal, time): (&[Spot; ROLLERS], Vec3, f32),
    belt: f32,
    k: f32,
) -> (Vec3, Vec3, f32, f32) {
    let mut out = (Vec3::ZERO, Vec3::ZERO, 0.0, 0.0);
    let mass = m.mass * t.load / ROLLERS as f32;
    let omega = std::f32::consts::TAU * t.frequency;
    let ahead = body.rotation * Vec3::NEG_Z;
    let ahead = (ahead - normal * ahead.dot(normal)).normalize_or(ahead);
    let right = ahead.cross(normal);
    for (i, spot) in spots.iter().enumerate() {
        let arm = at + contact(t, i);
        let turned = body.rotation * arm;
        let v = body.velocity + body.rotation * body.spin.cross(arm);
        let squash = (spot.height + spot.climb * time - body.at.y - turned.y) * normal.y;
        let sink = spot.climb * normal.y - v.dot(normal);
        let hard = 10.0 * omega * omega * (squash - 0.1).max(0.0);
        let load = mass * (GRAVITY + omega * omega * squash + hard + 1.2 * omega * sink);
        let load = load.clamp(0.0, 6.0 * m.mass * GRAVITY);
        if load <= 0.0 {
            continue;
        }
        let slide = Vec2::new(v.dot(ahead) - belt, v.dot(right));
        let rub = shear(slide, spot.grip * t.grip * (0.4 + 0.6 * k), load);
        let mut push = normal * load + ahead * rub.x + right * rub.y;
        if spot.mire > 0.0 {
            push += resist(v, normal, spot.mire, 20.0 * mass);
        }
        let push = body.rotation.inverse() * push;
        out.0 += push;
        out.1 += arm.cross(push);
        out.2 += rub.x;
        out.3 += t.load / ROLLERS as f32;
    }
    out
}

fn grip_left(m: &Machine, most: f32) -> f32 {
    if m.assist >= 0.3 {
        0.7 * most
    } else {
        2.0 * most
    }
}

/// La structure touche le sol : force (monde), point, vitesse perdue.
fn scrape(m: &Machine, body: &Motion, floor: f32, normal: Vec3, out: &mut Loads) -> f32 {
    let mut lost = 0.0;
    let stiff = m.mass * 80.0;
    for i in 0..8 {
        let pick = |bit: usize, a: f32, b: f32| if i & bit == 0 { a } else { b };
        let corner = Vec3::new(
            pick(1, m.low.x, m.high.x),
            pick(2, m.low.y, m.high.y),
            pick(4, m.low.z, m.high.z),
        );
        let place = body.at + body.rotation * corner;
        let sunk = (floor - place.y) * normal.y;
        if sunk <= 0.0 {
            continue;
        }
        let v = body.velocity + body.rotation * body.spin.cross(corner);
        let into = -v.dot(normal);
        let press = (stiff * sunk + m.mass * 5.0 * into).max(0.0);
        let along = v + normal * into;
        let rub = -along.normalize_or_zero() * (0.45 * press).min(m.mass * 5.0 * along.length());
        out.push(corner, body.rotation.inverse() * (normal * press + rub));
        lost += press / m.mass * SUBSTEP;
    }
    lost
}

/// Avance un véhicule assemblé d'un pas `dt`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn step(
    built: &Built,
    m: &Machine,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let state = &mut n.machine;
    let rotation = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, s.roll);
    let mut body = Motion {
        at: s.position + rotation * m.cg,
        rotation,
        velocity: s.velocity + rotation * s.machine.spin.cross(m.cg),
        spin: s.machine.spin,
    };
    let water = ground
        .water_level(s.position.x, s.position.z)
        .filter(|w| *w > ground.height(s.position.x, s.position.z));
    // Une valeur pour tout le pas.
    let finite = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
    let floats = m.hulls().next().is_some();
    let waves = water.filter(|_| floats).and_then(|calm| {
        let ahead = (body.rotation * Vec3::NEG_Z).xz().normalize_or(Vec2::NEG_Y);
        let half = m.low.abs().max(m.high.abs()).xz();
        let centre = (body.at + body.velocity * (0.5 * dt)).xz();
        Waves::read(centre, ahead, half, calm, |points, out| {
            ground.water_levels(centre, points, out);
        })
    });
    let flow = Flow {
        water,
        warmth: ground.warmth(s.position),
        icing: ground.icing(s.position),
        wind: finite(ground.wind(s.position + Vec3::Y)),
        stream: if water.is_some() {
            finite(ground.current(s.position))
        } else {
            Vec3::ZERO
        },
        waves,
        far: dt > FAR_STEP,
    };
    let air = flow.air(body.at.y);
    let tip = built
        .land
        .arm
        .as_ref()
        .and_then(|arm| arm.tip(&s.land.arm))
        .map(|p| p - m.cg);
    let road = survey(m, &body, s, tip, ground, dt);
    let dry = m.endurance > 0.0 && state.used >= 1.0;
    // Compartiments pleins : le moteur se noie.
    let drowned = floats && m.flooded(&state.water) > 0.6 * m.displacement() * WATER_DENSITY;
    let pressed = |bit: u8| input.pressed(bit) && s.last_buttons & bit == 0;
    if built.flies() {
        if pressed(BUTTON_ENGINE) {
            n.flags ^= FLAG_ENGINE_OFF;
        }
        if pressed(BUTTON_CONFIG) {
            state.flight.lever = (state.flight.lever + 1) % 3;
            if m.canopy().is_some() {
                state.flight.lever = 2;
            }
        }
    }
    let power = if dry || drowned || n.flags & FLAG_ENGINE_OFF != 0 {
        0.0
    } else {
        m.engine_health(&state.health)
    };
    let flight = state.flight;
    // Dans l'air mince, tout avion vole plus vite pour la même portance.
    let thin = air.density_ratio().max(0.01).sqrt();
    let stall = m.stall_speed_with(flight.flaps, flight.ice).unwrap_or(0.0) / thin;

    // Gaz mémorisés : avion toujours, les autres selon l'aide.
    if built.family == VehicleKind::Plane {
        if input.pressed(BUTTON_THROTTLE_UP) {
            n.throttle = (s.throttle + 0.5 * dt).min(1.0);
            n.flags &= !FLAG_CRASHED;
        } else if input.pressed(BUTTON_THROTTLE_DOWN) {
            n.throttle = (s.throttle - 0.5 * dt).max(0.0);
        }
        if n.flags & FLAG_CRASHED != 0 {
            n.throttle = 0.0;
        }
    }
    let mut lowest = body.at.y - m.rest() - m.cg.y - road.below;
    // Posé dans la scène en partie sous le sol : remis dessus, au lieu d'être catapulté par ses
    // ressorts. Un véhicule qui a déjà roulé touche le sol ou bouge.
    let placed = !s.has(FLAG_GROUNDED) && body.velocity == Vec3::ZERO && body.spin == Vec3::ZERO;
    if placed && lowest < -0.1 && matches!(built.family, VehicleKind::Car | VehicleKind::Moto) {
        body.at.y -= lowest;
        lowest = 0.0;
    }
    let view = View {
        rotation: body.rotation,
        velocity: body.velocity,
        // Un avion se pilote à sa vitesse dans l'air ; les autres, par rapport au sol.
        local: body.rotation.inverse()
            * if built.family == VehicleKind::Plane && !s.has(FLAG_GROUNDED) {
                body.velocity - flow.wind
            } else {
                body.velocity
            },
        throttle: n.throttle,
        on_ground: s.has(FLAG_GROUNDED),
        height: lowest,
        // En virage, l'aile porte plus que le poids.
        stall: stall / s.roll.cos().max(0.25).sqrt(),
        glide: m.best_glide().map_or(0.0, |(speed, _)| speed / thin),
        power,
    };
    let mut o = orders(built.family, m, &view, input);
    // Poussée progressive : moteurs et hélices ne répondent pas d'un coup.
    // Un réacteur met plusieurs secondes à prendre ses tours.
    let quick = if m.breathes() { 0.25 } else { 2.5 };
    state.gas += (o.gas - state.gas).clamp(-quick * dt, quick * dt);
    if !matches!(
        built.family,
        VehicleKind::Car | VehicleKind::Moto | VehicleKind::Horse
    ) {
        o.gas = state.gas;
    }

    // Frein à main serré, les commandes passent au bras.
    let working = built.land.arm.is_some() && input.pressed(BUTTON_HANDBRAKE);
    if let Some(arm) = &built.land.arm {
        let key = |plus: u8, minus: u8| {
            f32::from(i8::from(input.pressed(plus)) - i8::from(input.pressed(minus)))
        };
        let mut ask = [0.0; MAX_LINKS + 1];
        if working {
            ask = [
                -f32::from(input.x),
                f32::from(input.y),
                key(BUTTON_THROTTLE_UP, BUTTON_THROTTLE_DOWN),
                key(BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT),
                0.0,
            ];
            o.gas = 0.0;
            o.steer = 0.0;
            o.brake = 1.0;
        }
        let down = body.rotation.inverse() * Vec3::NEG_Y;
        let held = match (arm.digger, road.earth) {
            (Some(tool), Some(soil)) if road.deep > 0.0 => Resistance {
                cut: tool.cut_force(soil, road.deep),
                sink: tool.bearing(soil, road.deep),
            },
            _ => Resistance::default(),
        };
        if power > 0.0 {
            n.land.arm = arm.step(&s.land.arm, &ask, down, held, m.power * power, dt);
        }
    }
    let track = m.elements.iter().find_map(|(at, _, e)| match e {
        Element::Track(t) => Some((at.x.abs() * 2.0, t.top)),
        _ => None,
    });
    let goals = track.map_or([0.0; 2], |(apart, top)| {
        // Sur place, un tour en douze secondes environ ; en marche, un virage plus doux.
        let quickest = (2.0 * top / apart.max(0.5)).min(0.6);
        let speed = if o.brake > 0.0 && o.gas == 0.0 {
            0.0
        } else {
            o.gas.max(-0.7) * top
        };
        belts(speed, o.steer * quickest, apart, top)
    });

    if m.balance && m.assist >= 0.3 {
        // Ni cabrage ni bascule vers l'avant : gaz et freins se relâchent quand une roue lève.
        let (sin, cos) = s.yaw.sin_cos();
        let slope = (road.normal.x * sin + road.normal.z * cos).atan2(road.normal.y);
        let nose = s.pitch - slope;
        o.gas *= (1.0 - (nose - 0.05) * 10.0).clamp(0.0, 1.0);
        o.brake *= (1.0 + (nose + 0.05) * 10.0).clamp(0.0, 1.0);
        // Penché, le pneu tient déjà le virage : il reste moins pour freiner.
        o.brake *= (1.0 - s.roll.abs()).max(0.15);
    }

    // Portance verticale : tient la vitesse de montée demandée.
    let mass = m.mass - m.fuel * state.used.clamp(0.0, 1.0);
    let upright = (body.rotation * Vec3::Y).y.max(0.5);
    let hover = m.hover_thrust();
    let mut drive = Drive {
        turn: Vec3::ZERO,
        gas: o.gas,
        ..Drive::default()
    };
    if built.family == VehicleKind::Boat && drive.gas > 0.0 {
        // Nez trop haut, ou coque sortie de l'eau : l'aide lève le pied, comme un pilote.
        let nose = (body.rotation * Vec3::NEG_Z).y;
        let calm = 1.0 - ((nose - 0.08) / 0.12).clamp(0.0, 1.0);
        drive.gas *= 1.0 + (calm - 1.0) * m.assist;
    }
    if m.has_sails() {
        // Hisser et affaler. L'aide choque les écoutes quand la gîte devient forte.
        let hoist = if o.sheet == 0.0 {
            0.0
        } else {
            o.sheet * 0.4 * dt
        };
        n.throttle = (s.throttle + hoist).clamp(0.0, 1.0);
        let heel = 1.0 - (body.rotation * Vec3::Y).y.clamp(-1.0, 1.0);
        let ease = (1.0 - (heel - 0.09) * 12.0).clamp(0.05, 1.0);
        drive.canvas = n.throttle * (1.0 + (ease - 1.0) * m.assist);
        drive.sheets = m.sheets(&body, &flow);
    }
    if hover > 0.0 {
        let resting = s.has(FLAG_GROUNDED) && o.climb <= 0.0;
        let wanted = if resting {
            0.0
        } else {
            let pull = (o.climb - body.velocity.y) * 3.0 + GRAVITY;
            let hold = mass * GRAVITY / upright / hover;
            let limit = m.rotor_limit(&flight, hold, lowest, -body.velocity.y, power > 0.05);
            (mass * pull / upright / hover).max(0.0).min(limit)
        };
        let direct = (s.throttle
            + 0.4
                * dt
                * f32::from(
                    i8::from(input.pressed(BUTTON_THROTTLE_UP))
                        - i8::from(input.pressed(BUTTON_THROTTLE_DOWN)),
                ))
        .clamp(0.0, 1.0);
        let target = direct + (wanted - direct) * m.assist;
        n.throttle = s.throttle + (target - s.throttle).clamp(-2.0 * dt, 2.0 * dt);
        drive.lift = n.throttle;
    }

    // Ballasts : équilibre à la profondeur voulue.
    let mut tanks = 0.0;
    let mut hold = Vec3::ZERO;
    let mut fill_time = 1.0f32;
    let mut bottles = 0.0;
    for (at, _, e) in &m.elements {
        if let Element::Ballast {
            volume,
            fill_time: t,
            air,
        } = e
        {
            bottles += air * volume;
            tanks += volume;
            hold += *at * *volume;
            fill_time = fill_time.max(*t);
        }
    }
    if tanks > 0.0 {
        hold /= tanks;
        let spare = (m.displacement() * WATER_DENSITY - mass) / (WATER_DENSITY * tanks);
        let surfaced = water.is_none_or(|w| body.at.y + m.high.y * 0.8 > w);
        let target = if surfaced && o.climb >= 0.0 {
            0.0
        } else {
            spare + (body.velocity.y - o.climb) * 0.4 / (spare.abs() * 2.0 + 0.2)
        };
        let step = dt / fill_time;
        let mut change = (target.clamp(0.0, 1.0) - state.ballast).clamp(-step, step);
        // Chasser l'eau à l'air comprimé : à 10 m, il faut deux fois plus d'air qu'en
        // surface (Boyle et Mariotte). Les petites corrections se font à la pompe.
        if o.climb > 0.0 && change < 0.0 && bottles > 0.0 {
            let deep = water.map_or(0.0, |w| (w - body.at.y).max(0.0));
            let price = tanks * (1.0 + deep / ATMOSPHERE_HEAD) / bottles;
            change = change.max(-(1.0 - state.air).max(0.0) / price);
            state.air = (state.air - change * price).min(1.0);
        } else if surfaced {
            state.air = (state.air - dt / AIR_REFILL).max(0.0);
        }
        state.ballast = (state.ballast + change).clamp(0.0, 1.0);
    }
    let water_mass = tanks * state.ballast * WATER_DENSITY;
    let burst = floats && m.flood(&body, &flow, state, dt);
    let flooded = m.flooded(&state.water);
    let hung = built.land.arm.as_ref().map(|arm| {
        let now = &n.land.arm;
        let tip = arm.tip(now).unwrap_or_default() - m.cg;
        let weights = arm.weights(now);
        let bucket = weights.last().map_or(tip, |w| w.1 - m.cg);
        Hung {
            arm,
            weights,
            tip,
            payload: now.payload,
            bucket,
            soil: arm.lifted(now),
            bite: body.rotation * arm.bite(now),
        }
    });
    let carried = m.balloon().map_or(0.0, |(_, b)| {
        b.hot.carried_air(m.balloon_heat(b, &flight), &air)
    });
    let whole =
        mass + water_mass + flooded + carried + hung.as_ref().map_or(0.0, |h| h.payload + h.soil);
    let scale = whole / m.mass;

    // Braquage : la vitesse de virage que les pneus tiennent, corrigée par l'écart mesuré.
    let ahead = -view.local.z;
    let turning = if m.wheelbase > 0.0 {
        let count = road.wheels.len().max(1) as f32;
        let grip = road.wheels.iter().map(|w| w.grip).sum::<f32>() / count;
        let hold = if m.balance { 0.85 } else { 0.8 };
        let most = hold * grip * GRAVITY / ahead.abs().max(1.0);
        let sharp = ahead * o.steer.abs() / m.wheelbase;
        (o.steer.signum() * sharp).clamp(-most, most)
    } else {
        0.0
    };
    let guided = if m.balance { 1.0 } else { m.assist };
    let helped = (m.wheelbase * turning / ahead.abs().max(1.0) * ahead.signum()).atan()
        + m.wheelbase * (turning - s.yaw_rate) / ahead.abs().max(8.0) * ahead.signum();
    let slow = 1.0 - (ahead.abs() / 3.0).min(1.0);
    let helped = helped + (o.steer - helped) * slow;
    let angle = o.steer + (helped - o.steer) * guided;
    n.steer += (angle - s.steer).clamp(-2.5 * dt, 2.5 * dt);
    n.steer = n.steer.clamp(-1.0, 1.0);

    // Commandes de rotation : ce qu'il faut de moment, divisé par ce que les pièces donnent.
    let aero = m.aero(&body, flow, &drive, &state.health, flight, road.below);
    let authority = m.authority(&body, flow, &drive, &state.health, power, &aero);
    let (energy, available) = (m.rotor_energy(), m.rotor_power() * power);
    let mut aero = aero;
    let steps = (dt / SUBSTEP).ceil().max(1.0);
    let h = dt / steps;
    let trailers = &built.land.trailers;
    let mut convoy = (!trailers.is_empty()).then(|| {
        Convoy::start(
            trailers,
            &s.land.tows,
            (s.position, rotation, built.land.hook),
            (s.velocity, rotation * s.machine.spin),
            ground,
            (s.car.wet, s.car.snow),
            dt,
        )
    });
    // Un gouvernail de pétrolier ne donne que quelques dix-millièmes de radian par seconde².
    let least = if m.ship.is_some() { 1e-6 } else { 1e-3 };
    let mut touching = 0.0f32;
    let mut lost = 0.0f32;
    for i in 0..steps as u32 {
        let time = i as f32 * h;
        let error = o.turn - body.spin;
        let inertia = m.inertia * scale;
        let need = inertia * error * 8.0 + state.trim;
        let mut turn = Vec3::ZERO;
        for axis in 0..3 {
            let most = authority[axis];
            if most.abs() > inertia[axis] * least {
                let c = need[axis] / most;
                turn[axis] = c.clamp(-1.0, 1.0);
                if c.abs() < 1.0 {
                    state.trim[axis] += inertia[axis] * error[axis] * 20.0 * h;
                }
            } else {
                state.trim[axis] = 0.0;
            }
        }
        drive.turn = o.stick + (turn - o.stick) * m.assist;
        let mut loads = m.fluid(&body, flow, &drive, &state.health, power, &aero);
        aero.flight.rotor = spin_rotor(aero.flight.rotor, energy, loads.shaft, available, h);
        let down = body.rotation.inverse() * Vec3::NEG_Y;
        loads.force += down * (mass * GRAVITY);
        if water_mass > 0.0 {
            loads.push(hold, down * (water_mass * GRAVITY));
        }
        if flooded > 0.0 {
            m.bilge(&state.water, down, &mut loads);
        }
        if let Some(Hung {
            arm,
            weights,
            tip,
            payload,
            bucket,
            soil,
            bite,
        }) = &hung
        {
            // La masse comprend déjà le bras au repos : seul son déplacement compte.
            for (rest, now, weight) in weights {
                let pull = down * (weight * GRAVITY);
                loads.push(*now - m.cg, pull);
                loads.push(*rest - m.cg, -pull);
            }
            loads.push(*tip, down * (payload * GRAVITY));
            loads.push(*bucket, down * (soil * GRAVITY));
            // Le bout du bras posé au sol porte une partie de l'engin.
            let place = body.at + body.rotation * *tip;
            let deep = road.tip - place.y;
            let v = body.velocity + body.rotation * body.spin.cross(*tip);
            let flat = Vec3::new(v.x, 0.0, v.z);
            let bearing = |deep: f32| m.mass * (120.0 * deep - 6.0 * v.y).clamp(0.0, 0.8 * GRAVITY);
            let bites = flat.dot(*bite) > 0.0;
            // Tas poussé par une lame, posé sur le sol.
            let heap = match arm.digger {
                Some(t) if t.shape == ToolShape::Blade && bites && deep > -0.5 => {
                    0.6 * n.land.arm.soil * GRAVITY
                }
                _ => 0.0,
            };
            if deep > 0.0 || heap > 0.0 {
                let (press, hold) = match (arm.digger, road.earth) {
                    _ if deep <= 0.0 => (0.0, 0.0),
                    (Some(tool), Some(soil)) => {
                        // Les dents entrent dans la terre ; le dos de l'outil, non.
                        let whole = bearing(deep - 0.9 * tool.height);
                        // En avançant, le tranchant s'enfonce bien plus facilement.
                        let slice = 1.0 - 0.7 * (flat.dot(*bite) / 0.3).clamp(0.0, 1.0);
                        let hard = slice * tool.bearing(soil, deep);
                        let press = bearing(deep).min(hard).max(whole);
                        let cut = if bites {
                            tool.cut_force(soil, deep)
                        } else {
                            0.0
                        };
                        (press, cut.max(0.5 * press))
                    }
                    _ => (bearing(deep), 0.5 * bearing(deep)),
                };
                let rub = flat * (-(hold + heap) / flat.length().max(0.2));
                loads.push(*tip, body.rotation.inverse() * (Vec3::Y * press + rub));
            }
        }
        touching = 0.0;
        let mut wheel = 0;
        let mut crawler = 0;
        for (at, part, e) in &m.elements {
            let Element::Track(t) = e else { continue };
            let spots = road.tracks.get(crawler).copied().unwrap_or_default();
            crawler += 1;
            let k = m.health(&state.health, *part);
            let side = usize::from(at.x > 0.0);
            let belt = n.land.wheels[side];
            let (force, moment, drag, carried) =
                crawl(m, t, *at, &body, (&spots, road.normal, time), belt, k);
            loads.force += force;
            loads.moment += moment;
            touching += carried;
            n.land.wheels[side] = belt_step(t, belt, goals[side] * k, drag, power * k, h);
        }
        for (at, part, e) in &m.elements {
            let Element::Wheel(w) = e else { continue };
            let spot = road.wheels.get(wheel).copied().unwrap_or_default();
            wheel += 1;
            if w.retracts && flight.gear < 0.95 {
                continue;
            }
            let k = m.health(&state.health, *part);
            // Une roue à l'arrière qui braque tourne dans l'autre sens.
            let side = if at.z > 0.0 { -1.0 } else { 1.0 };
            let angle = (n.steer * side).clamp(-w.steer, w.steer);
            let at_ground = (
                spot.height + spot.climb * time,
                spot.climb,
                road.normal,
                spot.grip * w.grip,
            );
            if let Some((mut force, point)) = roll(m, w, *at, &body, at_ground, &o, angle, power, k)
            {
                if spot.mire > 0.0 {
                    let v = body.velocity + body.rotation * body.spin.cross(point);
                    force += resist(v, road.normal, spot.mire, 20.0 * m.mass * w.load);
                }
                loads.push(point, body.rotation.inverse() * force);
                touching += w.load;
            }
        }
        if m.balance && touching > 0.0 {
            loads.moment.z += rider(m, &body, turning, scale);
            // La chasse de la fourche ramène la moto dans son virage.
            let most = 0.5 * m.mass * scale * GRAVITY * m.wheelbase;
            let local = body.rotation.inverse() * body.velocity;
            let slide = (local.x / local.z.abs().max(3.0)).clamp(-0.5, 0.5);
            let error = turning - (body.rotation * body.spin).y - 6.0 * slide;
            loads.moment.y += (m.inertia.y * scale * 25.0 * error).clamp(-most, most);
        }
        let floor = road.floor.height + road.floor.climb * time;
        let hit = scrape(m, &body, floor, road.normal, &mut loads);
        if hit > 0.0 {
            lost += (hit - 1.5 * GRAVITY * h).max(0.0);
            touching = touching.max(0.5);
        }
        if let Some(convoy) = &mut convoy {
            let pull = Pull {
                com: body.at,
                rotation: body.rotation,
                velocity: body.velocity,
                omega: body.rotation * body.spin,
                mass: whole,
                inertia: m.inertia * scale,
                force: body.rotation * loads.force,
                moment: body.rotation * loads.moment,
                hook: built.land.hook - m.cg,
            };
            let (force, moment) = convoy.substep(h, time, &pull, o.brake);
            loads.force += body.rotation.inverse() * force;
            loads.moment += body.rotation.inverse() * moment;
        }
        m.advance(&mut body, &loads, whole, h);
    }

    state.flight = aero.flight;
    n.flags &= !FLAG_STALL;
    if built.flies() {
        let now = Configuration {
            on_ground: touching > 0.0,
            speed: (body.velocity - flow.wind).length(),
            stall: m.stall_speed().unwrap_or(0.0),
            rise: body.velocity.y,
            height: lowest,
            icing: flow.icing,
        };
        m.configure(&mut state.flight, &now, &air, dt);
        m.heat(&mut state.flight, &body, &air, o.climb, power > 0.0, dt);
        // La dérive d'un hélicoptère qui descend n'a rien à alerter.
        let winged = now.stall > 0.0;
        if winged && aero.stalled > 0.3 && touching <= 0.0 && now.speed > 3.0 {
            n.flags |= FLAG_STALL;
        }
    }

    // Réservoir et usure : moteurs et propulseurs.
    let work = o.gas.abs().max(drive.lift);
    built.age(state, work, dt);
    if m.endurance > 0.0 && !dry {
        state.used = (state.used + work * dt / m.endurance).min(1.0);
    }
    if let Some(convoy) = &convoy {
        convoy.finish(body.rotation, &mut n.land.tows);
    }
    state.spin = body.spin;
    (n.yaw, n.pitch, n.roll) = body.rotation.to_euler(EulerRot::YXZ);
    let origin = body.rotation * m.cg;
    n.position = body.at - origin;
    n.velocity = body.velocity - (body.rotation * body.spin).cross(origin);
    if let Some(arm) = built.land.arm.as_ref().filter(|a| a.digger.is_some()) {
        let from = dig::Pose {
            at: s.position,
            rotation,
            arm: &s.land.arm,
        };
        let to = dig::Pose {
            at: n.position,
            rotation: body.rotation,
            arm: &n.land.arm,
        };
        n.land.arm.soil = arm.haul(from, to, road.tip, road.earth, dt);
    }
    n.yaw_rate = (body.rotation * body.spin).y;
    n.speed = -(body.rotation.inverse() * n.velocity).z;
    n.sink = -n.velocity.y;
    n.flags &= !(FLAG_GROUNDED | FLAG_IN_WATER);
    if touching > 0.0 {
        n.flags |= FLAG_GROUNDED;
    }
    if water.is_some_and(|w| body.at.y + m.low.y < w) {
        n.flags |= FLAG_IN_WATER;
        if matches!(built.family, VehicleKind::Boat | VehicleKind::Submarine) {
            n.flags |= FLAG_GROUNDED;
        }
    }
    if burst {
        n.flags |= FLAG_CRASHED;
    }
    if lost > 2.0 {
        let change = body.rotation.inverse() * road.normal * lost;
        built.crash(&mut n.machine, change);
        if lost > 10.0 {
            n.flags |= FLAG_CRASHED;
        }
    }
    n
}

/// Équilibre d'un deux-roues : le pilote penche la machine de l'angle du virage.
fn rider(m: &Machine, body: &Motion, turn: f32, scale: f32) -> f32 {
    let (_, _, roll) = body.rotation.to_euler(EulerRot::YXZ);
    let speed = -(body.rotation.inverse() * body.velocity).z;
    // Entre le virage voulu et le virage réel : il anticipe sans perdre l'équilibre.
    let turn = 0.4 * turn + 0.6 * (body.rotation * body.spin).y;
    let lean = (speed * turn / GRAVITY).atan();
    let height = -m.low.y.min(-0.3);
    let inertia = m.inertia.z * scale + m.mass * scale * height * height;
    let want = inertia * ((lean - roll) * 60.0 - body.spin.z * 14.0);
    let most = m.mass * scale * GRAVITY * height * 1.5;
    want.clamp(-most, most)
}

/// Sol sous les roues et sous la structure, lu une fois par pas.
fn survey(
    m: &Machine,
    body: &Motion,
    s: &VehicleState,
    tip: Option<Vec3>,
    ground: &dyn Ground,
    dt: f32,
) -> Road {
    let turn = Quat::from_rotation_y(s.yaw_rate * dt);
    let look = |at: Vec3, rubber: Option<&Wheel>| {
        let arm = body.rotation * at;
        let a = body.at + arm;
        let b = body.at + body.velocity * dt + turn * arm;
        let height = ground.height(a.x, a.z);
        let mire = rubber.and_then(|w| {
            let load = w.load * m.mass * GRAVITY;
            let tread = wheel_tread(w.radius, w.load * m.mass);
            let ahead = body.rotation * Vec3::NEG_Z;
            Mire::under(ground, (a, b - a), ahead, load, &tread)
        });
        Spot {
            height,
            climb: (ground.height(b.x, b.z) - height) / dt,
            mire: 0.0,
            grip: rubber.map_or(0.0, |w| {
                let under = Vec3::new(a.x, height, a.z);
                let wet = (ground.puddle(under)).map_or(s.car.wet, |p| {
                    ((p.film + p.depth) / se_sky::FILM).clamp(0.0, 1.0)
                });
                ground
                    .surface(a.x, a.z)
                    .grip(wet, s.car.snow, w.winter)
                    .grip
            }),
        }
        .soaked(mire, dt)
    };
    let floor = look(Vec3::ZERO, None);
    let reach = m.low.abs().max(m.high.abs()).length() + m.rest().abs() + 1.0;
    if body.at.y + body.velocity.y.min(0.0) * dt - floor.height > reach {
        // En l'air : rien à lire sous les roues.
        return Road {
            normal: Vec3::Y,
            tracks: Vec::new(),
            tip: f32::MIN,
            deep: f32::MIN,
            earth: None,
            wheels: Vec::new(),
            floor: Spot {
                height: f32::MIN / 2.0,
                ..Spot::default()
            },
            below: floor.height,
        };
    }
    let place = tip.map(|tip| body.at + body.rotation * tip);
    let mut under = place.map_or(f32::MIN, |p| ground.height(p.x, p.z));
    let mut earth = None;
    if let Some((soil, top)) = place
        .filter(|p| under - p.y > -1.0)
        .and_then(|p| ground.earth(p.with_y(under)))
    {
        (under, earth) = (top, Some(soil));
    }
    Road {
        normal: ground.normal(body.at.x, body.at.z),
        tracks: m
            .elements
            .iter()
            .filter_map(|(at, _, e)| match e {
                Element::Track(t) => Some(std::array::from_fn(|i| {
                    let arm = body.rotation * (*at + contact(t, i));
                    let (a, b) = (body.at + arm, body.at + body.velocity * dt + turn * arm);
                    let height = ground.height(a.x, a.z);
                    let spot = Spot {
                        height,
                        mire: 0.0,
                        climb: (ground.height(b.x, b.z) - height) / dt,
                        grip: ground
                            .surface(a.x, a.z)
                            .grip(s.car.wet, s.car.snow, 0.5)
                            .grip
                            // Les patins mordent mieux qu'un pneu dans la terre.
                            .max(0.55),
                    };
                    let load = t.load * m.mass * GRAVITY;
                    let ahead = body.rotation * Vec3::NEG_Z;
                    let mut soft =
                        Mire::crawler(ground, (a, b - a), ahead, load, (t.width, t.length));
                    if let Some(soft) = &mut soft {
                        soft.drag /= ROLLERS as f32;
                    }
                    spot.soaked(soft, dt)
                })),
                _ => None,
            })
            .collect(),
        tip: under,
        deep: place.map_or(f32::MIN, |p| under - p.y),
        earth,
        wheels: m
            .elements
            .iter()
            .filter_map(|(at, _, e)| match e {
                Element::Wheel(w) => Some(look(*at, Some(w))),
                _ => None,
            })
            .collect(),
        below: floor.height,
        floor,
    }
}
