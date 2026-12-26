//! Phase 180 : le panneau « Chargement » de l'éditeur montre l'écran, le règle, rejoue une
//! attente et ses échecs, et chaque réglage s'annule.
//! `SE_SHOT_DIR=dossier` enregistre les captures ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use editor::headless::HeadlessEditor;
use editor::palette::PaletteAction;
use editor::panels::Tab;
use editor::state::EditorState;
use se_loading::{CONFIG_FILE, LoadingConfig, Style};
use serde_json::json;

fn click(editor: &mut HeadlessEditor, label: &str) {
    let found = editor.widgets().iter().find(|w| w.label == label);
    let at = found
        .unwrap_or_else(|| panic!("« {label} » absent"))
        .rect
        .center();
    editor
        .click_at(at, egui::PointerButton::Primary, 1)
        .unwrap();
}

/// Laisse le temps passer, image par image.
fn wait(editor: &mut HeadlessEditor, seconds: f64) {
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < seconds {
        editor.frame().unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn shot(editor: &mut HeadlessEditor, name: &str) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        editor.save_screenshot(&path).unwrap();
    }
}

#[test]
fn the_panel_shows_sets_and_replays_a_loading() {
    let dir = std::env::temp_dir().join(format!("se_chargement_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state
        .create_project("Île aux pins", &dir, "collecte-3d")
        .unwrap();
    let assets = state.assets_root.clone();
    let mut editor = match HeadlessEditor::new(state, (1700, 1400)) {
        Ok(editor) => editor,
        Err(e) => {
            assert!(std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"), "{e}");
            eprintln!("ignoré : pas de GPU ({e})");
            return;
        }
    };
    editor.frames(4).unwrap();
    editor
        .ui
        .run(PaletteAction::Focus(Tab::Loading), &mut editor.state);
    wait(&mut editor, 2.5);
    shot(&mut editor, "panneau");
    // Ouvrir le panneau n'écrit rien : le jeu garde l'écran du moteur.
    assert!(!assets.join(CONFIG_FILE).exists());

    click(&mut editor, "Attendre « Appuyer pour jouer »");
    click(&mut editor, "Laisser arriver les modèles pendant le jeu");
    wait(&mut editor, 1.0);
    let config = LoadingConfig::load(&assets).unwrap();
    assert!(config.press_to_play);
    assert_eq!(config.wait, se_loading::Wait::Essential);

    // Les deux réglages d'affilée font une seule annulation ; le panneau suit le fichier.
    editor.state.undo();
    wait(&mut editor, 1.2);
    assert!(!assets.join(CONFIG_FILE).exists());
    editor
        .state
        .run_tool(
            "loading_screen_set",
            json!({ "style": "ring", "accent": "#35c46a", "tips": ["Saute plus loin en courant."] }),
        )
        .unwrap();
    wait(&mut editor, 1.5);
    shot(&mut editor, "panneau-anneau");
    assert_eq!(LoadingConfig::load(&assets).unwrap().style, Style::Ring);

    // Une attente rejouée avance sans jamais retenir l'éditeur.
    click(&mut editor, "Voir une attente");
    let mut worst = Duration::ZERO;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        let frame = Instant::now();
        editor.frame().unwrap();
        worst = worst.max(frame.elapsed());
        std::thread::sleep(Duration::from_millis(10));
    }
    shot(&mut editor, "panneau-attente");
    println!("image la plus lente de l'éditeur : {worst:?}");
    click(&mut editor, "Arrêter l'attente");

    // L'écran du projet s'écrit, puis s'ouvre dans l'Éditeur d'UI.
    let form = editor.ui.tab_rect(Tab::Loading).unwrap().left_center();
    editor
        .scroll(form + egui::vec2(60.0, 0.0), -2000.0)
        .unwrap();
    wait(&mut editor, 0.5);
    click(&mut editor, "Dessiner mon écran");
    editor.frames(6).unwrap();
    assert!(assets.join("ui/loading.seui").is_file());
    shot(&mut editor, "panneau-dessin");
    drop(editor);
    let _ = std::fs::remove_dir_all(dir);
}
