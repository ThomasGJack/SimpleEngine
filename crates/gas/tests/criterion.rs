//! Critère de la phase 156, sur la simulation complète (gaz, vent et physique).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_command::{Command, EntityId, Signal, Signals, entity_by_id};
use se_core::Engine;
use se_ecs::{Environment, GasVolume, SmokeFire, Transform3d};
use se_gas::*;
use se_physics::{Physics3dConfig, RigidBody3d};

fn scene() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    install_gas(&mut engine);
    se_wind::install_wind(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine.world.init_resource::<Signals>();
    engine.world.spawn(Environment::default());
    engine
}

fn run(engine: &mut Engine, plan: Result<Plan, String>) -> EntityId {
    let plan = plan.unwrap();
    let Command::Batch { commands, .. } = plan.command.clone() else {
        panic!("lot attendu");
    };
    assert!(!commands.is_empty());
    let registry = engine.registry.clone();
    plan.command.apply(&mut engine.world, &registry).unwrap();
    plan.id
}

fn volume(engine: &mut Engine, request: VolumeRequest) -> EntityId {
    let plan = volume_command(&mut engine.world, request);
    run(engine, plan)
}

fn link(engine: &mut Engine, request: LinkRequest) -> EntityId {
    let plan = link_command(&mut engine.world, request);
    run(engine, plan)
}

fn seconds(engine: &mut Engine, s: f32) {
    for _ in 0..(s * 20.0).round() as usize {
        engine.tick();
    }
}

fn gas(engine: &mut Engine, id: EntityId) -> GasVolume {
    let e = entity_by_id(&mut engine.world, id).unwrap();
    engine.world.get::<GasVolume>(e).unwrap().clone()
}

fn place(engine: &mut Engine, id: EntityId) -> Vec3 {
    let e = entity_by_id(&mut engine.world, id).unwrap();
    engine.world.get::<Transform3d>(e).unwrap().translation
}

fn of_kind(kind: &str) -> VolumeRequest {
    VolumeRequest {
        kind: Some(kind.into()),
        ..VolumeRequest::default()
    }
}

/// Un réservoir chauffé suit `P2 = P1 T2 / T1`, à 2 % près.
#[test]
fn a_heated_tank_follows_the_formula() {
    let mut engine = scene();
    let id = volume(
        &mut engine,
        VolumeRequest {
            heating: Some(1000.0),
            insulated: Some(true),
            ..of_kind("tank")
        },
    );
    let cold = gas(&mut engine, id);
    seconds(&mut engine, 60.0);
    let hot = gas(&mut engine, id);
    // 60 kJ dans 1,6 kg d'air : c_v = 718 J/(kg.K).
    let rise = hot.temperature - cold.temperature;
    let expected = 60_000.0 / (cold.mass() * 721.0);
    assert!(
        (rise / expected - 1.0).abs() < 0.02,
        "{rise} contre {expected}"
    );
    let formula = cold.pressure * hot.temperature / cold.temperature;
    assert!(
        (hot.pressure / formula - 1.0).abs() < 0.02,
        "{} {formula}",
        hot.pressure
    );
    assert!((hot.mass() - cold.mass()).abs() < 1e-12);
}

/// Un vérin de 5 cm à 6 bars pousse avec 1 178 N : il lève 115 kg, pas 125.
#[test]
fn a_five_centimetre_cylinder_pushes_1180_newtons() {
    for chamber in [false, true] {
        for (mass, lifts) in [(115.0, true), (125.0, false)] {
            let mut engine = scene();
            // 10 m³ à 6 bars : la pression ne baisse pas quand la tige sort.
            let supply = chamber.then(|| {
                volume(
                    &mut engine,
                    VolumeRequest {
                        pressure: Some(6.0),
                        size: Some([2.0, 3.0, 2.0]),
                        position: Some([8.0, 2.0, 0.0]),
                        breakable: Some(false),
                        ..of_kind("tank")
                    },
                )
            });
            let plan = piston_command(
                &mut engine.world,
                PistonRequest {
                    diameter: Some(0.05),
                    pressure: Some(6.0),
                    chamber: supply,
                    ..PistonRequest::default()
                },
            );
            let rod = run(&mut engine, plan);
            let start = place(&mut engine, rod);
            // Une charge posée sur la tige, guidée comme elle.
            let top = start.y + 0.175;
            let load: Vec<(&str, serde_json::Value)> = vec![
                (
                    "Transform3d",
                    serde_json::json!({ "translation": [0.0, top + 0.1, 0.0] }),
                ),
                ("RigidBody3d", serde_json::json!({ "lock_rotation": true })),
                (
                    "Collider3d",
                    serde_json::json!({
                        "shape": { "box": { "half_extents": [0.2, 0.1, 0.2] } },
                        "density": mass / 0.032
                    }),
                ),
            ];
            let registry = engine.registry.clone();
            Command::CreateEntity {
                id: Some(EntityId(900)),
                components: load.into_iter().map(|(n, v)| (n.to_owned(), v)).collect(),
                scene_order: None,
            }
            .apply(&mut engine.world, &registry)
            .unwrap();
            // Arrivée en butée, la charge s'envole de la tige puis la renfonce : sans frottement,
            // rien n'amortit ce va-et-vient. On juge le point le plus haut, pas un instant du rebond.
            let mut up = 0.0f32;
            for _ in 0..80 {
                engine.tick();
                up = up.max(place(&mut engine, EntityId(900)).y - top - 0.1);
            }
            let e = entity_by_id(&mut engine.world, rod).unwrap();
            let force = engine.world.get::<se_ecs::GasPiston>(e).unwrap().force;
            assert!((force - 1178.0).abs() < 12.0, "{force} N");
            assert_eq!(up > 0.2, lifts, "chambre {chamber}, {mass} kg : {up} m");
        }
    }
}

/// Deux pièces reliées s'équilibrent sans perdre de gaz.
#[test]
fn two_rooms_even_out_without_losing_gas() {
    let mut engine = scene();
    let a = volume(
        &mut engine,
        VolumeRequest {
            pressure: Some(0.5),
            ..of_kind("room")
        },
    );
    let b = volume(
        &mut engine,
        VolumeRequest {
            position: Some([6.0, 0.0, 0.0]),
            size: Some([2.0, 2.5, 3.0]),
            gas: Some("azote".into()),
            ..of_kind("room")
        },
    );
    link(
        &mut engine,
        LinkRequest {
            from: Some(a),
            to: Some(b),
            diameter: Some(0.1),
            ..LinkRequest::default()
        },
    );
    let total = gas(&mut engine, a).mass() + gas(&mut engine, b).mass();
    let nitrogen = |v: &GasVolume| -> f64 {
        v.contents
            .iter()
            .filter(|p| p.gas == "nitrogen_gas")
            .map(|p| p.mass)
            .sum()
    };
    let before = nitrogen(&gas(&mut engine, b));
    seconds(&mut engine, 120.0);
    let (a, b) = (gas(&mut engine, a), gas(&mut engine, b));
    assert!(
        (a.pressure / b.pressure - 1.0).abs() < 1e-4,
        "{} {}",
        a.pressure,
        b.pressure
    );
    assert!(((a.mass() + b.mass()) / total - 1.0).abs() < 1e-9);
    assert!(((nitrogen(&a) + nitrogen(&b)) / before - 1.0).abs() < 1e-9);
}

/// Un ballon d'hélium monte, le même rempli d'air ne monte pas.
#[test]
fn a_helium_balloon_rises_and_an_air_balloon_does_not() {
    let rise = |gas: &str| {
        let mut engine = scene();
        let id = volume(
            &mut engine,
            VolumeRequest {
                gas: Some(gas.into()),
                position: Some([0.0, 5.0, 0.0]),
                ..of_kind("balloon")
            },
        );
        seconds(&mut engine, 4.0);
        let e = entity_by_id(&mut engine.world, id).unwrap();
        let speed = engine.world.get::<RigidBody3d>(e).unwrap().velocity.y;
        (place(&mut engine, id).y - 5.0, speed)
    };
    let (helium, speed) = rise("helium");
    // Portance 146 mN moins 37 mN d'enveloppe : 2,3 m/s à l'équilibre avec la traînée.
    assert!(
        helium > 5.0 && (speed - 2.3).abs() < 0.4,
        "{helium} m, {speed} m/s"
    );
    let (air, _) = rise("air");
    assert!(air < -2.0, "{air}");
}

/// La paroi décide quand le réservoir éclate, et l'onde pousse ce qui l'entoure.
#[test]
fn an_overheated_tank_bursts_and_pushes_things_away() {
    let mut engine = scene();
    // Acier de 0,5 mm, rayon 20 cm : 360 MPa × 0,5 / 200 = 9 bars.
    let id = volume(
        &mut engine,
        VolumeRequest {
            position: Some([0.0, 1.0, 0.0]),
            shell: Some(ShellRequest {
                material: Some("acier".into()),
                thickness_mm: Some(0.5),
            }),
            heating: Some(20_000.0),
            insulated: Some(true),
            ..of_kind("tank")
        },
    );
    let near = volume(
        &mut engine,
        VolumeRequest {
            position: Some([3.0, 1.0, 0.0]),
            ..of_kind("balloon")
        },
    );
    let mut burst = None;
    for _ in 0..600 {
        let before = gas(&mut engine, id).pressure;
        engine.tick();
        if gas(&mut engine, id).burst {
            burst = Some(before);
            break;
        }
    }
    let burst = burst.expect("il devait éclater") - SEA_LEVEL;
    assert!((burst / 9.0e5 - 1.0).abs() < 0.02, "{burst}");
    let report = engine.world.resource::<GasReport>().clone();
    let blast = &report.blasts[0];
    assert_eq!(blast.kind, "burst");
    // Énergie de Brode : 9 bars × 151 L / 0,4 = 340 kJ.
    assert!(
        (blast.energy / 340e3 - 1.0).abs() < 0.05,
        "{}",
        blast.energy
    );
    assert!(
        blast.hits.iter().any(|h| h.id == near && h.speed > 1.0),
        "{:?}",
        blast.hits
    );
    let (signals, _) = engine.world.resource::<Signals>().since(0);
    assert!(
        signals
            .into_iter()
            .any(|s| matches!(s, Signal::Burst { entity, .. } if *entity == id))
    );
    assert!(gas(&mut engine, id).contents.is_empty());
}

/// Une fuite de gaz remplit la cuisine ; l'étincelle fait sauter les vitres.
#[test]
fn a_gas_leak_explodes_once_the_room_is_in_the_flammable_range() {
    let mut engine = scene();
    let room = volume(
        &mut engine,
        VolumeRequest {
            size: Some([4.0, 2.5, 3.0]),
            shell: Some(ShellRequest {
                material: Some("glass".into()),
                thickness_mm: Some(12.0),
            }),
            ..of_kind("room")
        },
    );
    let ignite =
        |engine: &mut Engine| ignite_command(&mut engine.world, IgniteRequest { id: room });
    assert!(
        ignite(&mut engine)
            .unwrap_err()
            .contains("aucun gaz combustible")
    );
    let bottle = volume(
        &mut engine,
        VolumeRequest {
            size: Some([0.3, 0.5, 0.3]),
            gas: Some("propane".into()),
            mass: Some(3.0),
            ..of_kind("tank")
        },
    );
    link(
        &mut engine,
        LinkRequest {
            from: Some(bottle),
            diameter: Some(0.004),
            ..LinkRequest::default()
        },
    );
    // Un trou sous la porte : la pièce ne se met pas en pression.
    link(
        &mut engine,
        LinkRequest {
            from: Some(room),
            diameter: Some(0.05),
            ..LinkRequest::default()
        },
    );
    seconds(&mut engine, 5.0);
    assert!(
        ignite(&mut engine)
            .unwrap_err()
            .contains("il en faut au moins")
    );
    seconds(&mut engine, 175.0);
    let plan = ignite(&mut engine);
    run(&mut engine, plan);
    seconds(&mut engine, 2.0);
    let report = engine.world.resource::<GasReport>().clone();
    let blast = report.blasts.first().expect("explosion attendue");
    assert_eq!((blast.id, blast.kind), (room, "explosion"));
    // Une vitre cède à quelques dizaines de millibars, bien avant les 9 bars d'un vase clos.
    assert!(blast.pressure < 0.3e5, "{}", blast.pressure);
    assert!(blast.energy > 3e6, "{}", blast.energy);
    let e = entity_by_id(&mut engine.world, room).unwrap();
    assert!(engine.world.get::<SmokeFire>(e).is_some());
}

/// Cabine percée à 10 000 m : elle se vide, et ce qui est près du trou est aspiré.
#[test]
fn a_pierced_cabin_empties_and_sucks_things_out() {
    let mut engine = scene();
    let cabin = volume(
        &mut engine,
        VolumeRequest {
            position: Some([0.0, 10_000.0, 0.0]),
            pressure: Some(0.5),
            breakable: Some(false),
            ..of_kind("cabin")
        },
    );
    let start = gas(&mut engine, cabin).pressure;
    assert!((start - air_pressure(10_000.0) - 0.5e5).abs() < 1.0);
    let hole = link(
        &mut engine,
        LinkRequest {
            from: Some(cabin),
            position: Some([1.25, 10_000.0, 0.0]),
            diameter: Some(0.3),
            ..LinkRequest::default()
        },
    );
    engine.tick();
    engine.tick();
    let flow = engine.world.resource::<GasReport>().flows[0].clone();
    assert!(
        flow.id == hole && flow.sonic && flow.speed > 200.0,
        "{flow:?}"
    );
    let pull = {
        engine.tick();
        let field = engine.world.resource::<se_wind::WindField>();
        field.at(Vec3::new(0.7, 10_000.0, 0.0)).x
    };
    assert!(pull > 5.0, "{pull} m/s");
    seconds(&mut engine, 10.0);
    let end = gas(&mut engine, cabin).pressure;
    assert!((end / air_pressure(10_000.0) - 1.0).abs() < 0.01, "{end}");
}

/// L'eau pèse 1 bar tous les 10 m, l'air s'allège avec l'altitude.
#[test]
fn pressure_grows_with_depth_and_falls_with_altitude() {
    let mut engine = scene();
    let plan = se_liquid::surface_command(
        &mut engine.world,
        se_liquid::SurfaceRequest {
            depth: Some(100.0),
            ..se_liquid::SurfaceRequest::default()
        },
    )
    .unwrap();
    let registry = engine.registry.clone();
    plan.command.apply(&mut engine.world, &registry).unwrap();
    let deep = surroundings(&mut engine.world, Vec3::new(0.0, -30.0, 0.0));
    let expected = SEA_LEVEL + 998.2 * 9.81 * 30.0;
    assert!((deep.pressure / expected - 1.0).abs() < 1e-3, "{deep:?}");
    let high = surroundings(&mut engine.world, Vec3::new(0.0, 8849.0, 0.0));
    assert!((high.pressure / 31_440.0 - 1.0).abs() < 0.01, "{high:?}");
    // Une bulle d'air souple à 30 m : quatre fois plus petite.
    let bubble = volume(
        &mut engine,
        VolumeRequest {
            position: Some([0.0, -30.0, 0.0]),
            gas: Some("air".into()),
            size: Some([1.0; 3]),
            mass: Some(0.5),
            movable: Some(false),
            ..of_kind("balloon")
        },
    );
    engine.tick();
    let state = describe_state(&mut engine.world, Some(bubble)).unwrap();
    let liters = state["volumes"][0]["volume_liters"].as_f64().unwrap();
    assert!(
        (liters / (0.5 / 1.204 * 1000.0 * SEA_LEVEL / expected) - 1.0).abs() < 0.02,
        "{liters}"
    );
}

/// Une vitre de sous-marin trop mince cède vers l'intérieur.
#[test]
fn a_weak_hull_implodes() {
    let mut engine = scene();
    let plan = se_liquid::surface_command(
        &mut engine.world,
        se_liquid::SurfaceRequest {
            depth: Some(500.0),
            ..se_liquid::SurfaceRequest::default()
        },
    )
    .unwrap();
    let registry = engine.registry.clone();
    plan.command.apply(&mut engine.world, &registry).unwrap();
    let hull = |y: f32, mm: f32| VolumeRequest {
        position: Some([0.0, f64::from(y), 0.0]),
        size: Some([2.0; 3]),
        shape: Some(se_ecs::GasShape::Sphere),
        mass: Some(5.0),
        gas: Some("air".into()),
        shell: Some(ShellRequest {
            material: Some("steel".into()),
            thickness_mm: Some(mm),
        }),
        ..of_kind("room")
    };
    let good = volume(&mut engine, hull(-300.0, 10.0));
    let bad = volume(&mut engine, hull(-300.0, 3.0));
    engine.tick();
    assert!(!gas(&mut engine, good).burst && gas(&mut engine, bad).burst);
    assert_eq!(
        engine.world.resource::<GasReport>().blasts[0].kind,
        "implosion"
    );
}

/// Un compresseur remplit une bouteille jusqu'à sa limite, et l'air s'y échauffe.
#[test]
fn a_compressor_fills_a_bottle_up_to_its_limit() {
    let mut engine = scene();
    let bottle = volume(
        &mut engine,
        VolumeRequest {
            pressure: Some(0.0),
            insulated: Some(true),
            ..of_kind("tank")
        },
    );
    link(
        &mut engine,
        LinkRequest {
            to: Some(bottle),
            pump: Some(PumpRequest {
                flow: Some(600.0),
                max_pressure: Some(8.0),
                on: None,
            }),
            ..LinkRequest::default()
        },
    );
    seconds(&mut engine, 30.0);
    let half = gas(&mut engine, bottle);
    // 300 L aspirés en plus des 151 L du départ.
    let expected = (300.0 + 150.8) * 1e-3 * 1.2041;
    assert!(
        (half.mass() / expected - 1.0).abs() < 0.01,
        "{}",
        half.mass()
    );
    assert!(half.temperature > 330.0, "{}", half.temperature);
    seconds(&mut engine, 120.0);
    let full = gas(&mut engine, bottle).pressure - SEA_LEVEL;
    assert!((full / 8e5 - 1.0).abs() < 0.01, "{full}");
}

/// Le recul d'une bouteille percée la fait partir comme une fusée.
#[test]
fn a_broken_valve_turns_a_bottle_into_a_rocket() {
    let mut engine = scene();
    let bottle = volume(
        &mut engine,
        VolumeRequest {
            pressure: Some(200.0),
            size: Some([0.2, 1.4, 0.2]),
            shell: Some(ShellRequest {
                material: None,
                thickness_mm: Some(8.0),
            }),
            position: Some([0.0, 2.0, 0.0]),
            movable: Some(true),
            ..of_kind("tank")
        },
    );
    link(
        &mut engine,
        LinkRequest {
            from: Some(bottle),
            position: Some([0.0, 1.3, 0.0]),
            diameter: Some(0.02),
            ..LinkRequest::default()
        },
    );
    seconds(&mut engine, 1.0);
    let y = place(&mut engine, bottle).y;
    assert!(y > 4.0, "{y}");
}

/// Kinney et Graham : 1 kg de TNT à 5 m donne environ 28 kPa.
#[test]
fn the_shock_wave_matches_the_measured_tables() {
    let near = shock(TNT, 5.0).pressure;
    assert!((near / 27.0e3 - 1.0).abs() < 0.1, "{near}");
    // Même effet à distance réduite égale : 1000 fois l'énergie, 10 fois plus loin.
    let far = shock(TNT * 1000.0, 50.0);
    assert!((far.pressure / near - 1.0).abs() < 1e-9);
    assert!((far.duration / shock(TNT, 5.0).duration - 10.0).abs() < 1e-6);
}

/// Un volume fermé en acier tient l'explosion : la pression monte à 8 bars en moins d'une seconde.
#[test]
fn a_closed_vessel_burns_at_the_measured_rate() {
    let mut engine = scene();
    let id = volume(
        &mut engine,
        VolumeRequest {
            size: Some([1.0; 3]),
            shape: Some(se_ecs::GasShape::Sphere),
            mix: Some(vec![
                PartRequest {
                    gas: "air".into(),
                    share: Some(90.5),
                    mass: None,
                },
                PartRequest {
                    gas: "methane".into(),
                    share: Some(9.5),
                    mass: None,
                },
            ]),
            ..of_kind("room")
        },
    );
    let plan = ignite_command(&mut engine.world, IgniteRequest { id });
    run(&mut engine, plan);
    let mut last = gas(&mut engine, id).pressure;
    let mut fastest = 0.0_f64;
    for _ in 0..40 {
        engine.tick();
        let now = gas(&mut engine, id).pressure;
        fastest = fastest.max((now - last) / 0.05);
        last = last.max(now);
    }
    assert!((last / 8.9e5 - 1.0).abs() < 0.08, "{last}");
    // Indice de violence du méthane : 55 bar.m/s mesurés en sphère de 20 L à 1 m³.
    let index = fastest / 1e5 * std::f64::consts::FRAC_PI_6.cbrt();
    assert!((25.0..80.0).contains(&index), "{index}");
}

/// Une onde de choc casse une vitre ou un mur selon leur matière, leur taille et la distance.
#[test]
fn a_blast_breaks_windows_far_away_and_walls_close_by() {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_destruction::register_destruction_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    install_gas(&mut engine);
    se_destruction::install_physics_with_destruction(&mut engine, Physics3dConfig::default());
    engine.world.init_resource::<Signals>();
    engine.world.spawn(Environment::default());
    let mut panel = |id: u64, x: f32, half: Vec3, matter: &str| {
        engine.world.spawn((
            EntityId(id),
            Transform3d::from_xyz(x, half.y, 0.0),
            se_physics::Collider3d::new(se_physics::ColliderShape3d::Box { half_extents: half }),
            se_ecs::RealMaterial {
                material: matter.into(),
                finish: "raw".into(),
                wet: false,
            },
            se_destruction::Breakable::default(),
        ));
    };
    let glass = Vec3::new(0.002, 0.6, 0.6);
    let brick = Vec3::new(0.11, 1.25, 2.0);
    panel(10, 8.0, glass, "glass");
    panel(11, -150.0, glass, "glass");
    panel(12, 0.0, brick, "brick");
    let mut blast = |tnt: f32| {
        let request = BlastRequest {
            position: Some([-5.0, 1.0, 0.0]),
            tnt: Some(tnt),
            ..BlastRequest::default()
        };
        let plan = blast_command(&mut engine.world, request);
        run(&mut engine, plan);
        for _ in 0..12 {
            engine.tick();
        }
        let ruins = engine.world.resource::<se_destruction::Ruins>();
        ruins.history().map(|r| r.id.unwrap().0).collect::<Vec<_>>()
    };
    // 1 kg de TNT : la vitre à 13 m casse, celle à 145 m et le mur à 5 m tiennent.
    assert_eq!(blast(1.0), [10]);
    // 50 kg : le mur aussi.
    assert_eq!(blast(50.0)[..2], [10, 12]);
}

/// La même charge pousse un mur porteur dans son équilibre (phase 160) : il tombe sous 20 kg de
/// TNT à 5 m, pas sous 50 g.
#[test]
fn a_blast_topples_a_bearing_wall() {
    for (tnt, falls) in [(0.05, false), (20.0, true)] {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        install_gas(&mut engine);
        se_destruction::install_physics_with_destruction(&mut engine, Physics3dConfig::default());
        engine.world.init_resource::<Signals>();
        engine.world.spawn(Environment::default());
        engine.world.spawn((
            EntityId(900),
            Transform3d::from_xyz(0.0, -0.5, 0.0),
            se_physics::Collider3d::new(se_physics::ColliderShape3d::Box {
                half_extents: Vec3::new(30.0, 0.5, 30.0),
            }),
        ));
        let wall = se_destruction::structure::build::StructureRequest {
            kind: Some(se_destruction::structure::build::StructureKind::Wall),
            ..Default::default()
        };
        let registry = engine.registry.clone();
        let made = se_destruction::structure::build::structure_command(
            &mut engine.world,
            &registry,
            &wall,
        )
        .unwrap();
        made.plan
            .command
            .apply(&mut engine.world, &registry)
            .unwrap();
        engine.run_ticks(5);
        let request = BlastRequest {
            position: Some([0.0, 1.0, 5.0]),
            tnt: Some(tnt),
            ..BlastRequest::default()
        };
        let plan = blast_command(&mut engine.world, request);
        run(&mut engine, plan);
        engine.run_ticks(20);
        let wall = se_command::entity_by_id(&mut engine.world, made.plan.id).unwrap();
        let stands = se_destruction::structure::bearing(&engine.world, wall);
        assert_eq!(!stands, falls, "{tnt} kg de TNT");
    }
}

/// Un fût d'acier de 200 L tient plusieurs bars à l'intérieur, mais s'écrase quand on y fait le
/// vide ; une bouteille épaisse, non.
#[test]
fn a_thin_drum_collapses_under_vacuum() {
    let library = se_matter::Library::builtin().unwrap();
    let drum = |thickness: f32| GasVolume {
        shell: Some(se_ecs::GasShell {
            material: "steel".into(),
            thickness,
            temperature: None,
        }),
        ..GasVolume::new(se_ecs::GasShape::Cylinder, [0.57, 0.85, 0.57])
    };
    let burst = burst_pressure(&drum(0.001), library).unwrap().unwrap();
    let crush = collapse_pressure(&drum(0.001), library).unwrap().unwrap();
    println!("fût : {burst} Pa dedans, {crush} Pa dehors");
    assert!(burst > 5e5 && crush < 0.7 * SEA_LEVEL && crush > 0.2 * SEA_LEVEL);
    assert!(collapse_pressure(&drum(0.004), library).unwrap().unwrap() > SEA_LEVEL);
}

/// Une bouteille de propane prise dans un feu : sa paroi chauffe, la pression monte, puis
/// l'acier ramolli cède. La même bouteille loin du feu ne change pas.
#[test]
fn a_propane_bottle_in_a_fire_heats_up_then_bursts() {
    let mut engine = scene();
    let bottle = |x: f32| VolumeRequest {
        position: Some([f64::from(x), 1.0, 0.0]),
        gas: Some("propane".into()),
        mass: Some(5.0),
        shell: Some(ShellRequest {
            material: Some("steel".into()),
            thickness_mm: Some(2.0),
        }),
        ..of_kind("tank")
    };
    let hot = volume(&mut engine, bottle(0.0));
    let far = volume(&mut engine, bottle(60.0));
    engine.world.spawn((
        EntityId(500),
        Transform3d::from_xyz(0.0, 0.2, 0.0),
        SmokeFire {
            power: 1500.0,
            ..SmokeFire::default()
        },
    ));
    seconds(&mut engine, 60.0);
    let (early, calm) = (gas(&mut engine, hot), gas(&mut engine, far));
    let wall = early.shell.as_ref().unwrap().temperature.unwrap();
    println!(
        "après 1 min : paroi {wall} K, gaz {} K, {} Pa",
        early.temperature, early.pressure
    );
    assert!(wall > 400.0 && early.temperature > 300.0 && early.pressure > calm.pressure);
    assert!(calm.shell.as_ref().unwrap().temperature.is_none());
    let mut minutes = 1.0;
    while !gas(&mut engine, hot).burst && minutes < 30.0 {
        seconds(&mut engine, 30.0);
        minutes += 0.5;
    }
    println!("éclate après {minutes} min");
    assert!((2.0..30.0).contains(&minutes) && !gas(&mut engine, far).burst);
}

/// Une explosion en route ne souffle pas la scène chargée ensuite.
#[test]
fn a_shock_wave_stops_with_its_scene() {
    let mut engine = scene();
    let request = BlastRequest {
        position: Some([0.0, 1.0, 0.0]),
        tnt: Some(1.0e6),
        ..BlastRequest::default()
    };
    let plan = blast_command(&mut engine.world, request);
    run(&mut engine, plan);
    engine.tick();
    assert_eq!(engine.world.resource::<GasReport>().blasts.len(), 1);
    let next = r#"{ "version": 1, "entities": [{ "components": {
        "Transform3d": { "translation": [0, 500, 0] }, "RigidBody3d": {},
        "Collider3d": { "shape": { "sphere": { "radius": 0.5 } } } } }] }"#;
    se_core::load_scene_str(&mut engine.world, &engine.registry, next, "suite").unwrap();
    seconds(&mut engine, 3.0);
    assert!(engine.world.resource::<GasReport>().blasts.is_empty());
    let mut bodies = engine.world.query::<(&Transform3d, &RigidBody3d)>();
    let (t, _) = bodies.single(&engine.world).unwrap();
    assert!(
        t.translation.x.abs() < 0.01 && t.translation.y < 500.0,
        "{}",
        t.translation
    );
}

/// Le son d'une explosion suit la même loi que son onde de choc, une fois loin.
#[test]
fn the_noise_of_a_blast_is_its_shock_wave_far_away() {
    use se_audio::contact::{blast_duration, blast_level};
    for energy in [4.6e4_f64, 4.6e6, 4.6e8] {
        let away = 200.0 * (energy / TNT).cbrt();
        let wave = shock(energy, away);
        let at_one_metre = 20.0 * (wave.pressure * away / 20e-6).log10();
        let level = f64::from(blast_level(energy as f32));
        assert!((level - at_one_metre).abs() < 0.1, "{level} {at_one_metre}");
        let duration = f64::from(blast_duration(energy as f32));
        assert!((duration / wave.duration - 1.0).abs() < 0.02, "{duration}");
    }
}

/// Une bouteille qui éclate fait du bruit pour le joueur, pas seulement pour les PNJ.
#[test]
fn a_charge_is_heard() {
    use se_audio::contact::{WorldSoundKind, WorldSounds, install_world_sounds};
    let mut engine = scene();
    install_world_sounds(&mut engine).unwrap();
    engine.world.spawn((
        EntityId(77),
        se_ecs::GasBlast {
            tnt: 0.1,
            vanish: false,
        },
        Transform3d::from_xyz(0.0, 1.0, 0.0),
    ));
    for _ in 0..3 {
        engine.tick();
    }
    let sounds = engine.world.resource::<WorldSounds>();
    let blasts = sounds
        .recent()
        .filter(|s| s.kind == WorldSoundKind::Blast)
        .count();
    assert_eq!(blasts, 1);
}

/// Une bouteille percée siffle tant qu'elle se vide, puis se tait.
#[test]
fn a_leak_hisses_until_the_bottle_is_empty() {
    use se_audio::contact::{WorldSounds, install_world_sounds};
    let mut engine = scene();
    install_world_sounds(&mut engine).unwrap();
    let bottle = volume(
        &mut engine,
        VolumeRequest {
            pressure: Some(10.0),
            size: Some([0.2, 0.6, 0.2]),
            position: Some([0.0, 2.0, 0.0]),
            ..of_kind("tank")
        },
    );
    link(
        &mut engine,
        LinkRequest {
            from: Some(bottle),
            position: Some([0.0, 1.6, 0.0]),
            diameter: Some(0.01),
            ..LinkRequest::default()
        },
    );
    let jets = |engine: &Engine| -> Vec<f32> {
        let sounds = engine.world.resource::<WorldSounds>();
        let jets = sounds.rubs().iter().filter(|r| r.jet);
        jets.map(|r| r.level).collect()
    };
    seconds(&mut engine, 0.2);
    let start = jets(&engine);
    assert_eq!(start.len(), 1);
    assert!((70.0..140.0).contains(&start[0]), "{start:?}");
    seconds(&mut engine, 30.0);
    assert!(jets(&engine).is_empty(), "{:?}", jets(&engine));
}

/// Un tuyau reste branché à ses volumes quand la scène est rechargée, même si leurs numéros ont
/// changé.
#[test]
fn a_reloaded_scene_keeps_its_pipes() {
    let mut engine = scene();
    // Des numéros loin de ceux qu'une scène rechargée distribue.
    for name in ["a", "b", "c"] {
        let id = volume(&mut engine, of_kind("tank"));
        let e = entity_by_id(&mut engine.world, id).unwrap();
        engine.world.entity_mut(e).insert(se_ecs::Name::new(name));
    }
    let first = named(&mut engine, "a");
    let e = entity_by_id(&mut engine.world, first).unwrap();
    engine.world.despawn(e);
    let (from, to) = (named(&mut engine, "b"), named(&mut engine, "c"));
    let pipe = LinkRequest {
        from: Some(from),
        to: Some(to),
        diameter: Some(0.05),
        ..LinkRequest::default()
    };
    link(&mut engine, pipe);
    let e = entity_by_id(&mut engine.world, to).unwrap();
    for part in &mut engine.world.get_mut::<GasVolume>(e).unwrap().contents {
        part.mass *= 0.2;
    }
    let text = se_core::scene_to_string(&mut engine.world, &engine.registry).unwrap();

    let mut again = scene();
    for _ in 0..7 {
        volume(&mut again, of_kind("tank"));
    }
    let registry = again.registry.clone();
    se_core::load_scene_str(&mut again.world, &registry, &text, "test").unwrap();
    se_command::assign_ids(&mut again.world, &registry);
    let (from, to) = (named(&mut again, "b"), named(&mut again, "c"));
    seconds(&mut again, 20.0);
    let (a, b) = (gas(&mut again, from).pressure, gas(&mut again, to).pressure);
    assert!((a / b - 1.0).abs() < 0.02, "{a} Pa et {b} Pa");
}

fn named(engine: &mut Engine, name: &str) -> EntityId {
    let mut query = engine.world.query::<(&EntityId, &se_ecs::Name)>();
    let found = query.iter(&engine.world).find(|(_, n)| n.0 == name);
    found.map(|(id, _)| *id).unwrap()
}
