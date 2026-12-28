//! Le personnage de test (`assets/models/personnage.glb`, généré par
//! `tools/blender/personnage.py`) : os de la phase 18 conservés, os ajoutés pour l'IK, clips
//! de la phase 31, cheville immobile en monde pendant l'appui de la marche.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_anim::{LocalPose, load_skeleton_glb};

fn model() -> se_anim::Skeleton {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/personnage.glb");
    load_skeleton_glb(&path).unwrap()
}

#[test]
fn bones_and_clips() {
    let s = model();
    for bone in [
        "bassin",
        "torse",
        "tete",
        "bras.G",
        "bras.D",
        "cuisse.G",
        "cuisse.D",
        "tibia.G",
        "tibia.D",
        "avant-bras.G",
        "avant-bras.D",
        "main.G",
        "main.D",
        "pied.G",
        "pied.D",
    ] {
        assert!(
            s.node_index(bone).is_some(),
            "os « {bone} » absent : {:?}",
            s.node_names()
        );
    }
    for clip in [
        "repos",
        "marche",
        "course",
        "recul",
        "salut",
        "poignee_de_main",
    ] {
        assert!(
            s.clip_index(clip).is_some(),
            "clip « {clip} » absent : {:?}",
            s.clip_names()
        );
    }
    let rest = LocalPose::rest(&s).globals(&s, Mat4::IDENTITY);
    let ankle = rest[s.node_index("pied.G").unwrap()].w_axis.truncate();
    assert!((ankle.y - 0.08).abs() < 1e-3, "{ankle}");
    assert!(ankle.x > 0.0, ".G du côté +X : {ankle}");
    let toe_dir = rest[s.node_index("pied.G").unwrap()].transform_vector3(Vec3::Y);
    println!("axe Y local du pied au repos : {toe_dir}");
}

#[test]
fn walk_stance_ankle_moves_back_at_walk_speed() {
    let s = model();
    let clip = &s.clips[s.clip_index("marche").unwrap()];
    let ankle = s.node_index("pied.G").unwrap();
    let mut planted = Vec::new();
    let n = 60;
    for i in 0..n {
        let t = clip.duration * i as f32 / n as f32;
        let g = LocalPose::sample(&s, clip, t, true).globals(&s, Mat4::IDENTITY);
        let p = g[ankle].w_axis.truncate();
        if p.y < 0.081 {
            planted.push((t, p));
        }
    }
    // Pied à plat : environ 28 % du cycle ; avant, il roule sur le talon, après, sur la pointe.
    assert!(planted.len() > n / 4, "{}", planted.len());
    let (t0, p0) = planted[1];
    let (t1, p1) = planted[planted.len() - 2];
    let speed = (p1.z - p0.z) / (t1 - t0);
    // Recule (+Z) à 1,1 m/s pendant que le corps avance vers −Z.
    assert!((speed - 1.1).abs() < 0.05, "{speed}");
}

/// Le dernier instant d'un cycle est le premier : sinon tout le corps saute à chaque boucle.
#[test]
fn cycles_close_without_a_jump() {
    for file in ["personnage", "corps_reference"] {
        let path = format!(
            "{}/../../assets/models/{file}.glb",
            env!("CARGO_MANIFEST_DIR")
        );
        let s = load_skeleton_glb(std::path::Path::new(&path)).unwrap();
        for name in ["repos", "marche", "course", "recul"] {
            let clip = &s.clips[s.clip_index(name).unwrap()];
            let at = |t: f32| LocalPose::sample(&s, clip, t, false).globals(&s, Mat4::IDENTITY);
            let (first, last) = (at(0.0), at(clip.duration));
            for (node, (a, b)) in s.nodes.iter().zip(first.iter().zip(&last)) {
                let jump = a.w_axis.truncate().distance(b.w_axis.truncate());
                assert!(jump < 0.005, "{file}, {name}, {} : {jump} m", node.name);
            }
        }
    }
}
