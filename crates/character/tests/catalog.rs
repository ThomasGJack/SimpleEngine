//! Catalogue réel, tirage au hasard, validation et modification partielle.

#![allow(clippy::unwrap_used)]

use std::collections::HashSet;

use se_character::{Catalog, Character};
use serde_json::json;

fn catalog() -> Catalog {
    Catalog::load(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
        .unwrap()
}

#[test]
fn random_characters_are_valid_distinct_and_deterministic() {
    let catalog = catalog();
    let mut seen = HashSet::new();
    for seed in 0..200 {
        let c = Character::random(&catalog, seed);
        c.validate(&catalog).unwrap();
        assert_eq!(c, Character::random(&catalog, seed));
        seen.insert(c.to_pretty_json());
    }
    assert_eq!(seen.len(), 200);
}

#[test]
fn patch_is_validated_with_readable_errors() {
    let catalog = catalog();
    let c = Character::random(&catalog, 7);
    let longs = c
        .patched(
            &json!({"parts": {"cheveux": "cheveux_longs", "chapeau": null}}),
            &catalog,
        )
        .unwrap();
    assert_eq!(longs.parts["cheveux"], "cheveux_longs");
    assert!(!longs.parts.contains_key("chapeau"));
    let err = c
        .patched(&json!({"parts": {"cheveux": "crete"}}), &catalog)
        .unwrap_err()
        .to_string();
    assert!(err.contains("cheveux_courts"), "{err}");
    let err = c
        .patched(&json!({"parts": {"corps": null}}), &catalog)
        .unwrap_err()
        .to_string();
    assert!(err.contains("obligatoire"), "{err}");
    let err = c
        .patched(&json!({"colors": {"peau": "rose"}}), &catalog)
        .unwrap_err()
        .to_string();
    assert!(err.contains("#rrggbb"), "{err}");
    let err = c
        .patched(&json!({"morphs": {"ailes": 0.5}}), &catalog)
        .unwrap_err()
        .to_string();
    assert!(err.contains("disponibles"), "{err}");
}

#[test]
fn draw_parts_follow_slots() {
    let catalog = catalog();
    let c = Character::random(&catalog, 3);
    let parts = c.draw_parts(&catalog);
    assert_eq!(parts[0].slot, "corps");
    assert!(parts.iter().all(|p| p.model.starts_with("characters/")));
}
