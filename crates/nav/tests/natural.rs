//! Phase 139 : foules naturelles (évitement anticipé, files d'attente, groupes).

#![allow(clippy::unwrap_used)]

use std::time::Instant;

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use se_command::{EntityId, assign_ids};
use se_core::Engine;
use se_ecs::Transform3d;
use se_nav::{
    CrowdSettings, NavAgent, NavConfig, NavState, NavWorld, build_nav_world, install_nav,
};

/// Rue de `length` × `width` m le long de X, sans rien d'autre.
fn street(length: f32, width: f32) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    let config = NavConfig {
        min: [-length / 2.0, -width / 2.0],
        max: [length / 2.0, width / 2.0],
        cell_size: 0.25,
        agent_radius: 0.3,
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    engine
}

fn walker(engine: &mut Engine, from: Vec2, to: Vec2, speed: f32) -> Entity {
    let agent = NavAgent {
        destination: Some(Vec3::new(to.x, 0.0, to.y)),
        speed,
        arrive_radius: 0.6,
        ..NavAgent::default()
    };
    let at = Transform3d {
        translation: Vec3::new(from.x, 0.0, from.y),
        ..Transform3d::default()
    };
    engine.world.spawn((at, agent)).id()
}

fn spots(engine: &mut Engine) -> Vec<Vec2> {
    let mut q = engine.world.query::<(&EntityId, &Transform3d, &NavAgent)>();
    let mut all: Vec<_> = q
        .iter(&engine.world)
        .map(|(id, t, _)| (id.0, Vec2::new(t.translation.x, t.translation.z)))
        .collect();
    all.sort_by_key(|a| a.0);
    all.into_iter().map(|(_, p)| p).collect()
}

/// Plus petite distance entre deux corps.
fn closest(spots: &[Vec2]) -> f32 {
    let mut order: Vec<Vec2> = spots.to_vec();
    order.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut min = f32::MAX;
    for (i, a) in order.iter().enumerate() {
        for b in order[i + 1..].iter().take_while(|b| b.x - a.x < 1.0) {
            min = min.min(a.distance(*b));
        }
    }
    min
}

/// Deux foules de `n` PNJ, face à face, qui échangent leurs places.
fn crossing(n: usize, width: f32) -> Engine {
    let mut engine = street(200.0, width);
    let rows = ((width - 1.2) / 0.9) as usize;
    for side in [-1.0_f32, 1.0] {
        for i in 0..n {
            let (row, line) = (i % rows, i / rows);
            let z = -(width - 1.2) / 2.0 + row as f32 * 0.9 + 0.3;
            // Marcheurs plus ou moins pressés, un peu décalés.
            let wobble = ((i * 7919) % 100) as f32 / 100.0;
            let x = side * (10.0 + line as f32 * 0.9 + wobble * 0.3);
            walker(
                &mut engine,
                Vec2::new(x, z),
                Vec2::new(-side * 90.0, z),
                1.2 + wobble * 0.4,
            );
        }
    }
    assign_ids(&mut engine.world, &engine.registry);
    engine
}

/// Arrivés au bout de la rue, ils la quittent.
fn leave_when_arrived(engine: &mut Engine) {
    let mut q = engine.world.query::<(Entity, &NavAgent)>();
    let gone: Vec<Entity> = q
        .iter(&engine.world)
        .filter(|(_, a)| a.state == NavState::Arrived)
        .map(|(e, _)| e)
        .collect();
    for e in gone {
        engine.world.despawn(e);
    }
}

/// Fait avancer jusqu'à ce que `n` PNJ soient passés : `(secondes, écart minimal, arrêtés)`.
fn cross(engine: &mut Engine, n: u64, seconds: u32) -> (f32, f32, usize) {
    let (mut min, mut stopped, mut total, mut slowest) = (f32::MAX, 0, 0.0, 0.0_f32);
    let mut ticks = 0;
    while ticks < seconds * 20 && engine.world.resource::<NavWorld>().stats.arrivals < n {
        let t = Instant::now();
        engine.tick();
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        total += ms;
        slowest = slowest.max(ms);
        ticks += 1;
        leave_when_arrived(engine);
        min = min.min(closest(&spots(engine)));
        let mut q = engine.world.query::<&NavAgent>();
        let now = q.iter(&engine.world).filter(|a| a.stuck_ticks > 20);
        stopped = stopped.max(now.count());
    }
    let stats = engine.world.resource::<NavWorld>().stats;
    println!(
        "{} passés en {:.0} s : écart minimal {min:.3} m, {stopped} arrêtés au plus, {} abandons, {:.2} ms par tick (pire {slowest:.1})",
        stats.arrivals,
        ticks as f32 / 20.0,
        stats.gave_up,
        total / ticks as f32,
    );
    assert_eq!(stats.arrivals, n, "tout le monde passe");
    assert_eq!(stats.gave_up, 0, "personne n'abandonne");
    (ticks as f32 / 20.0, min, stopped)
}

/// Corps de 25 cm de rayon : 50 cm entre deux centres, 3 cm de contact d'épaules admis.
const TOUCH: f32 = 0.47;

#[test]
fn two_crowds_of_500_cross_in_a_street() {
    let mut engine = crossing(500, 12.0);
    let (time, min, stopped) = cross(&mut engine, 1000, 200);
    assert!(min > TOUCH, "chevauchement : {min} m");
    assert!(stopped < 20, "embouteillage : {stopped} PNJ arrêtés");
    // Au pas le plus lent, sans personne en face, le dernier mettrait 117 s.
    assert!(time < 145.0, "ils se gênent trop : {time} s");
}

#[test]
fn a_narrow_street_and_a_crossroads_flow_too() {
    // Deux fois plus de monde par mètre de large.
    let mut engine = crossing(150, 5.0);
    let (_, min, _) = cross(&mut engine, 300, 200);
    assert!(min > TOUCH, "rue étroite : {min} m");

    // Quatre flux qui se coupent au milieu d'une place.
    let mut engine = street(100.0, 100.0);
    for i in 0..400 {
        let along = Vec2::from_angle((i % 4) as f32 * std::f32::consts::FRAC_PI_2);
        let (row, line) = ((i / 4) % 8, i / 32);
        let from = -along * (10.0 + line as f32) + along.perp() * (row as f32 - 3.5) * 0.9;
        walker(&mut engine, from, from + along * 55.0, 1.4);
    }
    assign_ids(&mut engine.world, &engine.registry);
    let (_, min, _) = cross(&mut engine, 400, 120);
    assert!(min > TOUCH, "carrefour : {min} m");
}
