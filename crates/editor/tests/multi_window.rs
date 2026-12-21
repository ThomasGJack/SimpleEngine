//! Phase 57 : panneaux détachés dans leurs propres fenêtres (plusieurs écrans).
//!
//! La logique (quels panneaux ont une fenêtre, retour dans l'éditeur, demandes à la boucle
//! de fenêtres) se teste sans écran ; l'ouverture réelle des fenêtres est dans `main.rs`
//! (`cargo run -p editor -- --detach Inspecteur`).

#![allow(clippy::unwrap_used)]

use editor::panels::{EditorUi, Tab, WindowRequest};

#[test]
fn detach_and_attach_move_the_tab() {
    let mut ui = EditorUi::default();
    assert!(ui.dock.find_tab(&Tab::Inspector).is_some());
    ui.detach(Tab::Inspector);
    assert_eq!(ui.os_windows, vec![Tab::Inspector]);
    assert!(
        ui.dock.find_tab(&Tab::Inspector).is_none(),
        "le panneau quitte la fenêtre principale"
    );
    // Déjà détaché : sa fenêtre passe devant, sans doublon.
    ui.detach(Tab::Inspector);
    assert_eq!(ui.os_windows, vec![Tab::Inspector]);
    assert_eq!(
        ui.window_requests,
        vec![WindowRequest::Focus(Tab::Inspector)]
    );

    ui.detach(Tab::Viewport);
    assert_eq!(ui.os_windows, vec![Tab::Inspector, Tab::Viewport]);
    ui.attach(Tab::Inspector);
    assert_eq!(ui.os_windows, vec![Tab::Viewport]);
    assert!(ui.dock.find_tab(&Tab::Inspector).is_some());
    // Ramener un panneau qui n'est pas détaché ne le duplique pas.
    ui.attach(Tab::Inspector);
    let count = ui
        .dock
        .iter_all_tabs()
        .filter(|(_, t)| **t == Tab::Inspector)
        .count();
    assert_eq!(count, 1);
}

#[test]
fn tabs_by_title() {
    assert_eq!(Tab::from_title("inspecteur"), Some(Tab::Inspector));
    assert_eq!(Tab::from_title(" Viewport "), Some(Tab::Viewport));
    assert_eq!(Tab::from_title("rien"), None);
    for tab in Tab::ALL {
        assert_eq!(Tab::from_title(tab.title()), Some(tab));
    }
}
