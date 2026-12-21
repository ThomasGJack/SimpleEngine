//! Validation phase 63 (golden images, rendu GPU réel) : deux rendus de la même scène sont
//! conformes ; une entité déplacée est détectée, avec l'image de diff. Sans GPU : ignoré,
//! sauf si `SE_REQUIRE_GPU=1`. `SE_GOLDEN_OUT=dossier` y copie les images produites.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::{Command, assign_ids, existing_ids};
use se_core::Engine;
use se_debug::{GoldenTolerance, compare_png};
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

#[test]
fn golden_detects_moved_entity() {
    let mut engine = Engine::new(20.0).unwrap();
    engine
        .load_scene(assets().join("scenes/demo.sescene"))
        .unwrap();
    assign_ids(&mut engine.world, &engine.registry);
    let mut capturer = Capturer::new(assets(), TextureFilter::Nearest);
    let request = ScreenshotRequest {
        width: 320,
        height: 180,
        center: Some([0.0, 0.0]),
        view_height: Some(5.0),
        eye: None,
        look_at: None,
    };
    let reference = match capturer.capture(&mut engine, &request) {
        Ok(png) => png,
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            return;
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    };
    let same = capturer.capture(&mut engine, &request).unwrap();
    let ok = compare_png(&reference, &same, GoldenTolerance::default()).unwrap();
    assert!(ok.passed, "{}", ok.summary());
    assert_eq!(ok.differing_pixels, 0);

    // Déplace la première entité de 1,2 m vers le bas.
    let id = existing_ids(&mut engine.world)[0];
    let entity = se_command::entity_by_id(&mut engine.world, id).unwrap();
    let mut t = *engine.world.get::<se_ecs::Transform>(entity).unwrap();
    t.translation.y -= 1.2;
    Command::SetComponent {
        id,
        name: "Transform".into(),
        value: serde_json::to_value(t).unwrap(),
    }
    .apply(&mut engine.world, &engine.registry)
    .unwrap();
    let moved = capturer.capture(&mut engine, &request).unwrap();
    let bad = compare_png(&reference, &moved, GoldenTolerance::default()).unwrap();
    assert!(!bad.passed, "le déplacement doit être détecté");
    assert!(bad.bounds.is_some());
    assert!(bad.summary().contains("DIFFÉRENT"));
    if let Some(gpu) = capturer.gpu_frame_ms() {
        assert!(gpu > 0.0);
    }

    if let Ok(out) = std::env::var("SE_GOLDEN_OUT") {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("golden_reference.png"), &reference).unwrap();
        std::fs::write(out.join("golden_moved.png"), &moved).unwrap();
        std::fs::write(out.join("golden_diff.png"), bad.diff_png().unwrap()).unwrap();
        eprintln!("{} ; GPU {:?} ms", bad.summary(), capturer.gpu_frame_ms());
    }
}
