//! Coût d'un tick avec des ragdolls, sans dessin : des corps tombent de 1,9 m, se posent, puis
//! restent au sol.
//!
//! ```text
//! cargo run --release -p se_anim --example banc_ragdolls -- [--bodies 10,100] [--runs 3]
//!     [--list yes]
//! ```
//!
//! `--list yes` : chaque tick, avec sa part de physique et ses corps éveillés.
//!
//! « empreinte » résume la pose de tous les os à chaque tick depuis le départ : elle doit rester la
//! même d'une partie à l'autre et quel que soit le nombre de cœurs. Elle diffère entre Windows et
//! Linux.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::{DVec3, Vec3};
use se_anim::flesh::Flesh;
use se_anim::{ActiveRagdoll, RagdollState, ReferenceFall};
use se_core::Engine;
use se_ecs::{EntityId, Model3d, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer, Physics3d};

/// Ticks par seconde du serveur, et temps disponible pour chacun (ms).
const RATE: u32 = 20;
const LIMIT: f64 = 1e3 / RATE as f64;
/// Fin de la chute, puis de la mise au repos, puis du repos mesuré (ticks).
const ENDS: [usize; 3] = [40, 240, 340];
const NAMES: [&str; 3] = ["en chute", "se pose", "au repos"];
/// Écart (m) entre deux corps.
const GAP: f32 = 2.2;

struct Options {
    bodies: Vec<u32>,
    runs: usize,
    list: bool,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        bodies: vec![10, 100],
        runs: 3,
        list: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--bodies" => {
                o.bodies = value
                    .split(',')
                    .map(|n| n.trim().parse().context("--bodies : nombres attendus"))
                    .collect::<Result<_>>()?;
            }
            "--runs" => o.runs = value.parse().context("--runs : nombre attendu")?,
            "--list" => o.list = value == "yes",
            other => bail!("option « {other} » inconnue ; options : --bodies, --runs, --list"),
        }
    }
    Ok(o)
}

fn scene(bodies: u32) -> Result<Engine> {
    let mut engine = Engine::new(f64::from(RATE))?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_anim::install_anim(&mut engine, PathBuf::from("assets"), true)?;
    let world = &mut engine.world;
    let side = (bodies as f32).sqrt().ceil();
    let half = side * GAP * 0.5 + 6.0;
    let mut ground = Transform3d::at(DVec3::new(0.0, -0.1, 0.0));
    ground.scale = Vec3::new(half * 2.0, 0.2, half * 2.0);
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::splat(0.5),
    };
    world.spawn((
        EntityId(1),
        ground,
        Collider3d::new(shape).in_layer(CollisionLayer::Terrain),
    ));
    let fall = ReferenceFall::Flat.scene();
    for i in 0..bodies {
        let cell = Vec3::new(i as f32 % side, 0.0, (i as f32 / side).floor());
        let at = (cell - Vec3::new(side - 1.0, 0.0, side - 1.0) * 0.5) * GAP;
        let set = fall.staged(at.as_dvec3(), i as f32 * 67.0, "", None)?;
        world.spawn((
            EntityId(u64::from(i) + 2),
            set.transform,
            Model3d::new("models/corps_reference.glb"),
            ActiveRagdoll {
                launch: Some(set.launch),
                down_time: 1e6,
                ..ActiveRagdoll::default()
            },
            Flesh::default(),
        ));
    }
    Ok(engine)
}

/// Un tick mesuré.
struct Tick {
    whole: f64,
    physics: f64,
    awake: usize,
    down: usize,
    /// Empreinte des poses depuis le début de la partie.
    print: u64,
}

/// Ajoute la pose de chaque corps à l'empreinte ; renvoie le nombre de corps au repos.
fn print_poses(engine: &mut Engine, print: &mut u64) -> usize {
    let mut all: Vec<_> = engine
        .world
        .query::<(&EntityId, &ActiveRagdoll)>()
        .iter(&engine.world)
        .collect();
    all.sort_by_key(|(id, _)| id.0);
    let mut add = |x: f32| *print = (*print ^ u64::from(x.to_bits())).wrapping_mul(0x100_0000_01b3);
    for (_, rag) in &all {
        rag.points.iter().flatten().for_each(|x| add(*x));
        rag.rotations.iter().flatten().for_each(|x| add(*x));
    }
    let down = |r: &ActiveRagdoll| r.state == RagdollState::Down;
    all.iter().filter(|(_, rag)| down(rag)).count()
}

fn play(bodies: u32) -> Result<Vec<Tick>> {
    let mut engine = scene(bodies)?;
    let mut print = 0xcbf2_9ce4_8422_2325;
    let mut ticks = Vec::new();
    for _ in 0..ENDS[2] {
        let start = Instant::now();
        engine.advance(Duration::from_secs_f64(1.0 / f64::from(RATE)));
        let whole = start.elapsed().as_secs_f64() * 1e3;
        let stats = engine.world.get_resource::<Physics3d>().map(|p| p.stats());
        let down = print_poses(&mut engine, &mut print);
        ticks.push(Tick {
            whole,
            physics: stats.map_or(0.0, |s| f64::from(s.sync_ms + s.step_ms + s.write_back_ms)),
            awake: stats.map_or(0, |s| s.active_bodies),
            down,
            print,
        });
    }
    Ok(ticks)
}

fn main() -> Result<()> {
    let o = parse()?;
    if !PathBuf::from("assets/models/corps_reference.glb").exists() {
        bail!("assets/models/corps_reference.glb introuvable : lancer depuis la racine du dépôt");
    }
    for &bodies in &o.bodies {
        for run in 1..=o.runs {
            let ticks = play(bodies)?;
            println!("{bodies} corps, partie {run}");
            let mut from = 0;
            for (name, end) in NAMES.into_iter().zip(ENDS) {
                let part = &ticks[from..end];
                let mut whole: Vec<f64> = part.iter().map(|t| t.whole).collect();
                whole.sort_by(f64::total_cmp);
                let worst = whole.last().copied().unwrap_or_default();
                let last = part
                    .last()
                    .map_or((0, 0, 0), |t| (t.awake, t.down, t.print));
                println!(
                    "    {name} : tick {:.2} ms (médiane), {worst:.2} (pire) pour {LIMIT:.0} ; physique {:.2} ; {} membres éveillés, {} corps posés ; empreinte {:016x}",
                    whole[whole.len() / 2],
                    part.iter().map(|t| t.physics).sum::<f64>() / part.len() as f64,
                    last.0,
                    last.1,
                    last.2,
                );
                from = end;
            }
            if o.list {
                for (i, t) in ticks.iter().enumerate() {
                    println!(
                        "{i:4} {:8.2} {:8.2} {:5} {:4}",
                        t.whole, t.physics, t.awake, t.down
                    );
                }
            }
        }
    }
    Ok(())
}
