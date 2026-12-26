//! Essai « chair » de la phase 213 : le calcul exact donne les exemples, un petit réseau les
//! apprend sur la carte graphique, puis il est jugé sur des corps et des chutes jamais appris.
//!
//! `cargo run --release -p se_anim --example chair_apprise -- [chutes] [passages] [largeur]`
//!
//! Trois adversaires pour la même peau : le calcul exact, le même calcul allégé (ce que fait déjà
//! le détail variable), et la nappe la plus légère complétée par le réseau.

#[path = "../tests/chute/mod.rs"]
mod chute;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use chute::{DT, model, play};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use se_anim::flesh::field::{INPUTS, OUTPUTS, WATCHED, refined, teach, watched};
use se_anim::flesh::{Build, FleshBody};
use se_anim::{ReferenceFall, Skeleton, load_skeleton_glb, palette};
use se_neural::gpu::{self, Gpu};
use se_neural::math::BrainRng;
use se_neural::{Basis, Card, Domain, Examples, Learned, Mlp, Recipe, Scaling, rms};
use se_physics::{Physics3d, QueryFilter3d};

/// Images calculées entre deux ticks.
const FRAMES: usize = 3;
/// Corps appris, puis corps gardés pour juger.
const KNOWN: [&str; 6] = ["awa", "bastien", "henri", "ines", "kenzo", "malo"];
const UNSEEN: [&str; 2] = ["lea", "tariq"];

struct Point {
    at: Vec3,
    ids: [u32; 4],
    weights: [f32; 4],
}

struct Actor {
    name: String,
    skeleton: Skeleton,
    points: Vec<Point>,
}

fn actor(name: &str) -> Result<Actor> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../demos/dernier-virage/assets/models/personnages/{name}_lod0.glb"
    ));
    let skeleton = load_skeleton_glb(&path)?;
    let glb = gltf::Gltf::open(&path)?;
    let data = glb.blob.as_deref().context("fichier .glb sans données")?;
    let mut points = Vec::new();
    for primitive in glb.meshes().flat_map(|m| m.primitives()) {
        let reader = primitive.reader(|_| Some(data));
        let (Some(at), Some(ids), Some(weights)) = (
            reader.read_positions(),
            reader.read_joints(0),
            reader.read_weights(0),
        ) else {
            continue;
        };
        for ((at, ids), weights) in at.zip(ids.into_u16()).zip(weights.into_f32()) {
            points.push(Point {
                at: at.into(),
                ids: ids.map(u32::from),
                weights,
            });
        }
    }
    Ok(Actor {
        name: name.into(),
        skeleton,
        points,
    })
}

fn pose_at(skeleton: &Skeleton, a: &[Mat4], b: &[Mat4], t: f32) -> Vec<Mat4> {
    let mixed: Vec<Mat4> = (a.iter().zip(b)).map(|(a, b)| *a + (*b - *a) * t).collect();
    let mut out = Vec::new();
    palette(skeleton, &mixed, &mut out);
    out
}

/// Même corps, plus gros ou plus maigre membre par membre.
fn reshaped(skeleton: &Skeleton, rng: &mut BrainRng) -> Skeleton {
    let mut out = skeleton.clone();
    let Some(mut body) = skeleton.body.as_deref().cloned() else {
        return out;
    };
    let whole = 1.0 + 0.15 * rng.signed();
    for bone in &mut body.bones {
        let own = whole * (1.0 + 0.1 * rng.signed());
        let [a, b, c] = [rng.signed(), rng.signed(), rng.signed()];
        for (i, r) in bone.radius.iter_mut().enumerate() {
            let turn = (i % 24) as f32 / 24.0 * std::f32::consts::TAU;
            let along = (i / 24) as f32 / 16.0;
            let wave = a * (turn + 3.0 * b).cos() + c * (3.0 * along + 5.0 * a).sin();
            *r *= own * (1.0 + 0.08 * wave);
        }
    }
    out.body = Some(Arc::new(body));
    out
}

/// Fait tomber `skeleton` et rend, à chaque image, le même corps à chaque finesse de `levels`.
fn fall(
    skeleton: &Skeleton,
    seed: u64,
    levels: &[usize],
    varied: bool,
    mut each: impl FnMut(&mut BrainRng, &[FleshBody], &[Mat4]),
) -> Result<Vec<f64>> {
    let mut rng = BrainRng::new(seed);
    let skeleton = &if varied {
        reshaped(skeleton, &mut rng)
    } else {
        skeleton.clone()
    };
    let body = skeleton.body.clone().context("corps sans relevé")?;
    let mut scene = ReferenceFall::ALL[seed as usize % 7].scene();
    for v in &mut scene.launch.velocity {
        *v += rng.signed() * 0.6;
    }
    let run = play(&scene, skeleton);
    let mut one = || (0.4 * rng.signed()).exp();
    let build = if varied {
        Build {
            fat: one(),
            firm: one(),
        }
    } else {
        Build::default()
    };
    let physics = run.world.resource::<Physics3d>();
    let filter = QueryFilter3d::solid_ground().excluding(run.entity);
    let mut all = Vec::new();
    for level in levels {
        let mut flesh = FleshBody::new(skeleton, build).context("corps sans chair")?;
        (0..flesh.len()).for_each(|i| flesh.set_level(&body, i, *level));
        all.push(flesh);
    }
    let mut spent = vec![0.0; levels.len()];
    for pair in run.poses.windows(2) {
        for f in 1..=FRAMES {
            let pose = pose_at(skeleton, &pair[0].1, &pair[1].1, f as f32 / FRAMES as f32);
            for (flesh, spent) in all.iter_mut().zip(&mut spent) {
                flesh.look_around(&body, physics.rapier(), &filter, &Mat4::IDENTITY, &pose);
                let start = Instant::now();
                flesh.step(&body, &Mat4::IDENTITY, &pose, DT / FRAMES as f32);
                *spent += start.elapsed().as_secs_f64();
            }
            each(&mut rng, &all, &pose);
        }
    }
    let frames = ((run.poses.len() - 1) * FRAMES) as f64;
    Ok(spent.iter().map(|s| s * 1e6 / frames).collect())
}

/// Une cellule sur vingt-quatre, une image sur deux.
fn lessons(skeleton: &Skeleton, seed: u64) -> Result<[Examples; 2]> {
    let mut out = Examples::new(INPUTS, OUTPUTS);
    let mut guard = Examples::new(WATCHED, 0);
    fall(skeleton, seed, &[0, 1, 3], true, |rng, all, _| {
        let draw = rng.next_u64() as usize;
        if draw.is_multiple_of(2) {
            teach(&all[draw / 2 % 2], &all[2], 24, draw / 4 % 24, &mut out);
            watched(&all[draw / 2 % 2], &mut guard);
        }
    })?;
    Ok([out, guard])
}

fn quantiles(gaps: &mut [f32]) -> [f32; 3] {
    gaps.sort_unstable_by(f32::total_cmp);
    [0.95, 0.99, 0.999].map(|p| gaps[((gaps.len() - 1) as f64 * p) as usize] * 1e3)
}

fn main() -> Result<()> {
    let args: Vec<usize> = (std::env::args().skip(1))
        .map(|a| {
            a.parse()
                .context("nombres attendus : chutes, passages, largeur")
        })
        .collect::<Result<_>>()?;
    let get = |k: usize, other: usize| args.get(k).copied().unwrap_or(other);
    let (falls, epochs, wide) = (get(0, 84), get(1, 20), get(2, 32));
    let clock = Instant::now();
    let since = || clock.elapsed().as_secs_f32();
    let mut known = vec![Actor {
        name: "référence".into(),
        skeleton: model(),
        points: Vec::new(),
    }];
    for name in KNOWN {
        known.push(actor(name)?);
    }
    // Chaque corps fait chaque chute.
    let parts: Vec<[Examples; 2]> = (0..falls)
        .into_par_iter()
        .map(|k| lessons(&known[(k + k / 7) % known.len()].skeleton, k as u64))
        .collect::<Result<_>>()?;
    let mut seen = Examples::new(INPUTS, OUTPUTS);
    let mut guard = Examples::new(WATCHED, 0);
    for [part, watched] in parts {
        seen.x.extend(part.x);
        seen.y.extend(part.y);
        guard.x.extend(watched.x);
    }
    println!(
        "{} exemples de {falls} chutes en {:.0} s",
        seen.len(),
        since()
    );

    let scaling = Scaling::of(&seen);
    let mut scaled = Vec::new();
    for row in seen.x.as_chunks_mut::<INPUTS>().0 {
        scaling.apply(row, &mut scaled);
        row.copy_from_slice(&scaled);
    }
    let gpu = Gpu::open()?;
    if seen.len() > gpu.room(INPUTS) {
        seen = seen.some(gpu.room(INPUTS));
        println!("{} exemples tiennent sur la carte", seen.len());
    }
    let mut net = Mlp::random(&[INPUTS, wide, wide, OUTPUTS], 5);
    let recipe = Recipe {
        epochs: epochs as u32,
        batch: 2048,
        rate: 3e-3,
        ..Recipe::default()
    };
    let start = Instant::now();
    gpu::fit(&gpu, &mut net, &seen, &recipe, |e, _| {
        if e.number % 5 == 0 {
            println!("  passage {} : {:.4}", e.number, e.learned);
        }
        true
    })?;
    println!(
        "appris sur {} en {:.0} s, erreur {:.4}",
        gpu.name,
        start.elapsed().as_secs_f32(),
        rms(&net, &seen.some(50_000))
    );
    let mut learned = Learned {
        card: Card {
            name: "chair".into(),
            replaces: "nappe de chair à la finesse la plus grande (phase 181)".into(),
            data: "chutes de référence du moteur sur sept de ses personnages, remodelés au hasard ; aucune donnée extérieure".into(),
            examples: seen.len(),
            seed: recipe.seed,
            knows: "un membre pressé contre trois surfaces planes au plus, corps de 0,6 à 1,5 fois la corpulence moyenne".into(),
            unit: "mm sur la peau affichée de corps jamais appris : 95 %, puis 99 %".into(),
            ..Card::default()
        },
        domain: Domain::of(&seen.some(400_000), 0.9998, 10.0),
        guard: Domain::of(&guard, 0.9995, 4.0),
        scaling,
        net,
        basis: Basis::default(),
    };

    // Peau affichée de corps jamais appris, sept chutes chacun.
    for name in UNSEEN {
        let actor = actor(name)?;
        let body = actor
            .skeleton
            .body
            .as_deref()
            .context("corps sans relevé")?;
        let found = (0..7u64)
            .into_par_iter()
            .map(|k| {
                let mut gaps: [Vec<f32>; 5] = Default::default();
                let mut shares = Vec::new();
                let mut turn = 0;
                fall(
                    &actor.skeleton,
                    9100 + k,
                    &[0, 1, 2, 3],
                    false,
                    |_, all, pose| {
                        turn += 1;
                        if turn % 3 != 0 {
                            return;
                        }
                        let exact = &all[3];
                        let (a, share) = refined(&all[0], body, &learned);
                        let (b, _) = refined(&all[1], body, &learned);
                        shares.push(share);
                        for p in actor.points.iter().step_by(23) {
                            let at = |f: &FleshBody| f.displace(p.at, p.ids, p.weights, pose);
                            let best = at(exact);
                            let rivals = [&all[0], &all[1], &all[2], &a, &b];
                            for (gaps, flesh) in gaps.iter_mut().zip(rivals) {
                                gaps.push(at(flesh).distance(best));
                            }
                        }
                    },
                )?;
                Ok((gaps, shares))
            })
            .collect::<Result<Vec<_>>>()?;
        println!(
            "{} (jamais appris), peau affichée, 95 / 99 / 99,9 % (mm) :",
            actor.name
        );
        let names = [
            "finesse 0",
            "finesse 1",
            "finesse 2",
            "0 + réseau",
            "1 + réseau",
        ];
        for (k, name) in names.into_iter().enumerate() {
            let mut all: Vec<f32> = found
                .iter()
                .flat_map(|(g, _)| g[k].iter().copied())
                .collect();
            let found = quantiles(&mut all);
            if k == 3 {
                let error = &mut learned.card.error;
                *error = [error[0].max(found[0]), error[1].max(found[1])];
            }
            println!("  {name:<11} {found:.2?}");
        }
        let shares: Vec<f32> = found.into_iter().flat_map(|(_, s)| s).collect();
        println!(
            "  cellules connues : {:.1} %",
            100.0 * shares.iter().sum::<f32>() / shares.len().max(1) as f32
        );
    }

    // Temps, sans rien d'autre à côté.
    let one = actor(UNSEEN[0])?;
    let spent = fall(&one.skeleton, 9100, &[0, 1, 2, 3], false, |_, _, _| {})?;
    println!("processeur, µs par corps et par image, finesses 0 à 3 : {spent:.0?}");
    let cells = 100 * 15 * 384;
    let x: Vec<f32> = seen
        .x
        .iter()
        .copied()
        .cycle()
        .take(cells * INPUTS)
        .collect();
    match gpu::time(&gpu, &learned, &x, 50)? {
        Some(ms) => println!("carte graphique, réseau de 100 corps entiers : {ms:.3} ms"),
        None => println!("carte graphique sans chronomètre"),
    }
    println!("total {:.0} s", since());
    let out = match std::env::var_os("SORTIE") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::temp_dir(),
    }
    .join("chair.selearned");
    learned.save(&out).map_err(|e| anyhow!("{e}"))?;
    println!("écrit : {}", out.display());
    Ok(())
}
