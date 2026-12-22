//! LOD de simulation (phase 99) : un PNJ lointain, simulé à 1 Hz avec rattrapage, arrive
//! au même endroit qu'à pleine fréquence.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_command::EntityId;
use se_core::{Engine, SimLod, SimLodConfig, SimViewer};
use se_ecs::Transform3d;
use se_nav::{
    CrowdSettings, NavAgent, NavConfig, NavMode, NavObstacle, NavState, ObstacleShape,
    build_nav_world, install_nav,
};

/// Deux blocs de bâtiments séparés par une rue (x de 46 à 54).
const BLOCKS: [([f32; 2], [f32; 2]); 4] = [
    ([25.0, 25.0], [20.0, 20.0]),
    ([75.0, 25.0], [20.0, 20.0]),
    ([25.0, 75.0], [20.0, 20.0]),
    ([75.0, 75.0], [20.0, 20.0]),
];

struct Run {
    /// Position à chaque tick.
    track: Vec<Vec3>,
    /// Tick d'arrivée.
    arrived: Option<usize>,
    /// Ticks où l'agent a été simulé.
    simulated: usize,
}

fn run(mode: NavMode, lod: bool, ticks: usize) -> Run {
    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    for (i, (c, h)) in BLOCKS.into_iter().enumerate() {
        engine.world.spawn((
            EntityId(100 + i as u64),
            Transform3d::from_xyz(c[0], 0.0, c[1]),
            NavObstacle {
                shape: ObstacleShape::Box { half_extents: h },
                height: 0.0,
            },
        ));
    }
    let config = NavConfig {
        min: [0.0, 0.0],
        max: [100.0, 100.0],
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    let agent = engine
        .world
        .spawn((
            EntityId(1),
            Transform3d::from_xyz(6.0, 0.0, 50.0),
            NavAgent {
                destination: Some(Vec3::new(50.0, 0.0, 94.0)),
                mode,
                ..NavAgent::default()
            },
        ))
        .id();
    if lod {
        engine.world.insert_resource(SimLodConfig::default());
        engine.world.entity_mut(agent).insert(SimLod::with_phase(1));
        // Joueur à ~500 m : l'agent tourne à 1 Hz.
        engine.world.spawn((
            SimViewer::default(),
            Transform3d::from_xyz(-450.0, 0.0, 50.0),
        ));
    }
    let mut out = Run {
        track: Vec::new(),
        arrived: None,
        simulated: 0,
    };
    for tick in 0..ticks {
        engine.tick();
        let e = engine.world.entity(agent);
        out.track.push(e.get::<Transform3d>().unwrap().translation);
        out.simulated += usize::from(e.get::<SimLod>().is_none_or(|l| l.ticks() > 0));
        let a = e.get::<NavAgent>().unwrap();
        if out.arrived.is_none() && a.state == NavState::Arrived {
            out.arrived = Some(tick);
        }
    }
    out
}

fn check(mode: NavMode) {
    let full = run(mode, false, 2600);
    let lod = run(mode, true, 2600);
    let (Some(a), Some(b)) = (full.arrived, lod.arrived) else {
        panic!(
            "arrivées : {:?} / {:?} {:?} {:?}",
            full.arrived,
            lod.arrived,
            full.track.last(),
            full.track.get(100)
        );
    };
    let end_full = *full.track.last().unwrap();
    let end_lod = *lod.track.last().unwrap();
    // Même point d'arrivée (rayon d'arrivée : 1 m) et à peu près au même moment.
    assert!(end_full.distance(end_lod) < 1.5, "{end_full} / {end_lod}");
    assert!(
        (a as i64 - b as i64).abs() <= 40,
        "arrivée au tick {a} / {b}"
    );
    // En route, l'agent lointain n'a jamais plus d'une seconde de marche d'écart.
    for t in (0..a.min(b)).step_by(20) {
        let d = full.track[t].distance(lod.track[t]);
        assert!(d < 3.0, "tick {t} : écart {d} m");
    }
    // Et il a coûté vingt fois moins de passages.
    assert!(
        lod.simulated * 15 < full.simulated,
        "{} / {}",
        lod.simulated,
        full.simulated
    );
}

#[test]
fn far_path_agent_reaches_the_same_place_at_one_hz() {
    check(NavMode::Path);
}

#[test]
fn far_flow_agent_reaches_the_same_place_at_one_hz() {
    check(NavMode::Flow);
}
