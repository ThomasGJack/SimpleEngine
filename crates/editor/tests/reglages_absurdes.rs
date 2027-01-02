//! Un réglage absurde (taille négative, zéro, nombre démesuré) se refuse ou se supporte : aucun
//! système ne tombe. Chaque nombre de chaque composant est remplacé tour à tour sur un objet
//! ordinaire, puis sur des objets complets (véhicule, porte, corde…), et le jeu avance.
//!
//! `SE_ABSURDE_IMAGE=1` dessine aussi une petite image après chaque réglage (long).
//! `SE_OBJET=<outil>` limite à un objet complet (`vehicle_spawn`…).
//! `SE_COMPOSANT=<nom>` limite à un composant, `SE_ABSURDE_PART=<i>/<n>` à une part d'entre eux.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::{Duration, Instant};

use editor::state::EditorState;
use se_ecs::EntityId;
use serde_json::{Value, json};

/// Ce qu'un débutant ou une IA finit par écrire dans une case.
const ABSURD: &[f64] = &[-1.0, 0.0, 1e-9, 1e9, 3e38];

/// Chemins des nombres d'une valeur.
fn numbers(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Number(_) => out.push(path.to_owned()),
        // Les premières cases d'une liste suffisent.
        Value::Array(list) => {
            for (i, v) in list.iter().enumerate().take(2) {
                numbers(v, &format!("{path}/{i}"), out);
            }
        }
        Value::Object(map) => {
            for (key, v) in map {
                let key = key.replace('~', "~0").replace('/', "~1");
                numbers(v, &format!("{path}/{key}"), out);
            }
        }
        _ => {}
    }
}

fn game(dir: &Path) -> EditorState {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir = dir.to_path_buf();
    state.create_project("Absurde", dir, "collecte-3d").unwrap();
    state
}

fn with_images() -> bool {
    std::env::var_os("SE_ABSURDE_IMAGE").is_some()
}

/// Durée de trois ticks qui trahit un calcul sans fin. La première image d'un jeu compile ses
/// shaders : sans carte graphique, cela seul dépasse dix secondes.
fn slow() -> Duration {
    Duration::from_secs(if with_images() { 90 } else { 30 })
}

/// Dessine l'image, si c'est demandé.
fn draw(state: &mut EditorState) {
    if with_images() {
        let args = json!({ "width": 64, "height": 36 });
        if let Err(e) = state.run_tool("screenshot", args) {
            eprintln!("image : {e}");
        }
    }
}

fn created(state: &mut EditorState, components: &Value) -> Option<u64> {
    let said = state
        .run_tool("create_entity", json!({ "components": components }))
        .ok()?;
    let text = format!("{said:?}");
    let digits = text.split(|c: char| !c.is_ascii_digit());
    digits
        .filter(|d| !d.is_empty())
        .find_map(|d| d.parse().ok())
}

#[test]
fn no_setting_breaks_a_system() {
    let dir = std::env::temp_dir().join(format!("se_absurde_{}", std::process::id()));
    let only = std::env::var("SE_COMPOSANT").ok();
    let (part, parts) = std::env::var("SE_ABSURDE_PART")
        .ok()
        .and_then(|v| {
            let (a, b) = v.split_once('/')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .unwrap_or((0_usize, 1_usize));
    let mut state = game(&dir);
    let names: Vec<String> = (state.engine.registry.names().into_iter())
        .map(str::to_owned)
        .collect();
    let mut problems = Vec::new();
    for (rank, name) in names.iter().enumerate() {
        if only.as_ref().is_some_and(|o| o != name) || rank % parts != part {
            continue;
        }
        // Valeur complète, avec ses réglages par défaut.
        let base = json!({
            "Transform3d": { "translation": [0.0, 2.0, 0.0] },
            "Model3d": { "model": "@cube" },
            "RigidBody3d": {},
            "Collider3d": se_mcp::starting_value("Collider3d"),
        });
        let mut parts = base.clone();
        parts[name] = se_mcp::starting_value(name);
        let Some(id) = created(&mut state, &parts) else {
            continue;
        };
        let full = {
            let entity = se_command::entity_by_id(&mut state.engine.world, EntityId(id));
            let all = entity.ok().and_then(|e| {
                (state.engine.registry)
                    .serialize_entity(&state.engine.world, e)
                    .ok()
            });
            all.and_then(|mut a| a.remove(name.as_str()))
        };
        let _ = state.run_tool("delete_entity", json!({ "id": id, "confirm": true }));
        let Some(full) = full else { continue };
        let mut paths = Vec::new();
        numbers(&full, "", &mut paths);
        for path in paths {
            for absurd in ABSURD {
                let mut value = full.clone();
                let Some(slot) = value.pointer_mut(&path) else {
                    continue;
                };
                // Un entier reste un entier : sinon le composant le refuse d'avance.
                *slot = if slot.is_f64() {
                    json!(absurd)
                } else {
                    json!(*absurd as i64)
                };
                let mut parts = base.clone();
                parts[name] = value;
                // Un manque de mémoire ferme le programme sans rien dire : le dernier essai reste lisible.
                if with_images() {
                    eprintln!("essai : {name}{path} = {absurd:e}");
                }
                let begun = Instant::now();
                let done = catch_unwind(AssertUnwindSafe(|| {
                    let Some(id) = created(&mut state, &parts) else {
                        return;
                    };
                    state.engine.run_ticks(2);
                    draw(&mut state);
                    let _ = state.run_tool("delete_entity", json!({ "id": id, "confirm": true }));
                    state.engine.run_ticks(1);
                }));
                let mut wrong: Vec<String> = (state.engine.take_new_faults().iter())
                    .map(ToString::to_string)
                    .collect();
                if done.is_err() {
                    wrong.push("plantage".to_owned());
                }
                if begun.elapsed() > slow() {
                    wrong.push(format!("{:?} pour trois ticks", begun.elapsed()));
                }
                if !wrong.is_empty() {
                    problems.push(format!("{name}{path} = {absurd:e} : {}", wrong.join(" ; ")));
                    eprintln!("{}", problems.last().unwrap());
                    state = game(&dir);
                }
            }
        }
    }
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Objets complets : plusieurs composants y dépendent les uns des autres.
fn wishes() -> Vec<(&'static str, Value)> {
    let at = [0.0, 1.5, 0.0];
    let mut all = vec![
        (
            "sea_create",
            json!({ "position": [0.0, -1.0, 0.0], "size": [60.0, 60.0], "wind": 9.0 }),
        ),
        (
            "machine_create",
            json!({ "what": "un moulin à eau qui fait tourner une scie", "position": at }),
        ),
        (
            "machine_create",
            json!({ "what": "une grue", "position": at }),
        ),
        (
            "animals_scene",
            json!({ "phrase": "deux moutons et un loup", "x": 0.0, "z": 0.0 }),
        ),
        (
            "rope_create",
            json!({ "length": 4.0, "from": [0.0, 5.0, 0.0], "to": [3.0, 5.0, 0.0] }),
        ),
        (
            "bridge_create",
            json!({ "from": [-8.0, 4.0, 0.0], "to": [8.0, 4.0, 0.0], "kind": "footbridge" }),
        ),
        (
            "fire_create",
            json!({ "text": "un feu de camp", "position": at }),
        ),
        (
            "wind_cloth",
            json!({ "position": [0.0, 4.0, 0.0], "fabric": "soie" }),
        ),
        (
            "liquid_pour",
            json!({ "position": [0.0, 3.0, 0.0], "liters": 5.0, "liquid": "water" }),
        ),
        ("character_create", json!({ "position": at, "seed": 3 })),
        (
            "add_weather",
            json!({ "kind": "storm", "x": 0.0, "z": 0.0 }),
        ),
        (
            "crowd_spawn",
            json!({ "count": 3, "min": [-5.0, -5.0], "max": [5.0, 5.0] }),
        ),
        (
            "vehicle_engine",
            json!({ "describe": "un V8 6,2 L avec double sortie sport", "position": at }),
        ),
        (
            "vehicle_spawn",
            json!({ "preset": "berline", "position": at }),
        ),
    ];
    for kind in ["car", "moto", "boat", "plane", "horse", "helicopter"] {
        all.push((
            "vehicle_spawn",
            json!({ "kind": kind, "position": at, "bot": true }),
        ));
    }
    for kind in ["door", "crane", "rope"] {
        all.push((
            "mechanism_create",
            json!({ "kind": kind, "position": at, "from": [0.0, 4.0, 0.0], "to": [6.0, 4.0, 0.0] }),
        ));
    }
    for kind in ["spot", "panel", "sun"] {
        all.push(("light_add", json!({ "kind": kind, "position": at })));
    }
    all
}

fn scene(state: &mut EditorState) -> serde_json::Map<String, Value> {
    let all: Vec<_> = (state
        .engine
        .world
        .query::<(se_ecs::entity::Entity, &EntityId)>())
    .iter(&state.engine.world)
    .map(|(e, id)| (e, id.0))
    .collect();
    let mut out = serde_json::Map::new();
    for (entity, id) in all {
        if let Ok(parts) = (state.engine.registry).serialize_entity(&state.engine.world, entity) {
            out.insert(id.to_string(), parts.into_iter().collect());
        }
    }
    out
}

#[test]
fn no_setting_breaks_a_finished_object() {
    let dir = std::env::temp_dir().join(format!("se_absurde_complet_{}", std::process::id()));
    let only = std::env::var("SE_COMPOSANT").ok();
    let mut state = game(&dir);
    let mut seen = BTreeSet::new();
    let mut problems = Vec::new();
    let wanted = std::env::var("SE_OBJET").ok();
    for (tool, args) in wishes() {
        if wanted.as_ref().is_some_and(|w| w != tool) {
            continue;
        }
        let build = |state: &mut EditorState| {
            let before = scene(state);
            if tool == "crowd_spawn" {
                let _ = state.run_tool(
                    "nav_build",
                    json!({ "min": [-9.0, -9.0], "max": [9.0, 9.0] }),
                );
            }
            let _ = state.run_tool(tool, args.clone());
            state.engine.run_ticks(2);
            let mut after = scene(state);
            after.retain(|id, _| !before.contains_key(id));
            after
        };
        let mut made = build(&mut state);
        let tries: Vec<(String, String, String)> = (made.iter())
            .flat_map(|(id, parts)| {
                let parts = parts.as_object().cloned().unwrap_or_default();
                parts.into_iter().flat_map(move |(name, value)| {
                    let mut paths = Vec::new();
                    numbers(&value, "", &mut paths);
                    let id = id.clone();
                    (paths.into_iter()).map(move |path| (id.clone(), name.clone(), path))
                })
            })
            .filter(|(_, name, path)| {
                only.as_ref().is_none_or(|o| o == name) && seen.insert((name.clone(), path.clone()))
            })
            .collect();
        for (id, name, path) in tries {
            for absurd in [-1.0, 0.0, 1e9] {
                let Some(full) = made.get(&id).and_then(|p| p.get(&name)).cloned() else {
                    continue;
                };
                let mut value = full.clone();
                let Some(slot) = value.pointer_mut(&path) else {
                    continue;
                };
                *slot = if slot.is_f64() {
                    json!(absurd)
                } else {
                    json!(absurd as i64)
                };
                let number: u64 = id.parse().unwrap();
                let set = |state: &mut EditorState, value: Value| {
                    let args = json!({ "id": number, "name": name, "value": value });
                    state.run_tool("set_component", args).is_ok()
                };
                // Un manque de mémoire ferme le programme sans rien dire : le dernier essai reste lisible.
                if with_images() {
                    eprintln!("essai : {name}{path} = {absurd:e}");
                }
                let begun = Instant::now();
                let done = catch_unwind(AssertUnwindSafe(|| {
                    if set(&mut state, value) {
                        state.engine.run_ticks(2);
                        draw(&mut state);
                        // L'erreur corrigée, tout repart.
                        set(&mut state, full);
                        state.engine.run_ticks(1);
                    }
                }));
                let mut wrong: Vec<String> = (state.engine.take_new_faults().iter())
                    .map(ToString::to_string)
                    .collect();
                if done.is_err() {
                    wrong.push("plantage".to_owned());
                }
                if begun.elapsed() > 2 * slow() {
                    wrong.push(format!("{:?} pour trois ticks", begun.elapsed()));
                }
                if !wrong.is_empty() {
                    problems.push(format!(
                        "{tool}, {name}{path} = {absurd:e} : {}",
                        wrong.join(" ; ")
                    ));
                    eprintln!("{}", problems.last().unwrap());
                    state = game(&dir);
                    made = build(&mut state);
                }
            }
        }
        state = game(&dir);
    }
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
