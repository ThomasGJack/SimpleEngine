//! `scene.*` : passer au niveau suivant, recommencer, revenir au menu.
//!
//! Le changement attend le début du tick suivant : le script qui le demande, et ceux qui le
//! suivent dans le tick, finissent leur travail sur la scène en cours.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_command::{EntityId, assign_ids, entity_by_id};
use se_ecs::{ComponentRegistry, children_of};
use se_script::{LogLevel, ScriptHost, api};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Args, Functions, NetRole, find, json};

/// Scènes du jeu : leur dossier, celle qui est jouée et le changement demandé.
#[derive(Resource, Clone)]
pub struct GameScenes {
    root: PathBuf,
    registry: ComponentRegistry,
    /// Scène du lancement telle que l'éditeur la montrait, si elle n'est pas enregistrée.
    unsaved: Option<(String, String)>,
    state: State,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct State {
    current: Option<String>,
    next: Option<Next>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Next {
    scene: String,
    keep: Vec<EntityId>,
}

/// Nom donné à une scène jamais enregistrée.
const UNSAVED: &str = "(scène non enregistrée)";

/// À appeler au lancement d'une partie : dossier d'assets et scène ouverte. `unsaved` : contenu
/// de la scène si elle a des modifications non enregistrées, pour que « recommencer » les garde.
pub fn start_scenes(
    world: &mut World,
    registry: &ComponentRegistry,
    root: &Path,
    scene: Option<&Path>,
    unsaved: Option<String>,
) {
    let current = scene
        .and_then(|s| s.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .or_else(|| unsaved.is_some().then(|| UNSAVED.to_owned()));
    let unsaved = current.clone().zip(unsaved);
    world.insert_resource(GameScenes {
        root: root.to_path_buf(),
        registry: registry.clone(),
        unsaved,
        state: State {
            current,
            next: None,
        },
    });
}

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "scene",
            "load",
            &[("path", "string"), ("keep", "{EntityId}?")],
            "",
            "Passe à une autre scène au tick suivant. keep = entités à emporter (le score, le héros…) ; les autres disparaissent.",
            "if #scene.list() > 0 then scene.load(scene.list()[1], { self }) end",
        ),
        load,
    ),
    (
        api(
            "scene",
            "restart",
            &[],
            "",
            "Recommence la scène en cours depuis le début, au tick suivant.",
            "if scene.current() then scene.restart() end",
        ),
        restart,
    ),
    (
        api(
            "scene",
            "current",
            &[],
            "string?",
            "Scène en cours (« scenes/niveau1.sescene »), ou nil si elle n'est pas enregistrée.",
            "log.info(\"scène\", scene.current())",
        ),
        current,
    ),
    (
        api(
            "scene",
            "list",
            &[],
            "{string}",
            "Scènes du jeu, triées par nom.",
            "log.info(table.concat(scene.list(), \", \"))",
        ),
        list,
    ),
];

fn scenes(world: &mut World) -> Result<GameScenes, String> {
    match world.get_resource::<NetRole>() {
        None | Some(NetRole::Local) => {}
        Some(_) => {
            return Err(
                "en ligne, tous les joueurs partagent la scène du serveur : elle ne change pas \
                 depuis un script"
                    .to_owned(),
            );
        }
    }
    world
        .get_resource::<GameScenes>()
        .cloned()
        .ok_or_else(|| "aucune partie lancée : lancer le jeu avant de changer de scène".to_owned())
}

fn all(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut folders = vec![root.join("scenes")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "sescene")
                && let Ok(relative) = path.strip_prefix(root)
            {
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

fn ask(world: &mut World, mut to: GameScenes, scene: String, keep: Vec<EntityId>) {
    to.state.next = Some(Next { scene, keep });
    world.insert_resource(to);
}

fn load(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let to = scenes(world)?;
    let wanted = a.text("path");
    let known = all(&to.root);
    // « niveau2 » suffit : le dossier et l'extension sont toujours les mêmes.
    let full = format!("scenes/{wanted}.sescene");
    let Some(scene) = known.iter().find(|s| *s == wanted || **s == full).cloned() else {
        return Err(format!(
            "scène « {wanted} » introuvable ; scènes du jeu : {}",
            if known.is_empty() {
                "aucune".to_owned()
            } else {
                known.join(", ")
            }
        ));
    };
    let mut keep = Vec::new();
    for id in a
        .value("keep")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = id
            .as_u64()
            .map(EntityId)
            .ok_or_else(|| format!("« keep » : numéro d'entité invalide ({id})"))?;
        find(world, id)?;
        keep.push(id);
    }
    ask(world, to, scene, keep);
    Ok(Value::Null)
}

fn restart(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    let to = scenes(world)?;
    let Some(scene) = to.state.current.clone() else {
        return Err("aucune scène en cours à recommencer".to_owned());
    };
    ask(world, to, scene, Vec::new());
    Ok(Value::Null)
}

fn current(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    let current = world
        .get_resource::<GameScenes>()
        .and_then(|s| s.state.current.clone());
    Ok(json!(current))
}

fn list(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    json(
        world
            .get_resource::<GameScenes>()
            .map(|s| all(&s.root))
            .unwrap_or_default(),
    )
}

/// Système : fait le changement demandé au tick précédent.
pub(crate) fn switch_system(world: &mut World) {
    let Some(mut scenes) = world.get_resource_mut::<GameScenes>() else {
        return;
    };
    let Some(next) = scenes.state.next.take() else {
        return;
    };
    let (path, registry) = (scenes.root.join(&next.scene), scenes.registry.clone());
    let unsaved = scenes
        .unsaved
        .as_ref()
        .filter(|(name, _)| *name == next.scene)
        .map(|(_, text)| text.clone());
    let mut keep: HashSet<Entity> = HashSet::new();
    let mut queue: Vec<Entity> = next
        .keep
        .iter()
        .filter_map(|id| entity_by_id(world, *id).ok())
        .collect();
    // Ce qui est attaché à une entité gardée part avec elle.
    while let Some(entity) = queue.pop() {
        if keep.insert(entity) {
            queue.extend(children_of(world, entity));
        }
    }
    let loaded = match unsaved {
        Some(text) => se_core::load_scene_str_keeping(world, &registry, &text, &next.scene, &keep),
        None => se_core::load_scene_keeping(world, &registry, &path, &keep),
    };
    match loaded {
        Ok(_) => {
            assign_ids(world, &registry);
            if let Some(mut scenes) = world.get_resource_mut::<GameScenes>() {
                scenes.state.current = Some(next.scene);
            }
        }
        Err(e) => {
            if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
                host.logs
                    .push(LogLevel::Error, &next.scene, None, e.to_string());
            }
        }
    }
}

/// Parties rejouables : la scène jouée et le changement en attente.
pub(crate) fn read_state(world: &mut World) -> Option<Value> {
    let scenes = world.get_resource::<GameScenes>()?;
    serde_json::to_value(&scenes.state).ok()
}

pub(crate) fn write_state(world: &mut World, value: &Value) -> Result<(), String> {
    let state: Option<State> = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    if let (Some(state), Some(mut scenes)) = (state, world.get_resource_mut::<GameScenes>()) {
        scenes.state = state;
    }
    Ok(())
}
