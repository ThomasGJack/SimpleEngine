//! Une chute enregistrée se rejoue à l'identique, même si l'enregistrement commence pendant
//! qu'un corps est déjà par terre ou en l'air. Une animation en boucle ne se fige jamais.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_anim::{ActiveRagdoll, RagdollState, install_anim};
use se_core::{Engine, ReplayOptions};
use se_ecs::{Animator, EntityId, Model3d, Transform3d, find_entity};
use se_physics::{Collider3d, ColliderShape3d, register_physics3d_components};

#[test]
fn a_recorded_fall_replays_identically() {
    // Enregistrement commencé debout, en pleine chute, puis pendant le relevé.
    for start in [0, 12, 60] {
        let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut engine = Engine::new(20.0).unwrap();
        register_physics3d_components(&mut engine.registry).unwrap();
        install_anim(&mut engine, assets, true).unwrap();
        engine.world.spawn((
            EntityId(1),
            Transform3d::from_xyz(0.0, -0.5, 0.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(20.0, 0.5, 20.0),
            }),
        ));
        engine.world.spawn((
            EntityId(2),
            Transform3d::from_xyz(0.0, 0.0, 0.0),
            Model3d::new("models/personnage.glb"),
            ActiveRagdoll::default(),
        ));
        let mut fell = false;
        for tick in 0..start + 80 {
            if tick == start {
                engine.start_recording(200, 7).unwrap();
            }
            if tick == 4 {
                let npc = find_entity(&mut engine.world, EntityId(2)).unwrap();
                let mut rag = engine.world.get_mut::<ActiveRagdoll>(npc).unwrap();
                rag.push = [0.4, 0.0, -4.0];
            }
            engine.tick();
            let npc = find_entity(&mut engine.world, EntityId(2)).unwrap();
            fell |= engine.world.get::<ActiveRagdoll>(npc).unwrap().state == RagdollState::Falling;
        }
        assert!(fell);
        let session = engine.stop_recording().unwrap();
        let report = engine
            .replay_session(&session, ReplayOptions::default())
            .unwrap();
        assert!(
            report.divergence.is_none(),
            "début au tick {start} : {report:?}"
        );
    }
}

/// Un serveur allumé depuis deux semaines anime toujours ses personnages.
#[test]
fn a_loop_still_plays_after_two_weeks() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_anim(&mut engine, assets, true).unwrap();
    let npc = engine
        .world
        .spawn((
            EntityId(1),
            Transform3d::default(),
            Model3d::new("models/personnage.glb"),
            Animator {
                time: 14.0 * 86_400.0,
                ..Animator::new("marche")
            },
        ))
        .id();
    let time = |engine: &Engine| engine.world.get::<Animator>(npc).unwrap().time;
    engine.tick();
    let start = time(&engine);
    engine.run_ticks(20);
    let played = time(&engine) - start;
    assert!((played - 1.0).abs() < 0.01, "{played} s jouées en 1 s");
}
