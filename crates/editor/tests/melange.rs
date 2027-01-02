//! Tout dans la même scène : une IA crée au hasard mer, animaux, machines, feu, véhicules,
//! cordes, arbres…, le jeu tourne entre deux demandes, des objets s'en vont, la partie démarre
//! et s'arrête. Aucun système ne tombe, aucune position ne se perd, et tout annuler vide la scène.
//!
//! `SE_CHASSE_GRAINE=<n>` rejoue une suite, `SE_CHASSE_SUITES=<n>` en essaie davantage,
//! `SE_MELANGE_GESTES=<n>` les allonge, `SE_MELANGE_VERBEUX=1` écrit chaque geste et sa durée.

#![allow(clippy::unwrap_used)]

#[path = "commun/hasard.rs"]
mod hasard;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use editor::state::{EditorState, PlayMode};
use hasard::{Rng, gaps_beyond, seeds, shot};
use serde_json::{Value, json};

fn pick<'a>(rng: &mut Rng, list: &[&'a str]) -> &'a str {
    list[rng.below(list.len())]
}

fn meters(rng: &mut Rng, half: usize) -> f64 {
    rng.below(2 * half * 10) as f64 / 10.0 - half as f64
}

/// Une demande plausible, près du centre pour que tout se rencontre.
fn wish(rng: &mut Rng) -> (&'static str, Value) {
    let (x, z) = (meters(rng, 20), meters(rng, 20));
    let y = rng.below(60) as f64 / 10.0;
    let at = json!([x, y, z]);
    match rng.below(30) {
        0 => (
            "sea_create",
            json!({ "position": [x, -1.0, z], "size": [120.0, 120.0], "wind": 9.0 }),
        ),
        1 => {
            let machine = pick(
                rng,
                &[
                    "un moulin à eau qui fait tourner une scie",
                    "un moteur électrique et un treuil",
                    "une grue",
                    "une horloge",
                ],
            );
            ("machine_create", json!({ "what": machine, "position": at }))
        }
        2 => {
            let herd = pick(
                rng,
                &[
                    "trois cerfs craintifs",
                    "quatre moutons et un loup",
                    "un vol de 30 mouettes",
                    "deux gloutons rouges de 2 m et 300 kg à six pattes",
                ],
            );
            ("animals_scene", json!({ "phrase": herd, "x": x, "z": z }))
        }
        3 => {
            let kind = pick(rng, &["rope", "chain", "bungee", "steel_cable"]);
            (
                "rope_create",
                json!({ "kind": kind, "length": 4.0, "from": [x, 5.0, z], "to": [x + 3.0, 5.0, z] }),
            )
        }
        4 => (
            "bridge_create",
            json!({ "from": [x - 12.0, 4.0, z], "to": [x + 12.0, 4.0, z], "kind": "footbridge" }),
        ),
        5 => {
            let fire = pick(
                rng,
                &[
                    "un feu de camp",
                    "une explosion",
                    "une torche",
                    "de la fumée noire",
                ],
            );
            ("fire_create", json!({ "text": fire, "position": at }))
        }
        6 | 7 => {
            let kind = pick(
                rng,
                &["car", "moto", "boat", "plane", "horse", "helicopter"],
            );
            (
                "vehicle_spawn",
                json!({ "kind": kind, "position": at, "bot": rng.below(2) == 0 }),
            )
        }
        8 => {
            let preset = pick(rng, &["berline", "citadine", "sportive", "tout_terrain"]);
            ("vehicle_spawn", json!({ "preset": preset, "position": at }))
        }
        9 => {
            let fabric = pick(rng, &["jersey", "soie", "cuir"]);
            (
                "wind_cloth",
                json!({ "position": [x, 4.0, z], "fabric": fabric }),
            )
        }
        10 => {
            let liquid = pick(rng, &["water", "honey", "oil", "lava"]);
            (
                "liquid_pour",
                json!({ "position": [x, 3.0, z], "liters": 20.0, "liquid": liquid }),
            )
        }
        11 => (
            "character_create",
            json!({ "position": at, "seed": rng.below(99) }),
        ),
        12 => {
            let kind = pick(rng, &["shower", "storm", "front"]);
            ("add_weather", json!({ "kind": kind, "x": x, "z": z }))
        }
        13 => {
            let tree = pick(
                rng,
                &[
                    "un vieux sapin enneigé",
                    "un jeune bouleau penché par le vent",
                ],
            );
            (
                "trees_forest",
                json!({ "phrases": [tree], "count": 20, "x": x, "z": z, "width": 30.0, "length": 30.0, "variants": 1 }),
            )
        }
        14 => (
            "crowd_spawn",
            json!({ "count": 30, "min": [-15.0, -15.0], "max": [15.0, 15.0] }),
        ),
        15 => {
            let kind = pick(rng, &["door", "rope_bridge", "crane", "rope"]);
            (
                "mechanism_create",
                json!({ "kind": kind, "position": at, "from": [x, 4.0, z], "to": [x + 8.0, 4.0, z] }),
            )
        }
        16 => {
            let kind = pick(rng, &["point", "spot", "panel", "tube", "sun"]);
            ("light_add", json!({ "kind": kind, "position": at }))
        }
        17 => ("make_it_rain", json!({ "thunder": true, "x": x, "z": z })),
        18 => (
            "vehicle_engine",
            json!({ "describe": "un V8 6,2 L avec double sortie sport", "position": at }),
        ),
        _ => {
            let model = pick(rng, &["@cube", "@sphere", "@cylinder"]);
            let mut parts = json!({
                "Transform3d": { "translation": at, "scale": [1.0, 1.0, 1.0] },
                "Model3d": { "model": model },
                "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            });
            if rng.below(3) > 0 {
                parts["RigidBody3d"] = json!({ "kind": "dynamic" });
            }
            (
                "create_entity",
                json!({ "name": "caisse", "components": parts }),
            )
        }
    }
}

fn ids(state: &mut EditorState) -> Vec<u64> {
    let scene = shot(state);
    let list = scene.as_object().unwrap();
    list.keys().filter_map(|id| id.parse().ok()).collect()
}

/// Un geste ; rend ce qui a été fait.
fn gesture(state: &mut EditorState, rng: &mut Rng, components: &[(String, Value)]) -> String {
    let roll = rng.below(100);
    let call = |state: &mut EditorState, tool: &str, args: Value| {
        let shown = format!("{tool} {args:.300}");
        match state.run_tool(tool, args) {
            Ok(_) => shown,
            Err(e) => format!("{shown} : refusé, {e:.200}"),
        }
    };
    let target = |state: &mut EditorState, rng: &mut Rng| {
        let ids = ids(state);
        (!ids.is_empty()).then(|| ids[rng.below(ids.len())])
    };
    let done = match roll {
        0..=54 => {
            let (tool, args) = wish(rng);
            if tool == "crowd_spawn" {
                let _ = state.run_tool(
                    "nav_build",
                    json!({ "min": [-15.0, -15.0], "max": [15.0, 15.0] }),
                );
            }
            call(state, tool, args)
        }
        55..=62 => match target(state, rng) {
            Some(id) => call(state, "delete_entity", json!({ "id": id, "confirm": true })),
            None => "rien à supprimer".to_owned(),
        },
        63..=70 => match target(state, rng) {
            Some(id) => {
                let to = [meters(rng, 20), rng.below(8) as f64, meters(rng, 20)];
                let size = [0.2, 1.0, 1.0, 3.0][rng.below(4)];
                let value = json!({ "translation": to, "scale": [size, size, size] });
                call(
                    state,
                    "set_component",
                    json!({ "id": id, "name": "Transform3d", "value": value }),
                )
            }
            None => "rien à déplacer".to_owned(),
        },
        71..=82 => match target(state, rng) {
            Some(id) => {
                let (name, value) = &components[rng.below(components.len())];
                call(
                    state,
                    "set_component",
                    json!({ "id": id, "name": name, "value": value }),
                )
            }
            None => "rien à changer".to_owned(),
        },
        83..=87 if state.mode() == PlayMode::Edit => {
            state.play();
            "jouer".to_owned()
        }
        83..=87 => {
            state.stop();
            "arrêter".to_owned()
        }
        88..=92 => {
            state.undo();
            "annuler".to_owned()
        }
        93..=95 => {
            state.redo();
            "rétablir".to_owned()
        }
        _ => {
            if state.mode() != PlayMode::Edit {
                state.stop();
            }
            state.save_scene();
            let path = state.scene_path.clone();
            match path {
                Some(path) => state.open_scene(&path),
                None => return "pas de fichier".to_owned(),
            }
            "enregistrer et rouvrir".to_owned()
        }
    };
    let ticks = [1, 3, 10][rng.below(3)];
    state.engine.run_ticks(ticks);
    format!("{done} ; {ticks} ticks")
}

/// Une position qui n'est plus un nombre : JSON l'écrit `null`.
fn lost(scene: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for (id, parts) in scene.as_object().unwrap() {
        for name in ["Transform", "Transform3d"] {
            let t = &parts[name];
            if !t.is_null() && t.to_string().contains("null") {
                out.push(format!("{id} {name} {t}"));
            }
        }
    }
    out
}

#[test]
fn everything_in_one_scene_never_breaks() {
    let gestures = std::env::var("SE_MELANGE_GESTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(25);
    let verbose = std::env::var_os("SE_MELANGE_VERBEUX").is_some();
    let mut problems = Vec::new();
    for seed in seeds(2) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let dir = std::env::temp_dir().join(format!("se_melange_{}_{seed}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
        state.recent_file = dir.join("projets.json");
        state.projects_dir = dir.clone();
        state
            .create_project("Mélange", &dir, "collecte-3d")
            .unwrap();
        let names = state.engine.registry.names();
        let components: Vec<(String, Value)> = (names.into_iter())
            .map(|n| (n.to_owned(), se_mcp::starting_value(n)))
            .collect();
        let mut trail: Vec<String> = Vec::new();
        for n in 0..gestures {
            let begun = Instant::now();
            let done = catch_unwind(AssertUnwindSafe(|| {
                gesture(&mut state, &mut rng, &components)
            }));
            let took = begun.elapsed();
            let mut wrong: Vec<String> = (state.engine.take_new_faults().iter())
                .map(ToString::to_string)
                .collect();
            match done {
                Ok(what) => {
                    if verbose {
                        eprintln!("[{seed}/{n}] {} ms {what}", took.as_millis());
                    }
                    trail.push(what);
                    wrong.extend(lost(&shot(&mut state)));
                }
                Err(_) => wrong.push("plantage pendant le geste suivant".to_owned()),
            }
            if !wrong.is_empty() {
                let last = trail.len().saturating_sub(15);
                problems.push(format!(
                    "graine {seed}, geste {n} : {}\n    {}",
                    wrong.join("\n"),
                    trail[last..].join("\n    ")
                ));
                break;
            }
        }
        if problems.is_empty() {
            if state.mode() != PlayMode::Edit {
                state.stop();
            }
            let end = shot(&mut state);
            let steps = state.history.undo_len();
            while state.history.undo_len() > 0 {
                let left = state.history.undo_len();
                state.undo();
                if state.history.undo_len() >= left {
                    problems.push(format!("graine {seed} : annulation bloquée à {left}"));
                    break;
                }
            }
            for _ in 0..steps {
                state.redo();
            }
            let mut found = Vec::new();
            gaps_beyond(&end, &shot(&mut state), 1e-3, "", &mut found);
            if !found.is_empty() {
                problems.push(format!(
                    "graine {seed}, annuler puis rétablir : {}",
                    found.join("\n")
                ));
            }
        }
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
