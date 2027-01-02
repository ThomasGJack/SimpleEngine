//! `scene.*` : passer au niveau suivant, recommencer, revenir au menu.
//!
//! Le changement attend le début du tick suivant : le script qui le demande, et ceux qui le
//! suivent dans le tick, finissent leur travail sur la scène en cours.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use se_command::{EntityId, assign_ids, entity_by_id};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, children_of};
use se_script::{LogLevel, ScriptActions, ScriptHost, api};
use se_ui::UiFlow;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::creator::PlayerData;
use crate::{Args, Functions, NetRole, find, json, physics};

/// Scènes du jeu : leur dossier, celle qui est jouée et le changement demandé.
#[derive(Resource, Clone)]
pub struct GameScenes {
    root: PathBuf,
    registry: ComponentRegistry,
    /// Scène du lancement telle que l'éditeur la montrait, si elle n'est pas enregistrée.
    unsaved: Option<(String, String)>,
    /// Gravité du projet, remise à chaque changement de scène.
    gravity: Option<Value>,
    /// Scène du lancement : là où ramène « Retour au menu ».
    first: Option<String>,
    /// Nombre de scènes ouvertes depuis le lancement.
    opened: u64,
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
    let gravity = physics::read_gravity(world);
    crate::start_cinematics(world, registry, root);
    world.insert_resource(se_trail::TrailLibrary::new(root));
    world
        .get_resource_or_insert_with(PlayerData::default)
        .begin();
    world.insert_resource(GameScenes {
        root: root.to_path_buf(),
        registry: registry.clone(),
        unsaved,
        gravity,
        first: current.clone(),
        opened: 0,
        state: State {
            current,
            next: None,
        },
    });
}

/// La partie est arrêtée (Stop de l'éditeur) : ce qu'elle a changé hors des entités est remis.
pub fn stop_scenes(world: &mut World) {
    let gravity = world
        .remove_resource::<GameScenes>()
        .and_then(|s| s.gravity);
    if let Some(gravity) = gravity {
        let _ = physics::write_gravity(world, &gravity);
    }
}

/// La scène en cours a été ouverte autrement que par un script (outil `load_scene`).
pub fn scene_opened(world: &mut World, path: &str) {
    if let Some(mut scenes) = world.get_resource_mut::<GameScenes>() {
        scenes.opened += 1;
        scenes.state = State {
            current: Some(path.to_owned()),
            next: None,
        };
    }
}

/// Où en sont les scènes du jeu (écran de chargement).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneTurn {
    /// Scène du lancement.
    pub first: Option<String>,
    /// Scène jouée.
    pub current: Option<String>,
    /// Scène demandée, ouverte au tick suivant.
    pub next: Option<String>,
    /// Nombre de scènes ouvertes depuis le lancement : augmente à chaque changement.
    pub opened: u64,
}

/// Scène jouée, demandée, et nombre de changements.
#[must_use]
pub fn scene_turn(world: &World) -> SceneTurn {
    world
        .get_resource::<GameScenes>()
        .map(|s| SceneTurn {
            first: s.first.clone(),
            current: s.state.current.clone(),
            next: s.state.next.as_ref().map(|n| n.scene.clone()),
            opened: s.opened,
        })
        .unwrap_or_default()
}

/// Demande de revenir à la scène du lancement (« Retour au menu » de l'écran de chargement).
pub fn return_to_first_scene(world: &mut World) {
    if let Some(mut scenes) = world.get_resource_mut::<GameScenes>()
        && let Some(scene) = scenes.first.clone()
    {
        scenes.state.next = Some(Next {
            scene,
            keep: Vec::new(),
        });
    }
}

/// Ce qu'une partie enregistrée garde en plus des entités et des scripts : scène en cours,
/// gravité, contexte d'entrées de chaque joueur.
pub(crate) fn game_state(world: &mut World) -> Value {
    let scene = world
        .get_resource::<GameScenes>()
        .and_then(|s| s.state.current.clone());
    let contexts: Vec<Option<String>> = world
        .get_resource::<ScriptActions>()
        .map(|a| {
            (1..=a.player_count())
                .map(|p| a.player(p).ok().and_then(|p| p.context.clone()))
                .collect()
        })
        .unwrap_or_default();
    json!({ "scene": scene, "gravity": physics::read_gravity(world), "contexts": contexts })
}

/// Remet [`game_state`]. Une partie plus ancienne n'en a pas : la scène en cours reste alors.
pub(crate) fn resume_game(world: &mut World, state: &Value) -> Result<(), String> {
    if let Some(mut scenes) = world.get_resource_mut::<GameScenes>() {
        scenes.state.next = None;
        scenes.opened += 1;
        if let Some(scene) = state["scene"].as_str() {
            scenes.state.current = Some(scene.to_owned());
        }
    }
    if !state["gravity"].is_null() {
        physics::write_gravity(world, &state["gravity"])?;
    }
    if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
        actions.reset_session();
        for (i, context) in state["contexts"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            // Un joueur parti ou un contexte retiré du jeu depuis : contexte de départ.
            if let Some(name) = context.as_str()
                && let Ok(player) = u8::try_from(i + 1)
            {
                let _ = actions.set_context(player, name);
            }
        }
    }
    Ok(())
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
            "speed",
            &[("speed", "number")],
            "",
            "Vitesse du jeu en solo : 1 normale, 0.5 deux fois plus lente, 0.1 dix fois (de 0.01 à 4). Tout ralentit ensemble, physique comprise, et le résultat reste le même. Sans effet en ligne.",
            "scene.speed(0.5)\nscene.speed(1)",
        ),
        speed,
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

/// Début de l'action d'un bouton qui ouvre une scène : `scene:niveau2`.
const SCENE_ACTION: &str = "scene:";
/// Action d'un bouton qui recommence la scène en cours.
const RESTART_ACTION: &str = "scene_restart";

/// Boutons des écrans `.seui` : changer de scène sans écrire de script. Les menus se ferment.
pub(crate) fn ui_action(world: &mut World, action: &str) {
    let asked = if let Some(name) = action.strip_prefix(SCENE_ACTION) {
        scenes(world).and_then(|to| {
            let scene = find_scene(&to, name)?;
            ask(world, to, scene, Vec::new());
            Ok(())
        })
    } else if action == RESTART_ACTION {
        ask_restart(world)
    } else {
        return;
    };
    match asked {
        Ok(()) => {
            if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
                flow.close_menus();
            }
        }
        Err(e) => {
            if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
                let text = format!("bouton « {action} » : {e}");
                host.logs.push(LogLevel::Error, "scene", None, text);
            }
        }
    }
}

/// Chemin complet de la scène demandée : « niveau2 » suffit, le dossier et l'extension sont
/// toujours les mêmes.
fn find_scene(to: &GameScenes, wanted: &str) -> Result<String, String> {
    let known = all(&to.root);
    let full = format!("scenes/{wanted}.sescene");
    let exact = known.iter().find(|s| *s == wanted || **s == full);
    // Le nom court suit une scène rangée dans un sous-dossier, s'il n'en désigne qu'une.
    let inside = format!("/{wanted}.sescene");
    let mut named = known.iter().filter(|s| s.ends_with(&inside));
    exact
        .or_else(|| named.next().filter(|_| named.next().is_none()))
        .cloned()
        .ok_or_else(|| {
            format!(
                "scène « {wanted} » introuvable ; scènes du jeu : {}",
                if known.is_empty() {
                    "aucune".to_owned()
                } else {
                    known.join(", ")
                }
            )
        })
}

fn load(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let to = scenes(world)?;
    let scene = find_scene(&to, a.text("path"))?;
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

fn speed(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let speed = a.number("speed").ok_or("« speed » : nombre attendu")?;
    se_core::GameSpeed::set(world, speed).map(|()| Value::Null)
}

fn restart(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    ask_restart(world).map(|()| Value::Null)
}

fn ask_restart(world: &mut World) -> Result<(), String> {
    let to = scenes(world)?;
    let Some(scene) = to.state.current.clone() else {
        return Err("aucune scène en cours à recommencer".to_owned());
    };
    ask(world, to, scene, Vec::new());
    Ok(())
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
    let gravity = scenes.gravity.clone();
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
            // La nouvelle scène part comme au lancement du jeu.
            if let Some(gravity) = gravity {
                let _ = physics::write_gravity(world, &gravity);
            }
            if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
                actions.reset_session();
            }
            world
                .get_resource_or_insert_with(PlayerData::default)
                .enter_scene(&next.scene);
            if let Some(mut scenes) = world.get_resource_mut::<GameScenes>() {
                scenes.opened += 1;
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
