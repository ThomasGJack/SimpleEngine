//! Phase 162 : les saisons dans un monde, avec des joueurs qui s'éloignent et reviennent.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Instant;

use glam::Vec3;
use se_ecs::prelude::{Entity, World};
use se_ecs::{
    Climate, Environment, Herd, IceCover, PlantLife, PlantView, Planting, Sown, Transform3d, Water,
    YearClock,
};
use se_seasons::{SeasonStats, SeasonViewers, seasons_system};

const DT: f32 = 0.05;

fn world(day: f64, seconds_per_day: f32) -> World {
    let mut world = World::new();
    world.spawn((
        Environment {
            year: Some(YearClock {
                place: None,
                day,
                seconds_per_day,
                latitude: 46.0,
            }),
            ..Environment::default()
        },
        Climate::default(),
    ));
    world
}

fn step(world: &mut World, tick: &mut u64) {
    *tick += 1;
    world.insert_resource(se_core::Tick(*tick));
    let mut q = world.query::<&mut Environment>();
    for mut env in q.iter_mut(world) {
        env.advance(DT);
    }
    seasons_system(world);
}

fn forest(area: f32, density: f32) -> Planting {
    let sown = |species: &str, share: f32| Sown {
        species: species.to_owned(),
        density: density * share,
    };
    Planting::new(
        [area, area],
        vec![sown("oak", 0.4), sown("spruce", 0.4), sown("birch", 0.2)],
    )
}

fn life(world: &World, entity: Entity) -> &PlantLife {
    world.get::<PlantLife>(entity).unwrap()
}

/// Grandeurs moyennes d'une zone, pour comparer deux façons de la calculer.
fn summary(life: &PlantLife, zone: usize) -> Vec<f32> {
    let z = &life.zones[zone];
    let mut all = vec![z.water, z.litter, z.grass, z.snow.water];
    for c in &z.cohorts {
        all.extend([
            c.alive, c.age, c.height, c.leaves, c.turn, c.fruit, c.warmth, c.mass,
        ]);
    }
    all
}

#[test]
fn a_place_left_for_thirty_days_is_as_if_nobody_had_left() {
    for start in [100.0, 270.0] {
        let mut runs = Vec::new();
        for leaves in [false, true] {
            // Un jour de calendrier par seconde.
            let mut w = world(365.0 + start, 1.0);
            let plants = w.spawn((forest(512.0, 0.03), Transform3d::default())).id();
            w.spawn((
                Herd {
                    species: "deer".into(),
                    ages: vec![6; 5],
                    condition: 1.0,
                    home: [200.0, 200.0],
                    range: 120.0,
                    winter_home: None,
                    day: 0,
                    born: 0,
                    died: 0,
                    seed: 4,
                    shyness: 1.0,
                    breed: None,
                },
                Transform3d::from_xyz(200.0, 0.0, 200.0),
            ));
            let here = Vec3::new(-200.0, 0.0, -200.0);
            w.insert_resource(SeasonViewers(vec![here]));
            let mut tick = 0;
            for _ in 0..20 {
                step(&mut w, &mut tick);
            }
            if leaves {
                w.insert_resource(SeasonViewers(vec![Vec3::new(9000.0, 0.0, 0.0)]));
            }
            for _ in 0..30 * 20 {
                step(&mut w, &mut tick);
            }
            let waiting = w.resource::<SeasonStats>().waiting;
            assert!(waiting > 0, "des zones attendent toujours au loin");
            let behind = life(&w, plants).zones[0].day;
            w.insert_resource(SeasonViewers(vec![here]));
            step(&mut w, &mut tick);
            assert_eq!(leaves, life(&w, plants).zones[0].day - behind > 25);
            runs.push(summary(life(&w, plants), 0));
        }
        for (a, b) in runs[0].iter().zip(&runs[1]) {
            assert!((a - b).abs() <= 0.05 * a.abs().max(1e-3), "{a} et {b}");
        }
        assert_eq!(runs[0], runs[1], "le rattrapage refait les mêmes jours");
    }
}

#[test]
fn a_million_plants_cost_less_than_a_millisecond() {
    // Une année en dix minutes : le cas le plus chargé qu'on puisse regarder.
    let mut w = world(365.0, 600.0 / 365.0);
    let trees = w.spawn((forest(4000.0, 0.03), Transform3d::default())).id();
    w.spawn((
        Planting {
            regrows: true,
            ..Planting::new(
                [260.0, 260.0],
                vec![Sown {
                    species: "grass".into(),
                    density: 8.0,
                }],
            )
        },
        Transform3d::from_xyz(3000.0, 0.0, 0.0),
    ));
    let mut tick = 0;
    step(&mut w, &mut tick);
    let plants = w.resource::<SeasonStats>().plants;
    assert!(plants >= 1_000_000, "{plants} plantes");
    let ticks = if cfg!(debug_assertions) { 1200 } else { 12_000 };
    let mut worst = 0.0f64;
    let begin = Instant::now();
    for _ in 0..ticks {
        let t = Instant::now();
        step(&mut w, &mut tick);
        worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
    }
    let mean = begin.elapsed().as_secs_f64() * 1000.0 / f64::from(ticks);
    let stats = *w.resource::<SeasonStats>();
    println!(
        "{plants} plantes, {} zones : {mean:.3} ms par tick, le pire {worst:.2} ms, {} jours de zone",
        stats.zones, stats.zone_days
    );
    let limit = if cfg!(debug_assertions) { 10.0 } else { 1.0 };
    assert!(mean < limit, "{mean} ms par tick");
    let bytes: usize = w
        .get::<PlantView>(trees)
        .unwrap()
        .zones
        .values()
        .map(String::len)
        .sum();
    println!(
        "{} octets par zone envoyée",
        bytes / life(&w, trees).zones.len()
    );
}

#[test]
fn winter_brings_snow_and_ice_and_spring_takes_them_back() {
    let mut w = world(365.0 + 250.0, 0.5);
    w.query::<&mut Climate>()
        .single_mut(&mut w)
        .unwrap()
        .temperature = 4.0;
    let lake = w
        .spawn((
            serde_json::from_str::<Water>(r#"{"size":[100,100],"depth":10}"#).unwrap(),
            Transform3d::default(),
        ))
        .id();
    let (mut tick, mut snow, mut ice, mut jump) = (0, 0.0f32, 0.0f32, 0.0f32);
    let mut melted = 0.0f32;
    let mut before = 0.0;
    for _ in 0..330 * 10 {
        step(&mut w, &mut tick);
        let (env, climate) = w.query::<(&Environment, &Climate)>().single(&w).unwrap();
        snow = snow.max(env.snow);
        jump = jump.max((env.snow - before).abs());
        before = env.snow;
        melted = melted.max(climate.runoff);
        ice = ice.max(w.get::<IceCover>(lake).map_or(0.0, |i| i.thickness));
    }
    assert!(snow > 0.9 && before < 0.01, "neige {snow} puis {before}");
    assert!(jump < 0.15, "la neige saute de {jump} en un tick");
    assert!((0.1..0.8).contains(&ice), "glace : {ice} m");
    assert!(
        w.get::<IceCover>(lake).is_none(),
        "dégel complet en juillet"
    );
    assert!(melted > 10.0, "fonte : {melted} mm en un jour");
}

#[test]
fn deer_eat_the_grass_and_wolves_eat_the_deer() {
    let mut w = world(365.0 + 100.0, 0.1);
    let meadow = Planting::new(
        [600.0, 600.0],
        vec![Sown {
            species: "grass".into(),
            density: 1.0,
        }],
    );
    w.spawn((meadow, Transform3d::default()));
    let mut herd = |species: &str, count: u32| {
        w.spawn((
            Herd {
                species: species.into(),
                ages: se_seasons::animals::ages(se_seasons::animal(species).unwrap(), count, 1),
                condition: 1.0,
                home: [0.0, 0.0],
                range: 280.0,
                winter_home: None,
                day: 0,
                born: 0,
                died: 0,
                seed: 1,
                shyness: 1.0,
                breed: None,
            },
            Transform3d::default(),
        ))
        .id()
    };
    let (deer, wolves) = (herd("deer", 120), herd("wolf", 2));
    let mut tick = 0;
    let mut history = Vec::new();
    for t in 0..365 * 2 * 15 {
        step(&mut w, &mut tick);
        if t % 730 == 0 {
            history.push((
                w.get::<Herd>(deer).unwrap().count(),
                w.get::<Herd>(wolves).unwrap().count(),
            ));
        }
    }
    println!("cerfs et loups : {history:?}");
    let deer = w.get::<Herd>(deer).unwrap();
    assert!(deer.born > 30 && deer.died > 30, "{deer:?}");
    assert!((5..300).contains(&deer.count()), "{history:?}");
}

/// Des animaux posés dans une scène sans plantation, puis la date avancée de vingt ans : le
/// domaine les nourrit tant qu'ils ne sont pas trop, et le calcul reste court.
#[test]
fn animals_without_any_field_never_overrun_the_world() {
    for (name, start) in [("rabbit", 40), ("deer", 12), ("cow", 100), ("goose", 30)] {
        let kind = se_seasons::animal(name).unwrap();
        let mut world = world(120.0, 0.0);
        let mut tick = 0;
        let herd = world
            .spawn((
                Transform3d::default(),
                Herd {
                    species: name.to_owned(),
                    ages: se_seasons::animals::ages(kind, start, 5),
                    condition: 1.0,
                    home: [0.0, 0.0],
                    range: 400.0,
                    winter_home: None,
                    day: 0,
                    born: 0,
                    died: 0,
                    seed: 5,
                    shyness: 1.0,
                    breed: None,
                },
            ))
            .id();
        step(&mut world, &mut tick);
        let begin = Instant::now();
        for _ in 0..4 {
            let mut q = world.query::<&mut Environment>();
            for mut env in q.iter_mut(&mut world) {
                env.year.as_mut().unwrap().day += 5.0 * YearClock::DAYS;
            }
            step(&mut world, &mut tick);
            let count = world.get::<Herd>(herd).unwrap().count();
            println!("{name} : {count}, {:?}", begin.elapsed());
            assert!((start / 4..=100_000).contains(&count), "{name} : {count}");
        }
        assert!(begin.elapsed().as_secs() < 20, "{name} : trop long");
    }
}
