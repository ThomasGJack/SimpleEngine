//! Rejoue une chute de référence sur le corps du moteur, sans fenêtre ni jeu.

#![allow(clippy::unwrap_used, dead_code)]

use bevy_ecs::entity::Entity;
use bevy_ecs::world::{Mut, World};
use glam::{Mat4, Vec3};
use se_anim::active_ragdoll::{RagdollSim, step};
use se_anim::flesh::muscles::JointTorque;
use se_anim::{
    ActiveRagdoll, BodyPart, FallScene, ImpactTrace, LocalPose, REFERENCE_MASS, RagdollState,
    Skeleton, load_skeleton_glb,
};
use se_ecs::Transform3d;
use se_physics::{
    Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig, QueryFilter3d,
    physics3d_step,
};

pub const DT: f32 = 0.05;
pub const G: f32 = 9.81;

pub struct Run {
    pub trace: ImpactTrace,
    /// Pose de chaque tick, et secondes depuis le départ de la chute.
    pub poses: Vec<(f32, Vec<Mat4>)>,
    /// Couples des muscles à chaque tick ; vide avant la chute.
    pub torques: Vec<Vec<JointTorque>>,
    /// Ordre dans lequel les membres ont touché (sans les pieds, déjà au sol).
    pub touched: Vec<(f32, String)>,
    pub state: RagdollState,
    /// Monde physique à la fin (décor compris).
    pub world: World,
    pub entity: Entity,
}

pub fn model() -> Skeleton {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/corps_reference.glb");
    load_skeleton_glb(&path).unwrap()
}

pub fn play(scene: &FallScene, skeleton: &Skeleton) -> Run {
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
    let mut torques = Vec::new();
    let mut touched: Vec<(f32, String)> = Vec::new();
    let start = Mat4::from_rotation_translation(scene.rotation(), scene.start);
    let ahead = Vec3::NEG_Z * scene.walk;
    // Pose animée à `t` secondes du départ de la chute, avec la marche qui la précède.
    let animated = |t: f32| {
        let t = t.min(0.0);
        let pose = if scene.walk > 0.0 {
            let clip = &skeleton.clips[skeleton.clip_index("marche").unwrap()];
            LocalPose::sample(skeleton, clip, clip.duration * scene.stride + t, true)
        } else {
            LocalPose::rest(skeleton)
        };
        let root = Mat4::from_translation(ahead * t) * start;
        (pose.globals(skeleton, root), root)
    };
    for tick in 0..(scene.seconds / DT) as usize {
        physics3d_step(&mut world);
        if tick == 2 {
            let mut launch = scene.launch;
            launch.velocity = (Vec3::from(launch.velocity) - ahead).to_array();
            rag.launch = Some(launch);
        }
        let (targets, root) = animated((tick as f32 - 2.0) * DT);
        world.resource_scope(|_, mut physics: Mut<Physics3d>| {
            step(
                &mut rag,
                &mut sim,
                skeleton,
                &targets,
                root,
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
        torques.push(sim.as_ref().map(RagdollSim::torques).unwrap_or_default());
    }
    Run {
        trace: sim.as_ref().map(RagdollSim::trace).unwrap_or_default(),
        poses,
        torques,
        touched,
        state: rag.state,
        world,
        entity,
    }
}
