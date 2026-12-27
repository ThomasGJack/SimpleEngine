use se_audio::motor::{EngineLayout, EngineSound};
use se_command::EntityId;
use se_ecs::world::World;
use serde_json::{Map, Value, json};

use super::*;
use crate::real::RealCarParams;
use crate::{Vehicle, VehicleKind, VehicleParams};

fn said(text: &str) -> Block {
    describe_engine(text, None).unwrap_or_else(|e| panic!("{text} : {e}"))
}

#[test]
fn one_sentence_gives_the_engine_of_the_roadmap() {
    let b = said("un V8 6,2 L avec double sortie sport");
    let e = &b.engine;
    assert_eq!(
        (e.cylinders, e.layout, e.cross_plane),
        (8, EngineLayout::V, true)
    );
    assert_eq!(e.displacement, 6.2);
    let line = e.exhaust.unwrap();
    assert_eq!(line.outlets, 2);
    // Un V8 atmosphérique de 6,2 L de série donne 430 à 525 ch et 600 à 630 N·m.
    let f = b.output();
    assert!((420.0..530.0).contains(&f.horsepower()), "{f:?}");
    assert!((580.0..690.0).contains(&f.torque_nm), "{f:?}");
    let usual = said("un V8 6,2 L").engine.exhaust.unwrap();
    let whole = |l: Exhaust| l.muffler_l * l.outlets as f32;
    assert!(whole(line) < whole(usual));
}

#[test]
fn words_choose_every_setting() {
    let e = |t: &str| said(t).engine;
    assert_eq!(e("V6 3 litres à 90°").vee(), 90.0);
    assert_eq!(e("V6 3.0 L à 60 degrés").vee(), 60.0);
    assert_eq!(
        e("V8 5 L, ordre 1-5-4-2-6-3-7-8").firing_order,
        [1, 5, 4, 2, 6, 3, 7, 8]
    );
    assert!(e("V8 6.2 L à compresseur").supercharger > 0.5);
    assert!(e("quatre cylindres 2 L turbo").turbo > 0.5);
    assert!(e("6 cylindres en ligne diesel").diesel > 0.5);
    assert_eq!(e("flat-6 de 3,8 L").layout, EngineLayout::APlat);
    assert_eq!(e("boxer 4 cylindres").layout, EngineLayout::APlat);
    assert_eq!(e("W12 6 L").cylinders, 12);
    assert_eq!(e("un monocylindre de 125 cm3").displacement, 0.125);
    assert!(e("un vieux V8 5,7 L").wear > 0.5);
    assert!(said("un V8 froid").cold);
    assert_eq!(
        e("V8 course sans silencieux").exhaust.unwrap().muffler_l,
        0.0
    );
    assert_eq!(e("V8 simple sortie").exhaust.unwrap().outlets, 1);
    assert_eq!(e("4 cylindres double sortie").exhaust.unwrap().outlets, 2);
    let truck = said("6 cylindres diesel turbo de camion de 12,8 L");
    assert_eq!(truck.family, Family::Truck);
    assert!(truck.engine.redline_rpm < 2500.0);
    let moto = said("V2 de moto 1200 cm3 à 45°");
    assert_eq!((moto.family, moto.engine.vee()), (Family::Moto, 45.0));
    let strong = said("V8 6,2 L de 650 ch");
    assert!((strong.output().horsepower() - 650.0).abs() < 1.0);
    for (text, hint) in [
        ("une jolie voiture bleue", "V8 6,2 L"),
        ("V8 0,1 L de 900 ch", "ch"),
        ("V20", "1 à 16"),
        ("V8, ordre 1-2-3-4", "8 cylindres"),
        ("moteur électrique", "électrique"),
    ] {
        let e = describe_engine(text, None).map(|b| b.title);
        if text == "V20" {
            assert!(e.is_err());
            continue;
        }
        assert!(e.as_ref().unwrap_err().contains(hint), "{text} : {e:?}");
    }
}

#[test]
fn the_ready_blocks_are_worth_real_engines() {
    // Puissance (ch) de moteurs de série comparables.
    let known = [
        ("quatre-cylindres", 135.0, 200.0),
        ("quatre-turbo-sport", 230.0, 340.0),
        ("quatre-diesel", 115.0, 210.0),
        ("six-en-ligne", 210.0, 300.0),
        ("v6", 250.0, 340.0),
        ("six-a-plat", 380.0, 520.0),
        ("v8-compresseur", 600.0, 760.0),
        ("v10", 480.0, 680.0),
        ("v12", 600.0, 860.0),
        ("moto-mono", 35.0, 65.0),
        ("moto-bicylindre", 60.0, 110.0),
        ("moto-v2", 60.0, 125.0),
        ("moto-quatre", 140.0, 215.0),
        ("camion-quatre", 180.0, 290.0),
        ("camion-six", 440.0, 620.0),
        ("camion-v8", 580.0, 800.0),
    ];
    let mut wrong = Vec::new();
    for (name, low, high) in known {
        let b = block(name).unwrap();
        let ch = b.figures.horsepower();
        println!(
            "{name} : {} {ch:.0} ch, {:.0} N·m, {:.0} kg, {} tr/min",
            b.title, b.figures.torque_nm, b.figures.mass, b.engine.redline_rpm
        );
        if !(low..high).contains(&ch) {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    for (name, family, _) in BLOCKS {
        let b = block(name).unwrap();
        assert_eq!(b.family, family, "{name}");
        assert_eq!(b.engine, b.engine.safe(), "{name}");
    }
    assert!(block("v9").unwrap_err().contains("v8-sport"));
}

fn asked(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn car(params: VehicleParams) -> (World, EntityId) {
    let mut world = World::new();
    let id = EntityId(1);
    let mut vehicle = Vehicle::new(params.kind());
    vehicle.params = params;
    world.spawn((
        id,
        vehicle,
        crate::VehicleState::default(),
        crate::Seats::empty(2),
        se_ecs::Transform3d::IDENTITY,
    ));
    (world, id)
}

/// Valeur qu'écrit la commande dans `component` de `id`.
fn given(c: &se_command::Command, component: &str) -> Option<Value> {
    use se_command::Command;
    match c {
        Command::Batch { commands, .. } => commands.iter().rev().find_map(|c| given(c, component)),
        Command::SetComponent { name, value, .. } if name == component => Some(value.clone()),
        _ => None,
    }
}

#[test]
fn a_car_takes_the_power_the_weight_and_the_sound() {
    let p = RealCarParams::preset("propulsion").unwrap();
    let (mut world, id) = car(VehicleParams::RealCar(p));
    let c = engine_command(
        &mut world,
        id,
        &asked(json!({ "describe": "un V8 6,2 L avec double sortie sport" })),
    )
    .unwrap();
    let sound: EngineSound = serde_json::from_value(given(&c, "EngineSound").unwrap()).unwrap();
    let vehicle: Vehicle = serde_json::from_value(given(&c, "Vehicle").unwrap()).unwrap();
    let new = *vehicle.params.real_car().unwrap();
    assert!(new.power_kw > 2.0 * p.power_kw && new.mass > p.mass + 50.0);
    assert_eq!(new.redline_rpm, sound.redline_rpm);
    // Même vitesse au régime de puissance.
    let pace = |p: &RealCarParams| p.power_rpm / p.final_drive;
    assert!((pace(&new) / pace(&p) - 1.0).abs() < 1e-3);
    // Le moteur dessiné a la cylindrée demandée et ses deux lignes.
    let (plan, _) = crate::mechanics::plans(&vehicle, sound.clone(), None).unwrap();
    let plan = plan.unwrap();
    assert!((plan.displacement() - 6.2).abs() < 0.05 && plan.exhaust.outlets == 2);

    // Pièce par pièce : un compresseur ajoute de la puissance, un silencieux retiré un peu.
    let entity = se_ecs::find_entity(&mut world, id).unwrap();
    world.entity_mut(entity).insert((sound, vehicle));
    let kw = |world: &mut World, change: Value| {
        let c = engine_command(world, id, &asked(json!({ "change": change }))).unwrap();
        let v: Vehicle = serde_json::from_value(given(&c, "Vehicle").unwrap()).unwrap();
        v.params.real_car().unwrap().power_kw
    };
    assert!((kw(&mut world, json!({ "volume": 0.5 })) / new.power_kw - 1.0).abs() < 1e-3);
    assert!(kw(&mut world, json!({ "supercharger": 1.0 })) > 1.4 * new.power_kw);
    assert!(kw(&mut world, json!({ "wear": 1.0 })) < 0.9 * new.power_kw);
    let free = kw(
        &mut world,
        json!({ "exhaust": { "muffler_l": 0, "catalyst_l": 0 } }),
    );
    assert!(free > new.power_kw && free < 1.1 * new.power_kw);
    for (wrong, hint) in [
        (json!({ "change": { "piston": 1 } }), "piston"),
        (json!({ "change": { "exhaust": { "pot": 1 } } }), "litres"),
        (
            json!({ "change": { "exhaust": { "outlets": 3 } } }),
            "1 ou 2",
        ),
        (
            json!({ "change": { "firing_order": [1, 2] } }),
            "8 cylindres",
        ),
        (json!({ "moteur": 1 }), "describe"),
        (json!({}), "describe"),
        (json!({ "describe": "V8", "block": "v8" }), "pas les deux"),
    ] {
        let e = engine_command(&mut world, id, &asked(wrong.clone())).unwrap_err();
        assert!(e.contains(hint), "{wrong} : {e}");
    }
    let report = engine_report(&mut world, id).unwrap();
    assert_eq!(report["engine"], "V8 6,2 L");
    assert_eq!(report["firing_order"].as_array().unwrap().len(), 8);
}

#[test]
fn a_truck_a_built_car_and_a_moto_take_their_block() {
    for (example, name) in [
        ("camion", "camion-six"),
        ("berline", "v8-sport"),
        ("moto", "moto-v2"),
        ("sportive", "v12"),
    ] {
        let built = crate::workshop::example(example)
            .unwrap()
            .assemble()
            .unwrap();
        let (mut world, id) = car(VehicleParams::Built(std::sync::Arc::new(built)));
        let c = engine_command(&mut world, id, &asked(json!({ "block": name })))
            .unwrap_or_else(|e| panic!("{example} : {e}"));
        let v: Vehicle = serde_json::from_value(given(&c, "Vehicle").unwrap()).unwrap();
        let b = block(name).unwrap();
        let kw: f32 = (v.params.built().unwrap().design.parts.iter())
            .filter(|p| p.kind == crate::PartKind::Engine)
            .map(|p| p.get("power_kw"))
            .sum();
        assert!(
            (kw / b.figures.power_kw - 1.0).abs() < 0.01,
            "{example} : {kw}"
        );
        // La moto reçoit en plus l'objet 3D de son moteur.
        let text = format!("{c:?}");
        assert_eq!(text.contains(STAND_PREFIX), example == "moto", "{example}");
    }
    let (mut world, id) = car(Vehicle::new(VehicleKind::Boat).params);
    let e = engine_command(&mut world, id, &asked(json!({ "block": "v8" }))).unwrap_err();
    assert!(e.contains("moto"), "{e}");
}

#[test]
fn a_bare_engine_is_drawn_from_its_path_alone() {
    let mut seen = std::collections::BTreeSet::new();
    for (name, _, _) in BLOCKS {
        let e = block(name).unwrap().engine;
        for line in [false, true] {
            let path = stand_path(&e, line);
            let glb = stand_glb(&path).unwrap();
            assert!(
                glb.len() > 50_000 && glb.len() < 9_000_000,
                "{name} {line} : {}",
                glb.len()
            );
            assert_eq!(glb, crate::workshop::model_glb(&path).unwrap());
            seen.insert(path);
        }
    }
    assert_eq!(seen.len(), 2 * BLOCKS.len());
    for wrong in [
        "@atelier/moteur-",
        "@atelier/moteur-1-2",
        "@atelier/moteur-x",
    ] {
        assert!(stand_glb(wrong).is_none(), "{wrong}");
    }
    // Des nombres absurdes ne cassent rien.
    let mad = format!("{STAND_PREFIX}{}", ["4294967295"; 40].join("-"));
    assert!(stand_glb(&mad).is_some());
}
