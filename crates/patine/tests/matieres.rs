//! Phase 172 : matières par phrase, modification du graphe, échange avec Material Maker.
//! Aucun calcul d'image : ces tests tournent sans carte graphique.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use se_patine::document::Document;
use se_patine::program::Program;
use se_patine::recipes;
use serde_json::{Map, json};

fn none() -> BTreeMap<String, f32> {
    BTreeMap::new()
}

#[test]
fn every_recipe_gives_a_complete_material() {
    let all = recipes::list();
    assert!(all.len() >= 29);
    for (name, _, words) in all {
        let made = recipes::from_text(words.first().unwrap_or(&name)).unwrap();
        let text = made.document.write().unwrap();
        assert_eq!(Document::read(&text).unwrap(), made.document, "{name}");
        let program = Program::material(&made.document.graph(&none()).unwrap()).unwrap();
        assert!(
            program.warnings.is_empty(),
            "{name} : {:?}",
            program.warnings
        );
        assert!(made.document.control("wet").is_ok(), "{name}");
    }
}

#[test]
fn weather_words_set_the_simple_values() {
    let value = |text: &str, name: &str| {
        let made = recipes::from_text(text).unwrap();
        made.document.control(name).unwrap().value
    };
    assert!(value("un mur de briques", "wet") < 0.01);
    assert!(value("un mur de briques mouillé", "wet") > 0.3);
    assert!(value("mur de briques très mouillé", "wet") > value("mur un peu mouillé", "wet"));
    assert!(value("vieux pavés moussus", "moss") > 0.2);
    let known = |text: &str| recipes::from_text(text).unwrap().recipe;
    assert_eq!(known("un mur"), "bricks");
    assert_eq!(known("un mur en pierre"), "stone_wall");
    assert_eq!(known("un mur en béton sale"), "concrete");
}

#[test]
fn live_values_only_make_a_few_different_images() {
    let document = recipes::from_text("mur de briques").unwrap().document;
    let mut prints: Vec<String> = (0..=1000_u16)
        .map(|i| BTreeMap::from([("wet".to_owned(), f32::from(i) / 1000.0)]))
        .map(|v| document.fingerprint(&v))
        .collect();
    prints.dedup();
    assert!((8..=11).contains(&prints.len()), "{}", prints.len());
}

#[test]
fn moving_a_node_keeps_the_images_and_removing_it_cleans_up() {
    let mut document = recipes::from_text("mur de briques").unwrap().document;
    let before = document.fingerprint(&none());
    document.move_node("Temps", [12.0, 34.0]).unwrap();
    assert_eq!(document.positions("")["Temps"], [12.0, 34.0]);
    assert_eq!(document.fingerprint(&none()), before);
    document.remove_node("Temps").unwrap();
    assert!(document.control("wet").is_err());
    document.check().unwrap();
}

#[test]
fn a_wrong_change_says_what_exists() {
    let mut document = Document::empty();
    let error = |r: Result<(), se_patine::PatineError>| r.unwrap_err().to_string();
    let name = document
        .add_node("", "bricks3", None, &Map::new(), None)
        .unwrap();
    let e = error(document.set_param(&name, "lignes", json!(3)));
    assert!(e.contains("rows"), "{e}");
    let e = error(document.remove_node("mur"));
    assert!(e.contains("Material") && e.contains("bricks3"), "{e}");
    let e = error(document.connect((&name, &json!(0)), ("Material", &json!("couleur"))));
    assert!(e.contains("albedo"), "{e}");
}
