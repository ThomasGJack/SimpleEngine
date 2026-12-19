//! Phase 18 (partie locale) : 200 bots 3D — modèle à squelette animé, capsule physique
//! `rapier3d`, script Luau de déplacement — tiennent la logique à 20 Hz.
//!
//! La mesure porte sur la logique (scripts + animations + physique), sans réseau.
//! `SE_SHOT_DIR=dossier` enregistre une capture de la scène (GPU réel requis).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::capture::Capturer;
use se_command::assign_ids;
use se_core::Engine;
use se_ecs::{Animator, Transform3d};
use se_mcp::ScreenshotRequest;
use se_physics::{
    Physics3d, Physics3dConfig, add_physics3d_systems, register_physics3d_components,
};
use se_render::TextureFilter;
use se_script::{ScriptHost, register_script_component, run_scripts};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

#[test]
fn two_hundred_animated_bots_hold_20_hz() {
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    let host = ScriptHost::new(assets().join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    let count = engine
        .load_scene(assets().join("scenes/bots3d.sescene"))
        .unwrap();
    assert_eq!(count, 204, "caméra + soleil + sol + village + 200 bots");
    assign_ids(&mut engine.world, &engine.registry);

    let mut q = engine.world.query::<&Transform3d>();
    let start: Vec<Transform3d> = q.iter(&engine.world).copied().collect();

    // 30 s de jeu.
    let mut worst = Duration::ZERO;
    let begin = Instant::now();
    for _ in 0..600 {
        let t = Instant::now();
        engine.tick();
        worst = worst.max(t.elapsed());
    }
    let average = begin.elapsed() / 600;
    println!("200 bots 3D : tick moyen {average:?}, pire {worst:?} (budget 50 ms à 20 Hz)");
    // Budget d'un tick à 20 Hz : 50 ms. En debug (tests par défaut), Luau et rapier3d sont
    // non optimisés : on tolère plus, la vraie mesure est en release (≈ 4 ms).
    let budget = if cfg!(debug_assertions) { 200 } else { 50 };
    assert!(
        average < Duration::from_millis(budget),
        "tick moyen {average:?}"
    );

    // Les bots ont bougé, tourné, et leurs animations ont avancé de 30 s.
    let end: Vec<Transform3d> = q.iter(&engine.world).copied().collect();
    let moved = start
        .iter()
        .zip(&end)
        .filter(|(a, b)| a.translation.distance(b.translation) > 0.5)
        .count();
    assert!(moved >= 200, "{moved} bots ont bougé");
    let mut animators = engine.world.query::<&Animator>();
    assert!(animators.iter(&engine.world).all(|a| a.time >= 29.9));
    // Les 200 capsules + le sol sont dans rapier3d, sans entité ignorée.
    let physics = engine.world.resource::<Physics3d>();
    assert_eq!(physics.body_count(), 200);
    assert!(physics.warnings().is_empty(), "{:?}", physics.warnings());

    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        let mut capturer = Capturer::new(assets(), TextureFilter::Linear);
        let request = ScreenshotRequest {
            width: 1280,
            height: 720,
            center: None,
            view_height: None,
            eye: None,
            look_at: None,
        };
        let png = capturer.capture(&mut engine, &request).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join("bots3d.png"), png).unwrap();
    }
}
