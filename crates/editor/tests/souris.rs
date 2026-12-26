//! Souris prise par le jeu pendant l'essai, dans l'éditeur complet.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use egui::PointerButton;

fn open(name: &str, assets: &str, scene: &str) -> HeadlessEditor {
    let dir = std::env::temp_dir().join(format!("se_souris_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(assets);
    let mut state = EditorState::new(assets.clone(), dir.join("mcp.toml")).unwrap();
    state.open_scene(&assets.join(scene));
    let mut editor = HeadlessEditor::new(state, (1280, 800)).unwrap();
    editor.frames(4).unwrap();
    editor
}

fn click(editor: &mut HeadlessEditor, label: &str) {
    let widget = editor.widgets().iter().find(|w| w.label == label);
    let at = widget
        .unwrap_or_else(|| panic!("« {label} »"))
        .rect
        .center();
    editor.click_at(at, PointerButton::Primary, 1).unwrap();
}

fn status(editor: &HeadlessEditor, text: &str) -> bool {
    editor.widgets().iter().any(|w| w.label.contains(text))
}

#[test]
fn a_shooter_takes_the_mouse_and_gives_it_back() {
    let mut editor = open("tir", "examples/arene/assets", "scenes/arene.sescene");
    assert!(!editor.ui.game_mouse.captured(), "rien avant l'essai");
    click(&mut editor, "Jouer");
    editor.frames(8).unwrap();
    assert!(editor.ui.game_mouse.captured());
    assert!(editor.ui.game_focus, "la souris est encore sur « Jouer »");
    assert!(status(&editor, "Maj + ²"));
    if let Ok(dir) = std::env::var("SE_SOURIS_IMAGES") {
        let path = Path::new(&dir).join("souris-au-jeu.png");
        editor.save_screenshot(&path).unwrap();
    }

    editor.ui.game_mouse.toggle();
    editor.frames(4).unwrap();
    assert!(!editor.ui.game_mouse.captured() && !editor.ui.game_focus);
    if let Ok(dir) = std::env::var("SE_SOURIS_IMAGES") {
        let path = Path::new(&dir).join("souris-rendue.png");
        editor.save_screenshot(&path).unwrap();
    }
    let view = editor.ui.viewport_rect.center();
    editor.click_at(view, PointerButton::Primary, 1).unwrap();
    editor.frames(2).unwrap();
    assert!(editor.ui.game_mouse.captured(), "un clic la redonne");

    editor.state.pause();
    editor.frames(2).unwrap();
    assert!(!editor.ui.game_mouse.captured(), "pause");
    editor.state.stop();
    editor.frames(2).unwrap();
    editor.state.play();
    editor.frames(8).unwrap();
    assert!(
        !editor.ui.game_mouse.captured() && editor.ui.game_mouse.waiting(),
        "un essai lancé par l'IA attend un clic"
    );
}

#[test]
fn a_cursor_game_keeps_the_cursor() {
    let mut editor = open("curseur", "examples/pong/assets", "scenes/pong.sescene");
    click(&mut editor, "Jouer");
    let view = editor.ui.viewport_rect.center();
    editor.move_to(view).unwrap();
    editor.frames(8).unwrap();
    assert!(!editor.ui.game_mouse.captured());
    assert!(editor.ui.game_focus);
}
