//! Les vêtements du catalogue, taillés sur le corps réaliste et sur ceux du catalogue, tombent
//! bien et tiennent pendant la marche.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use se_cloth::living::{Breeze, DRESSING, Drive, GpuLoom, Loom, Mannequin, STEP, tailor};
use se_ecs::{Clothes, GARMENTS};
use se_render::{GpuContext, ModelData};

struct Dressed {
    name: String,
    stretch: f32,
    deepest: f32,
    /// Baisse de la hauteur moyenne depuis la coupe (m).
    fallen: f32,
}

/// Mannequin et modèle d'un fichier des assets.
fn mannequin(model: &str) -> (Mannequin, ModelData) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .join(model);
    let model = ModelData::from_glb_file(path).unwrap();
    let (mut points, mut faces, mut skin) = (Vec::new(), Vec::new(), Vec::new());
    for mesh in &model.meshes {
        let first = points.len() as u32;
        points.extend(mesh.vertices.iter().map(|v| Vec3::from(v.position)));
        skin.extend_from_slice(&mesh.skin);
        faces.extend(
            (mesh.indices.as_chunks::<3>().0.iter())
                .map(|f| [f[0] + first, f[1] + first, f[2] + first]),
        );
    }
    let man = Mannequin::new(&points, &faces, &skin, &model.skeleton, Vec3::ONE).unwrap();
    (man, model)
}

/// Habille `model`, le fait marcher une seconde et rend l'état de chaque pièce.
fn walk(model: &str, names: &[&str]) -> Vec<Dressed> {
    let (man, model) = mannequin(model);
    let clothes = Clothes::of(names);
    let (wears, fitting) = tailor(&man, &clothes.layered(), 1).unwrap();
    let clip = model.skeleton.clip_index("marche");
    let bones = |t: f32, part: f32| {
        let (mut pose, mut all): (Vec<Mat4>, _) = (Vec::new(), Vec::new());
        model.skeleton.sample_pose(clip, t, true, &mut pose);
        fitting.extend(&fitting.dressing(&pose, part), &mut all);
        all
    };
    let body = Arc::clone(&man.body);
    let mut loom = Loom::dressed(&body, &wears, 0, &bones(0.0, 0.0));
    for piece in &mut loom.pieces {
        piece.air = Some(Breeze::even(Vec3::ZERO));
    }
    let steps = (1.0 / 60.0 / STEP).round() as u32;
    let height = |x: &[Vec3]| x.iter().map(|p| p.y).sum::<f32>() / x.len() as f32;
    let cut: Vec<f32> = loom.pieces.iter().map(|p| height(&p.x)).collect();
    for n in 1..=DRESSING {
        loom.follow(&wears, steps, &bones(0.0, n as f32 / DRESSING as f32));
    }
    for n in 1..=60 {
        loom.follow(&wears, steps, &bones(n as f32 / 60.0, 1.0));
    }
    let (skin, _) = body.posed(&bones(1.0, 1.0));
    (loom.pieces.iter().zip(cut))
        .map(|(piece, cut)| {
            let mut stretch = piece.stretch();
            stretch.sort_by(f32::total_cmp);
            Dressed {
                name: piece.shape.name.clone(),
                stretch: stretch[stretch.len() * 99 / 100],
                deepest: (0..piece.x.len())
                    .filter(|i| !piece.between(&body, &skin, *i))
                    .map(|i| piece.gap(&body, &skin, i))
                    .fold(f32::MAX, f32::min),
                fallen: cut - height(&piece.x),
            }
        })
        .collect()
}

fn holds(model: &str, outfits: &[&[&str]]) {
    let mut wrong = Vec::new();
    for names in outfits {
        for d in walk(model, names) {
            println!(
                "{model} {:9} allongement {:.2}, au pire {:.1} mm, descendu de {:.1} cm",
                d.name,
                d.stretch,
                d.deepest * 1000.0,
                d.fallen * 100.0
            );
            if d.stretch > 1.25 || d.deepest < -0.002 || !(-0.12..0.12).contains(&d.fallen) {
                wrong.push(format!("{model} : {}", d.name));
            }
        }
    }
    assert!(wrong.is_empty(), "tiennent mal : {wrong:?}");
}

#[test]
fn every_garment_suits_the_real_body() {
    let body = "models/corps_reference.glb";
    holds(
        body,
        &[&["pantalon", "chemise", "veste"], &["jupe", "pull", "cape"]],
    );
    holds(body, &[&["robe"], &["short", "tshirt", "blouson"]]);
}

#[test]
fn every_garment_suits_the_catalogue_body() {
    let body = "characters/corps/corps_moyen.glb";
    holds(
        body,
        &[&["pantalon", "chemise", "veste"], &["jupe", "pull", "cape"]],
    );
    holds(body, &[&["robe"], &["short", "tshirt", "blouson"]]);
}

#[test]
fn slim_and_sturdy_bodies_are_dressed_too() {
    for body in ["mince", "costaud"] {
        holds(
            &format!("characters/corps/corps_{body}.glb"),
            &[&["pantalon", "tshirt", "veste"]],
        );
    }
}

/// Deux joueurs, ou deux lancements, voient le même vêtement : la coupe ne dépend d'aucun hasard.
#[test]
fn the_same_body_gets_the_same_cut() {
    let once = || {
        let (man, _) = mannequin("models/corps_reference.glb");
        let (wears, _) = tailor(&man, &Clothes::of(&["short", "blouson"]).layered(), 1).unwrap();
        format!("{wears:?}")
    };
    assert!(once() == once(), "deux coupes du même vêtement diffèrent");
}

#[test]
fn an_unknown_garment_names_the_known_ones() {
    let error = Clothes::of(&["armure"]).validate().unwrap_err();
    assert!(
        GARMENTS.iter().all(|g| error.to_string().contains(g.name)),
        "{error}"
    );
}

/// Le t-shirt du jeu ne tient pas dans la mémoire de groupe de toutes les cartes : ses maillages
/// grossiers y passent seuls, pour le même résultat que le processeur.
#[test]
fn the_gpu_moves_a_large_shirt_like_the_cpu() {
    let gpu = match GpuContext::new_headless() {
        Ok(gpu) => gpu,
        Err(e) => {
            assert!(
                std::env::var("SE_REQUIRE_GPU").is_err(),
                "GPU exigé (SE_REQUIRE_GPU) : {e}"
            );
            return eprintln!("pas de GPU, test ignoré : {e}");
        }
    };
    let (man, model) = mannequin("models/corps_reference.glb");
    let clothes = Clothes::of(&["short", "tshirt"]);
    let (wears, fitting) = tailor(&man, &clothes.layered(), 1).unwrap();
    let clip = model.skeleton.clip_index("course");
    let bones = |t: f32| {
        let (mut pose, mut all): (Vec<Mat4>, _) = (Vec::new(), Vec::new());
        model.skeleton.sample_pose(clip, t, true, &mut pose);
        fitting.extend(&fitting.dressing(&pose, 0.0), &mut all);
        all
    };
    let air = Breeze::even(Vec3::new(0.0, 0.0, -3.0));
    let mut cpu = Loom::dressed(&man.body, &wears, 1, &bones(0.0));
    for piece in &mut cpu.pieces {
        piece.air = Some(air);
    }
    let mut loom = GpuLoom::new(&gpu);
    let id = loom
        .add(&gpu, Some(&man.body), &wears, vec![None, None])
        .unwrap()
        .unwrap();
    for (t, steps) in [(0.0, 0), (1.0 / 60.0, 15)] {
        let bones = bones(t);
        let drive = Drive {
            id,
            bones: &bones,
            pieces: vec![(1, Some(air)); 2],
            shift: Vec3::ZERO,
            reset: false,
            pull: 0.0,
            quiet: 0,
        };
        loom.frame(&gpu, &[drive], steps);
        if steps > 0 {
            cpu.follow(&wears, steps, &bones);
        }
    }
    for (k, piece) in cpu.pieces.iter().enumerate() {
        let found = loom.read(&gpu, id, k).unwrap().unwrap();
        let mut apart: Vec<f32> = (piece.x.iter().zip(&found.x))
            .map(|(a, b)| a.distance(*b))
            .collect();
        apart.sort_by(f32::total_cmp);
        let (mean, most) = (apart[apart.len() / 2], apart[apart.len() * 95 / 100]);
        eprintln!("pièce {k} : {mean} m au milieu, {most} pour 95 %");
        assert!(mean < 1e-4 && most < 5e-3, "pièce {k} : {mean} {most}");
    }
}
