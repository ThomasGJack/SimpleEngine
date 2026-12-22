//! Validation phase 108 : chaque modèle de projet est jouable dès sa création. L'IA joue avec
//! les mêmes outils que l'utilisateur (`create_project`, `press_action`, `screenshot`).
#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use serde_json::json;

#[test]
fn platformer_hero_walks_jumps_and_takes_coins() {
    const T: &str = "Transform";
    let mut b = Bench::new("plateforme-2d");
    b.press(&[], 20);
    b.capture("plateforme-2d");
    let (x0, y0) = (b.at("heros", T, 0), b.at("heros", T, 1));
    b.press(&["jump"], 1);
    b.press(&[], 4);
    assert!(b.at("heros", T, 1) > y0 + 0.8, "pas de saut");
    b.press(&[], 30);
    // Saut sur la première plateforme, puis marche jusqu'à la pièce.
    b.walk(T, 0, -8.8, "move_left", "move_right");
    b.press(&["jump"], 6);
    b.press(&["move_right"], 8);
    b.walk(T, 0, -5.0, "move_left", "move_right");
    b.press(&[], 10);
    assert_eq!(b.component("score", "Data")["coins"], 1);
    b.capture("plateforme-2d-piece");
    // R remet tout en place.
    b.press(&["restart"], 1);
    b.press(&[], 3);
    assert_eq!(b.component("score", "Data")["coins"], 0);
    assert!((b.at("heros", T, 0) - x0).abs() < 0.5);
}

#[test]
fn island_hero_walks_and_takes_crystals() {
    const T: &str = "Transform3d";
    let mut b = Bench::new("collecte-3d");
    b.press(&[], 20);
    b.capture("collecte-3d");
    assert!(b.at("heros", T, 1).abs() < 0.2, "les pieds sont au sol");
    b.press(&["jump"], 1);
    b.press(&[], 4);
    assert!(b.at("heros", T, 1) > 0.6, "pas de saut");
    b.press(&[], 30);
    let z0 = b.at("heros", T, 2);
    b.walk(T, 0, -3.0, "move_left", "move_right");
    b.walk(T, 2, 3.0, "move_up", "move_down");
    b.press(&[], 5);
    assert_eq!(b.component("score", "Data")["crystals"], 1);
    b.capture("collecte-3d-cristal");
    b.press(&["restart"], 1);
    b.press(&[], 3);
    assert_eq!(b.component("score", "Data")["crystals"], 0);
    assert!((b.at("heros", T, 2) - z0).abs() < 0.5);
}

#[test]
fn arena_opens_and_draws() {
    let mut b = Bench::new("arene-multijoueur");
    b.tool("run", json!({ "ticks": 5 }));
    b.capture("arene-multijoueur");
}

/// Le jeu compilé garde ses scripts : sans eux, il s'ouvrirait sans réagir.
#[test]
fn every_template_and_example_builds_with_its_scripts() {
    let mut benches: Vec<Bench> = ["plateforme-2d", "collecte-3d", "arene-multijoueur"]
        .into_iter()
        .map(Bench::new)
        .collect();
    benches.extend(
        ["attrape-etoiles", "circuit", "survie", "loup", "quete"]
            .into_iter()
            .map(Bench::example),
    );
    for b in &benches {
        let project = b.state.project.as_ref().unwrap().file.clone();
        let runtime = b.dir.join("client");
        std::fs::write(&runtime, b"moteur").unwrap();
        let report = se_build::build(&se_build::BuildOptions {
            project,
            out: b.dir.join("dist"),
            steam: false,
            target: None,
            platform: None,
            runtime: Some(runtime),
            workspace: b.dir.clone(),
            optimize: true,
        })
        .unwrap();
        let name = &report.project.name;
        let missing = report.pipeline.map(|p| p.missing).unwrap_or_default();
        assert!(missing.is_empty(), "{name} : {missing:?}");
        let Ok(scripts) = std::fs::read_dir(b.state.assets_root.join("scripts")) else {
            continue;
        };
        for script in scripts {
            let file = format!("scripts/{}", script.unwrap().file_name().to_string_lossy());
            // Les fiches `.semeta` servent à l'éditeur : elles ne sont pas livrées.
            if file.ends_with(".semeta") {
                continue;
            }
            assert!(
                report.pak.files.contains(&file),
                "{name} : « {file} » absent"
            );
        }
    }
}
