//! Systèmes au pas fixe : enregistrement et relecture des trajets.
//!
//! Déterminisme : les entités sont traitées dans l'ordre de leur `EntityId` (puis de leur
//! identifiant ECS), les obstacles aussi, et tout le calcul se fait en `f32` à pas fixe. Le
//! serveur rejoue ; les clients reçoivent les positions par la réplication habituelle et
//! voient donc tous la même poursuite.

use std::path::Path;

use glam::{DVec3, Vec3};
use se_command::EntityId;
use se_core::{Engine, FixedStep};
use se_ecs::entity::Entity;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{EcsError, Transform3d};
use se_vehicle::{ScriptedMotion, Vehicle, VehicleAi, VehicleControls, VehicleState};

use crate::components::{
    TrailMode, TrailObstacle, TrailPlayback, TrailRecorder, TrailStatus, register_trail_components,
};
use crate::file::wrap_angle;
use crate::library::{LoadedTrail, TrailLibrary};
use crate::{TrailFile, TrailInputs, TrailSample};

/// Horizon de détection des obstacles en mode mixte : `max(LOOKAHEAD_SECONDS × vitesse,
/// LOOKAHEAD_MIN)` mètres devant.
pub const LOOKAHEAD_SECONDS: f32 = 2.5;
/// Horizon minimal (m).
pub const LOOKAHEAD_MIN: f32 = 10.0;
/// Marge ajoutée au rayon de l'obstacle et à la demi-largeur de l'entité (m).
pub const AVOID_MARGIN: f32 = 0.8;

/// Composants + système de Sillage (et ceux des véhicules), une seule fois. Le système
/// tourne avant le pas des véhicules (les entrées rejouées servent au même tick). `assets` sert à lire les
/// `.setrail` ; une bibliothèque déjà présente est gardée.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install(engine: &mut Engine, assets: &Path) -> Result<(), EcsError> {
    if engine.world.get_resource::<TrailLibrary>().is_none() {
        engine.world.insert_resource(TrailLibrary::new(assets));
    }
    if engine.registry.contains("TrailPlayback") {
        return Ok(());
    }
    // Les véhicules d'abord (leur système de pas fixe compris) : un trajet peut piloter
    // un véhicule, et n'enregistrer que leurs composants empêcherait leur installation.
    se_vehicle::install(engine)?;
    register_trail_components(&mut engine.registry)?;
    engine.add_fixed_systems(trail_system.before(se_vehicle::vehicle_step_system));
    Ok(())
}

/// Système exclusif : enregistre puis rejoue.
pub fn trail_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    record_system(world, dt);
    playback_system(world, dt);
}

fn sort_key(world: &World, entity: Entity) -> (u64, u64) {
    (
        world.get::<EntityId>(entity).map_or(u64::MAX, |id| id.0),
        entity.to_bits(),
    )
}

fn sorted<T: se_ecs::component::Component>(world: &mut World) -> Vec<Entity> {
    let mut list: Vec<Entity> = world
        .query_filtered::<Entity, se_ecs::query::With<T>>()
        .iter(world)
        .collect();
    list.sort_by_key(|e| sort_key(world, *e));
    list
}

/// Ajoute un échantillon à chaque `TrailRecorder`.
pub fn record_system(world: &mut World, dt: f32) {
    for entity in sorted::<TrailRecorder>(world) {
        let Some(transform) = world.get::<Transform3d>(entity).copied() else {
            continue;
        };
        let state = world.get::<VehicleState>(entity).copied();
        let controls = world.get::<VehicleControls>(entity).copied();
        let Some(mut recorder) = world.get_mut::<TrailRecorder>(entity) else {
            continue;
        };
        if recorder.samples.len() >= recorder.max_samples as usize {
            continue;
        }
        let speed = match (state, recorder.samples.last()) {
            (Some(s), _) => s.velocity.length(),
            (None, Some(last)) => last.pos().distance(transform.position()) as f32 / dt.max(1e-6),
            (None, None) => 0.0,
        };
        if recorder.samples.is_empty() {
            recorder.start_state = state;
        }
        recorder.samples.push(TrailSample {
            position: crate::file::stored(transform.position()),
            rotation: transform.rotation.to_array(),
            speed,
            inputs: controls.map_or_else(TrailInputs::default, |c| TrailInputs {
                steer: c.steer,
                throttle: c.throttle,
                buttons: c.buttons,
            }),
        });
    }
}

/// Termine l'enregistrement de `entity` : renvoie le trajet (sans écrire de fichier) et
/// retire le `TrailRecorder`.
///
/// # Errors
/// Pas d'enregistrement en cours sur l'entité, ou aucun échantillon.
pub fn finish_recording(world: &mut World, entity: Entity) -> Result<(String, TrailFile), String> {
    let tick_rate = 1.0 / world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let recorder = world
        .entity_mut(entity)
        .take::<TrailRecorder>()
        .ok_or("aucun enregistrement en cours sur cette entité (trail_record_start d'abord)")?;
    let mut file = TrailFile::new(&recorder.name, recorder.kind, tick_rate);
    file.start_state = recorder.start_state;
    file.samples = recorder.samples;
    file.validate().map_err(|e| e.to_string())?;
    Ok((recorder.trail, file))
}

/// Obstacles triés : (position, rayon).
fn obstacles(world: &mut World) -> Vec<(Entity, DVec3, f32)> {
    sorted::<TrailObstacle>(world)
        .into_iter()
        .filter_map(|e| {
            let t = world.get::<Transform3d>(e)?;
            let o = world.get::<TrailObstacle>(e)?;
            Some((e, t.position(), o.radius.max(0.0)))
        })
        .collect()
}

/// Fait avancer chaque `TrailPlayback` d'un tick.
pub fn playback_system(world: &mut World, dt: f32) {
    let entities = sorted::<TrailPlayback>(world);
    if entities.is_empty() {
        return;
    }
    let obstacles = obstacles(world);
    for entity in entities {
        let Some(mut play) = world.get::<TrailPlayback>(entity).cloned() else {
            continue;
        };
        if matches!(play.status, TrailStatus::Finished | TrailStatus::Error) {
            continue;
        }
        let loaded = world
            .get_resource_or_insert_with(TrailLibrary::default)
            .get(&play.trail);
        let trail = match loaded {
            Ok(t) => t,
            Err(e) => {
                play.status = TrailStatus::Error;
                play.message = e.to_string();
                finish(world, entity, play);
                continue;
            }
        };
        match play.mode {
            TrailMode::Exact => step_exact(world, entity, &mut play, &trail),
            TrailMode::Inputs => step_inputs(world, entity, &mut play, &trail),
            TrailMode::Mixed => {
                let others: Vec<(DVec3, f32)> = obstacles
                    .iter()
                    .filter(|(e, _, _)| *e != entity)
                    .map(|(_, p, r)| (*p, *r))
                    .collect();
                step_mixed(world, entity, &mut play, &trail, &others, dt);
            }
        }
        finish(world, entity, play);
    }
}

/// Range l'état ; au bout (ou en erreur), rend la main à la physique du véhicule.
fn finish(world: &mut World, entity: Entity, play: TrailPlayback) {
    let done = matches!(play.status, TrailStatus::Finished | TrailStatus::Error);
    let mut e = world.entity_mut(entity);
    if done {
        e.remove::<ScriptedMotion>();
    }
    e.insert(play);
}

fn last_index(trail: &LoadedTrail) -> u32 {
    trail.file.samples.len().saturating_sub(1) as u32
}

fn step_exact(world: &mut World, entity: Entity, play: &mut TrailPlayback, trail: &LoadedTrail) {
    let Some(sample) = trail.file.samples.get(play.tick as usize).copied() else {
        play.status = TrailStatus::Finished;
        return;
    };
    let next = trail
        .file
        .samples
        .get(play.tick as usize + 1)
        .map_or(sample.pos(), TrailSample::pos);
    let velocity = (next - sample.pos()).as_vec3() * trail.file.tick_rate;
    apply_pose(
        world,
        entity,
        sample.pos(),
        sample.rot(),
        velocity,
        sample.speed,
    );
    advance_tick(play, trail);
}

fn advance_tick(play: &mut TrailPlayback, trail: &LoadedTrail) {
    play.status = TrailStatus::Following;
    if play.tick >= last_index(trail) {
        if play.looped {
            play.tick = 0;
            play.distance = 0.0;
        } else {
            play.status = TrailStatus::Finished;
        }
    } else {
        play.tick += 1;
    }
}

fn step_inputs(world: &mut World, entity: Entity, play: &mut TrailPlayback, trail: &LoadedTrail) {
    if world.get::<Vehicle>(entity).is_none() {
        play.status = TrailStatus::Error;
        play.message = "le mode « inputs » rejoue des entrées de conduite : l'entité doit être un véhicule (sinon « exact » ou « mixed »)".into();
        return;
    }
    if play.tick as usize >= trail.file.samples.len() && play.looped {
        play.tick = 0;
    }
    let Some(sample) = trail.file.samples.get(play.tick as usize).copied() else {
        // Tous les ticks rejoués : on lâche les commandes.
        play.status = TrailStatus::Finished;
        world.entity_mut(entity).insert(VehicleControls::default());
        return;
    };
    let mut e = world.entity_mut(entity);
    e.remove::<ScriptedMotion>();
    e.remove::<VehicleAi>();
    if play.tick == 0 {
        // Même point de départ que l'enregistrement : la physique déterministe refait
        // le même chemin avec les mêmes entrées.
        let state = trail.file.start_state.unwrap_or_else(|| {
            let mut s = VehicleState::at(Vec3::ZERO, sample.rotation[1].to_radians());
            s.set_exact(sample.pos());
            s.pitch = sample.rotation[0].to_radians();
            s.roll = sample.rotation[2].to_radians();
            s
        });
        let base = e.get::<Transform3d>().copied().unwrap_or_default();
        e.insert((state, state.transform(&base)));
    }
    e.insert(VehicleControls {
        steer: sample.inputs.steer,
        throttle: sample.inputs.throttle,
        buttons: sample.inputs.buttons,
        horn: false,
    });
    play.status = TrailStatus::Following;
    play.tick += 1;
}

fn step_mixed(
    world: &mut World,
    entity: Entity,
    play: &mut TrailPlayback,
    trail: &LoadedTrail,
    obstacles: &[(DVec3, f32)],
    dt: f32,
) {
    let file = &trail.file;
    let lengths = &trail.lengths;
    let total = lengths.last().copied().unwrap_or(0.0);
    let Some((here, _)) = file.at_distance(lengths, play.distance) else {
        play.status = TrailStatus::Finished;
        return;
    };
    // Vitesse enregistrée à cet endroit (au moins 0,5 m/s pour ne jamais rester bloqué).
    let speed = here.speed.max(0.5);
    let lookahead = (speed * LOOKAHEAD_SECONDS).max(LOOKAHEAD_MIN);
    // Obstacle le plus proche devant, sur le trajet : on s'écarte du côté opposé.
    let mut target = 0.0f32;
    let mut nearest = f32::MAX;
    for (pos, radius) in obstacles {
        let Some((along, side)) = project(file, lengths, play.distance, lookahead, *pos) else {
            continue;
        };
        let needed = radius + play.clearance + AVOID_MARGIN;
        if side.abs() < needed && along < nearest {
            nearest = along;
            // Obstacle à droite (ou pile dessus) → passer à gauche, et inversement.
            target = if side >= 0.0 {
                side - needed
            } else {
                side + needed
            };
        }
    }
    let was_avoiding = play.status == TrailStatus::Avoiding;
    let max_step = (play.lateral_speed * dt).max(0.0);
    let delta = (target - play.lateral).clamp(-max_step, max_step);
    play.lateral += delta;
    play.status = if target != 0.0 {
        if !was_avoiding {
            play.avoided += 1;
        }
        TrailStatus::Avoiding
    } else if play.lateral.abs() > 1e-3 {
        TrailStatus::Rejoining
    } else {
        play.lateral = 0.0;
        TrailStatus::Following
    };
    // L'écart latéral rallonge un peu le chemin : on garde la vitesse réelle.
    let advance = (speed * speed * dt * dt - delta * delta).max(0.0).sqrt();
    play.distance = (play.distance + advance).min(total);
    play.tick += 1;
    let Some((sample, dir)) = file.at_distance(lengths, play.distance) else {
        return;
    };
    let right = Vec3::new(-dir.z, 0.0, dir.x).normalize_or(Vec3::X);
    let position = sample.pos() + (right * play.lateral).as_dvec3();
    let mut rotation = sample.rot();
    // Cap tourné vers l'écart en cours.
    let swerve = (delta / (advance.max(1e-4))).atan();
    rotation.y = wrap_angle(rotation.y.to_radians() - swerve).to_degrees();
    let velocity = dir * advance / dt + right * delta / dt;
    apply_pose(world, entity, position, rotation, velocity, speed);
    if play.distance >= total {
        if play.looped {
            play.distance = 0.0;
            play.tick = 0;
        } else {
            play.status = TrailStatus::Finished;
        }
    }
}

/// Position d'un point par rapport au trajet entre `from` et `from + window` mètres :
/// (distance le long du trajet depuis `from`, écart signé à droite). `None` si le point
/// est derrière ou au-delà de la fenêtre.
fn project(
    file: &TrailFile,
    lengths: &[f32],
    from: f32,
    window: f32,
    point: DVec3,
) -> Option<(f32, f32)> {
    let start = lengths.partition_point(|l| *l < from).saturating_sub(1);
    let mut best: Option<(f32, f32, f32)> = None; // (dist², along, side)
    for i in start..file.samples.len().saturating_sub(1) {
        if lengths[i] > from + window {
            break;
        }
        let a = file.samples[i].pos();
        let b = file.samples[i + 1].pos();
        let ab = (b - a).with_y(0.0).as_vec3();
        let len2 = ab.length_squared();
        if len2 < 1e-8 {
            continue;
        }
        let ap = (point - a).with_y(0.0).as_vec3();
        let f = (ap.dot(ab) / len2).clamp(0.0, 1.0);
        let closest = ab * f;
        let d2 = (ap - closest).length_squared();
        let along = lengths[i] + (lengths[i + 1] - lengths[i]) * f - from;
        let right = Vec3::new(-ab.z, 0.0, ab.x).normalize_or(Vec3::X);
        let side = (ap - closest).dot(right);
        if best.is_none_or(|(bd, _, _)| d2 < bd) {
            best = Some((d2, along, side));
        }
    }
    let (_, along, side) = best?;
    (along > 0.0 && along <= window).then_some((along, side))
}

fn apply_pose(
    world: &mut World,
    entity: Entity,
    position: DVec3,
    rotation: Vec3,
    velocity: Vec3,
    speed: f32,
) {
    let mut e = world.entity_mut(entity);
    let base = e.get::<Transform3d>().copied().unwrap_or_default();
    e.insert(Transform3d {
        rotation,
        scale: base.scale,
        ..Transform3d::at(position)
    });
    if e.contains::<Vehicle>() {
        let mut state = e.get::<VehicleState>().copied().unwrap_or_default();
        state.set_exact(position);
        state.velocity = velocity;
        state.pitch = rotation.x.to_radians();
        state.yaw = rotation.y.to_radians();
        state.roll = rotation.z.to_radians();
        state.speed = speed;
        e.insert((state, ScriptedMotion));
        e.remove::<VehicleAi>();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::TrailKind;
    use se_vehicle::VehicleKind;

    fn engine_with(trail: &str, file: TrailFile) -> Engine {
        let mut engine = Engine::new(20.0).unwrap();
        install(&mut engine, Path::new(".")).unwrap();
        engine
            .world
            .resource_mut::<TrailLibrary>()
            .insert(trail, file);
        engine
    }

    fn straight() -> TrailFile {
        TrailFile::from_waypoints(
            "droit",
            TrailKind::Vehicle,
            20.0,
            &[DVec3::ZERO, DVec3::new(0.0, 0.0, -80.0)],
            &[10.0],
        )
        .unwrap()
    }

    #[test]
    fn exact_replays_every_tick_then_finishes() {
        let file = straight();
        let mut engine = engine_with("a.setrail", file.clone());
        let e = engine
            .world
            .spawn((
                Transform3d::IDENTITY,
                TrailPlayback::new("a.setrail", TrailMode::Exact),
            ))
            .id();
        for (k, sample) in file.samples.iter().enumerate() {
            engine.tick();
            let t = engine.world.get::<Transform3d>(e).unwrap();
            assert!(t.position().distance(sample.pos()) < 1e-5, "tick {k}");
        }
        engine.tick();
        let play = engine.world.get::<TrailPlayback>(e).unwrap();
        assert_eq!(play.status, TrailStatus::Finished);
    }

    #[test]
    fn mixed_avoids_obstacle_then_rejoins() {
        let mut engine = engine_with("a.setrail", straight());
        let e = engine
            .world
            .spawn((
                Transform3d::IDENTITY,
                TrailPlayback::new("a.setrail", TrailMode::Mixed),
            ))
            .id();
        engine.world.spawn((
            Transform3d::from_xyz(0.3, 0.0, -40.0),
            TrailObstacle { radius: 1.5 },
        ));
        let mut min_gap = f32::MAX;
        let mut max_lateral = 0.0f32;
        for _ in 0..400 {
            engine.tick();
            let t = engine.world.get::<Transform3d>(e).unwrap().translation;
            min_gap = min_gap.min(t.distance(Vec3::new(0.3, 0.0, -40.0)));
            max_lateral = max_lateral.max(t.x.abs());
        }
        let play = engine.world.get::<TrailPlayback>(e).unwrap();
        let end = engine.world.get::<Transform3d>(e).unwrap().translation;
        assert_eq!(play.status, TrailStatus::Finished);
        assert_eq!(play.avoided, 1);
        assert!(min_gap > 1.5 + 1.2, "passé à {min_gap} m de l'obstacle");
        assert!(max_lateral > 2.0, "écart max {max_lateral}");
        assert!(end.distance(Vec3::new(0.0, 0.0, -80.0)) < 0.05, "fin {end}");
    }

    #[test]
    fn inputs_replay_matches_recording() {
        let mut engine = Engine::new(20.0).unwrap();
        install(&mut engine, Path::new(".")).unwrap();
        let vehicle = Vehicle::new(VehicleKind::Car);
        let state = VehicleState::at(Vec3::new(0.0, 0.5, 0.0), 0.0);
        let car = engine
            .world
            .spawn((
                EntityId(7),
                vehicle.clone(),
                state,
                state.transform(&Transform3d::IDENTITY),
                VehicleControls {
                    horn: false,
                    steer: 0,
                    throttle: 1,
                    buttons: 0,
                },
                TrailRecorder {
                    trail: "r.setrail".into(),
                    ..TrailRecorder::default()
                },
            ))
            .id();
        let mut recorded = Vec::new();
        for k in 0..120 {
            let steer = if (40..70).contains(&k) { 1 } else { 0 };
            engine.world.entity_mut(car).insert(VehicleControls {
                horn: false,
                steer,
                throttle: 1,
                buttons: 0,
            });
            engine.tick();
            recorded.push(engine.world.get::<Transform3d>(car).unwrap().translation);
        }
        assert!(
            recorded[119].distance(recorded[0]) > 30.0,
            "la voiture n'a pas roulé"
        );
        let (rel, file) = finish_recording(&mut engine.world, car).unwrap();
        assert_eq!(rel, "r.setrail");
        assert_eq!(file.samples.len(), 120);
        engine
            .world
            .resource_mut::<TrailLibrary>()
            .insert(&rel, file);
        // Le véhicule repart d'ailleurs : la relecture le remet au départ.
        let away = VehicleState::at(Vec3::new(50.0, 0.5, 50.0), 1.0);
        engine
            .world
            .entity_mut(car)
            .insert((away, TrailPlayback::new("r.setrail", TrailMode::Inputs)));
        for (k, expected) in recorded.iter().enumerate() {
            engine.tick();
            let p = engine.world.get::<Transform3d>(car).unwrap().translation;
            assert!(
                p.distance(*expected) < 1e-4,
                "tick {k} : {p} au lieu de {expected}"
            );
        }
    }
}
