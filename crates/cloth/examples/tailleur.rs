//! Taille des vêtements sur un modèle, le fait bouger et mesure la tenue.
//!
//! `cargo run --release -p se_cloth --example tailleur -- <modèle.glb> <clip> <vêtements,…>
//! [secondes] [finesse]` ; `SORTIE=fichier` écrit la peau et les vêtements de la dernière image.

use std::sync::Arc;

use glam::{Mat4, Vec3};
use se_cloth::living::{Breeze, DRESSING, Loom, Mannequin, STEP, tailor};
use se_ecs::Clothes;
use se_render::ModelData;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: usize, other: &str| args.get(k).cloned().unwrap_or_else(|| other.to_owned());
    let model = ModelData::from_glb_file(get(0, "assets/models/corps_reference.glb"))?;
    let clothes = Clothes::of(&get(2, "short,tshirt").split(',').collect::<Vec<_>>());
    clothes.validate().map_err(anyhow::Error::msg)?;
    let seconds: f32 = get(3, "3").parse()?;
    let level: usize = get(4, "0").parse()?;
    let (mut points, mut faces, mut skin) = (Vec::new(), Vec::new(), Vec::new());
    for mesh in &model.meshes {
        let first = points.len() as u32;
        points.extend(mesh.vertices.iter().map(|v| Vec3::from(v.position)));
        skin.extend_from_slice(&mesh.skin);
        faces.extend(
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|f| [f[0] + first, f[1] + first, f[2] + first]),
        );
    }
    let clock = std::time::Instant::now();
    let man = Mannequin::new(&points, &faces, &skin, &model.skeleton, Vec3::ONE)?;
    let body = Arc::clone(&man.body);
    println!("corps : {} sommets, {:?}", body.count, clock.elapsed());
    let (wears, fitting) = tailor(&man, &clothes.layered(), level.max(1))?;
    println!("taillé en {:?}", clock.elapsed());
    for w in &wears {
        let mesh = &w.shape.levels[0];
        let mut ratio: Vec<f32> = mesh
            .panels
            .iter()
            .map(|p| {
                let [a, b, c] = p.corners.map(|i| w.shape.rest[i as usize]);
                let long = a.distance(b).max(b.distance(c)).max(c.distance(a));
                (b - a).cross(c - a).length() / long / long
            })
            .collect();
        ratio.sort_by(f32::total_cmp);
        println!(
            "{} : {} sommets, {} triangles, {} lots, {:.0} g, arête {:.1} cm, triangle le plus plat {:.2}, 5 % sous {:.2}, {} cousus",
            w.shape.name,
            mesh.count,
            mesh.panels.len(),
            mesh.batches.len() - 1,
            w.shape.mass() * 1000.0,
            mesh.edge * 100.0,
            ratio[0],
            ratio[ratio.len() / 20],
            w.shape
                .held
                .iter()
                .take(mesh.count)
                .filter(|h| **h > 0.0)
                .count(),
        );
    }
    let clip = model.skeleton.clip_index(&get(1, "marche"));
    let bones = |t: f32, part: f32| {
        let (mut pose, mut all): (Vec<Mat4>, _) = (Vec::new(), Vec::new());
        model.skeleton.sample_pose(clip, t, true, &mut pose);
        fitting.extend(&fitting.dressing(&pose, part), &mut all);
        all
    };
    let mut loom = Loom::dressed(&body, &wears, level, &bones(0.0, 0.0));
    for piece in &mut loom.pieces {
        piece.air = Some(Breeze::even(Vec3::ZERO));
    }
    let steps = (1.0 / 60.0 / STEP).round() as u32;
    let frames = (seconds * 60.0) as u32;
    for n in 1..=DRESSING {
        loom.follow(&wears, steps, &bones(0.0, n as f32 / DRESSING as f32));
    }
    let mut out: Vec<u8> = Vec::new();
    let clock = std::time::Instant::now();
    for n in 1..=frames {
        let pose = bones(n as f32 / 60.0, 1.0);
        loom.follow(&wears, steps, &pose);
        if n % 30 != 0 && n != frames {
            continue;
        }
        let (skin, _) = body.posed(&pose);
        for piece in &loom.pieces {
            let gaps: Vec<f32> = (0..piece.x.len())
                .filter(|i| !piece.between(&body, &skin, *i))
                .map(|i| piece.gap(&body, &skin, i))
                .collect();
            let mut stretch = piece.stretch();
            stretch.sort_by(f32::total_cmp);
            let fast = piece.v.iter().map(|v| v.length()).fold(0.0, f32::max);
            println!(
                "{:.1} s, {:9} écart moyen {:5.1} mm, au pire {:5.1} mm, allongement 99 % {:4.1} %, vitesse {:.2} m/s",
                n as f32 / 60.0,
                piece.shape.name,
                gaps.iter().sum::<f32>() / gaps.len() as f32 * 1000.0,
                gaps.iter().copied().fold(f32::MAX, f32::min) * 1000.0,
                stretch[stretch.len() * 99 / 100] * 100.0,
                fast,
            );
        }
        if n == frames
            && let Ok(path) = std::env::var("SORTIE")
        {
            let mut part = |points: &[Vec3], faces: &[[u32; 3]]| {
                out.extend((points.len() as u32).to_le_bytes());
                out.extend((faces.len() as u32).to_le_bytes());
                out.extend(
                    points
                        .iter()
                        .flat_map(|p| p.to_array())
                        .flat_map(f32::to_le_bytes),
                );
                out.extend(faces.iter().flatten().flat_map(|i| i.to_le_bytes()));
            };
            part(&skin, &body.faces);
            for (piece, wear) in loom.pieces.iter().zip(&wears) {
                let faces: Vec<_> = piece.mesh().panels.iter().map(|p| p.corners).collect();
                part(&piece.x, &faces);
                // La pièce telle que le tailleur l'a coupée.
                part(&wear.shape.rest[..piece.x.len()], &faces);
            }
            std::fs::write(path, &out)?;
        }
    }
    println!("{:?} de calcul", clock.elapsed());
    Ok(())
}
