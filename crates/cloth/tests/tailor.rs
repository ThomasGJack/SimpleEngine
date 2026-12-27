//! Les vêtements du catalogue, taillés sur le corps réaliste et sur ceux du catalogue, tombent
//! bien et tiennent pendant la marche.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use se_cloth::living::{Breeze, DRESSING, Drive, GpuLoom, Loom, Mannequin, STEP, tailor};
use se_ecs::{Clothes, GARMENTS};
use se_render::{GpuContext, ModelData, SkinVertex};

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

/// Où la droite partant de `from` vers `to` perce un triangle (distance signée).
fn pierced(from: Vec3, to: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let h = to.cross(ac);
    let det = ab.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = from - a;
    let u = s.dot(h) / det;
    let q = s.cross(ab);
    let v = to.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| ac.dot(q) / det)
}

/// Peau dessinée (cm²), entre l'ourlet et la ceinture, qui dépasse du short de plus de 2 mm.
fn bare_skin(cloth: &[[Vec3; 3]], skin: &[Vec3], looked: &[[u32; 3]], faces: &[[u32; 3]]) -> f32 {
    const PATCH: f32 = 5e-5;
    let at = |f: &[u32; 3]| f.map(|i| skin[i as usize]);
    let flesh: Vec<[Vec3; 3]> = faces.iter().map(at).collect();
    let cross = |all: &[[Vec3; 3]], p: Vec3, to: Vec3, (from, end): (f32, f32)| {
        (all.iter().filter(|t| t[0].distance_squared(p) < 0.02))
            .any(|t| pierced(p, to, *t).is_some_and(|d| d > from && d < end))
    };
    let mut bare = 0;
    for [a, b, c] in looked.iter().map(at) {
        let normal = (b - a).cross(c - a);
        let count = (normal.length() * 0.5 / PATCH).ceil().max(1.0);
        let normal = normal.normalize_or_zero();
        for k in 0..count as usize {
            let (u, v) = (
                (k as f32 + 0.5) / count,
                (k as f32 * 0.618_034 + 0.3).fract(),
            );
            let (u, v) = if u + v > 1.0 {
                (1.0 - u, 1.0 - v)
            } else {
                (u, v)
            };
            let p = a + (b - a) * u + (c - a) * v;
            bare += usize::from(
                cross(cloth, p, -normal, (0.002, 0.05))
                    && !cross(cloth, p, normal, (0.0, 0.1))
                    && !cross(&flesh, p, normal, (5e-4, 0.12)),
            );
        }
    }
    bare as f32 * PATCH * 1e4
}

/// Le corps réaliste est fait de morceaux : jambes, short du modèle, torse. En course, aucun de
/// leurs bords ne doit percer le short. Au pire, une image par foulée : l'animation fait entrer
/// l'avant-bras dans la hanche, et le short pris entre les deux s'enfonce.
#[test]
fn no_skin_shows_through_a_running_short() {
    let (man, model) = mannequin("models/corps_reference.glb");
    let clothes = Clothes::of(&["short", "tshirt"]);
    let (wears, fitting) = tailor(&man, &clothes.layered(), 1).unwrap();
    let clip = model.skeleton.clip_index("course");
    let bones = |t: f32, part: f32| {
        let (mut pose, mut all): (Vec<Mat4>, _) = (Vec::new(), Vec::new());
        model.skeleton.sample_pose(clip, t, true, &mut pose);
        fitting.extend(&fitting.dressing(&pose, part), &mut all);
        all
    };
    let (mut points, mut faces) = (Vec::new(), Vec::new());
    for mesh in &model.meshes {
        let first = points.len() as u32;
        points.extend((mesh.vertices.iter().zip(&mesh.skin)).map(|(v, s)| (v.position.into(), *s)));
        let all = mesh.indices.as_chunks::<3>().0;
        faces.extend(all.iter().map(|f| f.map(|i| i + first)));
    }
    let nodes: Vec<usize> = (model.skeleton.skins.iter())
        .flat_map(|s| s.joints.iter().copied())
        .collect();
    let of_arm = |s: &SkinVertex| {
        let held = (s.joints.iter().zip(s.weights)).filter(|(j, _)| {
            // Les doigts pendent à la main.
            let mut up = Some(nodes[**j as usize]);
            std::iter::from_fn(|| {
                let node = &model.skeleton.nodes[up?];
                up = node.parent;
                Some(&node.name)
            })
            .any(|name| name.contains("bras") || name.contains("main"))
        });
        held.map(|(_, w)| w).sum::<f32>() > 0.4
    };
    let looked: Vec<[u32; 3]> = (faces.iter().copied())
        .filter(|f| {
            let corners = f.map(|i| &points[i as usize]);
            let y = corners
                .iter()
                .map(|c: &&(Vec3, SkinVertex)| c.0.y)
                .sum::<f32>()
                / 3.0;
            (0.66..0.95).contains(&y) && !corners.iter().any(|c| of_arm(&c.1))
        })
        .collect();

    let mut loom = Loom::dressed(&man.body, &wears, 1, &bones(0.0, 0.0));
    for piece in &mut loom.pieces {
        piece.air = Some(Breeze::even(Vec3::new(-4.1, 0.0, -2.9)));
    }
    let steps = (1.0 / 60.0 / STEP).round() as u32;
    for n in 1..=DRESSING {
        loom.follow(&wears, steps, &bones(0.0, n as f32 / DRESSING as f32));
    }
    let mut seen = Vec::new();
    for n in 1..=180 {
        let pose = bones(n as f32 / 60.0, 1.0);
        loom.follow(&wears, steps, &pose);
        if n < 60 || n % 4 != 0 {
            continue;
        }
        let skin: Vec<Vec3> = (points.iter())
            .map(|(p, s)| {
                let led = s.joints.iter().zip(s.weights);
                led.map(|(j, w)| pose[*j as usize].transform_point3(*p) * w)
                    .sum()
            })
            .collect();
        let short = &loom.pieces[0];
        let panels = short.mesh().panels.iter();
        let cloth: Vec<_> = panels
            .map(|t| t.corners.map(|k| short.x[k as usize]))
            .collect();
        seen.push(bare_skin(&cloth, &skin, &looked, &faces));
    }
    let mean = seen.iter().sum::<f32>() / seen.len() as f32;
    let most = seen.iter().copied().fold(0.0, f32::max);
    println!(
        "peau qui dépasse du short de plus de 2 mm : {mean:.2} cm² en moyenne, {most:.1} au pire"
    );
    assert!(
        mean < 1.0 && most < 12.0,
        "{mean:.2} cm², au pire {most:.1}"
    );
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

/// Sur un corps immobile et sans vent, une tenue s'endort toujours, même celle dont un pli de
/// manche tremblait sans fin après s'être affinée.
#[test]
fn clothes_always_come_to_rest() {
    const STARTS: [f32; 2] = [32.0, 33.0];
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
    let mut loom = GpuLoom::new(&gpu);
    for start in STARTS {
        let id = loom
            .add(&gpu, Some(&man.body), &wears, vec![None, None])
            .unwrap()
            .unwrap();
        let place = Mat4::from_translation(Vec3::new(start * 3.7e-4, 0.0, start * -2.3e-4))
            * Mat4::from_rotation_y(0.35);
        let bones = |part: f32| {
            let (mut pose, mut all): (Vec<Mat4>, _) = (Vec::new(), Vec::new());
            model.skeleton.sample_pose(None, 0.0, true, &mut pose);
            let pose: Vec<Mat4> = pose.iter().map(|m| place * *m).collect();
            fitting.extend(&fitting.dressing(&pose, part), &mut all);
            all
        };
        let mut go = |level: usize, part: f32, reset: bool, quiet: u32| {
            let bones = bones(part);
            let drive = Drive {
                id,
                bones: &bones,
                pieces: vec![(level, Some(Breeze::even(Vec3::ZERO))); 2],
                shift: Vec3::ZERO,
                reset,
                pull: 0.0,
                quiet,
            };
            loom.frame(&gpu, &[drive], (1.0 / 60.0 / STEP).round() as u32);
            gpu.wait_idle().unwrap();
            let speeds = loom.speeds(id).unwrap_or_else(|| vec![f32::MAX]);
            speeds.into_iter().fold(0.0, f32::max)
        };
        for n in 0..=DRESSING {
            go(0, n as f32 / DRESSING as f32, n == 0, 0);
        }
        for level in [0, 1] {
            let (mut calm, mut images) = (0, 0);
            while calm < 30 {
                images += 1;
                let speed = go(level, 1.0, false, images);
                calm = if speed < 0.03 { calm + 1 } else { 0 };
                assert!(
                    images < 330,
                    "départ {start}, finesse {level} : bouge encore à {speed} m/s"
                );
            }
            println!("départ {start}, finesse {level} : posé en {images} images");
        }
    }
}

/// Les mains sont retirées du contact, mais le bras reste fermé : par un bout ouvert, l'ourlet du
/// t-shirt entrait dans le poignet et y restait pris.
#[test]
fn the_wrists_are_closed() {
    let (man, model) = mannequin("models/corps_reference.glb");
    let nodes: Vec<usize> = (model.skeleton.skins.iter())
        .flat_map(|s| s.joints.iter().copied())
        .collect();
    let of_wrist = |i: u32| {
        let s = &man.body.skin[i as usize];
        let held = (s.joints.iter().zip(s.weights)).filter(|(j, _)| {
            let name = &model.skeleton.nodes[nodes[**j as usize]].name;
            name.contains("avant-bras") || name.contains("main")
        });
        held.map(|(_, w)| w).sum::<f32>() > 0.5
    };
    let arms = (man.body.faces.iter().zip(&man.body.open)).filter(|(f, _)| of_wrist(f[0]));
    let (all, open) = arms.fold((0, 0), |(all, open), (_, rim)| {
        (all + 1, open + usize::from(rim & 7 != 0))
    });
    assert!(
        all > 200 && open == 0,
        "{open} bords ouverts sur {all} triangles"
    );
}
