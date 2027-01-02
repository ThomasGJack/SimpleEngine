//! Le jeu à côté de la scène ou dans sa fenêtre : la scène reste modifiable pendant qu'il tourne.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use editor::headless::HeadlessEditor;
use editor::panels::Tab;
use editor::play_place::PlayPlace;
use editor::prefs::Prefs;
use editor::state::{EditorState, PlayMode};
use egui::{Key, Modifiers, PointerButton};
use serde_json::{Value, json};

fn open(name: &str) -> (HeadlessEditor, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_ailleurs_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir.clone_from(&dir);
    state
        .create_project("Ailleurs", &dir, "collecte-3d")
        .unwrap();
    let mut editor = HeadlessEditor::new(state, (1400, 820)).unwrap();
    editor.frames(4).unwrap();
    (editor, dir)
}

fn click(editor: &mut HeadlessEditor, label: &str) {
    let at = editor
        .widgets()
        .iter()
        .filter(|w| w.label == label && w.role != egui::accesskit::Role::Label)
        .map(|w| w.rect.center())
        .next_back()
        .unwrap_or_else(|| panic!("« {label} » absent"));
    editor.click_at(at, PointerButton::Primary, 1).unwrap();
    editor.frames(3).unwrap();
}

fn shown(editor: &HeadlessEditor, text: &str) -> bool {
    editor.widgets().iter().any(|w| w.label.contains(text))
}

/// Image de l'éditeur dans `SE_SHOT_DIR`, s'il est donné.
fn shoot(editor: &mut HeadlessEditor, name: &str) {
    let Some(dir) = std::env::var_os("SE_SHOT_DIR") else {
        return;
    };
    editor.set_render_scale(1.0);
    editor.frames(6).unwrap();
    let file = std::path::Path::new(&dir).join(format!("{name}.png"));
    editor.save_screenshot(&file).unwrap();
    editor.set_render_scale(0.2);
    editor.frames(2).unwrap();
}

/// Pose un cube devant la caméra libre et cadre dessus.
fn cube(editor: &mut HeadlessEditor) -> se_command::EntityId {
    let at = glam::DVec3::new(0.0, 6.0, 0.0);
    let kind = editor::state::ObjectKind::Cube;
    editor.state.create_object(kind, at);
    let id = editor.state.selected.unwrap();
    editor.ui.tool = editor::palette::GizmoTool::Move;
    editor.state.focus_request = Some(Some(id));
    editor.frames(4).unwrap();
    id
}

fn place(editor: &mut HeadlessEditor, id: se_command::EntityId) -> glam::DVec3 {
    let entity = editor.state.entity(id).unwrap();
    let world = &editor.state.engine.world;
    world.get::<se_ecs::Transform3d>(entity).unwrap().position()
}

#[test]
fn the_scene_stays_an_editor_beside_the_game() {
    let (mut editor, dir) = open("cote");
    let id = cube(&mut editor);
    let start = place(&mut editor, id);
    click(&mut editor, "Où lancer le jeu");
    click(&mut editor, "À côté de la scène");
    let saved = Prefs::load(&Prefs::file(&editor.state.recent_file));
    assert_eq!(saved.play_place, PlayPlace::Beside);

    let scene = editor.ui.viewport_rect;
    let eye = editor.viewport.orbit.unwrap().eye();
    click(&mut editor, "Jouer");
    editor.frames(3).unwrap();
    assert_eq!(editor.state.mode(), PlayMode::Playing);
    let (left, game) = (editor.ui.viewport_rect, editor.ui.game_rect);
    assert!(left.width() < scene.width() && left.right() <= game.left());
    assert!(editor.viewport.game.as_ref().unwrap().is_3d);
    assert_eq!(editor.viewport.orbit.unwrap().eye(), eye, "caméra libre");
    assert!(!editor.ui.game_focus, "la souris est sur « Jouer »");
    shoot(&mut editor, "cote");

    // Glisser le cube dans la scène pendant que le jeu tourne.
    let center = editor.ui.viewport_rect.center();
    editor.state.focus_request = Some(Some(id));
    editor.frames(4).unwrap();
    let to = center + egui::vec2(60.0, 0.0);
    editor.drag(center, to, 8).unwrap();
    editor.frames(2).unwrap();
    let moved = place(&mut editor, id);
    assert!((moved - start).length() > 0.1, "{moved}");
    assert_eq!(editor.state.mode(), PlayMode::Playing);
    assert_eq!(editor.state.live_edit_count(), 1);
    // Flèches : la scène aussi.
    editor.key(Key::ArrowRight, Modifiers::NONE).unwrap();
    editor.frames(1).unwrap();
    assert_eq!(editor.state.live_edit_count(), 2);
    let moved = place(&mut editor, id);

    // Souris sur le jeu : il reçoit le clavier.
    editor.move_to(editor.ui.game_rect.center()).unwrap();
    editor.frames(2).unwrap();
    assert!(editor.ui.game_focus);

    click(&mut editor, "Arrêter");
    assert!(editor.ui.dock.find_tab(&Tab::Game).is_none());
    assert!(editor.ui.viewport_rect.width() > left.width() + 50.0);
    assert!((place(&mut editor, id) - start).length() < 1e-9);
    assert!(shown(&editor, "Garder tes changements ?"));
    shoot(&mut editor, "garder");
    click(&mut editor, "Garder");
    assert!(!shown(&editor, "Garder tes changements ?"));
    assert!((place(&mut editor, id) - moved).length() < 1e-3);
    editor.state.undo();
    assert!((place(&mut editor, id) - start).length() < 1e-9);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_game_in_its_window_gets_its_own_panel_and_can_move() {
    let (mut editor, dir) = open("fenetre");
    editor.state.set_play_place(PlayPlace::Window);
    click(&mut editor, "Jouer");
    assert_eq!(editor.ui.os_windows, vec![Tab::Game]);
    assert_eq!(editor.ui.game_window(&mut editor.state), Some(Tab::Game));
    // Changer d'avis pendant la partie.
    editor.state.set_play_place(PlayPlace::Here);
    editor.frames(2).unwrap();
    assert!(editor.ui.os_windows.is_empty() && editor.viewport.game.is_none());
    assert_eq!(editor.state.mode(), PlayMode::Playing);
    editor.state.set_play_place(PlayPlace::Window);
    editor.frames(2).unwrap();
    editor.state.pause();
    editor.frames(2).unwrap();
    assert_eq!(editor.ui.os_windows, vec![Tab::Game], "en pause aussi");
    editor.state.stop();
    editor.frames(2).unwrap();
    assert!(editor.ui.os_windows.is_empty());
    assert!(
        !shown(&editor, "Garder tes changements ?"),
        "rien n'a changé"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_ai_can_choose_the_place_and_keep_the_changes() {
    let (mut editor, dir) = open("outils");
    let mut call = |tool: &str, args: Value| -> Result<Value, String> {
        let content = editor.state.run_tool(tool, args)?;
        let text = content.iter().find_map(|c| match c {
            se_mcp::ToolContent::Text(text) => Some(text.clone()),
            _ => None,
        });
        let text = text.unwrap();
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    };
    let set = call("set_game_view", json!({ "place": "beside" })).unwrap();
    assert_eq!(set["place"], "beside");
    let error = call("set_game_view", json!({ "place": "ailleurs" })).unwrap_err();
    assert!(error.contains("window"), "{error}");
    call("run", json!({})).unwrap();
    let made = json!({ "components": { "Name": "Ajout", "Transform3d": {} } });
    call("create_entity", made).unwrap();
    let error = call("keep_play_changes", json!({})).unwrap_err();
    assert!(error.contains("arrêter"), "{error}");
    let text = call("stop", json!({})).unwrap();
    assert!(
        text.as_str().unwrap().contains("keep_play_changes"),
        "{text}"
    );
    let list = call("list_play_changes", json!({})).unwrap();
    assert_eq!(list["changes"][0]["kind"], "created");
    assert!(call("discard_play_changes", json!({ "ids": [3] })).is_err());
    let kept = call("keep_play_changes", json!({})).unwrap();
    assert_eq!(kept["kept"], 1);
    assert!(editor.state.id_by_name("Ajout").is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Les touches tapées dans la fenêtre du jeu ne bougent pas l'objet choisi dans l'éditeur.
#[test]
fn keys_of_the_game_window_leave_the_scene_alone() {
    let (mut editor, dir) = open("touches");
    let id = cube(&mut editor);
    let start = place(&mut editor, id);
    editor.state.set_play_place(PlayPlace::Window);
    click(&mut editor, "Jouer");
    editor.state.selected = Some(id);
    let ctx = egui::Context::default();
    let press = |editor: &mut HeadlessEditor, key| {
        // La fenêtre principale se dessine avant celle du jeu, comme dans l'éditeur.
        editor.frames(1).unwrap();
        let mut input = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 360.0),
            )),
            ..Default::default()
        };
        input.events.push(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let (ui, state, viewport) = (&mut editor.ui, &mut editor.state, &mut editor.viewport);
        let mut out = ctx.run_ui(input, |root| {
            ui.show_window(root, state, viewport, Tab::Game);
        });
        out.textures_delta.clear();
    };
    for key in [egui::Key::ArrowUp, egui::Key::Delete] {
        press(&mut editor, key);
        assert_eq!(editor.state.live_edit_count(), 0, "{key:?} en jeu");
    }
    editor.state.pause();
    for key in [egui::Key::ArrowUp, egui::Key::Delete] {
        press(&mut editor, key);
        assert_eq!(editor.state.live_edit_count(), 0, "{key:?} en pause");
    }
    press(&mut editor, egui::Key::F5);
    assert_eq!(editor.state.mode(), PlayMode::Playing, "F5 reprend");
    press(&mut editor, egui::Key::F5);
    assert_eq!(editor.state.mode(), PlayMode::Edit, "F5 arrête");
    assert!((place(&mut editor, id) - start).length() < 1e-6);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Les boutons de la partie restent sous la souris quand le jeu démarre ou se met en pause.
#[test]
fn stop_stays_in_place_when_the_game_starts() {
    let (mut editor, dir) = open("boutons");
    let stop = |editor: &mut HeadlessEditor| {
        editor.frames(4).unwrap();
        let found = editor.widgets().iter().find(|w| w.label == "Arrêter");
        found.unwrap().rect.center().x
    };
    let before = stop(&mut editor);
    click(&mut editor, "Jouer");
    assert!((stop(&mut editor) - before).abs() < 1.0, "au lancement");
    click(&mut editor, "Pause");
    assert!((stop(&mut editor) - before).abs() < 1.0, "en pause");
    std::fs::remove_dir_all(dir).unwrap();
}
