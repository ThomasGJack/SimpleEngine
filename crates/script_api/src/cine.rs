//! `cine.*` : jouer une cinématique `.secine` pendant la partie, dans l'éditeur comme dans le
//! jeu compilé. L'avancement est le composant [`CinePlayback`] : posé dans une scène, il joue
//! la cinématique dès l'ouverture, sans script.

use std::collections::BTreeMap;
use std::path::{Component as PathPart, Path, PathBuf};
use std::sync::Arc;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_cine::Cinematic;
use se_command::{Command, EntityId, Signal, Signals, assign_ids, entity_by_id};
use se_core::FixedStep;
use se_ecs::{Camera3d, ComponentRegistry, Transform, Transform3d};
use se_script::{LogLevel, ScriptHost, api};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::camera::{Camera2d, CameraFollow, ScriptCamera, camera_entity, ensure};
use crate::{Args, Functions, NetRole, find, json};

/// Message envoyé aux scripts à chaque événement de la cinématique.
pub const CINE_EVENT: &str = "cine_event";
/// Message envoyé aux scripts à la fin.
pub const CINE_END: &str = "cine_end";

/// Où en est une cinématique.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CineStatus {
    /// Commence au prochain tick.
    #[default]
    Waiting,
    /// En cours.
    Playing,
    /// Arrivée au bout.
    Finished,
    /// Fichier illisible ou entité absente (voir `message`).
    Error,
}

/// Joue une cinématique `.secine` au pas fixe du jeu.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CinePlayback {
    /// Fichier `.secine`, relatif aux assets.
    pub cine: String,
    /// Vitesse (1 = normale, 0 = pause).
    pub speed: f32,
    /// Recommence une fois au bout.
    #[serde(rename = "loop")]
    pub looped: bool,
    /// La caméra du jeu reprend sa place à la fin.
    pub restore_camera: bool,
    /// Instant joué (s).
    pub time: f64,
    /// État.
    pub status: CineStatus,
    /// Erreur lisible (`status = error`).
    pub message: String,
    /// Entité créée par `cine.play` pour cette seule lecture.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub temporary: bool,
    /// Caméra d'avant, à remettre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<CameraBefore>,
}

impl Default for CinePlayback {
    fn default() -> Self {
        Self {
            cine: String::new(),
            speed: 1.0,
            looped: false,
            restore_camera: true,
            time: 0.0,
            status: CineStatus::Waiting,
            message: String::new(),
            temporary: false,
            before: None,
        }
    }
}

/// Caméra du jeu avant la cinématique.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraBefore {
    /// Caméra prise ; `None` : la scène n'en avait pas, celle de la cinématique est retirée.
    pub camera: Option<EntityId>,
    /// Place 3D.
    pub transform3d: Option<Transform3d>,
    /// Vue 3D.
    pub camera3d: Option<Camera3d>,
    /// Place 2D.
    pub transform: Option<Transform>,
    /// Vue 2D.
    pub camera2d: Option<Camera2d>,
    /// Entité suivie.
    pub follow: Option<CameraFollow>,
    /// Un script la tenait déjà.
    pub scripted: bool,
}

/// Cinématiques du jeu : leur dossier et celles déjà lues.
#[derive(Resource)]
struct Cinemas {
    root: PathBuf,
    registry: ComponentRegistry,
    files: BTreeMap<String, Arc<Cinematic>>,
}

/// Donne le dossier d'assets et les composants aux cinématiques. Fait par
/// [`crate::start_scenes`] ; à appeler soi-même sur un monde sans scène (client réseau).
pub fn start_cinematics(world: &mut World, registry: &ComponentRegistry, root: &Path) {
    world.insert_resource(Cinemas {
        root: root.to_path_buf(),
        registry: registry.clone(),
        files: BTreeMap::new(),
    });
}

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "cine",
            "play",
            &[
                ("path", "string"),
                (
                    "options",
                    "{speed: number?, loop: boolean?, restore_camera: boolean?}?",
                ),
            ],
            "EntityId",
            "Joue une cinématique .secine : objets, caméra et événements. Une seule à la fois. À la fin, la caméra du jeu reprend sa place (sauf restore_camera = false). Les scripts abonnés reçoivent « cine_event » ({ cine, text, time }) et « cine_end » ({ cine }).",
            "function on_start(self: EntityId)\n    message.on(\"cine_end\", \"fini\")\n    cine.play(\"cine/intro.secine\")\nend\nfunction fini(self: EntityId, data: { cine: string })\n    log.info(data.cine, \"terminée\")\nend",
        ),
        play,
    ),
    (
        api(
            "cine",
            "stop",
            &[],
            "boolean",
            "Arrête la cinématique en cours et rend la caméra au jeu ; true s'il y en avait une. Pour « passer » une introduction.",
            "cine.play(\"cine/intro.secine\")\ncine.stop()",
        ),
        stop,
    ),
    (
        api(
            "cine",
            "state",
            &[],
            "{cine: string, time: number, status: string, message: string}?",
            "Cinématique en cours ou finie, ou nil. status : waiting, playing, finished ou error (message dit pourquoi).",
            "cine.play(\"cine/intro.secine\")\nlocal etat = cine.state()\nif etat and etat.status == \"playing\" then log.info(etat.cine, etat.time) end",
        ),
        state,
    ),
];

fn players(world: &mut World) -> Vec<Entity> {
    let mut query = world.query::<(Entity, &CinePlayback, Option<&EntityId>)>();
    let mut found: Vec<(u64, Entity)> = query
        .iter(world)
        .map(|(e, _, id)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, e)| e).collect()
}

/// Cinématique `path`, lue une fois.
fn load(world: &mut World, path: &str) -> Result<Arc<Cinematic>, String> {
    let mut cinemas = world
        .get_resource_mut::<Cinemas>()
        .ok_or("aucune partie lancée : lancer le jeu avant de jouer une cinématique")?;
    if let Some(cine) = cinemas.files.get(path) {
        return Ok(Arc::clone(cine));
    }
    let inside = Path::new(path)
        .components()
        .all(|part| matches!(part, PathPart::Normal(_)));
    if path.is_empty() || !inside {
        return Err(format!(
            "« {path} » : chemin d'un .secine dans les assets attendu, ex. cine/intro.secine"
        ));
    }
    let file = se_core::asset_path(&cinemas.root, path);
    let text = se_core::read_text(&file, "une cinématique .secine")
        .map_err(|e| format!("cinématique « {path} » illisible : {e}"))?;
    let cine = Arc::new(Cinematic::from_json(&text, path).map_err(|e| e.to_string())?);
    cinemas.files.insert(path.to_owned(), Arc::clone(&cine));
    Ok(cine)
}

fn play(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let path = a.text("path");
    load(world, path)?;
    let option = |name: &str| a.value("options").and_then(|o| o.get(name));
    let mut playback = CinePlayback {
        cine: path.to_owned(),
        temporary: true,
        ..CinePlayback::default()
    };
    #[allow(clippy::cast_possible_truncation)]
    if let Some(speed) = option("speed").and_then(Value::as_f64) {
        if !(0.0..=100.0).contains(&speed) {
            return Err(format!("speed = {speed} (entre 0 et 100)"));
        }
        playback.speed = speed as f32;
    }
    if let Some(looped) = option("loop").and_then(Value::as_bool) {
        playback.looped = looped;
    }
    if let Some(restore) = option("restore_camera").and_then(Value::as_bool) {
        playback.restore_camera = restore;
    }
    // Les objets d'une cinématique d'intro peuvent ne pas avoir encore de numéro.
    assign_ids(world, registry);
    end_all(world);
    let created = Command::CreateEntity {
        id: None,
        components: [
            ("Name".to_owned(), json!("Cinématique")),
            ("CinePlayback".to_owned(), json(&playback)?),
        ]
        .into_iter()
        .collect(),
        scene_order: None,
    }
    .apply_forward(world, registry)
    .map_err(|e| e.to_string())?;
    json(created.entity)
}

/// Arrête et retire toutes les lectures ; `true` s'il y en avait une en cours.
fn end_all(world: &mut World) -> bool {
    let mut running = false;
    for entity in players(world) {
        let Some(playback) = world.entity_mut(entity).take::<CinePlayback>() else {
            continue;
        };
        running |= matches!(playback.status, CineStatus::Waiting | CineStatus::Playing);
        if let Some(before) = playback.before {
            give_back(world, before);
        }
        if playback.temporary {
            world.despawn(entity);
        }
    }
    running
}

fn stop(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    Ok(json!(end_all(world)))
}

fn state(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    let first = players(world).into_iter().next();
    Ok(first.and_then(|e| world.get::<CinePlayback>(e)).map_or(
        Value::Null,
        |p| json!({ "cine": p.cine, "time": p.time, "status": p.status, "message": p.message }),
    ))
}

/// Note la caméra du jeu, avant que la cinématique ne la prenne.
fn remember(world: &mut World) -> CameraBefore {
    let Some((id, entity, _)) = camera_entity(world) else {
        return CameraBefore::default();
    };
    CameraBefore {
        camera: Some(id),
        transform3d: world.get(entity).copied(),
        camera3d: world.get(entity).copied(),
        transform: world.get(entity).copied(),
        camera2d: world.get(entity).copied(),
        follow: world.get(entity).copied(),
        scripted: world.get::<ScriptCamera>(entity).is_some(),
    }
}

/// Remet la caméra du jeu.
fn give_back(world: &mut World, before: CameraBefore) {
    let taken = camera_entity(world);
    let Some(id) = before.camera else {
        if let Some((_, camera, _)) = taken {
            world.despawn(camera);
        }
        return;
    };
    // La cinématique avait créé la sienne (vue 3D dans un jeu 2D, ou l'inverse).
    if let Some((used, camera, _)) = taken
        && used != id
        && world.get::<ScriptCamera>(camera).is_some()
    {
        world.despawn(camera);
    }
    let Ok(entity) = entity_by_id(world, id) else {
        return; // Supprimée pendant la cinématique.
    };
    let mut camera = world.entity_mut(entity);
    if let Some(t) = before.transform3d {
        camera.insert(t);
    }
    if let Some(c) = before.camera3d {
        camera.insert(c);
    }
    if let Some(t) = before.transform {
        camera.insert(t);
    }
    if let Some(c) = before.camera2d {
        camera.insert(c);
    }
    if let Some(f) = before.follow {
        camera.insert(f);
    }
    if !before.scripted {
        camera.remove::<ScriptCamera>();
    }
}

/// Place la caméra du jeu comme celle de la cinématique à l'instant `t`.
fn film(
    world: &mut World,
    registry: &ComponentRegistry,
    cine: &Cinematic,
    playback: &mut CinePlayback,
) -> Result<(), String> {
    // La caméra n'est pas répliquée : chaque joueur a la sienne.
    if cine.camera.is_empty() || world.get_resource::<NetRole>() == Some(&NetRole::Server) {
        return Ok(());
    }
    let pose = cine.camera_at(playback.time);
    let space = pose.eye.is_some() || pose.look_at.is_some();
    if playback.before.is_none() {
        playback.before = Some(remember(world));
    }
    let id = ensure(world, registry, space)?;
    let entity = find(world, id)?;
    world
        .entity_mut(entity)
        .remove::<CameraFollow>()
        .insert(ScriptCamera);
    if space {
        let mut t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        if let Some(eye) = pose.eye {
            t.translation = Vec3::from_array(eye);
        }
        // Direction donnée par la rotation, que le rendu interpole entre deux ticks.
        if let Some(at) = pose.look_at {
            t.rotation = se_ecs::look_rotation(Vec3::from_array(at) - t.translation);
            if let Some(mut camera) = world.get_mut::<Camera3d>(entity)
                && camera.target.is_some()
            {
                camera.target = None;
            }
        }
        world.entity_mut(entity).insert(t);
    } else {
        if let Some(center) = pose.center
            && let Some(mut t) = world.get_mut::<Transform>(entity)
        {
            t.translation = Vec2::from_array(center);
        }
        if let Some(height) = pose.view_height
            && height > 0.0
            && let Some(mut camera) = world.get_mut::<Camera2d>(entity)
        {
            camera.height = height;
        }
    }
    Ok(())
}

fn tell(world: &mut World, name: &str, data: Value) {
    world
        .get_resource_or_insert_with(Signals::default)
        .push(Signal::Message {
            name: name.to_owned(),
            data,
            from: None,
            to: None,
        });
}

/// Un tick d'une lecture. `Err` : lecture impossible.
fn step(world: &mut World, playback: &mut CinePlayback, dt: f64) -> Result<(), String> {
    let cine = load(world, &playback.cine)?;
    let registry = world
        .get_resource::<Cinemas>()
        .map(|c| c.registry.clone())
        .ok_or("aucune partie lancée")?;
    // Un événement à l'instant 0 compte aussi.
    let from = if playback.status == CineStatus::Waiting {
        assign_ids(world, &registry);
        -1.0
    } else {
        playback.time
    };
    if playback.status == CineStatus::Playing {
        playback.time += dt * f64::from(playback.speed.max(0.0));
    }
    playback.status = CineStatus::Playing;
    let over = playback.time >= cine.duration;
    playback.time = playback.time.clamp(0.0, cine.duration);
    for command in cine
        .commands_at(world, &registry, playback.time)
        .map_err(|e| e.to_string())?
    {
        command
            .apply_forward(world, &registry)
            .map_err(|e| e.to_string())?;
    }
    film(world, &registry, &cine, playback)?;
    for event in cine.events_between(from, playback.time) {
        tell(
            world,
            CINE_EVENT,
            json!({ "cine": playback.cine, "text": event.text, "time": event.t }),
        );
    }
    if over && playback.looped {
        playback.time = 0.0;
        playback.status = CineStatus::Waiting;
    } else if over {
        playback.status = CineStatus::Finished;
    }
    Ok(())
}

/// Fait avancer les cinématiques de `dt` secondes.
pub fn cine_step(world: &mut World, dt: f32) {
    for entity in players(world) {
        let Some(mut playback) = world.get::<CinePlayback>(entity).cloned() else {
            continue;
        };
        if matches!(playback.status, CineStatus::Finished | CineStatus::Error) {
            continue;
        }
        if let Err(e) = step(world, &mut playback, f64::from(dt)) {
            playback.status = CineStatus::Error;
            if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
                host.logs
                    .push(LogLevel::Error, &playback.cine, None, e.clone());
            }
            playback.message = e;
        }
        if matches!(playback.status, CineStatus::Finished | CineStatus::Error) {
            if let Some(before) = playback.before.take()
                && playback.restore_camera
            {
                give_back(world, before);
            }
            tell(world, CINE_END, json!({ "cine": playback.cine }));
        }
        // Une piste a pu supprimer ou changer l'entité elle-même.
        if let Ok(mut entity) = world.get_entity_mut(entity) {
            entity.insert(playback);
        }
    }
}

pub(crate) fn cine_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    cine_step(world, dt);
}
