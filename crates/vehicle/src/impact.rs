//! Choc : échange d'impulsion entre corps rigides vus de dessus (lacet compris).
//!
//! Sert aux voitures réalistes contre le décor et à tous les véhicules entre eux. La
//! quantité de mouvement et le moment cinétique sont conservés ; l'énergie perdue déforme
//! la tôle ([`crate::damage::crush`]).

use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};

use crate::damage::crush::{BUMPER, Law, Pulse, Sheet, Strips, absorbed, outline, shock};
use crate::damage::{Told, crushed};
use crate::params::{VehicleKind, VehicleParams};
use crate::real::sim::{current_mass, dent, yaw_inertia};
use crate::state::VehicleState;

/// Frottement tôle contre tôle.
pub const BODY_FRICTION: f32 = 0.5;

/// Corps à plat : vitesses en (x, z), lacet positif vers la gauche.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Centre de gravité (m).
    pub center: Vec2,
    /// Vitesse du centre de gravité (m/s).
    pub velocity: Vec2,
    /// Vitesse de lacet (rad/s).
    pub spin: f32,
    /// Inverse de la masse (1/kg), 0 pour un mur.
    pub inv_mass: f32,
    /// Inverse de l'inertie de lacet (1/(kg·m²)).
    pub inv_inertia: f32,
    /// Coque de bateau : elle glisse contre une bouée ou un quai, rien ne la règle sur les
    /// essais de choc des voitures.
    pub afloat: bool,
}

/// Bras de levier : vitesse d'un point à `arm` du centre pour un lacet de 1 rad/s.
fn lever(arm: Vec2) -> Vec2 {
    Vec2::new(arm.y, -arm.x)
}

fn forward(yaw: f32) -> Vec2 {
    let (sin, cos) = yaw.sin_cos();
    Vec2::new(-sin, -cos)
}

/// Centre de gravité devant la position du véhicule (m).
fn balance(params: &VehicleParams) -> f32 {
    match params.real_car() {
        Some(p) => p.wheelbase * (p.front_weight - 0.5),
        None => params.built().map_or(0.0, |b| -b.center().z),
    }
}

/// Vitesse (m/s) à laquelle un véhicule s'enfonce dans un obstacle fixe de normale `normal`, au
/// point `point`.
#[must_use]
pub fn approach(params: &VehicleParams, state: &VehicleState, point: Vec2, normal: Vec2) -> f32 {
    -Body::of(params, state).at(point).dot(normal)
}

impl Body {
    /// Mur : rien ne le bouge.
    #[must_use]
    pub fn wall() -> Self {
        Self {
            center: Vec2::ZERO,
            velocity: Vec2::ZERO,
            spin: 0.0,
            inv_mass: 0.0,
            inv_inertia: 0.0,
            afloat: false,
        }
    }

    /// Corps d'un véhicule.
    #[must_use]
    pub fn of(params: &VehicleParams, state: &VehicleState) -> Self {
        let mass = params
            .real_car()
            .map_or_else(|| params.mass(), |p| current_mass(p, &state.car));
        let inertia = match (params.real_car(), params.built()) {
            (Some(p), _) => yaw_inertia(p, mass),
            (None, Some(b)) => b.masses.inertia.y,
            _ => mass / 12.0 * (params.length().powi(2) + params.width().powi(2)),
        };
        let arm = forward(state.yaw) * balance(params);
        Self {
            center: Vec2::new(state.position.x, state.position.z) + arm,
            velocity: Vec2::new(state.velocity.x, state.velocity.z) + lever(arm) * state.yaw_rate,
            spin: state.yaw_rate,
            inv_mass: 1.0 / mass.max(1.0),
            inv_inertia: 1.0 / inertia.max(1.0),
            afloat: params.kind() == VehicleKind::Boat,
        }
    }

    /// Même véhicule, que rien ne peut dévier (trajet imposé).
    #[must_use]
    pub fn driven(self) -> Self {
        Self {
            inv_mass: 0.0,
            inv_inertia: 0.0,
            ..self
        }
    }

    fn at(&self, point: Vec2) -> Vec2 {
        self.velocity + lever(point - self.center) * self.spin
    }

    fn give(&mut self, impulse: Vec2, point: Vec2) {
        self.velocity += impulse * self.inv_mass;
        self.spin += lever(point - self.center).dot(impulse) * self.inv_inertia;
    }

    /// Facilité à bouger le point `point` dans la direction `axis` (1/kg).
    #[must_use]
    pub fn ease(&self, point: Vec2, axis: Vec2) -> f32 {
        let turn = lever(point - self.center).dot(axis);
        self.inv_mass + turn * turn * self.inv_inertia
    }

    /// Énergie de mouvement (J).
    #[must_use]
    pub fn energy(&self) -> f32 {
        let whole = |v: f32, inverse: f32| {
            if inverse > 0.0 {
                0.5 * v / inverse
            } else {
                0.0
            }
        };
        whole(self.velocity.length_squared(), self.inv_mass)
            + whole(self.spin * self.spin, self.inv_inertia)
    }

    /// Rend au véhicule les vitesses du corps, avec les dégâts d'une voiture réaliste dont la
    /// tôle, poussée vers `push`, s'enfonce de `depth` mètres.
    pub fn give_back(
        &self,
        params: &VehicleParams,
        state: &mut VehicleState,
        (push, depth): (Vec2, f32),
    ) {
        let old = Self::of(params, state);
        let arm = old.center - Vec2::new(state.position.x, state.position.z);
        let flat = self.velocity - lever(arm) * self.spin;
        state.velocity = Vec3::new(flat.x, state.velocity.y, flat.y);
        state.yaw_rate = self.spin;
        state.speed = flat.dot(forward(state.yaw));
        let change = self.velocity - old.velocity;
        if let Some(p) = params.real_car() {
            dent(p, state, push, depth);
        }
        if let Some(b) = params.built() {
            state.machine.spin.y += self.spin - old.spin;
            let local = state.rotation().inverse() * Vec3::new(change.x, 0.0, change.y);
            b.crash(&mut state.machine, local);
        }
    }
}

/// Part de la vitesse d'approche rendue par la tôle : un pare-chocs rebondit à faible
/// vitesse, une carrosserie se froisse à grande vitesse. Passe par les essais de choc (fiche 12) :
/// 0,17 à 30 km/h contre un poteau, 0,12 à 0,14 à 50 km/h contre un mur.
#[must_use]
pub fn restitution(closing: f32) -> f32 {
    0.11 + 0.32 * (-closing / 5.0).exp()
}

/// Un échange d'impulsion entre deux corps.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Exchange {
    /// Vitesse d'approche (m/s), 0 si les corps s'éloignaient déjà.
    pub closing: f32,
    /// Énergie prise par le frottement (J).
    pub rub: f32,
}

/// Échange l'impulsion d'un choc au point `point`, normale `normal` de `a` vers `b`.
pub fn collide(a: &mut Body, b: &mut Body, point: Vec2, normal: Vec2, friction: f32) -> Exchange {
    let relative = a.at(point) - b.at(point);
    let closing = relative.dot(normal);
    let ease = a.ease(point, normal) + b.ease(point, normal);
    if closing <= 0.0 || ease <= 0.0 {
        return Exchange::default();
    }
    let bounce = if a.afloat || b.afloat {
        0.08 + 0.36 * (-closing / 5.0).exp()
    } else {
        restitution(closing)
    };
    let push = (1.0 + bounce) * closing / ease;
    let side = normal.perp();
    let rub = a.ease(point, side) + b.ease(point, side);
    let slide = (relative.dot(side) / rub).clamp(-friction * push, friction * push);
    let impulse = normal * push + side * slide;
    a.give(-impulse, point);
    b.give(impulse, point);
    let after = a.at(point) - b.at(point);
    // Travail du frottement : l'impulsion par le glissement moyen.
    let rub = (slide * 0.5 * (relative + after).dot(side)).max(0.0);
    Exchange { closing, rub }
}

/// Résistance de la tôle de `params`, poussée vers `push` (repère du véhicule), et enfoncement
/// (m) que cette face avait déjà.
pub(crate) fn sheet_of(
    params: &VehicleParams,
    state: &VehicleState,
    push: Vec3,
    stiffness: f32,
) -> (Law, f32) {
    let law = Law::of(params, push, stiffness);
    let (front, rear) = crushed(params, state);
    let old = front * push.z.max(0.0).powi(2) + rear * (-push.z).max(0.0).powi(2);
    // `damage_rate` réduit la tôle froissée, pas la force du choc.
    let rate = rate(params);
    let from = if rate > 0.0 {
        old / rate / law.kept
    } else {
        0.0
    };
    (law, from)
}

/// Tôle que rencontre un obstacle sur un véhicule de coins `body` déjà raccourci par ses chocs.
/// `hit` : poussée, point et bouts de l'obstacle, dans le repère du véhicule.
pub(crate) fn strips_of(
    params: &VehicleParams,
    state: &VehicleState,
    law: &Law,
    (low, high): (Vec3, Vec3),
    (push, at, reach): (Vec3, Vec3, (f32, f32)),
) -> Option<Strips> {
    let (front, rear) = crushed(params, state);
    let low = low + Vec3::Z * front;
    let high = (high - Vec3::Z * rear).max(low);
    Strips::new(law, &outline(low, high, 0.0), push, at, reach)
}

/// Part de l'enfoncement que la tôle montre (réglage `damage_rate`).
pub(crate) fn rate(params: &VehicleParams) -> f32 {
    params.real_car().map_or(1.0, |p| p.damage_rate.max(0.0))
}

/// Un obstacle contre lequel une voiture se jette, à plat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    /// Point de contact.
    pub point: Vec2,
    /// Normale, qui sort de l'obstacle.
    pub normal: Vec2,
    /// Ce qui touche à gauche et à droite du point, le long de la face (m).
    pub reach: (f32, f32),
}

/// Ce qu'un obstacle fixe a fait à un véhicule.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WallHit {
    /// Vitesse d'approche (m/s) ; 0 : rien ne s'est passé.
    pub closing: f32,
    /// Énergie que la tôle absorbe (J).
    pub energy: f32,
    /// Changement de vitesse (m/s).
    pub jolt: f32,
    /// Déroulé du choc.
    pub told: Option<Told>,
}

/// Choc d'une voiture, de coins `body` dans son repère, contre un obstacle fixe.
pub fn hit_wall(
    params: &VehicleParams,
    state: &mut VehicleState,
    (low, high): (Vec3, Vec3),
    wall: Obstacle,
) -> WallHit {
    let Obstacle {
        point,
        normal,
        reach,
    } = wall;
    let mut body = Body::of(params, state);
    let old = body;
    let ease = body.ease(point, normal);
    let met = collide(&mut body, &mut Body::wall(), point, -normal, BODY_FRICTION);
    if met.closing <= 0.0 {
        return WallHit::default();
    }
    let back = Quat::from_rotation_y(state.yaw).inverse();
    let push = back * Vec3::new(normal.x, 0.0, normal.y);
    let at = back * Vec3::new(point.x - state.position.x, 0.0, point.y - state.position.z);
    let (law, from) = sheet_of(params, state, push, 1.0);
    let strips = (met.closing > BUMPER)
        .then(|| strips_of(params, state, &law, (low, high), (push, at, reach)))
        .flatten();
    let pulse = strips.map_or_else(Pulse::default, |strips| {
        let sheet = Sheet {
            law: &law,
            strips: &strips,
            from,
        };
        shock(&[sheet], met.closing, ease)
    });
    let taken = pulse.taken[0];
    let depth = taken.left * rate(params);
    body.give_back(params, state, (normal, depth));
    WallHit {
        closing: met.closing,
        energy: absorbed(met.closing, ease),
        jolt: (body.velocity - old.velocity).length(),
        told: Some(Told {
            pulse: Arc::new(pulse),
            sheet: 0,
            depth,
            stiffness: 1.0,
            mass: 1.0 / old.inv_mass,
            late: 0.0,
            lost: old.energy() - body.energy(),
            rub: met.rub,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::real::RealCarParams;

    fn car(name: &str, at: Vec3, yaw: f32, kmh: f32) -> (VehicleParams, VehicleState) {
        let params = VehicleParams::RealCar(RealCarParams::preset(name).unwrap());
        let v = kmh / 3.6;
        let way = forward(yaw) * v;
        let state = VehicleState {
            position: at,
            yaw,
            velocity: Vec3::new(way.x, 0.0, way.y),
            speed: v,
            ..VehicleState::default()
        };
        (params, state)
    }

    #[test]
    fn momentum_and_spin_are_conserved_and_energy_is_lost() {
        let (pa, a) = car("berline", Vec3::ZERO, 0.3, 70.0);
        let (pb, b) = car("camion", Vec3::new(-1.0, 0.0, -6.0), 2.0, 30.0);
        let (mut x, mut y) = (Body::of(&pa, &a), Body::of(&pb, &b));
        let total = |x: &Body, y: &Body| {
            let one = |b: &Body| {
                let p = b.velocity / b.inv_mass;
                let spin = b.spin / b.inv_inertia + lever(b.center).dot(p);
                let energy = 0.5 * b.velocity.length_squared() / b.inv_mass
                    + 0.5 * b.spin * b.spin / b.inv_inertia;
                (p, spin, energy)
            };
            let (u, v) = (one(x), one(y));
            (u.0 + v.0, u.1 + v.1, u.2 + v.2)
        };
        let before = total(&x, &y);
        let met = collide(
            &mut x,
            &mut y,
            Vec2::new(-0.6, -2.5),
            Vec2::new(-0.2, -1.0).normalize(),
            BODY_FRICTION,
        );
        let after = total(&x, &y);
        assert!(met.closing > 5.0 && met.rub > 0.0);
        assert!((before.0 - after.0).length() < 1e-3 * before.0.length());
        assert!((before.1 - after.1).abs() < 2e-3 * before.1.abs().max(1e4));
        assert!(after.2 < before.2, "un choc ne crée pas d'énergie");
    }

    const BODY: (Vec3, Vec3) = (Vec3::new(-0.9, 0.2, -2.2), Vec3::new(0.9, 1.45, 2.2));

    fn wall(x: f32) -> Obstacle {
        Obstacle {
            point: Vec2::new(x, -2.2),
            normal: Vec2::Y,
            reach: (-2.0, 2.0),
        }
    }

    #[test]
    fn a_wall_stops_crumples_and_turns_the_car() {
        let (p, start) = car("berline", Vec3::ZERO, 0.0, 60.0);
        let mut s = start;
        hit_wall(&p, &mut s, BODY, wall(0.0));
        assert!(s.speed < 0.0 && s.speed > -3.0, "rebond : {}", s.speed);
        assert!(s.car.damage[0] > 0.5 && s.car.damage[1] == 0.0);
        assert!(s.yaw_rate.abs() < 1e-3);
        // Coin avant droit : la voiture pivote vers la droite.
        let mut s = start;
        hit_wall(&p, &mut s, BODY, wall(0.9));
        assert!(s.yaw_rate < -0.5, "{}", s.yaw_rate);
        // À 4 km/h, le pare-chocs encaisse ; à 5, à peine une marque.
        let (p, mut s) = car("berline", Vec3::ZERO, 0.0, 5.0);
        hit_wall(&p, &mut s, BODY, wall(0.0));
        assert!(s.car.damage[0] < 0.01, "{:?}", s.car.damage);
        let (p, mut s) = car("berline", Vec3::ZERO, 0.0, 3.9);
        hit_wall(&p, &mut s, BODY, wall(0.0));
        assert_eq!(s.car.damage, [0.0; 4]);
    }
}
