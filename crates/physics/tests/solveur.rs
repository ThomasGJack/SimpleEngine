//! Validation de la phase 174 : le solveur maison passe le banc de référence de la phase 150 aux
//! mêmes seuils, donne le même résultat avec 1 ou N fils et se choisit par scène.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_command::EntityId;
use se_core::{Engine, SystemFaults, scene_to_string};
use se_ecs::Transform3d;
use se_physics::load::{LoadScene, run};
use se_physics::reference::{self, ReferenceMatter};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Joint3d, JointKind, Joints3d, Physics3d,
    Physics3dConfig, PhysicsBudget, RigidBody3d, SolverKind, install_physics3d,
};

fn simple(threads: usize) -> Physics3dConfig {
    Physics3dConfig {
        threads,
        solver: SolverKind::Simple,
        ..Physics3dConfig::default()
    }
}

fn spawn(engine: &mut Engine, id: u64, at: Vec3, body: RigidBody3d, shape: ColliderShape3d) {
    let place = Transform3d::from_xyz(at.x, at.y, at.z);
    let collider = Collider3d {
        density: 500.0,
        ..Collider3d::new(shape)
    };
    engine.world.spawn((EntityId(id), place, body, collider));
}

fn floor(engine: &mut Engine) {
    let half_extents = Vec3::new(100.0, 1.0, 100.0);
    let body = RigidBody3d::new(BodyKind::Fixed);
    let at = Vec3::NEG_Y;
    spawn(engine, 1, at, body, ColliderShape3d::Box { half_extents });
}

/// Hauteur et vitesse la plus grande des corps libres.
fn lowest_and_fastest(engine: &mut Engine) -> (f32, f32) {
    let mut query = engine.world.query::<(&Transform3d, &RigidBody3d)>();
    (query.iter(&engine.world))
        .filter(|(_, b)| b.kind == BodyKind::Dynamic)
        .fold((f32::MAX, 0.0), |(low, fast), (t, b)| {
            (t.translation.y.min(low), b.velocity.length().max(fast))
        })
}

/// Une panne d'un système est rattrapée par le moteur : sans cette vérification, un test pourrait
/// comparer deux parties arrêtées au même endroit.
fn no_fault(engine: &Engine) {
    if let Some(faults) = engine.world.get_resource::<SystemFaults>() {
        assert_eq!(faults.total(), 0, "{:?}", faults.iter().next());
    }
}

/// Toutes les mesures de la phase 150, et la charge de 1 000 kg sur cinq caisses de 1 kg.
#[test]
fn the_reference_bench_passes_with_the_same_thresholds() {
    let all = reference::run("all", &ReferenceMatter::default(), &simple(0)).unwrap();
    let wrong: Vec<_> = all.iter().filter(|m| !m.ok).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    let load = all.iter().filter(|m| m.scene == "heavy_load").count();
    assert!(load >= 2, "{load} mesures de la charge lourde");
}

#[test]
fn a_crowd_is_the_same_on_any_number_of_threads() {
    // Au-dessus et au-dessous du nombre où les contacts ne sont plus recherchés à chaque pas.
    for active in [600, 1600] {
        let scene = LoadScene {
            bodies: active + 400,
            active,
            warmup: 20,
            ticks: 30,
            sounds: true,
        };
        let one = run(&scene, &simple(1)).fingerprint;
        for n in [2, 3, 4, 16] {
            let many = run(&scene, &simple(n)).fingerprint;
            assert_eq!(many, one, "{active} actifs, {n} fils");
        }
    }
}

/// Sans choix, le solveur maison prend les foules en plusieurs groupes, Rapier le reste.
#[test]
fn the_project_default_takes_the_faster_solver() {
    let play = |active: usize, solver: SolverKind| {
        let scene = LoadScene {
            bodies: active,
            active,
            warmup: 10,
            ticks: 10,
            sounds: false,
        };
        let config = Physics3dConfig {
            solver,
            ..Physics3dConfig::default()
        };
        run(&scene, &config)
    };
    assert_eq!(Physics3dConfig::default().solver, SolverKind::Auto);
    assert!(play(1600, SolverKind::Auto).own_solver, "foule");
    assert!(!play(1600, SolverKind::Rapier).own_solver, "imposé");
    let few = play(600, SolverKind::Auto);
    assert!(!few.own_solver, "peu d'objets");
    let rapier = play(600, SolverKind::Rapier);
    assert_eq!(few.fingerprint, rapier.fingerprint, "peu d'objets");

    // Autant d'objets, en un seul tas : un groupe ne se partage pas entre les fils.
    let heap = |solver: SolverKind| {
        let mut engine = Engine::new(20.0).unwrap();
        let config = Physics3dConfig {
            solver,
            ..Physics3dConfig::default()
        };
        install_physics3d(&mut engine, config).unwrap();
        floor(&mut engine);
        for i in 0..1600u64 {
            let (x, y, z) = (i % 20, i / 400, i / 20 % 20);
            let at = Vec3::new(x as f32 * 0.5, 0.25 + y as f32 * 0.5, z as f32 * 0.5);
            let half_extents = Vec3::splat(0.25);
            let free = RigidBody3d::new(BodyKind::Dynamic);
            let shape = ColliderShape3d::Box { half_extents };
            spawn(&mut engine, 10 + i, at, free, shape);
        }
        engine.run_ticks(6);
        no_fault(&engine);
        engine.world.resource::<Physics3d>().stats().own_solver
    };
    assert!(!heap(SolverKind::Auto));
    assert!(heap(SolverKind::Simple));
}

/// Des chaînes qui tombent dans des caisses et des boules : articulations et contacts ensemble.
/// Passer d'un solveur à l'autre à chaque tick faisait tomber des piles chargées.
#[test]
fn a_crowd_around_the_threshold_does_not_swing_between_solvers() {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    floor(&mut engine);
    let drop = |engine: &mut Engine, ids: std::ops::Range<u64>| {
        for i in ids {
            let at = Vec3::new((i % 40) as f32 * 2.0, 40.0, (i / 40) as f32 * 2.0);
            let half_extents = Vec3::splat(0.25);
            let free = RigidBody3d::new(BodyKind::Dynamic);
            let shape = ColliderShape3d::Box { half_extents };
            spawn(engine, 10 + i, at, free, shape);
        }
    };
    drop(&mut engine, 0..950);
    let mut changes = 0;
    let mut before = false;
    for tick in 0..30 {
        if tick % 4 == 0 {
            drop(&mut engine, 950..1100);
        } else if tick % 4 == 2 {
            let mut all = engine.world.query::<(se_ecs::entity::Entity, &EntityId)>();
            let extra: Vec<_> = (all.iter(&engine.world))
                .filter(|(_, id)| id.0 >= 960)
                .map(|(entity, _)| entity)
                .collect();
            for entity in extra {
                engine.world.despawn(entity);
            }
        }
        engine.run_ticks(1);
        let own = engine.world.resource::<Physics3d>().stats().own_solver;
        changes += usize::from(own != before);
        before = own;
    }
    no_fault(&engine);
    assert!(before && changes == 1, "{changes} changements");
}

#[test]
fn chains_in_a_heap_do_not_depend_on_threads() {
    let scene = |threads| {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, simple(threads)).unwrap();
        floor(&mut engine);
        let free = RigidBody3d::new(BodyKind::Dynamic);
        for i in 0..200u64 {
            let (x, y, z) = (i % 10, i / 100, i / 10 % 10);
            let at = Vec3::new(x as f32 * 1.1, 0.6 + y as f32 * 1.2, z as f32 * 1.1);
            let shape = if i % 3 == 0 {
                ColliderShape3d::Sphere { radius: 0.4 }
            } else {
                ColliderShape3d::Box {
                    half_extents: Vec3::new(0.4, 0.3, 0.35),
                }
            };
            spawn(&mut engine, 10 + i, at, free, shape);
        }
        for chain in 0..12u64 {
            for link in 0..5u64 {
                let id = 1000 + chain * 10 + link;
                let at = Vec3::new(chain as f32 * 0.9, 6.0 - link as f32 * 0.5, 4.0);
                let shape = ColliderShape3d::Box {
                    half_extents: Vec3::new(0.1, 0.2, 0.1),
                };
                spawn(&mut engine, id, at, free, shape);
                if link > 0 {
                    let mut query = engine.world.query::<(se_ecs::entity::Entity, &EntityId)>();
                    let found = query.iter(&engine.world).find(|(_, i)| i.0 == id);
                    let entity = found.unwrap().0;
                    let joint = Joint3d::new(JointKind::Ball, Some(EntityId(id - 1)));
                    engine
                        .world
                        .entity_mut(entity)
                        .insert(Joints3d::from(joint));
                }
            }
        }
        engine.run_ticks(80);
        no_fault(&engine);
        scene_to_string(&mut engine.world, &engine.registry).unwrap()
    };
    let one = scene(1);
    for n in [2, 4, 0] {
        assert!(scene(n) == one, "état différent avec {n} fils");
    }
}

/// Une scène choisit son solveur, et peut en changer pendant la partie sans que rien ne saute.
#[test]
fn a_scene_picks_its_solver_and_may_change_it_while_running() {
    let play = |solver: Option<SolverKind>, change: bool| {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        floor(&mut engine);
        let budget = |solver| PhysicsBudget {
            solver,
            ..PhysicsBudget::default()
        };
        let settings = engine.world.spawn(budget(solver)).id();
        for i in 0..6u64 {
            let at = Vec3::new(0.01 * i as f32, 0.55 + 1.05 * i as f32, 0.0);
            let half_extents = Vec3::splat(0.5);
            let free = RigidBody3d::new(BodyKind::Dynamic);
            let shape = ColliderShape3d::Box { half_extents };
            spawn(&mut engine, 10 + i, at, free, shape);
        }
        engine.run_ticks(15);
        if change {
            for kind in [SolverKind::Rapier, SolverKind::Simple] {
                engine.world.entity_mut(settings).insert(budget(Some(kind)));
                engine.run_ticks(5);
            }
        } else {
            engine.run_ticks(10);
        }
        engine.run_ticks(40);
        let (low, fast) = lowest_and_fastest(&mut engine);
        assert!(
            (low - 0.5).abs() < 0.01 && fast < 0.02,
            "{low} m, {fast} m/s"
        );
        engine.world.despawn(settings);
        no_fault(&engine);
        scene_to_string(&mut engine.world, &engine.registry).unwrap()
    };
    let rapier = play(Some(SolverKind::Rapier), false);
    assert_eq!(play(None, false), rapier, "sans choix, peu d'objets");
    assert_ne!(play(Some(SolverKind::Simple), false), rapier);
    play(Some(SolverKind::Simple), true);
}

/// Dans une foule, les contacts ne se recherchent qu'une fois par tick : une boule qui roule doit
/// quand même rester à sa hauteur et garder son élan.
#[test]
fn balls_roll_at_their_height_in_a_crowd() {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, simple(0)).unwrap();
    floor(&mut engine);
    let (radius, speed) = (0.2, 6.0);
    for i in 0..1200u64 {
        let at = Vec3::new(-60.0 + (i / 40) as f32, radius, (i % 40) as f32 - 20.0);
        let rolling = RigidBody3d {
            velocity: Vec3::X * speed,
            angular_velocity: Vec3::NEG_Z * speed / radius,
            ..RigidBody3d::new(BodyKind::Dynamic)
        };
        spawn(
            &mut engine,
            10 + i,
            at,
            rolling,
            ColliderShape3d::Sphere { radius },
        );
    }
    for _ in 0..60 {
        engine.tick();
        let (low, _) = lowest_and_fastest(&mut engine);
        assert!((low - radius).abs() < 0.003, "{low} m");
    }
    no_fault(&engine);
    let mut query = engine.world.query::<&RigidBody3d>();
    let slowest = (query.iter(&engine.world))
        .filter(|b| b.kind == BodyKind::Dynamic)
        .map(|b| b.velocity.x)
        .fold(f32::MAX, f32::min);
    assert!(slowest > 0.95 * speed, "{slowest} m/s");
}

/// Une plaque à huit coins se pose à plat : les contacts voient tous ses coins. Avec les quatre
/// premiers seulement, son centre n'était pas porté et elle basculait sans fin.
#[test]
fn a_plate_with_eight_corners_lies_flat() {
    for solver in [SolverKind::Simple, SolverKind::Rapier] {
        let mut engine = Engine::new(20.0).unwrap();
        let config = Physics3dConfig {
            solver,
            ..Physics3dConfig::default()
        };
        install_physics3d(&mut engine, config).unwrap();
        floor(&mut engine);
        let points: Vec<Vec3> = (0..16)
            .map(|i| {
                let angle = (i / 2) as f32 * std::f32::consts::FRAC_PI_4;
                let y = if i % 2 == 0 { -0.05 } else { 0.05 };
                Vec3::new(angle.cos(), y, angle.sin())
            })
            .collect();
        let shape = ColliderShape3d::Convex {
            points: points.into(),
        };
        let free = RigidBody3d::new(BodyKind::Dynamic);
        spawn(&mut engine, 10, Vec3::new(0.0, 0.06, 0.0), free, shape);
        let mut lowest = f32::MAX;
        for _ in 0..60 {
            engine.run_ticks(1);
            lowest = lowest.min(lowest_and_fastest(&mut engine).0);
        }
        let (high, fast) = lowest_and_fastest(&mut engine);
        assert!(
            lowest > 0.045 && (high - 0.05).abs() < 0.005 && fast < 0.01,
            "{solver:?} : au plus bas {lowest} m, puis {high} m et {fast} m/s"
        );
        no_fault(&engine);
    }
}
