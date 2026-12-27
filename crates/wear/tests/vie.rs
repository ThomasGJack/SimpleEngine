//! Phase 206 : ce que des objets vivent dans un monde simulé.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{
    Climate, EntityId, Environment, Name, RealMaterial, Spray, Tarnish, Transform3d, WEAR_FACE,
    Wear, WearSettings, YearClock,
};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, RigidBody3d};
use se_wear::authoring::{Act, Path, Side, plan};
use se_wear::scratch::Tool;
use se_wear::state::summary;

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
    se_wear::install_wear(&mut engine);
    engine
}

fn put(engine: &mut Engine, material: &str, half: Vec3, at: Vec3, kind: BodyKind) -> Entity {
    let id = EntityId(engine.world.entities().len() as u64 + 100);
    engine
        .world
        .spawn((
            id,
            Name::new(material),
            Transform3d {
                translation: at,
                ..Transform3d::default()
            },
            RealMaterial {
                material: material.to_owned(),
                finish: "raw".to_owned(),
                wet: false,
            },
            Collider3d::new(ColliderShape3d::Box { half_extents: half }),
            RigidBody3d::new(kind),
        ))
        .id()
}

fn dated(engine: &mut Engine, seconds_per_day: f32) {
    engine.world.spawn((
        Environment {
            year: Some(YearClock {
                day: 7300.0,
                seconds_per_day,
                ..YearClock::default()
            }),
            ..Environment::default()
        },
        Climate::default(),
    ));
}

fn turn_year(engine: &mut Engine, days: f64) {
    let mut q = engine.world.query::<&mut Environment>();
    for mut env in q.iter_mut(&mut engine.world) {
        env.year.as_mut().unwrap().day += days;
    }
}

#[test]
fn a_dragged_steel_box_scratches_an_aluminium_sheet_but_not_a_window() {
    for (material, marked) in [("aluminium", true), ("glass", false)] {
        let mut engine = engine();
        let sheet = put(
            &mut engine,
            material,
            Vec3::new(3.0, 0.02, 1.0),
            Vec3::ZERO,
            BodyKind::Fixed,
        );
        let block = put(
            &mut engine,
            "steel",
            Vec3::splat(0.15),
            Vec3::new(-2.0, 0.18, 0.0),
            BodyKind::Dynamic,
        );
        engine.world.get_mut::<Collider3d>(block).unwrap().density = 7850.0;
        engine.world.get_mut::<RigidBody3d>(block).unwrap().velocity = Vec3::new(4.0, 0.0, 0.0);
        engine.run_ticks(80);
        let gone = engine
            .world
            .get::<Transform3d>(block)
            .unwrap()
            .translation
            .x
            + 2.0;
        assert!(gone > 0.5, "le bloc a glissé de {gone} m");
        let wear = engine.world.get::<Wear>(sheet);
        let scratches = wear.map_or(0, |w| w.scratches.len());
        assert_eq!(scratches > 0, marked, "{material} : {scratches} rayures");
        if marked {
            let s = wear.unwrap().scratches[0];
            let long = (Vec3::from(s.to) - Vec3::from(s.from)).length();
            assert!(
                (0.3 * gone..1.1 * gone).contains(&long),
                "{long} m pour {gone}"
            );
        }
    }
}

#[test]
fn steel_rusts_outside_and_waits_when_nothing_shows() {
    let mut engine = engine();
    dated(&mut engine, 1440.0);
    let post = put(
        &mut engine,
        "steel",
        Vec3::splat(0.5),
        Vec3::Y,
        BodyKind::Fixed,
    );
    engine.run_ticks(60);
    let new = engine
        .world
        .get::<Wear>(post)
        .cloned()
        .expect("datée dès le début");
    assert_eq!((new.tarnish, new.dose), (Tarnish::Rust, 0.0));
    // Une heure ne se voit pas : rien n'est réécrit.
    turn_year(&mut engine, 0.05);
    engine.run_ticks(60);
    assert_eq!(engine.world.get::<Wear>(post), Some(&new));
    turn_year(&mut engine, 365.0);
    engine.run_ticks(60);
    let old = summary(engine.world.get::<Wear>(post).unwrap());
    // Campagne (C2) : 1,3 à 25 µm la première année.
    assert!(
        (1.3..25.0).contains(&old.loss) && old.tarnished > 0.8,
        "{old:?}"
    );
}

#[test]
fn a_house_keeps_iron_dry() {
    let mut engine = engine();
    dated(&mut engine, 1440.0);
    let out = put(
        &mut engine,
        "steel",
        Vec3::splat(0.2),
        Vec3::new(30.0, 1.0, 0.0),
        BodyKind::Fixed,
    );
    let inside = put(
        &mut engine,
        "steel",
        Vec3::splat(0.2),
        Vec3::Y,
        BodyKind::Fixed,
    );
    for (half, at) in [
        (Vec3::new(4.0, 0.1, 4.0), Vec3::new(0.0, 3.0, 0.0)),
        (Vec3::new(0.1, 2.0, 4.0), Vec3::new(4.0, 1.5, 0.0)),
        (Vec3::new(0.1, 2.0, 4.0), Vec3::new(-4.0, 1.5, 0.0)),
        (Vec3::new(4.0, 2.0, 0.1), Vec3::new(0.0, 1.5, 4.0)),
        (Vec3::new(4.0, 2.0, 0.1), Vec3::new(0.0, 1.5, -4.0)),
    ] {
        put(&mut engine, "brick", half, at, BodyKind::Fixed);
    }
    engine.run_ticks(60);
    turn_year(&mut engine, 365.0);
    engine.run_ticks(60);
    let loss = |e: Entity| summary(engine.world.get::<Wear>(e).unwrap()).loss;
    assert!(
        loss(inside) <= 1.3 && loss(out) > 5.0,
        "{} et {}",
        loss(inside),
        loss(out)
    );
}

#[test]
fn a_water_jet_washes_only_where_it_lands() {
    let mut engine = engine();
    let wall = put(
        &mut engine,
        "steel",
        Vec3::new(4.0, 1.0, 0.1),
        Vec3::Y,
        BodyKind::Fixed,
    );
    let mut wear = Wear {
        size: [8.0, 2.0, 0.2],
        ..Wear::default()
    };
    wear.map.mud.fill(500.0);
    engine.world.entity_mut(wall).insert(wear);
    engine.world.spawn((
        Transform3d::from_xyz(3.0, 1.0, 0.1),
        Spray {
            agent: se_ecs::SprayAgent::Water,
            liters_per_minute: 60.0,
            radius: 0.5,
            on: true,
            liters: None,
        },
    ));
    engine.run_ticks(200);
    let map = &engine.world.get::<Wear>(wall).unwrap().map;
    let front = 5 * WEAR_FACE;
    // Colonne de droite lavée, colonne de gauche intacte.
    assert!(map.mud[front + 4 + 3] < 100.0, "{}", map.mud[front + 7]);
    assert_eq!(map.mud[front + 4], 500.0);
}

#[test]
fn acts_are_undoable_batches_and_settings_can_stop_everything() {
    let mut engine = engine();
    dated(&mut engine, 1440.0);
    let sheet = put(
        &mut engine,
        "aluminium",
        Vec3::splat(0.5),
        Vec3::Y,
        BodyKind::Fixed,
    );
    let library = se_matter::Library::builtin().unwrap();
    let act = Act::Scratch(
        Tool::Key.hardness(),
        10.0,
        Path::Side {
            side: Side::Left,
            height: 0.5,
            length: 0.6,
        },
    );
    let plan = plan(&engine.world, library, &[sheet], &act, &|_, _| None).unwrap();
    assert!(plan.changes[0].mark.unwrap().through);
    let se_command::Command::Batch { commands, .. } = &plan.command else {
        panic!("un lot");
    };
    assert_eq!(commands.len(), 1);

    engine.world.spawn(WearSettings {
        on: false,
        ..WearSettings::default()
    });
    turn_year(&mut engine, 3650.0);
    engine.run_ticks(60);
    assert!(engine.world.get::<Wear>(sheet).is_none());
}
