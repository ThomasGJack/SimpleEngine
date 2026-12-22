//! Critère de la phase 152, rejoué à chaque CI.

#![allow(clippy::unwrap_used)]

use se_matter::{Library, Origin, Property, Quantity, State, Surface, impact_restitution};
use serde_json::{Value, json};

fn library() -> &'static Library {
    Library::builtin().unwrap()
}

fn all_quantities(library: &Library) -> Vec<(String, Property, &Quantity)> {
    let elements = library
        .elements()
        .iter()
        .flat_map(|e| e.properties.iter().map(move |(p, q)| (e.id.clone(), *p, q)));
    let materials = library
        .materials()
        .flat_map(|m| m.properties.iter().map(move |(p, q)| (m.id.clone(), *p, q)));
    elements.chain(materials).collect()
}

#[test]
fn every_element_and_enough_materials_with_unit_and_source() {
    let library = library();
    let numbers: Vec<u8> = library.elements().iter().map(|e| e.number).collect();
    assert_eq!(numbers, (1..=118).collect::<Vec<u8>>());
    assert!(
        library.materials().count() >= 300,
        "{}",
        library.materials().count()
    );

    for (id, property, q) in all_quantities(library) {
        assert_eq!(q.unit, property.unit(), "{id}");
        assert!(q.temperature > 0.0, "{id}");
        let source = library.source(&q.source).unwrap();
        assert!(
            source.url.starts_with("https://") && !source.licence.is_empty(),
            "{}",
            q.source
        );
        assert!(!source.url.contains("matweb"), "redistribution interdite");
        // Une propriété chiffrée vient toujours d'une source, jamais d'un réglage du moteur.
        assert_ne!(q.source, "simpleengine", "{id}, {}", property.key());
    }
}

/// Tirage reproductible (xorshift) de 50 valeurs parmi celles qu'une seconde source couvre.
#[test]
fn fifty_random_values_are_confirmed_by_a_second_source() {
    let covered: Vec<_> = all_quantities(library())
        .into_iter()
        .filter(|(_, _, q)| q.check.is_some())
        .collect();
    assert!(
        covered.len() > 500,
        "{} valeurs à deux sources",
        covered.len()
    );
    let mut state = 152_u64;
    let mut drawn = std::collections::BTreeSet::new();
    while drawn.len() < 50 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        drawn.insert((state % covered.len() as u64) as usize);
    }
    for index in drawn {
        let (id, property, q) = &covered[index];
        let check = q.check.as_ref().unwrap();
        assert_ne!(check.source, q.source);
        let gap = (check.value - q.value).abs() / q.value.abs().max(check.value.abs());
        let inside = q
            .range
            .is_some_and(|[low, high]| (low..=high).contains(&check.value));
        println!(
            "{id:32} {:24} {:>10} ({}) / {:>10} ({})",
            property.key(),
            q.value,
            q.source,
            check.value,
            check.source
        );
        assert!(
            gap <= 0.30 || inside,
            "{id}, {} : {} contre {}",
            property.key(),
            q.value,
            check.value
        );
        assert!(!q.note.as_ref().is_some_and(|n| n.contains("désaccord")) || inside);
    }
}

#[test]
fn never_measured_stays_unknown() {
    let library = library();
    let oganesson = library.element("Og").unwrap();
    assert_eq!(oganesson.state, State::Unknown);
    assert!(oganesson.get(Property::Density).is_none());
    assert!(oganesson.get(Property::MeltingPoint).is_none());
    let error = library.material("adamantium").unwrap_err().to_string();
    assert!(
        error.contains("adamantium") && error.contains("proches"),
        "{error}"
    );
}

#[test]
fn states_at_room_temperature() {
    let library = library();
    let of = |state| -> Vec<&str> {
        library
            .elements()
            .iter()
            .filter(|e| e.state == state)
            .map(|e| e.symbol.as_str())
            .collect()
    };
    assert_eq!(of(State::Liquid), ["Br", "Hg"]);
    assert_eq!(
        of(State::Gas),
        ["H", "He", "N", "O", "F", "Ne", "Cl", "Ar", "Kr", "Xe", "Rn"]
    );
}

/// L'or, le cuivre et l'aluminium n'ont aucune couleur saisie : elle sort de l'indice optique.
#[test]
fn metals_take_their_true_colour_from_the_optical_index() {
    let library = library();
    let polished = library.finish("poli").unwrap();
    // Couleurs publiées par Physically Based (CC0), calculées par d'autres, en partie depuis
    // d'autres mesures (Babar pour l'or et l'argent, Cheng pour l'aluminium).
    for (name, expected) in [
        ("or", [1.0, 0.773, 0.307]),
        ("cuivre", [0.932, 0.623, 0.522]),
        ("aluminium", [0.916, 0.923, 0.924]),
        ("argent", [0.991, 0.985, 0.974]),
    ] {
        let material = library.material(name).unwrap();
        assert!(
            material.color.is_none(),
            "{name} : couleur saisie à la main"
        );
        let look = library.appearance(material, polished, false);
        assert_eq!(look.color_origin, Origin::Computed);
        assert_eq!(look.metallic, 1.0);
        println!("{name} : {:?}", look.base_color);
        for (got, want) in look.base_color.into_iter().zip(expected) {
            assert!(
                (got - want).abs() < 0.06,
                "{name} : {:?} au lieu de {expected:?}",
                look.base_color
            );
        }
    }
}

fn crate_object() -> serde_json::Map<String, Value> {
    let Value::Object(map) = json!({
        "Model3d": { "path": "@cube" },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.02] } }, "sensor": false }
    }) else {
        unreachable!()
    };
    map
}

#[test]
fn choosing_a_material_sets_weight_friction_rebound_sound_and_look() {
    let library = library();
    let mut seen = Vec::new();
    for name in ["acier", "chêne", "verre"] {
        let plan = se_matter::plan_object(library, &crate_object(), name, None, false).unwrap();
        let get = |component: &str| {
            &plan
                .components
                .iter()
                .find(|(n, _)| *n == component)
                .unwrap()
                .1
        };
        let collider = get("Collider3d");
        assert_eq!(
            collider["shape"]["box"]["half_extents"][0], 0.5,
            "la forme est gardée"
        );
        let numbers: Vec<f64> = [
            &collider["density"],
            &collider["friction"],
            &collider["restitution"],
            &get("AudioOccluder")["absorption"],
        ]
        .into_iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
        assert_ne!(plan.physics.density.origin, Origin::EngineDefault);
        assert_ne!(plan.physics.friction.origin, Origin::EngineDefault);
        assert_ne!(plan.physics.restitution.origin, Origin::EngineDefault);
        assert!(get("Material3d")["base_color"].is_array());
        println!("{name} : {numbers:?} {:?}", plan.assumptions);
        seen.push((numbers, get("Material3d").clone()));
    }
    for i in 0..3 {
        let other = &seen[(i + 1) % 3];
        assert!(
            seen[i].0.iter().zip(&other.0).all(|(a, b)| a != b),
            "{:?}",
            seen
        );
        assert_ne!(seen[i].1, other.1);
    }
}

#[test]
fn contacts_prefer_the_most_precise_measured_pair() {
    let library = library();
    let m = |name: &str| library.material(name).unwrap();
    let steel = library.contact(m("acier"), m("acier"), Surface::Dry);
    assert_eq!(steel.static_friction.origin, Origin::Measured);
    assert!((steel.static_friction.value - 0.77).abs() < 1e-9);
    let oiled = library.contact(m("acier"), m("acier"), Surface::Lubricated);
    assert!(oiled.static_friction.value < 0.1);
    let ice = library.contact(m("acier"), m("glace"), Surface::Dry);
    assert!(ice.static_friction.value < 0.05 && ice.kinetic_friction.value < 0.05);
    // Chêne sur acier : pas de paire « chêne/acier », la paire bois/métal s'applique.
    let oak = library.contact(m("chêne"), m("acier"), Surface::Dry);
    assert_eq!(oak.static_friction.origin, Origin::Measured);
    assert_eq!(
        library
            .contact(m("acier"), m("chêne"), Surface::Dry)
            .static_friction,
        oak.static_friction
    );
    // Pneu : moins d'adhérence sur béton mouillé.
    let tyre = |s| {
        library
            .contact(m("caoutchouc"), m("béton"), s)
            .kinetic_friction
            .value
    };
    assert!(tyre(Surface::Wet) < tyre(Surface::Dry));
    // Paire jamais mesurée : utilisable, mais annoncée.
    let odd = library.contact(m("cuir"), m("neige"), Surface::Dry);
    assert_eq!(odd.static_friction.origin, Origin::EngineDefault);
}

#[test]
fn metal_rebound_follows_johnson() {
    // Acier doux contre acier doux à 1 m/s, calcul refait à la main : e = 0,56.
    let reduced = 210e9 / (2.0 * (1.0 - 0.09));
    let e = impact_restitution(705e6, reduced, 7872.0, 1.0);
    assert!((e - 0.558).abs() < 0.005, "{e}");
    // e varie comme V^(-1/4).
    let faster = impact_restitution(705e6, reduced, 7872.0, 16.0);
    assert!((faster / e - 0.5).abs() < 1e-9);
    // Le plomb s'écrase, l'acier rebondit.
    let library = library();
    let m = |name: &str| library.material(name).unwrap();
    let rebound = |name: &str| library.contact(m(name), m(name), Surface::Dry).restitution;
    assert_eq!(rebound("plomb").origin, Origin::Computed);
    assert!(rebound("plomb").value < rebound("acier").value);
}

#[test]
fn wet_and_rusted_change_the_object() {
    let library = library();
    let plan =
        |name, finish, wet| se_matter::plan_object(library, &crate_object(), name, finish, wet);
    let dry = plan("béton", None, false).unwrap().appearance;
    let wet = plan("béton", None, true).unwrap().appearance;
    assert!(wet.base_color[0] < dry.base_color[0] && wet.roughness < dry.roughness);
    let rusted = plan("acier", Some("rouillé"), false).unwrap().appearance;
    assert_eq!(rusted.pattern, "rust");
    let refused = plan("or", Some("rouillé"), false).unwrap_err().to_string();
    assert!(refused.contains("rouillent"), "{refused}");
    assert!(plan("inox", Some("rouillé"), false).is_err());
}

#[test]
fn a_game_adds_its_own_material() {
    let mut library = library().clone();
    let text = r#"
version = 1
[source.carnet]
title = "Mesures de l'atelier"
url = "https://example.org"
licence = "CC0-1.0"
[[material]]
id = "bois_elfique"
family = "wood"
name_fr = "Bois elfique"
name_en = "Elven wood"
tags = ["wood"]
density = { value = 300.0, unit = "kg/m3", source = "carnet" }
"#;
    assert_eq!(library.add_text("jeu.semat", text).unwrap(), 1);
    let elven = library.material("bois elfique").unwrap();
    assert_eq!(library.physics(elven, false).density.value, 300.0);
    assert_eq!(
        library.physics(elven, false).friction.origin,
        Origin::Measured,
        "frottement bois sur bois"
    );

    let before = library.materials().count();
    for (bad, expected) in [
        (text.replace("kg/m3", "g/cm3"), "unité « g/cm3 »"),
        (
            text.replace("source = \"carnet\"", "source = \"forum\""),
            "source « forum » non déclarée",
        ),
        (
            text.replace("density", "densite"),
            "clé « densite » inconnue",
        ),
        (text.replace("300.0", "300000.0"), "hors des bornes"),
    ] {
        let error = library.add_text("jeu.semat", &bad).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(
        library.materials().count(),
        before,
        "un fichier refusé ne change rien"
    );
}

#[test]
fn search_puts_the_exact_name_first() {
    for name in ["acier", "chêne", "verre", "or"] {
        let exact = library().material(name).unwrap();
        assert_eq!(library().search(name, None)[0].id, exact.id, "{name}");
    }
}
