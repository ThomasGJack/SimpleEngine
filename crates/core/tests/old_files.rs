//! Validation de la phase 111 : les fichiers des versions antérieures s'ouvrent, et le texte
//! converti est à la version courante. Un exemple par ancienne version est gardé dans
//! `tests/fixtures/` : ne pas les convertir.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_core::{
    Engine, FileKind, PREFAB_VERSION, SCENE_VERSION, load_scene, resolve_prefab, save_scene,
    upgrade_text,
};
use serde_json::Value;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn version(text: &str) -> u64 {
    serde_json::from_str::<Value>(text).unwrap()["version"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_version_1_scene_opens_and_saves_in_the_current_version() {
    let path = fixtures().join("scene_v1.sescene");
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(version(&text), 1);
    let mut value: Value = serde_json::from_str(&text).unwrap();
    // `Script` vient de se_script : hors du registre de ce crate.
    for entity in value["entities"].as_array_mut().unwrap() {
        entity["components"]
            .as_object_mut()
            .unwrap()
            .remove("Script");
    }
    let dir = std::env::temp_dir().join(format!("se_old_scene_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("ancienne.sescene");
    std::fs::write(&old, value.to_string()).unwrap();

    let mut engine = Engine::new(20.0).unwrap();
    let count = load_scene(&mut engine.world, &engine.registry, &old).unwrap();
    assert_eq!(count, value["entities"].as_array().unwrap().len());
    engine.run_ticks(5);

    let saved = dir.join("nouvelle.sescene");
    save_scene(&mut engine.world, &engine.registry, &saved).unwrap();
    let saved = std::fs::read_to_string(saved).unwrap();
    assert_eq!(version(&saved), u64::from(SCENE_VERSION));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_version_1_prefab_opens_and_converts() {
    let flat = resolve_prefab(&fixtures(), "prefab_v1.seprefab", "chariot").unwrap();
    let names: Vec<&str> = flat.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["chariot/caisse", "chariot/roue"]);

    let text = std::fs::read_to_string(fixtures().join("prefab_v1.seprefab")).unwrap();
    let (new, done) = upgrade_text(FileKind::Prefab, &text, "prefab_v1")
        .unwrap()
        .unwrap();
    assert_eq!((done.from, done.to), (1, PREFAB_VERSION));
    assert_eq!(version(&new), u64::from(PREFAB_VERSION));
    // Déjà à jour : rien à faire.
    assert!(
        upgrade_text(FileKind::Prefab, &new, "prefab_v2")
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_version_2_prefab_opens_and_converts() {
    let flat = resolve_prefab(&fixtures(), "prefab_v2.seprefab", "chariot").unwrap();
    assert_eq!(flat[1].name, "chariot/roue");
    assert_eq!(flat[1].parent.as_deref(), Some("chariot/caisse"));

    let text = std::fs::read_to_string(fixtures().join("prefab_v2.seprefab")).unwrap();
    let (new, done) = upgrade_text(FileKind::Prefab, &text, "prefab_v2")
        .unwrap()
        .unwrap();
    assert_eq!((done.from, done.to), (2, PREFAB_VERSION));
    assert_eq!(version(&new), u64::from(PREFAB_VERSION));
}
