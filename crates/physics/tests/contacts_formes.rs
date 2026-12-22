//! Phase 116 : formes convexes, maillages, formes composées, vrais matériaux, projectiles
//! rapides et zones.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::{EntityId, MatterLibrary, Signal, Signals};
use se_core::Engine;
use se_ecs::{RealMaterial, Transform3d};
use se_matter::Surface;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, RigidBody3d, ShapePart3d,
    install_physics3d,
};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    engine.world.insert_resource(Signals::default());
    engine
}

fn cuboid(x: f32, y: f32, z: f32) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: Vec3::new(x, y, z),
    }
}

fn spawn(
    engine: &mut Engine,
    id: u64,
    at: Vec3,
    kind: Option<BodyKind>,
    collider: Collider3d,
) -> Entity {
    let mut e = engine.world.spawn((
        EntityId(id),
        Transform3d::from_xyz(at.x, at.y, at.z),
        collider,
    ));
    if let Some(kind) = kind {
        e.insert(RigidBody3d::new(kind));
    }
    e.id()
}

fn at(engine: &Engine, e: Entity) -> Vec3 {
    engine.world.get::<Transform3d>(e).unwrap().translation
}

fn run(engine: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0).round() as u32 {
        engine.tick();
    }
}

/// Sol de 20 m en deux triangles, surface à y = 0.
fn floor() -> ColliderShape3d {
    ColliderShape3d::Mesh {
        vertices: vec![
            Vec3::new(-10.0, 0.0, -10.0),
            Vec3::new(10.0, 0.0, -10.0),
            Vec3::new(10.0, 0.0, 10.0),
            Vec3::new(-10.0, 0.0, 10.0),
        ]
        .into(),
        triangles: vec![[0, 2, 1], [0, 3, 2]].into(),
    }
}

fn corners(h: Vec3) -> ColliderShape3d {
    ColliderShape3d::Convex {
        points: (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 0 { -h.x } else { h.x },
                    if i & 2 == 0 { -h.y } else { h.y },
                    if i & 4 == 0 { -h.z } else { h.z },
                )
            })
            .collect(),
    }
}

#[test]
fn every_shape_rests_on_a_mesh_with_the_right_mass() {
    let mut engine = engine();
    spawn(&mut engine, 1, Vec3::ZERO, None, Collider3d::new(floor()));
    let table = ColliderShape3d::Compound {
        parts: vec![
            ShapePart3d {
                shape: cuboid(0.5, 0.05, 0.5),
                offset: Vec3::Y * 0.4,
                rotation: Vec3::ZERO,
            },
            ShapePart3d {
                shape: cuboid(0.4, 0.1, 0.1),
                offset: Vec3::Y * -0.05,
                rotation: Vec3::Z * 90.0,
            },
        ]
        .into(),
    };
    let pi = std::f32::consts::PI;
    let cases = [
        (corners(Vec3::new(0.3, 0.2, 0.4)), 0.2, 8.0 * 0.024),
        (
            ColliderShape3d::Cylinder {
                half_height: 0.5,
                radius: 0.3,
            },
            0.5,
            pi * 0.09,
        ),
        (table, 0.45, 0.1 + 8.0 * 0.004),
    ];
    let mut bodies = Vec::new();
    for (i, (shape, rest, volume)) in cases.into_iter().enumerate() {
        let c = Collider3d {
            density: 500.0,
            ..Collider3d::new(shape)
        };
        let e = spawn(
            &mut engine,
            10 + i as u64,
            Vec3::new(3.0 * i as f32 - 3.0, rest + 0.3, 1.0),
            Some(BodyKind::Dynamic),
            c,
        );
        bodies.push((e, rest, volume * 500.0));
    }
    run(&mut engine, 4.0);
    let physics = engine.world.resource::<Physics3d>();
    assert!(physics.warnings().is_empty(), "{:?}", physics.warnings());
    for (e, rest, mass) in bodies {
        let y = at(&engine, e).y;
        assert!((y - rest).abs() < 0.005, "posé à {y} au lieu de {rest}");
        let got = physics.mass_of(e).unwrap();
        assert!(
            (got / mass - 1.0).abs() < 0.01,
            "{got} kg au lieu de {mass}"
        );
    }
}

#[test]
fn unusable_shapes_are_explained() {
    let mut engine = engine();
    let flat: Vec<Vec3> = (0..6)
        .map(|i| Vec3::new(i as f32, (i * i) as f32, 0.0))
        .collect();
    for (id, shape, expected) in [
        (1, floor(), "dynamic"),
        (
            2,
            ColliderShape3d::Convex {
                points: flat.into(),
            },
            "volume",
        ),
        (
            3,
            ColliderShape3d::Mesh {
                vertices: vec![Vec3::ZERO].into(),
                triangles: vec![[0, 0, 7]].into(),
            },
            "sommet absent",
        ),
    ] {
        spawn(
            &mut engine,
            id,
            Vec3::ZERO,
            Some(BodyKind::Dynamic),
            Collider3d::new(shape),
        );
        engine.tick();
        let text = format!("{:?}", engine.world.resource::<Physics3d>().warnings());
        assert!(text.contains(expected), "{text}");
    }
    let json = r#"{"shape": {"convex": {"points": [[0,0,0],[1,0,0],[0,1,0],[0,0,1]]}}}"#;
    let c: Collider3d = serde_json::from_str(json).unwrap();
    let again: Collider3d = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(c, again);
}

fn made_of(material: &str) -> RealMaterial {
    serde_json::from_value(serde_json::json!({ "material": material })).unwrap()
}

/// Caisse de `object` sur une pente de `support` : elle tient sous l'angle de départ du
/// couple, et glisse au-delà avec le frottement du mouvement.
#[test]
fn real_materials_use_the_friction_of_their_pair() {
    let library = MatterLibrary::of(&engine().world).unwrap();
    for (object, support) in [("steel", "ice"), ("rubber", "concrete"), ("steel", "steel")] {
        let (a, b) = (
            library.material(object).unwrap(),
            library.material(support).unwrap(),
        );
        let contact = library.contact(a, b, Surface::Dry);
        let (still, moving) = (
            contact.static_friction.value as f32,
            contact.kinetic_friction.value as f32,
        );
        let hold = still.atan();
        for (angle, slides) in [(hold * 0.95, false), (hold * 1.05, true)] {
            let mut engine = engine();
            let slope = spawn(
                &mut engine,
                1,
                Vec3::ZERO,
                None,
                Collider3d::new(cuboid(100.0, 0.5, 5.0)),
            );
            // Montée vers +X.
            let up = Vec3::new(-angle.sin(), angle.cos(), 0.0);
            let start = up * 0.7;
            let e = spawn(
                &mut engine,
                2,
                start,
                Some(BodyKind::Dynamic),
                Collider3d::new(cuboid(0.4, 0.2, 0.4)),
            );
            for x in [slope, e] {
                engine.world.get_mut::<Transform3d>(x).unwrap().rotation.z = angle.to_degrees();
            }
            engine
                .world
                .entity_mut(slope)
                .insert(made_of(b.id.as_str()));
            engine.world.entity_mut(e).insert(made_of(a.id.as_str()));
            let push = 0.2;
            if slides {
                let down = Vec3::new(-angle.cos(), -angle.sin(), 0.0);
                engine.world.get_mut::<RigidBody3d>(e).unwrap().velocity = down * push;
            }
            run(&mut engine, 2.0);
            let slid = at(&engine, e).distance(start);
            if slides {
                let pull = 9.81 * (angle.sin() - moving * angle.cos());
                let expected = 2.0 * push + 2.0 * pull;
                assert!(
                    (slid / expected - 1.0).abs() < 0.03,
                    "{object} sur {support} : {slid} m au lieu de {expected}"
                );
            } else {
                assert!(slid < 0.01, "{object} sur {support} glisse de {slid} m");
            }
        }
    }
}

#[test]
fn a_hand_tuned_friction_wins_over_the_material() {
    let mut engine = engine();
    let ground = spawn(
        &mut engine,
        1,
        Vec3::Y * -0.5,
        None,
        Collider3d::new(cuboid(100.0, 0.5, 5.0)),
    );
    let e = spawn(
        &mut engine,
        2,
        Vec3::Y * 0.2,
        Some(BodyKind::Dynamic),
        Collider3d {
            friction: 0.0,
            ..Collider3d::new(cuboid(0.4, 0.2, 0.4))
        },
    );
    engine.world.entity_mut(ground).insert((
        made_of("concrete"),
        Collider3d {
            friction: 0.0,
            ..Collider3d::new(cuboid(100.0, 0.5, 5.0))
        },
    ));
    engine.world.entity_mut(e).insert(made_of("rubber"));
    engine.world.get_mut::<RigidBody3d>(e).unwrap().velocity = Vec3::X * 5.0;
    run(&mut engine, 2.0);
    assert!(at(&engine, e).x > 9.9, "{}", at(&engine, e));
}

/// Critère de la phase : un projectile à 300 m/s ne traverse pas un mur de 10 cm.
#[test]
fn a_projectile_at_300_m_s_never_crosses_a_10_cm_wall() {
    let plate = |thick: f32| cuboid(thick, 2.0, 2.0);
    let sheet = ColliderShape3d::Mesh {
        vertices: vec![
            Vec3::new(0.0, -2.0, -2.0),
            Vec3::new(0.0, 2.0, -2.0),
            Vec3::new(0.0, 2.0, 2.0),
            Vec3::new(0.0, -2.0, 2.0),
        ]
        .into(),
        triangles: vec![[0, 1, 2], [0, 2, 3]].into(),
    };
    let walls = [
        ("mur fixe", plate(0.05), None),
        ("mur avec corps", plate(0.05), Some(BodyKind::Fixed)),
        ("porte cinématique", plate(0.05), Some(BodyKind::Kinematic)),
        ("mur convexe", corners(Vec3::new(0.05, 2.0, 2.0)), None),
        ("tôle sans épaisseur", sheet, None),
        (
            "mur libre de 8 tonnes",
            plate(0.05),
            Some(BodyKind::Dynamic),
        ),
    ];
    let bullets = [
        ColliderShape3d::Sphere { radius: 0.02 },
        cuboid(0.05, 0.02, 0.02),
        corners(Vec3::splat(0.03)),
    ];
    let mut crossed = Vec::new();
    for (name, wall, kind) in &walls {
        let mut engine = engine();
        engine.world.resource_mut::<Physics3dConfig>().gravity = Vec3::ZERO;
        let mut shots = Vec::new();
        // Chaque départ décale le choc dans le sous-pas ; un tir sur deux est oblique.
        for i in 0..24u64 {
            let z = i as f32 * 10.0;
            spawn(
                &mut engine,
                100 + i,
                Vec3::new(0.0, 0.0, z),
                *kind,
                Collider3d {
                    density: 10_000.0,
                    ..Collider3d::new(wall.clone())
                },
            );
            let slant = if i % 2 == 0 { 0.0 } else { 0.1 };
            let dir = Vec3::new(1.0, slant, 0.0).normalize();
            let distance = 6.0 + i as f32 * 0.37;
            let from = Vec3::new(0.0, 0.0, z) - dir * distance;
            let e = spawn(
                &mut engine,
                1000 + i,
                from,
                Some(BodyKind::Dynamic),
                Collider3d {
                    density: 7800.0,
                    ..Collider3d::new(bullets[i as usize % 3].clone())
                },
            );
            engine.world.get_mut::<RigidBody3d>(e).unwrap().velocity = dir * 300.0;
            shots.push(e);
        }
        run(&mut engine, 0.25);
        for (i, e) in shots.into_iter().enumerate() {
            let p = at(&engine, e);
            if p.x >= 0.1 {
                crossed.push(format!("{name}, tir {i} : arrivé en {p}"));
            }
        }
    }
    assert!(crossed.is_empty(), "traversés :\n{}", crossed.join("\n"));
}

/// Une zone voit entrer et sortir un corps libre comme un personnage déplacé à la main.
#[test]
fn a_sensor_sees_everything_that_moves() {
    let mut engine = engine();
    spawn(
        &mut engine,
        1,
        Vec3::ZERO,
        None,
        Collider3d {
            sensor: true,
            ..Collider3d::new(corners(Vec3::splat(1.0)))
        },
    );
    let walker = spawn(
        &mut engine,
        2,
        Vec3::X * -3.0,
        Some(BodyKind::Kinematic),
        Collider3d::new(cuboid(0.3, 0.3, 0.3)),
    );
    spawn(
        &mut engine,
        3,
        Vec3::Y * 3.0,
        Some(BodyKind::Dynamic),
        Collider3d::new(ColliderShape3d::Sphere { radius: 0.2 }),
    );
    for _ in 0..40 {
        engine
            .world
            .get_mut::<Transform3d>(walker)
            .unwrap()
            .translation
            .x += 0.15;
        engine.tick();
    }
    let seen: Vec<(u64, bool)> = engine
        .world
        .resource::<Signals>()
        .since(0)
        .0
        .filter_map(|s| match s {
            Signal::Zone {
                zone: EntityId(1),
                other,
                entered,
            } => Some((other.0, *entered)),
            _ => None,
        })
        .collect();
    for id in [2, 3] {
        let events: Vec<bool> = seen.iter().filter(|s| s.0 == id).map(|s| s.1).collect();
        assert_eq!(events, [true, false], "entité {id} : {seen:?}");
    }
}
