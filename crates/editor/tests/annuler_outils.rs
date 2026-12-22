//! Ce qu'une IA change dans la scène s'annule et se rétablit exactement, quel que soit l'outil.
//! Chaque outil MCP est essayé avec des arguments tirés au hasard d'après son schéma.
//!
//! `SE_OUTIL=<nom>` limite à un outil, `SE_CHASSE_SUITES=<n>` essaie `n` appels par outil,
//! `SE_CHASSE_GRAINE=<n>` en rejoue un, `SE_EXTREMES_VERBEUX=1` écrit chaque appel réussi.

#![allow(clippy::unwrap_used)]

#[path = "commun/hasard.rs"]
mod hasard;

use std::path::{Path, PathBuf};
use std::time::Instant;

use editor::state::{EditorState, PlayMode};
use hasard::{Rng, gaps_beyond, seeds, shot};
use serde_json::{Map, Value, json};

/// Programmes, réseau, longs calculs, outils qui annulent, ou qui créent un projet dans les
/// documents de la personne.
const SKIPPED: &[&str] = &[
    "backup_now",
    "build_game",
    "build_web",
    "build_android",
    "collab_host",
    "collab_join",
    "compare_with_reference",
    "deploy_server",
    "list_backups",
    "redo",
    "run_blender_script",
    "screenshot_path_traced",
    "create_project",
    "test_panic",
    "tutorial_start",
    "undo",
];

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Mots cités dans une description : `mot`, « mot », "mot".
fn quoted(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (open, close) in [('`', '`'), ('«', '»'), ('"', '"')] {
        let mut rest = text;
        while let Some(i) = rest.find(open) {
            rest = &rest[i + open.len_utf8()..];
            let Some(j) = rest.find(close) else { break };
            let word = rest[..j].trim();
            if !word.is_empty() && word.len() < 60 {
                out.push(word.to_owned());
            }
            rest = &rest[j + close.len_utf8()..];
        }
    }
    out
}

fn guess(name: &str, schema: &Value, ids: &[u64], rng: &mut Rng) -> Value {
    if let Some(all) = schema["enum"].as_array().filter(|a| !a.is_empty()) {
        return all[rng.below(all.len())].clone();
    }
    let kind = match &schema["type"] {
        Value::Array(kinds) => kinds.first().and_then(Value::as_str).unwrap_or("object"),
        other => other.as_str().unwrap_or("object"),
    };
    let entity = [
        "id", "entity", "target", "parent", "vehicle", "object", "a", "b", "from", "to",
    ];
    match kind {
        "integer" if entity.contains(&name) || name.ends_with("id") || name.ends_with("ids") => {
            json!(ids[rng.below(ids.len())])
        }
        "integer" | "number" => {
            let low = schema["minimum"].as_f64().unwrap_or(0.0);
            let high = schema["maximum"].as_f64().unwrap_or(low + 10.0);
            let v = low + (high - low) * [0.0, 0.1, 0.3, 0.5][rng.below(4)];
            if kind == "integer" {
                json!(v.ceil() as i64)
            } else {
                json!(v)
            }
        }
        "boolean" => json!(rng.below(2) == 0),
        "string" => {
            let mut words = quoted(schema["description"].as_str().unwrap_or_default());
            words.push("essai".to_owned());
            if name.contains("model") {
                words.push("@cube".to_owned());
            }
            json!(words[rng.below(words.len())])
        }
        "array" => {
            let count = schema["minItems"].as_u64().unwrap_or(3);
            (0..count)
                .map(|_| guess(name, &schema["items"], ids, rng))
                .collect()
        }
        _ => arguments(schema, ids, rng),
    }
}

fn arguments(schema: &Value, ids: &[u64], rng: &mut Rng) -> Value {
    let required = schema["required"].as_array().cloned().unwrap_or_default();
    let mut out = Map::new();
    if let Some(props) = schema["properties"].as_object() {
        for (k, v) in props {
            if k == "confirm" {
                out.insert(k.clone(), json!(true));
            } else if required.iter().any(|r| r == k) || rng.below(3) == 0 {
                out.insert(k.clone(), guess(k, v, ids, rng));
            }
        }
    }
    out.into()
}

fn open(dir: &Path) -> EditorState {
    let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.open_scene(&dir.join("assets/scenes/essai.sescene"));
    state
}

const PARTS: usize = 4;

#[test]
fn every_tool_undoes_what_it_did_1() {
    check_part(0);
}

#[test]
fn every_tool_undoes_what_it_did_2() {
    check_part(1);
}

#[test]
fn every_tool_undoes_what_it_did_3() {
    check_part(2);
}

#[test]
fn every_tool_undoes_what_it_did_4() {
    check_part(3);
}

fn check_part(part: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir: PathBuf =
        std::env::temp_dir().join(format!("se_annuler_{part}_{}", std::process::id()));
    for name in [
        "scenes",
        "resources",
        "sprites",
        "scripts",
        "models",
        "i18n",
    ] {
        let from = root.join("assets").join(name);
        if from.is_dir() {
            copy_dir(&from, &dir.join("assets").join(name));
        }
    }
    let solid = |id: u64, name: &str, x: f64| {
        json!({ "id": id, "components": { "Name": name,
            "Transform3d": { "translation": [x, 1.0, 0.0] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            "RigidBody3d": { "kind": "dynamic" } } })
    };
    let mut child = solid(4, "enfant", 1.0);
    child["components"]["Parent"] = json!({ "id": 1 });
    let scene = json!({ "version": 1, "entities": [
        solid(1, "caisse", 0.0),
        solid(2, "essai", 3.0),
        { "id": 3, "components": { "Name": "sprite",
            "Transform": { "translation": [2.0, 0.0] },
            "Sprite": { "image": "@white" } } },
        child,
        { "id": 5, "components": { "Name": "dossier" } },
    ]});
    std::fs::write(dir.join("assets/scenes/essai.sescene"), scene.to_string()).unwrap();

    let only = std::env::var("SE_OUTIL").ok();
    let verbose = std::env::var_os("SE_EXTREMES_VERBEUX").is_some();
    let mut state = open(&dir);
    let mut problems = Vec::new();
    let mut changed = std::collections::BTreeSet::new();
    let tools = se_mcp::all_tools(&state.engine.world);
    for tool in tools.into_iter().skip(part).step_by(PARTS) {
        if SKIPPED.contains(&tool.name) || only.as_ref().is_some_and(|o| o != tool.name) {
            continue;
        }
        let start = Instant::now();
        for seed in seeds(12) {
            // Un outil qui dessine est lent sans carte graphique.
            if only.is_none() && start.elapsed().as_secs_f32() > 1.0 {
                break;
            }
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let ids: Vec<u64> = se_command::existing_ids(&mut state.engine.world)
                .iter()
                .map(|id| id.0)
                .collect();
            let args = arguments(&tool.schema, &ids, &mut rng);
            let file = state.scene_path.clone();
            let before = shot(&mut state);
            let steps = state.history.undo_len();
            let done = state.run_tool(tool.name, args.clone());
            // Une partie lancée n'est pas une modification de la scène.
            let elsewhere = state.mode() != PlayMode::Edit || state.scene_path != file;
            let after = shot(&mut state);
            let shown: String = format!("{} {args}", tool.name).chars().take(400).collect();
            if elsewhere || after == before {
                if elsewhere || state.history.undo_len() != steps {
                    state = open(&dir);
                }
                continue;
            }
            if verbose {
                eprintln!("> {shown}");
            }
            changed.insert(tool.name);
            if tool.permission == se_mcp::Permission::Read {
                problems.push(format!("une lecture change la scène : {shown}"));
                state = open(&dir);
                break;
            }
            let mut say = |what: &str, a: &Value, b: &Value| {
                let mut found = Vec::new();
                gaps_beyond(a, b, 1e-4, "", &mut found);
                if !found.is_empty() {
                    let found = found.join("\n    ").chars().take(700).collect::<String>();
                    problems.push(format!("{what} : graine {seed}, {shown}\n    {found}"));
                }
                found.is_empty()
            };
            let mut exact = if let Err(e) = &done {
                say(
                    &format!("refusé ({e:.120}) mais la scène a changé"),
                    &before,
                    &after,
                )
            } else if state.history.undo_len() <= steps {
                say("ne s'annule pas", &before, &after)
            } else {
                true
            };
            if exact {
                let grown = state.history.undo_len() - steps;
                for _ in 0..grown {
                    state.undo();
                }
                exact = say("annuler", &before, &shot(&mut state));
                for _ in 0..grown {
                    state.redo();
                }
                exact &= say("rétablir", &after, &shot(&mut state));
            }
            state = open(&dir);
            if !exact {
                break;
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("{} outils ont changé la scène : {changed:?}", changed.len());
    assert!(
        only.is_some() || seeds(12).count() < 12 || changed.len() > 8,
        "{changed:?}"
    );
    assert!(
        problems.is_empty(),
        "{} défaut(s)\n{}",
        problems.len(),
        problems.join("\n")
    );
}
