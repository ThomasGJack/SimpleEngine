//! Phase 161 : l'eau qui coule dans une vraie scène (murs, ponts, barrages, vannes, pompes).
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::IdAllocator;
use se_core::Engine;
use se_ecs::{
    Climate, EntityId, Environment, FlowEdge, FlowPool, LiquidFlow, LiquidGate, LiquidLayer,
    LiquidSource, LiquidTank, Transform3d, Water, Weather, YearClock,
};
use se_liquid::{FlowField, install_liquids};
use se_physics::{
    BodyKind, CharacterController, CharacterInput, Collider3d, ColliderShape3d, Physics3dConfig,
    RigidBody3d,
};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn at(x: f32, y: f32, z: f32) -> Transform3d {
    Transform3d {
        translation: Vec3::new(x, y, z),
        ..Transform3d::default()
    }
}

/// Bloc immobile, posé par son centre.
fn block(engine: &mut Engine, center: [f32; 3], half: [f32; 3]) -> Entity {
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::from(half),
    };
    engine
        .world
        .spawn((at(center[0], center[1], center[2]), Collider3d::new(shape)))
        .id()
}

fn flow(engine: &mut Engine, flow: LiquidFlow) -> Entity {
    engine.world.spawn((flow, at(0.0, 0.0, 0.0))).id()
}

fn walled(size: [f32; 2], cell: f32) -> LiquidFlow {
    LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        ..LiquidFlow::new(size, cell)
    }
}

fn run(engine: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0) as u32 {
        engine.tick();
    }
    let faults = engine.take_new_faults();
    assert!(faults.is_empty(), "{faults:?}");
    let report = engine.world.resource::<se_liquid::LiquidReport>();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
}

fn depth(engine: &Engine, flow: Entity, x: f32, z: f32) -> f32 {
    let field = engine.world.get::<FlowField>(flow).unwrap();
    field
        .sample(Vec3::new(x, 0.0, z))
        .map_or(0.0, |s| s.depth())
}

fn volume(engine: &Engine, flow: Entity) -> f64 {
    engine.world.get::<FlowField>(flow).unwrap().grid().volume()
}

/// Un mur de 10 cm retient l'eau dans des cases de 1 m ; l'enlever inonde l'autre côté.
#[test]
fn a_thin_dam_holds_then_floods_when_it_is_gone() {
    let mut engine = engine();
    block(&mut engine, [0.0, -0.5, 0.0], [30.0, 0.5, 10.0]);
    let dam = block(&mut engine, [0.2, 2.0, 0.0], [0.05, 2.0, 11.0]);
    let pools = vec![FlowPool {
        level: 3.0,
        min: [-20.0, -10.0],
        max: [0.0, 10.0],
    }];
    let lake = flow(
        &mut engine,
        LiquidFlow {
            pools,
            ..walled([40.0, 20.0], 1.0)
        },
    );
    run(&mut engine, 10.0);
    let kept = volume(&engine, lake);
    assert!((kept - 1200.0).abs() < 0.1, "{kept} m³");
    assert_eq!(depth(&engine, lake, 10.0, 0.0), 0.0, "le barrage tient");
    engine.world.despawn(dam);
    run(&mut engine, 3.0);
    assert!(depth(&engine, lake, 10.0, 0.0) > 0.3, "l'eau passe");
    // Le temps que le va-et-vient d'un bord à l'autre s'éteigne.
    run(&mut engine, 900.0);
    let (a, b) = (
        depth(&engine, lake, -10.0, 0.0),
        depth(&engine, lake, 10.0, 0.0),
    );
    assert!((a - 1.5).abs() < 0.04 && (b - 1.5).abs() < 0.04, "{a} {b}");
    assert!((volume(&engine, lake) - kept).abs() < 1e-6);
}

/// De part et d'autre d'un mur mince, chaque côté garde sa hauteur jusqu'au mur.
#[test]
fn levels_do_not_mix_across_a_thin_wall() {
    let mut engine = engine();
    block(&mut engine, [0.0, -0.5, 0.0], [30.0, 0.5, 10.0]);
    block(&mut engine, [0.0, 2.0, 0.0], [0.05, 2.0, 11.0]);
    let pool = |level, x: [f32; 2]| FlowPool {
        level,
        min: [x[0], -10.0],
        max: [x[1], 10.0],
    };
    let lake = flow(
        &mut engine,
        LiquidFlow {
            pools: vec![pool(3.0, [-20.0, 0.0]), pool(1.0, [0.0, 20.0])],
            ..walled([40.0, 20.0], 1.0)
        },
    );
    run(&mut engine, 2.0);
    let field = engine.world.get::<FlowField>(lake).unwrap();
    for (x, level) in [(-0.2, 3.0), (-0.9, 3.0), (0.2, 1.0), (0.9, 1.0)] {
        let here = field.sample(Vec3::new(x, 0.5, 0.3)).unwrap();
        assert!((here.surface - level).abs() < 1e-3, "{x} : {here:?}");
        assert!(here.slope.length() < 1e-3, "{x} : {here:?}");
    }
}

/// L'eau contourne une maison et passe sous un pont.
#[test]
fn water_goes_around_houses_and_under_bridges() {
    let mut engine = engine();
    block(&mut engine, [0.0, -0.5, 0.0], [30.0, 0.5, 10.0]);
    block(&mut engine, [0.0, 3.0, 0.0], [3.0, 3.0, 4.0]);
    block(&mut engine, [8.0, 3.0, 0.0], [2.0, 0.2, 12.0]);
    let pools = vec![FlowPool {
        level: 2.0,
        min: [-20.0, -10.0],
        max: [-10.0, 10.0],
    }];
    let street = flow(
        &mut engine,
        LiquidFlow {
            pools,
            ..walled([40.0, 20.0], 1.0)
        },
    );
    run(&mut engine, 60.0);
    assert_eq!(
        depth(&engine, street, 0.5, 0.5),
        0.0,
        "la maison reste sèche"
    );
    for (x, z) in [(0.5, 7.5), (8.5, 0.5), (15.5, 0.5)] {
        assert!(depth(&engine, street, x, z) > 0.3, "sec en {x}, {z}");
    }
}

/// Une vanne fermée retient, entrouverte laisse passer le débit de Torricelli.
#[test]
fn a_gate_opens_and_closes() {
    let mut engine = engine();
    let pools = vec![FlowPool {
        level: 3.0,
        min: [-50.0, -10.0],
        max: [0.0, 10.0],
    }];
    let lake = flow(
        &mut engine,
        LiquidFlow {
            pools,
            ..walled([100.0, 20.0], 1.0)
        },
    );
    let gate = LiquidGate {
        width: 20.0,
        height: 4.0,
        opening: 0.0,
    };
    let gate = engine
        .world
        .spawn((
            gate,
            Transform3d {
                rotation: Vec3::new(0.0, 90.0, 0.0),
                ..Transform3d::default()
            },
        ))
        .id();
    run(&mut engine, 5.0);
    assert_eq!(depth(&engine, lake, 5.0, 0.0), 0.0);
    engine.world.get_mut::<LiquidGate>(gate).unwrap().opening = 0.05;
    run(&mut engine, 10.0);
    let side = |engine: &Engine| {
        let grid = engine.world.get::<FlowField>(lake).unwrap().grid();
        (50..100)
            .flat_map(|x| (0..20).map(move |z| (x, z)))
            .map(|(x, z)| f64::from(grid.depth(x, z)))
            .sum::<f64>()
    };
    let passed = side(&engine) / 10.0;
    let law = 20.0 * 0.61 * 0.2 * (2.0f64 * 9.81 * 2.9).sqrt();
    println!("vanne : {passed:.2} m³/s, loi {law:.2}");
    assert!((passed / law - 1.0).abs() < 0.12, "{passed} contre {law}");
    engine.world.get_mut::<LiquidGate>(gate).unwrap().opening = 0.0;
    engine.tick();
    let shut = side(&engine);
    run(&mut engine, 5.0);
    assert!((side(&engine) - shut).abs() < 1e-6, "refermée");
}

/// Une source verse son débit exact, une pompe remplit une cuve, rien ne se perd.
#[test]
fn a_spring_and_a_pump_keep_the_books() {
    let mut engine = engine();
    let pond = flow(&mut engine, walled([20.0, 20.0], 0.5));
    let tank_id = EntityId(900);
    let empty = LiquidTank {
        size: [2.0, 2.0, 2.0],
        layers: Vec::new(),
        outlet: None,
        levels: Vec::new(),
        glass: true,
    };
    let tank = engine
        .world
        .spawn((tank_id, empty, at(30.0, 0.0, 0.0)))
        .id();
    engine.world.insert_resource(IdAllocator::default());
    let source = |rate, into| LiquidSource {
        radius: 1.0,
        into,
        ..LiquidSource::new(rate)
    };
    engine.world.spawn((source(0.1, None), at(-5.0, 0.0, 0.0)));
    run(&mut engine, 60.0);
    assert!(
        (volume(&engine, pond) - 6.0).abs() < 1e-2,
        "{}",
        volume(&engine, pond)
    );
    engine
        .world
        .spawn((source(-0.05, Some(tank_id)), at(5.0, 0.0, 0.0)));
    run(&mut engine, 60.0);
    let stored: f64 = engine
        .world
        .get::<LiquidTank>(tank)
        .unwrap()
        .layers
        .iter()
        .map(|l: &LiquidLayer| l.volume)
        .sum();
    println!(
        "{:.4} m³ au sol, {stored:.4} m³ dans la cuve",
        volume(&engine, pond)
    );
    assert!(stored > 0.5);
    assert!((volume(&engine, pond) + stored - 12.0).abs() < 1e-2);
}

/// La pluie remplit une cour fermée à la bonne hauteur ; le sol absorbe.
#[test]
fn rain_fills_a_closed_yard() {
    let mut engine = engine();
    let wet = flow(
        &mut engine,
        LiquidFlow {
            rain: 360.0,
            ..walled([10.0, 10.0], 1.0)
        },
    );
    run(&mut engine, 100.0);
    let height = volume(&engine, wet) / 100.0;
    assert!((height - 0.01).abs() < 1e-4, "{height}");
    let mut flow = engine.world.get_mut::<LiquidFlow>(wet).unwrap();
    (flow.rain, flow.absorption) = (0.0, 720.0);
    run(&mut engine, 60.0);
    assert!(volume(&engine, wet) < 1e-3, "{}", volume(&engine, wet));
}

/// La pluie de la météo remplit un lac, pas une nappe de pétrole ; la neige attend au sol, puis sa
/// fonte rejoint l'eau pendant la journée.
#[test]
fn only_rain_and_melting_snow_feed_the_water() {
    let day = 100.0;
    let gained = |liquid: &str, weather: Weather, melt: f32| {
        let mut engine = engine();
        engine.world.spawn((
            Environment {
                weather,
                year: Some(YearClock {
                    seconds_per_day: day,
                    ..YearClock::default()
                }),
                ..Environment::default()
            },
            Climate {
                melt,
                ..Climate::default()
            },
        ));
        let wet = flow(
            &mut engine,
            LiquidFlow {
                liquid: liquid.to_owned(),
                ..walled([10.0, 10.0], 1.0)
            },
        );
        run(&mut engine, day);
        // Hauteur moyenne (mm).
        volume(&engine, wet) * 10.0
    };
    // Moins de 0,05 mm attend toujours son tour.
    let rain = gained("water", Weather::Rain, 0.0);
    assert!((rain - 12.0 * 100.0 / 3600.0).abs() < 0.06, "{rain} mm");
    assert_eq!(gained("crude_oil_light", Weather::Rain, 0.0), 0.0);
    assert_eq!(gained("water", Weather::Snow, 0.0), 0.0);
    let thaw = gained("water", Weather::Clear, 8.0);
    assert!((thaw - 8.0).abs() < 0.1, "{thaw} mm");
}

/// Le courant emporte une caisse, une bille d'acier reste au fond.
#[test]
fn a_flood_carries_a_crate() {
    let mut engine = engine();
    block(&mut engine, [0.0, -0.5, 0.0], [60.0, 0.5, 10.0]);
    block(&mut engine, [50.5, 2.0, 0.0], [0.5, 3.0, 10.0]);
    let pools = vec![FlowPool {
        level: 3.0,
        min: [-50.0, -4.0],
        max: [-20.0, 4.0],
    }];
    flow(
        &mut engine,
        LiquidFlow {
            pools,
            ..walled([100.0, 8.0], 0.5)
        },
    );
    let mut drop = |density: f32, z: f32| {
        let shape = ColliderShape3d::Box {
            half_extents: Vec3::splat(0.25),
        };
        engine
            .world
            .spawn((
                at(-10.0, 0.25, z),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d {
                    shape,
                    density,
                    ..Collider3d::new(ColliderShape3d::Sphere { radius: 1.0 })
                },
            ))
            .id()
    };
    let (wood, steel) = (drop(500.0, -2.0), drop(7850.0, 2.0));
    // La caisse part à la pointe de la vague, puis flotte une fois l'eau montée.
    run(&mut engine, 25.0);
    let x = |e| engine.world.get::<Transform3d>(e).unwrap().translation;
    println!("bois {:?}, acier {:?}", x(wood), x(steel));
    assert!(x(wood).x > 5.0 && x(wood).y > 0.3, "{:?}", x(wood));
    assert!(x(steel).x < x(wood).x - 5.0);
}

/// Une partie enregistrée en pleine inondation reprend au bit près.
#[test]
fn a_saved_flood_resumes_exactly() {
    let build = || {
        let mut engine = engine();
        block(&mut engine, [0.0, -0.5, 0.0], [30.0, 0.5, 10.0]);
        let pools = vec![FlowPool {
            level: 3.0,
            min: [-20.0, -10.0],
            max: [-10.0, 10.0],
        }];
        let lake = flow(
            &mut engine,
            LiquidFlow {
                pools,
                ..walled([40.0, 20.0], 1.0)
            },
        );
        run(&mut engine, 3.0);
        (engine, lake)
    };
    let (mut kept, lake) = build();
    let saved = kept
        .registry
        .get(&kept.world, lake, "FlowField")
        .unwrap()
        .unwrap();
    println!("{} octets", saved.to_string().len());
    let (mut loaded, other) = build();
    run(&mut loaded, 7.0);
    let registry = loaded.registry.clone();
    registry
        .insert(&mut loaded.world.entity_mut(other), "FlowField", saved)
        .unwrap();
    run(&mut kept, 5.0);
    run(&mut loaded, 5.0);
    let print = |e: &Engine, f| e.world.get::<FlowField>(f).unwrap().grid().fingerprint();
    assert_eq!(print(&kept, lake), print(&loaded, other));
}

fn walker(engine: &mut Engine, x: f32, y: f32, wish: Vec3) -> Entity {
    let input = CharacterInput {
        wish,
        ..CharacterInput::default()
    };
    let controller = CharacterController {
        input,
        ..CharacterController::default()
    };
    engine.world.spawn((controller, at(x, y, 0.0))).id()
}

fn place(engine: &Engine, entity: Entity) -> Vec3 {
    engine.world.get::<Transform3d>(entity).unwrap().translation
}

/// Dans l'eau, un personnage est freiné, puis nage la tête dehors ; il se hisse sur le bord.
#[test]
fn a_character_wades_swims_and_climbs_out() {
    let mut engine = engine();
    block(&mut engine, [0.0, -0.5, 0.0], [30.0, 0.5, 10.0]);
    // Un quai de 3 m, à droite.
    block(&mut engine, [20.0, 1.5, 0.0], [5.0, 1.5, 10.0]);
    let mut lake = |level: f32| {
        let water: Water =
            serde_json::from_value(serde_json::json!({ "size": [40.0, 20.0], "depth": 10.0 }))
                .unwrap();
        engine.world.spawn((water, at(0.0, level, 0.0))).id()
    };
    let sea = lake(0.5);
    let man = walker(&mut engine, -10.0, 0.0, Vec3::X * 4.0);
    run(&mut engine, 1.0);
    let from = place(&engine, man).x;
    run(&mut engine, 2.0);
    let speed = (place(&engine, man).x - from) / 2.0;
    println!("dans 50 cm d'eau : {speed:.2} m/s");
    assert!((1.2..2.2).contains(&speed), "{speed}");

    engine
        .world
        .get_mut::<Transform3d>(sea)
        .unwrap()
        .translation
        .y = 2.6;
    let stop = |engine: &mut Engine, wish: Vec3, jump: bool| {
        let mut c = engine.world.get_mut::<CharacterController>(man).unwrap();
        (c.input.wish, c.input.jump) = (wish, jump);
    };
    stop(&mut engine, Vec3::ZERO, false);
    run(&mut engine, 8.0);
    let feet = place(&engine, man).y;
    println!(
        "il flotte, pieds à {feet:.2} m, sommet à {:.2} m",
        feet + 1.8
    );
    assert!(feet + 1.8 > 2.75 && feet > 0.5, "{feet}");
    stop(&mut engine, Vec3::X * 4.0, false);
    run(&mut engine, 25.0);
    let edge = place(&engine, man);
    assert!(edge.x > 14.0 && edge.x < 15.0 && edge.y < 2.0, "{edge}");
    stop(&mut engine, Vec3::X * 4.0, true);
    run(&mut engine, 2.0);
    let dry = place(&engine, man);
    assert!(dry.y > 2.95 && dry.x > 15.0, "{dry}");
}

/// Un courant fort emporte un personnage immobile, un courant faible non.
#[test]
fn a_strong_current_sweeps_a_character_away() {
    for (speed, moved) in [(0.8, false), (3.0, true)] {
        let mut engine = engine();
        block(&mut engine, [0.0, -0.5, 0.0], [40.0, 0.5, 10.0]);
        let water: Water = serde_json::from_value(
            serde_json::json!({ "size": [80.0, 20.0], "depth": 10.0, "flow": [speed, 0.0] }),
        )
        .unwrap();
        engine.world.spawn((water, at(0.0, 0.6, 0.0)));
        let man = walker(&mut engine, 0.0, 0.0, Vec3::ZERO);
        run(&mut engine, 5.0);
        let x = place(&engine, man).x;
        println!("courant de {speed} m/s dans 60 cm : {x:.2} m en 5 s");
        assert_eq!(x > 3.0, moved, "{x}");
        assert!(moved || x.abs() < 0.01, "{x}");
    }
}

/// Une bouée monte et descend avec la houle, à la hauteur que donne `surface_at`.
#[test]
fn a_buoy_rides_the_waves() {
    let mut engine = engine();
    let water: Water = serde_json::from_value(
        serde_json::json!({ "size": [400.0, 400.0], "depth": 50.0, "wave_height": 0.8 }),
    )
    .unwrap();
    engine.world.spawn((water, at(0.0, 0.0, 0.0)));
    let shape = ColliderShape3d::Sphere { radius: 0.4 };
    let buoy = engine
        .world
        .spawn((
            at(0.0, 0.0, 0.0),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d {
                density: 500.0,
                ..Collider3d::new(shape)
            },
        ))
        .id();
    run(&mut engine, 5.0);
    let (mut low, mut high, mut off) = (f32::MAX, f32::MIN, 0.0_f32);
    for _ in 0..400 {
        engine.tick();
        let p = place(&engine, buoy);
        let basins = engine.world.resource::<se_liquid::Basins>();
        let surface = basins.surface_at(p).unwrap().surface;
        (low, high) = (low.min(p.y), high.max(p.y));
        off = off.max((p.y - surface).abs());
    }
    println!("bouée entre {low:.2} et {high:.2} m, écart à la surface {off:.2} m");
    assert!(high - low > 0.15 && off < 0.2, "{low} {high} {off}");
}

fn surface(engine: &Engine, flow: Entity, x: f32, z: f32) -> f32 {
    let field = engine.world.get::<FlowField>(flow).unwrap();
    field.sample(Vec3::new(x, 0.1, z)).unwrap().surface
}

/// Archimède : une caisse posée dans un bassin fait monter l'eau de son volume immergé, et l'eau
/// redescend quand on l'enlève.
#[test]
fn a_floating_crate_raises_the_level() {
    let mut engine = engine();
    block(&mut engine, [0.0, -0.5, 0.0], [12.0, 0.5, 12.0]);
    let pool = FlowPool {
        level: 2.0,
        min: [-10.0; 2],
        max: [10.0; 2],
    };
    let water = LiquidFlow {
        pools: vec![pool],
        ..walled([20.0, 20.0], 0.5)
    };
    let id = flow(&mut engine, water);
    let half = Vec3::new(2.0, 0.5, 2.0);
    run(&mut engine, 0.5);
    let start = volume(&engine, id);
    let shape = ColliderShape3d::Box { half_extents: half };
    let mut collider = Collider3d::new(shape);
    collider.density = 500.0;
    let body = RigidBody3d::new(BodyKind::Dynamic);
    let barge = engine.world.spawn((at(0.0, 2.3, 0.0), collider, body)).id();
    // Moyennes et plus grand écart sur 30 s : l'eau d'un bassin fermé clapote longtemps.
    let watch = |engine: &mut Engine| {
        let (mut displaced, mut level, mut most) = (0.0, 0.0, 0.0f32);
        for _ in 0..300 {
            run(engine, 0.1);
            let field = engine.world.get::<FlowField>(id).unwrap();
            let edge = [[8.0, 8.0], [-8.0, 8.0], [8.0, -8.0], [-8.0, -8.0]]
                .map(|[x, z]| surface(engine, id, x, z));
            displaced += field.grid().displaced() / 300.0;
            level += edge.iter().sum::<f32>() / 1200.0;
            most = edge.iter().fold(most, |m, e| m.max((e - 2.02).abs()));
        }
        println!("place prise {displaced:.3} m³, niveau {level:.4} m, clapot {most:.3} m");
        (displaced, level, most)
    };
    let (_, _, first) = watch(&mut engine);
    run(&mut engine, 60.0);
    let (displaced, level, last) = watch(&mut engine);
    // 16 m³ à moitié plus légers que l'eau : 8 m³ immergés, 2 cm de plus sur 400 m².
    assert!((displaced - 8.0).abs() < 0.1, "{displaced}");
    assert!((level - 2.02).abs() < 0.005, "{level}");
    assert!(last < first, "{first} puis {last}");
    assert_eq!(volume(&engine, id), start);
    engine.world.despawn(barge);
    run(&mut engine, 1.0);
    let (_, level, _) = watch(&mut engine);
    let field = engine.world.get::<FlowField>(id).unwrap();
    assert_eq!(field.grid().displaced(), 0.0);
    assert_eq!(field.grid().drift(), 0.0);
    assert!((level - 2.0).abs() < 0.005, "{level}");
}

/// Un bateau pousse une vague devant lui, laisse un creux derrière, et son sillage s'ouvre.
#[test]
fn a_boat_pushes_a_bow_wave() {
    let mut engine = engine();
    block(&mut engine, [0.0, -0.5, 0.0], [82.0, 0.5, 32.0]);
    let pool = FlowPool {
        level: 3.0,
        min: [-80.0, -30.0],
        max: [80.0, 30.0],
    };
    let water = LiquidFlow {
        pools: vec![pool],
        ..walled([160.0, 60.0], 0.5)
    };
    let id = flow(&mut engine, water);
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::new(4.0, 1.0, 1.5),
    };
    let hull = RigidBody3d::new(BodyKind::Kinematic);
    let start = -60.0;
    let boat = engine
        .world
        .spawn((at(start, 3.2, 0.0), Collider3d::new(shape), hull))
        .id();
    run(&mut engine, 30.0);
    let speed = 4.0;
    for tick in 1..=400 {
        let mut place = engine.world.get_mut::<Transform3d>(boat).unwrap();
        place.translation.x = start + speed * tick as f32 * 0.05;
        engine.tick();
    }
    let x = start + speed * 20.0;
    let (bow, under) = (
        surface(&engine, id, x + 5.0, 0.25),
        surface(&engine, id, x, 0.25),
    );
    let side = surface(&engine, id, x - 20.0, 12.0) - 3.0;
    let ahead = surface(&engine, id, x + 25.0, 0.25);
    println!("étrave {bow:.3}, sous la coque {under:.3}, côté {side:.3}, devant {ahead:.3}");
    // Bernoulli : l'eau accélère sous la coque et sa surface s'y creuse.
    assert!(bow > 3.1 && bow < 4.0, "{bow}");
    assert!(under < 2.9 && under > 2.0, "{under}");
    let field = engine.world.get::<FlowField>(id).unwrap();
    assert_eq!(field.grid().drift(), 0.0);
}

/// Une caisse qui tombe de haut soulève une gerbe ; posée doucement, non. L'eau revient toute.
#[test]
fn a_falling_crate_throws_a_crown_of_water() {
    // De 2 cm : 0,6 m/s à l'entrée, bien sous la vitesse (1 m/s) où l'eau commence à gicler.
    for (from, splashes) in [(4.0_f32, true), (0.32, false)] {
        let mut engine = engine();
        let mut pond = walled([10.0, 10.0], 0.25);
        pond.pools = vec![FlowPool {
            level: 1.0,
            min: [-5.0; 2],
            max: [5.0; 2],
        }];
        let pond = flow(&mut engine, pond);
        run(&mut engine, 1.0);
        let before = volume(&engine, pond);
        engine.world.spawn((
            at(0.0, 1.0 + from, 0.0),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d {
                density: 500.0,
                ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.3 })
            },
        ));
        let (mut most, mut highest) = (0, 0.0_f32);
        for _ in 0..40 {
            engine.tick();
            if let Some(d) = engine.world.get::<se_liquid::LiquidDrops>(pond) {
                most = most.max(d.drops.len());
                highest = d.drops.iter().fold(highest, |h, d| h.max(d.at.y - 1.0));
            }
        }
        println!("lâchée de {from} m : {most} gouttes, jusqu'à {highest:.2} m");
        assert_eq!(most > 50, splashes);
        if splashes {
            assert!((0.5..5.0).contains(&highest), "{highest}");
        }
        run(&mut engine, 10.0);
        let after = volume(&engine, pond);
        println!("eau : {before:.6} puis {after:.6} m³");
        assert!((after - before).abs() < 1e-4 * before);
    }
}
