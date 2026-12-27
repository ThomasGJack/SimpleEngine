//! **Validation phase 137** : 100 PNJ rejoignent le 5e étage d'un immeuble par l'escalier et
//! l'ascenseur, sans traverser un mur ni une dalle ; même résultat à chaque fois.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{
    AgentSize, CrowdSettings, LinkMask, NavAgent, NavConfig, NavDoor, NavLinkKind, NavState,
    NavWorld, build_nav_world_sizes, install_nav,
};
use se_populate::{Tower, TowerParams};

fn config() -> NavConfig {
    NavConfig {
        cell_size: 0.25,
        agent_radius: 0.3,
        min: [-20.0, -24.0],
        max: [20.0, 14.0],
        ..NavConfig::default()
    }
}

fn tower_world(params: TowerParams, sizes: &[AgentSize]) -> (Engine, Tower) {
    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    let tower = Tower::generate(params).unwrap();
    for part in &tower.parts {
        let c: SerializedComponents = part
            .components("models/building/cube.glb")
            .into_iter()
            .collect();
        spawn(&mut engine, c);
    }
    build_nav_world_sizes(&mut engine.world, config(), sizes, CrowdSettings::default()).unwrap();
    (engine, tower)
}

fn spawn(engine: &mut Engine, components: SerializedComponents) -> u64 {
    let mut history = se_command::CommandHistory::default();
    history
        .execute(
            &mut engine.world,
            &engine.registry,
            se_command::CommandSource::Engine,
            se_command::Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )
        .unwrap()
        .entity
        .unwrap()
        .0
}

fn agent(engine: &mut Engine, at: Vec3, agent: &NavAgent) -> u64 {
    let c = serde_json::json!({"Transform3d": {"translation": at}, "NavAgent": agent});
    spawn(engine, serde_json::from_value(c).unwrap())
}

fn agents(engine: &mut Engine) -> Vec<(u64, Vec3, NavAgent)> {
    let mut q = engine.world.query::<(&EntityId, &Transform3d, &NavAgent)>();
    let mut v: Vec<_> = q
        .iter(&engine.world)
        .map(|(id, t, a)| (id.0, t.translation, a.clone()))
        .collect();
    v.sort_by_key(|(id, _, _)| *id);
    v
}

#[test]
fn stairs_and_elevator_link_every_floor() {
    let (engine, tower) = tower_world(TowerParams::default(), &[]);
    let mesh = &engine.world.resource::<NavWorld>().mesh;
    println!(
        "{:?} ; passages perdus : {:?}",
        mesh.stats(),
        mesh.broken_links().len()
    );
    assert!(mesh.broken_links().is_empty(), "{:?}", mesh.broken_links());
    let street = Vec3::new(0.0, 0.0, -20.0);
    for floor in 0..=5 {
        let to = tower.room(floor);
        let walk = mesh.find_path_3d(street, to, LinkMask::NONE).unwrap();
        assert!((walk.heights.last().unwrap() - to.y).abs() < 0.05);
        println!(
            "étage {floor} : {:.0} m, coût {:.0}",
            walk.length(),
            walk.cost
        );
        // Le chemin se marche de bout en bout.
        let (mut y, mut p) = (walk.heights[0], walk.points[0]);
        for q in &walk.points[1..] {
            let n = (p.distance(*q) / 0.05).ceil().max(1.0) as usize;
            for i in 1..=n {
                let at = p.lerp(*q, i as f32 / n as f32);
                y = mesh
                    .walk(y, at)
                    .unwrap_or_else(|| panic!("étage {floor} : bloqué en {at} à {y:.2} m"));
            }
            p = *q;
        }
        assert!((y - to.y).abs() < 0.05, "{y} / {}", to.y);
        if floor > 1 {
            let ride = mesh.find_path_3d(street, to, LinkMask::ALL).unwrap();
            assert_eq!(ride.links.len(), 1, "{:?}", ride.links);
            assert_eq!(ride.links[0].link.kind, NavLinkKind::Elevator);
        }
    }
}

struct Trip {
    ticks: usize,
    by_lift: usize,
    by_stairs: usize,
    positions: Vec<Vec3>,
}

fn hundred_to_fifth_floor() -> Trip {
    let (mut engine, tower) = tower_world(TowerParams::default(), &[]);
    let (room, half) = (tower.room(5), tower.room_half());
    for i in 0..100 {
        let (col, row) = ((i % 10) as f32, (i / 10) as f32);
        let start = Vec3::new(col - 4.5, 0.0, -21.0 + row);
        let goal = room
            + Vec3::new(
                (col / 9.0 * 2.0 - 1.0) * half.x,
                0.0,
                (row / 9.0 * 2.0 - 1.0) * half.y,
            );
        agent(
            &mut engine,
            start,
            &NavAgent {
                destination: Some(goal),
                arrive_radius: 0.6,
                speed: 1.2 + 0.05 * (i % 7) as f32,
                ..NavAgent::default()
            },
        );
    }
    let slabs: Vec<(Vec3, Vec3)> = tower
        .parts
        .iter()
        .filter(|p| p.name.contains("dalle") || p.name.contains("mur"))
        .map(|p| (p.center - p.size * 0.5, p.center + p.size * 0.5))
        .collect();
    let mut riders = BTreeSet::new();
    let mut ticks = 0;
    let mut last: BTreeMap<u64, Vec3> = BTreeMap::new();
    for t in 0..12_000 {
        engine.tick();
        let now = agents(&mut engine);
        for (id, p, a) in &now {
            if a.state == NavState::Riding {
                riders.insert(*id);
            }
            // Le bassin (1 m au-dessus des pieds) n'est jamais dans une dalle ou un mur.
            let c = *p + Vec3::Y;
            assert!(
                !slabs
                    .iter()
                    .any(|(lo, hi)| c.cmpgt(*lo).all() && c.cmplt(*hi).all()),
                "PNJ {id} dans un mur : {p} ({:?})",
                a.state
            );
            if let Some(q) = last.insert(*id, *p) {
                assert!(p.distance(q) < 0.5, "PNJ {id} téléporté de {q} à {p}");
            }
        }
        let done = now.iter().filter(|(_, _, a)| a.arrivals > 0).count();
        if t % 1000 == 0 {
            println!(
                "tick {t} : {done} arrivés, {} par l'ascenseur",
                riders.len()
            );
        }
        if done == 100 {
            ticks = t;
            break;
        }
    }
    let end = agents(&mut engine);
    let late: Vec<_> = end
        .iter()
        .filter(|(_, _, a)| a.arrivals == 0)
        .take(5)
        .collect();
    assert!(ticks > 0, "pas tous arrivés : {late:?}");
    for (id, p, _) in &end {
        assert!(
            (p.y - room.y).abs() < 0.1,
            "PNJ {id} au mauvais étage : {p}"
        );
    }
    Trip {
        ticks,
        by_lift: riders.len(),
        by_stairs: 100 - riders.len(),
        positions: end.into_iter().map(|(_, p, _)| p).collect(),
    }
}

#[test]
fn hundred_npcs_reach_fifth_floor_by_stairs_and_elevator() {
    let a = hundred_to_fifth_floor();
    println!(
        "{} s : {} par l'ascenseur, {} par l'escalier",
        a.ticks / 20,
        a.by_lift,
        a.by_stairs
    );
    assert!(a.by_lift >= 16, "{}", a.by_lift);
    assert!(a.by_stairs >= 16, "{}", a.by_stairs);
    assert_eq!(a.positions, hundred_to_fifth_floor().positions);
}

#[test]
fn locked_door_is_a_wall_and_big_agents_stay_out() {
    let big = AgentSize {
        name: "colosse".into(),
        radius: 1.2,
        height: 2.6,
        ..AgentSize::default()
    };
    let params = TowerParams::default();
    let (mut engine, tower) = tower_world(params, &[big]);
    let street = Vec3::new(0.0, 0.0, -20.0);
    let hall = tower.room(0);
    {
        let nav = engine.world.resource::<NavWorld>();
        assert!(nav.mesh.find_path_3d(street, hall, LinkMask::ALL).is_ok());
        let wide = nav.mesh_for("colosse").unwrap();
        assert!(
            wide.find_path_3d(street, hall, LinkMask::ALL).is_err(),
            "1,2 m de rayon ne passe pas une porte de 1,8 m"
        );
        assert!(
            wide.find_path_3d(street, Vec3::new(15.0, 0.0, -20.0), LinkMask::ALL)
                .is_ok()
        );
    }
    // Entrée verrouillée : le hall devient inaccessible, puis redevient accessible.
    for locked in [true, false] {
        let mut q = engine.world.query::<&mut NavDoor>();
        for mut door in q.iter_mut(&mut engine.world) {
            if (door.half_extents.x - 0.9).abs() < 1e-3 {
                door.locked = locked;
            }
        }
        engine.tick();
        let nav = engine.world.resource::<NavWorld>();
        let found = nav.mesh.find_path_3d(street, hall, LinkMask::ALL);
        assert_eq!(found.is_err(), locked, "{found:?}");
    }
}

#[test]
fn goal_on_same_spot_but_other_floor_is_not_reached_from_below() {
    let (mut engine, tower) = tower_world(
        TowerParams {
            elevator: false,
            ..TowerParams::default()
        },
        &[],
    );
    let id = agent(
        &mut engine,
        tower.world(Vec2::new(0.0, -2.0), 1),
        &NavAgent {
            destination: Some(tower.world(Vec2::new(0.0, -2.0), 2)),
            ..NavAgent::default()
        },
    );
    engine.run_ticks(20);
    let state = agents(&mut engine);
    assert_eq!(state[0].0, id);
    assert_eq!(state[0].2.arrivals, 0, "{state:?}");
    engine.run_ticks(1200);
    let state = agents(&mut engine);
    assert_eq!(state[0].2.arrivals, 1, "{state:?}");
    assert!((state[0].1.y - tower.floor_y(2)).abs() < 0.05);
}

/// Une foule peut pousser quelqu'un hors de sa volée d'escalier. Un tour d'escalier monte de
/// deux étages : la même volée, deux étages plus bas, n'est plus sur son chemin.
#[test]
fn pushed_to_another_floor_finds_the_way_again() {
    let (mut engine, tower) = tower_world(
        TowerParams {
            elevator: false,
            ..TowerParams::default()
        },
        &[],
    );
    let goal = tower.room(5);
    let id = agent(
        &mut engine,
        tower.room(1),
        &NavAgent {
            destination: Some(goal),
            ..NavAgent::default()
        },
    );
    let mut pushed = false;
    for _ in 0..4000 {
        engine.tick();
        let mut q = engine
            .world
            .query::<(&EntityId, &mut Transform3d, &NavAgent)>();
        let (_, mut at, a) = q
            .iter_mut(&mut engine.world)
            .find(|(i, _, _)| i.0 == id)
            .unwrap();
        if a.arrivals > 0 {
            break;
        }
        let off = at.translation - goal;
        assert!(
            !pushed || off.y.abs() < 1.2 || Vec2::new(off.x, off.z).length() > 1.0,
            "arrêté au mauvais étage, sous son but : {}",
            at.translation
        );
        if !pushed && at.translation.y > tower.floor_y(3) + 1.0 {
            at.translation.y -= tower.floor_y(2) - tower.floor_y(0);
            pushed = true;
        }
    }
    assert!(pushed, "jamais monté au-dessus du 3e étage");
    let (_, at, a) = &agents(&mut engine)[0];
    assert_eq!(a.arrivals, 1, "{at} {a:?}");
    assert!((at.y - goal.y).abs() < 0.1, "{at} / {goal}");
}

#[test]
fn a_crowd_taking_stairs_and_elevator_replays_identically() {
    let (mut engine, tower) = tower_world(TowerParams::default(), &[]);
    for i in 0..30 {
        let at = Vec3::new((i % 6) as f32 - 2.5, 0.0, -12.0 - (i / 6) as f32);
        let to = tower.room(2 + i % 4) + Vec3::X * ((i % 6) as f32 - 2.5);
        agent(
            &mut engine,
            at,
            &NavAgent {
                destination: Some(to),
                ..NavAgent::default()
            },
        );
    }
    // L'enregistrement commence en pleine montée : cabine et traversées en cours.
    for _ in 0..400 {
        engine.tick();
    }
    engine.start_recording(2000, 1).unwrap();
    for _ in 0..300 {
        engine.tick();
    }
    let session = engine.stop_recording().unwrap();
    let report = engine
        .replay_session(&session, se_core::ReplayOptions::default())
        .unwrap();
    assert!(report.identical, "{report:?}");
}
