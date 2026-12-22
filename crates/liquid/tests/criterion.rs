//! Critère de la phase 153 dans la simulation : aucune valeur n'est réglée pour l'obtenir.
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_core::Engine;
use se_ecs::{
    EntityId, IdAllocator, LiquidLayer, LiquidOutlet, LiquidTank, RealMaterial, Transform3d, Water,
    WetFilm,
};
use se_liquid::{LiquidReport, install_liquids};
use se_matter::Library;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, add_physics3d_systems,
    register_physics3d_components,
};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn density(material: &str) -> f32 {
    let library = Library::builtin().unwrap();
    let m = library.material(material).unwrap();
    library.physics(m, false).density.value as f32
}

fn with_id(engine: &mut Engine, entity: Entity) -> EntityId {
    let id = engine
        .world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    engine.world.entity_mut(entity).insert(id);
    id
}

fn drop_body(engine: &mut Engine, material: &str, shape: ColliderShape3d, at: Vec3) -> Entity {
    let mut collider = Collider3d::new(shape);
    collider.density = density(material);
    let entity = engine
        .world
        .spawn((
            Transform3d {
                translation: at,
                rotation: Vec3::new(4.0, 20.0, 7.0),
                scale: Vec3::ONE,
                ..Transform3d::IDENTITY
            },
            RigidBody3d::new(BodyKind::Dynamic),
            collider,
            RealMaterial {
                material: material.to_owned(),
                finish: "raw".to_owned(),
                wet: false,
            },
        ))
        .id();
    with_id(engine, entity);
    entity
}

fn cube(half: f32) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: Vec3::splat(half),
    }
}

fn water(liquid: &str) -> Water {
    // Sans vagues : les lois se mesurent au calme.
    serde_json::from_value(serde_json::json!({
        "size": [40, 40], "liquid": liquid, "depth": 5, "wave_height": 0
    }))
    .unwrap()
}

fn tank(size: [f32; 3], layers: &[(&str, f64)]) -> LiquidTank {
    LiquidTank {
        size,
        layers: layers
            .iter()
            .map(|(liquid, volume)| LiquidLayer {
                liquid: (*liquid).to_owned(),
                volume: *volume,
            })
            .collect(),
        outlet: None,
        levels: Vec::new(),
        glass: true,
    }
}

fn run(engine: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0) as usize {
        engine.tick();
    }
}

fn submerged(engine: &Engine, entity: Entity) -> f32 {
    let id = engine.world.get::<EntityId>(entity).copied();
    engine
        .world
        .resource::<LiquidReport>()
        .bodies
        .iter()
        .find(|b| b.id == id)
        .map_or(0.0, |b| b.submerged)
}

fn position(engine: &Engine, entity: Entity) -> Vec3 {
    engine.world.get::<Transform3d>(entity).unwrap().translation
}

#[test]
fn ice_floats_with_ninety_percent_under_water_and_steel_sinks() {
    for liquid in ["water", "seawater"] {
        let fluid = Library::builtin().unwrap().fluid(liquid).unwrap();
        let expected = density("ice") / fluid.density as f32;
        assert!((0.86..0.92).contains(&expected));
        let mut e = engine();
        e.world.spawn((water(liquid), Transform3d::IDENTITY));
        let ice = drop_body(&mut e, "ice", cube(0.5), Vec3::new(0.0, 1.5, 0.0));
        let ball = drop_body(
            &mut e,
            "ice",
            ColliderShape3d::Sphere { radius: 0.05 },
            Vec3::new(4.0, -1.0, 0.0),
        );
        let steel = drop_body(&mut e, "steel", cube(0.1), Vec3::new(8.0, 0.5, 0.0));
        run(&mut e, 3.0);
        assert!(position(&e, steel).y < -2.0, "l'acier coule");
        run(&mut e, 40.0);
        for body in [ice, ball] {
            let part = submerged(&e, body);
            assert!((part - expected).abs() < 0.01, "{liquid} : {part}");
            let speed = e.world.get::<RigidBody3d>(body).unwrap().velocity.length();
            assert!(speed < 0.02, "la glace se pose, vitesse {speed}");
        }
    }
}

#[test]
fn light_things_stay_stable() {
    // Une balle creuse de 80 kg/m³ dans le mercure et un cube de liège dans l'eau.
    let mut e = engine();
    e.world.spawn((water("mercury"), Transform3d::IDENTITY));
    let ball = drop_body(
        &mut e,
        "cork",
        ColliderShape3d::Sphere { radius: 0.02 },
        Vec3::new(0.0, -0.5, 0.0),
    );
    e.world.get_mut::<Collider3d>(ball).unwrap().density = 80.0;
    run(&mut e, 30.0);
    let y = position(&e, ball).y;
    assert!((0.0..0.03).contains(&y), "hauteur {y}");
}

#[test]
fn a_falling_ball_reaches_its_terminal_speed() {
    // Bille d'acier de 2 mm dans la glycérine : régime de Stokes, vitesse connue.
    let mut e = engine();
    e.world.spawn((water("glycerol"), Transform3d::IDENTITY));
    let r = 0.001;
    let ball = drop_body(
        &mut e,
        "steel",
        ColliderShape3d::Sphere { radius: r },
        Vec3::new(0.0, -0.1, 0.0),
    );
    run(&mut e, 5.0);
    let fluid = Library::builtin().unwrap().fluid("glycerol").unwrap();
    let speed = -e.world.get::<RigidBody3d>(ball).unwrap().velocity.y;
    let stokes = 2.0 / 9.0 * (density("steel") - fluid.density as f32) * 9.81 * r * r
        / fluid.viscosity.value as f32;
    assert!(
        (speed / stokes - 1.0).abs() < 0.08,
        "{speed} contre {stokes}"
    );
}

#[test]
fn oil_stays_above_water() {
    let mut e = engine();
    let t = e
        .world
        .spawn((
            tank([1.0, 1.0, 1.0], &[("sunflower_oil", 0.2), ("water", 0.4)]),
            Transform3d::IDENTITY,
        ))
        .id();
    // Le chêne flotte sur l'eau, l'acier traverse les deux.
    run(&mut e, 0.1);
    let content = e.world.get::<LiquidTank>(t).unwrap().clone();
    let names: Vec<&str> = content.layers.iter().map(|l| l.liquid.as_str()).collect();
    assert_eq!(names, ["water", "sunflower_oil"]);
    assert!((content.levels[0] - 0.4).abs() < 1e-3 && (content.levels[1] - 0.6).abs() < 1e-3);
    // Un objet plus dense que l'huile et moins que l'eau s'arrête entre les deux.
    let hdpe = drop_body(&mut e, "ice", cube(0.05), Vec3::new(0.0, 0.9, 0.0));
    e.world.get_mut::<Collider3d>(hdpe).unwrap().density = 955.0;
    run(&mut e, 40.0);
    let y = position(&e, hdpe).y;
    assert!((0.35..0.45).contains(&y), "hauteur {y}");
}

/// Litres écoulés en `seconds` par un tube long et fin.
fn drained(liquid: &str, seconds: f32) -> f64 {
    let mut e = engine();
    let mut t = tank([1.0, 1.0, 1.0], &[(liquid, 0.5)]);
    t.outlet = Some(LiquidOutlet {
        diameter: 0.001,
        length: 1.0,
        height: 0.0,
        open: true,
        into: None,
    });
    let t = e.world.spawn((t, Transform3d::IDENTITY)).id();
    run(&mut e, seconds);
    0.5 - e.world.get::<LiquidTank>(t).unwrap().volume()
}

#[test]
fn honey_flows_slower_than_water_in_the_ratio_of_their_viscosities() {
    let library = Library::builtin().unwrap();
    let (w, h) = (
        library.fluid("water").unwrap(),
        library.fluid("honey").unwrap(),
    );
    // À hauteur égale, la pression suit la densité : on compare des viscosités cinématiques.
    let expected = (h.viscosity.value / h.density) / (w.viscosity.value / w.density);
    let ratio = drained("water", 20.0) / drained("honey", 20.0);
    assert!(
        (ratio / expected - 1.0).abs() < 0.05,
        "{ratio} contre {expected}"
    );
    assert!(expected > 5000.0);
}

#[test]
fn a_tank_pours_into_another_and_nothing_is_lost() {
    let mut e = engine();
    let low = e
        .world
        .spawn((tank([1.0, 1.0, 1.0], &[]), Transform3d::IDENTITY))
        .id();
    let into = with_id(&mut e, low);
    let mut t = tank([1.0, 1.0, 1.0], &[("water", 0.3), ("sunflower_oil", 0.1)]);
    t.outlet = Some(LiquidOutlet {
        diameter: 0.05,
        length: 0.1,
        height: 0.0,
        open: true,
        into: Some(into),
    });
    let high = e
        .world
        .spawn((t, Transform3d::from_xyz(0.0, 2.0, 0.0)))
        .id();
    run(&mut e, 10.0);
    let total = |e: &Engine| {
        e.world.get::<LiquidTank>(high).unwrap().volume()
            + e.world.get::<LiquidTank>(low).unwrap().volume()
    };
    assert!((total(&e) - 0.4).abs() < 1e-6);
    run(&mut e, 600.0);
    let content = e.world.get::<LiquidTank>(low).unwrap().clone();
    assert!((total(&e) - 0.4).abs() < 1e-6);
    assert!(content.volume() > 0.399, "{content:?}");
    assert_eq!(content.layers[0].liquid, "water");
}

#[test]
fn a_dipped_object_raises_the_level_and_a_full_tank_overflows() {
    let mut e = engine();
    let t = e
        .world
        .spawn((
            tank([1.0, 1.0, 1.0], &[("water", 0.95)]),
            Transform3d::IDENTITY,
        ))
        .id();
    let block = drop_body(&mut e, "steel", cube(0.25), Vec3::new(0.0, 0.3, 0.0));
    e.world.get_mut::<RigidBody3d>(block).unwrap().kind = BodyKind::Fixed;
    e.world.get_mut::<Transform3d>(block).unwrap().rotation = Vec3::ZERO;
    run(&mut e, 0.1);
    let content = e.world.get::<LiquidTank>(t).unwrap();
    assert!((content.levels[0] - 1.0).abs() < 1e-3);
    assert!(
        (content.volume() - 0.875).abs() < 1e-4,
        "{}",
        content.volume()
    );
}

#[test]
fn water_wets_then_dries_but_mercury_does_not_wet() {
    let mut e = engine();
    let pool = e.world.spawn((water("water"), Transform3d::IDENTITY)).id();
    let block = drop_body(&mut e, "concrete", cube(0.2), Vec3::new(0.0, -1.0, 0.0));
    let dry_friction = 0.123;
    e.world.get_mut::<Collider3d>(block).unwrap().friction = dry_friction;
    run(&mut e, 0.2);
    assert!(e.world.get::<RealMaterial>(block).unwrap().wet);
    let friction = e.world.get::<Collider3d>(block).unwrap().friction;
    assert_eq!(friction, dry_friction, "un réglage à la main est respecté");
    e.world.despawn(pool);
    e.world.get_mut::<WetFilm>(block).unwrap().seconds = Some(1.0);
    run(&mut e, 2.0);
    assert!(!e.world.get::<RealMaterial>(block).unwrap().wet);
    assert!(e.world.get::<WetFilm>(block).is_none());

    let mut e = engine();
    e.world.spawn((water("mercury"), Transform3d::IDENTITY));
    let block = drop_body(&mut e, "concrete", cube(0.2), Vec3::new(0.0, -0.1, 0.0));
    run(&mut e, 0.2);
    assert!(!e.world.get::<RealMaterial>(block).unwrap().wet);
}

#[test]
fn a_river_carries_what_floats_and_an_unknown_liquid_is_explained() {
    let mut e = engine();
    let mut river = water("water");
    river.flow = [1.5, 0.0];
    e.world.spawn((river, Transform3d::IDENTITY));
    let log = drop_body(&mut e, "ice", cube(0.2), Vec3::new(-15.0, 0.0, 0.0));
    run(&mut e, 10.0);
    let speed = e.world.get::<RigidBody3d>(log).unwrap().velocity.x;
    assert!((speed - 1.5).abs() < 0.1, "vitesse {speed}");
    e.world.spawn((water("eau_magique"), Transform3d::IDENTITY));
    run(&mut e, 0.1);
    let problems = &e.world.resource::<LiquidReport>().problems;
    assert!(problems[0].contains("eau_magique"), "{problems:?}");
}
