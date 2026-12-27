//! Validation de la phase 117 : le même résultat au bit près avec 1 ou N fils, des régions
//! endormies sans coût, un budget qui se rejoue à l'identique.
//!
//! La vitesse se mesure avec l'exemple `banc_physique` (compilé en release).

#![allow(clippy::unwrap_used)]

mod common;

use glam::Vec3;
use se_command::{EntityId, Signal, Signals};
use se_core::{Engine, scene_to_string};
use se_ecs::Transform3d;
use se_ecs::prelude::World;
use se_physics::load::{LoadScene, run};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Joint3d, JointKind, Joints3d, Physics3d,
    Physics3dConfig, PhysicsBudget, PhysicsConfig, RigidBody3d, ShapePart3d, install_physics,
    install_physics3d,
};

fn threads(n: usize) -> Physics3dConfig {
    Physics3dConfig {
        threads: n,
        ..Physics3dConfig::default()
    }
}

#[test]
fn a_crowd_of_crates_is_the_same_on_any_number_of_threads() {
    let scene = LoadScene {
        bodies: 1500,
        active: 700,
        warmup: 30,
        ticks: 30,
        sounds: true,
    };
    let one = run(&scene, &threads(1));
    assert_eq!(one.threads_used, 1);
    assert_eq!(one.bodies, 1500 + 7 * 5 + 1);
    for n in [2, 3, 4] {
        let many = run(&scene, &threads(n));
        assert_eq!(many.threads_used, n);
        assert_eq!(many.fingerprint, one.fingerprint, "{n} fils");
    }
}

/// Les mondes d'un même programme partagent leurs fils : aucun ne doit retenir celui qu'un
/// autre attend, et chacun garde son résultat.
#[test]
fn worlds_that_share_their_threads_never_wait_for_each_other() {
    let scene = LoadScene {
        bodies: 1400,
        active: 1200,
        warmup: 10,
        ticks: 20,
        sounds: false,
    };
    let alone = run(&scene, &threads(1)).fingerprint;
    std::thread::scope(|s| {
        let worlds: Vec<_> = (0..4)
            .map(|_| s.spawn(|| run(&scene, &threads(4)).fingerprint))
            .collect();
        for world in worlds {
            assert_eq!(world.join().unwrap(), alone);
        }
    });
}

/// Autant de mondes que de fils, et si petits que tous attendent la même chose au même moment :
/// c'est là qu'ils se bloquaient.
#[test]
fn small_worlds_on_two_shared_threads_never_freeze() {
    let scene = LoadScene {
        bodies: 40,
        active: 30,
        warmup: 0,
        ticks: 600,
        sounds: false,
    };
    let alone = run(&scene, &threads(1)).fingerprint;
    std::thread::scope(|s| {
        for world in [(); 6].map(|()| s.spawn(|| run(&scene, &threads(2)).fingerprint)) {
            assert_eq!(world.join().unwrap(), alone);
        }
    });
}

/// Tout ce que la physique sait faire en même temps : cordes, charnières, formes composées,
/// rebonds, projectiles rapides, capteur, contacts signalés aux scripts.
fn everything(config: Physics3dConfig) -> (String, Vec<Signal>) {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, config).unwrap();
    engine.world.insert_resource(Signals::default());
    let mut id = 0;
    let mut spawn = |engine: &mut Engine, at: Vec3, body: RigidBody3d, c: Collider3d| {
        id += 1;
        let t = Transform3d::from_xyz(at.x, at.y, at.z);
        engine.world.spawn((EntityId(id), t, body, c)).id()
    };
    let cuboid = |x, y, z| ColliderShape3d::Box {
        half_extents: Vec3::new(x, y, z),
    };
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    let free = RigidBody3d::new(BodyKind::Dynamic);
    spawn(
        &mut engine,
        Vec3::new(0.0, -1.0, 0.0),
        fixed,
        Collider3d::new(cuboid(100.0, 1.0, 100.0)),
    );
    let sensor = Collider3d {
        sensor: true,
        ..Collider3d::new(cuboid(20.0, 0.5, 20.0))
    };
    spawn(&mut engine, Vec3::new(0.0, 4.0, 0.0), fixed, sensor);
    for i in 0..400 {
        let (x, y, z) = (i % 10, i / 100, i / 10 % 10);
        let at = Vec3::new(x as f32 * 1.1 - 5.0, 5.0 + y as f32 * 1.3, z as f32 * 1.1);
        let shape = match i % 4 {
            0 => ColliderShape3d::Sphere { radius: 0.4 },
            1 => ColliderShape3d::Cylinder {
                half_height: 0.3,
                radius: 0.35,
            },
            2 => ColliderShape3d::Compound {
                parts: [(0.2, 0.0), (-0.2, 0.2)]
                    .into_iter()
                    .map(|(x, y)| ShapePart3d {
                        shape: cuboid(0.2, 0.2, 0.3),
                        offset: Vec3::new(x, y, 0.0),
                        rotation: Vec3::ZERO,
                    })
                    .collect(),
            },
            _ => cuboid(0.4, 0.3, 0.3),
        };
        let c = Collider3d {
            restitution: (i % 3) as f32 * 0.4,
            ..Collider3d::new(shape)
        };
        spawn(&mut engine, at, free, c);
    }
    // Vingt chaînes de six maillons, pendues au-dessus du tas.
    for chain in 0..20 {
        let mut above = None;
        for link in 0..6 {
            let at = Vec3::new(chain as f32 * 0.7 - 7.0, 9.0 - link as f32 * 0.5, 4.0);
            let e = spawn(
                &mut engine,
                at + Vec3::X * link as f32 * 0.2,
                free,
                Collider3d::new(cuboid(0.1, 0.2, 0.1)),
            );
            let joint = if link % 2 == 0 {
                Joint3d {
                    length: Some(0.5),
                    // Le premier maillon pend du ciel.
                    to_anchor: above.is_none().then_some(at + Vec3::Y * 0.5),
                    ..Joint3d::new(JointKind::Rope, above)
                }
            } else {
                Joint3d::new(JointKind::Ball, above)
            };
            engine.world.entity_mut(e).insert(Joints3d::from(joint));
            above = Some(EntityId(engine.world.get::<EntityId>(e).unwrap().0));
        }
    }
    // Des balles à 300 m/s dans le tas.
    for i in 0..30 {
        let shot = RigidBody3d {
            velocity: Vec3::new(300.0, 0.0, 0.0),
            ..free
        };
        let at = Vec3::new(-60.0, 0.5 + (i % 5) as f32 * 0.5, (i % 10) as f32);
        let ball = Collider3d::new(ColliderShape3d::Sphere { radius: 0.05 });
        spawn(&mut engine, at - Vec3::X * i as f32, shot, ball);
    }
    let (mut signals, mut cursor) = (Vec::new(), 0);
    for _ in 0..80 {
        engine.tick();
        let queue = engine.world.resource::<Signals>();
        signals.extend(queue.since(cursor).0.cloned());
        cursor = queue.last_seq();
    }
    let warnings = engine.world.resource::<Physics3d>().warnings().to_vec();
    assert!(warnings.is_empty(), "{warnings:?}");
    let scene = scene_to_string(&mut engine.world, &engine.registry).unwrap();
    (scene, signals)
}

#[test]
fn joints_bullets_and_contact_events_do_not_depend_on_threads() {
    let one = everything(threads(1));
    assert!(one.1.len() > 200, "{} signaux", one.1.len());
    for n in [2, 3, 4, 0] {
        let many = everything(threads(n));
        assert!(many.0 == one.0, "état différent avec {n} fils");
        assert!(many.1 == one.1, "signaux différents avec {n} fils");
    }
}

#[test]
fn flat_physics_does_not_depend_on_threads() {
    let scene = |threads: usize| {
        let mut engine = Engine::new(20.0).unwrap();
        let config = PhysicsConfig {
            threads,
            ..PhysicsConfig::default()
        };
        install_physics(&mut engine, config).unwrap();
        common::spawn_bin(&mut engine, 700, 9);
        engine.run_ticks(80);
        scene_to_string(&mut engine.world, &engine.registry).unwrap()
    };
    let one = scene(1);
    for n in [2, 4, 0] {
        assert!(scene(n) == one, "état différent avec {n} fils");
    }
}

/// Des milliers de caisses au repos : ni simulées, ni relues, ni réécrites.
#[test]
fn sleeping_regions_cost_nothing() {
    let scene = |bodies| LoadScene {
        bodies,
        active: 0,
        warmup: 60,
        ticks: 20,
        ..LoadScene::default()
    };
    let few = run(&scene(500), &threads(0));
    let many = run(&scene(8000), &threads(0));
    for report in [&few, &many] {
        assert_eq!(report.active_bodies, 0);
        assert_eq!((report.synced, report.written_back), (0, 0));
        assert_eq!(report.threads_used, 1, "rien à répartir");
    }
    // La durée se lit, sans faire échouer le test sur une machine chargée.
    eprintln!("8000 corps endormis : {:.3} ms par tick", many.median_ms);
}

/// Budget dépassé : moins de sous-pas, choisis d'après le nombre de corps, jamais d'après
/// l'horloge.
#[test]
fn the_budget_reduces_substeps_and_replays_the_same() {
    let play = |full_detail_bodies: u32, threads: usize| {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, self::threads(threads)).unwrap();
        engine.world.spawn(PhysicsBudget {
            full_detail_bodies,
            ..PhysicsBudget::default()
        });
        let cube = |half| {
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::splat(half),
            })
        };
        engine
            .world
            .spawn((Transform3d::from_xyz(0.0, -50.0, 0.0), cube(50.0)));
        for i in 0..300 {
            let (x, y, z) = (i % 10, i / 100, i / 10 % 10);
            engine.world.spawn((
                EntityId(i as u64 + 1),
                Transform3d::from_xyz(x as f32 * 1.1, 1.0 + y as f32 * 1.2, z as f32 * 1.1),
                RigidBody3d::new(BodyKind::Dynamic),
                cube(0.5),
            ));
        }
        engine.run_ticks(15);
        let stats = engine.world.resource::<Physics3d>().stats();
        engine.run_ticks(45);
        let mut boxes = engine.world.query::<(&Transform3d, &RigidBody3d)>();
        for (t, _) in boxes.iter(&engine.world) {
            assert!(t.translation.y > 0.45, "caisse enfoncée : {t:?}");
        }
        let scene = scene_to_string(&mut engine.world, &engine.registry).unwrap();
        (stats.substeps, stats.reduced, scene)
    };
    let (full, reduced, _) = play(300, 1);
    assert_eq!((full, reduced), (3, false));
    assert_eq!(play(0, 1).0, 3, "0 : jamais de réduction");
    let (two, reduced, _) = play(200, 1);
    assert_eq!((two, reduced), (2, true));
    let (one, reduced, scene) = play(100, 1);
    assert_eq!((one, reduced), (1, true));
    assert!(play(100, 4).2 == scene, "le budget ne se rejoue pas");
}

/// Au-delà du budget, un seul sous-pas par tick : les piles se posent et s'endorment quand
/// même, ce qui ramène la scène sous son budget. Des contacts trop fermes pour ce rythme les
/// faisaient trembler sans fin.
#[test]
fn stacks_still_fall_asleep_over_budget() {
    let scene = LoadScene {
        bodies: 300,
        active: 0,
        warmup: 60,
        ticks: 1,
        ..LoadScene::default()
    };
    let config = Physics3dConfig {
        full_detail_bodies: 100,
        ..Physics3dConfig::default()
    };
    assert_eq!(run(&scene, &config).active_bodies, 0);
}

/// Des milliers de pierres anguleuses qui roulent sur un sol, dans quatre mondes à
/// la fois : le cas des pays de roche, où deux créations se figeaient l'une l'autre.
#[test]
fn stony_worlds_side_by_side_never_freeze() {
    let live = |seed: u32| {
        let mut world = World::new();
        let mut physics = Physics3d::default();
        for k in 0..6000_u32 {
            let at = Vec3::new(
                (k % 40) as f32,
                1.0 + (k / 1600) as f32,
                (k / 40 % 40) as f32,
            ) * 1.3;
            let points = (0..12_u32)
                .map(|p| {
                    let turn = (p * 7 + k * 3 + seed) as f32;
                    Vec3::new(turn.sin(), (turn * 1.7).cos() * 0.7, (turn * 2.3).sin()) * 0.5
                })
                .collect();
            world.spawn((
                Transform3d::from_xyz(at.x, at.y, at.z),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Convex { points }),
            ));
        }
        world.spawn((
            Transform3d::from_xyz(26.0, -1.0, 26.0),
            RigidBody3d::new(BodyKind::Fixed),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(40.0, 1.0, 40.0),
            }),
        ));
        for _ in 0..60 {
            physics.step(&mut world, 0.05, threads(4));
        }
    };
    let (done, wait) = std::sync::mpsc::channel();
    for seed in 0..4 {
        let done = done.clone();
        std::thread::spawn(move || {
            live(seed);
            let _ = done.send(());
        });
    }
    for _ in 0..4 {
        wait.recv_timeout(std::time::Duration::from_secs(120))
            .expect("un monde s'est figé");
    }
}

/// Les mêmes mondes lancés depuis les fils de calcul du moteur, plus nombreux que ces fils.
#[test]
fn worlds_stepped_from_the_engine_threads_never_freeze() {
    let scene = LoadScene {
        bodies: 900,
        active: 800,
        warmup: 5,
        ticks: 20,
        sounds: false,
    };
    let alone = run(&scene, &threads(1)).fingerprint;
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let seen = se_core::par_map(&[(); 24], 1, |_, ()| run(&scene, &threads(4)).fingerprint);
        let _ = done.send(seen);
    });
    let seen = wait
        .recv_timeout(std::time::Duration::from_secs(120))
        .expect("un monde s'est figé");
    assert!(seen.iter().all(|s| *s == alone), "{seen:?} pour {alone}");
}
