//! Coût du tissu vivant sur la carte graphique, étape par étape : des coureurs en t-shirt et
//! short, écrits dans des tampons de sommets comme dans le jeu, sans le reste du moteur.
//!
//! `cargo run --release -p se_cloth --example banc_tissu -- [corps] [finesse] [images] [jeu]`
//! `jeu` : les vêtements que taille le jeu, au lieu de ceux de la fiche de référence.

use std::sync::Arc;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use se_cloth::living::trial::{Air, Runner};
use se_cloth::living::{Body, DRESSING, Drive, GpuLoom, Mannequin, Output, Wear, tailor};
use se_ecs::Clothes;
use se_render::{GpuContext, ModelData};

/// Pas d'une image à 60 images par seconde.
const STEPS: u32 = 15;

/// Images relevées sans chaque étape.
const REPEATS: usize = 15;

/// Étapes retirées ensemble.
const WITHOUT: [(&str, &[&str]); 7] = [
    ("prévoir", &["predict"]),
    ("tendre", &["tighten", "tighten_near"]),
    ("séparer", &["hold_apart"]),
    ("chercher les voisins", &["look_around"]),
    ("montrer", &["refine", "lay", "show"]),
    (
        "aucun pas",
        &["predict", "tighten", "tighten_near", "hold_apart"],
    ),
    ("rien d'autre que les pas", &NOT_STEPS),
];

const NOT_STEPS: [&str; 6] = [
    "pose_body",
    "pose_piece",
    "clear",
    "insert_seeds",
    "insert_cloth",
    "look_around",
];

/// Os du coureur à l'image `n`.
type Bones = Box<dyn Fn(usize) -> Vec<Mat4>>;

/// Le personnage réaliste, avec le short et le t-shirt que taille le jeu, plus grands que ceux de
/// la fiche.
fn tailored() -> Result<(Arc<Body>, Vec<Wear>, Bones)> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/corps_reference.glb"
    );
    let model = ModelData::from_glb_file(path)?;
    let (mut points, mut faces, mut skin) = (Vec::new(), Vec::new(), Vec::new());
    for mesh in &model.meshes {
        let first = points.len() as u32;
        points.extend(mesh.vertices.iter().map(|v| Vec3::from(v.position)));
        skin.extend_from_slice(&mesh.skin);
        faces.extend((mesh.indices.as_chunks::<3>().0.iter()).map(|f| f.map(|i| i + first)));
    }
    let man = Mannequin::new(&points, &faces, &skin, &model.skeleton, Vec3::ONE)?;
    let (wears, fitting) = tailor(&man, &Clothes::of(&["short", "tshirt"]).layered(), 1)?;
    let clip = model.skeleton.clip_index("course");
    let bones = move |n: usize| {
        let (mut pose, mut all) = (Vec::new(), Vec::new());
        let t = n.saturating_sub(DRESSING as usize) as f32 / 60.0;
        (model.skeleton).sample_pose(clip, t, true, &mut pose);
        let part = (n as f32 / DRESSING as f32).min(1.0);
        fitting.extend(&fitting.dressing(&pose, part), &mut all);
        all
    };
    Ok((Arc::clone(&man.body), wears, Box::new(bones)))
}

fn main() -> Result<()> {
    let game = std::env::args().any(|a| a == "jeu");
    let args: Vec<usize> = (std::env::args().skip(1).filter(|a| a != "jeu"))
        .map(|a| {
            a.parse()
                .context("nombres attendus : corps, finesse, images")
        })
        .collect::<Result<_>>()?;
    let get = |k: usize, other: usize| args.get(k).copied().unwrap_or(other);
    let (bodies, level, images) = (get(0, 10), get(1, 1), get(2, 60).max(2));
    let gpu = GpuContext::new_headless()?;
    println!("{}", gpu.adapter_summary());
    let (body, wears, bones) = if game {
        tailored()?
    } else {
        let runner = Runner::reference()?;
        let (body, wears) = (Arc::clone(runner.body()), runner.outfit(1)?);
        let bones: Bones = Box::new(move |n| runner.bones(n * 2).to_vec());
        (body, wears, bones)
    };
    let air = Runner::breeze(Air::Headwind);
    let mut loom = GpuLoom::new(&gpu);
    // Deux faces par vêtement : chaque sommet du tissu est montré deux fois.
    let maps: Vec<Arc<Vec<u32>>> = (wears.iter())
        .map(|w| {
            Arc::new(
                (0..w.shape.rest.len() as u32)
                    .flat_map(|i| [i, i])
                    .collect(),
            )
        })
        .collect();
    let shown = |map: &Arc<Vec<u32>>| {
        Some(Output {
            buffer: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("banc_tissu"),
                size: map.len() as u64 * 32,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            map: Arc::clone(map),
        })
    };
    let ids = (0..bodies)
        .map(|_| {
            let outputs = maps.iter().map(shown).collect();
            let id = loom.add(&gpu, Some(&body), &wears, outputs)?;
            id.context("plus de place sur la carte")
        })
        .collect::<Result<Vec<_>>>()?;
    let advance = |loom: &mut GpuLoom, n: usize| {
        let bones = bones(n);
        let drives: Vec<Drive> = (ids.iter())
            .map(|id| Drive {
                id: *id,
                bones: &bones,
                pieces: vec![(level, Some(air)); 2],
                shift: Vec3::ZERO,
                reset: false,
                pull: 0.0,
                quiet: 0,
            })
            .collect();
        let start = std::time::Instant::now();
        loom.frame(&gpu, &drives, if n == 0 { 0 } else { STEPS });
        let cpu = start.elapsed().as_secs_f64() * 1e3;
        (cpu, loom.wait(&gpu).map_or(0.0, f64::from))
    };
    let mut times: Vec<(f64, f64)> = (0..images).map(|n| advance(&mut loom, n)).collect();
    let mut middle = |of: fn(&(f64, f64)) -> f64| {
        times.sort_by(|a, b| of(a).total_cmp(&of(b)));
        of(&times[times.len() / 2])
    };
    println!(
        "{bodies} corps, finesse {level} : carte graphique {:.3} ms, processeur {:.3} ms",
        middle(|t| t.1),
        middle(|t| t.0)
    );
    // Ce que gagne une image à qui il manque une étape ; trois images entières entre deux pour que
    // le tissu revienne à lui.
    let mut n = images;
    for (name, stages) in WITHOUT {
        let mut found = Vec::new();
        for _ in 0..REPEATS {
            loom.leave_out(&[]);
            for k in 0..3 {
                advance(&mut loom, n + k);
            }
            let whole = advance(&mut loom, n + 3).1;
            loom.leave_out(stages);
            let less = advance(&mut loom, n + 4).1;
            found.push((whole, less));
            n += 5;
        }
        let half = |of: fn(&(f64, f64)) -> f64| {
            let mut all: Vec<f64> = found.iter().map(of).collect();
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        println!(
            "    sans {name:28} {:.3} ms au lieu de {:.3}",
            half(|t| t.1),
            half(|t| t.0)
        );
    }
    loom.leave_out(&[]);
    loom.profile(true);
    advance(&mut loom, n);
    for c in loom.costs().context("carte sans horodatage")? {
        println!(
            "    {:13} {:8.3} ms, {:4} lancements, {:6} groupes",
            c.name, c.ms, c.launches, c.groups
        );
    }
    Ok(())
}
