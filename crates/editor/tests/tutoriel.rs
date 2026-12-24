//! Validation phase 109 : le tutoriel avance quand l'action demandée est faite, ici avec les
//! outils MCP ; il s'interrompt et se reprend.
#![allow(clippy::unwrap_used)]

mod commun;

use std::time::Duration;

use commun::Bench;
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn call(b: &mut Bench, tool: &str, args: Value) -> Result<String, String> {
    let parts = b.state.run_tool(tool, args)?;
    let text = parts
        .iter()
        .filter_map(|p| match p {
            ToolContent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    Ok(text)
}

fn step(b: &mut Bench) -> String {
    b.state.update(Duration::ZERO);
    let status = call(b, "tutorial_status", json!({})).unwrap();
    let status: Value = serde_json::from_str(&status).unwrap();
    status["step"].as_str().unwrap_or("aucune").to_owned()
}

fn play(b: &mut Bench, ticks: u64) {
    b.state.play();
    for _ in 0..ticks {
        b.state.update(Duration::from_millis(50));
    }
}

#[test]
fn a_beginner_follows_every_step() {
    let mut b = Bench::empty("tutoriel");
    let folder = b.dir.clone();
    call(&mut b, "tutorial_start", json!({ "folder": folder })).unwrap();
    assert_eq!(step(&mut b), "play");

    // Une seconde de jeu ne suffit pas, huit oui.
    play(&mut b, 20);
    assert_eq!(step(&mut b), "play");
    play(&mut b, 150);
    assert_eq!(step(&mut b), "stop");
    call(&mut b, "stop", json!({})).unwrap();
    assert_eq!(step(&mut b), "create");

    b.state
        .create_object(editor::state::ObjectKind::Square, glam::DVec3::ZERO);
    assert_eq!(step(&mut b), "move");
    let id = b.state.selected.unwrap().0;
    let set = |b: &mut Bench, component: &str, value: Value| {
        let args = json!({ "id": id, "name": component, "value": value });
        call(b, "set_component", args).unwrap();
    };
    set(&mut b, "Transform", json!({ "translation": [0.05, 0] }));
    assert_eq!(
        step(&mut b),
        "move",
        "un déplacement minuscule ne compte pas"
    );
    set(&mut b, "Transform", json!({ "translation": [2, 1] }));
    assert_eq!(step(&mut b), "color");
    set(
        &mut b,
        "Sprite",
        json!({ "image": "@white", "color": [0.1, 0.4, 0.9, 1] }),
    );
    assert_eq!(step(&mut b), "add_script");

    // Un clic dans le vide vide l'Inspecteur : l'étape dit quel objet reprendre.
    assert_eq!(b.state.step_selection(), None);
    b.state.select(None);
    assert_eq!(b.state.step_selection().map(|i| i.0), Some(id));
    b.state.select([se_command::EntityId(id)]);
    // Objet supprimé : retour à sa création, puis Ctrl+Z reprend où l'on en était.
    call(
        &mut b,
        "delete_entity",
        json!({ "id": id, "confirm": true }),
    )
    .unwrap();
    assert_eq!(step(&mut b), "create");
    call(&mut b, "undo", json!({})).unwrap();
    assert_eq!(step(&mut b), "move");
    set(&mut b, "Transform", json!({ "translation": [3, 1] }));
    assert_eq!(step(&mut b), "color");
    assert_eq!(step(&mut b), "add_script");

    let script = call(&mut b, "add_script", json!({ "id": id })).unwrap();
    assert_eq!(script, "carre.luau");
    assert_eq!(step(&mut b), "edit_script");

    // Quitter puis reprendre : même projet, même étape, travail compris.
    b.state.save_scene();
    call(&mut b, "tutorial_stop", json!({})).unwrap();
    assert_eq!(step(&mut b), "aucune");
    assert!(call(&mut b, "tutorial_skip", json!({})).is_err());
    call(&mut b, "tutorial_start", json!({ "resume": true })).unwrap();
    assert_eq!(step(&mut b), "edit_script");

    let file = b.state.assets_root.join("scripts/carre.luau");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("DISTANCE: number = 1", "DISTANCE: number = 3"),
    )
    .unwrap();
    assert_eq!(step(&mut b), "replay");

    // Le carré va et vient de trois mètres de chaque côté.
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    b.state.play();
    for _ in 0..100 {
        b.state.update(Duration::from_millis(50));
        let world = &mut b.state.engine.world;
        for (sprite, t) in world
            .query::<(&se_ecs::Sprite, &se_ecs::Transform)>()
            .iter(world)
        {
            if sprite.image == "@white" {
                low = low.min(t.translation.x);
                high = high.max(t.translation.x);
            }
        }
    }
    assert!((high - low - 6.0).abs() < 0.3, "de {low} à {high}");
    assert_eq!(step(&mut b), "replay");
    call(&mut b, "stop", json!({})).unwrap();
    assert_eq!(step(&mut b), "save");

    // Scène déjà enregistrée : l'étape est validée aussitôt.
    b.state.save_scene();
    assert_eq!(step(&mut b), "build");
    // Le build lui-même est testé par `se_build` (`pak_dist.rs`).
    call(&mut b, "tutorial_skip", json!({})).unwrap();
    assert_eq!(step(&mut b), "done");
    let errors: Vec<_> = b
        .state
        .console
        .iter()
        .filter(|l| l.severity == editor::state::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

/// Page blanche : nouvelle scène vide, qui devient la scène de départ du jeu.
#[test]
fn a_blank_scene_becomes_the_start_scene() {
    let mut b = Bench::new("plateforme-2d");
    call(
        &mut b,
        "create_scene",
        json!({ "name": "Forêt n°2", "start_scene": true }),
    )
    .unwrap();
    let project = b.state.project.clone().unwrap();
    assert_eq!(project.settings.start_scene, "scenes/foret-n-2.sescene");
    assert!(project.start_scene().is_file());
    let saved = std::fs::read_to_string(&project.file).unwrap();
    assert!(saved.contains("start_scene = \"scenes/foret-n-2.sescene\""));

    let e = call(&mut b, "create_scene", json!({ "name": "forêt n°2" })).unwrap_err();
    assert!(e.contains("existe déjà"), "{e}");
    let e = call(
        &mut b,
        "set_start_scene",
        json!({ "scene": "scenes/x.sescene" }),
    )
    .unwrap_err();
    assert!(e.contains("foret-n-2"), "{e}");
    let e = call(&mut b, "run_built_game", json!({})).unwrap_err();
    assert!(e.contains("build"), "{e}");
}
