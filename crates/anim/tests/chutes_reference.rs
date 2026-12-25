//! Phase 181 : les sept chutes de la vidéo de référence, rejouées avec un corps de 80 kg et
//! comparées aux valeurs lues sur la vidéo (`docs/reference-corps-voiture/README.md`).
//!
//! `SE_FALL_DIR=<dossier>` y écrit la pose et les mesures de chaque tick, pour les dessiner.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use bevy_ecs::world::{Mut, World};
use glam::{Mat4, Vec3};
use se_anim::active_ragdoll::{RagdollSim, step};
use se_anim::{
    ActiveRagdoll, BodyPart, FallScene, ImpactTrace, LocalPose, REFERENCE_MASS, RagdollState,
    ReferenceFall, Skeleton, load_skeleton_glb,
};
use se_ecs::Transform3d;
use se_physics::{
    Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig, QueryFilter3d,
    physics3d_step,
};

const DT: f32 = 0.05;
const G: f32 = 9.81;

struct Run {
    trace: ImpactTrace,
    /// Pose de chaque tick, et secondes depuis le départ de la chute.
    poses: Vec<(f32, Vec<Mat4>)>,
    /// Ordre dans lequel les membres ont touché (sans les pieds, déjà au sol).
    touched: Vec<(f32, String)>,
    state: RagdollState,
}

fn model() -> Skeleton {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/corps_reference.glb");
    load_skeleton_glb(&path).unwrap()
}

fn play(scene: &FallScene, skeleton: &Skeleton) -> Run {
    let mut world = World::new();
    world.insert_resource(Physics3dConfig::default());
    world.insert_resource(Physics3d::default());
    let entity: Entity = world.spawn_empty().id();
    for b in &scene.blocks {
        let shape = ColliderShape3d::Box {
            half_extents: b.half,
        };
        world.spawn((
            Transform3d {
                rotation: Vec3::new(b.pitch, 0.0, 0.0),
                ..Transform3d::from_xyz(b.center.x, b.center.y, b.center.z)
            },
            Collider3d::new(shape).in_layer(CollisionLayer::Terrain),
        ));
    }
    let mut rag = ActiveRagdoll {
        mass: REFERENCE_MASS,
        down_time: 100.0,
        ..ActiveRagdoll::default()
    };
    let mut sim: Option<RagdollSim> = None;
    let mut poses = Vec::new();
    let mut touched: Vec<(f32, String)> = Vec::new();
    let start = Mat4::from_rotation_translation(scene.rotation(), scene.start);
    let standing = if scene.walk > 0.0 {
        let clip = &skeleton.clips[skeleton.clip_index("marche").unwrap()];
        LocalPose::sample(skeleton, clip, clip.duration * scene.stride, true)
    } else {
        LocalPose::rest(skeleton)
    };
    for tick in 0..(scene.seconds / DT) as usize {
        physics3d_step(&mut world);
        if tick == 2 {
            rag.launch = Some(scene.launch);
        }
        let targets = standing.globals(skeleton, start);
        world.resource_scope(|_, mut physics: Mut<Physics3d>| {
            step(
                &mut rag,
                &mut sim,
                skeleton,
                &targets,
                start,
                &mut physics,
                entity,
                Vec3::ZERO,
                DT,
            )
        });
        let pose: Vec<Mat4> = se_anim::active_ragdoll::globals(&rag, skeleton, &targets).unwrap();
        let at = (tick as f32 - 2.0) * DT;
        let physics = world.resource::<Physics3d>();
        let filter = QueryFilter3d::solid_ground().excluding(entity);
        for (node, m) in skeleton.nodes.iter().zip(&pose) {
            let Some(part) = BodyPart::of_bone(&node.name) else {
                continue;
            };
            let reach = if part == BodyPart::Pelvis || part == BodyPart::Torso {
                0.14
            } else {
                0.10
            };
            let probe = ColliderShape3d::Sphere { radius: reach };
            let hit = !physics
                .overlap(&probe, m.w_axis.truncate(), glam::Quat::IDENTITY, &filter)
                .is_empty();
            if at > 0.0
                && hit
                && part != BodyPart::Foot
                && !touched.iter().any(|(_, n)| *n == node.name)
            {
                touched.push((at, node.name.clone()));
            }
        }
        poses.push((at, pose));
    }
    Run {
        trace: sim.as_ref().map(RagdollSim::trace).unwrap_or_default(),
        poses,
        touched,
        state: rag.state,
    }
}

fn save(fall: ReferenceFall, scene: &FallScene, run: &Run) {
    let Ok(dir) = std::env::var("SE_FALL_DIR") else {
        return;
    };
    let poses: Vec<_> = run
        .poses
        .iter()
        .map(|(t, p)| (t, p.iter().map(Mat4::to_cols_array).collect::<Vec<_>>()))
        .collect();
    let blocks: Vec<_> = (scene.blocks.iter())
        .map(|b| (b.center.to_array(), b.half.to_array(), b.pitch))
        .collect();
    let out = serde_json::json!({
        "id": fall.id(), "blocks": blocks, "poses": poses, "curve": run.trace.curve(),
        "nodes": model().nodes.iter().map(|n| n.name.clone()).collect::<Vec<_>>(),
    });
    std::fs::create_dir_all(&dir).unwrap();
    let path = std::path::Path::new(&dir).join(format!("{}.json", fall.id()));
    std::fs::write(path, out.to_string()).unwrap();
}

/// À chaque instant, ce que le corps reçoit explique son élan : ∫F dt = Δp, à 5 % près.
fn momentum_gap(trace: &ImpactTrace) -> f32 {
    let samples: Vec<_> = trace.samples().copied().collect();
    let mut worst: f32 = 0.0;
    // Par tranches d'un dixième de seconde, celles qui portent un choc.
    for part in samples.windows(13).step_by(6) {
        let (first, rest) = part.split_first().unwrap();
        let given: Vec3 = rest.iter().map(|s| s.impulse).sum();
        let time: f32 = rest.iter().map(|s| s.dt).sum();
        let gained = rest.last().unwrap().momentum - first.momentum;
        let expected = gained + Vec3::Y * REFERENCE_MASS * G * time;
        if expected.length() > REFERENCE_MASS * G * time * 1.5 {
            let gap = (given - expected).length() / expected.length();
            if std::env::var("SE_GAP").is_ok() && gap > 0.05 {
                println!("reçu {given:.1} attendu {expected:.1}");
            }
            worst = worst.max(gap);
        }
    }
    worst
}

#[test]
fn seven_falls_match_the_reference_video() {
    let skeleton = model();
    let mut wrong = Vec::new();
    for fall in ReferenceFall::ALL {
        let scene = fall.scene();
        let run = play(&scene, &skeleton);
        save(fall, &scene, &run);
        let [speed, force] = run.trace.peaks();
        let weight = run.trace.force() / (REFERENCE_MASS * G);
        let gap = momentum_gap(&run.trace);
        let order: Vec<String> = (run.touched.iter())
            .map(|(t, n)| format!("{n} {t:.2}"))
            .collect();
        println!(
            "{:<26} bassin {speed:.2} m/s (vidéo {:.1})  force {:.1} kN (vidéo {:.1})  repos {:.3} P  élan {:.1} %  {:?}\n    {}",
            fall.label(),
            scene.pelvis_speed,
            force / 1e3,
            scene.ground_force / 1e3,
            weight,
            gap * 100.0,
            run.state,
            order.join(", "),
        );
        let mut check = |ok: bool, what: String| {
            if !ok {
                wrong.push(format!("{} : {what}", fall.label()));
            }
        };
        check(
            (speed / scene.pelvis_speed - 1.0).abs() < 0.15,
            format!("bassin {speed} m/s"),
        );
        check(
            (force / scene.ground_force - 1.0).abs() < 0.30,
            format!("force {force} N"),
        );
        check(
            (weight - 1.0).abs() < 0.02,
            format!("au repos {weight} fois le poids"),
        );
        check(gap < 0.05, format!("élan à {gap}"));
        check(run.state == RagdollState::Down, format!("{:?}", run.state));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
