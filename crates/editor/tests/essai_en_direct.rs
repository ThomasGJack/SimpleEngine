//! Changer la scène pendant que le jeu tourne, puis garder ou abandonner.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Duration;

use editor::live_edits::ChangeKind;
use editor::moving::Change;
use editor::state::EditorState;
use glam::DVec3;
use se_command::{Command, CommandSource, EntityId};
use se_ecs::Transform3d;
use serde_json::{Value, json};

/// Un sol, une caisse en l'air (4 m) et un décor fixe, dans une scène enregistrée.
fn open(name: &str) -> (EditorState, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_essai_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    let mut state = EditorState::new(dir.clone(), dir.join("mcp.toml")).unwrap();
    let solid = |at: [f64; 3], kind: &str, size: [f64; 3]| {
        json!({
            "Transform3d": { "translation": at },
            "RigidBody3d": { "kind": kind },
            "Collider3d": { "shape": { "box": { "half_extents": size } } },
        })
    };
    for (name, value) in [
        ("Sol", solid([0.0, -0.5, 0.0], "fixed", [20.0, 0.5, 20.0])),
        ("Caisse", solid([0.0, 4.0, 0.0], "dynamic", [0.5, 0.5, 0.5])),
        (
            "Décor",
            json!({ "Transform3d": { "translation": [6, 0, 0] } }),
        ),
    ] {
        create(&mut state, name, &value);
    }
    state.scene_path = Some(dir.join("scenes/essai.sescene"));
    state.save_scene();
    assert!(!state.has_unsaved_changes());
    (state, dir)
}

fn create(state: &mut EditorState, name: &str, value: &Value) -> EntityId {
    let mut components: se_ecs::SerializedComponents =
        serde_json::from_value(value.clone()).unwrap();
    components.insert("Name".to_owned(), json!(name));
    let done = state.execute(Command::CreateEntity {
        id: None,
        components,
        scene_order: None,
    });
    done.unwrap().entity.unwrap()
}

fn run(state: &mut EditorState, frames: u32) {
    for _ in 0..frames {
        state.update(Duration::from_millis(50));
    }
}

fn place(state: &mut EditorState, name: &str) -> DVec3 {
    let id = state.id_by_name(name).unwrap();
    let entity = state.entity(id).unwrap();
    let place = state.engine.world.get::<Transform3d>(entity);
    place.unwrap().position()
}

fn shift(state: &mut EditorState, name: &str, by: DVec3) {
    let id = state.id_by_name(name).unwrap();
    let change = Change {
        by,
        ..Change::default()
    };
    assert_eq!(state.change_places(&[id], &change, "déplacer"), 1);
}

#[test]
fn a_change_made_while_playing_is_kept_without_the_fall() {
    let (mut state, dir) = open("garder");
    state.play();
    run(&mut state, 40);
    assert!(place(&mut state, "Caisse").y < 0.6, "elle est tombée");
    shift(&mut state, "Caisse", DVec3::new(2.0, 0.0, 0.0));
    shift(&mut state, "Décor", DVec3::new(0.0, 0.0, 3.0));
    shift(&mut state, "Décor", DVec3::new(9.0, 0.0, 0.0));
    state.undo();
    assert_eq!(state.live_edit_count(), 2);
    run(&mut state, 5);
    assert_eq!(state.play_changes().len(), 2, "aperçu pendant la partie");

    state.stop();
    assert_eq!(place(&mut state, "Caisse"), DVec3::new(0.0, 4.0, 0.0));
    assert!(!state.has_unsaved_changes(), "rien n'est gardé tout seul");
    let changes = state.play_changes();
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().all(|c| c.keep && !c.by_ai));
    assert_eq!(changes[0].summary(), "déplacé");

    let kept = state.keep_play_changes(|c| c.keep).unwrap();
    assert_eq!((kept.kept, kept.gone), (2, 0));
    let crate_at = place(&mut state, "Caisse");
    assert!((crate_at.x - 2.0).abs() < 0.05, "{crate_at}");
    assert_eq!(crate_at.y, 4.0, "la chute n'est pas gardée");
    assert_eq!(place(&mut state, "Décor"), DVec3::new(6.0, 0.0, 3.0));
    assert!(state.has_unsaved_changes());
    assert!(state.play_changes().is_empty());
    // Une seule annulation pour le tout.
    state.undo();
    assert_eq!(place(&mut state, "Caisse"), DVec3::new(0.0, 4.0, 0.0));
    assert_eq!(place(&mut state, "Décor"), DVec3::new(6.0, 0.0, 0.0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn discarding_leaves_the_scene_as_it_was() {
    let (mut state, dir) = open("abandonner");
    state.play();
    run(&mut state, 2);
    shift(&mut state, "Décor", DVec3::X);
    state.stop();
    assert_eq!(state.discard_play_changes(|_| true), 1);
    assert!(state.play_changes().is_empty());
    assert!(!state.has_unsaved_changes());
    assert_eq!(place(&mut state, "Décor"), DVec3::new(6.0, 0.0, 0.0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_held_object_does_not_fall() {
    let (mut state, dir) = open("tenir");
    state.play();
    run(&mut state, 6);
    let id = state.id_by_name("Caisse").unwrap();
    let start = place(&mut state, "Caisse").y;
    let grip = state.grip(&[id]).unwrap();
    let change = Change {
        by: DVec3::new(0.0, 3.0, 0.0),
        ..Change::default()
    };
    for _ in 0..30 {
        state.preview(&grip, &change);
        run(&mut state, 1);
        assert!((place(&mut state, "Caisse").y - start - 3.0).abs() < 1e-3);
    }
    state.release(grip, "déplacer");
    run(&mut state, 1);
    let falling = place(&mut state, "Caisse").y;
    assert!(falling > start + 2.8, "repart sans élan : {falling}");
    run(&mut state, 40);
    assert!(
        place(&mut state, "Caisse").y < 0.6,
        "relâchée, elle retombe"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn created_removed_and_attached_objects_are_kept() {
    let (mut state, dir) = open("objets");
    state.play();
    run(&mut state, 3);
    let lamp = create(
        &mut state,
        "Lampe",
        &json!({ "Transform3d": { "translation": [1, 2, 3] } }),
    );
    let value = json!({ "id": lamp.0 });
    let decor = state.id_by_name("Décor").unwrap();
    state.execute(Command::SetComponent {
        id: decor,
        name: "Parent".to_owned(),
        value,
    });
    let ground = state.id_by_name("Sol").unwrap();
    state.execute(Command::DeleteEntity { id: ground });
    let gone = create(&mut state, "Brouillon", &json!({}));
    state.execute(Command::DeleteEntity { id: gone });
    state.stop();
    // Un objet ajouté entre-temps prend le numéro qu'avait la lampe pendant la partie.
    let other = create(&mut state, "Autre", &json!({}));
    assert_eq!(other, lamp);

    let kinds: Vec<(String, bool)> = state
        .play_changes()
        .into_iter()
        .map(|c| (c.name, matches!(c.kind, ChangeKind::Created(_))))
        .collect();
    assert_eq!(kinds.len(), 3, "{kinds:?}");
    assert!(kinds.contains(&("Lampe".to_owned(), true)));
    state.keep_play_changes(|_| true).unwrap();
    assert!(state.id_by_name("Sol").is_none());
    assert!(state.id_by_name("Brouillon").is_none());
    let lamp = state.id_by_name("Lampe").unwrap();
    assert_ne!(lamp, other);
    let decor = state.id_by_name("Décor").unwrap();
    let entity = state.entity(decor).unwrap();
    let parent = state.engine.world.get::<se_ecs::Parent>(entity).unwrap();
    assert_eq!(parent.id, lamp);
    assert_eq!(place(&mut state, "Décor"), DVec3::new(6.0, 0.0, 0.0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_child_keeps_its_place_in_its_parent() {
    let (mut state, dir) = open("enfant");
    let parent = state.id_by_name("Caisse").unwrap();
    create(
        &mut state,
        "Poignée",
        &json!({
            "Transform3d": { "translation": [1, 4, 0] },
            "Parent": { "id": parent.0 },
        }),
    );
    state.play();
    run(&mut state, 40);
    shift(&mut state, "Poignée", DVec3::new(0.0, 0.0, 0.5));
    state.stop();
    state.keep_play_changes(|_| true).unwrap();
    let at = place(&mut state, "Poignée");
    assert!((at - DVec3::new(1.0, 4.0, 0.5)).length() < 1e-2, "{at}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn changes_follow_a_restarted_game_and_add_up() {
    let (mut state, dir) = open("recommencer");
    std::fs::write(
        dir.join("scripts/restart.luau"),
        "local n = 0\nfunction on_tick(self, dt)\n  n += 1\n  if n == 5 then scene.restart() end\nend",
    )
    .unwrap();
    create(
        &mut state,
        "Règle",
        &json!({ "Script": { "path": "scripts/restart.luau" } }),
    );
    let _ = state.save_scene();
    let before = state.id_by_name("Décor").unwrap();
    state.play();
    shift(&mut state, "Décor", DVec3::new(0.0, 0.0, 1.0));
    run(&mut state, 12);
    let after = state.id_by_name("Décor").unwrap();
    assert_ne!(before, after, "la scène a été rechargée");
    shift(&mut state, "Décor", DVec3::new(4.0, 0.0, 0.0));
    // Objet créé par le jeu lui-même : rien à garder.
    state.stop();
    assert_eq!(state.lost_changes(), 0);
    assert_eq!(state.play_changes().len(), 1);

    // Une autre partie sans avoir décidé : les deux s'ajoutent.
    state.play();
    run(&mut state, 2);
    shift(&mut state, "Décor", DVec3::new(0.0, 5.0, 0.0));
    state.stop();
    state.keep_play_changes(|_| true).unwrap();
    assert_eq!(place(&mut state, "Décor"), DVec3::new(10.0, 5.0, 1.0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_scene_forgets_the_changes() {
    let (mut state, dir) = open("autre");
    state.play();
    shift(&mut state, "Décor", DVec3::X);
    state.stop();
    assert_eq!(state.play_changes().len(), 1);
    state.new_scene();
    assert!(state.play_changes().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_the_ai_changes_is_proposed_unticked() {
    let (mut state, dir) = open("ia");
    state.play();
    let id = state.id_by_name("Décor").unwrap();
    let source = CommandSource::Mcp {
        client: "claude-code".to_owned(),
        tool: "set_component".to_owned(),
    };
    let command = Command::SetComponent {
        id,
        name: "Name".to_owned(),
        value: json!("Arbre"),
    };
    let engine = &mut state.engine;
    let done = state
        .history
        .execute(&mut engine.world, &engine.registry, source, command);
    done.unwrap();
    // Un bouton de l'éditeur qui passe par un outil : c'est la personne.
    let crate_id = state.id_by_name("Caisse").unwrap();
    state
        .run_tool(
            "set_component",
            json!({ "id": crate_id.0, "component": "Name", "value": "Colis" }),
        )
        .unwrap();
    state.stop();
    let changes = state.play_changes();
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().any(|c| c.keep && c.name == "Colis"));
    let changes: Vec<_> = changes.into_iter().filter(|c| c.by_ai).collect();
    assert!(changes[0].by_ai && !changes[0].keep);
    let _ = std::fs::remove_dir_all(dir);
}
