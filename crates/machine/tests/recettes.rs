//! Chaque machine toute faite marche du premier coup, sans rien régler.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::{DVec3, Vec3};
use se_core::Engine;
use se_ecs::{EntityId, MachinePart, PartKind, ToolKind, Transform3d, find_entity};
use se_machine::recipes::{Recipe, Source, Work, build};
use se_machine::{Machines, install_machines};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};
use se_rope::{Ropes, install_ropes};

fn world(recipe: Recipe) -> (Engine, Vec<EntityId>) {
    world_at(recipe, 0.0)
}

fn world_at(recipe: Recipe, high: f64) -> (Engine, Vec<EntityId>) {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut e, Physics3dConfig::default()).unwrap();
    install_ropes(&mut e);
    install_machines(&mut e);
    let floor = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(40.0, 0.5, 40.0),
    });
    e.world
        .spawn((EntityId(1), Transform3d::at(DVec3::Y * -0.5), floor));
    let mut next = 1;
    let list = build(recipe, DVec3::new(3.0, high, -2.0), 0.6, &mut || {
        next += 1;
        EntityId(next)
    });
    let ids = list.iter().map(|(id, _)| *id).collect();
    for (id, components) in list {
        let mut entity = e.world.spawn(id);
        for (name, value) in components {
            e.registry
                .insert(&mut entity, &name, value)
                .unwrap_or_else(|err| panic!("{name} : {err}"));
        }
    }
    (e, ids)
}

fn run(e: &mut Engine, seconds: f64) {
    for _ in 0..(seconds * 20.0) as usize {
        e.tick();
        if let Some((_, text)) = e.world.resource::<Ropes>().problems().next() {
            panic!("{text}");
        }
        let faults = e.world.resource::<Machines>().faults();
        assert!(faults.is_empty(), "{faults:#?}");
    }
}

#[test]
fn a_sentence_builds_a_watermill_that_saws() {
    let recipe = Recipe::parse("Un moulin à eau qui fait tourner une scie").unwrap();
    assert_eq!(
        recipe,
        Recipe::Mill(Source::WaterWheel, Work::Tool(ToolKind::Saw))
    );
    let (mut e, _) = world(recipe);
    run(&mut e, 40.0);
    let m = e.world.resource::<Machines>();
    assert_eq!(m.all().len(), 1);
    let report = m.all()[0].report();
    let saw = report.parts.iter().find(|p| p.kind == "scie").unwrap();
    println!("{} {:?} {}", report.why, report.watts, saw.rpm.unwrap());
    assert!((300.0..600.0).contains(&saw.rpm.unwrap().abs()));
    assert!(report.watts[1] > 2000.0);
}

/// Une grue posée trop haut tombe, et son câble se met en tas : le jeu continue.
#[test]
fn a_crane_dropped_from_above_never_freezes_the_game() {
    for high in [0.8, 5.0] {
        let (mut e, _) = world_at(Recipe::Crane, high);
        let mut most = 0;
        for _ in 0..200 {
            e.tick();
            most = most.max(e.world.resource::<Ropes>().effort().0);
        }
        assert!(most < 150_000, "{high} m : {most}");
    }
}

#[test]
fn every_source_drives_every_tool() {
    let sources = [
        Source::WaterWheel,
        Source::Motor,
        Source::Engine,
        Source::Handle,
    ];
    let works = [
        Work::Tool(ToolKind::Saw),
        Work::Tool(ToolKind::Millstone),
        Work::Tool(ToolKind::Fan),
        Work::Tool(ToolKind::Generator),
        Work::FrameSaw,
        Work::Winch,
    ];
    for source in sources {
        for work in works {
            let (mut e, _) = world(Recipe::Mill(source, work));
            run(
                &mut e,
                match (source, work) {
                    (_, Work::Winch) => 3.0,
                    (Source::Handle, _) => 40.0,
                    _ => 12.0,
                },
            );
            let m = e.world.resource::<Machines>();
            assert_eq!(m.all().len(), 1, "{source:?} {work:?}");
            let r = m.all()[0].report();
            println!("{source:?} {work:?} : {:.0?} W, {}", r.watts, r.why);
            assert!(r.watts[1] > 10.0, "{source:?} {work:?} : {}", r.why);
            assert!(r.parts.iter().all(|p| p.note.as_deref() != Some("cassée")));
        }
    }
}

#[test]
fn a_clock_of_twenty_wheels_keeps_the_hour() {
    let (mut e, ids) = world(Recipe::Clock);
    let gears = ids
        .iter()
        .filter(|id| {
            find_entity(&mut e.world, **id)
                .and_then(|x| e.world.get::<MachinePart>(x))
                .is_some_and(|p| matches!(p.part, PartKind::Gear { .. }))
        })
        .count();
    assert_eq!(gears, 20);
    run(&mut e, 2.0);
    let turns = |e: &Engine| {
        let m = &e.world.resource::<Machines>().all()[0];
        assert_eq!(m.pieces().len(), 22, "{}", m.why());
        let of = |what: &str| {
            let i = (m.pieces().iter())
                .position(|p| p.name.starts_with(what))
                .unwrap();
            m.place(i) / std::f64::consts::TAU
        };
        ["secondes", "minutes", "heures", "échappement"].map(of)
    };
    let start = turns(&e);
    run(&mut e, 3600.0);
    let end = turns(&e);
    let done: Vec<f64> = start.iter().zip(end).map(|(a, b)| (b - a).abs()).collect();
    // Le pendule de 0,994 m bat en 1,0001 s : 3 599,6 battements dans l'heure.
    let beats = 3600.0 / (std::f64::consts::PI * (0.994_f64 / 9.81).sqrt());
    println!("tours en une heure : {done:?}, {beats} battements");
    assert!((done[3] * 60.0 - beats).abs() < 1e-3);
    assert!((done[1] - beats / 3600.0).abs() < 1e-6);
    assert!((done[2] * 12.0 - done[1]).abs() < 1e-9);
}

#[test]
fn a_crane_lifts_its_ton() {
    let (mut e, ids) = world(Recipe::Crane);
    let find = |e: &mut Engine, name: &str| {
        for id in &ids {
            let x = find_entity(&mut e.world, *id).unwrap();
            if e.world.get::<se_ecs::Name>(x).unwrap().0 == name {
                return x;
            }
        }
        panic!("{name}")
    };
    let load = find(&mut e, "caisse");
    let motor = find(&mut e, "moteur du treuil");
    run(&mut e, 2.0);
    let set = |e: &mut Engine, value: f32| {
        if let PartKind::Motor { on, .. } = &mut e.world.get_mut::<MachinePart>(motor).unwrap().part
        {
            *on = value;
        }
    };
    set(&mut e, 1.0);
    run(&mut e, 12.0);
    let y = |e: &Engine| e.world.get::<Transform3d>(load).unwrap().translation.y;
    let up = y(&e);
    println!("{}", e.world.resource::<Machines>().all()[0].why());
    assert!(up > 1.2, "{up}");
    // Moteur coupé, la vis sans fin tient la charge.
    set(&mut e, 0.0);
    run(&mut e, 5.0);
    assert!((y(&e) - up).abs() < 0.1, "{} {up}", y(&e));
    set(&mut e, 1.0);
    run(&mut e, 40.0);
    let why = e.world.resource::<Machines>().all()[0].why();
    println!("{why} {}", y(&e));
    assert!(why.contains("en butée"), "{why}");
    assert!(y(&e) > 4.0, "{}", y(&e));
}

#[test]
fn a_jack_and_a_gear_train_run() {
    let (mut e, _) = world(Recipe::Jack);
    run(&mut e, 12.0);
    let m = &e.world.resource::<Machines>().all()[0];
    let i = m.rank_of(m.pieces().last().unwrap().id).unwrap();
    assert!(
        (m.place(i) - 0.8).abs() < 0.01,
        "{} {}",
        m.place(i),
        m.why()
    );
    let (mut e, _) = world(Recipe::GearTrain);
    run(&mut e, 5.0);
    assert!(e.world.resource::<Machines>().all()[0].watts[1] > 800.0);
}
