//! Phase 139 : foules naturelles (évitement anticipé, files d'attente, groupes).

#![allow(clippy::unwrap_used)]

use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::{EntityId, Signal, Signals, assign_ids};
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_nav::{
    CoverState, CrowdBodies, CrowdBody, CrowdSettings, NavAgent, NavConfig, NavCover, NavGroup,
    NavObstacle, NavQueue, NavQueueTicket, NavState, NavWorld, ObstacleShape, build_nav_world,
    install_nav,
};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig, install_physics3d};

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

/// Deux foules de `n` PNJ, face à face, qui échangent leurs places. `seed` change qui est
/// pressé et le décalage de chacun.
fn crossing(n: usize, width: f32, seed: usize) -> Engine {
    let mut engine = street(200.0, width);
    let rows = ((width - 1.2) / 0.9) as usize;
    for side in [-1.0_f32, 1.0] {
        for i in 0..n {
            let (row, line) = (i % rows, i / rows);
            let z = -(width - 1.2) / 2.0 + row as f32 * 0.9 + 0.3;
            // Marcheurs plus ou moins pressés, un peu décalés.
            let wobble = ((i * 7919 + seed * (i * i + 37)) % 100) as f32 / 100.0;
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
    let mut engine = crossing(500, 12.0, 0);
    let (time, min, stopped) = cross(&mut engine, 1000, 200);
    assert!(min > TOUCH, "chevauchement : {min} m");
    assert!(stopped < 20, "embouteillage : {stopped} PNJ arrêtés");
    // Au pas le plus lent, sans personne en face, le dernier mettrait 117 s.
    assert!(time < 145.0, "ils se gênent trop : {time} s");
}

#[test]
fn the_crossing_does_not_depend_on_who_stands_where() {
    for (seed, n, width) in [
        (1, 500, 12.0),
        (2, 500, 12.0),
        (3, 500, 14.0),
        (4, 150, 5.0),
    ] {
        let mut engine = crossing(n, width, seed);
        let (_, min, _) = cross(&mut engine, 2 * n as u64, 200);
        assert!(min > TOUCH, "placement {seed} : {min} m");
    }
}

#[test]
fn a_narrow_street_and_a_crossroads_flow_too() {
    // Deux fois plus de monde par mètre de large.
    let mut engine = crossing(150, 5.0, 0);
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

fn id_of(engine: &Engine, e: Entity) -> EntityId {
    *engine.world.get::<EntityId>(e).unwrap()
}

fn place(engine: &Engine, e: Entity) -> Vec2 {
    let t = engine.world.get::<Transform3d>(e).unwrap().translation;
    Vec2::new(t.x, t.z)
}

fn at(x: f32, z: f32) -> Transform3d {
    Transform3d {
        translation: Vec3::new(x, 0.0, z),
        ..Transform3d::default()
    }
}

/// Mur ou muret solide, dans la physique et le navmesh.
fn wall(engine: &mut Engine, x: f32, z: f32, half: Vec3) {
    let mut t = at(x, z);
    t.translation.y = half.y;
    let shape = ColliderShape3d::Box { half_extents: half };
    let footprint = NavObstacle {
        shape: ObstacleShape::Box {
            half_extents: [half.x, half.z],
        },
        height: 0.0,
    };
    engine.world.spawn((t, Collider3d::new(shape), footprint));
}

#[test]
fn a_queue_forms_advances_and_serves_in_order() {
    let mut engine = street(40.0, 20.0);
    engine.world.insert_resource(Signals::default());
    let shop = engine
        .world
        .spawn((
            at(0.0, -4.0),
            NavQueue {
                serve_s: 2.0,
                exit: Some(Vec3::new(15.0, 0.0, 0.0)),
                ..NavQueue::default()
            },
        ))
        .id();
    assign_ids(&mut engine.world, &engine.registry);
    let shop_id = id_of(&engine, shop);
    let people: Vec<Entity> = (0..8)
        .map(|i| {
            let from = Vec2::new(-6.0 - i as f32 * 1.5, 6.0);
            let e = walker(&mut engine, from, from, 1.4);
            engine
                .world
                .entity_mut(e)
                .insert(NavQueueTicket::new(shop_id));
            e
        })
        .collect();
    assign_ids(&mut engine.world, &engine.registry);
    let mut longest = 0;
    let mut tidy = false;
    let mut min = f32::MAX;
    for _ in 0..20 * 60 {
        engine.tick();
        min = min.min(closest(&spots(&mut engine)));
        let mut line: Vec<(u32, Vec2)> = people
            .iter()
            .filter_map(|e| {
                let t = engine.world.get::<NavQueueTicket>(*e)?;
                Some((t.place?, place(&engine, *e)))
            })
            .collect();
        line.sort_by_key(|l| l.0);
        longest = longest.max(line.len());
        // Rangés derrière le guichet, à 1,1 m les uns des autres.
        tidy |= line.len() >= 4
            && line.iter().enumerate().all(|(i, (rank, p))| {
                *rank == i as u32 && p.distance(Vec2::new(0.0, -4.0 + 1.1 * i as f32)) < 0.6
            });
    }
    let served: Vec<EntityId> = engine
        .world
        .resource::<Signals>()
        .since(0)
        .0
        .filter_map(|s| match s {
            Signal::Served { queue, entity } if *queue == shop_id => Some(*entity),
            _ => None,
        })
        .collect();
    println!(
        "file de {longest}, {} servis, écart minimal {min:.2}",
        served.len()
    );
    let order: Vec<EntityId> = people.iter().map(|e| id_of(&engine, *e)).collect();
    assert_eq!(served, order, "le premier arrivé est servi le premier");
    assert!(longest >= 4 && tidy, "une vraie file se forme ({longest})");
    assert!(min > TOUCH, "ils se bousculent : {min}");
    assert_eq!(engine.world.get::<NavQueue>(shop).unwrap().served, 8);
    for e in &people {
        assert!(engine.world.get::<NavQueueTicket>(*e).is_none());
        assert!(
            place(&engine, *e).distance(Vec2::new(15.0, 0.0)) < 4.0,
            "sorti"
        );
        assert!((engine.world.get::<NavAgent>(*e).unwrap().arrive_radius - 0.6).abs() < 1e-3);
    }
}

#[test]
fn a_family_stays_together_through_a_narrow_gate() {
    let mut engine = street(80.0, 20.0);
    // Un passage de 1,6 m au milieu de la rue.
    for side in [-1.0, 1.0] {
        wall(&mut engine, 0.0, side * 5.8, Vec3::new(0.5, 1.5, 5.0));
    }
    let family: Vec<Entity> = (0..5)
        .map(|i| {
            let from = Vec2::new(-30.0 - (i % 2) as f32, i as f32 - 2.0);
            walker(
                &mut engine,
                from,
                Vec2::new(30.0, 0.0),
                1.3 + 0.1 * i as f32,
            )
        })
        .collect();
    assign_ids(&mut engine.world, &engine.registry);
    let leader = id_of(&engine, family[0]);
    for e in &family {
        engine.world.entity_mut(*e).insert(NavGroup::new(leader));
    }
    let (mut spread, mut min, mut abreast, mut ticks) = (0.0_f32, f32::MAX, 0, 0);
    while ticks < 20 * 90 && place(&engine, family[0]).distance(Vec2::new(30.0, 0.0)) > 0.7 {
        engine.tick();
        ticks += 1;
        let p: Vec<Vec2> = family.iter().map(|e| place(&engine, *e)).collect();
        spread = p[1..].iter().fold(spread, |m, q| m.max(q.distance(p[0])));
        min = min.min(closest(&p));
        // Trois de front dans la rue large.
        if (p[0].x + 15.0).abs() < 2.0 {
            abreast = abreast.max(p.iter().filter(|q| (q.x - p[0].x).abs() < 0.6).count());
        }
    }
    println!(
        "trajet {:.0} s, écartement {spread:.1} m, {abreast} de front, écart {min:.2}",
        ticks as f32 / 20.0
    );
    assert!(ticks < 20 * 75, "ils traînent : {ticks} ticks");
    assert!(spread < 7.0, "la famille se disperse : {spread} m");
    assert!(abreast >= 3, "de front : {abreast}");
    assert!(min > TOUCH, "ils se marchent dessus : {min}");

    // Le chef disparaît : un autre prend la tête et finit le trajet.
    engine
        .world
        .get_mut::<NavAgent>(family[0])
        .unwrap()
        .destination = Some(Vec3::new(-30.0, 0.0, 0.0));
    engine.run_ticks(200);
    engine.world.despawn(family[0]);
    engine.run_ticks(20 * 60);
    for e in &family[1..] {
        let d = place(&engine, *e).distance(Vec2::new(-30.0, 0.0));
        assert!(d < 5.0, "à {d} m du but");
    }
}

#[test]
fn a_shooter_takes_cover_peeks_and_moves_when_flanked() {
    let mut engine = street(60.0, 60.0);
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    // Un muret et un grand mur entre le tireur et ses poursuivants.
    wall(&mut engine, 5.0, 0.0, Vec3::new(0.3, 0.6, 2.0));
    wall(&mut engine, 5.0, 12.0, Vec3::new(0.3, 1.5, 2.0));
    let enemy = engine.world.spawn(at(-10.0, 0.0)).id();
    let shooters: Vec<Entity> = [1.0, 10.0]
        .into_iter()
        .map(|z| {
            let p = Vec2::new(8.0, z);
            walker(&mut engine, p, p, 3.0)
        })
        .collect();
    assign_ids(&mut engine.world, &engine.registry);
    let enemy_id = id_of(&engine, enemy);
    for e in &shooters {
        engine.world.entity_mut(*e).insert(NavCover {
            threats: vec![enemy_id],
            ..NavCover::default()
        });
    }
    let mut states: Vec<Vec<CoverState>> = vec![Vec::new(); 2];
    for _ in 0..20 * 12 {
        engine.tick();
        for (e, log) in shooters.iter().zip(&mut states) {
            let c = engine.world.get::<NavCover>(*e).unwrap();
            if log.last() != Some(&c.state) {
                log.push(c.state);
            }
        }
    }
    println!("{states:?}");
    let spot = |engine: &Engine, e: Entity| engine.world.get::<NavCover>(e).unwrap().spot.unwrap();
    for (e, log) in shooters.iter().zip(&states) {
        assert!(log.contains(&CoverState::Hidden) && log.contains(&CoverState::Peeking));
        assert!(
            spot(&engine, *e).x > 5.3,
            "derrière le mur : {}",
            spot(&engine, *e)
        );
    }
    assert_ne!(spot(&engine, shooters[0]), spot(&engine, shooters[1]));
    // L'adversaire contourne : ils changent de côté.
    engine
        .world
        .get_mut::<Transform3d>(enemy)
        .unwrap()
        .translation = Vec3::new(20.0, 0.0, 6.0);
    engine.run_ticks(20 * 10);
    for e in &shooters {
        assert!(
            spot(&engine, *e).x < 4.7,
            "de l'autre côté : {}",
            spot(&engine, *e)
        );
        assert!(place(&engine, *e).x < 5.2);
    }
    // Plus personne à craindre.
    engine.world.despawn(enemy);
    engine.run_ticks(5);
    let c = engine.world.get::<NavCover>(shooters[0]).unwrap();
    assert_eq!((c.state, c.spot), (CoverState::Safe, None));
}

#[test]
fn people_standing_step_aside_for_someone_stuck() {
    let mut engine = street(40.0, 8.0);
    // Une rangée de badauds barre toute la rue, à 90 cm les uns des autres : 40 cm entre deux corps.
    let idle: Vec<Entity> = (0..9)
        .map(|i| {
            let e = walker(
                &mut engine,
                Vec2::new(0.0, -3.6 + i as f32 * 0.9),
                Vec2::ZERO,
                1.4,
            );
            engine.world.get_mut::<NavAgent>(e).unwrap().destination = None;
            e
        })
        .collect();
    let hurried = walker(
        &mut engine,
        Vec2::new(-10.0, 0.1),
        Vec2::new(10.0, 0.0),
        1.4,
    );
    assign_ids(&mut engine.world, &engine.registry);
    let before: Vec<Vec2> = idle.iter().map(|e| place(&engine, *e)).collect();
    let (time, min, _) = cross(&mut engine, 1, 40);
    assert!(engine.world.get_entity(hurried).is_err(), "passé");
    assert!(time < 25.0 && min > TOUCH, "{time} s, écart {min} m");
    let moved = idle
        .iter()
        .zip(&before)
        .map(|(e, p)| place(&engine, *e).distance(*p))
        .fold(0.0_f32, f32::max);
    assert!(
        moved < 1.5,
        "ils ne s'éloignent pas de leur place : {moved} m"
    );
}

/// Un joueur debout parmi des gens arrêtés n'est pas un agent : on le contourne, sans plus.
#[test]
fn a_player_among_people_who_step_aside_is_only_an_obstacle() {
    let mut engine = street(40.0, 8.0);
    // La même rangée de badauds, un joueur glissé entre deux d'entre eux.
    for i in 0..9 {
        engine
            .world
            .spawn((at(0.0, -3.6 + i as f32 * 0.9), NavAgent::default()));
    }
    walker(
        &mut engine,
        Vec2::new(-10.0, 0.1),
        Vec2::new(10.0, 0.0),
        1.4,
    );
    engine.world.insert_resource(CrowdBodies(vec![CrowdBody {
        id: 900,
        position: Vec3::new(0.0, 0.0, 0.45),
        velocity: Vec2::ZERO,
        radius: 0.25,
    }]));
    assign_ids(&mut engine.world, &engine.registry);
    let (time, ..) = cross(&mut engine, 1, 40);
    assert!(time < 25.0, "{time} s");
}

#[test]
fn a_wall_known_only_by_physics_is_a_cover() {
    let mut engine = street(60.0, 60.0);
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    let mut t = at(-14.0, 20.0);
    t.translation.y = 1.5;
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::new(0.3, 1.5, 3.0),
    };
    engine.world.spawn((t, Collider3d::new(shape)));
    assign_ids(&mut engine.world, &engine.registry);
    engine.run_ticks(2);
    let nav = engine.world.resource::<NavWorld>();
    let physics = engine.world.resource::<se_physics::Physics3d>();
    let from = Vec3::new(-20.0, 0.0, 20.0);
    let enemy = Vec3::new(0.0, 0.0, 20.0);
    let found = se_nav::find_cover(physics, &nav.mesh, from, &[enemy], 20.0, &[]).unwrap();
    assert!(found.position.x < -14.3 && !found.low, "{found:?}");
    assert!(found.peek.is_some());
}

/// Ceux qui arrivent restent sur place, au milieu du passage de ceux qui viennent d'en face.
#[test]
fn a_crowd_that_stays_where_it_arrives_lets_the_others_through() {
    let mut engine = street(200.0, 12.0);
    let mut seed = 12_345_u64;
    let mut between = move |a: f32, b: f32| {
        seed =
            (seed.wrapping_mul(6_364_136_223_846_793_005)).wrapping_add(1_442_695_040_888_963_407);
        a + (b - a) * ((seed >> 40) as f32 / (1_u64 << 24) as f32)
    };
    for side in [-1.0_f32, 1.0] {
        for _ in 0..500 {
            let from = Vec2::new(side * between(8.0, 60.0), between(-5.0, 5.0));
            let to = Vec2::new(-side * 75.0 + between(-22.0, 22.0), between(-5.0, 5.0));
            walker(&mut engine, from, to, between(1.2, 1.6));
        }
    }
    assign_ids(&mut engine.world, &engine.registry);
    let mut seconds = 0;
    while seconds < 300 && engine.world.resource::<NavWorld>().stats.arrivals < 1000 {
        engine.run_ticks(20);
        seconds += 1;
    }
    let stats = engine.world.resource::<NavWorld>().stats;
    let min = closest(&spots(&mut engine));
    println!(
        "{} arrivés en {seconds} s, {} abandons, écart {min:.3} m",
        stats.arrivals, stats.gave_up
    );
    assert_eq!(stats.arrivals, 1000, "tout le monde arrive");
    // Plus de cent quand personne ne s'écartait.
    assert!(stats.gave_up < 20, "{} blocages de 10 s", stats.gave_up);
    assert!(min > TOUCH, "chevauchement : {min} m");
}
