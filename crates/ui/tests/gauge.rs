//! Cadran (`gauge`) et affichage sous condition (`visible_if`).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::Vec2;
use se_ui::{DrawCmd, Font, ScreenDoc, Theme, UiFlow, UiInput};
use serde_json::{Value, json};

const SIZE: Vec2 = Vec2::new(1280.0, 720.0);

fn flow(root: Value) -> UiFlow {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let font = Font::from_file(assets.join("fonts/Manrope.ttf")).unwrap();
    let mut flow = UiFlow::new(assets.join("ui"), font, Theme::forge_doux()).unwrap();
    let doc = json!({ "version": 1, "name": "essai", "hud": true, "root": root }).to_string();
    flow.insert(ScreenDoc::parse(&doc, "essai").unwrap())
        .unwrap();
    flow.reset("essai").unwrap();
    flow.frame(&UiInput::default(), SIZE).unwrap();
    flow
}

fn refused(root: Value) -> String {
    let doc = json!({ "version": 1, "name": "essai", "root": root }).to_string();
    ScreenDoc::parse(&doc, "essai").unwrap_err().to_string()
}

fn drawn(flow: &UiFlow) -> Vec<DrawCmd> {
    flow.top().unwrap().draw_list()
}

fn arcs(flow: &UiFlow) -> Vec<(f32, f32, f32)> {
    drawn(flow)
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Arc {
                radius,
                start,
                sweep,
                ..
            } => Some((*radius, start.to_degrees(), sweep.to_degrees())),
            _ => None,
        })
        .collect()
}

fn dial(more: Value) -> Value {
    let mut node = json!({ "type": "gauge", "id": "essai.cadran", "width": 200, "alt": "Régime",
        "bind": "Voiture.Moteur.rpm", "bind_max": "Voiture.Moteur.max", "bind_red": "Voiture.Moteur.rouge" });
    let fields = more.as_object().unwrap().clone();
    node.as_object_mut().unwrap().extend(fields);
    node
}

fn engine(path: &str) -> Option<Value> {
    match path {
        "Voiture.Moteur.rpm" => Some(json!(4000)),
        "Voiture.Moteur.max" => Some(json!(8000)),
        "Voiture.Moteur.rouge" => Some(json!(6000)),
        "Voiture.Moteur.conduite" => Some(json!(true)),
        "Voiture.Moteur.rapport" => Some(json!("R")),
        _ => None,
    }
}

#[test]
fn the_arc_follows_the_bound_value() {
    let mut flow = flow(dial(json!({})));
    flow.apply_bindings(&engine);
    let arcs = arcs(&flow);
    // Fond, zone rouge, puis la valeur : la moitié de 270 degrés, depuis -135.
    assert_eq!(arcs.len(), 3, "{arcs:?}");
    let near = |(r, a, b): (f32, f32, f32), wanted: (f32, f32)| {
        assert!((r - 100.0).abs() < 0.1, "{r}");
        assert!(
            (a - wanted.0).abs() < 0.1 && (b - wanted.1).abs() < 0.1,
            "{a} {b}"
        );
    };
    near(arcs[0], (-135.0, 202.5));
    near(arcs[1], (67.5, 67.5));
    near(arcs[2], (-135.0, 135.0));
}

#[test]
fn a_needle_and_numbered_marks() {
    let mut flow = flow(dial(json!({ "needle": true, "step": 1000, "unit": 1000 })));
    flow.apply_bindings(&engine);
    let commands = drawn(&flow);
    let numbers: Vec<&str> = commands
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text { text, size, .. } => {
                assert!(*size >= 12.0);
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(numbers, ["0", "1", "2", "3", "4", "5", "6", "7", "8"]);
    // À mi-course de 270 degrés, l'aiguille est verticale.
    let needle = commands.iter().find_map(|c| match c {
        DrawCmd::Shape { rotation, .. } => Some(*rotation),
        _ => None,
    });
    assert!(needle.unwrap().abs() < 1e-3);
}

#[test]
fn the_screen_reader_says_the_value() {
    let mut flow = flow(dial(json!({})));
    flow.apply_bindings(&engine);
    let found = flow
        .top()
        .unwrap()
        .access_nodes()
        .into_iter()
        .find(|n| n.name == "Régime")
        .unwrap();
    assert_eq!(found.value, "4000");
}

#[test]
fn a_bad_dial_says_what_is_expected() {
    let error = refused(dial(json!({ "sweep": 500 })));
    assert!(error.contains("sweep") && error.contains("360"), "{error}");
    let error = refused(dial(json!({ "step": -1 })));
    assert!(error.contains("step"), "{error}");
    let error = refused(json!({ "type": "text", "text": "a", "visible_if": "vitesse" }));
    assert!(error.contains("Entité.Composant.champ"), "{error}");
    let error = refused(json!({ "type": "cadran" }));
    assert!(error.contains("gauge"), "{error}");
}

fn shown(condition: &str) -> bool {
    let mut flow = flow(json!({ "type": "panel", "children": [
        { "type": "panel", "visible_if": condition, "children": [
            { "type": "text", "text": "Compteur" },
            { "type": "button", "id": "essai.b", "text": "Bouton", "action": "x" }] },
        { "type": "text", "text": "Toujours" }] }));
    flow.apply_bindings(&engine);
    let texts = drawn(&flow)
        .iter()
        .filter(
            |c| matches!(c, DrawCmd::Text { text, .. } if text == "Compteur" || text == "Bouton"),
        )
        .count();
    let ui = flow.top().unwrap();
    let visible = texts == 2;
    // Caché : ni dessiné, ni focalisable, ni lu.
    assert_eq!(texts, if visible { 2 } else { 0 });
    assert_eq!(ui.focusables().len(), usize::from(visible));
    assert_eq!(
        ui.access_nodes().iter().any(|n| n.name == "Compteur"),
        visible
    );
    visible
}

#[test]
fn a_panel_shows_only_when_its_condition_holds() {
    for yes in [
        "Voiture.Moteur.conduite",
        "Voiture.Moteur.rpm",
        "!Voiture.Moteur.absent",
        "Voiture.Moteur.rapport == R",
        "Voiture.Moteur.rapport != N",
        "Voiture.Moteur.rpm >= 4000",
        "Voiture.Moteur.rpm < 6000",
    ] {
        assert!(shown(yes), "{yes}");
    }
    for no in [
        "!Voiture.Moteur.conduite",
        "Voiture.Moteur.absent",
        "Voiture.Moteur.rapport == N",
        "Voiture.Moteur.rpm > 4000",
        "Voiture.Moteur.absent > 1",
    ] {
        assert!(!shown(no), "{no}");
    }
}

#[test]
fn a_panel_that_comes_back_has_its_place() {
    let mut flow = flow(json!({ "type": "panel", "children": [
        { "type": "gauge", "id": "essai.g", "width": 120, "visible_if": "A.B.c" },
        { "type": "text", "id": "essai.t", "text": "Dessous" }] }));
    let y = |flow: &UiFlow| {
        let ui = flow.top().unwrap();
        ui.rect(ui.find("essai.t").unwrap()).unwrap().y
    };
    let with = y(&flow);
    flow.apply_bindings(&|_| None);
    let without = y(&flow);
    assert!(with - without >= 119.0, "{with} {without}");
    flow.apply_bindings(&|_| Some(json!(1)));
    assert!((y(&flow) - with).abs() < 0.5);
    assert_eq!(arcs(&flow).len(), 1);
}
