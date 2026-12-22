//! Le pas des sens : bruits, ouïe, vue, mémoire, lieux à fouiller, événements.

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;
use glam::{Quat, Vec2, Vec3};
use se_audio::{Acoustics, refresh_acoustics};
use se_command::{EntityId, Noise, Noises, SenseEvent, Signal, Signals};
use se_core::{Engine, FixedStep, KnownComponents, SessionHooks, Tick};
use se_ecs::{ComponentRegistry, EcsError, Transform, Transform3d, find_entity, root_of};
use se_nav::{LinkMask, NavAgent, NavWorld};
use se_physics::{Collider, Collider3d, ColliderShape3d};
use serde::Serialize;

use crate::component::{
    MAX_PERCEPTS, Mood, NoiseMaker, PerceivedBy, Percept, Perception, SeeThrough, Senses,
};
use crate::hearing::{audible_range, hear};
use crate::noise::{NoiseTrack, is_animated_step, make_noises};
use crate::sight::{first_obstacle, look, side};

/// Un son sous ce niveau n'est pas entendu (dB), avant la finesse d'oreille : fond sonore
/// d'une nuit calme.
pub(crate) const THRESHOLD_DB: f32 = 30.0;
/// Une cible cachée moins longtemps que cela n'est pas « perdue » (s).
const GRACE: f32 = 0.5;
/// Un bruit de la même origine n'est annoncé de nouveau qu'après ce silence (s).
const HEAR_AGAIN: f32 = 2.0;
/// Un endroit est fouillé quand on en est à moins de cette distance (m).
const REACHED: f32 = 1.3;
/// Temps passé à regarder autour de soi à chaque endroit (s).
const LOOK_AROUND: f32 = 1.5;
/// Hauteur d'un personnage sans collider (m) : yeux à 1,6 m.
const DEFAULT_HEIGHT: f32 = 1.75;

/// Marque : système déjà ajouté.
#[derive(Resource)]
struct SensesInstalled;

/// Niveau (dB) à partir duquel ce PNJ entend un bruit.
#[must_use]
pub fn senses_threshold(senses: &Senses) -> f32 {
    THRESHOLD_DB - senses.hearing.acuity
}

/// Mesures du dernier tick.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize)]
pub struct SensesStats {
    /// PNJ qui ont des sens.
    pub perceivers: usize,
    /// Entités guettées.
    pub targets: usize,
    /// Regards lancés (trois rayons chacun).
    pub looks: usize,
    /// Bruits du tick.
    pub noises: usize,
    /// Trajets de sons calculés.
    pub sounds: usize,
    /// Noms de composants de `detects` inconnus du moteur.
    pub unknown_detects: Vec<String>,
}

/// Corps vu par les sens : où sont ses pieds, ses yeux, ce qu'il regarde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Entité ECS.
    pub entity: Entity,
    /// Point le plus bas (3D), centre (2D).
    pub feet: Vec3,
    /// Hauteur (3D), diamètre (2D).
    pub height: f32,
    /// Direction du regard ; zéro : partout.
    pub facing: Vec3,
    /// Monde 2D.
    pub flat: bool,
}

impl Body {
    /// Corps de `entity`, ou `None` si elle n'a pas de position.
    #[must_use]
    pub fn of(world: &World, entity: Entity) -> Option<Self> {
        let remembered = world.get::<Perception>(entity).map(|p| p.facing);
        if let Some(t) = world.get::<Transform3d>(entity) {
            let scale = t.scale.abs();
            let half = world.get::<Collider3d>(entity).map(|c| match &c.shape {
                ColliderShape3d::Box { half_extents } => half_extents.y * scale.y,
                ColliderShape3d::Sphere { radius } => radius * scale.max_element(),
                ColliderShape3d::Capsule {
                    half_height,
                    radius,
                } => half_height * scale.y + radius * scale.x.max(scale.z),
                other => other.half_size().y * scale.y,
            });
            // Un agent de navigation est posé sur le sol ; un collider est centré.
            let on_ground = half.is_none() || world.get::<NavAgent>(entity).is_some();
            let mut feet = t.translation;
            if !on_ground {
                feet.y -= half.unwrap_or(0.0);
            }
            return Some(Self {
                entity,
                feet,
                height: half.map_or(DEFAULT_HEIGHT * scale.y, |h| 2.0 * h),
                facing: remembered
                    .filter(|f| *f != Vec3::ZERO)
                    .unwrap_or_else(|| t.forward()),
                flat: false,
            });
        }
        let t = world.get::<Transform>(entity)?;
        let height = world
            .get::<Collider>(entity)
            .map_or(0.8, |c| c.shape.half_size().min_element() * 2.0);
        Some(Self {
            entity,
            feet: t.translation.extend(0.0),
            height: height * t.scale.abs().min_element(),
            facing: remembered.unwrap_or_default(),
            flat: true,
        })
    }

    /// Position des yeux (et des oreilles).
    #[must_use]
    pub fn eye(&self, eye_height: Option<f32>) -> Vec3 {
        if self.flat {
            self.feet
        } else {
            self.feet + Vec3::Y * eye_height.unwrap_or(self.height * 0.92)
        }
    }

    /// Trois points à viser : pieds, milieu, tête (en 2D : bord, centre, autre bord).
    #[must_use]
    pub fn points(&self, eye: Vec3) -> [Vec3; 3] {
        if self.flat {
            let s = side(eye, self.feet) * (self.height * 0.45);
            [self.feet - s, self.feet, self.feet + s]
        } else {
            [0.1, 0.5, 0.92].map(|h| self.feet + Vec3::Y * (self.height * h))
        }
    }
}

/// Entité guettée.
#[derive(Clone, Copy)]
struct Target {
    id: EntityId,
    body: Body,
}

/// Enregistre les composants des sens (scènes, MCP, Luau).
///
/// # Errors
/// Nom déjà pris.
pub fn register_senses_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("Senses") {
        registry.register::<Senses>("Senses")?;
    }
    if !registry.contains("Perception") {
        registry.register::<Perception>("Perception")?;
        registry.link_entities("Perception", |v, map| {
            for p in se_ecs::each(v.get_mut("percepts")) {
                se_ecs::link_id(p.get_mut("entity"), map);
            }
        });
    }
    if !registry.contains("NoiseMaker") {
        registry.register::<NoiseMaker>("NoiseMaker")?;
    }
    if !registry.contains("SeeThrough") {
        registry.register::<SeeThrough>("SeeThrough")?;
    }
    Ok(())
}

/// Installe les sens : composants, système à pas fixe, partie rejouable. Sans effet
/// la seconde fois.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install(engine: &mut Engine) -> Result<(), EcsError> {
    register_senses_components(&mut engine.registry)?;
    if engine.world.contains_resource::<SensesInstalled>() {
        return Ok(());
    }
    engine.world.insert_resource(SensesInstalled);
    // Phase 130 : objets qui se cognent, frottent ou marchent.
    se_audio::contact::install_world_sounds(engine)?;
    engine.world.init_resource::<Noises>();
    engine.world.init_resource::<SensesStats>();
    let mut hooks = engine
        .world
        .get_resource_or_insert_with(SessionHooks::default);
    hooks.channel(
        "noises",
        |world| {
            let (total, pending) = world.get_resource::<Noises>()?.pending();
            // Le total distingue deux ticks de suite avec le même bruit.
            (!pending.is_empty()).then(|| serde_json::json!({ "n": total, "noises": pending }))
        },
        |world, value| {
            let noises: Vec<Noise> = match value.get("noises") {
                Some(list) => serde_json::from_value(list.clone()).map_err(|e| e.to_string())?,
                None => Vec::new(),
            };
            world
                .get_resource_or_insert_with(Noises::default)
                .replace_pending(noises);
            Ok(())
        },
    );
    hooks.reset("noise tracks", |world, _| {
        world.insert_resource(Noises::default());
        let mut query = world.query_filtered::<Entity, bevy_ecs::query::With<NoiseTrack>>();
        let tracked: Vec<Entity> = query.iter(world).collect();
        for e in tracked {
            world.entity_mut(e).remove::<NoiseTrack>();
        }
    });
    // Les chocs du tick sont connus avant que les PNJ écoutent.
    engine.add_fixed_systems(
        (senses_step, crate::gaze::gaze_step)
            .chain()
            .after(se_audio::contact::collect_world_sounds),
    );
    Ok(())
}

/// Un pas des sens. À appeler à pas fixe ; [`install`] s'en charge.
pub fn senses_step(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    make_noises(world, dt);
    let noises = world.get_resource_or_insert_with(Noises::default).take();
    let noise_count = noises.len();
    let mut noises: Vec<(Noise, Option<Entity>)> = noises
        .into_iter()
        .filter(|n| !is_animated_step(n))
        .map(|n| {
            let source = n.source.and_then(|id| find_entity(world, id));
            (n, source)
        })
        .collect();
    let mut walls = world.remove_resource::<SoundWalls>().unwrap_or_default();
    let mut query = world.query::<(Entity, &EntityId, &Senses)>();
    // Rien n'est écrit avant la fin du pas : tout le monde lit le même monde.
    let view: &World = world;
    let mut perceivers: Vec<Perceiver<'_>> =
        query.iter(view).map(|(e, id, s)| (e, *id, s)).collect();
    let mut stats = SensesStats {
        perceivers: perceivers.len(),
        noises: noise_count,
        ..SensesStats::default()
    };
    if perceivers.is_empty() {
        world.insert_resource(walls);
        world.insert_resource(stats);
        return;
    }
    perceivers.sort_unstable_by_key(|p| p.1);
    // Un PNJ ne s'alarme pas des sons d'un autre : deux gardes se répondraient sans fin.
    noises.retain(|(n, source)| {
        n.kind != "sound" || source.is_none_or(|e| view.get::<Senses>(e).is_none())
    });
    let targets = targets(view, &perceivers, &mut stats);
    stats.targets = targets.values().map(Vec::len).sum();
    let heard = sounds(view, &mut walls.0, &perceivers, &noises, tick, &mut stats);
    // Chaque PNJ ne lit que le monde et n'écrit que son propre état : calculés sur plusieurs
    // cœurs, puis appliqués dans l'ordre des identifiants.
    let (targets, heard) = (&targets, &heard);
    let passed = se_core::par_map(&perceivers, 64, |i, (entity, id, senses)| {
        perceive(
            view,
            (*entity, *id, senses),
            targets
                .get(&senses.detects)
                .map_or(&[][..], |v| v.as_slice()),
            heard[i].clone(),
            (tick, dt),
        )
    });
    let mut signals = Vec::new();
    let mut written = Vec::new();
    for (step, (entity, ..)) in passed.into_iter().zip(&perceivers) {
        stats.looks += step.looks;
        signals.extend(step.signals);
        if let Some(p) = step.perception {
            written.push((*entity, p));
        }
    }
    world.insert_resource(walls);
    world.insert_batch(written);
    let mut journal = world.get_resource_or_insert_with(Signals::default);
    for signal in signals {
        journal.push(signal);
    }
    world.insert_resource(stats);
}

/// Un PNJ qui perçoit.
type Perceiver<'a> = (Entity, EntityId, &'a Senses);

/// Ce qui change pour un PNJ pendant un pas.
#[derive(Default)]
struct Passed {
    looks: usize,
    signals: Vec<Signal>,
    /// Nouvelle perception, si elle a changé.
    perception: Option<Perception>,
}

/// Un pas des sens d'un PNJ.
fn perceive(
    world: &World,
    (entity, id, senses): (Entity, EntityId, &Senses),
    targets: &[Target],
    mut heard: Vec<HeardNoise>,
    (tick, dt): (u64, f32),
) -> Passed {
    let mut out = Passed::default();
    let Some(mut body) = Body::of(world, entity) else {
        return out;
    };
    let before = world.get::<Perception>(entity);
    let mut perception = before.cloned().unwrap_or_default();
    let every = interval(senses.rate_hz, dt);
    let mut mind = Mind {
        world,
        id,
        senses,
        body: &mut body,
        p: &mut perception,
        targets,
        dt,
        signals: &mut out.signals,
    };
    mind.posture();
    mind.age();
    if (tick + id.0).is_multiple_of(every) {
        #[allow(clippy::cast_precision_loss)]
        let step = every as f32 * dt;
        out.looks = mind.see(step);
    }
    let refreshed = mind.listen(&mut heard) | mind.lose();
    mind.think(refreshed);
    if before != Some(&perception) {
        out.perception = Some(perception);
    }
    out
}

fn interval(rate_hz: f32, dt: f32) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let every = (1.0 / (rate_hz.max(0.05) * dt)).round() as u64;
    every.max(1)
}

/// Entités guettées, par liste de composants, triées par X.
fn targets(
    world: &World,
    perceivers: &[Perceiver<'_>],
    stats: &mut SensesStats,
) -> BTreeMap<Vec<String>, Vec<Target>> {
    let mut lists: BTreeMap<Vec<String>, Vec<Target>> = BTreeMap::new();
    for (_, _, senses) in perceivers {
        if !lists.contains_key(&senses.detects) {
            lists.insert(senses.detects.clone(), Vec::new());
        }
    }
    let empty = KnownComponents::default();
    let registry = &world.get_resource::<KnownComponents>().unwrap_or(&empty).0;
    for name in lists.keys().flatten() {
        if !registry.contains(name) && !stats.unknown_detects.contains(name) {
            stats.unknown_detects.push(name.clone());
        }
    }
    for (names, list) in &mut lists {
        // Toutes les entités d'un archétype portent les mêmes composants : une seule est testée.
        for archetype in world.archetypes().iter() {
            let entities = archetype.entities();
            let Some(first) = entities.first() else {
                continue;
            };
            if !names.iter().any(|n| registry.has(world, first.id(), n)) {
                continue;
            }
            list.extend(entities.iter().filter_map(|e| {
                let id = *world.get::<EntityId>(e.id())?;
                let body = Body::of(world, e.id())?;
                Some(Target { id, body })
            }));
        }
        list.sort_unstable_by(|a, b| {
            a.body
                .feet
                .x
                .total_cmp(&b.body.feet.x)
                .then(a.id.cmp(&b.id))
        });
    }
    lists
}

/// Bruit entendu : où il semble venir, et son niveau.
#[derive(Debug, Clone)]
struct HeardNoise {
    kind: String,
    source: Option<EntityId>,
    position: Vec3,
    level: f32,
}

/// Murs tels que l'ouïe les voit, gardés d'un tick à l'autre tant que rien ne bouge (cache).
#[derive(Resource, Default)]
struct SoundWalls(Acoustics);

/// Ce que chaque PNJ entend ce tick, dans l'ordre de `perceivers`.
fn sounds(
    world: &World,
    walls: &mut Acoustics,
    perceivers: &[Perceiver<'_>],
    noises: &[(Noise, Option<Entity>)],
    tick: u64,
    stats: &mut SensesStats,
) -> Vec<Vec<HeardNoise>> {
    let mut out: Vec<Vec<HeardNoise>> = vec![Vec::new(); perceivers.len()];
    if noises.is_empty() {
        return out;
    }
    // Oreilles triées par X : un bruit ne teste que celles à sa portée.
    let mut ears: Vec<(Vec3, usize, bool)> = perceivers
        .iter()
        .enumerate()
        .filter(|(_, (_, _, s))| s.hearing.enabled)
        .filter_map(|(i, (e, _, s))| {
            let body = Body::of(world, *e)?;
            Some((body.eye(s.sight.eye_height), i, body.flat))
        })
        .collect();
    if ears.is_empty() {
        return out;
    }
    ears.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.1.cmp(&b.1)));
    let finest = perceivers
        .iter()
        .map(|p| p.2.hearing.acuity)
        .fold(0.0, f32::max);
    let mut fresh = false;
    for (noise, source) in noises {
        let source = *source;
        let reach = audible_range(noise.loudness, THRESHOLD_DB - finest);
        let start = ears.partition_point(|e| e.0.x < noise.position.x - reach);
        for (ear, i, flat) in &ears[start..] {
            if ear.x > noise.position.x + reach {
                break;
            }
            let (listener, id, senses) = &perceivers[*i];
            let floor = senses_threshold(senses);
            let range = audible_range(noise.loudness, floor);
            if *flat != noise.flat || ear.distance_squared(noise.position) > range * range {
                continue;
            }
            if source.is_some_and(|s| root_of(world, s) == root_of(world, *listener)) {
                continue;
            }
            if !fresh {
                // Les réglages douteux sont déjà signalés par la console audio.
                let _ = refresh_acoustics(world, walls);
                fresh = true;
            }
            stats.sounds += 1;
            let h = hear(world, walls, *listener, *ear, noise, source, floor);
            if h.level >= floor {
                out[*i].push(HeardNoise {
                    kind: noise.kind.clone(),
                    source: noise.source,
                    position: noise.position + blur(id.0, tick, h.distance, noise.flat),
                    level: h.level,
                });
            }
        }
    }
    out
}

/// Une oreille ne donne pas une position exacte : erreur de 10 % de la distance, dans une
/// direction qui dépend du PNJ et du moment.
fn blur(id: u64, tick: u64, distance: f32, flat: bool) -> Vec3 {
    let mut h =
        id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (tick / 20).wrapping_mul(0xD1B5_4A32_D192_ED03);
    h ^= h >> 31;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    #[allow(clippy::cast_precision_loss)]
    let angle = (h >> 48) as f32 / 65_536.0 * std::f32::consts::TAU;
    let d = Vec2::from_angle(angle) * (distance * 0.1).min(5.0);
    if flat {
        d.extend(0.0)
    } else {
        Vec3::new(d.x, 0.0, d.y)
    }
}

fn flat_distance(a: Vec3, b: Vec3, flat: bool) -> f32 {
    let d = a - b;
    if flat {
        d.truncate().length()
    } else if d.y.abs() > 2.5 {
        // Un autre étage.
        d.length()
    } else {
        Vec2::new(d.x, d.z).length()
    }
}

/// Un PNJ pendant son pas.
struct Mind<'a> {
    world: &'a World,
    id: EntityId,
    senses: &'a Senses,
    body: &'a mut Body,
    p: &'a mut Perception,
    targets: &'a [Target],
    dt: f32,
    signals: &'a mut Vec<Signal>,
}

impl Mind<'_> {
    fn signal(&mut self, event: SenseEvent, other: Option<EntityId>, kind: &str, position: Vec3) {
        self.signals.push(Signal::Sense {
            entity: self.id,
            event,
            other,
            kind: kind.to_owned(),
            position: position.to_array(),
        });
    }

    /// Poste, ronde et direction du regard.
    fn posture(&mut self) {
        let here = self.body.feet;
        self.p.home.get_or_insert(here);
        let moved = here - self.p.last_position.unwrap_or(here);
        let still = moved.length() < 0.1 * self.dt;
        if self.body.flat {
            if !still {
                self.p.facing = moved.normalize_or_zero();
            }
        } else if let Some(t) = self.world.get::<Transform3d>(self.body.entity) {
            self.p.facing = t.forward();
            if still && self.p.search.is_some() {
                // Sur place, il tourne la tête à droite et à gauche.
                let swing = (self.p.patience * 2.0).sin() * 70.0_f32.to_radians();
                self.p.facing = Quat::from_rotation_y(swing) * self.p.facing;
            }
        }
        self.body.facing = self.p.facing;
        if self.p.search.is_some() {
            // Immobile sans raison : inutile d'attendre qu'il arrive.
            self.p.travel_left -= if still { 4.0 * self.dt } else { self.dt };
        }
        self.p.last_position = Some(here);
        let n = self.senses.patrol.len();
        if n > 0 && self.p.mood == Mood::Calm {
            let i = self.p.patrol as usize % n;
            if flat_distance(here, self.senses.patrol[i], self.body.flat) < REACHED {
                #[allow(clippy::cast_possible_truncation)]
                let next = ((i + 1) % n) as u32;
                self.p.patrol = next;
            }
        }
    }

    fn age(&mut self) {
        for q in &mut self.p.percepts {
            q.age += self.dt;
        }
    }

    /// Regarde chaque cible à portée ; renvoie le nombre de regards.
    fn see(&mut self, step: f32) -> usize {
        let sight = &self.senses.sight;
        let targets = self.targets;
        let eye = self.body.eye(sight.eye_height);
        let start = targets.partition_point(|t| t.body.feet.x < eye.x - sight.range);
        let mut looks = 0;
        let mut spotted = Vec::new();
        for target in &targets[start..] {
            if target.body.feet.x > eye.x + sight.range {
                break;
            }
            if target.id == self.id || target.body.flat != self.body.flat {
                continue;
            }
            looks += 1;
            let l = look(self.world, sight, self.body, &target.body);
            let known = self
                .p
                .percepts
                .iter_mut()
                .find(|q| q.entity == Some(target.id));
            if l.visible <= 0.0 {
                if let Some(q) = known.filter(|q| !q.visible) {
                    q.notice = (q.notice - 0.5 * step).max(0.0);
                }
                continue;
            }
            // De près deux fois plus vite, au bout de la portée deux fois moins ; un PNJ sur
            // ses gardes est plus rapide encore.
            let near = 2.0_f32.powf(1.0 - 2.0 * l.distance / sight.range.max(0.1));
            let wary = if known.as_ref().is_some_and(|q| q.seen) {
                4.0
            } else if self.p.mood == Mood::Calm {
                1.0
            } else {
                2.0
            };
            let gain = l.visible * near * wary * step / sight.notice_seconds.max(1e-3);
            let q = match known {
                Some(q) => q,
                None => {
                    self.p.percepts.push(Percept {
                        entity: Some(target.id),
                        age: f32::MAX,
                        ..Percept::default()
                    });
                    let last = self.p.percepts.len() - 1;
                    &mut self.p.percepts[last]
                }
            };
            q.notice = (q.notice + gain).min(1.0);
            if q.notice < 1.0 {
                continue;
            }
            if q.visible {
                // Entre deux regards : vitesse mesurée, lissée.
                let v = (target.body.feet - q.position) / q.age.max(self.dt);
                q.velocity = q.velocity.lerp(v.clamp_length_max(15.0), 0.5);
            } else {
                q.velocity = Vec3::ZERO;
                spotted.push((target.id, target.body.feet));
            }
            q.by = PerceivedBy::Sight;
            q.kind.clear();
            q.position = target.body.feet;
            q.age = 0.0;
            q.visible = true;
            q.seen = true;
        }
        for (id, position) in spotted {
            self.signal(SenseEvent::See, Some(id), "", position);
        }
        looks
    }

    /// Retient les bruits entendus. `true` si l'un d'eux relance la recherche.
    fn listen(&mut self, heard: &mut [HeardNoise]) -> bool {
        // Le plus fort en dernier : c'est lui qui compte.
        heard.sort_by(|a, b| a.level.total_cmp(&b.level));
        let mut fresh = false;
        for h in heard {
            let known = self.p.percepts.iter_mut().find(|q| match h.source {
                Some(id) => q.entity == Some(id),
                None => {
                    q.entity.is_none() && q.kind == h.kind && q.position.distance(h.position) < 5.0
                }
            });
            if known.as_ref().is_some_and(|q| q.visible) {
                continue;
            }
            let silent = known.as_ref().is_none_or(|q| q.age > HEAR_AGAIN);
            let q = match known {
                Some(q) => q,
                None => {
                    self.p.percepts.push(Percept {
                        entity: h.source,
                        ..Percept::default()
                    });
                    let last = self.p.percepts.len() - 1;
                    &mut self.p.percepts[last]
                }
            };
            q.by = PerceivedBy::Hearing;
            q.kind.clone_from(&h.kind);
            q.position = h.position;
            q.velocity = Vec3::ZERO;
            q.age = 0.0;
            fresh = true;
            if silent {
                self.signal(SenseEvent::Hear, h.source, &h.kind, h.position);
            }
        }
        fresh
    }

    /// Cibles qui viennent de disparaître. `true` s'il y en a.
    fn lose(&mut self) -> bool {
        let limit = GRACE.max(1.5 / self.senses.rate_hz.max(0.05));
        let mut lost = Vec::new();
        for q in &mut self.p.percepts {
            if q.visible && q.age > limit {
                q.visible = false;
                q.notice = 0.0;
                lost.push((q.entity, q.position));
            }
        }
        for (id, position) in &lost {
            self.signal(SenseEvent::Lose, *id, "", *position);
        }
        !lost.is_empty()
    }

    /// Trie les souvenirs, choisit l'état d'esprit et l'endroit à fouiller.
    fn think(&mut self, refreshed: bool) {
        let memory = self.senses.memory_seconds.max(0.0);
        self.p.percepts.retain(|q| {
            let known = q.seen || q.by == PerceivedBy::Hearing;
            q.visible
                || if known {
                    q.age <= memory.mul_add(4.0, 60.0)
                } else {
                    q.notice > 0.0
                }
        });
        self.p.percepts.sort_by(|a, b| {
            let rank = |q: &Percept| {
                let known = q.seen || q.by == PerceivedBy::Hearing;
                (
                    u8::from(q.visible) * 2 + u8::from(known),
                    q.visible && q.seen,
                )
            };
            // Entre deux cibles visibles, garder l'ordre : pas d'hésitation à chaque regard.
            rank(b).cmp(&rank(a)).then_with(|| {
                if a.visible && b.visible {
                    std::cmp::Ordering::Equal
                } else {
                    a.age.total_cmp(&b.age)
                }
            })
        });
        self.p.percepts.truncate(MAX_PERCEPTS);
        let Some(focus) = self.p.focus().cloned() else {
            self.calm();
            return;
        };
        if focus.visible {
            self.p.mood = Mood::Alert;
            self.p.certainty = 1.0;
            self.p.search = None;
            self.p.searched.clear();
            self.p.patience = 0.0;
            return;
        }
        self.p.mood = if focus.seen {
            Mood::Searching
        } else {
            Mood::Curious
        };
        if refreshed || self.p.search.is_none() {
            // Une cible qui fuit : viser où elle sera dans une seconde, sans traverser de mur.
            let mut aim = focus.position;
            if focus.by == PerceivedBy::Sight && focus.velocity.length() > 0.3 {
                let ahead = focus.position + focus.velocity;
                let lift = if self.body.flat {
                    Vec3::ZERO
                } else {
                    Vec3::Y * 0.5
                };
                let mut roots = [root_of(self.world, self.body.entity); 2];
                if let Some(e) = focus.entity.and_then(|id| self.entity(id)) {
                    roots[1] = root_of(self.world, e);
                }
                if first_obstacle(self.world, aim + lift, ahead + lift, self.body.flat, roots)
                    .is_none()
                {
                    aim = ahead;
                }
            }
            self.p.searched.clear();
            self.p.patience = 0.0;
            self.go_look(aim);
        } else if let Some(goal) = self.p.search {
            let there = flat_distance(self.body.feet, goal, self.body.flat) < REACHED;
            if there || self.p.travel_left <= 0.0 || !self.p.searched.is_empty() {
                self.p.patience += self.dt;
            }
            if there {
                // Sur place : le temps d'un coup d'œil.
                self.p.travel_left = self.p.travel_left.min(LOOK_AROUND);
            }
            if self.p.travel_left <= 0.0 {
                self.p.searched.push(goal);
                match self.next_place(&focus) {
                    Some(next) => self.go_look(next),
                    None => self.p.travel_left = LOOK_AROUND,
                }
            }
        }
        let doubt = if focus.seen { 0.9 } else { 0.6 };
        self.p.certainty = doubt * (1.0 - self.p.patience / memory.max(1e-3)).clamp(0.0, 1.0);
        if self.p.patience >= memory {
            self.p.percepts.clear();
            self.calm();
            self.signal(SenseEvent::GiveUp, focus.entity, "", focus.position);
        }
    }

    fn entity(&self, id: EntityId) -> Option<Entity> {
        self.targets
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.body.entity)
    }

    fn calm(&mut self) {
        self.p.mood = Mood::Calm;
        self.p.certainty = 0.0;
        self.p.search = None;
        self.p.searched.clear();
        self.p.patience = 0.0;
        self.p.travel_left = 0.0;
    }

    fn go_look(&mut self, place: Vec3) {
        let distance = flat_distance(self.body.feet, place, self.body.flat);
        self.p.search = Some(place);
        // Le temps d'y marcher sans se presser, avec un détour.
        self.p.travel_left = 3.0 + distance * 1.5;
    }

    /// Prochain endroit : autour de la dernière position connue, plutôt du côté de la fuite,
    /// plutôt hors de vue, jamais deux fois le même.
    fn next_place(&self, focus: &Percept) -> Option<Vec3> {
        let flat = self.body.flat;
        let flee = focus.velocity.normalize_or_zero();
        let eye = self.body.eye(self.senses.sight.eye_height);
        let own = [root_of(self.world, self.body.entity); 2];
        let nav = self
            .world
            .get_resource::<NavWorld>()
            .filter(|_| !flat && self.world.get::<NavAgent>(self.body.entity).is_some());
        let mut options: Vec<(f32, Vec3)> = Vec::new();
        for (ring, radius) in [4.0_f32, 8.0].into_iter().enumerate() {
            for k in 0..8_u8 {
                let a = (f32::from(k) + if ring == 0 { 0.0 } else { 0.5 })
                    * std::f32::consts::FRAC_PI_4;
                let d = Vec2::from_angle(a);
                let d = if flat {
                    d.extend(0.0)
                } else {
                    Vec3::new(d.x, 0.0, d.y)
                };
                let mut p = focus.position + d * radius;
                if let Some(nav) = nav {
                    let Some(q) = nav.mesh.nearest_walkable(Vec2::new(p.x, p.z), 1.0) else {
                        continue;
                    };
                    p = Vec3::new(q.x, p.y, q.y);
                }
                if self
                    .p
                    .searched
                    .iter()
                    .any(|s| flat_distance(*s, p, flat) < 2.5)
                {
                    continue;
                }
                let lift = if flat { Vec3::ZERO } else { Vec3::Y };
                let hidden = first_obstacle(self.world, eye, p + lift, flat, own).is_some();
                let score = d.dot(flee) * 2.0 + f32::from(u8::from(hidden)) - radius * 0.1;
                options.push((score, p));
            }
        }
        // Tri stable : à égalité, l'ordre du cercle.
        options.sort_by(|a, b| b.0.total_cmp(&a.0));
        options.into_iter().map(|(_, p)| p).find(|p| match nav {
            Some(nav) => nav
                .mesh
                .find_path_3d(self.body.feet, *p, LinkMask::ALL)
                .is_ok_and(|r| r.cost < 40.0),
            // Sans navmesh, un endroit derrière un mur serait inaccessible en ligne droite.
            None => first_obstacle(self.world, eye, *p, flat, own).is_none(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hearing_error_grows_with_distance_and_is_repeatable() {
        assert_eq!(blur(3, 10, 20.0, false), blur(3, 10, 20.0, false));
        assert!((blur(3, 10, 20.0, false).length() - 2.0).abs() < 1e-4);
        assert!(blur(3, 10, 500.0, true).length() <= 5.0 + 1e-4);
    }

    #[test]
    fn rate_gives_a_whole_number_of_ticks() {
        assert_eq!(interval(5.0, 0.05), 4);
        assert_eq!(interval(100.0, 0.05), 1);
    }
}
