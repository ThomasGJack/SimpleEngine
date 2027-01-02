//! « Ce que le moteur dessine » : ouvert d'un clic, la vue devient libre et montre ce que la caméra
//! figée laisse de côté ; les mêmes réglages par MCP.
#![allow(clippy::unwrap_used)]

use client::sort_view::{Left, Watched};
use editor::headless::HeadlessEditor;
use editor::play_place::PlayPlace;
use editor::state::{EditorState, PlayMode};
use egui::{PointerButton, vec2};
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn open() -> (HeadlessEditor, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_tri_montre_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir.clone_from(&dir);
    state.create_project("Tri", &dir, "collecte-3d").unwrap();
    state
        .run_tool("set_render_quality", json!({ "quality": "low" }))
        .unwrap();
    let mut editor = HeadlessEditor::new(state, (1280, 800)).unwrap();
    editor.frames(4).unwrap();
    editor.state.selected = None;
    (editor, dir)
}

fn click(editor: &mut HeadlessEditor, label: &str) {
    let found = editor.widgets().iter().find(|w| w.label == label);
    let at = found.unwrap_or_else(|| panic!("« {label} » absent")).rect;
    editor
        .click_at(at.center(), PointerButton::Primary, 1)
        .unwrap();
    editor.frames(3).unwrap();
}

fn tool(editor: &mut HeadlessEditor, args: Value) -> Value {
    let reply = editor.state.run_tool("culling_show", args).unwrap();
    let Some(ToolContent::Text(text)) = reply.first() else {
        panic!("pas de texte");
    };
    serde_json::from_str(text).unwrap()
}

#[test]
fn seeing_what_the_engine_leaves_out() {
    let (mut editor, dir) = open();
    let before = editor.viewport.orbit.unwrap();

    // Un clic : la caméra affichée est figée, la vue recule pour montrer son champ.
    click(&mut editor, "Montrer ce que le moteur dessine");
    while editor.ui.view_gliding() {
        editor.frame().unwrap();
    }
    let view = editor.state.sort_view.clone().unwrap();
    let Watched::Still { origin, camera, .. } = view.watched else {
        panic!("caméra non figée : {:?}", view.watched);
    };
    let eye = origin + camera.position.as_dvec3();
    assert!((eye - before.eye()).length() < 1e-2);
    assert!((editor.viewport.orbit.unwrap().eye() - eye).length() > 2.0);
    let first = view.report.unwrap();
    let total = first.drawn + first.outside + first.hidden + first.small;
    assert_eq!(total as usize, first.fates.len());
    assert!(first.drawn > 0);

    // La vue tourne, la caméra figée et son tri ne bougent pas.
    let center = editor.ui.viewport_rect.center();
    editor
        .look(center, center + vec2(120.0, 30.0), &[], 4)
        .unwrap();
    let turned = editor.state.sort_view.clone().unwrap();
    assert_eq!(turned.watched, view.watched);
    assert_eq!(turned.report.unwrap().fates, first.fates);

    click(&mut editor, "Retirés");
    let removed = editor.state.sort_view.as_ref().unwrap();
    assert_eq!(removed.left, Left::Removed);
    assert_eq!(removed.report.as_ref().unwrap().fates, first.fates);

    // Pendant une partie : la caméra du jeu est suivie, la vue reste libre à la souris.
    editor.state.play();
    click(&mut editor, "Suivre la caméra du jeu");
    assert_eq!(editor.state.mode(), PlayMode::Playing);
    while editor.ui.view_gliding() {
        editor.frame().unwrap();
    }
    let start = editor.viewport.orbit.unwrap();
    editor
        .look(center, center + vec2(90.0, 0.0), &[], 4)
        .unwrap();
    let turned = editor.viewport.orbit.unwrap();
    assert!(turned.axes()[2].dot(start.axes()[2]) < 0.999);
    click(&mut editor, "Figer la caméra du jeu");
    let held = editor.state.sort_view.as_ref().unwrap().watched;
    assert!(matches!(held, Watched::Still { .. }));
    click(&mut editor, "Fermer la légende du tri");
    assert!(editor.state.sort_view.is_none());
    editor.state.stop();

    // Le jeu dans sa propre vue, à côté : le tri ne touche que la scène.
    editor.state.set_play_place(PlayPlace::Beside);
    editor.state.play();
    editor.state.toggle_sort_view();
    editor.frames(6).unwrap();
    assert!(editor.state.game_apart().is_some());
    assert!(editor.state.sort_view.as_ref().unwrap().report.is_some());
    assert!(editor.viewport.game.as_ref().unwrap().sort.is_none());
    editor.state.stop();
    editor.state.set_play_place(PlayPlace::Here);
    editor.state.toggle_sort_view();
    editor.frames(2).unwrap();

    // Par MCP.
    let opened = tool(&mut editor, json!({ "look": "removed" }));
    assert_eq!(opened["report"], Value::Null);
    editor.frames(3).unwrap();
    let report = tool(&mut editor, json!({}));
    assert_eq!(report["look"], "removed");
    assert_eq!(report["camera"], "view");
    assert!(report["report"]["drawn"].as_u64().unwrap() > 0);
    let wrong = editor
        .state
        .run_tool("culling_show", json!({ "camera": "drone" }));
    assert!(wrong.unwrap_err().contains("view, game"));
    assert_eq!(tool(&mut editor, json!({ "on": false }))["on"], false);
    assert!(editor.state.sort_view.is_none());
    let _ = std::fs::remove_dir_all(dir);
}
