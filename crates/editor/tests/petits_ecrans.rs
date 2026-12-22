//! Petites fenêtres : les boutons importants restent visibles en entier, sans se recouvrir.
#![allow(clippy::unwrap_used)]

use editor::headless::{HeadlessEditor, Widget};
use editor::state::EditorState;

const SCREENS: [(u32, u32); 3] = [(800, 600), (1024, 640), (1366, 768)];

fn check(editor: &HeadlessEditor, screen: (u32, u32), what: &str, labels: &[&str]) {
    let button = |w: &&Widget| w.role != egui::accesskit::Role::Label;
    let found: Vec<&Widget> = labels
        .iter()
        .map(|label| {
            editor
                .widgets()
                .iter()
                .filter(button)
                .find(|w| w.label == *label)
                .unwrap_or_else(|| panic!("{what}, {screen:?} : « {label} » absent"))
        })
        .collect();
    let (width, height) = (screen.0 as f32, screen.1 as f32);
    for (i, w) in found.iter().enumerate() {
        let r = w.rect;
        assert!(
            r.left() >= 0.0 && r.right() <= width && r.bottom() <= height,
            "{what}, {screen:?} : « {} » sort de la fenêtre ({r:?})",
            w.label
        );
        for other in &found[..i] {
            let shared = r.intersect(other.rect);
            assert!(
                shared.width() < 2.0 || shared.height() < 2.0,
                "{what}, {screen:?} : « {} » recouvre « {} »",
                w.label,
                other.label
            );
        }
    }
}

#[test]
fn important_buttons_stay_visible_in_small_windows() {
    let root = std::env::temp_dir().join(format!("se_petits_ecrans_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for screen in SCREENS {
        for template in ["plateforme-2d", "arene-multijoueur"] {
            let dir = root.join(format!("{}-{template}", screen.0));
            std::fs::create_dir_all(&dir).unwrap();
            let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
            state.recent_file = dir.join("projets.json");
            state.projects_dir.clone_from(&dir);
            state
                .create_project("Le très long nom de mon tout premier jeu", &dir, template)
                .unwrap();
            state.start_mcp();
            let mut editor = HeadlessEditor::new(state, screen).unwrap();
            editor.frames(12).unwrap();
            let ai = editor.state.ai_status().label();
            let mut labels = vec![
                "Fichier",
                "Aide",
                "Paramètres",
                ai.as_str(),
                "Simple",
                "Complet",
                "Chercher une commande",
                "Jouer",
                "Exporter",
                "Ajouter",
                "Autres",
                "Supprimer",
            ];
            if template == "arene-multijoueur" {
                labels.push("Jouer à plusieurs");
            }
            check(&editor, screen, template, &labels);
            editor.ui.open_learn();
            editor.frames(20).unwrap();
            check(
                &editor,
                screen,
                &format!("{template}, aide ouverte"),
                &labels,
            );
        }
    }
    let _ = std::fs::remove_dir_all(root);
}
