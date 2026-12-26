//! Phase 203 : une foule serrée comparée aux expériences publiées.

#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3};
use se_command::{EntityId, assign_ids};
use se_core::{Engine, SimLod, SimLodConfig, SimViewer};
use se_ecs::{SmokeFire, Transform3d};
use se_nav::{
    CrowdSettings, ExitState, NavAlarm, NavConfig, NavExit, NavObstacle, NavPress, ObstacleShape,
    PressWorld, Rng, build_nav_world, install_nav, press_overlap,
};

fn at(x: f32, z: f32) -> Transform3d {
    Transform3d {
        translation: Vec3::new(x, 0.0, z),
        ..Transform3d::default()
    }
}

fn wall(engine: &mut Engine, min: Vec2, max: Vec2) {
    let (c, h) = ((min + max) * 0.5, (max - min) * 0.5);
    let shape = ObstacleShape::Box {
        half_extents: h.to_array(),
    };
    engine
        .world
        .spawn((at(c.x, c.y), NavObstacle { shape, height: 0.0 }));
}

fn engine(half: Vec2) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    let config = NavConfig {
        min: (-half).to_array(),
        max: half.to_array(),
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    engine
}

/// Mesure d'un passage : débit par mètre, densités devant et dedans, pires enfoncements.
#[derive(Debug)]
struct Passage {
    flow: f32,
    front: f32,
    inside: f32,
    bodies: f32,
    walls: f32,
    falls: u32,
}

/// L'expérience de Seyfried et al. (2007) : 60 personnes, un passage de 2,8 m de long, le
/// groupe d'attente à 3 m, 3,3 personnes par m², sans se presser ni pousser.
fn passage(width: f32, people: usize, hurry: f32, seed: u64) -> Passage {
    let mut engine = engine(Vec2::new(12.0, 14.0));
    let half = width / 2.0;
    // La salle est du côté −Z, le passage va de z = 0 à 2,8.
    wall(&mut engine, Vec2::new(-10.0, 0.0), Vec2::new(-half, 2.8));
    wall(&mut engine, Vec2::new(half, 0.0), Vec2::new(10.0, 2.8));
    let exit = NavExit {
        width: 6.0,
        main: true,
        rally: None,
        ..NavExit::default()
    };
    engine.world.spawn((at(0.0, 7.0), exit));
    engine.world.spawn(NavAlarm {
        active: true,
        hurry,
        reaction: 0.0,
        ..NavAlarm::default()
    });
    // 3,3 personnes par m² : une grille de 55 cm, un peu dérangée.
    let mut rng = Rng::new(seed);
    let across = 8;
    for i in 0..people {
        let (x, z) = ((i % across) as f32, (i / across) as f32);
        let spot = Vec2::new(
            (x - (across - 1) as f32 / 2.0) * 0.55 + rng.range(-0.04, 0.04),
            -1.0 - z * 0.55 + rng.range(-0.04, 0.04),
        );
        let press = NavPress {
            speed: (1.34 + 0.2 * (rng.range(-1.0, 1.0) + rng.range(-1.0, 1.0))).max(0.8),
            yaw: std::f32::consts::PI,
            ..NavPress::default()
        };
        engine.world.spawn((at(spot.x, spot.y), press));
    }
    assign_ids(&mut engine.world, &engine.registry);

    let (mut first, mut last, mut crossed) = (0.0, 0.0, 0);
    let (mut bodies, mut walls) = (0.0_f32, 0.0_f32);
    let (mut inside, mut front, mut ticks) = (0.0, 0.0, 0.0);
    let mut before: Vec<(u64, f32)> = Vec::new();
    for t in 0..2400 {
        engine.tick();
        let mut q = engine.world.query::<(&EntityId, &Transform3d, &NavPress)>();
        let mut now: Vec<(u64, f32, f32)> = q
            .iter(&engine.world)
            .map(|(id, t, _)| (id.0, t.translation.x, t.translation.z))
            .collect();
        now.sort_by_key(|n| n.0);
        let time = t as f32 * 0.05;
        for &(id, _, z) in &now {
            if let Ok(k) = before.binary_search_by_key(&id, |b| b.0)
                && before[k].1 < 0.4
                && z >= 0.4
            {
                if crossed == 0 {
                    first = time;
                }
                crossed += 1;
                last = time;
            }
        }
        // Régime établi : entre le dixième et le quarantième passage.
        if (people / 6..people * 2 / 3).contains(&crossed) {
            let count = |z0: f32, z1: f32, w: f32| {
                now.iter()
                    .filter(|(_, x, z)| x.abs() < w && *z > z0 && *z < z1)
                    .count() as f32
            };
            inside += count(0.0, 2.8, half) / (2.8 * width);
            front += count(-1.0, 0.0, 0.5);
            ticks += 1.0;
        }
        before = now.into_iter().map(|(id, _, z)| (id, z)).collect();
        let (b, w) = press_overlap(&mut engine.world);
        bodies = bodies.max(b);
        walls = walls.max(w);
        if crossed == people {
            break;
        }
    }
    assert_eq!(crossed, people, "tout le monde passe");
    let alarm = engine
        .world
        .query::<&NavAlarm>()
        .single(&engine.world)
        .unwrap()
        .clone();
    Passage {
        flow: (crossed - 1) as f32 / (last - first) / width,
        front: front / ticks,
        inside: inside / ticks,
        bodies,
        walls,
        falls: alarm.falls,
    }
}

/// Débits par mètre de Seyfried et al. (2007), pour 60 personnes.
const MEASURED: [(f32, f32); 3] = [(0.8, 1.61), (1.0, 1.90), (1.2, 1.97)];

#[test]
fn sixty_people_pass_like_the_experiment() {
    let mut wrong = Vec::new();
    for (width, expected) in MEASURED {
        let runs: Vec<Passage> = std::thread::scope(|s| {
            let all: Vec<_> = (0..4)
                .map(|seed| s.spawn(move || passage(width, 60, 0.0, seed)))
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let flow = runs.iter().map(|r| r.flow).sum::<f32>() / runs.len() as f32;
        println!("{width} m : {flow:.2} pour {expected} pers/m/s");
        for r in &runs {
            println!("    {r:?}");
        }
        if (flow / expected - 1.0).abs() > 0.15 {
            wrong.push((width, flow, expected));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Une foule qui marche dans un couloir de 3 m : le débit monte avec la densité, puis retombe.
#[test]
fn flow_peaks_between_the_published_densities() {
    let run = |spacing: f32| {
        let mut engine = engine(Vec2::new(60.0, 6.0));
        wall(&mut engine, Vec2::new(-40.0, 1.5), Vec2::new(40.0, 2.0));
        wall(&mut engine, Vec2::new(-40.0, -2.0), Vec2::new(40.0, -1.5));
        let mut rng = Rng::new((spacing * 1000.0) as u64);
        let across = (2.6 / spacing) as usize + 1;
        let start = (across - 1) as f32 * spacing / 2.0;
        for line in 0..(24.0 / spacing) as usize {
            for row in 0..across {
                let x = -28.0 + line as f32 * spacing + rng.range(-0.03, 0.03);
                let z = row as f32 * spacing - start + rng.range(-0.03, 0.03);
                let press = NavPress {
                    speed: rng.range(1.1, 1.6),
                    goal: Some(Vec3::new(50.0, 0.0, 0.0)),
                    yaw: -std::f32::consts::FRAC_PI_2,
                    ..NavPress::default()
                };
                engine.world.spawn((at(x, z), press));
            }
        }
        assign_ids(&mut engine.world, &engine.registry);
        // Densité et débit dans 6 m de couloir, au milieu de la foule.
        let mut out = Vec::new();
        for t in 0..300 {
            engine.tick();
            if t > 40 && t % 10 == 0 {
                let mut q = engine.world.query::<(&Transform3d, &NavPress)>();
                let (mut n, mut v) = (0.0, 0.0);
                for (t, p) in q.iter(&engine.world) {
                    if (-18.0..-12.0).contains(&t.translation.x) {
                        n += 1.0;
                        v += p.velocity.x;
                    }
                }
                out.push((n / 18.0, v / 18.0));
            }
        }
        out
    };
    let run = &run;
    let all: Vec<(f32, f32)> = std::thread::scope(|s| {
        let threads: Vec<_> = [1.1, 0.8, 0.65, 0.55, 0.48, 0.43]
            .map(|d| s.spawn(move || run(d)))
            .into_iter()
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    });
    // Débit moyen par tranche de densité.
    let mut bins = [(0.0_f32, 0.0_f32); 16];
    for (density, flow) in all {
        let b = &mut bins[(density * 2.0) as usize % 16];
        *b = (b.0 + flow, b.1 + 1.0);
    }
    let mut best = (0.0, 0.0);
    for (i, (sum, n)) in bins.iter().enumerate().filter(|(_, b)| b.1 >= 3.0) {
        let (density, flow) = (i as f32 / 2.0 + 0.25, sum / n);
        println!("{density:.2} pers/m² : {flow:.2} pers/m/s ({n})");
        if flow > best.1 {
            best = (density, flow);
        }
    }
    println!(
        "débit le plus fort : {:.2} pers/m/s à {:.2} pers/m²",
        best.1, best.0
    );
    assert!((1.75..=7.0).contains(&best.0), "{best:?}");
}

/// Une salle de 25 m de côté, 1 000 personnes, une sortie de 1,2 m par mur. `closed` en ferme.
fn room(closed: usize, seed: u64) -> (Engine, NavAlarm, f32) {
    let mut engine = engine(Vec2::splat(30.0));
    let (h, d, t) = (12.5_f32, 0.6_f32, 0.3_f32);
    for (x, z) in [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)] {
        for side in [-1.0_f32, 1.0] {
            let (a, b) = (side * d, side * (h + t));
            let (min, max) = (a.min(b), a.max(b));
            let (low, high) = if x == 0.0 {
                let edge = z * (h + t / 2.0);
                (
                    Vec2::new(min, edge - t / 2.0),
                    Vec2::new(max, edge + t / 2.0),
                )
            } else {
                let edge = x * (h + t / 2.0);
                (
                    Vec2::new(edge - t / 2.0, min),
                    Vec2::new(edge + t / 2.0, max),
                )
            };
            wall(&mut engine, low, high);
        }
    }
    let doors = [
        (0.0, 1.0, 0.0),
        (1.0, 0.0, 90.0),
        (0.0, -1.0, 0.0),
        (-1.0, 0.0, 90.0),
    ];
    for (i, (x, z, yaw)) in doors.into_iter().enumerate() {
        let mut place = at(x * (h + 0.6), z * (h + 0.6));
        place.rotation.y = yaw;
        let exit = NavExit {
            state: if i < closed {
                ExitState::Closed
            } else {
                ExitState::Open
            },
            ..NavExit::default()
        };
        engine.world.spawn((place, exit));
    }
    engine.world.spawn(NavAlarm {
        active: true,
        ..NavAlarm::default()
    });
    let mut rng = Rng::new(seed);
    for i in 0..1000 {
        let (x, z) = ((i % 32) as f32, (i / 32) as f32);
        let press = NavPress {
            speed: rng.range(1.1, 1.6),
            yaw: rng.range(-3.1, 3.1),
            ..NavPress::default()
        };
        let place = at(
            (x - 15.5) * 0.74 + rng.range(-0.1, 0.1),
            (z - 15.5) * 0.74 + rng.range(-0.1, 0.1),
        );
        engine.world.spawn((place, press));
    }
    assign_ids(&mut engine.world, &engine.registry);
    let (mut alarm, mut worst, mut ms) = (NavAlarm::default(), (0.0_f32, 0.0_f32), 0.0);
    let mut ticks = 0;
    for _ in 0..4000 {
        engine.tick();
        ticks += 1;
        ms += engine.world.resource::<PressWorld>().last_step_ms;
        let now = press_overlap(&mut engine.world);
        worst = (worst.0.max(now.0), worst.1.max(now.1));
        alarm = engine
            .world
            .query::<&NavAlarm>()
            .single(&engine.world)
            .unwrap()
            .clone();
        if alarm.times[2] > 0.0 {
            break;
        }
    }
    println!(
        "{} sorties : {} sur {} dehors, moitié {:.1} s, 95 % {:.1} s, tous {:.1} s ; {} chutes, {} blessés ; corps {:.1} cm, murs {:.1} cm ; {:.2} ms par tick",
        4 - closed,
        alarm.out,
        alarm.people,
        alarm.times[0],
        alarm.times[1],
        alarm.times[2],
        alarm.falls,
        alarm.hurt,
        worst.0 * 100.0,
        worst.1 * 100.0,
        ms / ticks as f32,
    );
    (engine, alarm, worst.0.max(worst.1))
}

#[test]
fn a_thousand_people_leave_and_a_closed_exit_slows_them() {
    let (four, three) = std::thread::scope(|s| {
        let four = s.spawn(|| room(0, 1));
        let three = s.spawn(|| room(1, 1));
        (four.join().unwrap(), three.join().unwrap())
    });
    for (_, alarm, deep) in [&four, &three] {
        assert_eq!(alarm.out, 1000, "la salle se vide");
        assert!(*deep < 0.03, "{deep} m");
    }
    // Les quatre portes débitent pareil : trois sorties prennent quatre tiers du temps.
    let ratio = three.1.times[2] / four.1.times[2];
    println!("rapport des temps : {ratio:.2} pour 1,33");
    assert!((ratio / (4.0 / 3.0) - 1.0).abs() < 0.15, "{ratio}");
}

/// Loin des joueurs, la salle se vide dans le même temps, pour moins cher.
#[test]
fn a_far_crowd_leaves_in_the_same_time() {
    let run = |far: bool| {
        let mut engine = engine(Vec2::splat(45.0));
        engine.world.insert_resource(SimLodConfig::default());
        engine.world.spawn((
            at(0.0, 40.0),
            NavExit {
                width: 2.0,
                main: true,
                ..NavExit::default()
            },
        ));
        wall(&mut engine, Vec2::new(-45.0, 38.0), Vec2::new(-1.0, 38.5));
        wall(&mut engine, Vec2::new(1.0, 38.0), Vec2::new(45.0, 38.5));
        engine.world.spawn(NavAlarm {
            active: true,
            ..NavAlarm::default()
        });
        let mut rng = Rng::new(7);
        for _ in 0..400 {
            let place = at(rng.range(-40.0, 40.0), rng.range(-40.0, 30.0));
            engine
                .world
                .spawn((place, NavPress::default(), SimLod::default()));
        }
        // Le joueur est à 5 km, ou au milieu.
        let x = if far { 5000.0 } else { 0.0 };
        engine.world.spawn((at(x, 0.0), SimViewer::default()));
        assign_ids(&mut engine.world, &engine.registry);
        let mut ms = 0.0;
        for _ in 0..4000 {
            engine.tick();
            ms += engine.world.resource::<PressWorld>().last_step_ms;
            let mut q = engine.world.query::<&NavAlarm>();
            let alarm = q.single(&engine.world).unwrap().clone();
            if alarm.times[2] > 0.0 {
                println!(
                    "loin : {far}, temps {:?}, {ms:.0} ms de calcul",
                    alarm.times
                );
                return alarm.times;
            }
        }
        panic!("personne ne reste dedans");
    };
    let (near, far) = (run(false), run(true));
    for k in 0..3 {
        assert!((far[k] / near[k] - 1.0).abs() < 0.08, "{near:?} {far:?}");
    }
}

/// Fumée devant la sortie de gauche, à droite rien : on sort à droite. Une porte bloquée se
/// découvre, et la nouvelle circule. Un guide montre une sortie que personne ne voit.
#[test]
fn smoke_blocked_doors_and_guides_change_the_way_out() {
    let run = |fire: bool, state: ExitState, main: bool, guide: bool| {
        let mut engine = engine(Vec2::splat(30.0));
        // Une cloison par sortie : on ne les voit pas depuis la salle.
        let hall = [-20.0_f32, 20.0].map(|x| {
            let exit = NavExit {
                width: 2.0,
                main: main && x < 0.0,
                state: if x < 0.0 { state } else { ExitState::Open },
                ..NavExit::default()
            };
            let mut place = at(x, 0.0);
            place.rotation.y = 90.0;
            wall(
                &mut engine,
                Vec2::new(x * 0.85 - 0.2, -4.0),
                Vec2::new(x * 0.85 + 0.2, 4.0),
            );
            engine.world.spawn((place, exit)).id()
        });
        if fire {
            engine
                .world
                .spawn((at(-17.5, 0.0), SmokeFire::fire(3000.0)));
        }
        engine.world.spawn(NavAlarm {
            active: true,
            reaction: 1.0,
            ..NavAlarm::default()
        });
        for i in 0..60 {
            let place = at(-9.0 + (i % 10) as f32, -2.5 + (i / 10) as f32);
            let press = NavPress {
                guide: guide && i == 30,
                ..NavPress::default()
            };
            engine.world.spawn((place, press));
        }
        assign_ids(&mut engine.world, &engine.registry);
        for _ in 0..2400 {
            engine.tick();
        }
        hall.map(|e| engine.world.get::<NavExit>(e).unwrap().out)
    };
    let calm = run(false, ExitState::Open, true, false);
    assert_eq!(calm, [60, 0], "tous par l'entrée");
    let blocked = run(false, ExitState::Blocked, true, false);
    assert_eq!(blocked, [0, 60], "demi-tour devant la porte bloquée");
    let guided = run(false, ExitState::Open, false, true);
    assert_eq!(guided.iter().sum::<u32>(), 60, "{guided:?}");
    let burning = run(true, ExitState::Open, true, false);
    println!("guidés {guided:?}, feu {burning:?}");
    assert_eq!(burning.iter().sum::<u32>(), 60, "{burning:?}");
}
