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
tolerance = "TOLERANCE"
source = "tracé de chemins"
probe = "light"
measure = "salle_lampes/still"

[[line]]
id = "piece"
title = "Pièce fermée"
expected = 0.0
tolerance = "TOLERANCE"
source = "tracé de chemins"
probe = "light"
measure = "piece_fermee/still"
"#;

fn run(tolerance: f32, defect: Option<Defect>) -> Report {
    let text = LINES.replace("TOLERANCE", &tolerance.to_string());
    Board::new(
        vec![Subject::parse("essai", &text).unwrap()],
        vec![Box::new(Light::new(assets(), small()))],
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
    let tolerance = alone[0].max(alone[1]) * 1.2;
    let measured = |r: &Report| r.rows().map(|r| r.measured).collect::<Vec<_>>();
    let healthy = run(tolerance, None);
    assert_eq!(measured(&healthy), alone.map(|v| Some(f64::from(v))));
    assert!(healthy.red().next().is_none());
    let faulty = run(tolerance, Some(Defect::Lamp));
    println!("lampes trop fortes : {:?}", measured(&faulty));
    let red: Vec<&Row> = faulty.red().collect();
    assert_eq!(red.len(), 1);
    assert_eq!(red[0].id, "lumiere/salle@low");
    assert_eq!(measured(&faulty)[1], measured(&healthy)[1]);
    // De quoi voir l'écart : le moteur et la référence.
    assert_eq!(red[0].pictures.len(), 2);
}
