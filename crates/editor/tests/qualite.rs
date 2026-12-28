//! Qualité de l'image dans l'éditeur : un choix pour la vue de la scène, un autre pour l'essai.
#![allow(clippy::unwrap_used)]

use editor::headless::HeadlessEditor;
use editor::prefs::Prefs;
use editor::quality::PreviewQuality;
use editor::state::EditorState;
use egui::PointerButton;
use se_ecs::{RenderInfo, RenderQuality};
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn open(name: &str) -> (HeadlessEditor, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_qualite_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir.clone_from(&dir);
    state
        .create_project("Qualité", &dir, "collecte-3d")
        .unwrap();
    // Le jeu demande une qualité moyenne.
    state
        .run_tool("set_render_quality", json!({ "quality": "medium" }))
        .unwrap();
    let mut editor = HeadlessEditor::new(state, (1280, 800)).unwrap();
    editor.frames(4).unwrap();
    (editor, dir)
}

/// Préréglage de la dernière image.
fn drawn(editor: &HeadlessEditor) -> String {
    let info = editor.state.engine.world.resource::<RenderInfo>();
    info.effective["quality"].as_str().unwrap().to_lowercase()
}

fn tool(editor: &mut HeadlessEditor, name: &str, args: Value) -> Result<String, String> {
    let content = editor.state.run_tool(name, args)?;
    Ok(content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(text) => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default())
}

fn click(editor: &mut HeadlessEditor, label: &str, rank: usize) {
    let at = editor
        .widgets()
        .iter()
        .filter(|w| w.label == label && w.role != egui::accesskit::Role::Label)
        .nth(rank)
        .unwrap_or_else(|| panic!("« {label} » absent"))
        .rect
        .center();
    editor.click_at(at, PointerButton::Primary, 1).unwrap();
    editor.frames(3).unwrap();
}

/// Image de l'éditeur dans `SE_SHOT_DIR`, s'il est donné.
fn shoot(editor: &mut HeadlessEditor, name: &str) {
    let Some(dir) = std::env::var_os("SE_SHOT_DIR") else {
        return;
    };
    editor.set_render_scale(1.0);
    editor.set_density(2.0);
    editor.frames(12).unwrap();
    let file = std::path::Path::new(&dir).join(format!("{name}.png"));
    editor.save_screenshot(&file).unwrap();
    editor.set_density(1.0);
    editor.set_render_scale(0.2);
    editor.frames(2).unwrap();
}

#[test]
fn the_scene_and_the_trial_have_their_own_quality() {
    let (mut editor, dir) = open("souris");
    let scene = editor.state.scene_path.clone().unwrap();
    editor.state.save_scene();
    let saved = std::fs::read(&scene).unwrap();
    assert_eq!(drawn(&editor), "medium", "celle du jeu au départ");

    click(&mut editor, "Qualité de l'image", 0);
    click(&mut editor, "Faible", 0);
    assert_eq!(drawn(&editor), "low");
    // Le menu reste ouvert pour l'autre réglage.
    click(&mut editor, "Haute", 1);
    assert_eq!(drawn(&editor), "low", "l'essai n'a pas commencé");
    shoot(&mut editor, "menu-scene-faible");
    let chosen = PreviewQuality {
        scene: Some(RenderQuality::Low),
        play: Some(RenderQuality::High),
    };
    assert_eq!(editor.state.quality(), chosen);

    editor.state.play();
    editor.frames(3).unwrap();
    assert_eq!(drawn(&editor), "high");
    shoot(&mut editor, "essai-haute");
    editor.state.pause();
    editor.frames(2).unwrap();
    assert_eq!(drawn(&editor), "high", "en pause, l'image ne change pas");
    editor.state.stop();
    editor.frames(3).unwrap();
    assert_eq!(drawn(&editor), "low");

    // Ni la scène ni ses réglages n'ont bougé ; le choix attend le prochain lancement.
    assert!(!editor.state.has_unsaved_changes());
    editor.state.save_scene();
    assert_eq!(std::fs::read(&scene).unwrap(), saved);
    let file = Prefs::file(&editor.state.recent_file);
    assert_eq!(Prefs::load(&file).quality, chosen);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_ai_reads_and_changes_it_and_captures_the_real_game() {
    let (mut editor, dir) = open("mcp");
    let set = tool(&mut editor, "set_view_quality", json!({ "scene": "low" })).unwrap();
    let set: Value = serde_json::from_str(&set).unwrap();
    assert_eq!(set, json!({ "scene": "low", "play": "game" }));
    editor.frames(2).unwrap();
    assert_eq!(drawn(&editor), "low");
    let read = tool(&mut editor, "get_render_settings", json!({})).unwrap();
    let read: Value = serde_json::from_str(&read).unwrap();
    assert_eq!(read["editor_quality"], "low");
    assert_eq!(read["scene_settings"]["quality"], "medium");

    // La capture montre le jeu, puis la vue garde sa qualité.
    tool(
        &mut editor,
        "screenshot",
        json!({ "width": 320, "height": 180 }),
    )
    .unwrap();
    assert_eq!(drawn(&editor), "medium");
    editor.frames(1).unwrap();
    assert_eq!(drawn(&editor), "low");

    let error = tool(&mut editor, "set_view_quality", json!({ "play": "belle" })).unwrap_err();
    assert!(error.contains("game, low, medium, high, ultra"), "{error}");
    tool(&mut editor, "set_view_quality", json!({ "scene": "game" })).unwrap();
    editor.frames(1).unwrap();
    assert_eq!(drawn(&editor), "medium");
    let file = Prefs::file(&editor.state.recent_file);
    assert_eq!(Prefs::load(&file).quality, PreviewQuality::default());
    let _ = std::fs::remove_dir_all(dir);
}

/// Phase 175 : le réglage automatique se lance du menu, puis sert à l'essai seulement.
#[test]
fn the_machine_is_tuned_from_the_menu_and_only_the_trial_changes() {
    let (mut editor, dir) = open("reglage");
    editor.state.save_scene();
    editor.state.tune_size = Some((96, 54));
    click(&mut editor, "Qualité de l'image", 0);
    click(&mut editor, "120 images/s", 0);
    let world = &editor.state.engine.world;
    assert!(se_ecs::AutoTune::active(world), "la recherche a commencé");
    click(&mut editor, "Arrêter le réglage", 0);
    assert!(!se_ecs::AutoTune::active(&editor.state.engine.world));

    let ask = json!({ "fps": 500, "seconds": 5, "width": 96, "height": 54 });
    tool(&mut editor, "auto_tune", ask).unwrap();
    for _ in 0..3000 {
        editor.state.update(std::time::Duration::from_millis(1));
        if !se_ecs::AutoTune::active(&editor.state.engine.world) {
            break;
        }
    }
    let status = tool(&mut editor, "auto_tune_status", json!({})).unwrap();
    let status: Value = serde_json::from_str(&status).unwrap();
    let found = &status["report"]["scenes"][0];
    assert_eq!(found["presets"].as_object().unwrap().len(), 4, "{status}");
    let quality = found["settings"]["quality"].as_str().unwrap().to_owned();
    editor.frames(3).unwrap();
    shoot(&mut editor, "reglage-fini");
    assert_eq!(drawn(&editor), "medium", "la scène garde la qualité du jeu");
    editor.state.play();
    editor.frames(3).unwrap();
    assert_eq!(drawn(&editor), quality);
    editor.state.stop();
    editor.frames(2).unwrap();
    assert_eq!(drawn(&editor), "medium");
    assert!(!editor.state.has_unsaved_changes());
    let _ = std::fs::remove_dir_all(dir);
}
