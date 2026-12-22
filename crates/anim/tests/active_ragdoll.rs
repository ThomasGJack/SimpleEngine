//! Ragdoll actif (phase 33 bis) sur le personnage de test : petite poussée = se rattrape ;
//! grosse poussée = chute avec les mains en avant (elles touchent le sol avant la tête),
//! puis relevé plus loin ; dans un escalier aussi ; déterministe.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use bevy_ecs::world::{Mut, World};
use glam::{Mat4, Quat, Vec3};
use se_anim::active_ragdoll::step;
use se_anim::{ActiveRagdoll, LocalPose, RagdollState, load_skeleton_glb};
use se_ecs::Transform3d;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig,
    QueryFilter3d, RigidBody3d, physics3d_step,
};

fn model() -> se_anim::Skeleton {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/personnage.glb");
    load_skeleton_glb(&path).unwrap()
}

/// Sol d'une scène d'essai, solide dans le monde physique commun.
#[derive(Clone, Copy)]
enum Scene {
    /// Aucun collider : le personnage a son plancher à hauteur des pieds.
    Empty,
    /// Escalier qui descend vers −Z (devant le personnage, qui regarde vers −Z) : marches de
    /// 15 cm tous les 30 cm à partir de z = −0.5.
    Stairs,
    /// Sol plat et mur de 3 m de haut à 80 cm devant le personnage.
    Wall,
}

const WALL_Z: f32 = -0.8;

fn solid(world: &mut World, center: Vec3, half: Vec3, layer: CollisionLayer) -> Entity {
    world
        .spawn((
            Transform3d::from_xyz(center.x, center.y, center.z),
            Collider3d::new(ColliderShape3d::Box { half_extents: half }).in_layer(layer),
        ))
        .id()
}

fn physical_world(scene: Scene) -> World {
    let mut world = World::new();
    world.insert_resource(Physics3dConfig::default());
    world.insert_resource(Physics3d::default());
    let (terrain, building) = (CollisionLayer::Terrain, CollisionLayer::Building);
    match scene {
        Scene::Empty => {}
        Scene::Stairs => {
            for i in 0..=10 {
                let top = -0.15 * i as f32;
                // La dernière marche se prolonge loin.
                let front = -0.5 - 0.3 * i as f32;
                let back = if i == 0 { 10.0 } else { front + 0.3 };
                let front = if i == 10 { -30.0 } else { front };
                solid(
                    &mut world,
                    Vec3::new(0.0, top - 1.0, (front + back) * 0.5),
                    Vec3::new(10.0, 1.0, (back - front) * 0.5),
                    terrain,
                );
            }
        }
        Scene::Wall => {
            let half = Vec3::new(20.0, 0.5, 20.0);
            solid(&mut world, Vec3::NEG_Y * 0.5, half, terrain);
            let half = Vec3::new(5.0, 1.5, 0.1);
            solid(
                &mut world,
                Vec3::new(0.0, 1.5, WALL_Z - 0.1),
                half,
                building,
            );
        }
    }
    physics3d_step(&mut world);
    world
}

fn floor(world: &World, p: Vec3) -> f32 {
    let filter = QueryFilter3d::fixed();
    world
        .resource::<Physics3d>()
        .ground_below(p + Vec3::Y, 50.0, &filter)
        .map_or(0.0, |hit| hit.point.y)
}

#[derive(Debug, Default)]
struct Report {
    states: Vec<RagdollState>,
    max_state_fall: bool,
    hand_first: Option<bool>,
    final_root: Vec3,
    final_state: RagdollState,
    min_head_clearance: f32,
}

fn run(push: [f32; 3], scene: Scene, start: Vec3, ticks: usize) -> (Report, ActiveRagdoll) {
    let s = model();
    let mut world = physical_world(scene);
    let entity = world.spawn_empty().id();
    let bodies = world.resource::<Physics3d>().body_count();
    let clip = s.clip_index("repos").map(|i| s.clips[i].clone());
    let dt = 0.05;
    let mut root = start;
    let mut yaw = 0.0f32;
    let mut rag = ActiveRagdoll::default();
    let mut sim = None;
    let mut report = Report {
        min_head_clearance: f32::MAX,
        ..Report::default()
    };
    let head = s.node_index("tete").unwrap();
    let torso = s.node_index("torse").unwrap();
    let hands = [
        s.node_index("main.G").unwrap(),
        s.node_index("main.D").unwrap(),
    ];
    for tick in 0..ticks {
        let t = tick as f32 * dt;
        let pose = clip.as_ref().map_or_else(
            || LocalPose::rest(&s),
            |c| LocalPose::sample(&s, c, t, true),
        );
        let place = Mat4::from_rotation_translation(Quat::from_rotation_y(yaw.to_radians()), root);
        let targets = pose.globals(&s, place);
        if tick == 5 {
            rag.push = push;
        }
        // Ordre du serveur : un pas de physique, puis l'animation.
        physics3d_step(&mut world);
        let out = world.resource_scope(|_, mut physics: Mut<Physics3d>| {
            step(
                &mut rag,
                &mut sim,
                &s,
                &targets,
                place,
                &mut physics,
                entity,
                Vec3::ZERO,
                dt,
            )
        });
        if let Some(r) = out.new_root {
            root = r;
            yaw = out.new_yaw.unwrap_or(yaw);
        }
        if report.states.last() != Some(&rag.state) {
            report.states.push(rag.state);
        }
        if rag.state == RagdollState::Falling {
            report.max_state_fall = true;
        }
        if rag.drives_pose() {
            let touch = |i: usize| {
                let p = Vec3::from(rag.points[i]);
                p.y - floor(&world, p)
            };
            let head_c = touch(head).min(touch(torso));
            report.min_head_clearance = report.min_head_clearance.min(touch(head));
            let hand_c = hands.iter().map(|&h| touch(h)).fold(f32::MAX, f32::min);
            if report.hand_first.is_none() && (hand_c < 0.12 || head_c < 0.12) {
                report.hand_first = Some(hand_c < 0.12 && hand_c <= head_c);
            }
        }
    }
    if !rag.drives_pose() {
        let physics = world.resource::<Physics3d>();
        assert_eq!(
            physics.body_count(),
            bodies,
            "les os quittent le monde physique"
        );
    }
    report.final_root = root;
    report.final_state = rag.state;
    (report, rag)
}

#[test]
fn light_push_recovers_without_falling() {
    let (r, _) = run([0.0, 0.0, -0.6], Scene::Empty, Vec3::ZERO, 120);
    println!("{r:?}");
    assert!(!r.max_state_fall, "{r:?}");
    assert!(r.states.contains(&RagdollState::Stumbling), "{r:?}");
    assert_eq!(r.final_state, RagdollState::Standing, "{r:?}");
}

#[test]
fn strong_push_falls_protects_and_gets_up() {
    let (r, rag) = run([0.0, 0.0, -3.0], Scene::Empty, Vec3::ZERO, 240);
    println!("{r:?}");
    assert!(r.max_state_fall, "{r:?}");
    assert!(r.states.contains(&RagdollState::Down), "{r:?}");
    assert!(r.states.contains(&RagdollState::GettingUp), "{r:?}");
    assert_eq!(r.final_state, RagdollState::Standing, "{r:?}");
    assert_eq!(
        r.hand_first,
        Some(true),
        "les mains doivent toucher le sol en premier : {r:?}"
    );
    assert!(
        r.final_root.z < -0.3,
        "relevé plus loin dans le sens de la poussée : {r:?}"
    );
    assert_eq!(rag.falls, 1);
}

#[test]
fn pushed_down_the_stairs_catches_with_arms_and_gets_up() {
    let (r, _) = run(
        [0.0, 0.0, -2.5],
        Scene::Stairs,
        Vec3::new(0.0, 0.0, -0.3),
        300,
    );
    println!("{r:?}");
    assert!(r.max_state_fall, "{r:?}");
    assert_eq!(r.hand_first, Some(true), "{r:?}");
    assert_eq!(r.final_state, RagdollState::Standing, "{r:?}");
    // Relevé sur une marche plus basse.
    assert!(r.final_root.y < -0.1, "{r:?}");
    assert!(r.min_head_clearance > 0.0, "{r:?}");
}

#[test]
fn deterministic() {
    let a = run(
        [0.4, 0.0, -3.0],
        Scene::Stairs,
        Vec3::new(0.0, 0.0, -0.3),
        150,
    )
    .1;
    let b = run(
        [0.4, 0.0, -3.0],
        Scene::Stairs,
        Vec3::new(0.0, 0.0, -0.3),
        150,
    )
    .1;
    assert_eq!(a, b);
}

/// Phase 114 : le corps vit dans le même monde que le décor et les objets.
#[test]
fn thrown_against_a_wall_stays_in_front_of_it() {
    let s = model();
    let mut world = physical_world(Scene::Wall);
    let crate_ = world
        .spawn((
            Transform3d::from_xyz(0.0, 0.25, -0.45),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d {
                density: 40.0,
                ..Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::splat(0.25),
                })
            },
        ))
        .id();
    let entity = world.spawn_empty().id();
    let targets = LocalPose::rest(&s).globals(&s, Mat4::IDENTITY);
    let mut rag = ActiveRagdoll {
        push: [0.0, 1.0, -6.0],
        ..ActiveRagdoll::default()
    };
    let mut sim = None;
    let mut moved = 0.0f32;
    for _ in 0..40 {
        world.resource_scope(|_, mut physics: Mut<Physics3d>| {
            step(
                &mut rag,
                &mut sim,
                &s,
                &targets,
                Mat4::IDENTITY,
                &mut physics,
                entity,
                Vec3::ZERO,
                0.05,
            )
        });
        physics3d_step(&mut world);
        for p in &rag.points {
            assert!(p[2] > WALL_Z - 0.05, "os dans le mur : {p:?}");
        }
        let at = world.get::<Transform3d>(crate_).unwrap().translation;
        moved = moved.max(at.distance(Vec3::new(0.0, 0.25, -0.45)));
    }
    assert!(
        moved > 0.05,
        "la caisse est bousculée par le corps : {moved}"
    );
}
