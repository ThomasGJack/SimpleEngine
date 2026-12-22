//! Corps mous comparés aux formules de résistance des matériaux et d'hydrostatique.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_destruction::{SoftBody, SoftShape, Softs, install_physics_with_destruction};
use se_ecs::{RealMaterial, Transform3d, Water};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

fn engine(ground: bool) -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_liquid::install_liquids(&mut e);
    install_physics_with_destruction(&mut e, Physics3dConfig::default());
    if ground {
        e.world.spawn((
            EntityId(1),
            Transform3d::from_xyz(0.0, -0.5, 0.0),
            Collider3d::new(cuboid(50.0, 0.5, 50.0)),
        ));
    }
    e
}

fn cuboid(x: f32, y: f32, z: f32) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: Vec3::new(x, y, z),
    }
}

fn soft(e: &mut Engine, y: f32, body: SoftBody) -> Entity {
    e.world
        .spawn((EntityId(2), Transform3d::from_xyz(0.0, y, 0.0), body))
        .id()
}

fn span(e: &Engine, s: Entity) -> (f32, f32) {
    let points = &e.world.get::<SoftShape>(s).unwrap().points;
    points
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)))
}

fn volume(e: &Engine, s: Entity) -> f32 {
    let points = &e.world.get::<SoftShape>(s).unwrap().points;
    e.world.resource::<Softs>().mesh(s).unwrap().volume(points)
}

/// Un poteau fixé au sol s'écrase sous son poids de `ρ g L² / 2E`.
#[test]
fn a_column_shortens_under_its_own_weight_as_the_formula_says() {
    let mut e = engine(false);
    let (young, density, length) = (0.1e6, 1000.0, 1.0);
    let s = soft(
        &mut e,
        0.5,
        SoftBody {
            young: Some(0.1),
            poisson: Some(0.0),
            density: Some(density),
            damping: 0.9,
            cells: 8,
            pinned: true,
            ..SoftBody::new(cuboid(0.15, 0.5, 0.15))
        },
    );
    e.run_ticks(200);
    let expected = density * 9.81 * length * length / (2.0 * young);
    let measured = length - span(&e, s).1;
    println!("poteau : {measured} m, formule {expected} m");
    // Formule des petites déformations ; à 10 % de charge, le terme suivant vaut 3 %.
    assert!((measured / expected - 1.0).abs() < 0.05);
}

/// Une boîte posée dessus écrase un bloc de mousse de `F L / (E A)`, sans trembler.
#[test]
fn a_weight_squeezes_a_foam_block_as_the_formula_says() {
    let mut e = engine(true);
    // Peu de frottement : la formule suppose que les bords glissent librement.
    let mut colliders = e.world.query::<&mut Collider3d>();
    for mut c in colliders.iter_mut(&mut e.world) {
        c.friction = 0.2;
    }
    let s = soft(
        &mut e,
        0.25,
        SoftBody {
            young: Some(0.1),
            poisson: Some(0.0),
            density: Some(30.0),
            damping: 0.6,
            friction: 0.2,
            ..SoftBody::new(cuboid(0.25, 0.25, 0.25))
        },
    );
    // 125 kg sur 0,25 m² : 4,9 kPa, soit 4,9 % de déformation.
    let box_ = e
        .world
        .spawn((
            EntityId(3),
            Transform3d::from_xyz(0.0, 0.651, 0.0),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d {
                density: 125.0 / (0.6 * 0.3 * 0.6),
                friction: 0.2,
                ..Collider3d::new(cuboid(0.3, 0.15, 0.3))
            },
        ))
        .id();
    e.run_ticks(300);
    let expected = 0.5 * 125.0 * 9.81 / (0.1e6 * 0.25);
    // Hauteur moyenne : une boîte posée sur de la mousse penche toujours un peu.
    let points = &e.world.get::<SoftShape>(s).unwrap().points;
    let (lo, hi) = points.chunks(25).fold((0.0, 0.0), |(lo, hi), slab| {
        let row = |r: usize| slab[5 * r..5 * r + 5].iter().map(|p| p.y).sum::<f32>() / 25.0;
        (lo + row(0), hi + row(4))
    });
    let measured = 0.5 - (hi - lo);
    let gap = e.world.get::<Transform3d>(box_).unwrap().translation.y - 0.15 - hi;
    assert!(gap.abs() < 0.003, "la boîte flotte à {gap} m du bloc");
    println!("mousse : {measured} m, formule {expected} m");
    assert!((measured / expected - 1.0).abs() < 0.05);
    let before = span(&e, s);
    e.run_ticks(40);
    let after = span(&e, s);
    assert!((before.1 - after.1).abs() < 2e-4, "il tremble");
    assert!(e.world.get::<SoftShape>(s).unwrap().resting, "éveillé");
}

#[test]
fn a_dropped_ball_flattens_bounces_and_gets_its_shape_back() {
    let mut e = engine(true);
    let shape = ColliderShape3d::Sphere { radius: 0.3 };
    let s = soft(
        &mut e,
        2.0,
        SoftBody {
            young: Some(0.05),
            poisson: Some(0.3),
            density: Some(200.0),
            ..SoftBody::new(shape.clone())
        },
    );
    let (mut flat, mut top, mut landed) = (1.0_f32, 0.0_f32, false);
    for _ in 0..60 {
        e.run_ticks(1);
        let (lo, hi) = span(&e, s);
        flat = flat.min((hi - lo) / 0.6);
        landed |= lo < 0.03;
        if landed {
            top = top.max(lo);
        }
        assert!(lo > -0.05, "traverse le sol : {lo}");
    }
    println!("balle : écrasée à {flat}, rebond {top} m");
    assert!(flat < 0.9 && top > 0.1);
    e.run_ticks(400);
    let v = volume(&e, s);
    assert!((v / shape.volume() - 1.0).abs() < 0.05, "volume {v}");
}

/// Une balle de mousse lancée au sol perd son énergie en roulant, sans jamais en regagner, puis
/// s'endort. Des contacts plus vifs que les sous-pas la faisaient se balancer des minutes.
#[test]
fn a_rolling_foam_ball_slows_down_and_falls_asleep() {
    let mut e = engine(true);
    let s = soft(
        &mut e,
        0.55,
        SoftBody::new(ColliderShape3d::Sphere { radius: 0.5 }),
    );
    e.run_ticks(1);
    for v in &mut e.world.get_mut::<SoftShape>(s).unwrap().velocities {
        *v += Vec3::new(1.0, 0.0, 0.3);
    }
    // Énergie par kilo : mouvement et hauteur.
    let energy = |e: &Engine| {
        let q = e.world.get::<SoftShape>(s).unwrap();
        let v2: f32 = q.velocities.iter().map(|v| v.length_squared()).sum();
        let y = e.world.get::<Transform3d>(s).unwrap().position().y as f32;
        v2 / q.velocities.len() as f32 / 2.0 + 9.81 * y
    };
    e.run_ticks(20);
    let mut least = f32::MAX;
    for tick in 0..300 {
        e.run_ticks(1);
        if e.world.get::<SoftShape>(s).unwrap().resting {
            println!("endormie après {:.1} s", 1.0 + tick as f32 / 20.0);
            return;
        }
        let now = energy(&e);
        assert!(now < least + 0.08, "elle regagne {} J/kg", now - least);
        least = least.min(now);
    }
    panic!("elle roule encore");
}

/// Archimède : la part plongée vaut le rapport des densités, l'objet s'immobilise.
#[test]
fn a_foam_block_floats_at_the_right_height_and_a_rubber_one_sinks() {
    for (density, young, floats) in [(250.0, 0.5, true), (1200.0, 5.0, false)] {
        let mut e = engine(true);
        e.world.spawn((
            Transform3d::from_xyz(0.0, 3.0, 0.0),
            serde_json::from_str::<Water>(
                r#"{"size": [40.0, 40.0], "depth": 3.0, "wave_height": 0.0}"#,
            )
            .unwrap(),
        ));
        let s = soft(
            &mut e,
            3.4,
            SoftBody {
                young: Some(young),
                density: Some(density),
                ..SoftBody::new(cuboid(0.4, 0.2, 0.4))
            },
        );
        e.run_ticks(600);
        let (lo, hi) = span(&e, s);
        let plunged = (3.0 - lo) / (hi - lo);
        println!("densité {density} : de {lo} à {hi}, plongé {plunged}");
        if floats {
            assert!((plunged - density / 1025.0).abs() < 0.03, "{plunged}");
        } else {
            assert!(lo < 0.05 && hi < 0.5);
        }
        let speed = e
            .world
            .get::<SoftShape>(s)
            .unwrap()
            .velocities
            .iter()
            .map(|v| v.length())
            .fold(0.0, f32::max);
        println!("vitesse {speed}");
        assert!(speed < 0.02, "bouge encore : {speed}");
    }
}

#[test]
fn moving_or_undoing_puts_the_body_where_asked() {
    let mut e = engine(true);
    let s = soft(&mut e, 1.0, SoftBody::new(cuboid(0.2, 0.2, 0.2)));
    e.run_ticks(5);
    let kept = e.world.get::<SoftShape>(s).unwrap().clone();
    let place = *e.world.get::<Transform3d>(s).unwrap();
    e.run_ticks(5);
    let ahead = e.world.get::<SoftShape>(s).unwrap().clone();
    // Retour en arrière : mêmes points, donc même suite, au rebond du solveur près.
    e.world.entity_mut(s).insert((kept, place));
    e.run_ticks(5);
    let again = e.world.get::<SoftShape>(s).unwrap();
    for (a, b) in ahead.points.iter().zip(&again.points) {
        assert!(a.distance(*b) < 5e-3, "{a} contre {b}");
    }
    // Déplacement à la main : il repart au repos à sa nouvelle place.
    e.world.get_mut::<Transform3d>(s).unwrap().translation = Vec3::new(5.0, 2.0, 0.0);
    e.run_ticks(1);
    let at = e.world.get::<Transform3d>(s).unwrap().translation;
    assert!(at.distance(Vec3::new(5.0, 2.0, 0.0)) < 0.1, "{at}");
}

#[test]
fn a_steel_body_is_refused_with_advice() {
    let mut e = engine(true);
    let s = soft(&mut e, 1.0, SoftBody::new(cuboid(0.2, 0.2, 0.2)));
    e.world.entity_mut(s).insert(RealMaterial {
        material: "steel".into(),
        finish: "raw".into(),
        wet: false,
    });
    e.run_ticks(1);
    let softs = e.world.resource::<Softs>();
    let (id, text) = softs.problems().next().expect("aucun message");
    assert_eq!(id, Some(EntityId(2)));
    assert!(text.contains("flexible_foam"), "{text}");
}
