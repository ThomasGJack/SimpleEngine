//! Les clips du personnage du moteur respectent les limites d'un corps humain, et les semelles
//! roulent sur le sol sans le traverser ni glisser.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_anim::{AnimationClip, LocalPose, Skeleton, load_skeleton_glb, natural_speed, read_joints};

fn model() -> Skeleton {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/personnage.glb");
    load_skeleton_glb(&path).unwrap()
}

#[test]
fn engine_clips_stay_within_human_limits() {
    let s = model();
    assert!(!s.clips.is_empty());
    for clip in &s.clips {
        for i in 0..=120 {
            let t = clip.duration * i as f32 / 120.0;
            let pose = LocalPose::sample(&s, clip, t, true).globals(&s, Mat4::IDENTITY);
            for joint in read_joints(&s, &pose) {
                assert!(
                    joint.excess() < 1.0,
                    "« {} » à {t:.2} s : {} plié à {:.0}°, limites {:?}",
                    clip.name,
                    joint.bone,
                    joint.angles,
                    joint.limits
                );
            }
        }
    }
}

/// Talon et pointe de la semelle d'un pied à l'instant `t`.
fn sole(s: &Skeleton, clip: &AnimationClip, bone: &str, t: f32) -> [Vec3; 2] {
    let foot = s.node_index(bone).unwrap();
    let rest = LocalPose::rest(s).globals(s, Mat4::IDENTITY)[foot];
    let now = LocalPose::sample(s, clip, t, true).globals(s, Mat4::IDENTITY)[foot];
    let ankle = rest.w_axis.truncate();
    // Avant = −Z ; la semelle est à la hauteur 0.
    [0.07, -0.17].map(|z| {
        let point = Vec3::new(ankle.x, 0.0, ankle.z + z);
        (now * rest.inverse()).transform_point3(point)
    })
}

#[test]
fn soles_roll_on_the_ground_without_sliding() {
    let s = model();
    for (name, speed) in [("marche", 1.1), ("course", 2.3), ("recul", -0.7)] {
        let clip = &s.clips[s.clip_index(name).unwrap()];
        let natural = natural_speed(&s, clip).unwrap();
        assert!(
            (natural - f32::abs(speed)).abs() < 0.08,
            "{name} : {natural:.2} m/s"
        );
        let frames = (clip.duration * 30.0).round() as usize;
        let mut supported = 0;
        for frame in 0..frames {
            let at = |bone, f: usize| sole(&s, clip, bone, f as f32 / 30.0);
            let mut on_ground = false;
            for bone in ["pied.G", "pied.D"] {
                for (now, next) in at(bone, frame).into_iter().zip(at(bone, frame + 1)) {
                    assert!(now.y > -0.005, "{name} : semelle sous le sol, {now}");
                    if now.y.abs() < 0.001 && next.y.abs() < 0.001 {
                        on_ground = true;
                        let slide = (next.z - now.z) * 30.0 - speed;
                        assert!(slide.abs() < 0.12, "{name} : glisse à {slide:.2} m/s");
                    }
                }
            }
            supported += usize::from(on_ground);
        }
        // Marcher, c'est toujours avoir un pied au sol ; courir, non.
        let share = supported as f32 / frames as f32;
        if name == "course" {
            assert!((0.5..0.9).contains(&share), "{name} : {share:.2}");
        } else {
            assert!(share > 0.95, "{name} : {share:.2}");
        }
    }
}
