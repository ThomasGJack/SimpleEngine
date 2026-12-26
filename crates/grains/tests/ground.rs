//! Sol meuble dans une scène : objets, personnages, décor, enregistrement.
#![allow(clippy::unwrap_used)]

use glam::{DVec3, Vec3};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{LooseGround, Mound, SoilKind, Transform3d};
use se_grains::GroundBed;
use se_physics::{
    BodyKind, CharacterController, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d,
};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_grains::install_loose_ground(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn ground(engine: &mut Engine, soil: SoilKind, deep: f32) -> Entity {
    let ground = LooseGround {
        depth: deep,
        ..LooseGround::new(soil, [6.0, 6.0])
    };
    engine.world.spawn((ground, Transform3d::default())).id()
}

fn bed(engine: &Engine, entity: Entity) -> &GroundBed {
    engine.world.get::<GroundBed>(entity).unwrap()
}

fn ticks(engine: &mut Engine, count: u32) {
    for _ in 0..count {
        engine.tick();
    }
}

#[test]
fn a_heavy_ball_sinks_and_a_light_one_does_not() {
    let mut e = engine();
    let sand = ground(&mut e, SoilKind::Sand, 0.5);
    let drop = |e: &mut Engine, x: f32, density: f32| {
        e.world
            .spawn((
                Transform3d::at(Vec3::new(x, 1.0, 0.0).as_dvec3()),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d {
                    density,
                    ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.3 })
                },
            ))
            .id()
    };
    let heavy = drop(&mut e, -1.5, 7800.0);
    let light = drop(&mut e, 1.5, 30.0);
    let before = {
        e.tick();
        bed(&e, sand).bed.total()
    };
    ticks(&mut e, 100);
    let hole = |e: &Engine, x: f64| bed(e, sand).height(DVec3::new(x, 0.0, 0.0)).unwrap();
    assert!(hole(&e, -1.5) < 0.44, "{}", hole(&e, -1.5));
    assert!(hole(&e, 1.5) > 0.47, "{}", hole(&e, 1.5));
    let y = |id| e.world.get::<Transform3d>(id).unwrap().translation.y;
    assert!(
        (f64::from(y(heavy)) - 0.3 - hole(&e, -1.5)).abs() < 0.06,
        "{}",
        y(heavy)
    );
    assert!(y(light) > 0.75);
    assert_eq!(bed(&e, sand).bed.total(), before);
}

#[test]
fn a_walker_leaves_footprints() {
    for (soil, low, high) in [(SoilKind::Sand, 0.01, 0.05), (SoilKind::Snow, 0.12, 0.26)] {
        let mut e = engine();
        let id = ground(&mut e, soil, 0.4);
        let mut who = CharacterController::default();
        who.input.wish = Vec3::X;
        e.world
            .spawn((Transform3d::at(Vec3::new(-2.0, 0.42, 0.0).as_dvec3()), who));
        ticks(&mut e, 40);
        let relief = &bed(&e, id).bed;
        let deepest = (0..61)
            .flat_map(|z| (0..61).map(move |x| glam::IVec2::new(x, z)))
            .map(|c| 0.4 - relief.top(c).unwrap())
            .zip((0..61).flat_map(|z| (0..61).map(move |x| (x, z))))
            .filter(|(_, (x, z))| (8..52).contains(x) && (8..52).contains(z))
            .map(|(d, _)| d)
            .fold(0.0, f32::max);
        assert!((low..high).contains(&deepest), "{soil:?} : {deepest}");
    }
}

#[test]
fn a_dune_lies_on_the_floor_and_survives_a_save() {
    let mut e = engine();
    // Dalle d'un mètre : le sable est posé dessus.
    e.world.spawn((
        Transform3d::at(Vec3::new(0.0, -0.3, 0.0).as_dvec3()),
        RigidBody3d::new(BodyKind::Fixed),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(5.0, 0.5, 5.0),
        }),
    ));
    let mut sand = LooseGround::new(SoilKind::Sand, [6.0, 6.0]);
    sand.mounds.push(Mound {
        at: [0.0, 0.0],
        radius: [2.5, 1.5],
        height: 0.8,
        yaw: 30.0,
    });
    let id = e.world.spawn((sand, Transform3d::default())).id();
    ticks(&mut e, 200);
    let top = bed(&e, id).height(DVec3::ZERO).unwrap();
    assert!((0.95..1.35).contains(&top), "{top}");
    let json = serde_json::to_string(bed(&e, id)).unwrap();
    let back: GroundBed = serde_json::from_str(&json).unwrap();
    assert_eq!(back.bed.total(), bed(&e, id).bed.total());
    assert_eq!(back.height(DVec3::ZERO), Some(top));
    e.world.despawn(id);
    e.tick();
    assert_eq!(
        e.world.resource::<se_physics::Physics3d>().static_count(),
        0
    );
}

#[test]
fn deep_snow_slows_a_walker_and_a_trodden_path_does_not() {
    let mut e = engine();
    ground(&mut e, SoilKind::Snow, 0.4);
    e.tick();
    let pace = |e: &Engine, p: DVec3| {
        let physics = e.world.get_resource::<se_physics::Physics3d>().unwrap();
        physics.pace_at(p)
    };
    let fresh = pace(&e, DVec3::new(0.0, 0.4, 0.0));
    // 40 cm de neige fraîche : un marcheur garde la moitié de son allure.
    assert!((0.4..0.65).contains(&fresh), "{fresh}");
    // Un pont au-dessus, ou le sol nu à côté, ne ralentit personne.
    assert_eq!(pace(&e, DVec3::new(0.0, 3.0, 0.0)), 1.0);
    assert_eq!(pace(&e, DVec3::new(9.0, 0.0, 0.0)), 1.0);
    // Une dalle lourde passe : la trace tassée se marche mieux.
    let slab = RigidBody3d::new(BodyKind::Dynamic);
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::new(0.8, 0.2, 0.8),
    };
    let slab = (
        Transform3d::at(DVec3::new(0.0, 0.7, 0.0)),
        slab,
        Collider3d {
            density: 7800.0,
            ..Collider3d::new(shape)
        },
    );
    let slab = e.world.spawn(slab).id();
    ticks(&mut e, 60);
    e.world.despawn(slab);
    ticks(&mut e, 5);
    let on = e.world.query::<&GroundBed>().single(&e.world).unwrap();
    let top = on.height(DVec3::ZERO).unwrap();
    let trodden = pace(&e, DVec3::new(0.0, top, 0.0));
    let f = on.footing(DVec3::new(0.0, top, 0.0));
    assert!(trodden > fresh + 0.2, "{fresh} puis {trodden} : {f:?}");
}
