//! Phase 116 : chaque articulation comparée à sa formule, en 3D puis en 2D.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use se_command::{EntityId, Signal, Signals};
use se_core::Engine;
use se_ecs::{Transform, Transform3d};
use se_physics::{
    BodyKind, Collider, Collider3d, ColliderShape3d, Joint2d, Joint3d, JointKind, JointMotor,
    JointState, Joints2d, Joints3d, Physics, Physics3d, Physics3dConfig, PhysicsConfig, RigidBody,
    RigidBody3d, install_physics, install_physics3d,
};

const G: f32 = 9.81;

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    install_physics(&mut engine, PhysicsConfig::default()).unwrap();
    engine.world.insert_resource(Signals::default());
    engine
}

/// Boîte dont la masse vaut `mass` kg.
fn block(half: Vec3, mass: f32) -> Collider3d {
    Collider3d {
        density: mass / (8.0 * half.x * half.y * half.z),
        ..Collider3d::new(ColliderShape3d::Box { half_extents: half })
    }
}

fn body(engine: &mut Engine, id: u64, at: Vec3, kind: BodyKind, c: Collider3d) -> Entity {
    engine
        .world
        .spawn((
            EntityId(id),
            Transform3d::from_xyz(at.x, at.y, at.z),
            RigidBody3d::new(kind),
            c,
        ))
        .id()
}

fn join(engine: &mut Engine, e: Entity, joint: Joint3d) {
    engine.world.entity_mut(e).insert(Joints3d::from(joint));
}

fn run(engine: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0).round() as u32 {
        engine.tick();
    }
}

fn state(engine: &Engine, e: Entity) -> JointState {
    engine.world.resource::<Physics3d>().joint_states(e)[0]
}

fn stored(engine: &Engine, e: Entity) -> Joint3d {
    engine.world.get::<Joints3d>(e).unwrap().links[0]
}

fn at(engine: &Engine, e: Entity) -> Vec3 {
    engine.world.get::<Transform3d>(e).unwrap().translation
}

fn speed(speed: f32) -> JointMotor {
    JointMotor {
        speed: Some(speed),
        ..JointMotor::default()
    }
}

#[test]
fn a_bar_on_a_hinge_swings_with_the_right_period() {
    let mut engine = engine();
    // Barre de 1 m accrochée par un bout, lâchée à 10° de la verticale.
    let tilt = 10f32;
    let (s, c) = tilt.to_radians().sin_cos();
    let bar = body(
        &mut engine,
        1,
        Vec3::new(0.5 * s, -0.5 * c, 0.0),
        BodyKind::Dynamic,
        block(Vec3::new(0.02, 0.5, 0.02), 2.0),
    );
    engine.world.get_mut::<Transform3d>(bar).unwrap().rotation.z = tilt;
    join(
        &mut engine,
        bar,
        Joint3d {
            anchor: Vec3::Y * 0.5,
            axis: Vec3::Z,
            ..Joint3d::new(JointKind::Hinge, None)
        },
    );
    // Période d'une barre autour de son bout : 2π √(2L / 3g), corrigée de l'amplitude.
    let (l, w) = (1.0f32, 0.04f32);
    let inertia = (l * l + w * w) / 12.0 + 0.25;
    let small = std::f32::consts::TAU * (inertia / (G * 0.5)).sqrt();
    let expected = small * (1.0 + (tilt.to_radians() / 2.0).sin().powi(2) / 4.0);
    let mut crossings = Vec::new();
    let mut last = 0.5 * s;
    for i in 0..400 {
        engine.tick();
        let x = at(&engine, bar).x;
        if last > 0.0 && x <= 0.0 {
            crossings.push((i as f32 + last / (last - x)) * 0.05);
        }
        last = x;
        assert!(state(&engine, bar).error < 0.001);
    }
    let period = (crossings.last().unwrap() - crossings[0]) / (crossings.len() - 1) as f32;
    assert!(
        (period / expected - 1.0).abs() < 0.01,
        "{period} s au lieu de {expected} s"
    );
}

#[test]
fn a_door_stops_at_its_limits_and_friction_slows_it() {
    let mut engine = engine();
    let door = body(
        &mut engine,
        1,
        Vec3::new(0.45, 1.0, 0.0),
        BodyKind::Dynamic,
        block(Vec3::new(0.45, 1.0, 0.02), 30.0),
    );
    let mut hinge = Joint3d {
        anchor: Vec3::new(-0.45, 0.0, 0.0),
        limits: Some([0.0, 110.0]),
        ..Joint3d::new(JointKind::Hinge, None)
    };
    join(&mut engine, door, hinge);
    engine
        .world
        .get_mut::<RigidBody3d>(door)
        .unwrap()
        .angular_velocity = Vec3::Y * 3.0;
    engine.world.get_mut::<RigidBody3d>(door).unwrap().velocity =
        (Vec3::Y * 3.0).cross(Vec3::X * 0.45);
    let mut widest = 0f32;
    for _ in 0..80 {
        engine.tick();
        let s = state(&engine, door);
        widest = widest.max(s.position);
        assert!(s.error < 0.003, "{s:?}");
    }
    assert!((105.0..111.0).contains(&widest), "{widest}°");
    assert!((at(&engine, door).y - 1.0).abs() < 0.002);

    // Frottement : la porte s'arrête d'elle-même, à l'angle que dit l'énergie.
    hinge = stored(&engine, door);
    hinge.friction = 20.0;
    hinge.limits = None;
    join(&mut engine, door, hinge);
    engine.tick();
    let from = state(&engine, door).position;
    engine
        .world
        .get_mut::<RigidBody3d>(door)
        .unwrap()
        .angular_velocity = Vec3::Y * -2.0;
    // Toute la porte tourne autour de ses gonds, pas de son centre.
    let hinge_to_center = at(&engine, door) - Vec3::Y;
    engine.world.get_mut::<RigidBody3d>(door).unwrap().velocity =
        (Vec3::Y * -2.0).cross(hinge_to_center);
    run(&mut engine, 3.0);
    // I = m (l² + e²) / 12 + m (l/2)², angle = I ω² / 2C.
    let inertia = 30.0 * ((0.81 + 0.0016) / 12.0 + 0.2025);
    let expected = (inertia * 4.0 / 2.0 / 20.0f32).to_degrees();
    let turned = from - state(&engine, door).position;
    assert!(
        (turned / expected - 1.0).abs() < 0.05,
        "{turned}° au lieu de {expected}°"
    );
}

#[test]
fn motors_reach_their_speed_and_their_position_and_stall() {
    let mut engine = engine();
    let arm = body(
        &mut engine,
        1,
        Vec3::ZERO,
        BodyKind::Dynamic,
        block(Vec3::new(2.0, 0.1, 0.1), 100.0),
    );
    join(
        &mut engine,
        arm,
        Joint3d {
            motor: Some(speed(30.0)),
            ..Joint3d::new(JointKind::Hinge, None)
        },
    );
    run(&mut engine, 2.0);
    assert!((state(&engine, arm).position - 60.0).abs() < 1.0);
    let mut joint = stored(&engine, arm);
    joint.motor = Some(JointMotor {
        position: Some(-45.0),
        speed: Some(60.0),
        max_force: None,
        stiffness: None,
    });
    join(&mut engine, arm, joint);
    run(&mut engine, 1.0);
    let half = state(&engine, arm).position;
    assert!((half - 0.0).abs() < 4.0, "60°/s au plus : {half}");
    run(&mut engine, 3.0);
    let there = state(&engine, arm).position;
    assert!((there + 45.0).abs() < 0.1, "{there}");

    // Un ascenseur de 100 kg : 900 N ne suffisent pas, 1100 N oui.
    for (id, force, rises) in [(2, 900.0, false), (3, 1100.0, true)] {
        let lift = body(
            &mut engine,
            id,
            Vec3::new(10.0 * id as f32, 0.0, 0.0),
            BodyKind::Dynamic,
            block(Vec3::splat(0.5), 100.0),
        );
        join(
            &mut engine,
            lift,
            Joint3d {
                limits: Some([0.0, 3.0]),
                motor: Some(JointMotor {
                    position: Some(2.0),
                    speed: None,
                    max_force: Some(force),
                    stiffness: None,
                }),
                ..Joint3d::new(JointKind::Slider, None)
            },
        );
        run(&mut engine, 6.0);
        let s = state(&engine, lift);
        assert_eq!(s.position > 1.98, rises, "{force} N : {s:?}");
        assert!((-0.005..2.01).contains(&s.position), "{s:?}");
    }
}

#[test]
fn a_spring_follows_hooke() {
    let mut engine = engine();
    let (mass, k) = (2.0f32, 200.0f32);
    let bob = body(
        &mut engine,
        1,
        Vec3::ZERO,
        BodyKind::Dynamic,
        block(Vec3::splat(0.1), mass),
    );
    join(
        &mut engine,
        bob,
        Joint3d {
            to_anchor: Some(Vec3::Y),
            stiffness: Some(k),
            damping: Some(0.0),
            ..Joint3d::new(JointKind::Spring, None)
        },
    );
    // Lâchée à la longueur au repos : oscille entre 0 et 2mg/k, période 2π √(m/k).
    let (mut lowest, mut ys) = (0f32, Vec::new());
    for _ in 0..100 {
        engine.tick();
        let y = at(&engine, bob).y;
        lowest = lowest.min(y);
        ys.push(y);
    }
    let middle = -mass * G / k;
    assert!((lowest / (2.0 * middle) - 1.0).abs() < 0.03, "{lowest}");
    let downs: Vec<f32> = ys
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] > middle && w[1] <= middle)
        .map(|(i, w)| (i as f32 + (w[0] - middle) / (w[0] - w[1])) * 0.05)
        .collect();
    let period = (downs.last().unwrap() - downs[0]) / (downs.len() - 1) as f32;
    let expected = std::f32::consts::TAU * (mass / k).sqrt();
    assert!(
        (period / expected - 1.0).abs() < 0.01,
        "{period} au lieu de {expected}"
    );
}

#[test]
fn a_rope_carries_exactly_the_weight_and_breaks_beyond() {
    let mut engine = engine();
    let hook = body(
        &mut engine,
        1,
        Vec3::Y * 5.0,
        BodyKind::Fixed,
        block(Vec3::splat(0.1), 1.0),
    );
    let load = body(
        &mut engine,
        2,
        Vec3::Y * 3.0,
        BodyKind::Dynamic,
        block(Vec3::splat(0.3), 100.0),
    );
    let rope = Joint3d {
        break_force: Some(1500.0),
        length: Some(2.0),
        ..Joint3d::new(JointKind::Rope, Some(EntityId(1)))
    };
    join(&mut engine, load, rope);
    run(&mut engine, 3.0);
    let s = state(&engine, load);
    assert!((s.force / (100.0 * G) - 1.0).abs() < 0.02, "{s:?}");
    assert!(s.error < 0.002, "{s:?}");
    // Le treuil enroule un mètre de câble ; la longueur restante se lit dans le composant.
    let mut winch = stored(&engine, load);
    winch.motor = Some(JointMotor {
        position: Some(1.0),
        speed: Some(0.5),
        max_force: None,
        stiffness: None,
    });
    join(&mut engine, load, winch);
    run(&mut engine, 4.0);
    assert!(
        (at(&engine, load).y - 4.0).abs() < 0.02,
        "{}",
        at(&engine, load)
    );
    assert!((stored(&engine, load).length.unwrap() - 1.0).abs() < 0.01);
    // Un second poids accroché dessous dépasse la résistance du câble.
    let extra = body(
        &mut engine,
        3,
        Vec3::Y * 3.0,
        BodyKind::Dynamic,
        block(Vec3::splat(0.3), 100.0),
    );
    join(
        &mut engine,
        extra,
        Joint3d::new(JointKind::Rope, Some(EntityId(2))),
    );
    run(&mut engine, 2.0);
    assert!(engine.world.get::<Joints3d>(load).unwrap().links.is_empty());
    assert!(at(&engine, load).y < 1.0);
    let signals = engine.world.resource::<Signals>();
    assert!(
        signals.since(0).0.any(|s| matches!(s,
            Signal::Message { name, from, .. }
                if name == "joint_break" && *from == Some(EntityId(2)))),
        "le script n'est pas prévenu"
    );
    assert!(engine.world.get_entity(hook).is_ok());
}

/// Rouvrir une partie au milieu d'un mouvement ne change ni l'angle zéro ni les butées.
#[test]
fn a_joint_survives_a_reload_in_motion() {
    let mut engine = engine();
    let door = body(
        &mut engine,
        1,
        Vec3::X * 0.5,
        BodyKind::Dynamic,
        block(Vec3::new(0.5, 1.0, 0.02), 20.0),
    );
    join(
        &mut engine,
        door,
        Joint3d {
            anchor: Vec3::X * -0.5,
            limits: Some([0.0, 90.0]),
            motor: Some(speed(45.0)),
            ..Joint3d::new(JointKind::Hinge, None)
        },
    );
    run(&mut engine, 1.0);
    let before = state(&engine, door).position;
    engine.world.insert_resource(Physics3d::default());
    engine.tick();
    let after = state(&engine, door).position;
    assert!((after - before - 2.25).abs() < 0.3, "{before} puis {after}");
    run(&mut engine, 3.0);
    let end = state(&engine, door).position;
    assert!((end - 90.0).abs() < 0.5, "{end}");
}

#[test]
fn a_saved_scene_keeps_its_joints_between_the_same_objects() {
    let mut engine = engine();
    // Numéros à trous, comme après des suppressions : ils changent au rechargement.
    let small = || block(Vec3::splat(0.1), 1.0);
    body(&mut engine, 40, Vec3::Y * 5.0, BodyKind::Fixed, small());
    let kept = body(&mut engine, 70, Vec3::Y * 4.0, BodyKind::Dynamic, small());
    let lost = body(&mut engine, 90, Vec3::X * 9.0, BodyKind::Dynamic, small());
    join(
        &mut engine,
        kept,
        Joint3d::new(JointKind::Rope, Some(EntityId(40))),
    );
    join(
        &mut engine,
        lost,
        Joint3d::new(JointKind::Rope, Some(EntityId(99))),
    );
    let text = se_core::scene_to_string(&mut engine.world, &engine.registry).unwrap();
    let mut again = self::engine();
    se_core::load_scene_str(&mut again.world, &again.registry, &text, "test").unwrap();
    run(&mut again, 2.0);
    let mut query = again.world.query::<(&Joints3d, &Transform3d)>();
    let found: Vec<(usize, f32)> = query
        .iter(&again.world)
        .map(|(j, t)| (j.links.len(), t.translation.y))
        .collect();
    assert!(
        found.iter().any(|(n, y)| *n == 1 && (y - 4.0).abs() < 0.01),
        "{found:?}"
    );
    assert!(found.iter().any(|(n, y)| *n == 0 && *y < -5.0), "{found:?}");
}

#[test]
fn mistakes_are_explained() {
    let mut engine = engine();
    let e = body(
        &mut engine,
        1,
        Vec3::ZERO,
        BodyKind::Dynamic,
        block(Vec3::splat(0.5), 1.0),
    );
    let mut check = |joint: Joint3d, expected: &str| {
        join(&mut engine, e, joint);
        engine.tick();
        let warnings = engine.world.resource::<Physics3d>().warnings();
        let text = warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains(expected), "« {text} » ne dit pas {expected}");
    };
    check(
        Joint3d::new(JointKind::Hinge, Some(EntityId(42))),
        "entité 42 introuvable",
    );
    check(
        Joint3d::new(JointKind::Hinge, Some(EntityId(1))),
        "elle-même",
    );
    check(Joint3d::new(JointKind::Rope, None), "to_anchor");
    check(
        Joint3d {
            limits: Some([0.0, 1.0]),
            ..Joint3d::new(JointKind::Ball, None)
        },
        "hinge et slider",
    );
    join(&mut engine, e, Joint3d::new(JointKind::Hinge, None));
    engine.tick();
    assert!(engine.world.resource::<Physics3d>().warnings().is_empty());
    let json = r#"{"links": [{"kind": "hinge", "to": 12, "limits": [0, 90]}]}"#;
    let parsed: Joints3d = serde_json::from_str(json).unwrap();
    let again: Joints3d = serde_json::from_str(&serde_json::to_string(&parsed).unwrap()).unwrap();
    assert_eq!(parsed, again);
}

/// Les mêmes articulations en 2D.
#[test]
fn the_same_joints_work_in_2d() {
    let mut engine = engine();
    let spawn = |engine: &mut Engine, id: u64, x: f32, y: f32, joint: Joint2d| {
        engine
            .world
            .spawn((
                EntityId(id),
                Transform::from_xy(x, y),
                RigidBody::dynamic(),
                Collider {
                    density: 25.0,
                    ..Collider::cuboid(0.1, 0.1)
                },
                Joints2d::from(joint),
            ))
            .id()
    };
    let bob = spawn(
        &mut engine,
        1,
        0.0,
        0.0,
        Joint2d {
            to_anchor: Some(Vec2::Y),
            stiffness: Some(100.0),
            damping: Some(5.0),
            ..Joint2d::new(JointKind::Spring, None)
        },
    );
    let hung = spawn(
        &mut engine,
        2,
        10.0,
        0.0,
        Joint2d {
            to_anchor: Some(Vec2::new(10.0, 1.0)),
            ..Joint2d::new(JointKind::Rope, None)
        },
    );
    let wheel = spawn(
        &mut engine,
        3,
        20.0,
        0.0,
        Joint2d {
            motor: Some(speed(90.0)),
            ..Joint2d::new(JointKind::Hinge, None)
        },
    );
    let lift = spawn(
        &mut engine,
        4,
        30.0,
        0.0,
        Joint2d {
            axis: Vec2::Y,
            motor: Some(JointMotor {
                position: Some(2.0),
                ..JointMotor::default()
            }),
            ..Joint2d::new(JointKind::Slider, None)
        },
    );
    run(&mut engine, 1.0);
    let states = |engine: &Engine, e| engine.world.resource::<Physics>().joint_states(e)[0];
    let turned = states(&engine, wheel).position;
    assert!((turned - 90.0).abs() < 1.0, "{turned}");
    run(&mut engine, 5.0);
    // Masse 1 kg : allongement mg/k, tension mg.
    let y = engine.world.get::<Transform>(bob).unwrap().translation.y;
    assert!((y + G / 100.0).abs() < 0.002, "{y}");
    let s = states(&engine, hung);
    assert!((s.force / G - 1.0).abs() < 0.02 && s.error < 0.002, "{s:?}");
    let y = engine.world.get::<Transform>(lift).unwrap().translation.y;
    assert!((y - 2.0).abs() < 0.01, "{y}");
    assert!(engine.world.resource::<Physics>().warnings().is_empty());
}
