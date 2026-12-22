//! Choc : échange d'impulsion entre corps rigides vus de dessus (lacet compris).
//!
//! Sert aux voitures réalistes contre le décor et à tous les véhicules entre eux. La
//! quantité de mouvement et le moment cinétique sont conservés ; l'énergie perdue déforme
//! la tôle ([`crate::real::sim::damage`]).

use glam::{Vec2, Vec3};

use crate::damage::crush::absorbed;
use crate::params::VehicleParams;
use crate::real::sim::{current_mass, damage, yaw_inertia};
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

    /// Rend au véhicule les vitesses du corps, avec les dégâts d'une voiture réaliste.
    pub fn give_back(&self, params: &VehicleParams, state: &mut VehicleState) {
        let old = Self::of(params, state);
        let arm = old.center - Vec2::new(state.position.x, state.position.z);
        let flat = self.velocity - lever(arm) * self.spin;
        state.velocity = Vec3::new(flat.x, state.velocity.y, flat.y);
        state.yaw_rate = self.spin;
        state.speed = flat.dot(forward(state.yaw));
        let change = self.velocity - old.velocity;
        if let Some(p) = params.real_car() {
            damage(p, state, change);
        }
        if let Some(b) = params.built() {
            state.machine.spin.y += self.spin - old.spin;
            let local = state.rotation().inverse() * Vec3::new(change.x, 0.0, change.y);
            b.crash(&mut state.machine, local);
        }
    }
}

/// Part de la vitesse d'approche rendue par la tôle : un pare-chocs rebondit à faible
/// vitesse, une carrosserie se froisse à grande vitesse (ordre de grandeur des essais de
/// choc : 0,4 à 5 km/h, 0,1 à 60 km/h).
#[must_use]
pub fn restitution(closing: f32) -> f32 {
    0.08 + 0.36 * (-closing / 5.0).exp()
}

/// Échange l'impulsion d'un choc au point `point`, normale `normal` de `a` vers `b`.
/// Renvoie la vitesse d'approche (m/s), 0 si les corps s'éloignent déjà.
pub fn collide(a: &mut Body, b: &mut Body, point: Vec2, normal: Vec2, friction: f32) -> f32 {
    let relative = a.at(point) - b.at(point);
    let closing = relative.dot(normal);
    let ease = a.ease(point, normal) + b.ease(point, normal);
    if closing <= 0.0 || ease <= 0.0 {
        return 0.0;
    }
    let push = (1.0 + restitution(closing)) * closing / ease;
    let side = normal.perp();
    let rub = a.ease(point, side) + b.ease(point, side);
    let slide = (relative.dot(side) / rub).clamp(-friction * push, friction * push);
    let impulse = normal * push + side * slide;
    a.give(-impulse, point);
    b.give(impulse, point);
    closing
}

/// Choc d'une voiture contre un mur, au point `point`, normale `normal` qui sort du mur.
/// Renvoie l'énergie que la tôle absorbe (J) et le changement de vitesse (m/s).
pub fn hit_wall(
    params: &VehicleParams,
    state: &mut VehicleState,
    point: Vec2,
    normal: Vec2,
) -> (f32, f32) {
    let mut body = Body::of(params, state);
    let old = body.velocity;
    let ease = body.ease(point, normal);
    let closing = collide(&mut body, &mut Body::wall(), point, -normal, BODY_FRICTION);
    if closing <= 0.0 {
        return (0.0, 0.0);
    }
    body.give_back(params, state);
    (absorbed(closing, ease), (body.velocity - old).length())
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
        let closing = collide(
            &mut x,
            &mut y,
            Vec2::new(-0.6, -2.5),
            Vec2::new(-0.2, -1.0).normalize(),
            BODY_FRICTION,
        );
        let after = total(&x, &y);
        assert!(closing > 5.0);
        assert!((before.0 - after.0).length() < 1e-3 * before.0.length());
        assert!((before.1 - after.1).abs() < 2e-3 * before.1.abs().max(1e4));
        assert!(after.2 < before.2, "un choc ne crée pas d'énergie");
    }

    #[test]
    fn a_wall_stops_crumples_and_turns_the_car() {
        let (p, start) = car("berline", Vec3::ZERO, 0.0, 60.0);
        let mut s = start;
        hit_wall(&p, &mut s, Vec2::new(0.0, -2.2), Vec2::Y);
        assert!(s.speed < 0.0 && s.speed > -3.0, "rebond : {}", s.speed);
        assert!(s.car.damage[0] > 0.5 && s.car.damage[1] == 0.0);
        assert!(s.yaw_rate.abs() < 1e-3);
        // Coin avant droit : la voiture pivote vers la droite.
        let mut s = start;
        hit_wall(&p, &mut s, Vec2::new(0.9, -2.2), Vec2::Y);
        assert!(s.yaw_rate < -0.5, "{}", s.yaw_rate);
        // À 5 km/h, le pare-chocs encaisse.
        let (p, mut s) = car("berline", Vec3::ZERO, 0.0, 5.0);
        hit_wall(&p, &mut s, Vec2::new(0.0, -2.2), Vec2::Y);
        assert_eq!(s.car.damage, [0.0; 4]);
    }
}
