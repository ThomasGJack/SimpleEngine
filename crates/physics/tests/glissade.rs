//! Corps cinématiques seuls éveillés : les poser à leur place, sans vrai pas, donne le même
//! résultat qu'un vrai pas.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_command::{EntityId, Signal, Signals};
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, QueryFilter3d, RayQuery3d,
    RigidBody3d, install_physics3d,
};

const TICKS: usize = 160;

fn cuboid(x: f32, y: f32, z: f32) -> Collider3d {
    Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(x, y, z),
    })
}

/// Une plateforme traverse une zone, puis pousse une caisse endormie. Avec `busy`, une balle tombe
/// sans fin au loin : tous les pas sont de vrais pas.
struct Run {
    /// Place de la plateforme vue par la physique, et de la caisse, à chaque tick (bits).
    path: Vec<[u64; 6]>,
    signals: Vec<(usize, Signal)>,
    glided: usize,
}

fn run(busy: bool) -> Run {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    engine.world.insert_resource(Signals::default());
    let mut id = 0;
    let mut spawn = |engine: &mut Engine, at: Vec3, kind: BodyKind, c: Collider3d| -> Entity {
        id += 1;
        let place = Transform3d::from_xyz(at.x, at.y, at.z);
        let body = RigidBody3d::new(kind);
        engine.world.spawn((EntityId(id), place, body, c)).id()
    };
    let ground = cuboid(100.0, 1.0, 100.0);
    spawn(&mut engine, Vec3::NEG_Y, BodyKind::Fixed, ground);
    let crate_ = spawn(
        &mut engine,
        Vec3::new(20.0, 0.5, 0.0),
        BodyKind::Dynamic,
        cuboid(0.5, 0.5, 0.5),
    );
    let mut zone = cuboid(0.2, 1.0, 1.0);
    zone.sensor = true;
    spawn(&mut engine, Vec3::new(8.0, 1.0, 0.0), BodyKind::Fixed, zone);
    let lift = spawn(
        &mut engine,
        Vec3::new(0.0, 0.6, 0.0),
        BodyKind::Kinematic,
        cuboid(1.0, 0.5, 0.8),
    );
    if busy {
        let ball = Collider3d::new(ColliderShape3d::Sphere { radius: 0.1 });
        spawn(
            &mut engine,
            Vec3::new(500.0, 9000.0, 500.0),
            BodyKind::Dynamic,
            ball,
        );
    }
    let mut out = Run {
        path: Vec::new(),
        signals: Vec::new(),
        glided: 0,
    };
    let mut cursor = 0;
    for tick in 0..TICKS {
        // La caisse a le temps de s'endormir ; la plateforme va de plus en plus vite.
        if tick > 60 {
            let k = (tick - 60) as f32;
            let mut place = engine.world.get_mut::<Transform3d>(lift).unwrap();
            place.translation.x = 0.004 * k * k;
            place.rotation.y = 2.0 * k;
        }
        engine.tick();
        let physics = engine.world.resource::<Physics3d>();
        out.glided += usize::from(physics.stats().glided);
        let seen = |e| {
            let collider = physics.collider_of(e).unwrap();
            let p = physics.rapier().colliders[collider].translation();
            [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
        };
        let ([a, b, c], [d, e, f]) = (seen(lift), seen(crate_));
        out.path.push([a, b, c, d, e, f]);
        let queue = engine.world.resource::<Signals>();
        let heard = queue.since(cursor).0.cloned();
        out.signals.extend(heard.map(|s| (tick, s)));
        cursor = queue.last_seq();
    }
    out
}

#[test]
fn gliding_gives_the_same_world_as_real_steps() {
    let (quick, full) = (run(false), run(true));
    assert_eq!(full.glided, 0);
    assert!(quick.glided > 20, "{} ticks sans vrai pas", quick.glided);
    assert!(quick.glided < TICKS - 30, "la caisse est poussée");
    for (tick, (a, b)) in quick.path.iter().zip(&full.path).enumerate() {
        assert_eq!(a, b, "tick {tick}");
    }
    assert_eq!(quick.signals, full.signals);
    let zones = (quick.signals.iter())
        .filter(|(_, s)| matches!(s, Signal::Zone { .. }))
        .count();
    assert!(zones >= 2, "entrée et sortie de la zone : {zones}");
    let last = quick.path.last().unwrap();
    assert!(
        f64::from_bits(last[3]) > 25.0,
        "la caisse n'a pas été poussée"
    );
}

/// Des heures sans vrai pas : rien ne s'accumule, et les rayons voient les corps où ils sont.
#[test]
fn rays_follow_bodies_that_glide_for_long() {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    let bodies: Vec<Entity> = (0..40u64)
        .map(|i| {
            let place = Transform3d::from_xyz(i as f32 * 4.0, 1.0, 0.0);
            let body = RigidBody3d::new(BodyKind::Kinematic);
            let shape = cuboid(1.0, 1.0, 1.0);
            engine
                .world
                .spawn((EntityId(i + 1), place, body, shape))
                .id()
        })
        .collect();
    engine.run_ticks(2);
    for k in 1..=2000 {
        for (i, body) in bodies.iter().enumerate() {
            let turn = k as f32 * 0.01 + i as f32;
            let mut place = engine.world.get_mut::<Transform3d>(*body).unwrap();
            place.translation = Vec3::new(i as f32 * 4.0, 1.0 + turn.sin(), 30.0 * turn.cos());
        }
        engine.tick();
        // Le premier déplacement est un saut : il lui faut un vrai pas.
        let physics = engine.world.resource::<Physics3d>();
        assert!(k < 3 || physics.stats().glided, "tick {k}");
    }
    let physics = engine.world.resource::<Physics3d>();
    for body in &bodies {
        let at = engine.world.get::<Transform3d>(*body).unwrap().translation;
        let filter = QueryFilter3d::default();
        let down = RayQuery3d {
            origin: at + Vec3::Y * 20.0,
            dir: Vec3::NEG_Y,
            max_distance: 40.0,
        };
        let hit = physics.cast_ray(&down, &filter).unwrap();
        assert_eq!(hit.entity, *body);
        assert!((hit.point.y - at.y - 1.0).abs() < 1e-3);
    }
}
