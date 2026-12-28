//! Un corps posé que rien ne pousse s'endort et ne coûte plus rien. Il se réveille dès qu'on le
//! touche, qu'on le pousse ou qu'on lui retire son appui.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Duration;

use glam::{DVec3, Vec3};
use se_anim::flesh::Flesh;
use se_anim::{ActiveRagdoll, ReferenceFall};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{EntityId, Model3d, Transform3d};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig, RigidBody3d,
};

/// Hauteur (m) de l'estrade où tombent les corps, au-dessus du sol.
const STAGE: f32 = 1.0;

struct Play {
    engine: Engine,
    stage: Entity,
}

impl Play {
    /// `bodies` corps tombent à 2,2 m les uns des autres sur l'estrade ; `threads` fils de calcul.
    fn new(bodies: u32, threads: usize) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        se_anim::install_anim(&mut engine, assets, true).unwrap();
        engine.world.resource_mut::<Physics3dConfig>().threads = threads;
        let slab = |world: &mut se_ecs::world::World, id: u64, top: f32| {
            let mut place = Transform3d::from_xyz(0.0, top - 0.1, 0.0);
            place.scale = Vec3::new(60.0, 0.2, 60.0);
            let shape = ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            };
            let solid = Collider3d::new(shape).in_layer(CollisionLayer::Terrain);
            world.spawn((EntityId(id), place, solid)).id()
        };
        slab(&mut engine.world, 1, 0.0);
        let stage = slab(&mut engine.world, 2, STAGE);
        let fall = ReferenceFall::Flat.scene();
        for i in 0..bodies {
            let at = DVec3::new(f64::from(i) * 2.2, f64::from(STAGE), 0.0);
            let set = fall.staged(at, i as f32 * 67.0, "", None).unwrap();
            engine.world.spawn((
                EntityId(u64::from(i) + 10),
                set.transform,
                Model3d::new("models/corps_reference.glb"),
                ActiveRagdoll {
                    launch: Some(set.launch),
                    down_time: 1e6,
                    ..ActiveRagdoll::default()
                },
                Flesh::default(),
            ));
        }
        Self { engine, stage }
    }

    fn seconds(&mut self, seconds: f32) {
        for _ in 0..(seconds * 20.0).round() as usize {
            self.engine.advance(Duration::from_millis(50));
        }
    }

    /// Laisse tomber les corps, puis vérifie qu'ils dorment.
    fn asleep(mut self) -> Self {
        self.seconds(9.0);
        assert_eq!(self.awake(), 0, "un corps posé que rien ne pousse dort");
        self
    }

    fn awake(&self) -> usize {
        self.engine
            .world
            .resource::<Physics3d>()
            .stats()
            .active_bodies
    }

    fn poses(&mut self) -> Vec<Vec3> {
        let world = &mut self.engine.world;
        let mut all: Vec<_> = (world.query::<(&EntityId, &ActiveRagdoll)>().iter(world))
            .map(|(id, rag)| (id.0, rag.points.clone()))
            .collect();
        all.sort_by_key(|(id, _)| *id);
        (all.into_iter())
            .flat_map(|(_, points)| points.into_iter().map(Vec3::from))
            .collect()
    }

    /// Plus grand déplacement d'une articulation depuis `before` (m).
    fn moved(&mut self, before: &[Vec3]) -> f32 {
        (self.poses().iter().zip(before)).fold(0.0, |far, (a, b)| far.max(a.distance(*b)))
    }
}

#[test]
fn a_body_at_rest_sleeps_without_moving() {
    let mut play = Play::new(1, 0).asleep();
    let before = play.poses();
    assert!(before.iter().all(|p| p.y > STAGE - 0.02), "{before:?}");
    play.seconds(5.0);
    assert_eq!(play.awake(), 0);
    assert_eq!(play.moved(&before), 0.0, "un corps endormi ne bouge plus");
}

#[test]
fn a_thrown_ball_wakes_the_body_it_hits() {
    let mut play = Play::new(1, 0).asleep();
    let before = play.poses();
    let middle = before.iter().sum::<Vec3>() / before.len() as f32;
    let mut ball = Collider3d::new(ColliderShape3d::Sphere { radius: 0.25 });
    ball.weigh(40.0).unwrap();
    play.engine.world.spawn((
        EntityId(100),
        Transform3d::from_xyz(middle.x - 2.0, STAGE + 0.3, middle.z),
        RigidBody3d {
            velocity: Vec3::X * 8.0,
            ..RigidBody3d::new(BodyKind::Dynamic)
        },
        ball,
    ));
    play.seconds(1.5);
    let moved = play.moved(&before);
    assert!(
        moved > 0.1,
        "une boule de 40 kg à 8 m/s le déplace : {moved} m"
    );
    play.seconds(15.0);
    let poses = play.poses();
    assert!(poses.iter().all(|p| p.y > STAGE - 0.05), "{poses:?}");
}

#[test]
fn a_body_falls_when_its_support_goes() {
    let mut play = Play::new(1, 0).asleep();
    let stage = play.stage;
    play.engine.world.despawn(stage);
    play.seconds(9.0);
    let poses = play.poses();
    let high = poses.iter().fold(f32::MIN, |h, p| h.max(p.y));
    assert!(high < 0.6, "il est tombé jusqu'au sol : {high} m");
    assert_eq!(play.awake(), 0, "il s'y rendort");
}

#[test]
fn a_push_wakes_a_body() {
    let mut play = Play::new(1, 0).asleep();
    let before = play.poses();
    let world = &mut play.engine.world;
    let mut bodies = world.query::<&mut ActiveRagdoll>();
    bodies.single_mut(world).unwrap().push = [0.0, 0.0, 3.0];
    play.seconds(2.0);
    let moved = play.moved(&before);
    assert!(moved > 0.1, "une poussée de 3 m/s le déplace : {moved} m");
}

#[test]
fn the_number_of_threads_changes_nothing() {
    let play = |threads| {
        let mut play = Play::new(6, threads);
        let mut seen = Vec::new();
        for _ in 0..8 {
            play.seconds(1.0);
            seen.push(play.poses());
        }
        seen
    };
    let one = play(1);
    for threads in [2, 5] {
        assert!(play(threads) == one, "{threads} fils : autres poses");
    }
}
