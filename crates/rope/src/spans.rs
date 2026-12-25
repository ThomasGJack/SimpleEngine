//! Ponts suspendus d'une partie : charges relevées sur le tablier, panneaux menés, rupture.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat3, DQuat, DVec3, EulerRot, Vec3};
use se_core::{Engine, FixedStep, par_for_each_mut};
use se_ecs::change_detection::{DetectChanges, Tick};
use se_ecs::entity::Entity;
use se_ecs::query::{QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{RopeKind, RopeLine, RopeState, SuspensionBridge, Transform3d, find_entity};
use se_physics::{
    BodyKind, CharacterController, Collider3d, Footing, KinematicMass, Physics3d, RigidBody3d,
};
use se_wind::WindField;
use serde::Serialize;

use crate::bridge::{Load, ROW, Span, plan};
use crate::live::solids_of;
use crate::solid::Solid;
use crate::web::Web;

/// Vitesse (m/s) sous laquelle un pont est immobile, et durée (s) avant qu'il s'endorme.
const STILL: f64 = 0.003;
const DOZE: f64 = 1.0;
/// Pas de calcul (s).
const PACE: f64 = 1.0 / 60.0;
/// Vent (m/s) sous lequel un pont endormi le reste.
const BREEZE: f32 = 2.0;
/// Un panneau qui a bougé de moins que cela (m) garde sa place.
const SEEN: f64 = 5e-4;

/// Pont connu du calcul.
struct Known {
    seen: [Tick; 2],
    span: Span,
    panels: Vec<Option<Entity>>,
    /// Dernière place donnée à chaque panneau.
    placed: Vec<(DVec3, DQuat)>,
    loads: Vec<Load>,
    /// Pas de chaque marcheur (tours).
    paces: BTreeMap<Entity, (f64, DVec3)>,
    wind: Vec<DVec3>,
    solids: Vec<Solid>,
    web: Web,
    still: f64,
    asleep: bool,
    stored: bool,
    shown: Vec<DVec3>,
    /// Places au début du tick, une fois le tablier tombé.
    before: Vec<DVec3>,
    unbreakable: bool,
    broke: bool,
}

/// Ponts de la scène (ressource). Tout se reconstruit à partir de l'ECS.
#[derive(Resource, Default)]
pub struct Bridges {
    known: BTreeMap<Entity, Known>,
    problems: BTreeMap<Entity, String>,
    /// Durée du dernier tick (ms).
    pub last_ms: f32,
}

/// Mesures d'un pont.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BridgeReport {
    /// Dimensions calculées.
    pub plan: crate::bridge::Plan,
    /// Masse posée sur le tablier (kg).
    pub carried_kg: f64,
    /// Part de la rupture atteinte (1 : il casse).
    pub strain: f64,
    /// Descente du tablier (m).
    pub dip: f64,
    /// Suspentes et tronçons de câble rompus.
    pub broken: usize,
    /// Le tablier est tombé.
    pub fallen: bool,
    /// Immobile : ne coûte plus rien.
    pub asleep: bool,
}

impl Bridges {
    /// Ponts qui ne peuvent pas marcher, avec le remède.
    pub fn problems(&self) -> impl Iterator<Item = (Entity, &str)> {
        self.problems.iter().map(|(e, t)| (*e, t.as_str()))
    }

    /// Mesures du pont `entity`.
    #[must_use]
    pub fn report(&self, entity: Entity) -> Option<BridgeReport> {
        let k = self.known.get(&entity)?;
        let fallen = k.span.fallen();
        let cables = k.span.chain.segments.iter().filter(|s| s.law < 2);
        Some(BridgeReport {
            plan: k.span.plan.clone(),
            carried_kg: k.loads.iter().map(|l| l.mass).sum(),
            strain: k.span.strain(),
            dip: if fallen { 0.0 } else { k.span.dip() },
            broken: cables.filter(|s| s.cut()).count(),
            fallen,
            asleep: k.asleep,
        })
    }
}

type Walkers = QueryState<(Entity, &'static Transform3d, &'static CharacterController)>;
type Players = QueryState<(Entity, &'static Transform3d, &'static Footing)>;
type Cars = QueryState<(
    &'static Transform3d,
    &'static KinematicMass,
    Option<&'static Collider3d>,
)>;

pub(crate) fn install(engine: &mut Engine) {
    engine.world.insert_resource(Bridges::default());
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("bridges", |world, _| {
            world.insert_resource(Bridges::default());
        });
    engine.add_fixed_systems(bridges_step.before(se_physics::physics3d_step));
}

/// Système exclusif : avance les ponts et place leurs panneaux avant la physique.
fn bridges_step(
    world: &mut World,
    found: &mut QueryState<Entity, With<SuspensionBridge>>,
    walkers: &mut Walkers,
    players: &mut Players,
    cars: &mut Cars,
) {
    let here: Vec<Entity> = found.iter(world).collect();
    let idle = |b: &Bridges| b.known.is_empty() && b.problems.is_empty();
    if here.is_empty() && world.get_resource::<Bridges>().is_none_or(idle) {
        return;
    }
    let started = web_time::Instant::now();
    let dt = world
        .get_resource::<FixedStep>()
        .map_or(0.05, |s| f64::from(s.0));
    world.resource_scope(|world, mut all: Mut<Bridges>| {
        let all = &mut *all;
        all.known.retain(|e, _| here.contains(e));
        all.problems.retain(|e, _| here.contains(e));
        for entity in &here {
            align(world, all, *entity);
        }
        let mut feet: Vec<(Entity, DVec3, f64)> = Vec::new();
        for (e, t, c) in walkers.iter(world).filter(|(.., c)| c.state.grounded) {
            feet.push((e, t.position(), f64::from(c.config.mass)));
        }
        for (e, t, f) in players.iter(world).filter(|(.., f)| f.0 > 0.0) {
            feet.push((e, t.position(), f64::from(f.0)));
        }
        let wheels: Vec<(DVec3, DQuat, f64, Vec3, Vec3)> = cars
            .iter(world)
            .map(|(t, m, c)| {
                let (middle, half) = c.map_or((Vec3::ZERO, Vec3::ONE), |c| {
                    let (_, half) = c.shape.bounds();
                    (c.offset, half)
                });
                (
                    t.position(),
                    t.quat().as_dquat(),
                    f64::from(m.0),
                    middle,
                    half,
                )
            })
            .collect();
        for known in all.known.values_mut() {
            listen(world, known, (&feet, &wheels), dt);
        }
        let mut busy: Vec<&mut Known> = all.known.values_mut().filter(|k| !k.asleep).collect();
        par_for_each_mut(&mut busy, 1, |_, k| advance(k, dt));
        for (entity, known) in &mut all.known {
            if known.span.fallen() && !known.asleep {
                stay_out(world, known);
            }
            give_back(world, *entity, known);
        }
        all.last_ms = started.elapsed().as_secs_f32() * 1000.0;
    });
}

fn stamps(world: &World, entity: Entity) -> [Tick; 2] {
    let Ok(e) = world.get_entity(entity) else {
        return [Tick::new(0); 2];
    };
    [
        e.get_ref::<SuspensionBridge>().map(|r| r.last_changed()),
        e.get_ref::<Transform3d>().map(|r| r.last_changed()),
    ]
    .map(|t| t.unwrap_or(Tick::new(0)))
}

/// Construit le pont s'il est neuf ou réglé à la main.
fn align(world: &mut World, all: &mut Bridges, entity: Entity) {
    let seen = stamps(world, entity);
    let old = all.known.get(&entity);
    if old.is_some_and(|k| k.seen == seen) {
        return;
    }
    let edited = old.is_some();
    let Some(bridge) = world.get::<SuspensionBridge>(entity).cloned() else {
        return;
    };
    let Some(place) = world.get::<Transform3d>(entity).copied() else {
        let e = "un pont a besoin d'une place : ajouter Transform3d (le milieu du tablier)";
        all.problems.insert(entity, e.to_owned());
        return;
    };
    let along = (place.quat() * Vec3::X).as_dvec3();
    let span = plan(&bridge).and_then(|p| Span::new(p, place.position(), along));
    let mut span = match span {
        Ok(span) => span,
        Err(e) => {
            all.known.remove(&entity);
            all.problems.insert(entity, e);
            return;
        }
    };
    all.problems.remove(&entity);
    let mut asleep = true;
    let state = world.get::<RopeState>(entity).filter(|_| !edited);
    if let Some(state) = state.filter(|s| s.points.len() == span.chain.nodes.len()) {
        for (n, p) in span.chain.nodes.iter_mut().zip(&state.points) {
            n.at = place.position() + p.as_dvec3();
        }
        for (n, v) in span.chain.nodes.iter_mut().zip(&state.velocities) {
            n.velocity = v.as_dvec3();
        }
        for (s, w) in span.chain.segments.iter_mut().zip(&state.wholes) {
            s.whole = f64::from(*w);
        }
        if span.fallen() {
            span.drop_deck();
        }
        asleep = state.resting;
    } else if edited {
        asleep = false;
    }
    let panels: Vec<Option<Entity>> = bridge
        .panels
        .iter()
        .map(|id| find_entity(world, *id).filter(|e| world.get::<Transform3d>(*e).is_some()))
        .collect();
    let bays = span.plan.bays;
    if !panels.is_empty() && panels.len() != bays {
        all.problems.insert(
            entity,
            format!(
                "ce pont a {bays} travées et {} panneaux : le refaire avec bridge_create, ou régler \
                 spacing pour retrouver {} travées",
                panels.len(),
                panels.len()
            ),
        );
    }
    let nodes = span.chain.nodes.len() / ROW;
    all.known.insert(
        entity,
        Known {
            seen,
            span,
            placed: vec![(DVec3::NAN, DQuat::IDENTITY); panels.len()],
            panels,
            loads: Vec::new(),
            paces: BTreeMap::new(),
            wind: vec![DVec3::ZERO; nodes],
            solids: Vec::new(),
            web: Web::default(),
            still: 0.0,
            asleep,
            stored: false,
            shown: Vec::new(),
            before: Vec::new(),
            unbreakable: bridge.unbreakable,
            broke: false,
        },
    );
}

type Around<'a> = (
    &'a [(Entity, DVec3, f64)],
    &'a [(DVec3, DQuat, f64, Vec3, Vec3)],
);

/// Relève ce qui pèse sur le tablier, et le vent.
fn listen(world: &World, k: &mut Known, (feet, wheels): Around, dt: f64) {
    let mut loads = Vec::new();
    if !k.span.fallen() {
        let mut paces = BTreeMap::new();
        for (entity, at, mass) in feet {
            let Some([along, aside, _]) = k.span.locate(*at).filter(|p| p[2].abs() < 0.6) else {
                continue;
            };
            let (phase, old) = k.paces.get(entity).copied().unwrap_or((0.0, *at));
            let speed = (*at - old).with_y(0.0).length() / dt;
            let (beat, force) = pace(speed);
            let phase = (phase + beat * dt).fract();
            paces.insert(*entity, (phase, *at));
            let bounce = 1.0 + force * (std::f64::consts::TAU * phase).sin();
            loads.push(Load {
                along,
                aside,
                mass: mass * bounce.max(0.0),
            });
        }
        k.paces = paces;
        for (at, turn, mass, middle, half) in wheels {
            // Deux essieux, aux deux tiers de la caisse.
            for side in [-1.0, 1.0] {
                let reach = if half.x > half.z {
                    Vec3::X * half.x
                } else {
                    Vec3::Z * half.z
                };
                let foot = *middle - Vec3::Y * half.y + reach * (0.65 * side);
                let point = *at + *turn * foot.as_dvec3();
                if let Some([along, aside, up]) = k.span.locate(point)
                    && (-0.6..0.9).contains(&up)
                {
                    loads.push(Load {
                        along,
                        aside,
                        mass: 0.5 * mass,
                    });
                }
            }
        }
        pressed(world, k, &mut loads);
    }
    let same = loads.len() == k.loads.len()
        && loads.iter().zip(&k.loads).all(|(a, b)| {
            (a.mass - b.mass).abs() < 1.0 + 0.02 * b.mass
                && (a.along - b.along).abs() < 0.02
                && (a.aside - b.aside).abs() < 0.02
        });
    if !same || !k.asleep {
        k.loads = loads;
    }
    if !same {
        (k.still, k.asleep) = (0.0, false);
    }
    let field = world.get_resource::<WindField>().filter(|w| !w.is_calm());
    let mut most = 0.0_f32;
    for (i, w) in k.wind.iter_mut().enumerate() {
        let at = k.span.chain.nodes[ROW * i + 1].at.as_vec3();
        let air = field.map_or(Vec3::ZERO, |f| f.at(at));
        most = most.max(air.length());
        *w = air.as_dvec3();
    }
    if most > BREEZE {
        (k.still, k.asleep) = (0.0, false);
    }
    if k.span.fallen() && !k.asleep {
        ground(world, k);
    }
}

/// Fréquence des pas (Hz) d'un marcheur à `speed` m/s, et part de son poids qui va et vient.
fn pace(speed: f64) -> (f64, f64) {
    if speed < 0.2 {
        return (0.0, 0.0);
    }
    if speed < 2.2 {
        // Fréquence mesurée sur des passants, d'après leur vitesse.
        let beat = 0.35 * speed.powi(3) - 1.59 * speed * speed + 2.93 * speed;
        (beat, 0.4 * (speed / 1.4).min(1.0))
    } else {
        ((2.2 + 0.2 * speed).min(3.2), 1.2)
    }
}

/// Choc : l'appui dépasse le poids de tant de fois.
const KNOCK: f64 = 2.5;

/// Objets libres posés sur les panneaux, et ce qu'ils portent.
///
/// Un tas pèse la masse de ses objets, partagée selon les appuis mesurés : le va-et-vient du tablier
/// ne passe pas pour un changement de charge, l'inertie étant déjà dans le calcul du pont. Un choc
/// passe avec toute sa force.
fn pressed(world: &World, k: &Known, loads: &mut Vec<Load>) {
    use se_physics::rapier3d::prelude as rp;
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return;
    };
    let rapier = physics.rapier();
    let parent = |c: rp::ColliderHandle| rapier.colliders.get(c).and_then(rp::Collider::parent);
    let free = |b: rp::RigidBodyHandle| rapier.bodies.get(b).filter(|b| b.is_dynamic());
    let panels: Vec<rp::ColliderHandle> = (k.panels.iter().flatten())
        .filter_map(|p| physics.collider_of(*p))
        .collect();
    // Appui (kg) de chaque objet qui touche le tablier.
    let mut felt: BTreeMap<(u32, u32), (f64, DVec3)> = BTreeMap::new();
    for handle in &panels {
        for pair in rapier.contact_pairs_with(*handle) {
            let first = pair.collider1 == *handle;
            let other = if first {
                pair.collider2
            } else {
                pair.collider1
            };
            let Some(b) = parent(other).filter(|b| free(*b).is_some()) else {
                continue;
            };
            let up = crate::solid::d(pair.total_impulse()).y * if first { 1.0 } else { -1.0 };
            let at = free(b).map_or(DVec3::ZERO, |b| crate::solid::d(b.center_of_mass()));
            let entry = felt.entry(b.into_raw_parts()).or_insert((0.0, at));
            // Endormi, il ne donne plus d'impulsion mais pèse toujours.
            let asleep = free(b).is_some_and(rp::RigidBody::is_sleeping);
            let press = up.max(0.0) / (PACE * 9.81);
            entry.0 += if asleep { 1.0 } else { press };
        }
    }
    felt.retain(|_, f| f.0 > 0.0);
    let mut seen = BTreeSet::new();
    for start in felt.keys() {
        if seen.contains(start) {
            continue;
        }
        let (mut pile, mut mass, mut held) = (vec![*start], 0.0, false);
        let mut stands = Vec::new();
        seen.insert(*start);
        while let Some(key) = pile.pop() {
            let Some(body) = free(rp::RigidBodyHandle::from_raw_parts(key.0, key.1)) else {
                continue;
            };
            mass += body.mass();
            stands.extend(felt.get(&key).copied());
            for c in body.colliders() {
                for pair in rapier
                    .contact_pairs_with(*c)
                    .filter(|p| p.has_any_active_contact())
                {
                    let other = if pair.collider1 == *c {
                        pair.collider2
                    } else {
                        pair.collider1
                    };
                    match parent(other).filter(|b| free(*b).is_some()) {
                        Some(b) if seen.insert(b.into_raw_parts()) => {
                            pile.push(b.into_raw_parts());
                        }
                        None => held |= !panels.contains(&other),
                        Some(_) => {}
                    }
                }
            }
        }
        let press: f64 = stands.iter().map(|s| s.0).sum();
        let total = if held || press > KNOCK * mass {
            press.min(if held { mass } else { f64::MAX })
        } else {
            mass
        };
        for (part, at) in stands {
            if let Some([along, aside, _]) = k.span.locate(at) {
                loads.push(Load {
                    along,
                    aside,
                    mass: total * part / press,
                });
            }
        }
    }
}

/// Décor autour d'un pont tombé : ses câbles s'y posent.
fn ground(world: &World, k: &mut Known) {
    use se_physics::rapier3d::prelude as rp;
    k.solids.clear();
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return;
    };
    let nodes = &k.span.chain.nodes;
    let low = nodes.iter().fold(DVec3::MAX, |m, n| m.min(n.at)) - 2.0;
    let high = nodes.iter().fold(DVec3::MIN, |m, n| m.max(n.at)) + 0.5;
    if !low.is_finite() || !high.is_finite() {
        return;
    }
    let region = rp::Aabb::new(crate::solid::r(low), crate::solid::r(high));
    let filter = rp::QueryFilter::only_fixed().exclude_sensors();
    let mut near: Vec<rp::ColliderHandle> = physics
        .rapier()
        .query_pipeline_with_filter(filter)
        .intersect_aabb_conservative(region)
        .map(|(handle, _)| handle)
        .collect();
    near.sort_by_key(|h| h.into_raw_parts());
    for handle in near {
        solids_of(physics.rapier(), handle, PACE, &mut k.solids);
    }
}

/// Aucun point d'un câble tombé ne passe à travers le décor, même lancé très vite.
fn stay_out(world: &World, k: &mut Known) {
    use se_physics::rapier3d::prelude as rp;
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return;
    };
    let filter = rp::QueryFilter::only_fixed().exclude_sensors();
    let query = physics.rapier().query_pipeline_with_filter(filter);
    let radius = k.span.chain.laws[0].radius;
    for (n, old) in k.span.chain.nodes.iter_mut().zip(&k.before) {
        let way = n.at - *old;
        let length = way.length();
        if length < 1e-6 || !length.is_finite() {
            continue;
        }
        let ray = rp::Ray::new(crate::solid::r(*old), crate::solid::r(way / length));
        if let Some((_, hit)) = query.cast_ray_and_get_normal(&ray, length, true)
            && hit.time_of_impact > 0.0
        {
            let normal = crate::solid::d(hit.normal);
            let at = *old + way * (hit.time_of_impact / length) + normal * radius;
            n.velocity -= normal * n.velocity.dot(normal).min(0.0);
            n.place(at, n.velocity * 0.5);
            n.fresh = true;
        }
    }
}

fn advance(k: &mut Known, dt: f64) {
    if k.span.fallen() {
        k.before.clear();
        k.before.extend(k.span.chain.nodes.iter().map(|n| n.at));
    }
    k.span.carry(&k.loads);
    let steps = (dt / PACE).ceil().clamp(1.0, 12.0);
    let h = dt / steps;
    for _ in 0..steps as usize {
        let wind = &k.wind;
        k.span.blow(|i| wind[i.min(wind.len() - 1)]);
        let before = k.unbreakable.then(|| k.span.chain.segments.clone());
        k.broke |= k.span.step(&mut k.web, h, &k.solids);
        if let Some(before) = before {
            for (s, b) in k.span.chain.segments.iter_mut().zip(&before) {
                s.whole = b.whole;
            }
            k.broke = false;
        }
        if k.broke && !k.span.fallen() && k.span.gives_way() {
            k.span.drop_deck();
        }
    }
    let nodes = &k.span.chain.nodes;
    let sum: f64 = nodes.iter().map(|n| n.velocity.length_squared()).sum();
    let quiet = (sum / nodes.len() as f64).sqrt() < STILL && k.paces.values().all(|p| p.0 == 0.0);
    k.still = if quiet { k.still + dt } else { 0.0 };
    k.asleep = k.still > DOZE;
}

/// Place des panneaux, état et forme à l'écran.
fn give_back(world: &mut World, entity: Entity, k: &mut Known) {
    if k.asleep && k.stored {
        return;
    }
    k.stored = k.asleep;
    let fallen = k.span.fallen();
    for i in 0..k.panels.len().min(k.span.plan.bays) {
        let Some(panel) = k.panels[i] else { continue };
        if fallen {
            release(world, k, i, panel);
            continue;
        }
        let (at, turn) = seat(&k.span, i);
        let old = k.placed[i];
        if at.distance(old.0) < SEEN && turn.angle_between(old.1) < 1e-4 {
            continue;
        }
        k.placed[i] = (at, turn);
        if let Some(mut t) = world.get_mut::<Transform3d>(panel) {
            t.set_position(at);
            let (y, x, z) = turn.as_quat().to_euler(EulerRot::YXZ);
            t.rotation = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
        }
    }
    let base = world
        .get::<Transform3d>(entity)
        .map_or(DVec3::ZERO, Transform3d::position);
    store(world, entity, k, base);
    show(world, entity, k, base);
}

/// Pose d'un panneau entre ses quatre coins.
fn seat(span: &Span, bay: usize) -> (DVec3, DQuat) {
    let corner = |i: usize, k: usize| span.chain.nodes[ROW * i + k].at;
    let [a, b, c, d] = [
        corner(bay, 1),
        corner(bay, 2),
        corner(bay + 1, 1),
        corner(bay + 1, 2),
    ];
    let along = (c + d - a - b).normalize_or(DVec3::X);
    let across = b + d - a - c;
    let up = across.cross(along).normalize_or(DVec3::Y);
    let turn = DMat3::from_cols(along, up, along.cross(up));
    ((a + b + c + d) * 0.25, DQuat::from_mat3(&turn).normalize())
}

/// Le tablier est tombé : ses panneaux deviennent des objets libres, avec leur élan.
fn release(world: &mut World, k: &Known, bay: usize, panel: Entity) {
    let Some(mut body) = world.get_mut::<RigidBody3d>(panel) else {
        return;
    };
    if body.kind != BodyKind::Kinematic {
        return;
    }
    let corners = [1, 2, ROW + 1, ROW + 2].map(|n| k.span.chain.nodes[ROW * bay + n]);
    let velocity = corners.iter().map(|n| n.velocity).sum::<DVec3>() * 0.25;
    let mut free = RigidBody3d::new(BodyKind::Dynamic);
    free.velocity = velocity.as_vec3();
    *body = free;
}

fn store(world: &mut World, entity: Entity, k: &Known, base: DVec3) {
    let c = &k.span.chain;
    let state = RopeState {
        points: c.nodes.iter().map(|n| (n.at - base).as_vec3()).collect(),
        velocities: if k.asleep {
            Vec::new()
        } else {
            c.nodes.iter().map(|n| n.velocity.as_vec3()).collect()
        },
        rests: Vec::new(),
        wholes: if c.segments.iter().all(|s| s.whole >= 1.0) {
            Vec::new()
        } else {
            c.segments.iter().map(|s| s.whole as f32).collect()
        },
        resting: k.asleep,
    };
    world.entity_mut(entity).insert(state);
}

/// Câbles et suspentes à dessiner, avec leur diamètre.
fn outline(span: &Span) -> (Vec<Vec<DVec3>>, Vec<f32>) {
    let nodes = &span.chain.nodes;
    let (thick, thin) = (span.plan.cable as f32, span.plan.hanger as f32);
    let (mut pieces, mut widths) = (Vec::new(), Vec::new());
    for side in [0, 3] {
        let mut piece = vec![nodes[side].at];
        let main =
            (span.chain.segments.iter()).filter(|s| s.law == 0 && s.ends[0] as usize % ROW == side);
        for s in main {
            let next = nodes[s.ends[1] as usize].at;
            if s.cut() {
                pieces.push(std::mem::replace(&mut piece, vec![next]));
                widths.push(thick);
            } else {
                piece.push(next);
            }
        }
        pieces.push(piece);
        widths.push(thick);
        // Haubans de retenue, du haut des pylônes au sol derrière.
        let row = nodes.len() / ROW;
        for (i, way) in [(0, -1.0), (row - 1, 1.0)] {
            let top = nodes[ROW * i + side].at;
            let along = (nodes[ROW * (row - 1) + side].at - nodes[side].at).normalize_or(DVec3::X);
            pieces.push(vec![
                top,
                top + along * (way * 2.0 * span.plan.tower) - DVec3::Y * span.plan.tower,
            ]);
            widths.push(thick);
        }
    }
    for s in span
        .chain
        .segments
        .iter()
        .filter(|s| s.law == 1 && !s.cut())
    {
        pieces.push(s.ends.map(|e| nodes[e as usize].at).to_vec());
        widths.push(thin);
    }
    let mut kept = widths.into_iter();
    let mut lines = Vec::new();
    let mut sizes = Vec::new();
    for p in pieces {
        let w = kept.next().unwrap_or(thick);
        if p.len() > 1 {
            lines.push(p);
            sizes.push(w);
        }
    }
    (lines, sizes)
}

fn show(world: &mut World, entity: Entity, k: &mut Known, base: DVec3) {
    let nodes = &k.span.chain.nodes;
    let moved = k.shown.len() != nodes.len()
        || k.broke
        || (nodes.iter().zip(&k.shown)).any(|(n, s)| n.at.distance_squared(*s) > 1e-4);
    if !moved {
        return;
    }
    k.broke = false;
    k.shown = nodes.iter().map(|n| n.at).collect();
    let (pieces, widths) = outline(&k.span);
    let coarse = |x: f64| ((x * 20.0).round() / 20.0) as f32;
    let whole = k.span.chain.segments.iter().filter(|s| s.law < 2);
    let line = RopeLine {
        shape: RopeLine::pack(&pieces, base),
        kind: RopeKind::SteelCable,
        diameter: k.span.plan.cable as f32,
        widths,
        strain: coarse(k.span.strain().min(1.0)),
        whole: coarse(whole.fold(1.0, |m: f64, s| m.min(s.whole))),
    };
    world.entity_mut(entity).insert(line);
}
