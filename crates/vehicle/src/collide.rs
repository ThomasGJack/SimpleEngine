//! Chocs entre véhicules, une fois que tous ont avancé (phase 118).
//!
//! Le serveur seul les calcule : chaque joueur reçoit le même résultat. L'ordre des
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
use crate::damage::crush::absorbed;
use crate::damage::step::Crashes;
use crate::damage::{Crash, VehicleShell, crushed};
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
struct Car {
    entity: Entity,
    params: VehicleParams,
    state: VehicleState,
    half: Vec2,
    /// Bas et haut de la carrosserie autour de la position (m).
    span: (f32, f32),
    driven: bool,
    moved: bool,
    /// Raideur de la carrosserie : la plus molle se plie le plus.
    stiffness: f32,
}

impl Car {
    /// Rectangle, `back` secondes avant la fin du pas.
    fn rect(&self, back: f32) -> Rect {
        let s = &self.state;
        // Une voiture écrasée est plus courte.
        let (front, rear) = crushed(&self.params, s);
        let mut rect = Rect::new(
            Vec2::new(
                s.position.x - s.velocity.x * back,
                s.position.z - s.velocity.z * back,
            ),
            s.yaw - s.yaw_rate * back,
            self.half - Vec2::Y * (0.5 * (front + rear)),
        );
        rect.center += rect.axes[1] * (0.5 * (front - rear));
        rect
    }

    fn body(&self) -> Body {
        let body = Body::of(&self.params, &self.state);
        if self.driven { body.driven() } else { body }
    }

    /// Reçoit les vitesses de `body` et refait les `back` dernières secondes du pas. `into` :
    /// vers l'autre véhicule.
    fn take(&mut self, body: &Body, back: f32, into: Vec2) {
        if self.driven {
            return;
        }
        let old = self.state;
        let whole = crushed(&self.params, &old);
        body.give_back(&self.params, &mut self.state);
        let s = &mut self.state;
        s.position.x += (s.velocity.x - old.velocity.x) * back;
        s.position.z += (s.velocity.z - old.velocity.z) * back;
        s.yaw = wrap_angle(s.yaw + (s.yaw_rate - old.yaw_rate) * back);
        self.moved = true;
        // Les deux tôles restent au contact : chaque caisse avance de ce qu'elle a perdu.
        let lost = crushed(&self.params, s);
        let ahead = -self.rect(0.0).axes[1].dot(into);
        self.shift(
            into * ((lost.0 - whole.0) * ahead.max(0.0) + (lost.1 - whole.1) * (-ahead).max(0.0)),
        );
    }

    /// Le choc, dans le repère de ce véhicule. `into` : vers l'autre, `other` : son contour.
    fn crash(
        &self,
        (point, into): (Vec2, Vec2),
        other: &Rect,
        (energy, jolt): (f32, f32),
        (low, high): (f32, f32),
    ) -> Crash {
        let s = &self.state;
        let turn = s.rotation().inverse();
        let push = Vec3::new(-into.x, 0.0, -into.y);
        let side = push.cross(Vec3::Y);
        let side = Vec2::new(side.x, side.z);
        let along = other.corners().map(|c| (c - point).dot(side));
        let local = Vec3::new(point.x - s.position.x, 0.0, point.y - s.position.z);
        Crash {
            at: turn * local,
            push: turn * push,
            energy,
            jolt,
            reach: (
                along.into_iter().fold(0.0, f32::min),
                along.into_iter().fold(0.0, f32::max),
            ),
            band: Some((low - s.position.y, high - s.position.y)),
        }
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

/// Un contact entre deux véhicules.
struct Met {
    point: Vec2,
    speed: f32,
    /// Ce que chacun encaisse, s'ils se sont vraiment heurtés.
    crashes: Option<(Crash, Crash)>,
}

/// Un contact entre `a` et `b`. `look_back` : cherche son instant le long du pas `dt`. `band` :
/// hauteurs où ils se touchent.
fn meet(a: &mut Car, b: &mut Car, dt: f32, look_back: bool, band: (f32, f32)) -> Option<Met> {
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
    let ease = x.ease(point, normal) + y.ease(point, normal);
    let (va, vb) = (x.velocity, y.velocity);
    let closing = collide(&mut x, &mut y, point, normal, BODY_FRICTION);
    let mut crashes = None;
    if closing > HIT_SPEED {
        // Même force des deux côtés : la tôle la plus molle prend la plus grande part.
        let energy = absorbed(closing, ease);
        let soft = b.stiffness / (a.stiffness + b.stiffness).max(1e-6);
        let (ja, jb) = ((x.velocity - va).length(), (y.velocity - vb).length());
        // Un véhicule sur son trajet imposé ne dévie pas, mais sa tôle a senti le choc.
        let (ja, jb) = (ja.max(0.3 * closing), jb.max(0.3 * closing));
        crashes = Some((
            a.crash((point, normal), &b.rect(left), (energy * soft, ja), band),
            b.crash(
                (point, -normal),
                &a.rect(left),
                (energy * (1.0 - soft), jb),
                band,
            ),
        ));
    }
    if closing > 0.0 {
        a.take(&x, left, normal);
        b.take(&y, left, -normal);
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
    Some(Met {
        point,
        speed: closing,
        crashes,
    })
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
            Option<&VehicleShell>,
        )>()
        .iter(world)
        .map(|(entity, id, v, state, driven, shell)| {
            let shape = default_collider(&v.params);
            let half = match shape.shape {
                ColliderShape3d::Box { half_extents } => half_extents,
                _ => Vec3::new(v.params.width(), 1.0, v.params.length()) * 0.5,
            };
            let middle = shape.offset.y;
            let car = Car {
                entity,
                params: v.params.clone(),
                state: *state,
                half: Vec2::new(half.x, half.z),
                span: (middle - half.y, middle + half.y),
                driven: driven.is_some(),
                moved: false,
                stiffness: shell.map_or(1.0, |s| s.stiffness),
            };
            (*id, car)
        })
        .collect();
    let mut hits = Vec::new();
    let mut crashes = Vec::new();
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
                let low = (a.state.position.y + a.span.0).max(b.state.position.y + b.span.0);
                let high = (a.state.position.y + a.span.1).min(b.state.position.y + b.span.1);
                if low >= high || a.driven && b.driven {
                    continue;
                }
                // Loin du centre, le choc se calcule depuis un point proche.
                let origin = local_origin(a.state.exact());
                a.state = a.state.seen_from(origin);
                b.state = b.state.seen_from(origin);
                let met = meet(a, b, dt, pass == 0, (low, high));
                a.state = a.state.placed_from(origin);
                b.state = b.state.placed_from(origin);
                let Some(Met {
                    point,
                    speed,
                    crashes: felt,
                }) = met
                else {
                    continue;
                };
                touched = true;
                if let Some((ca, cb)) = felt {
                    crashes.extend([(a.entity, ca), (b.entity, cb)]);
                }
                if speed > HIT_SPEED {
                    hits.push(VehicleHit {
                        a: a.entity,
                        b: b.entity,
                        point: Vec3::new(point.x, (low + high) * 0.5, point.y) + origin.as_vec3(),
                        speed,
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
    if !crashes.is_empty() {
        world
            .get_resource_or_insert_with(Crashes::default)
            .0
            .extend(crashes);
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
            // Deux avants détruits : chacun a perdu 17 % de sa longueur.
            let gap = sa.position.z - sb.position.z;
            assert!(gap > 2.9, "{offset} : {gap}");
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
            assert!(gap > 2.9, "{gap}");
        }
    }
}
