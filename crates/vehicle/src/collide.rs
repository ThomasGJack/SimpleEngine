//! Chocs entre véhicules, une fois que tous ont avancé (phase 118).
//!
//! Le serveur décide : chaque joueur reçoit le même résultat. Un conducteur en ligne prédit
//! les siens avec le même calcul ([`bump`]) et ne traverse pas la voiture qu'il touche. L'ordre des
//! `EntityId` rend le calcul reproductible. Deux véhicules rapides se croisent en moins d'un
//! tick : le moment du premier contact est cherché le long du pas, puis la fin du pas est
//! refaite avec les vitesses d'après le choc.

use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_ecs::{Transform3d, local_origin};
use se_physics::ColliderShape3d;

use crate::components::{ScriptedMotion, Vehicle};
use crate::impact::{BODY_FRICTION, Body, collide};
use crate::params::VehicleParams;
use crate::physics::wrap_angle;
use crate::solid::default_collider;
use crate::state::VehicleState;

/// Écart de position (m) entre deux instants essayés le long d'un pas.
const TRAVEL: f32 = 0.2;
/// Passes : la première cherche le moment du choc, les autres séparent les carambolages.
const PASSES: usize = 3;

/// En dessous (m/s), deux véhicules se touchent sans se heurter : garés l'un contre l'autre.
const HIT_SPEED: f32 = 0.3;

/// Un choc entre deux véhicules pendant le dernier pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleHit {
    /// Premier véhicule.
    pub a: Entity,
    /// Second véhicule.
    pub b: Entity,
    /// Point de contact.
    pub point: Vec3,
    /// Vitesse d'approche (m/s).
    pub speed: f32,
}

/// Chocs entre véhicules du dernier pas (sons, scores…).
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct VehicleHits(pub Vec<VehicleHit>);

/// Rectangle orienté, vu de dessus.
#[derive(Debug, Clone, Copy)]
struct Rect {
    center: Vec2,
    /// Vers la droite et vers l'arrière du véhicule.
    axes: [Vec2; 2],
    half: Vec2,
}

impl Rect {
    fn new(center: Vec2, yaw: f32, half: Vec2) -> Self {
        let (sin, cos) = yaw.sin_cos();
        Self {
            center,
            axes: [Vec2::new(cos, -sin), Vec2::new(sin, cos)],
            half,
        }
    }

    fn reach(&self, axis: Vec2) -> f32 {
        self.half.x * self.axes[0].dot(axis).abs() + self.half.y * self.axes[1].dot(axis).abs()
    }

    fn corners(&self) -> [Vec2; 4] {
        let (x, y) = (self.axes[0] * self.half.x, self.axes[1] * self.half.y);
        let c = self.center;
        [c - x - y, c + x - y, c + x + y, c - x + y]
    }
}

/// Recouvrement de deux rectangles : normale de `a` vers `b`, profondeur.
fn overlap(a: &Rect, b: &Rect) -> Option<(Vec2, f32)> {
    let gap = b.center - a.center;
    let mut best: Option<(Vec2, f32)> = None;
    for axis in a.axes.into_iter().chain(b.axes) {
        let along = gap.dot(axis);
        let depth = a.reach(axis) + b.reach(axis) - along.abs();
        if depth <= 0.0 {
            return None;
        }
        if best.is_none_or(|(_, d)| depth < d) {
            best = Some((if along < 0.0 { -axis } else { axis }, depth));
        }
    }
    best
}

/// Milieu de la surface commune à deux rectangles.
fn contact(a: &Rect, b: &Rect) -> Vec2 {
    let mut shape: Vec<Vec2> = a.corners().to_vec();
    for (axis, half) in [
        (b.axes[0], b.half.x),
        (-b.axes[0], b.half.x),
        (b.axes[1], b.half.y),
        (-b.axes[1], b.half.y),
    ] {
        let out = |p: Vec2| (p - b.center).dot(axis) - half;
        let mut kept = Vec::with_capacity(shape.len() + 1);
        for (i, &p) in shape.iter().enumerate() {
            let q = shape[(i + 1) % shape.len()];
            let (dp, dq) = (out(p), out(q));
            if dp <= 0.0 {
                kept.push(p);
            }
            if (dp > 0.0) != (dq > 0.0) {
                kept.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
        if kept.is_empty() {
            break;
        }
        shape = kept;
    }
    shape.iter().sum::<Vec2>() / shape.len().max(1) as f32
}

/// Un véhicule pendant le calcul.
#[derive(Debug, Clone)]
pub(crate) struct Car {
    entity: Entity,
    pub params: VehicleParams,
    pub state: VehicleState,
    half: Vec2,
    /// Bas et haut de la carrosserie autour de la position (m).
    span: (f32, f32),
    driven: bool,
    moved: bool,
}

impl Car {
    pub fn new(entity: Entity, params: VehicleParams, state: VehicleState, driven: bool) -> Self {
        let shape = default_collider(&params);
        let half = match shape.shape {
            ColliderShape3d::Box { half_extents } => half_extents,
            _ => Vec3::new(params.width(), 1.0, params.length()) * 0.5,
        };
        let middle = shape.offset.y;
        Self {
            entity,
            params,
            state,
            half: Vec2::new(half.x, half.z),
            span: (middle - half.y, middle + half.y),
            driven,
            moved: false,
        }
    }

    /// Distance (m) du centre au coin le plus éloigné, vu de dessus.
    pub fn radius(&self) -> f32 {
        self.half.length()
    }

    /// Rectangle, `back` secondes avant la fin du pas.
    fn rect(&self, back: f32) -> Rect {
        let s = &self.state;
        Rect::new(
            Vec2::new(
                s.position.x - s.velocity.x * back,
                s.position.z - s.velocity.z * back,
            ),
            s.yaw - s.yaw_rate * back,
            self.half,
        )
    }

    fn body(&self) -> Body {
        let body = Body::of(&self.params, &self.state);
        if self.driven { body.driven() } else { body }
    }

    /// Reçoit les vitesses de `body` et refait les `back` dernières secondes du pas.
    fn take(&mut self, body: &Body, back: f32) {
        if self.driven {
            return;
        }
        let old = self.state;
        body.give_back(&self.params, &mut self.state);
        let s = &mut self.state;
        s.position.x += (s.velocity.x - old.velocity.x) * back;
        s.position.z += (s.velocity.z - old.velocity.z) * back;
        s.yaw = wrap_angle(s.yaw + (s.yaw_rate - old.yaw_rate) * back);
        self.moved = true;
    }

    fn shift(&mut self, by: Vec2) {
        if !self.driven && by != Vec2::ZERO {
            self.state.position.x += by.x;
            self.state.position.z += by.y;
            self.moved = true;
        }
    }
}

fn pair(cars: &mut [Car], i: usize, j: usize) -> Option<(&mut Car, &mut Car)> {
    let (left, right) = cars.split_at_mut(j);
    Some((left.get_mut(i)?, right.first_mut()?))
}

/// Un contact entre `a` et `b`. `look_back` : cherche son instant le long du pas `dt`.
fn meet(a: &mut Car, b: &mut Car, dt: f32, look_back: bool) -> Option<(Vec2, f32)> {
    let mut found = None;
    let back = if look_back { dt } else { 0.0 };
    let travel = (a.state.velocity - b.state.velocity).length() * back
        + (a.state.yaw_rate.abs() * a.half.y + b.state.yaw_rate.abs() * b.half.y) * back;
    let steps = (travel / TRAVEL).ceil().clamp(1.0, 64.0);
    for k in 0..=steps as u32 {
        let left = back * (1.0 - k as f32 / steps);
        let (ra, rb) = (a.rect(left), b.rect(left));
        if let Some((normal, _)) = overlap(&ra, &rb) {
            found = Some((left, normal, contact(&ra, &rb)));
            break;
        }
    }
    let (left, normal, point) = found?;
    // Le choc se calcule là où les deux corps étaient à cet instant.
    let (mut x, mut y) = (a.body(), b.body());
    x.center -= x.velocity * left;
    y.center -= y.velocity * left;
    let closing = collide(&mut x, &mut y, point, normal, BODY_FRICTION);
    if closing > 0.0 {
        a.take(&x, left);
        b.take(&y, left);
    }
    if let Some((normal, depth)) = overlap(&a.rect(0.0), &b.rect(0.0)) {
        let (wa, wb) = (x.inv_mass, y.inv_mass);
        let total = wa + wb;
        if total > 0.0 {
            let push = normal * (depth + 0.005);
            a.shift(-push * (wa / total));
            b.shift(push * (wb / total));
        }
    }
    Some((point, closing))
}

/// Un contact pendant le calcul : point, vitesse d'approche.
struct Touch {
    point: Vec3,
    speed: f32,
}

/// [`meet`] entre deux véhicules à la même hauteur, calculé depuis un point proche d'eux.
fn touch(a: &mut Car, b: &mut Car, dt: f32, look_back: bool) -> Option<Touch> {
    let low = (a.state.position.y + a.span.0).max(b.state.position.y + b.span.0);
    let high = (a.state.position.y + a.span.1).min(b.state.position.y + b.span.1);
    if low >= high || a.driven && b.driven {
        return None;
    }
    let origin = local_origin(a.state.exact());
    a.state = a.state.seen_from(origin);
    b.state = b.state.seen_from(origin);
    let met = meet(a, b, dt, look_back);
    a.state = a.state.placed_from(origin);
    b.state = b.state.placed_from(origin);
    met.map(|(point, speed)| Touch {
        point: Vec3::new(point.x, (low + high) * 0.5, point.y) + origin.as_vec3(),
        speed,
    })
}

/// Chocs de `own` contre ses voisins, qui viennent tous d'avancer d'un pas : la prédiction du
/// conducteur, comme [`vehicle_collisions`] au serveur.
pub(crate) fn bump<'a>(own: &mut Car, others: impl Iterator<Item = &'a mut Car>, dt: f32) {
    let mut others: Vec<&mut Car> = others.collect();
    for pass in 0..PASSES {
        let mut touched = false;
        for other in &mut others {
            touched |= touch(own, other, dt, pass == 0).is_some();
        }
        if !touched {
            break;
        }
    }
}

/// Calcule les chocs entre tous les véhicules du monde, dans l'ordre des `EntityId`, et
/// remplit [`VehicleHits`].
pub fn vehicle_collisions(world: &mut World, dt: f32) {
    let mut found: Vec<(EntityId, Car)> = world
        .query::<(
            Entity,
            &EntityId,
            &Vehicle,
            &VehicleState,
            Option<&ScriptedMotion>,
        )>()
        .iter(world)
        .map(|(entity, id, v, state, driven)| {
            let car = Car::new(entity, v.params.clone(), *state, driven.is_some());
            (*id, car)
        })
        .collect();
    let mut hits = Vec::new();
    if found.len() > 1 {
        found.sort_unstable_by_key(|(id, _)| *id);
        let mut cars: Vec<Car> = found.into_iter().map(|(_, car)| car).collect();
        let pairs = near_pairs(&cars, dt);
        for pass in 0..PASSES {
            let mut touched = false;
            for &(i, j) in &pairs {
                let Some((a, b)) = pair(&mut cars, i, j) else {
                    continue;
                };
                let Some(met) = touch(a, b, dt, pass == 0) else {
                    continue;
                };
                touched = true;
                if met.speed > HIT_SPEED {
                    hits.push(VehicleHit {
                        a: a.entity,
                        b: b.entity,
                        point: met.point,
                        speed: met.speed,
                    });
                }
            }
            if !touched {
                break;
            }
        }
        for car in cars.iter().filter(|c| c.moved) {
            let mut e = world.entity_mut(car.entity);
            let base = e.get::<Transform3d>().copied().unwrap_or_default();
            e.insert((car.state, car.state.transform(&base)));
        }
    }
    world.insert_resource(VehicleHits(hits));
}

/// Paires assez proches pour se toucher pendant le pas, en ordre croissant.
fn near_pairs(cars: &[Car], dt: f32) -> Vec<(usize, usize)> {
    let mut spans: Vec<(f32, f32, usize)> = cars
        .iter()
        .enumerate()
        .map(|(i, c)| {
            // Une marge pour les voitures poussées par un choc du même pas.
            let r = c.half.length() + 0.5;
            let x = c.state.position.x;
            let back = x - c.state.velocity.x * dt;
            (x.min(back) - r, x.max(back) + r, i)
        })
        .collect();
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    let mut pairs = Vec::new();
    for (k, &(_, end, i)) in spans.iter().enumerate() {
        for &(start, _, j) in &spans[k + 1..] {
            if start > end {
                break;
            }
            let (a, b) = (&cars[i], &cars[j]);
            let reach = a.half.length()
                + b.half.length()
                + 1.0
                + (a.state.velocity - b.state.velocity).length() * dt;
            let gap = (a.state.exact() - b.state.exact()).as_vec3();
            if Vec2::new(gap.x, gap.z).length_squared() < reach * reach {
                pairs.push((i.min(j), i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::real::RealCarParams;

    fn spawn(
        world: &mut World,
        id: u64,
        params: VehicleParams,
        at: Vec3,
        yaw: f32,
        v: f32,
    ) -> Entity {
        let (sin, cos) = yaw.sin_cos();
        let state = VehicleState {
            position: at,
            yaw,
            velocity: Vec3::new(-sin, 0.0, -cos) * v,
            speed: v,
            ..VehicleState::default()
        };
        let vehicle = Vehicle {
            type_name: String::new(),
            cabin: Default::default(),
            params,
            seats: 0,
        };
        world
            .spawn((EntityId(id), vehicle, state, Transform3d::default()))
            .id()
    }

    fn real(name: &str) -> VehicleParams {
        VehicleParams::RealCar(RealCarParams::preset(name).unwrap())
    }

    fn state(world: &World, e: Entity) -> VehicleState {
        *world.get::<VehicleState>(e).unwrap()
    }

    #[test]
    fn head_on_at_full_speed_never_passes_through() {
        // 200 km/h chacune : 5,5 m de rapprochement par pas, plus que la longueur d'une voiture.
        for offset in [0.0, 1.3, 2.1, 3.9] {
            let mut world = World::new();
            let v = 200.0 / 3.6;
            let a = spawn(
                &mut world,
                1,
                real("berline"),
                Vec3::new(0.0, 0.5, offset - 3.0),
                0.0,
                v,
            );
            let b = spawn(
                &mut world,
                2,
                real("berline"),
                Vec3::new(0.0, 0.5, -3.0),
                std::f32::consts::PI,
                v,
            );
            vehicle_collisions(&mut world, 0.05);
            let (sa, sb) = (state(&world, a), state(&world, b));
            assert!(
                sa.position.z - sb.position.z > 4.3,
                "{offset} : {sa:?} {sb:?}"
            );
            assert!(sa.velocity.z > -0.5 && sb.velocity.z < 0.5, "{offset}");
            assert!(
                (sa.velocity.z + sb.velocity.z).abs() < 0.05,
                "chocs symétriques"
            );
            assert!(sa.car.damage[0] > 0.9 && sb.car.damage[0] > 0.9);
            assert!(world.resource::<VehicleHits>().0[0].speed > 100.0);
        }
    }

    #[test]
    fn mass_counts_and_a_scripted_vehicle_is_not_moved() {
        let mut world = World::new();
        let car = spawn(
            &mut world,
            1,
            real("citadine"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            0.0,
        );
        let truck = spawn(
            &mut world,
            2,
            real("camion"),
            Vec3::new(0.0, 1.0, 5.9),
            0.0,
            15.0,
        );
        vehicle_collisions(&mut world, 0.05);
        let (c, t) = (state(&world, car), state(&world, truck));
        assert!(c.speed > 14.0 && t.speed > 12.5, "{} {}", c.speed, t.speed);
        assert!(c.car.damage[1] > 0.5 && t.car.damage[0] < 0.1);

        let mut world = World::new();
        let car = spawn(
            &mut world,
            1,
            real("citadine"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            0.0,
        );
        let on_rails = spawn(
            &mut world,
            2,
            real("citadine"),
            Vec3::new(0.0, 0.5, 3.6),
            0.0,
            10.0,
        );
        world.entity_mut(on_rails).insert(ScriptedMotion);
        vehicle_collisions(&mut world, 0.05);
        assert_eq!(state(&world, on_rails).speed, 10.0);
        assert!(state(&world, car).speed > 10.0);
    }

    #[test]
    fn a_hit_behind_the_wheel_spins_the_car_and_bridges_do_not_collide() {
        let mut world = World::new();
        let hit = spawn(
            &mut world,
            1,
            real("berline"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            20.0,
        );
        // Percutée à l'arrière droit par une voiture qui vient de la droite.
        let quarter = std::f32::consts::FRAC_PI_2;
        spawn(
            &mut world,
            2,
            real("berline"),
            Vec3::new(3.0, 0.5, 1.6),
            quarter,
            15.0,
        );
        vehicle_collisions(&mut world, 0.05);
        let s = state(&world, hit);
        assert!(
            s.yaw_rate < -0.5,
            "l'arrière part à gauche : {}",
            s.yaw_rate
        );
        assert!(s.velocity.x < -3.0);

        let mut world = World::new();
        let low = spawn(
            &mut world,
            1,
            real("berline"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            20.0,
        );
        spawn(
            &mut world,
            2,
            real("berline"),
            Vec3::new(0.0, 5.5, 0.0),
            quarter,
            20.0,
        );
        let before = state(&world, low);
        vehicle_collisions(&mut world, 0.05);
        assert_eq!(state(&world, low), before);
    }

    #[test]
    fn a_pile_up_ends_without_overlap_and_twice_the_same() {
        let run = || {
            let mut world = World::new();
            let cars: Vec<Entity> = (0..8)
                .map(|i| {
                    let at = Vec3::new((i % 2) as f32 * 0.4, 0.5, i as f32 * 5.0);
                    let speed = if i == 0 { 0.0 } else { 30.0 };
                    spawn(
                        &mut world,
                        i + 1,
                        real("berline"),
                        at,
                        0.02 * i as f32,
                        speed,
                    )
                })
                .collect();
            for _ in 0..60 {
                for &e in &cars {
                    let mut s = world.get_mut::<VehicleState>(e).unwrap();
                    let v = s.velocity;
                    s.position += v * 0.05;
                    s.velocity *= 0.9;
                    s.yaw_rate *= 0.8;
                }
                vehicle_collisions(&mut world, 0.05);
            }
            cars.iter().map(|&e| state(&world, e)).collect::<Vec<_>>()
        };
        let end = run();
        assert_eq!(end, run());
        for w in end.windows(2) {
            let gap = (w[0].position - w[1].position).length();
            assert!(gap > 3.5, "{gap}");
        }
    }
}
