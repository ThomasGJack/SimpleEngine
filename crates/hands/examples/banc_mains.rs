//! Coût des mains (phase 201) : personnages au repos, en train de saisir, puis objets tenus.
//!
//! `cargo run --release -p se_hands --example banc_mains [-- <personnages>]` ; affiche, par tick
//! de 50 ms, la médiane et le pire du temps que les mains ajoutent.

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::time::Instant;

use glam::Vec3;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{Animator, Model3d, RealMaterial, Transform3d, ensure_id};
use se_hands::{Act, BuiltinShapes, HandEvents, Hands, Order, What, catalog, install_hands};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

fn shapes(name: &str) -> Option<Vec<[Vec3; 3]>> {
    let name = name.strip_prefix('@')?;
    static THINGS: std::sync::LazyLock<Vec<catalog::Thing>> =
        std::sync::LazyLock::new(catalog::things);
    let thing = THINGS.iter().find(|t| t.name == name)?;
    Some(thing.triangles.clone())
}

fn scene(count: usize) -> (Engine, Vec<(Entity, u64)>) {
    let mut engine = Engine::new(20.0).unwrap();
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    install_hands(&mut engine, BuiltinShapes(shapes)).unwrap();
    se_anim::install_anim(&mut engine, assets, true).unwrap();
    let things = catalog::things();
    let ground = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(300.0, 0.5, 300.0),
    });
    let world = &mut engine.world;
    world.spawn((Transform3d::from_xyz(0.0, -0.5, 0.0), ground));
    let mut people = Vec::new();
    for i in 0..count {
        let at = Vec3::new((i % 20) as f32 * 2.0, 0.0, (i / 20) as f32 * 2.0);
        let thing = &things[i % things.len()];
        let table = Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(0.5, 0.02, 0.3),
        });
        world.spawn((Transform3d::from_xyz(at.x, 0.78, at.z - 0.5), table));
        let (low, high) = thing
            .triangles
            .iter()
            .flatten()
            .fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let mut collider = Collider3d::new(ColliderShape3d::Box {
            half_extents: (high - low) * 0.5,
        });
        collider.offset = low.midpoint(high);
        collider.density = thing.mass / (high - low).element_product();
        let item = world
            .spawn((
                Transform3d::from_xyz(at.x + 0.2, 0.8, at.z - 0.4),
                Model3d::new(format!("@{}", thing.name)),
                RealMaterial {
                    material: thing.material.to_owned(),
                    finish: "raw".to_owned(),
                    wet: false,
                },
                collider,
                RigidBody3d::new(BodyKind::Dynamic),
            ))
            .id();
        let item = ensure_id(world, item).unwrap().0;
        let who = world
            .spawn((
                Transform3d::from_xyz(at.x, 0.0, at.z),
                Model3d::new("models/corps_reference.glb"),
                Animator::new("repos"),
                Hands::default(),
            ))
            .id();
        ensure_id(world, who).unwrap();
        people.push((who, item));
    }
    (engine, people)
}

/// Médiane et pire de `ticks` ticks (ms).
fn measure(engine: &mut Engine, ticks: usize) -> (f64, f64) {
    let mut times: Vec<f64> = (0..ticks)
        .map(|_| {
            let begin = Instant::now();
            engine.tick();
            let spent = begin.elapsed();
            // Au rythme du jeu : les choix se font pendant ce temps, dans leurs fils.
            std::thread::sleep(engine.step().saturating_sub(spent));
            spent.as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    (times[ticks / 2], times[ticks - 1])
}

fn ask(engine: &mut Engine, people: &[(Entity, u64)]) {
    for (who, item) in people {
        let act = Act::Take {
            item: *item,
            grip: None,
        };
        let mut hands = engine.world.get_mut::<Hands>(*who).unwrap();
        hands.orders.push(Order { hand: None, act });
    }
}

fn main() {
    let counts: Vec<usize> = match std::env::args().nth(1).and_then(|a| a.parse().ok()) {
        Some(n) => vec![n],
        None => vec![20, 100],
    };
    for count in counts {
        let (mut engine, people) = scene(count);
        measure(&mut engine, 20);
        let rest = measure(&mut engine, 60);
        ask(&mut engine, &people);
        let first = measure(&mut engine, 50);
        measure(&mut engine, 60 + count);
        let held = measure(&mut engine, 60);
        let asleep = people
            .iter()
            .filter(|(who, _)| se_anim::hands_rest(&engine.world, *who))
            .count();
        println!("{asleep} endormis");
        let taken = engine
            .world
            .resource::<HandEvents>()
            .list
            .iter()
            .filter(|e| e.what == What::Taken)
            .count();
        println!("{count} personnages, {taken} objets pris (ms par tick : médiane, pire)");
        println!("  au repos            {:7.3} {:7.3}", rest.0, rest.1);
        println!("  première saisie     {:7.3} {:7.3}", first.0, first.1);
        println!("  objets tenus        {:7.3} {:7.3}", held.0, held.1);
        println!(
            "  coût d'un objet tenu, pour cent objets : {:.3} ms",
            (held.0 - rest.0) * 100.0 / count as f64
        );
        // Même forme, même main : les prises sont déjà connues.
        for (who, _) in &people {
            let mut hands = engine.world.get_mut::<Hands>(*who).unwrap();
            hands.orders.push(Order {
                hand: None,
                act: Act::Drop,
            });
        }
        measure(&mut engine, 60);
        ask(&mut engine, &people);
        let again = measure(&mut engine, 30);
        println!(
            "  saisie déjà étudiée {:7.3} {:7.3}, soit {:.3} ms de plus par image à 60 images/s",
            again.0,
            again.1,
            (again.0 - rest.0) / 3.0
        );
    }
}
