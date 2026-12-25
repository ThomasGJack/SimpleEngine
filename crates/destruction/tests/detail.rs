//! Objets mous à détail variable (phase 184) : le même résultat que le calcul complet, à l'écart
//! annoncé près, quel que soit le nombre de fils, et un budget qui allège sans rien casser.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_destruction::{SoftBody, SoftShape, Softs, install_physics_with_destruction};
use se_detail::{Detail, DetailSettings, describe};
use se_ecs::Transform3d;
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};

fn engine(threads: usize, settings: DetailSettings) -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_liquid::install_liquids(&mut e);
    let config = Physics3dConfig {
        threads,
        ..Physics3dConfig::default()
    };
    install_physics_with_destruction(&mut e, config);
    e.world.spawn(settings);
    e.world.spawn((
        EntityId(1),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(20.0, 0.5, 20.0),
        }),
    ));
    e
}

fn foam(e: &mut Engine, id: u64, at: Vec3, shape: ColliderShape3d) {
    e.world.spawn((
        EntityId(id),
        Transform3d::from_xyz(at.x, at.y, at.z),
        SoftBody {
            young: Some(0.1),
            density: Some(100.0),
            damping: 0.3,
            ..SoftBody::new(shape)
        },
    ));
}

/// Blocs et balles, les uns sur les autres.
fn pile(e: &mut Engine) {
    for i in 0..6_u8 {
        let at = Vec3::new(f32::from(i % 2) * 0.2, 0.4 + f32::from(i) * 0.5, 0.0);
        let shape = if i % 2 == 0 {
            ColliderShape3d::Sphere { radius: 0.2 }
        } else {
            ColliderShape3d::Box {
                half_extents: Vec3::new(0.25, 0.15, 0.25),
            }
        };
        foam(e, 10 + u64::from(i), at, shape);
    }
}

/// Tous les points, bit pour bit.
fn bits(e: &mut Engine) -> Vec<u32> {
    let mut query = e.world.query::<(&EntityId, &SoftShape)>();
    let mut all: Vec<_> = query.iter(&e.world).collect();
    all.sort_by_key(|(id, _)| id.0);
    all.iter()
        .flat_map(|(_, s)| s.points.iter().flat_map(|p| p.to_array()))
        .map(f32::to_bits)
        .collect()
}

#[test]
fn the_result_is_the_same_on_one_or_sixteen_threads() {
    let run = |threads| {
        let mut e = engine(threads, DetailSettings::default());
        pile(&mut e);
        e.run_ticks(50);
        bits(&mut e)
    };
    let one = run(1);
    assert!(one.len() > 1000);
    for threads in [2, 5, 16] {
        assert!(one == run(threads), "{threads} fils : autre résultat");
    }
}

#[test]
fn a_loaded_block_ends_where_the_full_computation_puts_it() {
    let run = |everything| {
        let settings = DetailSettings {
            everything,
            ..DetailSettings::default()
        };
        let mut e = engine(1, settings);
        let half = Vec3::new(0.3, 0.2, 0.3);
        foam(
            &mut e,
            10,
            Vec3::new(0.0, 0.6, 0.0),
            ColliderShape3d::Box { half_extents: half },
        );
        foam(
            &mut e,
            11,
            Vec3::new(0.05, 1.3, 0.0),
            ColliderShape3d::Box { half_extents: half },
        );
        e.run_ticks(120);
        let mut query = e
            .world
            .query::<(bevy_ecs::entity::Entity, &SoftShape, &Transform3d)>();
        let softs = e.world.resource::<Softs>();
        let mut all: Vec<(f32, Vec3)> = query
            .iter(&e.world)
            .map(|(id, s, t)| (softs.mesh(id).unwrap().volume(&s.points), t.translation))
            .collect();
        all.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        all
    };
    let (full, eased) = (run(true), run(false));
    assert_eq!(full.len(), 2);
    for ((v0, p0), (v1, p1)) in full.iter().zip(&eased) {
        assert!((v0 - v1).abs() < 0.01 * v0, "volume {v0} puis {v1}");
        // 1 % de la largeur du bloc.
        assert!(p0.distance(*p1) < 0.006, "place {p0} puis {p1}");
    }
}

/// Une limite serrée allège, le dit avec l'erreur que cela coûte, et les objets tiennent debout.
#[test]
fn a_tight_budget_eases_and_says_what_it_costs() {
    let mut e = engine(
        1,
        DetailSettings {
            game_ms: Some(0.05),
            ..DetailSettings::default()
        },
    );
    pile(&mut e);
    e.run_ticks(10);
    let detail = e.world.resource::<Detail>();
    let system = detail.find("soft_bodies").unwrap();
    assert!(
        detail
            .zones(system)
            .ids()
            .all(|z| detail.zones(system).level(z) == 0)
    );
    assert!(detail.tolerance_of(system) > 1.0);
    let said = describe(&e.world)["eased"].to_string();
    assert!(said.contains("objets mous"), "{said}");
    e.run_ticks(60);
    let mut query = e.world.query::<&SoftShape>();
    for shape in query.iter(&e.world) {
        assert!(shape.points.iter().all(|p| p.is_finite() && p.y > -0.05));
    }
}
