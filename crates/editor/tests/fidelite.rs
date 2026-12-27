//! Phase 192 : un débutant ouvre le panneau « Fidélité », clique une fois et lit un mot par
//! sujet, sans rien régler. `SE_SHOT_DIR` garde une capture.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use egui::PointerButton;
use se_fidelity::{Board, Desk, Setup};

fn click(editor: &mut HeadlessEditor, label: &str) {
    let at = editor
        .widgets()
        .iter()
        .find(|w| w.label == label)
        .unwrap_or_else(|| panic!("« {label} » absent"))
        .rect
        .center();
    editor.click_at(at, PointerButton::Primary, 1).unwrap();
    editor.frames(3).unwrap();
}

#[test]
fn one_click_says_if_the_engine_is_faithful() {
    let dir = std::env::temp_dir().join(format!("se_panneau_fidelite_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    // Les bancs sans carte graphique : ceux de la lumière ont leur propre test.
    state.engine.world.insert_resource(Desk::new(|_| {
        Ok(Setup {
            board: Board::builtin()?,
            assets: se_starter::engine_assets(),
            machine: "essai".to_owned(),
        })
    }));
    let mut editor = HeadlessEditor::new(state, (1600, 1000)).unwrap();
    editor.ui.welcome.open = false;
    editor.frames(5).unwrap();
    editor.ui.focus_tab(editor::panels::Tab::Fidelity);
    editor.frames(3).unwrap();
    click(&mut editor, "Vérifier le moteur");
    let desk = editor.state.engine.world.resource::<Desk>().clone();
    // Le nombre d'essais grandit avec le moteur : c'est chacun d'eux qui ne doit pas rester bloqué.
    let (mut step, mut since) = (String::new(), Instant::now());
    while let Some((running, _)) = desk.progress().running {
        editor.frame().unwrap();
        if running != step {
            (step, since) = (running, Instant::now());
        }
        assert!(
            since.elapsed() < Duration::from_secs(60),
            "« {step} » bloqué"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(desk.progress().error, None);
    editor.frames(3).unwrap();
    let labels: Vec<&str> = editor.widgets().iter().map(|w| w.label.as_str()).collect();
    for expected in ["Lois de la physique", "fidèle"] {
        assert!(labels.contains(&expected), "{expected} : {labels:?}");
    }
    if let Ok(folder) = std::env::var("SE_SHOT_DIR") {
        editor
            .save_screenshot(&Path::new(&folder).join("panneau-fidelite.png"))
            .unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}
