//! Validation de la phase 31 (1/2) : **un personnage marche sur un escalier sans glisser**.
//!
//! Scène `assets/scenes/anim31.sescene` (escalier Blender de 8 marches de 15 cm + boîtes
//! `Collider3d`), personnage `personnage.glb` piloté par le graphe
//! `assets/anim/locomotion.seanimgraph` (blend 1D, vitesse 1,1 m/s) avec `FootIk` ; le sol
//! est lu par `se_physics::ground_height_3d` (trait `GroundQuery`). Le corps monte une rampe
//! régulière (comme une capsule) : l'IK abaisse le bassin et pose chaque pied sur sa marche.
//!
//! Vérifié à chaque tick, pour chaque appui de chaque pied : la cheville finale (après IK)
//! bouge de moins de 2 cm pendant l'appui, et sa hauteur au-dessus de la marche sous elle est
//! celle du repos à moins de 2 cm. `SE_SHOT_DIR=dossier` écrit des captures (GPU réel).

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_ecs::entity::Entity;
use client::capture::Capturer;
use glam::Vec3;
use se_anim::{FootIk, GroundProvider, evaluate_entity, install_anim};
use se_command::assign_ids;
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_mcp::ScreenshotRequest;
use se_physics::{ground_height_3d, register_physics3d_components};
use se_render::TextureFilter;

const SPEED: f32 = 1.1;
const START: f32 = 2.0;
const RUN: f32 = 0.3;
const RISE: f32 = 0.15;
const STEPS: f32 = 8.0;
const ANKLE: f32 = 0.08;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn named(engine: &mut Engine, name: &str) -> Entity {
    let mut q = engine.world.query::<(Entity, &Name)>();
    q.iter(&engine.world)
        .find(|(_, n)| n.0 == name)
        .map(|(e, _)| e)
        .unwrap()
}

/// Hauteur du corps : rampe régulière le long de l'escalier (centre des marches).
fn body_height(z: f32) -> f32 {
    let d = -z - START + RUN * 0.5;
    (d * RISE / RUN).clamp(0.0, RISE * STEPS)
}

#[test]
fn character_climbs_stairs_without_sliding() {
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_anim(&mut engine, assets(), true).unwrap();
    engine
        .world
        .insert_resource(GroundProvider(ground_height_3d));
    engine
        .load_scene(assets().join("scenes/anim31.sescene"))
        .unwrap();
    assign_ids(&mut engine.world, &engine.registry);
    let walker = named(&mut engine, "marcheur");
    let dt = 0.05;
    // (pied, numéro d'appui) → (cheville au début, écart max, écart de hauteur max)
    let mut plants: BTreeMap<(usize, u32), (Vec3, f32, f32)> = BTreeMap::new();
    let mut lowest_pelvis: f32 = 0.0;
    let shots = std::env::var("SE_SHOT_DIR").ok().map(PathBuf::from);
    let mut capturer = Capturer::new(assets(), TextureFilter::Linear);
    let ticks = 110;
    for tick in 0..ticks {
        let z = -SPEED * dt * tick as f32;
        if let Some(mut t) = engine.world.get_mut::<Transform3d>(walker) {
            t.translation = Vec3::new(0.0, body_height(z), z);
        }
        engine.tick();
        let fik = engine.world.get::<FootIk>(walker).unwrap().clone();
        lowest_pelvis = lowest_pelvis.min(fik.pelvis_offset);
        let pose = evaluate_entity(&engine.world, walker, 0.0, None).unwrap();
        for (i, side) in ["pied.G", "pied.D"].iter().enumerate() {
            let ankle = pose.position(side).unwrap();
            let foot = &fik.feet[i];
            if !foot.planted || tick < 4 {
                continue;
            }
            let ground = ground_height_3d(&engine.world, ankle + Vec3::Y * 0.5).unwrap();
            let height_err = (ankle.y - ground - ANKLE).abs();
            let entry = plants.entry((i, foot.step)).or_insert((ankle, 0.0, 0.0));
            entry.1 = entry.1.max(ankle.distance(entry.0));
            entry.2 = entry.2.max(height_err);
        }
        if let Some(dir) = &shots
            && (tick == 60 || tick == 75)
        {
            let at = engine.world.get::<Transform3d>(walker).unwrap().translation;
            let request = ScreenshotRequest {
                width: 1280,
                height: 720,
                center: None,
                view_height: None,
                eye: Some([at.x + 3.2, at.y + 1.6, at.z + 1.2]),
                look_at: Some([at.x, at.y + 0.6, at.z - 0.2]),
            };
            let png = capturer.capture(&mut engine, &request).unwrap();
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("escalier_{tick}.png")), png).unwrap();
        }
    }
    let on_stairs = plants.len();
    println!("{on_stairs} appuis ; bassin abaissé jusqu'à {lowest_pelvis:.3} m");
    let mut worst_slide: f32 = 0.0;
    let mut worst_height: f32 = 0.0;
    for ((foot, step), (start, slide, height)) in &plants {
        println!(
            "pied {foot} appui {step} : départ {start:.3}, glissement {:.1} mm, hauteur {:.1} mm",
            slide * 1000.0,
            height * 1000.0
        );
        worst_slide = worst_slide.max(*slide);
        worst_height = worst_height.max(*height);
    }
    // Au moins 8 appuis, dont certains sur les marches hautes.
    assert!(on_stairs >= 8, "{on_stairs} appuis");
    assert!(
        plants.values().any(|(p, _, _)| p.y > 0.9),
        "aucun appui en haut de l'escalier"
    );
    assert!(
        lowest_pelvis < -0.02,
        "bassin jamais abaissé ({lowest_pelvis})"
    );
    assert!(worst_slide < 0.02, "glissement {worst_slide} m");
    assert!(
        worst_height < 0.02,
        "pied hors de la marche de {worst_height} m"
    );
}
