//! Installation dans le moteur et pas fixe de l'animation avancée.
//!
//! [`anim_step`] (système exclusif, un tick) :
//! 1. relit les graphes modifiés sur le disque ;
//! 2. côté autorité (serveur, jeu local) : place et avance les interactions à deux ;
//! 3. avance les graphes d'animation et les émotes (émote retirée à la fin du clip) ;
//! 4. dépose les événements des clips et applique leur déplacement ([`crate::action`],
//!    phase 125) ;
//! 5. met à jour l'IK des pieds (verrous, bassin), le ragdoll et le ragdoll actif (autorité
//!    seulement : il déplace le personnage quand il se relève) d'après la pose du tick.
//!
//! Entités traitées dans l'ordre des [`EntityId`] (puis des `Entity`) : déterministe.

use std::sync::Arc;

use web_time::Instant;

use glam::{DVec3, Mat4};
use se_command::{EntityId, Noise, Noises, Signal, Signals};
use se_core::{Engine, FixedStep, SimLod, SimLodStats, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With, Without};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{
    Animator, ComponentRegistry, EcsError, Gesture, Model3d, MoveLock, Sitting, Thrown, Transform3d,
};
use se_physics::{Physics3d, Physics3dConfig, add_physics3d_systems, ground_height_3d};

use crate::action::{self, AnimEvent, AnimEvents, Place, RootMotionRule, Span};
use crate::active_ragdoll::{self, ActiveRagdoll, RagdollSims};
use crate::allure::{self, Allure, AllureRoots, MotionDbCache, RootState, StepContext};
use crate::assets::AnimAssets;
use crate::clip_store::next_clip_frame;
use crate::emote::{Emote, EmoteClock};
use crate::eval::{base_pose, strides};
use crate::flesh::gauge::Measured;
use crate::flesh::{BodyGauges, BodyStudy, Flesh};
use crate::foot_ik::{
    self, FlatGround, FootIk, GroundFrom, GroundProvider, GroundQuery, WorldGround,
};
use crate::gale;
use crate::gesture::{GestureState, apply_gesture, off_its_feet, step_gestures};
use crate::graph::AnimGraph;
use crate::interaction::{Interaction, step_interactions, sync_interaction_clock};
use crate::ragdoll::{self, Ragdoll};
use crate::sitting::apply_sitting;
use crate::skeleton::AnimationClip;
use crate::stride::{GaitCache, Stride, StrideState, step_strides};

/// Réglages de l'animation (ressource ECS).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimSettings {
    /// `true` sur la machine qui décide (serveur, jeu local) : place les interactions.
    /// `false` sur un client réseau (les interactions arrivent par la réplication).
    pub authority: bool,
}

impl Default for AnimSettings {
    fn default() -> Self {
        Self { authority: true }
    }
}

/// Enregistre les composants de l'animation avancée (scènes, MCP, réplication) :
/// `AnimGraph`, `Emote`, `FootIk`, `Ragdoll`, `Interaction`, `ActiveRagdoll`, `Allure`,
/// `Stride` et `GaitProbe` (phase 190), `CrowdGait`, `Stroll` (phase 81),
/// `BeastGait` (phase 199).
///
/// # Errors
/// [`EcsError::DuplicateName`] si déjà enregistrés.
pub fn register_anim_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<AnimGraph>("AnimGraph")?;
    registry.register::<Emote>("Emote")?;
    registry.register::<FootIk>("FootIk")?;
    registry.register::<Ragdoll>("Ragdoll")?;
    registry.register::<Interaction>("Interaction")?;
    registry.link_entities("Interaction", |v, map| {
        se_ecs::link_id_or_zero(v.get_mut("partner"), map);
    });
    registry.register::<ActiveRagdoll>("ActiveRagdoll")?;
    registry.register::<crate::flesh::Flesh>("Flesh")?;
    registry.register::<crate::flesh::BodyStudy>("BodyStudy")?;
    registry.register::<Allure>("Allure")?;
    registry.register::<Stride>("Stride")?;
    registry.register::<crate::beast::BeastGait>("BeastGait")?;
    registry.register::<crate::gait::GaitProbe>("GaitProbe")?;
    registry.register::<crate::cohue::CrowdGait>("CrowdGait")?;
    registry.register::<crate::cohue::Stroll>("Stroll")
}

/// Installe l'animation avancée : composants, cache [`AnimAssets`] (dossier `assets_root`,
/// gardé s'il existe déjà), réglages et système [`anim_step`] à pas fixe.
///
/// # Errors
/// Voir [`register_anim_components`].
pub fn install_anim(
    engine: &mut Engine,
    assets_root: impl Into<std::path::PathBuf>,
    authority: bool,
) -> Result<(), EcsError> {
    if !engine.registry.contains("AnimGraph") {
        register_anim_components(&mut engine.registry)?;
    }
    if !engine.world.contains_resource::<AnimAssets>() {
        engine.world.insert_resource(AnimAssets::new(assets_root));
    }
    engine.world.insert_resource(AnimSettings { authority });
    engine.world.init_resource::<GaitCache>();
    let mut hooks = engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default);
    hooks.reset("gestes", crate::body::reset_body);
    hooks.reset("postures", |world, _| {
        let mut query = world.query_filtered::<Entity, With<GestureState>>();
        let moving: Vec<Entity> = query.iter(world).collect();
        for e in moving {
            world.entity_mut(e).remove::<GestureState>();
        }
    });
    hooks.reset("foulées", |world, _| {
        let mut query = world.query_filtered::<Entity, With<StrideState>>();
        let walking: Vec<Entity> = query.iter(world).collect();
        for e in walking {
            world.entity_mut(e).remove::<StrideState>();
        }
    });
    // Un corps en pleine chute renaît de ses os, à l'enregistrement comme à la relecture.
    hooks.reset("ragdolls", |world, _| {
        let sims = world.remove_resource::<RagdollSims>().unwrap_or_default();
        if let Some(mut physics) = world.get_resource_mut::<Physics3d>() {
            for sim in sims.0.values() {
                sim.forget(&mut physics);
            }
        }
    });
    // Les corps des ragdolls actifs vivent dans le monde physique commun (phase 114).
    if authority && !engine.world.contains_resource::<Physics3d>() {
        add_physics3d_systems(engine, Physics3dConfig::default());
    }
    // Après la physique : un corps qui naît trouve le sol déjà en place.
    engine.add_fixed_systems(anim_step.after(se_physics::physics3d_step));
    engine.add_fixed_systems(crate::cohue::cohue_step);
    // Après le temps des `Animator` et tout ce qui change une pose.
    engine.add_fixed_systems(
        crate::body::tick_sockets
            .after(anim_step)
            .after(crate::cohue::cohue_step)
            .after(se_core::advance_animators),
    );
    Ok(())
}

type Animated = Or<(
    With<AnimGraph>,
    With<Emote>,
    With<FootIk>,
    With<Ragdoll>,
    With<Interaction>,
    With<ActiveRagdoll>,
    With<Allure>,
    With<Stride>,
)>;

/// Événements de clip qui posent un pied au sol.
const STEP_EVENTS: [&str; 3] = ["pas", "step", "footstep"];

/// Poses calculées par morceau de travail : en dessous, un seul cœur va plus vite.
const POSES_PER_JOB: usize = 8;

/// Entités animées (avec `Model3d`), dans l'ordre des `EntityId`.
fn animated_entities(world: &mut World) -> Vec<Entity> {
    let mut query =
        world.query_filtered::<(Entity, Option<&EntityId>), (With<Model3d>, Animated)>();
    let mut out: Vec<(u64, Entity)> = query
        .iter(world)
        .map(|(e, id)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    out.sort();
    out.into_iter().map(|(_, e)| e).collect()
}

/// Point proche de `entity`, et sa matrice mesurée depuis lui.
pub(crate) fn frame_of(world: &World, entity: Entity) -> (DVec3, Mat4) {
    world
        .get::<Transform3d>(entity)
        .map_or((DVec3::ZERO, Mat4::IDENTITY), |t| {
            let origin = se_ecs::local_origin(t.position());
            (origin, t.seen_from(origin).matrix())
        })
}

/// Un tick d'animation (système exclusif). Sans [`AnimAssets`] : ne fait rien.
pub fn anim_step(world: &mut World) {
    let Some(dt) = world.get_resource::<FixedStep>().map(|s| s.0) else {
        return;
    };
    let start = Instant::now();
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let authority = world
        .get_resource::<AnimSettings>()
        .is_none_or(|s| s.authority);
    if authority && dt > 0.0 && world.contains_resource::<AnimAssets>() {
        step_interactions(world, tick, 1.0 / dt);
        step_allure(world, tick, dt);
    }
    if authority {
        throw_bodies(world);
    }
    // État à la fin de ce tick = tick réseau `tick + 1` (celui des instantanés).
    #[allow(clippy::cast_precision_loss)]
    step_world(world, dt, authority, Some((tick + 1) as f64));
    let slowed = world
        .get_resource::<SimLodStats>()
        .map_or(0, |s| s.entities - s.by_period[0]);
    let eased = (slowed > 0)
        .then(|| format!("objets loin des joueurs, animés moins souvent ou figés : {slowed}"));
    se_detail::announce(world, "animation", "animation", start.elapsed(), eased);
}

/// Un corps lancé par un choc ([`Thrown`]) tombe par la physique : il reçoit un ragdoll actif
/// s'il n'en a pas, et son joueur ne marche plus tant qu'il n'est pas relevé.
fn throw_bodies(world: &mut World) {
    let mut fallen = world.query::<(Entity, &MoveLock, Option<&ActiveRagdoll>)>();
    let up: Vec<Entity> = fallen
        .iter(world)
        .filter(|(_, lock, rag)| {
            lock.by == FALL_LOCK && rag.is_none_or(|r| r.state == crate::RagdollState::Standing)
        })
        .map(|(e, ..)| e)
        .collect();
    for e in up {
        world.entity_mut(e).remove::<MoveLock>();
    }
    let mut query = world.query::<(Entity, &Thrown, Option<&ActiveRagdoll>)>();
    let mut thrown: Vec<(Entity, ActiveRagdoll)> = query
        .iter(world)
        .map(|(e, thrown, rag)| {
            let mut rag = rag.cloned().unwrap_or_default();
            rag.push = thrown.0.to_array();
            rag.push_bone.clear();
            (e, rag)
        })
        .collect();
    thrown.sort_unstable_by_key(|(e, _)| *e);
    for (entity, rag) in thrown {
        let mut entity = world.entity_mut(entity);
        entity.remove::<Thrown>();
        if entity.contains::<Model3d>() {
            entity.insert(rag);
            if !entity.contains::<MoveLock>() {
                entity.insert(MoveLock {
                    by: FALL_LOCK.to_owned(),
                });
            }
        }
    }
}

/// Côté client réseau (monde miroir, sans pas fixe) : temps des interactions d'après le tick
/// serveur affiché (`server_tick`, le même pour tous les personnages à l'écran), puis graphes,
/// émotes, IK des pieds et ragdoll avancés de `dt` secondes. Rien n'est retiré (le serveur
/// décide) ; les champs locaux ne sont jamais répliqués.
pub fn advance_local(world: &mut World, dt: f32, server_tick: Option<f64>) {
    let start = Instant::now();
    if let Some(tick) = server_tick {
        sync_interaction_clock(world, tick);
        sync_allure_clock(world, tick);
        show_running_emotes(world, tick);
    }
    if dt > 0.0 {
        step_world(world, dt, false, server_tick);
        se_detail::announce(world, "animation", "animation", start.elapsed(), None);
    }
}

/// Côté client : tick affiché d'Allure = tick serveur affiché (le même pour tous les
/// personnages à l'écran, donc la même pose sur tous les clients).
pub fn sync_allure_clock(world: &mut World, server_tick: f64) {
    let mut query = world.query::<&mut Allure>();
    for mut a in query.iter_mut(world) {
        if a.display_tick != server_tick {
            a.display_tick = server_tick;
        }
    }
}

/// Côté client : prédiction d'Allure pour le joueur local (`entity`, déplacé par la règle
/// réseau prédite) : la recherche est rejouée sur les ticks prédits (`now_tick`) avec sa
/// position et son lacet prédits, sans attendre le serveur. Sans effet si l'entité n'a pas
/// d'[`Allure`] en déplacement externe (`drive_root = false`).
pub fn predict_local(
    world: &mut World,
    entity: Entity,
    translation: glam::Vec3,
    yaw_degrees: f32,
    now_tick: f64,
) {
    let Some(mut allure) = world
        .get::<Allure>(entity)
        .filter(|a| !a.drive_root)
        .cloned()
    else {
        return;
    };
    let Some(model) = world.get::<Model3d>(entity).map(|m| m.model.clone()) else {
        return;
    };
    if !world.contains_resource::<MotionDbCache>() {
        world.insert_resource(MotionDbCache::default());
    }
    let (Some(assets), Some(cache)) = (
        world.get_resource::<AnimAssets>(),
        world.get_resource::<MotionDbCache>(),
    ) else {
        return;
    };
    let Ok(db) = cache.get(assets, &model, &allure.clips) else {
        return;
    };
    allure::predict_allure(&mut allure, &db, translation, yaw_degrees, now_tick);
    if let Ok(mut e) = world.get_entity_mut(entity) {
        e.insert(allure);
    }
}

/// Motion matching (autorité) : recherche, rotation et déplacement par le pied d'appui des
/// entités [`Allure`], dans l'ordre des `EntityId`. Les erreurs (modèle, clips) sont
/// journalisées une fois par entité et l'entité garde sa pose.
fn step_allure(world: &mut World, tick: u64, dt: f32) {
    let mut query =
        world.query_filtered::<(Entity, Option<&EntityId>), (With<Allure>, With<Model3d>)>();
    let mut entities: Vec<(u64, Entity)> = query
        .iter(world)
        .map(|(e, id)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    if entities.is_empty() {
        return;
    }
    entities.sort();
    if !world.contains_resource::<MotionDbCache>() {
        world.insert_resource(MotionDbCache::default());
    }
    let mut roots = world.remove_resource::<AllureRoots>().unwrap_or_default();
    let mut kept = AllureRoots::default();
    let mut updates = Vec::new();
    if let (Some(assets), Some(cache)) = (
        world.get_resource::<AnimAssets>(),
        world.get_resource::<MotionDbCache>(),
    ) {
        for (_, e) in entities {
            let Ok(entity) = world.get_entity(e) else {
                continue;
            };
            let (Some(model), Some(allure)) = (entity.get::<Model3d>(), entity.get::<Allure>())
            else {
                continue;
            };
            let transform = entity.get::<Transform3d>().copied().unwrap_or_default();
            let db = match cache.get(assets, &model.model, &allure.clips) {
                Ok(db) => db,
                Err(err) => {
                    if allure.cost.is_finite() {
                        eprintln!("Allure : {err}");
                        let mut next = allure.clone();
                        next.cost = f32::INFINITY;
                        updates.push((e, next, None, None));
                    }
                    continue;
                }
            };
            let Ok(skeleton) = assets.skeleton(&model.model) else {
                continue;
            };
            let clips = |name: &str| assets.clip(&model.model, name).ok();
            // Un clip qui porte le déplacement (phase 125) conduit seul le personnage.
            let move_root = entity
                .get::<ActiveRagdoll>()
                .is_none_or(|r| !r.drives_pose())
                && !entity.contains::<MoveLock>();
            let origin = se_ecs::local_origin(transform.position());
            let place = (transform.position() - origin).as_vec3();
            let mut root = roots.0.remove(&e).unwrap_or(RootState {
                origin,
                contact: None,
                anchor: place,
                velocity: glam::Vec3::ZERO,
                simulated: glam::Vec3::ZERO,
                last: place,
            });
            root.measure_from(origin);
            let mut next = allure.clone();
            let shift = |locks: &mut [Option<[f32; 3]>; 2], by: DVec3| {
                for lock in locks.iter_mut().flatten() {
                    *lock = (glam::Vec3::from(*lock).as_dvec3() + by)
                        .as_vec3()
                        .to_array();
                }
            };
            shift(&mut next.locks, -origin);
            let ctx = StepContext {
                db: &db,
                skeleton: &skeleton,
                clips: &clips,
                tick,
                dt,
                translation: place,
                yaw_degrees: transform.rotation.y,
                move_root,
            };
            let out = allure::step(&mut next, &mut root, &ctx);
            shift(&mut next.locks, origin);
            kept.0.insert(e, root);
            let moved = out.translation.map(|p| origin + p.as_dvec3());
            updates.push((e, next, moved, out.yaw_degrees));
        }
    }
    world.insert_resource(kept);
    drop(roots);
    for (e, next, translation, yaw) in updates {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            if (translation.is_some() || yaw.is_some())
                && let Some(mut t) = entity.get_mut::<Transform3d>()
            {
                if let Some(p) = translation {
                    t.set_position(p);
                }
                if let Some(y) = yaw {
                    t.rotation.y = y;
                }
            }
            if entity.get::<Allure>() != Some(&next) {
                entity.insert(next);
            }
        }
    }
}

/// Sol du monde, sinon plan à la hauteur du personnage (scène sans `Collider3d` sous lui).
struct OrFlat<'a> {
    world: WorldGround<'a>,
    flat: FlatGround,
}

impl GroundQuery for OrFlat<'_> {
    fn ground_height(&self, x: f32, z: f32, from_y: f32) -> Option<f32> {
        self.world
            .ground_height(x, z, from_y)
            .or_else(|| self.flat.ground_height(x, z, from_y))
    }
}

/// Dernier état d'une émote affichée par un client (jamais répliqué).
#[derive(Component, Debug, Clone)]
struct EmoteView {
    emote: Emote,
    /// Instant du clip jusqu'où les événements ont été rendus.
    seen: f32,
}

/// Un client affiche un tick un peu passé : l'émote que le serveur vient de retirer (ou de
/// remplacer) reste à l'écran jusqu'à son vrai dernier instant.
fn show_running_emotes(world: &mut World, tick: f64) {
    let mut query = world.query::<(Entity, &EmoteView, Option<&Emote>)>();
    let mut show: Vec<(Entity, Option<Emote>)> = Vec::new();
    for (e, view, now) in query.iter(world) {
        let Some(clock) = view.emote.clock else {
            continue;
        };
        let same = now.is_some_and(|n| n.clock == view.emote.clock);
        if same {
            continue;
        }
        let waiting = now
            .and_then(|n| n.clock)
            .is_some_and(|c| c.time_at(tick) < c.time);
        let time = clock.time_at(tick);
        // Retirée longtemps avant sa fin : arrêtée par le serveur, elle disparaît.
        let ending = now.is_none()
            && world
                .get::<Model3d>(e)
                .zip(world.get_resource::<AnimAssets>())
                .and_then(|(m, a)| a.clip(&m.model, &view.emote.clip).ok())
                .is_some_and(|c| time < c.duration && c.duration - time < 0.5 * clock.speed);
        show.push((
            e,
            (waiting || ending).then(|| Emote {
                time,
                ..view.emote.clone()
            }),
        ));
    }
    for (e, emote) in show {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            match emote {
                Some(emote) => {
                    entity.insert(emote);
                }
                None => {
                    entity.remove::<EmoteView>();
                }
            }
        }
    }
}

/// Instant de l'`Animator` au tick précédent (local, reconstruit s'il manque).
#[derive(Component, Debug, Clone, PartialEq)]
struct AnimatorSeen {
    clip: String,
    time: f32,
}

/// Clip `.seclip` joué ce tick par une entité.
struct Acting {
    entity: Entity,
    name: String,
    clip: Arc<AnimationClip>,
    span: Span,
    moves: bool,
}

/// Ramène à leur premier tour les clips en boucle joués depuis des heures.
fn fold_animators(world: &mut World) {
    let mut query = world.query::<(Entity, &Animator, &Model3d)>();
    let Some(assets) = world.get_resource::<AnimAssets>() else {
        return;
    };
    let folded: Vec<(Entity, f32)> = query
        .iter(world)
        .filter(|(_, a, _)| a.looping && a.time.abs() > se_ecs::LONG_PLAY)
        .filter_map(|(entity, a, model)| {
            let clip = assets.clip(&model.model, &a.clip).ok()?;
            Some((entity, se_ecs::fold_loop(a.time, f64::from(clip.duration))?))
        })
        .collect();
    for (entity, time) in folded {
        if let Some(mut animator) = world.get_mut::<Animator>(entity) {
            animator.time = time;
        }
    }
}

/// Lectures des `Animator` dont le clip vient de l'éditeur.
fn acting_animators(world: &mut World, dt: f32, out: &mut Vec<Acting>) {
    let mut query = world.query_filtered::<(
        Entity,
        &Animator,
        &Model3d,
        Option<&AnimatorSeen>,
        Option<&SimLod>,
    ), (Without<AnimGraph>, Without<Allure>, Without<Interaction>)>();
    let mut seen: Vec<(Entity, AnimatorSeen)> = Vec::new();
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        for (entity, a, model, last, lod) in query.iter(world) {
            if !crate::is_authored_clip(&a.clip) {
                continue;
            }
            let Ok(clip) = assets.clip(&model.model, &a.clip) else {
                continue;
            };
            if clip.events.is_empty() && clip.root.is_none() {
                continue;
            }
            #[allow(clippy::cast_precision_loss)]
            let step = dt * a.speed * se_core::sim_ticks(lod) as f32;
            let from = match last {
                // Suite de la lecture ; un temps réécrit (script, éditeur) repart de lui.
                Some(l) if l.clip == a.clip && (l.time + step - a.time).abs() < 1e-3 => l.time,
                _ => (a.time - step).max(0.0),
            };
            out.push(Acting {
                entity,
                name: a.clip.clone(),
                clip,
                span: Span {
                    from,
                    to: a.time,
                    looping: a.looping,
                },
                moves: true,
            });
            seen.push((
                entity,
                AnimatorSeen {
                    clip: a.clip.clone(),
                    time: a.time,
                },
            ));
        }
    }
    for (e, s) in seen {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(s);
        }
    }
}

/// Dépose les événements et déplace les entités, dans l'ordre des `EntityId`.
fn act(world: &mut World, mut acting: Vec<Acting>, authority: bool, tick: u64) {
    if acting.is_empty() {
        return;
    }
    acting.sort_by_cached_key(|a| {
        (
            world.get::<EntityId>(a.entity).map_or(u64::MAX, |i| i.0),
            a.entity,
        )
    });
    let rule = world.get_resource::<RootMotionRule>().copied();
    let mut events = Vec::new();
    for a in acting {
        // Un personnage qui tombe n'agit plus.
        if world
            .get::<ActiveRagdoll>(a.entity)
            .is_some_and(ActiveRagdoll::drives_pose)
            || world.get::<Ragdoll>(a.entity).is_some_and(|r| r.active)
        {
            continue;
        }
        let Some(transform) = world.get::<Transform3d>(a.entity).copied() else {
            continue;
        };
        let origin = se_ecs::local_origin(transform.position());
        let at = Place {
            position: (transform.position() - origin).as_vec3(),
            yaw: transform.rotation.y,
        };
        let (mut next, mut reached) = action::advance(&a.clip, a.span, at, a.moves && authority);
        if next != at {
            if let Some(RootMotionRule(rule)) = rule {
                let far = origin.as_vec3();
                let from = at.position + far;
                next.position = rule(world, a.entity, from, next.position + far) - far;
                for (_, place) in &mut reached {
                    place.position = rule(world, a.entity, from, place.position + far) - far;
                }
            }
            if let Some(mut t) = world.get_mut::<Transform3d>(a.entity) {
                t.set_position(origin + next.position.as_dvec3());
                t.rotation.y = next.yaw;
            }
        }
        if reached.is_empty() {
            continue;
        }
        let Some(entity) = se_ecs::ensure_id(world, a.entity) else {
            continue;
        };
        events.extend(reached.into_iter().map(|(e, place)| AnimEvent {
            tick,
            entity,
            event: e.name,
            clip: a.name.clone(),
            time: e.t,
            position: place.position.to_array(),
            yaw: place.yaw,
            data: e.data,
        }));
    }
    if !events.is_empty() {
        // Phase 138 : un pied qui se pose s'entend. Le niveau dépend de la vitesse et du
        // personnage : `se_senses` le calcule (niveau 0 : à calculer).
        if authority && let Some(mut noises) = world.get_resource_mut::<Noises>() {
            for e in events
                .iter()
                .filter(|e| STEP_EVENTS.contains(&e.event.as_str()))
            {
                noises.push(Noise {
                    position: e.position.into(),
                    loudness: 0.0,
                    kind: "step".to_owned(),
                    source: Some(e.entity),
                    flat: false,
                });
            }
        }
        // Scripts : `on_anim_event`, au tick suivant.
        if authority && let Some(mut signals) = world.get_resource_mut::<Signals>() {
            for e in &events {
                signals.push(Signal::Anim {
                    entity: e.entity,
                    name: e.event.clone(),
                    clip: e.clip.clone(),
                    data: e.data.clone(),
                });
            }
        }
        let mut log = world.get_resource_or_insert_with(AnimEvents::default);
        for e in events {
            log.push(e);
        }
    }
}

/// Verrou de marche des émotes qui déplacent leur personnage (autorité).
fn lock_movement(world: &mut World, driven: &[Entity]) {
    let mut query = world.query::<(Entity, &MoveLock)>();
    let free: Vec<Entity> = query
        .iter(world)
        .filter(|(e, l)| l.by == EMOTE_LOCK && !driven.contains(e))
        .map(|(e, _)| e)
        .collect();
    for e in free {
        world.entity_mut(e).remove::<MoveLock>();
    }
    for e in driven {
        if let Ok(mut entity) = world.get_entity_mut(*e)
            && !entity.contains::<MoveLock>()
        {
            entity.insert(MoveLock {
                by: EMOTE_LOCK.to_owned(),
            });
        }
    }
}

const EMOTE_LOCK: &str = "emote";
const FALL_LOCK: &str = "chute";

/// Avance le temps d'une émote et ancre son horloge (autorité). Renvoie l'instant précédent.
fn advance_emote(emote: &mut Emote, dt: f32, authority: bool, tick: Option<f64>) -> f32 {
    let before = emote.time;
    let Some(tick) = tick else {
        emote.time += dt * emote.speed;
        return before;
    };
    if authority {
        let start = tick - 1.0;
        let keep = emote
            .clock
            .is_some_and(|c| c.speed == emote.speed && (c.time_at(start) - before).abs() < 1e-3);
        if !keep {
            // Départ, changement de vitesse ou temps réécrit : nouvelle ancre.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let tick = start.max(0.0) as u64;
            emote.clock = Some(EmoteClock {
                tick,
                time: before,
                speed: emote.speed,
                rate: 1.0 / dt,
            });
        }
    }
    emote.time = emote
        .clock
        .map_or(before + dt * emote.speed, |c| c.time_at(tick));
    before
}

fn step_world(world: &mut World, dt: f32, authority: bool, tick: Option<f64>) {
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        assets.refresh();
        next_clip_frame();
    } else {
        return;
    }
    let entities = animated_entities(world);

    // 1. Graphes et émotes.
    let mut graphs: Vec<(Entity, AnimGraph)> = Vec::new();
    let mut emotes: Vec<(Entity, Option<Emote>)> = Vec::new();
    let mut views: Vec<(Entity, EmoteView)> = Vec::new();
    let mut acting: Vec<Acting> = Vec::new();
    let mut driven: Vec<Entity> = Vec::new();
    fold_animators(world);
    acting_animators(world, dt, &mut acting);
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        for &e in &entities {
            let Some(model) = world.get::<Model3d>(e).map(|m| m.model.clone()) else {
                continue;
            };
            let clips = |name: &str| assets.clip(&model, name).ok();
            if let Some(graph) = world.get::<AnimGraph>(e)
                && let Ok(asset) = assets.graph(&graph.graph)
            {
                let mut next = graph.clone();
                next.advance(&asset, dt, &clips);
                if let Some((name, to, looping)) = next.dominant(&asset, &clips)
                    && let Some(clip) = clips(name)
                {
                    // Même état : suite de la lecture ; sinon le clip vient de commencer.
                    let before = AnimGraph::folded(graph.phase);
                    let from = if next.state == graph.state && next.phase >= before {
                        before * clip.duration
                    } else {
                        0.0
                    };
                    acting.push(Acting {
                        entity: e,
                        name: name.to_owned(),
                        clip,
                        span: Span { from, to, looping },
                        moves: true,
                    });
                }
                if next != *graph {
                    graphs.push((e, next));
                }
            }
            if let Some(emote) = world.get::<Emote>(e) {
                let mut next = emote.clone();
                let before = advance_emote(&mut next, dt, authority, tick);
                let clip = clips(&next.clip);
                let done = clip.as_ref().is_none_or(|c| next.time >= c.duration);
                if let Some(clip) = clip {
                    let moves = next.root_motion && clip.root.is_some();
                    let mut from = before;
                    if !authority {
                        let view = world.get::<EmoteView>(e);
                        from = match view.filter(|v| v.emote.clock == next.clock) {
                            Some(v) => v.seen,
                            None => action::skip_late(0.0, next.time),
                        };
                        views.push((
                            e,
                            EmoteView {
                                seen: from.max(next.time),
                                emote: next.clone(),
                            },
                        ));
                    }
                    if moves && !done {
                        driven.push(e);
                    }
                    acting.push(Acting {
                        entity: e,
                        name: next.clip.clone(),
                        clip,
                        span: Span {
                            from,
                            to: next.time,
                            looping: false,
                        },
                        moves,
                    });
                }
                // Client : l'émote reste jusqu'à ce que le serveur la retire (poids nul).
                emotes.push((e, (!done || !authority).then_some(next)));
            }
        }
    }
    for (e, g) in graphs {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(g);
        }
    }
    for (e, emote) in emotes {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            match emote {
                Some(x) => {
                    entity.insert(x);
                }
                None => {
                    entity.remove::<Emote>();
                }
            }
        }
    }

    // 2. Événements et déplacements portés par les clips (phase 125).
    for (e, view) in views {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(view);
        }
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    act(
        world,
        acting,
        authority,
        tick.unwrap_or(0.0).max(0.0) as u64,
    );
    if authority {
        lock_movement(world, &driven);
    }

    // 3. Ragdolls actifs : décidés par l'autorité seule, les clients affichent la réplique.
    if authority {
        step_active_ragdolls(world, &entities, dt);
    }

    // 4. IK des pieds et ragdoll, d'après la pose de ce tick. Le sol est celui du monde
    // physique commun, sauf fournisseur choisi par l'application.
    let provider = world.get_resource::<GroundProvider>().copied().or_else(|| {
        world
            .contains_resource::<Physics3d>()
            .then_some(GroundProvider(ground_height_3d))
    });
    step_strides(world, provider, dt);
    step_gestures(world, dt);
    let mut feet: Vec<(Entity, FootIk)> = Vec::new();
    let mut rags: Vec<(Entity, Ragdoll)> = Vec::new();
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        // Poses calculées sur tous les cœurs, puis appliquées dans l'ordre (phase 126).
        let shared: &World = world;
        let done = se_core::par_map(&entities, POSES_PER_JOB, |_, &e| {
            step_feet(shared, assets, provider, e, authority, dt)
        });
        for (&e, (foot, rag)) in entities.iter().zip(done) {
            feet.extend(foot.map(|f| (e, f)));
            rags.extend(rag.map(|r| (e, r)));
        }
    }
    for (e, f) in feet {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(f);
        }
    }
    for (e, r) in rags {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.insert(r);
        }
    }

    // 5. Mains, regard et objets tenus (phase 127), d'après la pose finale du tick.
    crate::body::step_body(world, dt, authority);
    if authority {
        crate::gait::watch_step(world, provider, dt);
    } else {
        // Chez un client, rien d'autre ne fait avancer les animations de cette image.
        crate::body::step_sockets(world);
    }
}

/// IK des pieds et ragdoll simple d'une entité, d'après sa pose de ce tick. Lecture seule :
/// renvoie les composants à remplacer.
fn step_feet(
    world: &World,
    assets: &AnimAssets,
    provider: Option<GroundProvider>,
    e: Entity,
    authority: bool,
    dt: f32,
) -> (Option<FootIk>, Option<Ragdoll>) {
    let mut done = (None, None);
    let Ok(entity) = world.get_entity(e) else {
        return done;
    };
    if !entity.contains::<FootIk>() && !entity.contains::<Ragdoll>() {
        return done;
    }
    let Some(model) = entity.get::<Model3d>() else {
        return done;
    };
    let Ok(skeleton) = assets.skeleton(&model.model) else {
        return done;
    };
    let (origin, root) = frame_of(world, e);
    let flat = FlatGround(root.w_axis.y);
    let world_ground = OrFlat {
        world: WorldGround { world, provider },
        flat,
    };
    let ground: &dyn GroundQuery = if provider.is_some() {
        &world_ground
    } else {
        &flat
    };
    if let Some(rag) = entity.get::<Ragdoll>() {
        let mut next = rag.clone();
        if next.active {
            if next.points.len() != skeleton.nodes.len() {
                // Départ depuis la pose animée du moment (sans le ragdoll).
                let pose = base_pose(
                    (world, assets),
                    &model.model,
                    &skeleton,
                    &entity,
                    0.0,
                    (origin, root, 1.0),
                );
                next.origin = origin;
                ragdoll::start(&mut next, &pose.globals(&skeleton, root), dt);
            }
            let ground = GroundFrom {
                ground,
                origin: next.origin,
            };
            ragdoll::step(&mut next, &skeleton, &ground, dt);
        } else {
            next.points.clear();
            next.previous.clear();
        }
        let active = rag.active;
        done.1 = (next != *rag).then_some(next);
        if active {
            return done;
        }
    }
    if authority
        && entity
            .get::<ActiveRagdoll>()
            .is_some_and(ActiveRagdoll::drives_pose)
    {
        return done;
    }
    if let Some(fik) = entity.get::<FootIk>().filter(|_| !strides(&entity)) {
        let base = base_pose(
            (world, assets),
            &model.model,
            &skeleton,
            &entity,
            0.0,
            (origin, root, 1.0),
        );
        let mut next = fik.clone();
        let ground = GroundFrom { ground, origin };
        foot_ik::update(&mut next, &skeleton, &base, root, &ground, dt, origin);
        done.0 = (next != *fik).then_some(next);
    }
    done
}

/// Ragdolls actifs : lit leurs os dans le monde physique, décide, règle le pas suivant.
fn step_active_ragdolls(world: &mut World, entities: &[Entity], dt: f32) {
    let mut inputs = Vec::new();
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        let shared: &World = world;
        inputs = se_core::par_map(entities, POSES_PER_JOB, |_, &e| {
            let entity = shared.get_entity(e).ok()?;
            let (model, rag) = (entity.get::<Model3d>()?, entity.get::<ActiveRagdoll>()?);
            // Le ragdoll simple (« Ragdoll ») a la main sur le corps.
            if entity.get::<Ragdoll>().is_some_and(|r| r.active) {
                return None;
            }
            let skeleton = assets.skeleton(&model.model).ok()?;
            let transform = entity.get::<Transform3d>().copied().unwrap_or_default();
            let mut rag = rag.clone();
            rag.follow(transform.position());
            let flesh = entity.get::<Flesh>().copied().unwrap_or_default();
            rag.build = flesh.build();
            let root = transform.seen_from(rag.origin).matrix();
            let shown = (rag.origin, root, 1.0);
            let mut pose = base_pose(
                (shared, assets),
                &model.model,
                &skeleton,
                &entity,
                0.0,
                shown,
            );
            let sitting = entity.get::<Sitting>();
            if let Some(sitting) = sitting {
                apply_sitting(sitting, &skeleton, &mut pose, (rag.origin, root), 0.0);
            } else if let Some(gesture) = entity.get::<GestureState>() {
                apply_gesture(gesture, &skeleton, &mut pose, (rag.origin, root), 0.0);
            }
            let mut targets = pose.globals(&skeleton, root);
            if sitting.is_none() && !off_its_feet(entity.get::<Gesture>()) {
                gale::lean_pose(shared, e, (&root, rag.origin), &mut targets);
            }
            let air = gale::air_around(shared, transform.translation);
            Some((e, rag, skeleton, targets, (root, air)))
        });
    }
    let mut sims = world.remove_resource::<RagdollSims>().unwrap_or_default();
    let mut gauges = world.remove_resource::<BodyGauges>().unwrap_or_default();
    gauges.keep_studied(world);
    if inputs.iter().all(Option::is_none) && sims.0.is_empty() {
        return;
    }
    let mut kept = RagdollSims::default();
    world.get_resource_or_insert_with(Physics3d::default);
    world.resource_scope(|world, mut physics: Mut<Physics3d>| {
        for (e, rag, skeleton, targets, (root, air)) in inputs.into_iter().flatten() {
            let mut next = rag.clone();
            let mut sim = sims.0.remove(&e);
            let outcome = active_ragdoll::step(
                &mut next,
                &mut sim,
                &skeleton,
                &targets,
                root,
                &mut physics,
                e,
                air,
                dt,
            );
            if world.get::<BodyStudy>(e).is_some() {
                let globals = active_ragdoll::globals(&next, &skeleton, &targets);
                let globals = globals.unwrap_or_else(|| targets.clone());
                let body = Measured {
                    entity: e,
                    skeleton: &skeleton,
                    origin: next.origin,
                    root,
                    globals,
                    ragdoll: &next,
                    sim: sim.as_ref(),
                };
                gauges.measure(world, &physics, &body, dt);
            }
            if let Some(sim) = sim {
                kept.0.insert(e, sim);
            }
            let Ok(mut entity) = world.get_entity_mut(e) else {
                continue;
            };
            if let Some(root) = outcome.new_root
                && let Some(mut t) = entity.get_mut::<Transform3d>()
            {
                t.set_position(next.origin + root.as_dvec3());
                if let Some(yaw) = outcome.new_yaw {
                    t.rotation = glam::Vec3::new(0.0, yaw, 0.0);
                }
            }
            if next != rag {
                entity.insert(next);
            }
        }
        // Les entités disparues perdent leur corps physique.
        for sim in sims.0.into_values() {
            sim.remove(&mut physics);
        }
    });
    world.insert_resource(kept);
    world.insert_resource(gauges);
}
