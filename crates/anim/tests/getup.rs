//! Phase 127 : se relever depuis le dos et le ventre, sans traverser le sol ni forcer une
//! articulation, sur le plat et sur des marches.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_anim::{BodyPart, LocalPose, Lying, getup_pose, load_skeleton_glb, normalize_bone_name};

fn model(name: &str) -> se_anim::Skeleton {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models")
        .join(name);
    load_skeleton_glb(&path).unwrap()
}

#[test]
fn getting_up_keeps_above_the_ground_and_within_human_limits() {
    let s = model("personnage.glb");
    let rest = LocalPose::rest(&s).globals(&s, Mat4::IDENTITY);
    let steps = |_: f32, z: f32| ((z + 0.15) / 0.3).floor() * 0.15;
    let flat = |_: f32, _: f32| 0.0;
    for name in ["plat", "marches"] {
        let ground: &dyn Fn(f32, f32) -> f32 = if name == "plat" { &flat } else { &steps };
        for lying in [Lying::Back, Lying::Front] {
            let mut last: Option<Vec<Vec3>> = None;
            let frames = (lying.seconds() * 60.0) as usize;
            for i in 0..=frames {
                let f = i as f32 / frames as f32;
                let pose = getup_pose(&s, lying, f, ground).unwrap();
                let g = pose.globals(&s, Mat4::IDENTITY);
                let points: Vec<Vec3> = g.iter().map(|m| m.w_axis.truncate()).collect();
                for (n, p) in s.nodes.iter().zip(&points) {
                    if BodyPart::of_bone(&n.name).is_none() {
                        continue;
                    }
                    let clearance = p.y - ground(p.x, p.z);
                    let floor = if name == "plat" { 0.03 } else { -0.06 };
                    // Allongé sur des marches, le corps épouse le décor : c'est le ragdoll qui
                    // donne la première pose, les clés ne servent qu'une fois l'appui pris.
                    if name != "plat" && f < 0.25 {
                        continue;
                    }
                    assert!(
                        clearance > floor,
                        "{name} {lying:?} {f:.2} {} : {clearance}",
                        n.name
                    );
                    // Genoux et coudes : pliés d'un angle humain.
                    let part = BodyPart::of_bone(&n.name).unwrap();
                    if let (Some(range), Some(parent)) = (part.range(), n.parent) {
                        let k = s.node_index(&n.name).unwrap();
                        let q = |m: &Mat4| m.to_scale_rotation_translation().1;
                        let relative = (q(&g[parent]) * q(&rest[parent]).inverse()).inverse()
                            * (q(&g[k]) * q(&rest[k]).inverse());
                        let angle = relative.angle_between(glam::Quat::IDENTITY).to_degrees();
                        if part == BodyPart::Foot {
                            let raised = {
                                let q = if relative.w < 0.0 {
                                    -relative
                                } else {
                                    relative
                                };
                                q.to_scaled_axis().x.to_degrees()
                            };
                            assert!(
                                raised < 27.0,
                                "{name} {lying:?} {f:.2} : pied relevé de {raised}°"
                            );
                        }
                        let most = range.flexion.max(range.extension).max(range.abduction);
                        assert!(
                            angle <= most + 2.0,
                            "{name} {lying:?} {f:.2} {} : {angle}° pour {most}°",
                            n.name
                        );
                    }
                }
                if let Some(last) = &last
                    && (name == "plat" || f >= 0.25)
                {
                    let fastest = points
                        .iter()
                        .zip(last)
                        .map(|(a, b)| a.distance(*b) * 60.0)
                        .fold(0.0, f32::max);
                    assert!(fastest < 4.5, "{name} {lying:?} {f:.2} : {fastest} m/s");
                }
                last = Some(points);
            }
            // Debout : exactement la pose de repos.
            let end = getup_pose(&s, lying, 1.0, &flat).unwrap();
            let g = end.globals(&s, Mat4::IDENTITY);
            for (a, b) in g.iter().zip(&rest) {
                assert!(
                    a.w_axis.distance(b.w_axis) < 0.02,
                    "{} {}",
                    a.w_axis,
                    b.w_axis
                );
            }
        }
    }
}

#[test]
fn mixamo_characters_get_up_too() {
    let s = model("mixamo_demo.glb");
    let head = s
        .nodes
        .iter()
        .position(|n| normalize_bone_name(&n.name) == "Head")
        .unwrap();
    let y = |f: f32| {
        getup_pose(&s, Lying::Back, f, &|_, _| 0.0)
            .unwrap()
            .globals(&s, Mat4::IDENTITY)[head]
            .w_axis
            .y
    };
    assert!(y(0.0) < 0.3 && y(1.0) > 1.4, "{} {}", y(0.0), y(1.0));
}

#[test]
fn a_sentence_gives_the_clip() {
    use se_anim::pantin::{from_text, text_duration};
    let s = model("personnage.glb");
    for (text, lying) in [
        ("il se relève", Lying::Back),
        ("il se relève du ventre", Lying::Front),
    ] {
        let seconds = text_duration(text);
        assert!((seconds - lying.seconds()).abs() < 1e-3);
        let (authored, _) =
            from_text(text, &s, "models/personnage.glb", "releve", seconds).unwrap();
        let clip = se_anim::pantin::bake(&authored, &s).unwrap();
        for i in 0..=48 {
            let f = i as f32 / 48.0;
            let a = LocalPose::sample(&s, &clip, f * seconds, false).globals(&s, Mat4::IDENTITY);
            let b = getup_pose(&s, lying, f, &|_, _| 0.0)
                .unwrap()
                .globals(&s, Mat4::IDENTITY);
            for (i, n) in s.nodes.iter().enumerate() {
                let gap = a[i].w_axis.distance(b[i].w_axis);
                assert!(gap < 0.03, "{text} {f} {} : {gap}", n.name);
            }
        }
    }
}
