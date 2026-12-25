//! Un pas de vent par tick : tenir le champ à jour, puis pousser les corps.

use std::sync::Arc;
use std::thread::JoinHandle;
use web_time::Instant;

use glam::{Vec2, Vec3};
use se_core::{Engine, FixedStep, SessionHooks};
use se_ecs::entity::Entity;
use se_ecs::query::{QueryState, With, Without};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{AttachedTo, EntityId, Environment, LivingSky, Transform3d, WindBlocker, WindSource};
use se_liquid::LiquidReport;
use se_physics::{
    BodyKind, CharacterController, Collider3d, ColliderShape3d, ExternalForce3d, ImposedDrag,
    Physics3d, Physics3dConfig, RigidBody3d, Scenery3d,
};
use serde::Serialize;

use crate::drag::{Airfoil, FreeBody};
use crate::field::{Ambient, WindField};
use crate::flow::{FlowLimits, FlowMap, FlowTask, Layout, Spare, advance, finish, flat_ground};
use crate::source::{Placed, RotorWashes};

/// Directions de vent qui ont leur carte d'abri (une tous les 10°).
const HEADINGS: f32 = 36.0;
/// Ticks entre deux examens d'un décor qui change.
const SETTLE: u64 = 20;
/// Ticks du passage d'une carte à la suivante.
const FADE: u64 = 20;
/// Part du frottement qu'on considère sûre pour laisser dormir un objet.
const SURE: f32 = 0.8;
/// Vitesse (m/s, rad/s) sous laquelle un corps est posé.
const STILL: f32 = 0.05;

/// Réglages du vent.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct WindConfig {
    /// Taille des cartes d'abri.
    pub limits: FlowLimits,
    /// Serveur : pose [`WindBlocker`] sur le décor immobile, pour les clients.
    pub mark_scenery: bool,
    /// Client : seules les entités marquées arrêtent le vent (il ne sait pas ce qui bouge).
    pub trust_marks: bool,
}

/// Mesures du dernier tick.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct WindReport {
    /// Corps poussés.
    pub pushed: usize,
    /// Corps que leur poids et leur frottement retiennent.
    pub held: usize,
    /// Cartes d'abri calculées depuis le départ.
    pub maps: u64,
    /// Une carte est en cours de calcul.
    pub computing: bool,
    /// Durée de la dernière carte (ms, dans son fil).
    pub map_ms: f32,
    /// Temps du vent pendant ce tick (ms).
    pub step_ms: f32,
}

/// Ce dont dépend une carte.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    scenery: u64,
    heading: Vec2,
    roughness: f32,
}

/// Direction de carte la plus proche de `wind`. Elle ne dépend que du vent, pas de l'ordre des
/// changements : un joueur qui arrive en cours de partie calcule la même carte.
fn map_heading(wind: Vec2) -> Vec2 {
    let step = std::f32::consts::TAU / HEADINGS;
    Vec2::from_angle((wind.to_angle() / step).round() * step)
}

struct Job {
    key: Key,
    /// Tick où la carte entre en service : le même à chaque relecture d'une session.
    ready: u64,
    work: Work,
}

enum Work {
    Thread(JoinHandle<(FlowMap, f32)>),
    /// Sans fil disponible (navigateur) : un morceau à chaque image.
    Pieces(FlowTask),
}

/// Cache du vent, refait depuis l'ECS.
#[derive(Resource, Default)]
struct WindCache {
    tick: u64,
    examined: Option<u64>,
    /// Révision du décor et nombre de marques reçues.
    revision: Option<(u64, usize)>,
    scenery: Arc<Vec<Scenery3d>>,
    signature: u64,
    ground: f32,
    /// Le décor est plat : pas de carte.
    flat: bool,
    map: Option<(Key, Option<Arc<FlowMap>>)>,
    fading: Option<(Arc<FlowMap>, u64)>,
    job: Option<Job>,
    /// Place de la carte d'avant, pour la prochaine. Un client n'en garde pas : un téléphone a
    /// mieux à en faire.
    spare: Spare,
    sources: Arc<Vec<Placed>>,
    placed: Vec<Placed>,
    washes: Arc<Vec<Placed>>,
    pushes: Vec<(Entity, Option<(Vec3, Vec3)>)>,
    /// Objets posés qui tiennent malgré les pires rafales, dans l'ordre de la requête, avec le
    /// souffle local (m/s) qu'ils supportent en plus.
    rests: Vec<Option<(Rest, f32)>>,
    climate: Option<Climate>,
    report: WindReport,
}

/// Installe le vent. À appeler après les liquides et juste avant
/// `se_physics::add_physics3d_systems`.
pub fn install_wind(engine: &mut Engine) {
    engine.world.insert_resource(WindCache::default());
    engine.world.insert_resource(WindReport::default());
    engine
        .world
        .get_resource_or_insert_with(WindConfig::default);
    engine
        .world
        .get_resource_or_insert_with(SessionHooks::default)
        .reset("wind", |world, _| {
            world.insert_resource(WindCache::default());
            world.remove_resource::<WindField>();
            world.remove_resource::<RotorWashes>();
        });
    // L'ordre des appels ne suffit pas : l'ordonnanceur ne le garantit pas.
    engine.add_fixed_systems(
        wind_step
            .after(se_liquid::liquid_step)
            .before(se_physics::physics3d_step),
    );
}

type Movable = (
    Entity,
    Option<&'static EntityId>,
    &'static RigidBody3d,
    &'static Collider3d,
    &'static Transform3d,
    Option<&'static ExternalForce3d>,
    Option<&'static ImposedDrag>,
);

/// Météo de la scène, et ses nuages s'ils vivent.
type Air = (&'static Environment, Option<&'static LivingSky>);

/// Tout ce qui décide qu'un objet posé tient face au vent. Tant que rien ne change, la réponse
/// du tick précédent vaut encore.
#[derive(Debug, Clone, PartialEq)]
struct Rest {
    entity: Entity,
    place: Transform3d,
    shape: ColliderShape3d,
    offset: Vec3,
    density: f32,
    friction: f32,
    gravity_scale: f32,
    law: Option<ImposedDrag>,
}

/// Vent et gravité pour lesquels les réponses de [`Rest`] valent.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Climate {
    ambient: Ambient,
    ground: f32,
    /// Numéro de la carte d'abri, qui donne aussi la hauteur du sol.
    map: u64,
    gravity: f32,
}

/// Système exclusif : le champ de vent, puis la poussée de chaque corps dynamique.
pub fn wind_step(
    world: &mut World,
    environments: &mut QueryState<Air>,
    sources: &mut QueryState<(&'static WindSource, &'static Transform3d)>,
    bodies: &mut QueryState<Movable, Without<AttachedTo>>,
) {
    let started = Instant::now();
    refresh(world, environments, sources);
    let field = world.get_resource::<WindField>().cloned();
    breathe(world, field.as_ref().filter(|f| !f.is_calm()));
    let Some(field) = field else {
        return;
    };
    let Some(mut cache) = world.remove_resource::<WindCache>() else {
        return;
    };
    cache.pushes.clear();
    cache.report.pushed = 0;
    cache.report.held = 0;
    if world.contains_resource::<Physics3d>() {
        collect_pushes(world, &field, bodies, &mut cache);
        apply_pushes(world, &cache.pushes);
    }
    cache.report.step_ms = started.elapsed().as_secs_f32() * 1000.0;
    world.insert_resource(cache.report);
    world.insert_resource(cache);
}

/// Donne à chaque personnage marcheur l'air qui l'entoure.
fn breathe(world: &mut World, field: Option<&WindField>) {
    if world.component_id::<CharacterController>().is_none() {
        return;
    }
    let mut walkers =
        world.query_filtered::<(&Transform3d, &mut CharacterController), Without<AttachedTo>>();
    for (t, mut walker) in walkers.iter_mut(world) {
        let height = walker.config.wind_height(walker.state.crouched);
        let air = field
            .filter(|_| walker.config.wind_area > 0.0)
            .map_or(Vec3::ZERO, |f| f.at(t.translation + Vec3::Y * height));
        if walker.input.air != air {
            walker.input.air = air;
        }
    }
}

/// Met le champ à jour sans pousser les corps : monde miroir d'un client, partie en pause.
pub fn refresh_field(world: &mut World) {
    let mut environments = world.query();
    let mut sources = world.query();
    refresh(world, &mut environments, &mut sources);
}

/// `true` tant que le vent de `world` se met en place : décor pas encore lu, ou carte d'abri en
/// cours de calcul.
#[must_use]
pub fn is_settling(world: &World) -> bool {
    world
        .get_resource::<WindField>()
        .is_some_and(|f| !f.is_calm())
        && world
            .get_resource::<WindCache>()
            .is_none_or(|c| c.map.is_none() || c.job.is_some())
}

/// Un objet à la traînée mesurée fait exister l'air, même dans une scène sans `Environment`.
fn has_measured_drag(world: &mut World) -> bool {
    world.component_id::<ImposedDrag>().is_some()
        && !world
            .query_filtered::<(), With<ImposedDrag>>()
            .query(world)
            .is_empty()
}

fn refresh(
    world: &mut World,
    environments: &mut QueryState<Air>,
    sources: &mut QueryState<(&'static WindSource, &'static Transform3d)>,
) {
    let (environment, outflows) = environments
        .query(world)
        .iter()
        .next()
        .map_or((None, Vec::new()), |(env, sky)| {
            (Some(*env), sky.map_or_else(Vec::new, se_sky::outflows))
        });
    let blowing = world
        .get_resource::<RotorWashes>()
        .is_some_and(|w| !w.0.is_empty());
    let any_source = blowing || !sources.query(world).is_empty();
    if environment.is_none() && !any_source && !has_measured_drag(world) {
        if world.contains_resource::<WindField>() {
            world.remove_resource::<WindField>();
        }
        return;
    }
    let mut cache = world.remove_resource::<WindCache>().unwrap_or_default();
    let config = world
        .get_resource::<WindConfig>()
        .copied()
        .unwrap_or_default();
    cache.tick += 1;
    let ambient = environment.as_ref().map_or(Ambient::CALM, Ambient::of);
    cache.examine(world, &config);
    cache.update_map(&ambient, &config.limits, any_source, config.trust_marks);

    cache.placed.clear();
    for (source, t) in sources.query(world).iter() {
        let ground = cache.ground_at(t.translation);
        cache.placed.extend(Placed::new(*source, t, ground));
    }
    // Ordre stable, quel que soit l'ordre de création chez le serveur et le client.
    cache.placed.sort_unstable_by(|a, b| {
        let key = |p: &Placed| [p.position.x, p.position.y, p.position.z, p.source.radius];
        key(a)
            .iter()
            .zip(key(b))
            .map(|(a, b)| a.total_cmp(&b))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if *cache.sources != cache.placed {
        cache.sources = Arc::new(cache.placed.clone());
    }
    let washes: Vec<Placed> = world
        .get_resource::<RotorWashes>()
        .into_iter()
        .flat_map(|w| &w.0)
        .filter_map(|w| Placed::wash(w, cache.ground_at(w.position)))
        .collect();
    if *cache.washes != washes {
        cache.washes = Arc::new(washes);
    }
    let map = cache.map.as_ref().and_then(|(_, map)| map.clone());
    let fading = cache.fading.as_ref().and_then(|(old, end)| {
        let left = end.saturating_sub(cache.tick);
        (left > 0).then(|| (Arc::clone(old), left as f32 / FADE as f32))
    });
    let faded = cache.fading.take_if(|_| fading.is_none());
    let field = WindField::new(
        ambient,
        cache.ground,
        map,
        fading,
        Arc::clone(&cache.sources),
        Arc::clone(&cache.washes),
    )
    .with_outflows(outflows);
    // Le vent d'avant lâche la vieille carte : sa place servira à la prochaine.
    world.insert_resource(field);
    if let Some(old) = faded.and_then(|(old, _)| Arc::into_inner(old))
        && !config.trust_marks
    {
        cache.spare = old.recycle();
    }
    world.insert_resource(cache);
}

/// Empreinte du décor (FNV) : change dès qu'un morceau bouge, apparaît ou disparaît.
fn signature(scenery: &[Scenery3d]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut feed = |x: f64| {
        // Au centimètre près : un client reçoit des positions arrondies.
        let q = (x * 100.0).round() as i64 as u64;
        hash = (hash ^ q).wrapping_mul(0x0100_0000_01b3);
    };
    for s in scenery {
        let b = s.shape.compute_aabb(&s.pose);
        for x in [b.mins, b.maxs] {
            feed(x.x);
            feed(x.y);
            feed(x.z);
        }
    }
    hash
}

impl WindCache {
    fn ground_at(&self, p: Vec3) -> f32 {
        self.map
            .as_ref()
            .and_then(|(_, map)| map.as_ref()?.ground(p))
            .unwrap_or(self.ground)
    }

    /// Relit le décor immobile s'il a changé.
    fn examine(&mut self, world: &mut World, config: &WindConfig) {
        let Some(physics) = world.get_resource::<Physics3d>() else {
            return;
        };
        let due = self.examined.is_none_or(|t| self.tick >= t + SETTLE);
        // Une marque peut arriver du serveur après son mur.
        let marks = world
            .try_query_filtered::<(), With<WindBlocker>>()
            .filter(|_| due && config.trust_marks)
            .map_or(0, |mut marks| marks.iter(world).count());
        let revision = (physics.scenery_revision(), marks);
        // Au premier tick, la physique n'a pas encore lu la scène.
        if self.tick < 2 || self.revision == Some(revision) || !due {
            return;
        }
        let first = self.examined.replace(self.tick).is_none();
        self.revision = Some(revision);
        let marked = |e: Entity| world.get::<WindBlocker>(e).is_some();
        let scenery = physics.scenery(|e| !config.trust_marks || marked(e));
        let signature = signature(&scenery);
        if signature != self.signature || first {
            self.signature = signature;
            self.ground = flat_ground(&scenery);
            self.scenery = Arc::new(scenery);
            self.flat = Layout::new(&self.scenery, &config.limits).is_none();
        }
        if config.mark_scenery {
            self.mark(world);
        }
    }

    /// Dit aux clients quelles entités arrêtent le vent.
    fn mark(&self, world: &mut World) {
        let mut blocking: Vec<Entity> = self
            .scenery
            .iter()
            .map(|s| s.entity)
            .filter(|e| world.get::<Collider3d>(*e).is_some())
            .collect();
        blocking.sort_unstable();
        blocking.dedup();
        let stale: Vec<Entity> = world
            .query_filtered::<Entity, With<WindBlocker>>()
            .iter(world)
            .filter(|e| blocking.binary_search(e).is_err())
            .collect();
        for e in stale {
            world.entity_mut(e).remove::<WindBlocker>();
        }
        for e in blocking {
            if world.get::<WindBlocker>(e).is_none()
                && let Ok(mut entity) = world.get_entity_mut(e)
            {
                entity.insert(WindBlocker {});
            }
        }
    }

    fn update_map(
        &mut self,
        ambient: &Ambient,
        limits: &FlowLimits,
        any_source: bool,
        patient: bool,
    ) {
        // Un client affiche : il prend la carte dès qu'elle est prête, sans jamais l'attendre.
        if let Some(mut job) = self.job.take() {
            let due = !patient && self.tick >= job.ready;
            let done = match job.work {
                Work::Thread(thread) if due || patient && thread.is_finished() => {
                    // Un fil interrompu laisse le vent sans abri plutôt que d'arrêter la partie.
                    Ok(thread.join().ok().map(|(map, ms)| {
                        self.report.map_ms = ms;
                        map
                    }))
                }
                Work::Pieces(task) if due => Ok(Some(finish(task))),
                Work::Pieces(mut task) => match advance(&mut task) {
                    Some(map) if patient => Ok(Some(map)),
                    // Le serveur change de carte à un tick fixé d'avance.
                    Some(map) => Err(Work::Pieces(Box::pin(std::future::ready(map)))),
                    None => Err(Work::Pieces(task)),
                },
                thread => Err(thread),
            };
            match done {
                Ok(map) => self.adopt(job.key, map),
                Err(work) => {
                    job.work = work;
                    self.job = Some(job);
                }
            }
        }
        let blowing = ambient.wind.length_squared() > 0.0;
        if self.tick < 2 || !blowing && !any_source {
            return;
        }
        let current = self.map.as_ref().map(|(key, _)| *key);
        let wanted = Key {
            scenery: self.signature,
            // Sans vent, la carte ne sert qu'aux murs : sa direction ne compte pas.
            heading: match current {
                Some(key) if !blowing => key.heading,
                _ => map_heading(ambient.wind),
            },
            roughness: ambient.roughness,
        };
        if self.job.is_some() || current == Some(wanted) {
            self.report.computing = self.job.is_some();
            return;
        }
        let Some(layout) = (!self.flat)
            .then(|| Layout::new(&self.scenery, limits))
            .flatten()
        else {
            self.adopt(wanted, None);
            return;
        };
        let ready = self.tick + 10 + layout.cells() as u64 / 8000;
        let scenery = Arc::clone(&self.scenery);
        let spare = std::mem::take(&mut self.spare);
        // La première carte retient la partie : tous les cœurs s'y mettent. Les suivantes se
        // calculent à côté du jeu, sur un seul fil.
        let awaited = current.is_none() && !patient;
        let compute = move || {
            let started = Instant::now();
            let (heading, z0) = (wanted.heading, wanted.roughness);
            let map = finish(layout.solve(scenery, heading, z0, spare, awaited));
            (map, started.elapsed().as_secs_f32() * 1000.0)
        };
        self.report.maps += 1;
        // La première carte se calcule pendant le chargement ; les suivantes à côté du jeu.
        if awaited {
            let (map, ms) = compute();
            self.report.map_ms = ms;
            self.adopt(wanted, Some(map));
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("vent".to_owned())
            .spawn(compute);
        let work = match spawned {
            Ok(thread) => Work::Thread(thread),
            Err(_) => {
                let Some(layout) = Layout::new(&self.scenery, limits) else {
                    return;
                };
                let scenery = Arc::clone(&self.scenery);
                Work::Pieces(layout.solve(
                    scenery,
                    wanted.heading,
                    wanted.roughness,
                    Spare::default(),
                    false,
                ))
            }
        };
        self.job = Some(Job {
            key: wanted,
            ready,
            work,
        });
        self.report.computing = true;
    }

    fn adopt(&mut self, key: Key, map: Option<FlowMap>) {
        let map = map.map(Arc::new);
        self.report.computing = false;
        if let Some((_, Some(old))) = self.map.replace((key, map)) {
            self.fading = Some((old, self.tick + FADE));
        }
    }
}

fn collect_pushes(
    world: &mut World,
    field: &WindField,
    bodies: &mut QueryState<Movable, Without<AttachedTo>>,
    cache: &mut WindCache,
) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let (down, gravity) = (gravity, gravity.length());
    let wet = world
        .get_resource::<LiquidReport>()
        .map_or(&[][..], |r| &r.bodies[..]);
    let climate = Climate {
        ambient: Ambient {
            drift: [0.0; 2],
            ..field.ambient()
        },
        ground: cache.ground,
        map: cache.report.maps,
        gravity,
    };
    if cache.climate != Some(climate) || field.is_fading() {
        cache.rests.clear();
        cache.climate = Some(climate);
    }
    let bodies = bodies.query(world);
    for (rank, (entity, id, body, collider, t, forced, law)) in bodies.iter().enumerate() {
        let other = forced.map_or(Vec3::ZERO, |f| f.force);
        let forced = forced.is_some();
        // Ce qui trempe flotte ou glisse sur le fond : rien ne le retient.
        let submerged = id
            .filter(|_| !wet.is_empty())
            .and_then(|id| {
                wet.binary_search_by_key(&id.0, |b| b.id.map_or(u64::MAX, |i| i.0))
                    .ok()
            })
            .map_or(0.0, |at| wet[at].submerged);
        let dry = 1.0 - submerged;
        let resting = submerged <= 0.0
            && body.velocity.length_squared() < STILL * STILL
            && body.angular_velocity.length_squared() < STILL * STILL;
        let rest = Rest {
            entity,
            place: *t,
            shape: collider.shape.clone(),
            offset: collider.offset,
            density: collider.density,
            friction: collider.friction,
            gravity_scale: body.gravity_scale,
            law: law.copied(),
        };
        if resting
            && body.kind == BodyKind::Dynamic
            && !collider.sensor
            && let Some(Some((known, margin))) = cache.rests.get(rank)
            && *known == rest
            && field.blast(t.translation) <= *margin
        {
            if forced {
                cache.pushes.push((entity, None));
            }
            cache.report.held += 1;
            continue;
        }
        if rank >= cache.rests.len() {
            cache.rests.resize(rank + 1, None);
        }
        cache.rests[rank] = None;
        if body.kind != BodyKind::Dynamic
            || collider.sensor
            || !t.translation.is_finite()
            || !body.velocity.is_finite()
        {
            continue;
        }
        let mut foil = Airfoil::new(&collider.shape, t.scale);
        if let Some(law) = law {
            foil = foil.imposed(*law);
        }
        let mass = collider.density * foil.volume();
        if !(mass.is_finite() && mass > 0.0) {
            continue;
        }
        let rotation = t.quat();
        let center = t.translation + rotation * (collider.offset * t.scale);
        let weight = mass * gravity * body.gravity_scale;
        let half_height = foil.half_height(rotation);
        // Le frottement et le poids retiennent-ils l'objet posé ? (glisser, puis basculer)
        let holds = |side: f32, up: f32| {
            let left = SURE * (weight - up);
            side <= left * collider.friction.min(1.0)
                && side * half_height <= left * foil.half_base(rotation)
        };
        if resting {
            // Vent le plus fort que le poids et le frottement retiennent à coup sûr.
            let pull = foil.most(1.0);
            let grip = SURE * collider.friction.min(1.0);
            let base = SURE * foil.half_base(rotation);
            let share = (grip / (1.0 + grip)).min(base / (half_height + base));
            let margin = (weight.max(0.0) * share / pull).sqrt() - field.ceiling(center);
            if margin >= 0.0 && field.blast(t.translation) <= margin {
                cache.rests[rank] = Some((rest, margin));
                if forced {
                    cache.pushes.push((entity, None));
                }
                cache.report.held += 1;
                continue;
            }
        }
        if dry <= 0.0 {
            continue;
        }
        let gap = center.y - half_height - field.ground_at(center);
        let relative = field.at(center) - body.velocity;
        if resting {
            let push = foil.push(rotation, relative, gap);
            let side = Vec3::new(push.force.x, 0.0, push.force.z).length();
            if holds(side, push.force.y.max(0.0)) {
                if forced {
                    cache.pushes.push((entity, None));
                }
                cache.report.held += 1;
                continue;
            }
        }
        // Posé, le sol annule déjà ces forces.
        let gain = if resting {
            Vec3::ZERO
        } else {
            (down * body.gravity_scale + other / mass) * dt
        };
        let free = FreeBody {
            spin: body.angular_velocity,
            mass,
            gain,
        };
        let push = foil.push_during(rotation, relative, free, gap, dt);
        cache
            .pushes
            .push((entity, Some((push.force * dry, push.torque * dry))));
        cache.report.pushed += 1;
    }
}

fn apply_pushes(world: &mut World, pushes: &[(Entity, Option<(Vec3, Vec3)>)]) {
    for (entity, push) in pushes {
        if let Some(mut external) = world.get_mut::<ExternalForce3d>(*entity) {
            match push {
                Some((force, torque)) => external.add(*force, *torque),
                None => external.hold(),
            }
        } else if let (Some((force, torque)), Ok(mut e)) = (push, world.get_entity_mut(*entity)) {
            let mut external = ExternalForce3d::default();
            external.set(*force, *torque);
            e.insert(external);
        }
    }
}
