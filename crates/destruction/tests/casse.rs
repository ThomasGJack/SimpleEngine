//! Casse en jeu : chocs, charges, morceaux, budget, flottaison, annulation.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_command::{EntityId, Signal, Signals};
use se_core::Engine;
use se_destruction::{
    Anchors, Breakable, DestructionSettings, Rubble, RubbleShards, Ruins,
    install_physics_with_destruction, weaken,
};
use se_ecs::entity::Entity;
use se_ecs::{RealMaterial, Transform3d, Water};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, KinematicMass, Physics3d,
    Physics3dConfig, RigidBody3d,
};
use serde_json::json;

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_liquid::install_liquids(&mut e);
    install_physics_with_destruction(&mut e, Physics3dConfig::default());
    e.world.insert_resource(Signals::default());
    e.world.spawn((
        EntityId(1),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(cuboid(50.0, 0.5, 50.0)),
    ));
    e
}

fn cuboid(x: f32, y: f32, z: f32) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: Vec3::new(x, y, z),
    }
}

fn matter(name: &str) -> RealMaterial {
    RealMaterial {
        material: name.into(),
        finish: "raw".into(),
        wet: false,
    }
}

fn dense(shape: ColliderShape3d, density: f32) -> Collider3d {
    Collider3d {
        density,
        ..Collider3d::new(shape)
    }
}

fn wall(e: &mut Engine, half: Vec3, name: &str, breakable: Breakable) -> Entity {
    e.world
        .spawn((
            EntityId(2),
            Transform3d::from_xyz(0.0, half.y, 0.0),
            dense(cuboid(half.x, half.y, half.z), 1800.0),
            matter(name),
            breakable,
        ))
        .id()
}

fn ball(e: &mut Engine, at: Vec3, velocity: Vec3, radius: f32, density: f32) -> Entity {
    e.world
        .spawn((
            EntityId(3),
            Transform3d::from_xyz(at.x, at.y, at.z),
            RigidBody3d {
                velocity,
                ..RigidBody3d::new(BodyKind::Dynamic)
            },
            dense(ColliderShape3d::Sphere { radius }, density),
            matter("steel"),
        ))
        .id()
}

fn momentum(e: &Engine, wall: Entity, ball: Entity, mass: f32) -> Vec3 {
    let ruins = e.world.resource::<Ruins>();
    let pattern = ruins.pattern(wall).unwrap();
    let density = e.world.get::<Rubble>(wall).unwrap().density;
    let shards: Vec3 = e
        .world
        .get::<RubbleShards>(wall)
        .unwrap()
        .loose
        .iter()
        .map(|s| s.velocity * density * pattern.shards[usize::from(s.shard)].volume)
        .sum();
    shards + e.world.get::<RigidBody3d>(ball).unwrap().velocity * mass
}

#[test]
fn a_heavy_ball_breaks_a_brick_wall_and_goes_through() {
    let mut e = engine();
    let w = wall(
        &mut e,
        Vec3::new(2.0, 1.25, 0.1),
        "brick",
        Breakable {
            pieces: Some(200),
            joint: Some(0.4),
            ..Breakable::default()
        },
    );
    // Boule de démolition de 260 kg à 10 m/s, sans pesanteur pour lire l'élan.
    e.world.resource_mut::<Physics3dConfig>().gravity = Vec3::ZERO;
    let b = ball(
        &mut e,
        Vec3::new(0.3, 1.3, 2.0),
        Vec3::NEG_Z * 10.0,
        0.2,
        7850.0,
    );
    e.run_ticks(5);
    let history: Vec<_> = e.world.resource::<Ruins>().history().cloned().collect();
    assert!(!history.is_empty(), "le mur tient encore");
    assert_eq!(history[0].cause, "impact");
    assert_eq!(history[0].by, Some(EntityId(3)));
    assert_eq!(history[0].pieces, 200);
    assert!((history[0].speed - 10.0).abs() < 0.01, "{:?}", history[0]);
    let mass = 7850.0 * 4.0 / 3.0 * std::f32::consts::PI * 0.008;
    let before = 10.0 * mass;
    let after = -momentum(&e, w, b, mass).z;
    // Le mur scellé au sol en prend une part, et les morceaux qui se
    // dégagent des bords restés en place en rendent au plus 2 %.
    assert!(
        after <= before * 1.02 && after > 0.6 * before,
        "{after} sur {before}"
    );
    e.run_ticks(20);
    let z = e.world.get::<Transform3d>(b).unwrap().translation.z;
    assert!(z < -2.0, "la boule n'est pas passée : z = {z}");
    let mut found = false;
    for s in e.world.resource::<Signals>().since(0).0 {
        found |= matches!(
            s,
            Signal::Break {
                entity: EntityId(2),
                pieces: 200,
                ..
            }
        );
    }
    assert!(found);
}

#[test]
fn a_slow_ball_bounces_off_the_same_wall() {
    let mut e = engine();
    let w = wall(
        &mut e,
        Vec3::new(2.0, 1.25, 0.1),
        "concrete",
        Breakable::default(),
    );
    ball(
        &mut e,
        Vec3::new(0.3, 1.3, 1.0),
        Vec3::NEG_Z * 1.0,
        0.05,
        7850.0,
    );
    e.run_ticks(60);
    assert!(e.world.get::<Breakable>(w).is_some());
    assert!(e.world.get::<Collider3d>(w).is_some());
}

#[test]
fn a_pane_breaks_and_its_shards_settle_without_trembling() {
    let mut e = engine();
    let w = wall(
        &mut e,
        Vec3::new(0.6, 0.6, 0.002),
        "glass",
        Breakable {
            anchors: Anchors::Edges,
            ..Breakable::default()
        },
    );
    ball(
        &mut e,
        Vec3::new(0.0, 0.7, 0.5),
        Vec3::NEG_Z * 8.0,
        0.03,
        7850.0,
    );
    e.run_ticks(200);
    let shards = e.world.get::<RubbleShards>(w).unwrap().clone();
    assert!(shards.loose.len() > 5, "{}", shards.loose.len());
    for s in &shards.loose {
        assert!(s.position.y > -0.05, "éclat passé à travers le sol : {s:?}");
        assert!(s.resting, "encore en mouvement après 10 s : {s:?}");
    }
    e.run_ticks(20);
    assert_eq!(&shards, e.world.get::<RubbleShards>(w).unwrap());
    // La bille roule peut-être encore ; les éclats posés, eux, ne coûtent plus rien.
    let physics = e.world.resource::<Physics3d>();
    let awake = physics.rapier().islands.active_bodies().count();
    assert!(awake <= 1, "{awake} corps encore calculés");
}

#[test]
fn a_vase_dropped_from_a_table_breaks_and_a_low_drop_does_not() {
    for (height, breaks) in [(0.02, false), (1.5, true)] {
        let mut e = engine();
        let vase = e
            .world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(0.0, height + 0.15, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                dense(ColliderShape3d::Sphere { radius: 0.15 }, 600.0),
                matter("porcelain"),
                Breakable {
                    shell: Some(0.006),
                    ..Breakable::default()
                },
            ))
            .id();
        e.run_ticks(40);
        assert_eq!(e.world.get::<Rubble>(vase).is_some(), breaks, "{height} m");
    }
}

#[test]
fn a_weakened_floor_gives_way_under_its_load() {
    let mut e = engine();
    let slab = e
        .world
        .spawn((
            EntityId(2),
            Transform3d::from_xyz(0.0, 3.0, 0.0),
            dense(cuboid(1.5, 0.08, 1.5), 2400.0),
            matter("concrete"),
            Breakable {
                anchors: Anchors::Edges,
                ..Breakable::default()
            },
        ))
        .id();
    // 500 kg posés au milieu.
    ball(
        &mut e,
        Vec3::new(0.0, 3.08 + 0.25, 0.0),
        Vec3::ZERO,
        0.25,
        7850.0,
    );
    e.run_ticks(60);
    assert!(
        e.world.get::<Breakable>(slab).is_some(),
        "{:?}",
        e.world.resource::<Ruins>().history().next()
    );
    // Chauffée, elle perd peu à peu sa résistance.
    let mut left = 1.0;
    while e.world.get::<Breakable>(slab).is_some() && left > 0.0 {
        left -= 0.05;
        assert!(weaken(&mut e.world, slab, left));
        e.run_ticks(5);
    }
    let report = e
        .world
        .resource::<Ruins>()
        .history()
        .next()
        .cloned()
        .unwrap();
    assert_eq!(report.cause, "load");
    assert!((0.05..0.95).contains(&left), "a cédé à {left}");
    e.run_ticks(40);
    let load = EntityId(3).entity(&mut e);
    let y = e.world.get::<Transform3d>(load).unwrap().translation.y;
    assert!(y < 1.0, "la charge est restée en l'air : {y}");
}

trait Find {
    fn entity(self, e: &mut Engine) -> Entity;
}

impl Find for EntityId {
    fn entity(self, e: &mut Engine) -> Entity {
        let mut q = e.world.query::<(Entity, &EntityId)>();
        q.iter(&e.world).find(|(_, i)| **i == self).unwrap().0
    }
}

#[test]
fn debris_never_exceed_the_budget() {
    let mut e = engine();
    e.world.spawn(DestructionSettings {
        max_debris: 50,
        ..DestructionSettings::default()
    });
    let w = wall(
        &mut e,
        Vec3::new(2.0, 1.25, 0.1),
        "brick",
        Breakable {
            pieces: Some(200),
            anchors: Anchors::None,
            strength: 0.0,
            ..Breakable::default()
        },
    );
    for _ in 0..40 {
        e.run_ticks(1);
        assert!(e.world.resource::<Ruins>().stats().loose <= 50);
    }
    let s = e.world.get::<RubbleShards>(w).unwrap();
    assert_eq!((s.loose.len(), s.gone.len()), (50, 150));
}

#[test]
fn wooden_pieces_float_and_stone_pieces_sink() {
    for (name, density, floats) in [("wood", 500.0, true), ("granite", 2650.0, false)] {
        let mut e = engine();
        e.world.spawn((
            Transform3d::from_xyz(0.0, 3.0, 0.0),
            serde_json::from_str::<Water>(r#"{"size": [40.0, 40.0], "depth": 3.0}"#).unwrap(),
        ));
        let w = e
            .world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(0.0, 3.2, 0.0),
                dense(cuboid(0.4, 0.4, 0.4), density),
                RigidBody3d::new(BodyKind::Dynamic),
                matter(name),
                Breakable {
                    strength: 0.2,
                    pieces: Some(20),
                    ..Breakable::default()
                },
            ))
            .id();
        e.run_ticks(2);
        let hit = se_destruction::Impact {
            point: Vec3::new(0.0, 3.6, 0.0),
            direction: Vec3::NEG_Y,
            speed: 60.0,
            mass: 100.0,
            radius: 0.15,
            young: 2e11,
        };
        e.world.resource_mut::<Ruins>().strike(w, None, hit);
        e.run_ticks(300);
        let s = e.world.get::<RubbleShards>(w).unwrap();
        assert_eq!(s.loose.len(), 20, "{name}");
        let mean = s.loose.iter().map(|s| s.position.y).sum::<f32>() / 20.0;
        assert_eq!(mean > 2.8, floats, "{name} : {mean}");
    }
}

#[test]
fn undoing_a_break_puts_the_wall_back() {
    let mut e = engine();
    let w = wall(
        &mut e,
        Vec3::new(1.0, 1.0, 0.1),
        "brick",
        Breakable {
            pieces: Some(40),
            anchors: Anchors::None,
            ..Breakable::default()
        },
    );
    let collider = e.world.get::<Collider3d>(w).unwrap().clone();
    let breakable = e.world.get::<Breakable>(w).unwrap().clone();
    ball(
        &mut e,
        Vec3::new(0.0, 1.0, 0.6),
        Vec3::NEG_Z * 20.0,
        0.2,
        7850.0,
    );
    e.run_ticks(20);
    assert_eq!(e.world.resource::<Ruins>().stats().loose, 40);
    e.world.entity_mut(w).remove::<(Rubble, RubbleShards)>();
    e.world.entity_mut(w).insert((collider, breakable));
    e.run_ticks(2);
    assert_eq!(e.world.resource::<Ruins>().stats().loose, 0);
    let bodies = e.world.resource::<se_physics::Physics3d>().body_count();
    assert_eq!(bodies, 1, "il ne reste que la boule");
}

#[test]
fn the_same_break_gives_the_same_shards_twice() {
    let run = || {
        let mut e = engine();
        let w = wall(
            &mut e,
            Vec3::new(2.0, 1.25, 0.1),
            "brick",
            Breakable {
                pieces: Some(120),
                joint: Some(0.4),
                ..Breakable::default()
            },
        );
        ball(
            &mut e,
            Vec3::new(0.3, 1.3, 2.0),
            Vec3::NEG_Z * 12.0,
            0.2,
            7850.0,
        );
        e.run_ticks(60);
        e.world.get::<RubbleShards>(w).unwrap().clone()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_shot_gives_its_momentum_to_the_shards_and_makes_a_hole() {
    let mut e = engine();
    e.world.resource_mut::<Physics3dConfig>().gravity = Vec3::ZERO;
    let w = wall(
        &mut e,
        Vec3::new(0.6, 0.6, 0.003),
        "glass",
        Breakable {
            anchors: Anchors::Edges,
            ..Breakable::default()
        },
    );
    e.run_ticks(1);
    let (mass, speed) = (0.5, 20.0);
    e.world.resource_mut::<Ruins>().strike(
        w,
        None,
        se_destruction::Impact {
            point: Vec3::new(0.1, 0.7, 0.003),
            direction: Vec3::NEG_Z,
            speed,
            mass,
            radius: 0.04,
            young: 2.1e11,
        },
    );
    e.run_ticks(1);
    let ruins = e.world.resource::<Ruins>();
    let pattern = ruins.pattern(w).unwrap().clone();
    let density = e.world.get::<Rubble>(w).unwrap().density;
    let shards = e.world.get::<RubbleShards>(w).unwrap();
    let given: f32 = shards
        .loose
        .iter()
        .map(|s| -s.velocity.z * density * pattern.shards[usize::from(s.shard)].volume)
        .sum();
    // Jamais plus que l'élan du projectile, et des éclats partis presque à sa vitesse.
    assert!(given > 0.0 && given < mass * speed, "{given}");
    let fastest = shards
        .loose
        .iter()
        .map(|s| -s.velocity.z)
        .fold(0.0, f32::max);
    assert!(fastest > 0.5 * speed && fastest <= speed, "{fastest}");
    e.run_ticks(10);
    let shards = e.world.get::<RubbleShards>(w).unwrap();
    assert!(shards.loose.iter().any(|s| s.position.z < -3.0));
}

#[test]
fn a_bullet_pierces_a_pane_but_not_a_brick_wall() {
    for (name, thick, breaks) in [("glass", 0.004, true), ("brick", 0.2, false)] {
        let mut e = engine();
        let half = Vec3::new(0.6, 0.6, thick / 2.0);
        let w = wall(&mut e, half, name, Breakable::default());
        e.run_ticks(1);
        let mut bullets = e.world.resource_mut::<se_physics::BulletImpacts>();
        bullets.0.push(se_physics::BulletImpact {
            entity: w,
            shooter: w,
            point: Vec3::new(0.1, 0.7, thick / 2.0),
            direction: Vec3::NEG_Z,
            mass: 0.008,
            speed: 375.0,
            radius: 0.0045,
        });
        e.run_ticks(2);
        assert_eq!(e.world.get::<Rubble>(w).is_some(), breaks, "{name}");
        assert!(e.world.resource::<se_physics::BulletImpacts>().0.is_empty());
    }
}

#[test]
fn every_solid_shape_breaks_into_its_own_volume() {
    let part = |x: f32| json!({ "shape": { "box": { "half_extents": [0.05, 0.4, 0.05] } }, "offset": [x, 0.4, 0] });
    for shape in [
        json!({ "cylinder": { "half_height": 0.4, "radius": 0.2 } }),
        json!({ "convex": { "points": [[-0.15, 0, -0.15], [0.15, 0, -0.15], [0.15, 0, 0.15], [-0.15, 0, 0.15], [0, 0.6, 0]] } }),
        json!({ "compound": { "parts": [part(-0.3), part(0.3)] } }),
    ] {
        let shape: ColliderShape3d = serde_json::from_value(shape).unwrap();
        let mut e = engine();
        let w = e
            .world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(0.0, -shape.bounds().0.y, 0.0),
                dense(shape.clone(), 2000.0),
                matter("brick"),
                Breakable {
                    pieces: Some(30),
                    ..Breakable::default()
                },
            ))
            .id();
        e.run_ticks(1);
        e.world.resource_mut::<Ruins>().strike(
            w,
            None,
            se_destruction::Impact {
                point: Vec3::new(0.3, 0.3, 0.0),
                direction: Vec3::NEG_X,
                speed: 30.0,
                mass: 20.0,
                radius: 0.1,
                young: 2.1e11,
            },
        );
        e.run_ticks(3);
        let state = se_destruction::describe_state(&mut e.world, None);
        assert!(e.world.get::<Rubble>(w).is_some(), "{shape:?} : {state}");
        let pattern = e.world.resource::<Ruins>().pattern(w).unwrap().clone();
        let volume: f32 = pattern.shards.iter().map(|s| s.volume).sum();
        // Un cylindre à 24 pans perd 1,2 % de volume.
        assert!(
            (volume / shape.volume() - 1.0).abs() < 0.015,
            "{shape:?} : {volume}"
        );
        assert!(pattern.shards.len() >= 28);
        e.run_ticks(100);
        for s in &e.world.get::<RubbleShards>(w).unwrap().loose {
            assert!(s.position.y > -0.05 && s.position.length() < 60.0, "{s:?}");
        }
    }
}

/// Une voiture à 20 m/s, un piéton devant son capot, et deux murets l'un derrière l'autre.
#[test]
fn a_person_before_a_car_hides_nothing_and_two_walls_break_at_once() {
    let mut e = engine();
    let first = wall(
        &mut e,
        Vec3::new(2.0, 0.6, 0.05),
        "brick",
        Breakable::default(),
    );
    let second = wall(
        &mut e,
        Vec3::new(2.0, 0.6, 0.05),
        "brick",
        Breakable::default(),
    );
    e.world.entity_mut(second).insert(EntityId(5));
    e.world
        .get_mut::<Transform3d>(second)
        .unwrap()
        .translation
        .z = -0.4;
    let kinematic = |half: Vec3, layer| {
        (
            RigidBody3d::new(BodyKind::Kinematic),
            Collider3d::new(cuboid(half.x, half.y, half.z)).in_layer(layer),
        )
    };
    let car = e
        .world
        .spawn((
            EntityId(3),
            Transform3d::from_xyz(0.0, 0.8, 10.3),
            kinematic(Vec3::new(0.9, 0.5, 2.3), CollisionLayer::Vehicle),
            KinematicMass(1400.0),
        ))
        .id();
    let person = e
        .world
        .spawn((
            EntityId(4),
            Transform3d::from_xyz(0.0, 0.9, 7.9),
            kinematic(Vec3::new(0.2, 0.8, 0.2), CollisionLayer::Character),
        ))
        .id();
    e.run_ticks(1);
    let mut broke = [None; 2];
    let mut given = Vec3::ZERO;
    for tick in 0..8 {
        for moved in [car, person] {
            e.world.get_mut::<Transform3d>(moved).unwrap().translation.z -= 1.0;
        }
        e.run_ticks(1);
        let mut physics = e.world.resource_mut::<Physics3d>();
        given += physics.take_reaction(car).broken;
        for (wall, at) in [first, second].into_iter().zip(&mut broke) {
            if e.world.get::<Rubble>(wall).is_some() {
                at.get_or_insert(tick);
            }
        }
    }
    assert!(broke[0].is_some(), "le mur derrière le piéton tient");
    assert_eq!(broke[0], broke[1], "le second mur attend un tick de plus");
    // La brique casse sans presque rien prendre : le reste vient des morceaux à pousser.
    assert!(given.z > 0.0 && given.z < 0.1 * 1400.0 * 20.0, "{given}");
}
