//! Véhicules dans le sable, la neige et la boue (phase 176) : roues qui s'enfoncent, ventre qui
//! pousse la matière, ornières laissées derrière.
//!
//! La physique du véhicule lit le sol sans le changer, donc le conducteur la prédit et la rejoue
//! comme avant. Le serveur marque ensuite les ornières dans [`GroundBed`].

use glam::{DVec3, Quat, Vec2, Vec3};
use se_ecs::entity::Entity;
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_grains::{Bed, Felt, FeltBy, Footing, GroundBed, GroundFelt, Soil, Tread};

use crate::components::Vehicle;
use crate::ground::Ground;
use crate::machine::{Core, Element};
use crate::params::VehicleParams;
use crate::physics::GRAVITY;
use crate::real::RealCarParams;
use crate::solid::any;
use crate::state::VehicleState;

/// Largeur d'un pneu de voiture (m).
const TYRE_WIDTH: f32 = 0.2;
/// Pression (Pa) que porte la carcasse d'un pneu, en plus de l'air.
const CARCASS: f32 = 30_000.0;
/// Glissement où un conducteur tire le plus d'un sol mou.
const DIGGING_SLIP: f32 = 0.6;
/// Matière arrachée par une roue qui patine : épaisseur (m) par mètre de glissement.
const TORN: f32 = 0.0025;
/// Vitesse (m/s) sous laquelle la roue regarde où elle est tournée plutôt qu'où elle va.
const SLOW: f32 = 0.3;
/// Vitesse (m/s) de remontée à laquelle une matière écrasée ne pousse plus.
const LETS_GO: f32 = 0.1;

/// Pneu d'une voiture gonflé à la part `air` de sa pression.
pub(crate) fn tread(p: &RealCarParams, air: f32) -> Tread {
    Tread {
        width: TYRE_WIDTH,
        diameter: 2.0 * p.wheel_radius,
        inflation: p.tyre_pressure * 1e5 * air.clamp(0.0, 1.5) + CARCASS,
    }
}

/// Sol mou sous une roue pendant un pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mire {
    /// Enfoncement au début et à la fin du pas (m).
    pub sink: [f32; 2],
    /// Force qui retient la roue (N).
    pub drag: f32,
    /// Plus grande poussée, rapportée à la charge.
    pub grip: f32,
}

impl Mire {
    /// Roue en `a` qui avance de `way` pendant le pas, tournée vers `heading`, sous `load` N.
    pub fn under(
        ground: &dyn Ground,
        (a, way): (Vec3, Vec3),
        heading: Vec3,
        load: f32,
        tread: &Tread,
    ) -> Option<Self> {
        Self::read(ground, (a, way), heading, tread.diameter, |f| {
            let s = f.roll(load, tread);
            (s, f.thrust(load, tread, &s, DIGGING_SLIP) / load.max(1.0))
        })
    }

    /// Hauteur d'une roue sur ce sol en `x`, `z` : la surface moins l'enfoncement à cet endroit.
    pub fn bearing(ground: &dyn Ground, x: f32, z: f32, load: f32, tread: &Tread) -> f32 {
        let top = ground.height(x, z);
        let soft = ground.soft(Vec3::new(x, top, z));
        top - soft.map_or(0.0, |f| f.roll(load, tread).depth)
    }

    /// Le même calcul pour une chenille large de `width` et longue de `length`.
    pub fn crawler(
        ground: &dyn Ground,
        (a, way): (Vec3, Vec3),
        heading: Vec3,
        load: f32,
        (width, length): (f32, f32),
    ) -> Option<Self> {
        Self::read(ground, (a, way), heading, 0.4, |f| {
            let s = f.slab(load, width, length);
            let tread = Tread {
                width,
                diameter: length,
                inflation: f32::MAX,
            };
            (s, f.thrust(load, &tread, &s, DIGGING_SLIP) / load.max(1.0))
        })
    }

    fn read(
        ground: &dyn Ground,
        (a, way): (Vec3, Vec3),
        heading: Vec3,
        across: f32,
        law: impl Fn(&Footing) -> (se_grains::Sinking, f32),
    ) -> Option<Self> {
        let on_ground = |p: Vec3| ground.soft(p.with_y(ground.height(p.x, p.z)));
        let flat = way.with_y(0.0);
        let ahead = if flat.length() > SLOW * 0.05 {
            flat.normalize_or_zero()
        } else {
            heading.with_y(0.0).normalize_or_zero()
        };
        let here = on_ground(a);
        let there = on_ground(a + way);
        // Sous elle, la roue a déjà fait son ornière : ce qui la retient est devant.
        let next = on_ground(a + way * 0.5 + ahead * 0.4 * across);
        if here.is_none() && there.is_none() && next.is_none() {
            return None;
        }
        let depth = |f: &Option<Footing>| f.as_ref().map_or(0.0, |f| law(f).0.depth);
        let grip = here.or(there).map_or(f32::MAX, |f| law(&f).1);
        Some(Self {
            sink: [depth(&here), depth(&there)],
            drag: next.map_or(0.0, |f| law(&f).0.drag),
            grip,
        })
    }
}

/// Force qui retient un point allant à `v` sur un sol de normale `normal` : au plus `most`, et
/// jamais plus que ce qui l'arrête (`stop` : masse à arrêter divisée par la durée du pas).
pub(crate) fn resist(v: Vec3, normal: Vec3, most: f32, stop: f32) -> Vec3 {
    let along = v - normal * v.dot(normal);
    let speed = along.length();
    if speed < 1e-6 {
        return Vec3::ZERO;
    }
    along * (-(most / speed).min(stop))
}

/// Ventre d'un véhicule au-dessus d'un sol mou : trois plaques, de l'avant à l'arrière.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Belly {
    plates: [(Vec3, f32, Option<Footing>); 3],
    /// Surface devant le pare-chocs, et ce qu'on y trouve.
    front: (Vec3, f32, Option<Footing>),
    back: (Vec3, f32, Option<Footing>),
    size: Vec2,
}

impl Belly {
    /// `low` : dessous du ventre dans le repère du véhicule ; `size` : largeur et longueur.
    pub fn read(
        ground: &dyn Ground,
        (at, q): (Vec3, Quat),
        low: f32,
        (width, length): (f32, f32),
    ) -> Option<Self> {
        let look = |z: f32| {
            let place = Vec3::new(0.0, low, z * length);
            let p = at + q * place;
            let height = ground.height(p.x, p.z);
            (place, height, ground.soft(p.with_y(height)))
        };
        let out = Self {
            plates: [look(-0.33), look(0.0), look(0.33)],
            front: look(-0.55),
            back: look(0.55),
            size: Vec2::new(0.85 * width, 0.9 * length),
        };
        let touches = |(place, height, soft): &(Vec3, f32, Option<Footing>)| {
            soft.is_some() && (at + q * *place).y < height + 0.3
        };
        let mut all = out.plates.iter().chain([&out.front, &out.back]);
        all.any(touches).then_some(out)
    }

    /// Force et moment autour de `com` : la matière porte le ventre et retient la caisse.
    pub fn press(
        &self,
        (q, origin, com): (Quat, Vec3, Vec3),
        (velocity, omega): (Vec3, Vec3),
        mass: f32,
        h: f32,
    ) -> (Vec3, Vec3) {
        let (mut force, mut moment) = (Vec3::ZERO, Vec3::ZERO);
        let mut push = |at: Vec3, f: Vec3| {
            force += f;
            moment += (at - com).cross(f);
        };
        let area = self.size.x * self.size.y / 3.0;
        for &(place, height, soft) in &self.plates {
            let (at, Some(soft)) = (origin + q * place, soft) else {
                continue;
            };
            let sunk = height - at.y;
            let load = soft.belly(area, self.size.x, sunk);
            if load <= 0.0 {
                continue;
            }
            let v = velocity + omega.cross(at - com);
            // La matière s'écrase sans rebondir : elle porte tant qu'on l'enfonce et lâche dès
            // que la caisse remonte.
            let kept = 1.0 - (v.y / LETS_GO).clamp(0.0, 1.0);
            let load = (load * kept - 2.0 * mass * v.y).clamp(0.0, 2.0 * mass * GRAVITY);
            let rub = Soil::of(soft.kind).friction.max(0.1) * 0.5 * load;
            push(at, Vec3::Y * load + resist(v, Vec3::Y, rub, 0.1 * mass / h));
        }
        let ahead = q * Vec3::NEG_Z;
        let end = if velocity.dot(ahead) >= 0.0 {
            self.front
        } else {
            self.back
        };
        if let (place, height, Some(soft)) = end {
            let at = origin + q * place;
            let high = height - at.y;
            if high > 0.0 {
                let most = soft.plow(self.size.x, high.min(soft.deep), velocity.length());
                push(at, resist(velocity, Vec3::Y, most, 0.3 * mass / h));
            }
        }
        (force, moment)
    }
}

/// Une roue ou une chenille qui marque le sol.
struct Print {
    /// Point au sol (repère du véhicule).
    at: Vec3,
    load: f32,
    tread: Tread,
    /// Longueur d'une chenille, 0 pour une roue.
    length: f32,
}

/// Ce qui touche le sol sous ce véhicule.
fn prints(params: &VehicleParams, state: &VehicleState) -> Vec<Print> {
    let car = |p: &RealCarParams| {
        let corner = |i: usize| {
            let side = if i.is_multiple_of(2) { -0.5 } else { 0.5 };
            let (end, share) = if i < 2 {
                (-0.5, p.front_weight)
            } else {
                (0.5, 1.0 - p.front_weight)
            };
            Print {
                at: Vec3::new(side * p.track, -p.ride_height, end * p.wheelbase),
                load: 0.5 * share * p.mass * GRAVITY,
                tread: tread(p, state.car.tyre_air[i]),
                length: 0.0,
            }
        };
        (0..4).map(corner).collect()
    };
    match params {
        VehicleParams::RealCar(p) => car(p),
        VehicleParams::Built(b) => match &b.core {
            Core::Car(p) => car(p),
            Core::Machine(m) => (m.elements.iter())
                .filter_map(|(at, _, e)| match e {
                    Element::Wheel(w) => Some(Print {
                        at: *at - Vec3::Y * w.radius,
                        load: w.load * m.mass * GRAVITY,
                        tread: wheel_tread(w.radius, w.load * m.mass),
                        length: 0.0,
                    }),
                    Element::Track(t) => Some(Print {
                        at: *at - Vec3::Y * t.radius,
                        load: t.load * m.mass * GRAVITY,
                        tread: Tread {
                            width: t.width,
                            diameter: t.length,
                            inflation: f32::MAX,
                        },
                        length: t.length,
                    }),
                    _ => None,
                })
                .collect(),
        },
        _ => Vec::new(),
    }
}

/// Pneu d'un engin : sa largeur et sa pression suivent la charge (kg) pour laquelle il est fait.
pub(crate) fn wheel_tread(radius: f32, carried: f32) -> Tread {
    // Un pneu de moto fait 0,12 m de large, un pneu de tracteur 0,5 m.
    let width = (0.35 * radius * (carried / 300.0).max(0.1).powf(0.25)).clamp(0.05, 0.8);
    Tread {
        width,
        diameter: 2.0 * radius,
        inflation: (carried * GRAVITY / (width * 1.1 * radius)).clamp(80_000.0, 400_000.0),
    }
}

/// Où chaque véhicule était au tick d'avant.
#[derive(Resource, Default)]
struct Trails(Vec<(Entity, DVec3)>);

/// Marque dans les sols meubles le passage des véhicules, après leur pas.
pub(crate) fn leave_ruts(world: &mut World, dt: f32) {
    if !any::<GroundBed>(world) {
        world.remove_resource::<Trails>();
        return;
    }
    let mut found = world.query::<(Entity, &GroundBed)>();
    let beds: Vec<Entity> = found.iter(world).map(|(e, _)| e).collect();
    let mut cars = world.query::<(Entity, &Vehicle, &VehicleState)>();
    let mut moving: Vec<(Entity, Vec<Print>, VehicleState, Vec2)> = cars
        .iter(world)
        .filter(|(_, _, s)| s.exact().is_finite())
        .map(|(e, v, s)| {
            let size = Vec2::new(v.params.width(), v.params.length());
            (e, prints(&v.params, s), *s, size)
        })
        .collect();
    moving.sort_by_key(|m| m.0);
    let old = world.remove_resource::<Trails>().unwrap_or_default().0;
    for entity in beds {
        let Some(mut bed) = world.entity_mut(entity).take::<GroundBed>() else {
            continue;
        };
        for (car, prints, state, size) in &moving {
            let now = state.exact();
            // Entre deux ticks, une voiture rapide passe par-dessus plusieurs colonnes.
            let from = old
                .binary_search_by_key(car, |o| o.0)
                .ok()
                .map(|i| old[i].1)
                .filter(|p| p.distance(now) < 10.0)
                .unwrap_or(now);
            let [force, drag, sink] = mark(&mut bed, prints, state, (from, now), *size, dt);
            if force > 0.0
                && let Some(mut felt) = world.get_resource_mut::<GroundFelt>()
            {
                let soil = bed.bed.kind();
                felt.note(Felt {
                    drag,
                    speed: Vec2::new(state.velocity.x, state.velocity.z).length(),
                    ..Felt::new(*car, FeltBy::Wheels, soil, force, sink)
                });
            }
        }
        world.entity_mut(entity).insert(bed);
    }
    world.insert_resource(Trails(moving.iter().map(|m| (m.0, m.2.exact())).collect()));
}

/// Ornières d'un véhicule allé de `from` à `now`. Rend la charge que le sol porte, la force qui
/// retient les roues (N) et l'enfoncement le plus profond (m).
fn mark(
    ground: &mut GroundBed,
    prints: &[Print],
    state: &VehicleState,
    (from, now): (DVec3, DVec3),
    size: Vec2,
    dt: f32,
) -> [f32; 3] {
    let q = state.rotation();
    let ahead = (q * Vec3::NEG_Z).with_y(0.0).normalize_or(Vec3::NEG_Z);
    let ahead = Vec2::new(ahead.x, ahead.z);
    let cell = ground.bed.cell();
    let mut felt = [0.0f32; 3];
    for (i, print) in prints.iter().enumerate() {
        let arm = (q * print.at).as_dvec3();
        let (a, b) = (from + arm, now + arm);
        let steps = (a.distance(b) as f32 / (0.5 * cell))
            .ceil()
            .clamp(1.0, 60.0);
        for k in 1..=steps as u32 {
            let p = a.lerp(b, f64::from(k as f32 / steps));
            let Some(footing) = ground.footing(p) else {
                continue;
            };
            let at = ground.local(p);
            let Some(top) = ground.bed.height(at) else {
                continue;
            };
            // Une roue en l'air ne marque rien.
            if p.y > ground.corner.y + f64::from(top) + 0.08 {
                continue;
            }
            let sinking = if print.length > 0.0 {
                footing.slab(print.load, print.tread.width, print.length)
            } else {
                footing.roll(print.load, &print.tread)
            };
            if k == steps as u32 {
                felt[0] += print.load;
                felt[1] += sinking.drag;
                felt[2] = felt[2].max(footing.sunk + sinking.depth);
            }
            // Posée là sans s'enfoncer davantage : rien ne glisse dessous.
            let depth = Some(sinking.depth).filter(|d| *d > 2e-3).unwrap_or(0.0);
            let long = 0.5 * sinking.contact.max(cell);
            let wide = (0.5 * print.tread.width).max(0.55 * cell);
            stamp(
                &mut ground.bed,
                at,
                ahead,
                Vec2::new(long, wide),
                top - depth,
            );
        }
        spin(ground, print, state, i, b, ahead, dt);
    }
    // Le ventre aplatit ce qui dépasse sous la caisse.
    let low = prints.iter().map(|p| p.at.y).fold(f32::MAX, f32::min) + 0.18;
    if low.is_finite() && low < 100.0 {
        let middle = now + (q * Vec3::new(0.0, low, 0.0)).as_dvec3();
        let at = ground.local(middle);
        let bottom = (middle.y - ground.corner.y) as f32 + 0.01;
        if ground
            .bed
            .height(at)
            .is_some_and(|top| (top - bottom).abs() < 1.0)
        {
            let slope = (q * Vec3::NEG_Z).y;
            let half = Vec2::new(0.48 * size.y, 0.42 * size.x);
            let reach = Vec2::splat(half.length());
            ground.bed.press(at - reach, at + reach, |p| {
                let d = p - at;
                let own = Vec2::new(d.dot(ahead), d.dot(ahead.perp()));
                (own.abs().cmple(half).all()).then_some(bottom + slope * own.x)
            });
        }
    }
    felt
}

/// Une roue qui patine creuse sous elle et jette la matière derrière.
fn spin(
    ground: &mut GroundBed,
    print: &Print,
    state: &VehicleState,
    wheel: usize,
    at: DVec3,
    ahead: Vec2,
    dt: f32,
) {
    if print.length > 0.0 || wheel >= state.car.wheel_speed.len() {
        return;
    }
    let along = Vec2::new(state.velocity.x, state.velocity.z).dot(ahead);
    let slide = state.car.wheel_speed[wheel] * 0.5 * print.tread.diameter - along;
    if slide.abs() < 0.5 || ground.footing(at).is_none() {
        return;
    }
    let local = ground.local(at);
    let Some(top) = ground.bed.height(local) else {
        return;
    };
    let volume = slide.abs().min(20.0) * dt * TORN * print.tread.width;
    let radius = (0.8 * print.tread.width).max(1.2 * ground.bed.cell());
    let shaved = volume / (std::f32::consts::PI * radius * radius);
    let taken = ground.bed.dig(local, radius, top - shaved, volume);
    if taken > 0.0 {
        let behind = local - ahead * slide.signum() * (0.5 * print.tread.diameter + 0.35);
        let left = taken - ground.bed.pour(behind, 0.25, taken);
        if left > 0.0 {
            // Au bord du sol meuble, rien ne se perd.
            ground.bed.pour(local, radius, left);
        }
    }
}

fn stamp(bed: &mut Bed, at: Vec2, ahead: Vec2, half: Vec2, bottom: f32) {
    let reach = Vec2::splat(half.length() + bed.cell());
    bed.press(at - reach, at + reach, |p| {
        let d = p - at;
        let own = Vec2::new(d.dot(ahead), d.dot(ahead.perp())).abs();
        own.cmple(half).all().then_some(bottom)
    });
}
