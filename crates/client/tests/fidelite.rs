//! Phase 192 : la lumière dans le tableau de fidélité. Une lampe deux fois trop forte rougit
//! ses lignes et elles seules, et le tableau rend les valeurs du banc lancé seul.
//!
//! Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![cfg(feature = "mcp")]
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::fidelity::light::{LightTrial, measure_scene};
use client::fidelity::{Light, machine};
use se_ecs::RenderQuality;
use se_fidelity::{Board, Defect, Options, Report, Row, Subject};
use se_render::OffscreenRenderer;

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Petite image : les écarts sont plus grands, la comparaison reste la même.
fn small() -> LightTrial {
    LightTrial {
        size: (160, 90),
        samples: 32,
        frames: 2,
        settle: 8,
        ..LightTrial::default()
    }
}

/// Deux scènes éclairées par des lampes, tolérance adaptée à la petite image.
const LINES: &str = r#"
version = 1
id = "lumiere"
title = "Lumière"

[[line]]
id = "salle"
title = "Salle aux lampes"
expected = 0.0
tolerance = "SALLE"
source = "tracé de chemins"
probe = "light"
measure = "salle_lampes/still"

[[line]]
id = "piece"
title = "Pièce fermée"
expected = 0.0
tolerance = "PIECE"
source = "tracé de chemins"
probe = "light"
measure = "piece_fermee/still"
"#;

fn run(tolerance: [f32; 2], defect: Option<Defect>, kept: &Path) -> Report {
    let text = LINES
        .replace("SALLE", &tolerance[0].to_string())
        .replace("PIECE", &tolerance[1].to_string());
    Board::new(
        vec![Subject::parse("essai", &text).unwrap()],
        vec![Box::new(Light::new(
            assets(),
            LightTrial {
                references: Some(kept.to_owned()),
                ..small()
            },
        ))],
    )
    .unwrap()
    .run(
        &Options {
            qualities: vec!["low".to_owned()],
            defect,
            ..Options::default()
        },
        |_| {},
    )
    .unwrap()
}

#[test]
fn a_lamp_twice_too_bright_only_reddens_its_scene() {
    let Ok(mut renderer) = OffscreenRenderer::new(160, 90) else {
        assert_ne!(std::env::var("SE_REQUIRE_GPU").as_deref(), Ok("1"));
        eprintln!("test GPU ignoré : {}", machine());
        return;
    };
    let trial = LightTrial {
        quality: RenderQuality::Low,
        ..small()
    };
    let alone = ["salle_lampes", "piece_fermee"].map(|scene| {
        measure_scene(&mut renderer, &assets(), scene, &trial)
            .unwrap()
            .still
    });
    println!("seul : {alone:?}");
    let tolerance = alone.map(|v| v * 1.05);
    let measured = |r: &Report| r.rows().map(|r| r.measured).collect::<Vec<_>>();
    // Les images de référence se gardent d'un tableau à l'autre, sans rien changer aux écarts.
    let kept = std::env::temp_dir().join(format!("se_fidelite_refs_{}", std::process::id()));
    let healthy = run(tolerance, None, &kept);
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 4);
    assert_eq!(measured(&healthy), alone.map(|v| Some(f64::from(v))));
    assert!(healthy.red().next().is_none());
    let faulty = run(tolerance, Some(Defect::Lamp), &kept);
    println!("lampes trop fortes : {:?}", measured(&faulty));
    let red: Vec<&Row> = faulty.red().collect();
    assert_eq!(red.len(), 1);
    assert_eq!(red[0].id, "lumiere/salle@low");
    assert_eq!(measured(&faulty)[1], measured(&healthy)[1]);
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 4);
    std::fs::remove_dir_all(&kept).unwrap();
    // De quoi voir l'écart : le moteur et la référence.
    assert_eq!(red[0].pictures.len(), 2);
}

/// Une image clé est redessinée à partir de la scène gardée avec elle, et comparée comme
/// `golden_check`.
#[test]
fn a_key_picture_is_drawn_again_and_a_change_reddens_its_line() {
    let project = std::env::temp_dir().join(format!("se_fidelite_cles_{}", std::process::id()));
    let golden = project.join("golden");
    std::fs::create_dir_all(&golden).unwrap();
    let scene = assets().join("scenes/demo.sescene");
    let mut engine = se_core::Engine::new(20.0).unwrap();
    engine.load_scene(&scene).unwrap();
    let mut capturer =
        client::capture::Capturer::new(project.join("assets"), se_render::TextureFilter::Nearest);
    let request = se_mcp::ScreenshotRequest {
        width: 64,
        height: 48,
        center: None,
        view_height: None,
        eye: None,
        look_at: None,
    };
    let Ok(png) = capturer.capture(&mut engine, &request) else {
        assert_ne!(std::env::var("SE_REQUIRE_GPU").as_deref(), Ok("1"));
        return;
    };
    std::fs::write(golden.join("depart.png"), png).unwrap();
    std::fs::write(golden.join("depart.json"), r#"{"width": 64, "height": 48}"#).unwrap();
    std::fs::copy(&scene, golden.join("depart.sescene")).unwrap();
    // Une image d'avant, sans sa scène, est annoncée et non comptée comme fausse.
    std::fs::copy(golden.join("depart.png"), golden.join("ancienne.png")).unwrap();
    let options = Options {
        subject: Some("projet".to_owned()),
        ..Options::default()
    };
    let check = || {
        client::fidelity::board(&assets(), &project, small())
            .unwrap()
            .run(&options, |_| {})
            .unwrap()
    };
    let same = check();
    let row = same.rows().next().unwrap();
    assert_eq!(
        (row.id.as_str(), row.measured),
        ("projet/depart", Some(0.0))
    );
    assert!(same.subjects[0].title.contains("1 à refaire"));

    std::fs::copy(
        assets().join("scenes/donjon_2d.sescene"),
        golden.join("depart.sescene"),
    )
    .unwrap();
    let changed = check();
    assert_eq!(changed.red().count(), 1);
    assert_eq!(changed.red().next().unwrap().pictures.len(), 3);
    std::fs::remove_dir_all(&project).unwrap();
}
