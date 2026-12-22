//! Validation de la phase 165 : tout ce qui s'active dans l'éditeur a un nom lisible par un
//! lecteur d'écran, dans la fenêtre principale et dans chaque panneau.
//!
//! Sans GPU (matériel ou logiciel), le test est ignoré, sauf si `SE_REQUIRE_GPU=1`.
#![allow(clippy::unwrap_used)]

mod commun;

use std::collections::BTreeSet;

use commun::Bench;
use editor::panels::{EditorUi, Tab};
use editor::viewport::Viewport;
use egui::accesskit::{Action, Node, NodeId, Role, TreeUpdate};
use se_render::GpuContext;

/// Contrôles qu'on peut activer et que rien ne nomme.
fn unnamed(update: &TreeUpdate) -> BTreeSet<String> {
    let name = |n: &Node| -> bool {
        let said = |t: Option<&str>| t.is_some_and(|t| t.chars().any(char::is_alphanumeric));
        // Un nombre ou un texte saisi ne dit pas de quoi il s'agit.
        said(n.label())
            || n.labelled_by()
                .iter()
                .any(|id| find(update, *id).is_some_and(|l| said(l.label()) || said(l.value())))
    };
    update
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| {
            matches!(
                n.role(),
                Role::Button
                    | Role::CheckBox
                    | Role::ComboBox
                    | Role::Slider
                    | Role::SpinButton
                    | Role::TextInput
                    | Role::MultilineTextInput
                    | Role::RadioButton
                    | Role::ColorWell
                    | Role::Link
            ) && (n.supports_action(Action::Click) || n.supports_action(Action::Focus))
        })
        .filter(|n| !name(n))
        .map(|n| {
            format!(
                "{:?} « {} »",
                n.role(),
                n.label().or(n.value()).unwrap_or_default()
            )
        })
        .collect()
}

fn find(update: &TreeUpdate, id: NodeId) -> Option<&Node> {
    update.nodes.iter().find(|(i, _)| *i == id).map(|(_, n)| n)
}

#[test]
fn every_control_of_the_editor_has_a_name() {
    let gpu = match GpuContext::new_headless() {
        Ok(gpu) => gpu,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("sans GPU, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let mut bench = Bench::new("collecte-3d");
    let id = bench.named("heros");
    bench.tool("select_entity", serde_json::json!({ "id": id.0 }));
    let mut viewport = Viewport::new(&gpu, &bench.state.assets_root);
    let mut ui_state = EditorUi::default();
    let egui = egui::Context::default();
    editor::theme::apply(&egui);
    egui.enable_accesskit();
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 1000.0),
        )),
        ..egui::RawInput::default()
    };
    let mut wrong = Vec::new();
    for tab in [None].into_iter().chain(Tab::ALL.into_iter().map(Some)) {
        let mut last = None;
        // Une image pour la mise en page, une pour le contenu.
        for _ in 0..2 {
            let mut out = egui.run_ui(input(), |ui| match tab {
                None => ui_state.show(ui, &mut bench.state, &mut viewport),
                Some(tab) => ui_state.show_window(ui, &mut bench.state, &mut viewport, tab),
            });
            out.textures_delta.clear();
            last = out.platform_output.accesskit_update.take();
        }
        let mut update = last.expect("arbre d'accessibilité");
        editor::reader::name_controls(&mut update);
        assert!(update.nodes.len() > 1, "{tab:?} : arbre vide");
        for control in unnamed(&update) {
            wrong.push(format!("{} : {control}", tab.map_or("éditeur", Tab::title)));
        }
    }
    assert!(
        wrong.is_empty(),
        "contrôles sans nom :\n{}",
        wrong.join("\n")
    );
}
