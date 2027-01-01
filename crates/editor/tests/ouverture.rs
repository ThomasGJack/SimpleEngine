//! Ouverture d'une scène 3D dans la fenêtre de l'éditeur : elle reste utilisable pendant que les
//! modèles arrivent, et une capture les attend tous.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use editor::headless::HeadlessEditor;
use editor::shot::ShotSize;
use editor::state::EditorState;
use se_command::EntityId;
use se_ecs::{Model3d, Transform3d};
use se_render::ModelData;
use serde_json::json;

fn open(name: &str) -> (HeadlessEditor, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_ouverture_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir.clone_from(&dir);
    state
        .create_project("Ouverture", &dir, "collecte-3d")
        .unwrap();
    state
        .run_tool("set_render_quality", json!({ "quality": "low" }))
        .unwrap();
    let mut editor = HeadlessEditor::new(state, (1280, 800)).unwrap();
    // Sans carte graphique, une image pleine prend plus d'une seconde.
    editor.set_render_scale(0.1);
    (editor, dir)
}

fn shot(editor: &mut HeadlessEditor, count: u64) -> PathBuf {
    let start = Instant::now();
    while editor.state.shots.count < count {
        assert!(start.elapsed() < Duration::from_secs(120), "trop long");
        editor.frame().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
    editor.state.shots.last.clone().unwrap().path
}

fn read(path: &Path) -> image::RgbaImage {
    image::open(path).unwrap().into_rgba8()
}

#[test]
fn models_arrive_beside_the_window_and_a_shot_waits_for_them() {
    let (mut editor, dir) = open("fenetre");
    editor.frames(4).unwrap();
    editor.state.take_shot(ShotSize::FullHd);
    let whole = read(&shot(&mut editor, 1));
    let models = editor.viewport.last_models.len();
    assert!(models > 3, "{models} modèles");

    editor.load_beside_window();
    assert!(editor.viewport.coming().is_some());
    // Demandée avant la première image : rien n'est encore chargé.
    editor.state.take_shot(ShotSize::FullHd);
    editor.frame().unwrap();
    assert!(
        editor.viewport.coming().is_some(),
        "la première image a attendu les modèles"
    );
    assert!(editor.viewport.last_models.len() < models);
    let taken = read(&shot(&mut editor, 2));
    assert_eq!(editor.viewport.coming(), None);
    assert_eq!(editor.viewport.last_models.len(), models);
    let far = (taken.as_raw().iter().zip(whole.as_raw()))
        .filter(|(a, b)| a.abs_diff(**b) > 8)
        .count();
    assert!(
        far * 1000 < whole.as_raw().len(),
        "{far} valeurs changent : la capture n'a pas attendu toute la scène"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Modèles d'un dossier, avec leur étendue.
fn find(dir: &Path, out: &mut Vec<(f32, PathBuf)>) {
    for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
        if path.is_dir() {
            find(&path, out);
        } else if path.extension().is_some_and(|e| e == "glb") {
            let (lo, hi) = (ModelData::from_glb_file(&path).unwrap().bounds()).unwrap();
            out.push((lo.distance(hi), path));
        }
    }
}

#[test]
fn a_model_made_again_stays_shown_until_the_new_one_arrives() {
    let (mut editor, dir) = open("refait");
    let assets = editor.state.assets_root.clone();
    let glb = assets.join("objet.glb");
    let mut found = Vec::new();
    find(&assets, &mut found);
    found.sort_by_key(|(side, _)| (side * 1000.0) as u32);
    let ((_, small), (_, big)) = (&found[0], &found[found.len() - 1]);
    std::fs::copy(small, &glb).unwrap();
    editor.state.engine.world.spawn((
        EntityId(1_000_000),
        Transform3d::default(),
        Model3d::new("objet.glb"),
    ));
    editor.load_beside_window();
    let size = |editor: &HeadlessEditor| {
        let mut models = editor.viewport.last_models.iter();
        let (_, last) = models.find(|(id, _)| *id == EntityId(1_000_000))?;
        let corners = last.corners();
        Some(corners[7].distance(corners[0]))
    };
    let until = |editor: &mut HeadlessEditor, done: &dyn Fn(&HeadlessEditor) -> bool| {
        let start = Instant::now();
        while !done(editor) {
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "trop long : {:?}, {} modèles, taille {:?}",
                editor.viewport.coming(),
                editor.viewport.last_models.len(),
                size(editor)
            );
            editor.frame().unwrap();
        }
    };
    until(&mut editor, &|e| e.viewport.coming().is_none());
    let count = editor.viewport.last_models.len();
    let before = size(&editor).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&glb, std::fs::read(big).unwrap()).unwrap();
    until(&mut editor, &|e| {
        assert_eq!(e.viewport.last_models.len(), count, "l'objet a disparu");
        size(e).unwrap() > before * 1.5
    });
    let _ = std::fs::remove_dir_all(dir);
}
