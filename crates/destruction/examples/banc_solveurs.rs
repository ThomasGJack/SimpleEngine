//! Les solveurs de la physique, et le choix automatique, sur les mêmes scènes (piste 7 des optimisations) :
//! `cargo run --release -p se_destruction --example banc_solveurs -- [scène…] [--tours 3]`.
//!
//! Scènes : `foule` (5 000 corps dans cinquante bacs), `petite-foule` (800 corps), `tas` (1 000
//! caisses), `gros-tas` (4 000 caisses d'un seul tenant), `chaines`, `immeuble`. Sans nom, toutes. Ils passent en
//! alternance ; chaque ligne donne la médiane des tours.

#![allow(clippy::print_stdout)]

use std::time::Instant;

use anyhow::Context;
use glam::Vec3;
use se_command::{Command, CommandHistory, CommandSource, EntityId, Signals};
use se_core::Engine;
use se_destruction::install_physics_with_destruction;
use se_destruction::structure::build::{StructureKind, StructureRequest, structure_command};
use se_ecs::Transform3d;
use se_physics::load::{LoadScene, run};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Joint3d, JointKind, Joints3d, Physics3d,
    Physics3dConfig, RigidBody3d, SolverKind,
};

const SCENES: [&str; 6] = [
    "foule",
    "petite-foule",
    "tas",
    "gros-tas",
    "chaines",
    "immeuble",
];
const SOLVERS: [(SolverKind, &str); 3] = [
    (SolverKind::Rapier, "rapier"),
    (SolverKind::Simple, "maison"),
    (SolverKind::Auto, "auto"),
];

/// Ce qu'une scène a coûté (ms par tick), et les corps éveillés à la fin.
#[derive(Debug, Clone, Copy, Default)]
struct Cost {
    mean: f64,
    median: f64,
    slow: f64,
    worst: f64,
    awake: usize,
}

fn engine(solver: SolverKind) -> anyhow::Result<Engine> {
    let mut e = Engine::new(20.0)?;
    se_physics::register_physics3d_components(&mut e.registry)?;
    se_destruction::register_destruction_components(&mut e.registry)?;
    let config = Physics3dConfig {
        solver,
        ..Physics3dConfig::default()
    };
    install_physics_with_destruction(&mut e, config);
    e.world.insert_resource(Signals::default());
    e.world.spawn((
        EntityId(900_000),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(60.0, 0.5, 60.0),
        }),
    ));
    Ok(e)
}

fn cube(e: &mut Engine, id: u64, at: Vec3, half: Vec3) -> se_ecs::entity::Entity {
    let shape = ColliderShape3d::Box { half_extents: half };
    let parts = (
        EntityId(id),
        Transform3d::from_xyz(at.x, at.y, at.z),
        RigidBody3d::new(BodyKind::Dynamic),
        Collider3d::new(shape),
    );
    e.world.spawn(parts).id()
}

/// Des caisses lâchées en un seul tas, sur `side` rangs de `side`.
fn heap(e: &mut Engine, count: u64, side: u64) {
    for i in 0..count {
        let (x, y, z) = (i % side, i / (side * side), i / side % side);
        let lean = (i * 7 % 13) as f32 * 0.02;
        let at = Vec3::new(
            x as f32 * 0.7 + lean,
            0.5 + y as f32 * 0.8,
            z as f32 * 0.7 - lean,
        );
        cube(e, 10 + i, at, Vec3::new(0.3, 0.2, 0.25));
    }
}

/// Vingt chaînes de trente maillons, tenues par un bout et lâchées de côté.
fn chains(e: &mut Engine) {
    for chain in 0..20u64 {
        let z = chain as f32 * 1.5;
        for link in 0..30u64 {
            let id = 1000 + chain * 100 + link;
            let at = Vec3::new(link as f32 * 0.5, 18.0, z);
            let entity = cube(e, id, at, Vec3::new(0.2, 0.08, 0.08));
            let to = (link > 0).then(|| EntityId(id - 1));
            let joint = Joint3d {
                anchor: Vec3::new(-0.25, 0.0, 0.0),
                ..Joint3d::new(JointKind::Ball, to)
            };
            e.world.entity_mut(entity).insert(Joints3d::from(joint));
        }
    }
}

/// Un immeuble perd deux poteaux et s'effondre.
fn building(e: &mut Engine) -> anyhow::Result<()> {
    let mut history = CommandHistory::default();
    let registry = e.registry.clone();
    let request = StructureRequest {
        kind: Some(StructureKind::Building),
        ..StructureRequest::default()
    };
    let made = structure_command(&mut e.world, &registry, &request).map_err(anyhow::Error::msg)?;
    let mut act = |e: &mut Engine, command: Command| {
        history.execute(&mut e.world, &registry, CommandSource::Editor, command)
    };
    act(e, made.plan.command.clone())?;
    e.run_ticks(100);
    for name in ["poteau A1 étage 0", "poteau A2 étage 0"] {
        let part = made.parts.iter().find(|p| p.1.ends_with(name));
        let id = part
            .with_context(|| format!("poteau « {name} » introuvable"))?
            .0;
        act(e, Command::DeleteEntity { id })?;
    }
    Ok(())
}

fn measure(scene: &str, solver: SolverKind) -> anyhow::Result<Cost> {
    if scene.ends_with("foule") {
        let config = Physics3dConfig {
            solver,
            ..Physics3dConfig::default()
        };
        let load = if scene == "foule" {
            LoadScene::default()
        } else {
            LoadScene {
                bodies: 800,
                active: 800,
                ..LoadScene::default()
            }
        };
        let r = run(&load, &config);
        return Ok(Cost {
            mean: f64::from(r.median_ms),
            median: f64::from(r.median_ms),
            slow: f64::from(r.p95_ms),
            worst: f64::from(r.max_ms),
            awake: r.active_bodies,
        });
    }
    let mut e = engine(solver)?;
    match scene {
        "tas" => heap(&mut e, 1000, 10),
        "gros-tas" => heap(&mut e, 4000, 20),
        "chaines" => chains(&mut e),
        "immeuble" => building(&mut e)?,
        _ => anyhow::bail!("scène « {scene} » inconnue, scènes : {}", SCENES.join(", ")),
    }
    let mut times: Vec<f64> = (0..300)
        .map(|_| {
            let from = Instant::now();
            e.run_ticks(1);
            from.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    times.sort_by(f64::total_cmp);
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
    let physics = e.world.resource::<Physics3d>();
    Ok(Cost {
        mean,
        median: at(0.5),
        slow: at(0.95),
        worst: at(1.0),
        awake: physics.rapier().islands.active_bodies().count(),
    })
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut scenes, mut rounds) = (Vec::new(), 3usize);
    while let Some(a) = args.next() {
        if a == "--tours" {
            rounds = args.next().context("--tours attend un nombre")?.parse()?;
        } else {
            scenes.push(a);
        }
    }
    if scenes.is_empty() {
        scenes = SCENES.map(str::to_owned).to_vec();
    }
    for scene in &scenes {
        let mut seen = SOLVERS.map(|_| Vec::new());
        for _ in 0..rounds.max(1) {
            for (list, (solver, _)) in seen.iter_mut().zip(SOLVERS) {
                list.push(measure(scene, solver)?);
            }
        }
        for (mut list, (_, name)) in seen.into_iter().zip(SOLVERS) {
            list.sort_by(|a, b| a.mean.total_cmp(&b.mean));
            let c = list[list.len() / 2];
            println!(
                "{scene} {name} : moyenne {:.3} ms, médiane {:.3} ms, 95 % {:.3} ms, pire {:.3} ms, \
                 éveillés {}",
                c.mean, c.median, c.slow, c.worst, c.awake
            );
        }
    }
    Ok(())
}
