//! Projets abîmés : quel que soit l'état du fichier, l'éditeur l'ouvre ou explique pourquoi il
//! ne peut pas ; il ne plante pas, ne se fige pas et ne perd pas la scène ouverte.
//!
//! `SE_CHASSE_GRAINE=<n>` rejoue un cas, `SE_CHASSE_SUITES=<n>` en essaie davantage.

#![allow(clippy::unwrap_used)]

#[path = "commun/hasard.rs"]
mod hasard;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use editor::state::{EditorState, Severity};
use hasard::{Rng, gaps_beyond, seeds, shot};
use serde_json::{Value, json};

fn scenes(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scenes(&path, out);
        } else if path.extension().is_some_and(|e| e == "sescene") {
            out.push(path);
        }
    }
    out.sort();
}

/// Toutes les valeurs simples d'un document.
fn leaves(value: &Value, path: String, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                leaves(
                    v,
                    format!("{path}/{}", k.replace('~', "~0").replace('/', "~1")),
                    out,
                );
            }
        }
        Value::Array(list) => {
            for (i, v) in list.iter().enumerate() {
                leaves(v, format!("{path}/{i}"), out);
            }
        }
        _ => out.push(path),
    }
}

/// Un accident sur le texte ou sur une valeur.
fn damage(text: &str, rng: &mut Rng) -> (String, Vec<u8>) {
    match rng.below(12) {
        0 => {
            let at = rng.below(text.len());
            (format!("coupé à {at}"), text.as_bytes()[..at].to_vec())
        }
        1 => {
            let mut bytes = text.as_bytes().to_vec();
            let at = rng.below(bytes.len());
            bytes[at] = u8::try_from(rng.below(256)).unwrap();
            (format!("octet {at} changé en {}", bytes[at]), bytes)
        }
        _ => {
            let mut scene: Value = serde_json::from_str(text).unwrap();
            let mut all = Vec::new();
            leaves(&scene, String::new(), &mut all);
            let path = all[rng.below(all.len())].clone();
            let place = scene.pointer_mut(&path).unwrap();
            let new = match place {
                Value::Number(_) => {
                    let odd = [
                        json!(0),
                        json!(-1),
                        json!(1e38),
                        json!(-1e38),
                        json!(1e-38),
                        json!(4_294_967_295_u32),
                        json!(1e6),
                        json!("deux"),
                        Value::Null,
                    ];
                    odd[rng.below(odd.len())].clone()
                }
                Value::Bool(b) => json!(!*b),
                _ => {
                    let odd = [
                        json!(""),
                        json!("../../introuvable"),
                        json!("é\u{0}"),
                        json!(3),
                    ];
                    odd[rng.below(odd.len())].clone()
                }
            };
            let what = format!("{path} : {place} devient {new}");
            *place = new;
            (what, scene.to_string().into_bytes())
        }
    }
}

#[test]
fn a_damaged_scene_never_breaks_the_editor() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    scenes(&root.join("assets"), &mut files);
    scenes(&root.join("examples"), &mut files);
    let panics = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&panics);
    std::panic::set_hook(Box::new(move |info| {
        eprintln!("{info}");
        if let Ok(mut list) = seen.lock() {
            list.push(info.to_string());
        }
    }));
    let dir = std::env::temp_dir().join(format!("se_abime_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut problems = Vec::new();
    for seed in seeds(60) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let file = &files[rng.below(files.len())];
        let assets = file
            .ancestors()
            .find(|p| p.file_name().is_some_and(|n| n == "assets"))
            .unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        let (what, bytes) = damage(&text, &mut rng);
        let what = format!(
            "graine {seed}, {} : {what}",
            file.file_name().unwrap().display()
        );
        println!("{what}");
        let broken = dir.join("abime.sescene");
        std::fs::write(&broken, bytes).unwrap();

        let start = Instant::now();
        let mut state = EditorState::new(assets, dir.join("mcp.toml")).unwrap();
        state.open_scene(file);
        let good = shot(&mut state);
        state.open_scene(&broken);
        if state.scene_path.as_deref() == Some(broken.as_path()) {
            let opened = shot(&mut state);
            state.play();
            state.step(40);
            state.stop();
            let mut found = Vec::new();
            gaps_beyond(&opened, &shot(&mut state), 0.0, "", &mut found);
            // Les numéros changent en rouvrant : on compare les fichiers.
            let mut saved = || -> Value {
                // Sans passer par le projet : son `.seproj` serait daté.
                state.engine.save_scene(&broken).unwrap();
                let text = std::fs::read_to_string(&broken).unwrap();
                state.open_scene(&broken);
                serde_json::from_str(&text).unwrap()
            };
            let (first, second) = (saved(), saved());
            gaps_beyond(&first, &second, 1e-4, "", &mut found);
            if !found.is_empty() {
                problems.push(format!("{what}\n  {}", found.join("\n  ")));
            }
        } else {
            let told = state
                .console
                .iter()
                .any(|l| l.severity == Severity::Error && l.text.contains("abime.sescene"));
            if !told {
                problems.push(format!("{what}\n  refusée sans nommer le fichier"));
            }
            if shot(&mut state) != good {
                problems.push(format!("{what}\n  la scène ouverte a changé"));
            }
        }
        let list = std::mem::take(&mut *panics.lock().unwrap());
        problems.extend(list.iter().map(|p| format!("{what}\n  plantage : {p}")));
        let took = start.elapsed().as_secs_f32();
        if took > 20.0 {
            problems.push(format!("{what}\n  {took:.0} s"));
        }
    }
    let _ = std::panic::take_hook();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Un fichier retouché dans le Bloc-notes de Windows commence par une marque invisible.
#[test]
fn a_project_saved_by_notepad_still_opens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pong");
    let dir = std::env::temp_dir().join(format!("se_bloc_notes_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("assets/scenes")).unwrap();
    std::fs::create_dir_all(dir.join("assets/scripts")).unwrap();
    let mut names = vec![
        "pong.seproj".to_owned(),
        "assets/scenes/pong.sescene".to_owned(),
    ];
    for entry in std::fs::read_dir(root.join("assets/scripts")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".luau") {
            names.push(format!("assets/scripts/{name}"));
        }
    }
    assert!(names.len() > 2);
    for name in &names {
        let text = std::fs::read_to_string(root.join(name)).unwrap();
        let text = format!("\u{feff}{}", text.replace('\n', "\r\n"));
        std::fs::write(dir.join(name), text).unwrap();
    }
    let mut state = EditorState::new(&dir, dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("recents.toml");
    state.open_project(&dir).unwrap();
    state.play();
    state.step(20);
    state.stop();
    let errors: Vec<_> = state
        .console
        .iter()
        .filter(|l| l.severity == Severity::Error)
        .map(|l| l.text.clone())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(state.scene_path.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Des milliers d'objets attachés, en file ou en étoile : rien ne déborde ni ne traîne.
#[test]
fn thousands_of_attached_objects_stay_usable() {
    let dir = std::env::temp_dir().join(format!("se_immense_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut slow = Vec::new();
    for (shape, count) in [("file", 5_000_u64), ("étoile", 20_000)] {
        let entities: Vec<Value> = (1..=count)
            .map(|id| {
                let parent = if shape == "file" { id - 1 } else { 1 };
                let mut entity = json!({
                    "id": id,
                    "components": { "Transform3d": { "translation": [id % 100, 0, id / 100] } }
                });
                if id > 1 {
                    entity["components"]["Parent"] = json!({ "id": parent });
                }
                entity
            })
            .collect();
        let path = dir.join("immense.sescene");
        std::fs::write(
            &path,
            json!({ "version": se_core::SCENE_VERSION, "entities": entities }).to_string(),
        )
        .unwrap();
        let mut state = EditorState::new(&dir, dir.join("mcp.toml")).unwrap();
        let mut timed = |what: &str, state: &mut EditorState, act: &dyn Fn(&mut EditorState)| {
            let start = Instant::now();
            act(state);
            let took = start.elapsed().as_secs_f32();
            println!("{shape}, {what} : {took:.2} s");
            if took > 5.0 {
                slow.push(format!("{shape}, {what} : {took:.1} s"));
            }
        };
        timed("ouvrir", &mut state, &|s| s.open_scene(&path));
        let before = shot(&mut state);
        assert_eq!(before.as_object().unwrap().len() as u64, count);
        let first = se_command::existing_ids(&mut state.engine.world)[0];
        timed("déplacer la racine", &mut state, &|s| {
            let value = json!({ "translation": [0.0, 9.0, 0.0] });
            s.run_tool(
                "set_component",
                json!({ "id": first, "name": "Transform3d", "value": value }),
            )
            .unwrap();
        });
        timed("annuler", &mut state, &EditorState::undo);
        let mut found = Vec::new();
        gaps_beyond(&before, &shot(&mut state), 1e-3, "", &mut found);
        timed("jouer", &mut state, &|s| {
            s.play();
            s.step(5);
        });
        timed("arrêter", &mut state, &EditorState::stop);
        timed("supprimer tout", &mut state, &|s| {
            s.run_tool("delete_entity", json!({ "id": first, "confirm": true }))
                .unwrap();
        });
        assert!(se_command::existing_ids(&mut state.engine.world).is_empty());
        timed("remettre", &mut state, &EditorState::undo);
        gaps_beyond(&before, &shot(&mut state), 1e-3, "", &mut found);
        timed("enregistrer", &mut state, &EditorState::save_scene);
        assert!(found.is_empty(), "{shape} : {}", found.join("\n"));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(slow.is_empty(), "\n{}", slow.join("\n"));
}
