//! Objets mous à détail variable (phase 184) : le même résultat que le calcul complet, à l'écart
//! annoncé près, quel que soit le nombre de fils, et un budget qui allège sans rien casser.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_destruction::{SoftBody, SoftShape, Softs, install_physics_with_destruction};
use se_detail::{Detail, DetailSettings, describe};
use se_ecs::Transform3d;
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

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

/// Des balles molles isolées et un tas de caisses avancent côte à côte, chacun de son côté : les fils
/// se les partagent au hasard des durées, et le résultat ne doit pas en dépendre.
#[test]
fn soft_bodies_beside_a_heap_of_crates_do_not_depend_on_threads() {
    let run = |threads| {
        let mut e = engine(threads, DetailSettings::default());
        for i in 0..6_u8 {
            let at = Vec3::new(-6.0 + f32::from(i) * 2.0, 0.6 + f32::from(i) * 0.3, 6.0);
            foam(
                &mut e,
                10 + u64::from(i),
                at,
                ColliderShape3d::Sphere { radius: 0.2 },
            );
        }
        for i in 0..160_u16 {
            let (layer, column) = (f32::from(i / 16), f32::from(i % 16));
            e.world.spawn((
                EntityId(100 + u64::from(i)),
                Transform3d::from_xyz(
                    (column % 4.0) * 0.45 + layer * 0.03,
                    0.3 + layer * 0.45,
                    (column / 4.0).floor() * 0.45,
                ),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::splat(0.2),
                }),
            ));
        }
        e.run_ticks(40);
        let mut all = bits(&mut e);
        let mut query = e
            .world
            .query_filtered::<(&EntityId, &Transform3d), se_ecs::query::With<RigidBody3d>>();
        let mut crates: Vec<_> = query.iter(&e.world).collect();
        crates.sort_by_key(|(id, _)| id.0);
        assert_eq!(crates.len(), 160);
        for (_, t) in crates {
            all.extend(t.translation.to_array().map(f32::to_bits));
            all.extend(t.rotation.to_array().map(f32::to_bits));
        }
        all
    };
    let one = run(1);
    for threads in [2, 5, 16, 16] {
        assert!(one == run(threads), "{threads} fils : autre résultat");
    }
}

/// Deux blocs de mousse lâchés l'un sur l'autre, celui du bas décalé de `nudge` : volume et place
/// de chacun au bout de trois secondes, le bloc du bas en premier.
fn loaded_block(everything: bool, nudge: Vec3) -> Vec<(f32, Vec3)> {
    let settings = DetailSettings {
        everything,
        ..DetailSettings::default()
    };
    let mut e = engine(1, settings);
    let half_extents = Vec3::new(0.3, 0.2, 0.3);
    for (id, at) in [
        (10, Vec3::new(0.0, 0.6, 0.0) + nudge),
        (11, Vec3::new(0.05, 1.3, 0.0)),
    ] {
        foam(&mut e, id, at, ColliderShape3d::Box { half_extents });
    }
    e.run_ticks(60);
    let mut query = e
        .world
        .query::<(se_ecs::entity::Entity, &SoftShape, &Transform3d)>();
    let softs = e.world.resource::<Softs>();
    let mut all: Vec<(f32, Vec3)> = query
        .iter(&e.world)
        .map(|(id, s, t)| (softs.mesh(id).unwrap().volume(&s.points), t.translation))
        .collect();
    all.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    all
}

/// Un bloc qui tombe à plat ne penche d'aucun côté : l'arrondi décide où il se tasse. Le décaler
/// de quelques millionièmes de mètre fait finir le calcul complet à 12 ou à 20 mm, et changer de système
/// fait pareil. Une seule chute ne dit donc rien : on compare les moyennes de 24 chutes.
#[test]
fn a_loaded_block_ends_where_the_full_computation_puts_it() {
    const FALLS: u32 = 24;
    const MICRON: f32 = 1e-6;
    let nudge = |fall: u32| {
        let axis = |step: u32| ((fall * step + 17) % 97) as f32 - 48.0;
        Vec3::new(axis(7), axis(13), axis(29)) * MICRON
    };
    let runs = |everything| -> Vec<Vec<(f32, Vec3)>> {
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4)
                .map(|k| {
                    scope.spawn(move || {
                        let falls = (k..FALLS).step_by(4);
                        falls
                            .map(|fall| loaded_block(everything, nudge(fall)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            threads
                .into_iter()
                .flat_map(|t| t.join().unwrap())
                .collect()
        })
    };
    let (full, eased) = (runs(true), runs(false));
    let mean = |all: &[Vec<(f32, Vec3)>], block: usize| {
        all.iter().map(|fall| fall[block].1).sum::<Vec3>() / all.len() as f32
    };
    for block in 0..2 {
        for (f, e) in full.iter().zip(&eased) {
            let (v0, v1) = (f[block].0, e[block].0);
            assert!((v0 - v1).abs() < 0.01 * v0, "volume {v0} puis {v1}");
        }
        // Ce que le calcul complet s'écarte de lui-même pour un décalage invisible.
        let own = full
            .iter()
            .flat_map(|a| full.iter().map(|b| a[block].1.distance(b[block].1)))
            .fold(0.0, f32::max);
        // 1 % de la largeur du bloc ; celui du haut, posé de travers, est moins prévisible que
        // cela : la moitié de son propre écart.
        let limit = if block == 0 { 0.006 } else { own / 2.0 };
        let (p0, p1) = (mean(&full, block), mean(&eased, block));
        let gap = p0.distance(p1);
        println!("bloc {block} : {gap} m pour {limit}, écart propre {own}");
        assert!(
            gap < limit,
            "bloc {block} : {p0} puis {p1}, écart propre {own}"
        );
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
