//! Chasse aux défauts : ce que l'éditeur promet reste vrai sur toutes les scènes livrées et
//! après de longues suites de modifications au hasard.
//!
//! `SE_CHASSE_SCENE=<partie du nom>` limite à une scène ; `SE_CHASSE_GRAINE=<n>` rejoue une
//! suite, `SE_CHASSE_SUITES=<n>` en essaie davantage.

#![allow(clippy::unwrap_used)]

#[path = "commun/hasard.rs"]
mod hasard;

use std::path::{Path, PathBuf};

use editor::state::{EditorState, Severity};
use hasard::{Rng, edit, gaps, gaps_beyond, seeds, shot};
use serde_json::Value;

fn scenes(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            scenes(&path, out);
        } else if path.extension().is_some_and(|e| e == "sescene") {
            out.push(path);
        }
    }
}

fn errors(state: &EditorState) -> Vec<String> {
    let lines = state.console.iter();
    lines
        .filter(|l| l.severity == Severity::Error)
        .map(|l| l.text.clone())
        .collect()
}

#[test]
fn every_scene_plays_the_same_after_stop() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let only = std::env::var("SE_CHASSE_SCENE").ok();
    let dir = std::env::temp_dir().join(format!("se_chasse_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    scenes(&root.join("assets"), &mut files);
    scenes(&root.join("examples"), &mut files);
    let mut problems = Vec::new();
    let mut played = 0;
    for file in files {
        let name = file.strip_prefix(&root).unwrap().display().to_string();
        if only.as_ref().is_some_and(|o| !name.contains(o)) {
            continue;
        }
        let assets = file
            .ancestors()
            .find(|p| p.file_name().is_some_and(|n| n == "assets"))
            .unwrap();
        let mut state = EditorState::new(assets, dir.join("mcp.toml")).unwrap();
        state.open_scene(&file);
        if errors(&state)
            .iter()
            .any(|e| e.contains("composant « LivingCity » inconnu"))
        {
            println!("{name} : réservée au serveur");
            continue;
        }
        played += 1;
        let start = shot(&mut state);
        // Une longue partie d'abord : rien ne doit en rester.
        state.play_seed = Some(1);
        let mut parts = Vec::new();
        for ticks in [150, 30, 30] {
            state.play();
            state.step(30);
            parts.push(shot(&mut state));
            state.step(ticks - 30);
            state.stop();
            let mut found = Vec::new();
            gaps(&start, &shot(&mut state), "", &mut found);
            problems.extend(found.iter().map(|g| format!("{name}, arrêt : {g}")));
        }
        let mut found = Vec::new();
        gaps(&parts[1], &parts[2], "", &mut found);
        if found.is_empty() {
            // La toute première n'a pas la même graine : le hasard peut différer.
            gaps(&parts[0], &parts[1], "", &mut found);
        }
        problems.extend(found.iter().map(|g| format!("{name}, rejouer : {g}")));
        if state.has_unsaved_changes() {
            problems.push(format!("{name} : « modifiée » après l'arrêt"));
        }
        problems.extend(
            errors(&state)
                .iter()
                .map(|e| format!("{name}, console : {e}")),
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(played > 0, "aucune scène");
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Tout annuler ramène au départ, tout rétablir ramène à la fin, et la scène enregistrée puis
/// rouverte est la même.
#[test]
fn random_edits_undo_redo_and_reopen() {
    let dir = std::env::temp_dir().join(format!("se_chasse_annuler_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(&dir, dir.join("mcp.toml")).unwrap();
    for seed in seeds(30) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        state.new_scene();
        let mut trail = vec![(state.history.undo_len(), shot(&mut state))];
        let mut log = Vec::new();
        for _ in 0..60 {
            let what = edit(&mut state, &mut rng);
            log.push(format!("[{}] {what:.90}", state.history.undo_len()));
            trail.push((state.history.undo_len(), shot(&mut state)));
            if rng.below(6) == 0 {
                state.undo();
                state.redo();
            }
        }
        let fail = |what: &str, a: &Value, b: &Value| {
            let mut found = Vec::new();
            // La place d'un enfant est recalculée depuis son parent : un arrondi près.
            gaps_beyond(a, b, 1e-4, "", &mut found);
            assert!(
                found.is_empty(),
                "graine {seed}, {what} : {}\n{}",
                found.join("\n"),
                log.join("\n")
            );
        };
        let end = trail.last().unwrap().1.clone();
        let steps = state.history.undo_len();
        while state.history.undo_len() > 0 {
            let len = state.history.undo_len();
            let (_, wanted) = trail.iter().rfind(|(l, _)| *l == len).unwrap();
            fail(&format!("à l'étape {len}"), wanted, &shot(&mut state));
            state.undo();
            assert!(state.history.undo_len() < len, "annulation bloquée");
        }
        fail("tout annuler", &trail[0].1, &shot(&mut state));
        for _ in 0..steps {
            state.redo();
        }
        fail("tout rétablir", &end, &shot(&mut state));
        state.save_scene();
        let path = state.scene_path.clone().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        state.open_scene(&path);
        state.save_scene();
        let count = |s: &str| s.matches("\"components\"").count();
        assert_eq!(
            count(&text),
            end.as_object().unwrap().len(),
            "graine {seed}"
        );
        let read = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        let again = std::fs::read_to_string(&path).unwrap();
        fail("rouvrir", &read(&text), &read(&again));
        std::fs::remove_file(path).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}
