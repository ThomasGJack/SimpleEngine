//! Démo vidéo du ragdoll actif (phase 33 bis) : images PNG dans un dossier.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use bevy_ecs::entity::Entity;
use client::capture::Capturer;
use glam::Vec3;
use se_anim::{ActiveRagdoll, AnimGraph, GroundProvider, install_anim};
use se_core::Engine;
use se_ecs::{Model3d, Name, Transform3d};
use se_mcp::ScreenshotRequest;
use se_physics::{ground_height_3d, register_physics3d_components};
use se_render::TextureFilter;

fn npc(engine: &mut Engine, name: &str, at: Vec3, tint: [f32; 4], strength: f32) -> Entity {
    let mut model = Model3d::new("models/personnage.glb");
    model.tint = tint;
    engine
        .world
        .spawn((
            Name(name.into()),
            Transform3d::from_xyz(at.x, at.y, at.z),
            model,
            AnimGraph::new("anim/locomotion.seanimgraph"),
            ActiveRagdoll {
                strength,
                ..ActiveRagdoll::default()
            },
        ))
        .id()
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_anim(&mut engine, &assets, true).unwrap();
    engine
        .world
        .insert_resource(GroundProvider(ground_height_3d));
    engine
        .load_scene(assets.join("scenes/ragdoll33bis.sescene"))
        .unwrap();
    let stairs = {
        let mut q = engine.world.query::<(Entity, &Name)>();
        q.iter(&engine.world).find(|(_, n)| n.0 == "pnj").unwrap().0
    };
    // Rangée de 4 : poussée légère, moyenne, forte, et un costaud (tonus 2).
    let row: Vec<Entity> = [
        ("léger", 0.0, [0.8, 1.0, 0.8, 1.0], 1.0),
        ("moyen", 2.5, [1.0, 1.0, 0.7, 1.0], 1.0),
        ("fort", 5.0, [1.0, 0.75, 0.75, 1.0], 1.0),
        ("costaud", 7.5, [0.75, 0.85, 1.0, 1.0], 2.0),
    ]
    .iter()
    .map(|(n, x, c, s)| npc(&mut engine, n, Vec3::new(6.0 + x, 0.0, 3.0), *c, *s))
    .collect();
    let tripped = npc(
        &mut engine,
        "croc",
        Vec3::new(20.0, 0.0, 3.0),
        [0.9, 0.8, 1.0, 1.0],
        1.0,
    );

    let mut capturer = Capturer::new(assets, TextureFilter::Linear);
    // (début, fin, œil, cible)
    let shots = [
        (0, 170, [16.0, 1.9, -1.5], [9.75, 0.6, 2.0]),
        (170, 300, [24.0, 1.7, 5.5], [20.0, 0.5, 3.6]),
        (300, 520, [3.4, 1.9, -0.6], [0.0, 0.6, -3.0]),
    ];
    let mut frame = 0;
    for (start, end, eye, look) in shots {
        for tick in start..end {
            let push = |engine: &mut Engine, e: Entity, v: [f32; 3]| {
                engine.world.get_mut::<ActiveRagdoll>(e).unwrap().push = v;
            };
            match tick {
                20 => push(&mut engine, row[0], [0.0, 0.0, -0.6]),
                45 => push(&mut engine, row[1], [0.0, 0.0, -1.0]),
                70 => push(&mut engine, row[2], [0.0, 0.0, -3.0]),
                95 => push(&mut engine, row[3], [0.0, 0.0, 2.0]),
                195 => {
                    engine.world.get_mut::<ActiveRagdoll>(tripped).unwrap().trip = [0.0, 0.0, 2.0];
                }
                330 => push(&mut engine, stairs, [0.0, 0.0, 2.5]),
                _ => {}
            }
            engine.tick();
            let request = ScreenshotRequest {
                width: 1280,
                height: 720,
                center: None,
                view_height: None,
                eye: Some(eye),
                look_at: Some(look),
            };
            let png = capturer.capture(&mut engine, &request).unwrap();
            std::fs::write(out.join(format!("f{frame:04}.png")), png).unwrap();
            frame += 1;
        }
    }
    println!("{frame} images");
}
