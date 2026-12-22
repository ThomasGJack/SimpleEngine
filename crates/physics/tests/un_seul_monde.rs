//! Phase 114 : décor fixe, couches, requêtes et corps cinématiques du monde commun.

#![allow(clippy::unwrap_used)]

use bevy_ecs::{entity::Entity, world::Mut};
use glam::{Quat, Vec3};
use se_core::Engine;
use se_ecs::Transform3d;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, CollisionMask, Physics3d,
    Physics3dConfig, QueryFilter3d, RayQuery3d, RigidBody3d, StaticCollider3d, StaticShape3d,
    install_physics3d,
};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    install_physics3d(&mut e, Physics3dConfig::default()).unwrap();
    e
}

/// Pente de 10 % vers +X, 21 × 21 points sur 20 m, avec un trou au coin (−X, −Z).
fn hill(engine: &mut Engine) -> Entity {
    let owner = engine.world.spawn(Transform3d::IDENTITY).id();
    let n = 21;
    let mut heights = Vec::new();
    for _ in 0..n {
        for i in 0..n {
            heights.push(i as f32 * 0.1);
        }
    }
    let mut holes = vec![false; (n - 1) * (n - 1)];
    holes[0] = true;
    engine
        .world
        .resource_mut::<Physics3d>()
        .insert_static(
            owner,
            0,
            &StaticCollider3d::new(
                StaticShape3d::Heightfield {
                    heights,
                    columns: n,
                    rows: n,
                    size: [20.0, 20.0],
                    holes,
                },
                Vec3::ZERO,
                CollisionLayer::Terrain,
            ),
        )
        .unwrap();
    owner
}

fn cube(at: Vec3, half: f32) -> (Transform3d, RigidBody3d, Collider3d) {
    (
        Transform3d::from_xyz(at.x, at.y, at.z),
        RigidBody3d::new(BodyKind::Dynamic),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::splat(half),
        }),
    )
}

#[test]
fn heightfield_axes_holes_and_owner() {
    let mut e = engine();
    let owner = hill(&mut e);
    e.world.resource_mut::<Physics3d>().refresh_queries();
    let p = e.world.resource::<Physics3d>();
    let at = |x: f32, z: f32| p.ground_below(Vec3::new(x, 50.0, z), 100.0, &QueryFilter3d::fixed());
    for (x, z) in [(0.0, 0.0), (5.3, -7.1), (-4.2, 8.8)] {
        let hit = at(x, z).unwrap();
        assert!((hit.point.y - (x + 10.0) * 0.1).abs() < 1e-3, "{hit:?}");
        assert_eq!((hit.entity, hit.layer), (owner, CollisionLayer::Terrain));
    }
    assert!(at(-9.5, -9.5).is_none(), "trou");
    assert!(at(-9.5, 9.5).is_some());
    // L'entité disparaît : son décor aussi.
    e.world.despawn(owner);
    e.run_ticks(1);
    assert_eq!(e.world.resource::<Physics3d>().static_count(), 0);
}

#[test]
fn invalid_static_is_refused_and_keeps_the_old_one() {
    let mut e = engine();
    let owner = hill(&mut e);
    let bad = StaticCollider3d::new(
        StaticShape3d::Heightfield {
            heights: vec![0.0; 5],
            columns: 3,
            rows: 3,
            size: [1.0, 1.0],
            holes: Vec::new(),
        },
        Vec3::ZERO,
        CollisionLayer::Terrain,
    );
    let mut p = e.world.resource_mut::<Physics3d>();
    let err = p.insert_static(owner, 0, &bad).unwrap_err().to_string();
    assert!(err.contains("3 × 3 points avec 5 hauteurs"), "{err}");
    assert!(p.has_static(owner, 0));
}

#[test]
fn layers_decide_who_touches_whom() {
    let mut e = engine();
    let owner = e.world.spawn_empty().id();
    e.world
        .resource_mut::<Physics3d>()
        .insert_static(
            owner,
            0,
            &StaticCollider3d::new(
                StaticShape3d::Box {
                    half_extents: Vec3::new(20.0, 0.5, 20.0),
                },
                Vec3::new(0.0, -0.5, 0.0),
                CollisionLayer::Building,
            ),
        )
        .unwrap();
    let solid = e.world.spawn(cube(Vec3::new(0.0, 2.0, 0.0), 0.5)).id();
    let mut ghost = cube(Vec3::new(5.0, 2.0, 0.0), 0.5);
    ghost.2.collides_with = CollisionMask::ALL.without(CollisionLayer::Building);
    let ghost = e.world.spawn(ghost).id();
    e.run_ticks(60);
    let y = |id| e.world.get::<Transform3d>(id).unwrap().translation.y;
    assert!((y(solid) - 0.5).abs() < 0.02, "{}", y(solid));
    assert!(y(ghost) < -10.0, "{}", y(ghost));
}

#[test]
fn sweep_overlap_and_push_out() {
    let mut e = engine();
    let wall = e
        .world
        .spawn((
            Transform3d::from_xyz(3.0, 1.0, 0.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(0.1, 1.0, 5.0),
            }),
        ))
        .id();
    e.run_ticks(1);
    let p = e.world.resource::<Physics3d>();
    let ball = ColliderShape3d::Sphere { radius: 0.5 };
    let all = QueryFilter3d::default();
    let from = Vec3::new(0.0, 1.0, 0.0);
    let hit = p
        .sweep(&ball, from, Quat::IDENTITY, Vec3::X * 10.0, &all)
        .unwrap();
    assert_eq!(hit.entity, wall);
    assert!((hit.fraction - 0.24).abs() < 1e-3, "{hit:?}");
    assert!((hit.normal - Vec3::NEG_X).length() < 1e-3, "{hit:?}");
    // Au contact, s'éloigner est libre.
    let touching = Vec3::new(2.4, 1.0, 0.0);
    assert!(
        p.sweep(&ball, touching, Quat::IDENTITY, Vec3::NEG_X, &all)
            .is_none()
    );
    let inside = Vec3::new(2.6, 1.0, 0.3);
    assert_eq!(p.overlap(&ball, inside, Quat::IDENTITY, &all), vec![wall]);
    let out = p.push_out(&ball, inside, Quat::IDENTITY, 0.7, &all);
    assert!((out - Vec3::new(2.4, 1.0, 0.3)).length() < 2e-3, "{out}");
    assert!(
        p.overlap(&ball, inside, Quat::IDENTITY, &all.excluding(wall))
            .is_empty()
    );
}

#[test]
fn fast_kinematic_pushes_at_its_own_speed_and_feels_the_crate() {
    let mut e = engine();
    hill(&mut e);
    // Sol plat sous la scène, loin de la colline.
    e.world.spawn((
        Transform3d::from_xyz(100.0, -0.5, 0.0),
        Collider3d {
            friction: 0.0,
            ..Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(60.0, 0.5, 5.0),
            })
        },
    ));
    let mut crate_ = cube(Vec3::new(100.0, 0.5, 0.0), 0.5);
    crate_.2.friction = 0.0;
    crate_.2.density = 100.0;
    let crate_ = e.world.spawn(crate_).id();
    let car = e
        .world
        .spawn((
            Transform3d::from_xyz(95.0, 0.6, 0.0),
            RigidBody3d::new(BodyKind::Kinematic),
            Collider3d {
                friction: 0.0,
                ..Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::new(2.0, 0.5, 1.0),
                })
            }
            .in_layer(CollisionLayer::Vehicle),
        ))
        .id();
    let mut impulse = Vec3::ZERO;
    for _ in 0..20 {
        // 10 m/s.
        e.world.get_mut::<Transform3d>(car).unwrap().translation.x += 0.5;
        e.run_ticks(1);
        impulse += e
            .world
            .resource_mut::<Physics3d>()
            .take_reaction(car)
            .pushed;
    }
    let body = *e.world.get::<RigidBody3d>(crate_).unwrap();
    assert!(
        (body.velocity.x - 10.0).abs() < 0.3,
        "la caisse part à la vitesse du pousseur : {body:?}"
    );
    // Quantité de mouvement cédée : 100 kg × 10 m/s.
    let expected = -100.0 * body.velocity.x;
    assert!(
        (impulse.x - expected).abs() < 0.03 * expected.abs(),
        "{impulse} pour {expected}"
    );
}

#[test]
fn ray_filters() {
    let mut e = engine();
    let mut near = cube(Vec3::new(0.0, 0.0, -3.0), 0.5);
    near.1 = RigidBody3d::new(BodyKind::Kinematic);
    near.2.layer = CollisionLayer::Character;
    let near = e.world.spawn(near).id();
    let mut far = cube(Vec3::new(0.0, 0.0, -8.0), 0.5);
    far.1 = RigidBody3d::new(BodyKind::Fixed);
    let far = e.world.spawn(far).id();
    e.run_ticks(1);
    let p = e.world.resource::<Physics3d>();
    let ray = RayQuery3d {
        origin: Vec3::ZERO,
        dir: Vec3::NEG_Z,
        max_distance: 50.0,
    };
    let hit = |f: QueryFilter3d| p.cast_ray(&ray, &f).map(|h| h.entity);
    assert_eq!(hit(QueryFilter3d::default()), Some(near));
    assert_eq!(hit(QueryFilter3d::default().excluding(near)), Some(far));
    assert_eq!(hit(QueryFilter3d::solid_ground()), Some(far));
    assert_eq!(hit(QueryFilter3d::fixed()), Some(far));
    assert_eq!(
        hit(QueryFilter3d::default().layers(CollisionMask::of(&[CollisionLayer::Terrain]))),
        None
    );
}

/// Une position démesurée tapée dans l'inspecteur arrêtait la physique de tout le jeu.
#[test]
fn objects_absurdly_far_away_never_stop_the_others() {
    let mut silent = Vec::new();
    for far in [1.0e6_f32, 1.0e9, 9.0e11, 2.0e12, 1.0e18, 1.0e30, 3.0e38] {
        let mut e = engine();
        for i in 0..12 {
            let turn = i as f32 * 17.0;
            let (mut at, body, shape) = cube(Vec3::new(i as f32 * 0.3, far, 0.0), 0.5);
            at.rotation = Vec3::new(turn, turn * 2.0, turn * 3.0);
            e.world.spawn((at, body, shape));
        }
        let near = e.world.spawn(cube(Vec3::new(0.0, 10.0, 0.0), 0.5)).id();
        e.run_ticks(60);
        assert_eq!(e.faults().total(), 0, "à {far:e} m");
        let y = e.world.get::<Transform3d>(near).unwrap().translation.y;
        assert!(y < 0.0, "à {far:e} m, l'objet proche ne tombe plus : {y}");
        let told = e.world.resource::<Physics3d>().warnings().len();
        if (told > 0) != (far > 1.0e12) {
            silent.push(far);
        }
    }
    assert!(
        silent.is_empty(),
        "message attendu ou de trop à {silent:?} m"
    );
}

/// Une échelle démesurée non plus : l'objet est mis de côté avec un message.
#[test]
fn objects_absurdly_large_never_stop_the_others() {
    let mut silent = Vec::new();
    for size in [1.0e-30_f32, 1.0e-6, 1.0e5, 1.0e7, 1.0e30, 3.0e38] {
        for axis in [Vec3::X, Vec3::Y, Vec3::ONE] {
            let mut e = engine();
            e.world.spawn((
                Transform3d::from_xyz(0.0, 0.0, 0.0),
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::new(50.0, 0.5, 50.0),
                }),
            ));
            for i in 0..4 {
                let (mut at, body, shape) = cube(Vec3::new(i as f32 * 0.4, 1.0, 0.0), 0.5);
                at.scale = Vec3::ONE + axis * (size - 1.0);
                at.scale = at.scale.max(Vec3::splat(size.min(1.0)));
                e.world.spawn((at, body, shape));
            }
            let near = e.world.spawn(cube(Vec3::new(20.0, 9.0, 20.0), 0.5)).id();
            e.run_ticks(10);
            assert_eq!(e.faults().total(), 0, "échelle {size:e} {axis}");
            let y = e.world.get::<Transform3d>(near).unwrap().translation.y;
            assert!(y < 9.0, "échelle {size:e} : l'objet proche ne tombe plus");
            let told = !e.world.resource::<Physics3d>().warnings().is_empty();
            if told != (size > 1.0e6) {
                silent.push((size, axis));
            }
        }
    }
    assert!(silent.is_empty(), "message attendu ou de trop : {silent:?}");
}

/// Une recopie de la scène entre deux pas (casse, monde miroir) ne doit pas avaler les réveils :
/// l'objet restait suspendu en l'air, et la physique s'arrêtait dans une version de débogage.
#[test]
fn a_sleeping_body_moved_before_a_refresh_still_falls() {
    let mut e = engine();
    let ground = e
        .world
        .spawn((
            Transform3d::from_xyz(0.0, -0.5, 0.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(20.0, 0.5, 20.0),
            }),
        ))
        .id();
    let moved = e.world.spawn(cube(Vec3::new(0.0, 0.5, 0.0), 0.5)).id();
    let above = e.world.spawn(cube(Vec3::new(0.0, 1.5, 0.0), 0.5)).id();
    let left = e.world.spawn(cube(Vec3::new(5.0, 0.5, 0.0), 0.5)).id();
    e.run_ticks(80);
    let height = |e: &Engine, id| e.world.get::<Transform3d>(id).unwrap().translation.y;
    let refresh = |e: &mut Engine| {
        e.world
            .resource_scope(|world, mut p: Mut<Physics3d>| p.mirror(world));
    };
    assert_eq!(
        e.world.resource::<Physics3d>().active_body_count(),
        0,
        "tout dort"
    );

    // La caisse du bas part en hauteur : elle retombe, et celle du dessus aussi.
    e.world.get_mut::<Transform3d>(moved).unwrap().translation = Vec3::new(3.0, 4.0, 0.0);
    refresh(&mut e);
    e.run_ticks(60);
    assert!(
        (height(&e, moved) - 0.5).abs() < 0.02,
        "{}",
        height(&e, moved)
    );
    assert!(
        (height(&e, above) - 0.5).abs() < 0.02,
        "{}",
        height(&e, above)
    );

    // Le sol disparaît sous des caisses endormies.
    e.run_ticks(60);
    e.world.despawn(ground);
    refresh(&mut e);
    e.run_ticks(20);
    for id in [moved, above, left] {
        assert!(height(&e, id) < -1.0, "{}", height(&e, id));
    }
}
