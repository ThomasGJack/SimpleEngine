//! Phase 167 en réseau, avec 100 ms de latence : une moto, un camion et sa semi-remorque, un
//! train qui prend un aiguillage et une pelleteuse. Chacun prédit le sien, wagons et bras
//! compris, et voit bouger les remorques des autres.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;
use se_command::entity_by_id;
use se_ecs::{ComponentRegistry, Transform3d};
use se_net::{ClientOptions, LagSettings, MoveInput, NetClient, NetId, Player, ServerConfig};
use se_vehicle::controls::{
    BUTTON_HANDBRAKE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP, BUTTON_YAW_RIGHT, drive_input,
};
use se_vehicle::workshop::{Place, Wish, edit};
use se_vehicle::{
    VehicleClient, VehicleUnit, WorldGround, enter_vehicle, register_vehicle_components,
};
use server::GameServer;

/// Joueur, exemple, parties mobiles attendues, touches selon le temps (s).
type Driver = (&'static str, &'static str, usize, fn(f32) -> MoveInput);

const DRIVERS: [Driver; 4] = [
    ("Alice", "moto", 0, |t| drive_input(1, i8::from(t > 4.0), 0)),
    ("Bob", "camion-remorque", 1, |t| {
        drive_input(1, i8::from(t > 4.0), 0)
    }),
    ("Chloé", "train", 5, |_| drive_input(1, -1, 0)),
    ("David", "pelleteuse", 5, |t| {
        drive_input(
            i8::from(t < 5.0),
            i8::from(t > 3.0),
            BUTTON_HANDBRAKE | BUTTON_THROTTLE_UP,
        )
    }),
];

/// Poses des parties mobiles du véhicule `entity`, dans l'ordre.
fn units(world: &mut World, entity: Entity) -> Vec<Transform3d> {
    let mut list: Vec<(usize, Transform3d)> = world
        .query::<(&VehicleUnit, &Transform3d)>()
        .iter(world)
        .filter(|(u, _)| u.vehicle == entity)
        .map(|(u, t)| (u.index, *t))
        .collect();
    list.sort_unstable_by_key(|(i, _)| *i);
    list.into_iter().map(|(_, t)| t).collect()
}

#[test]
fn trailers_trains_and_arms_are_predicted_and_seen() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = DRIVERS
        .iter()
        .map(|(name, ..)| {
            let mut options = ClientOptions::new(udp, *name);
            options.lag = LagSettings {
                latency: Duration::from_millis(50),
                jitter: Duration::from_millis(5),
                loss: 0.0,
            };
            NetClient::connect(options).unwrap()
        })
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_vehicle_components(&mut registry).unwrap();
    let mut mirrors: Vec<World> = DRIVERS.iter().map(|_| World::new()).collect();
    let mut wheels: Vec<VehicleClient> = DRIVERS.iter().map(|_| VehicleClient::new()).collect();

    let mut cars: Vec<Entity> = Vec::new();
    let mut started = Instant::now();
    let mut last = Instant::now();
    let mut top = [0.0f32; 4];
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        let world = &mut game.engine.world;
        if cars.is_empty() {
            let here: Vec<(Entity, String)> = world
                .query::<(Entity, &Player)>()
                .iter(world)
                .map(|(e, p)| (e, p.name.clone()))
                .collect();
            if here.len() == DRIVERS.len() {
                let mut lay = |wish: serde_json::Value| {
                    let wish = serde_json::from_value(wish).unwrap();
                    let (command, id, _) = edit::rails_command(world, None, &wish).unwrap();
                    command.apply_forward(world, &game.engine.registry).unwrap();
                    id
                };
                let line = lay(serde_json::json!({ "points": [[0, 700], [0, -300]] }));
                lay(serde_json::json!({ "siding_of": line, "position": [0, 383] }));
                for (i, (name, example, ..)) in DRIVERS.iter().enumerate() {
                    let wish = Wish {
                        example: Some((*example).to_owned()),
                        ..Wish::default()
                    };
                    // Hors du sol posé dans la scène (1 cm plus haut), absent du client d'essai.
                    let place = Place {
                        name: (*name).to_owned(),
                        at: Vec2::new([-30.0, -15.0, 0.0, 15.0][i], 400.0),
                        ..Place::default()
                    };
                    let (command, id) =
                        edit::create_command(world, wish.design().unwrap().0, &place).unwrap();
                    command.apply_forward(world, &game.engine.registry).unwrap();
                    let car = entity_by_id(world, id).unwrap();
                    let player = here.iter().find(|(_, n)| n == name).unwrap().0;
                    enter_vehicle(world, player, car, Some(0)).unwrap();
                    cars.push(car);
                }
                started = now;
            }
        }
        let since = (now - started).as_secs_f32();
        for (i, (_, _, _, keys)) in DRIVERS.iter().enumerate() {
            let input = if !cars.is_empty() && since > 1.0 && since < 9.0 {
                keys(since - 1.0)
            } else {
                drive_input(0, 0, 0)
            };
            players[i].update(dt, input);
            let own = players[i]
                .control()
                .and_then(|c| players[i].mirror_entity(c.state.net_id));
            wheels[i].update(
                &players[i],
                &WorldGround::new(&mirrors[i], own),
                dt.as_secs_f32(),
            );
            players[i].sync_world(&mut mirrors[i], &registry);
            wheels[i].sync_world(&players[i], &mut mirrors[i], dt.as_secs_f32());
            if let Some(s) = wheels[i].predicted_state() {
                top[i] = top[i].max(s.velocity.length());
            }
        }
        if !cars.is_empty() && since > 11.0 {
            break;
        }
        assert!(now < deadline, "test trop long");
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    for (i, (_, example, count, _)) in DRIVERS.iter().enumerate() {
        let s = wheels[i].stats();
        println!(
            "{example} : {:.0} km/h, {} états relus, {} corrections, écart max {:.4} m",
            top[i] * 3.6,
            s.reconciliations,
            s.corrections,
            s.max_correction
        );
        assert!(s.reconciliations > 50, "{example} : {s:?}");
        assert!(
            s.corrections * 10 <= s.reconciliations && s.max_correction < 0.5,
            "{example} : {s:?}"
        );
        let truth = units(&mut game.engine.world, cars[i]);
        assert_eq!(truth.len(), *count, "{example}");
        let net_id = game.engine.world.get::<NetId>(cars[i]).unwrap().0;
        for (k, mirror) in mirrors.iter_mut().enumerate() {
            // Chacun voit les véhicules proches ; le sien est toujours là.
            let Some(there) = players[k].mirror_entity(net_id) else {
                assert_ne!(k, i, "{example} : absent chez son conducteur");
                continue;
            };
            let seen = units(mirror, there);
            assert_eq!(seen.len(), *count, "{example} vu par {}", DRIVERS[k].0);
            for (a, b) in truth.iter().zip(&seen) {
                let gap = a.translation.distance(b.translation);
                // Encore en roue libre à la fin : les autres le voient 0,2 s en retard, son
                // conducteur 0,4 s en avance (aller-retour et marge des entrées).
                let shift = if k == i { 0.5 } else { 0.3 };
                let late = 0.4 + shift * top[i];
                assert!(gap < late, "{example} vu par {} : {gap} m", DRIVERS[k].0);
            }
        }
    }
    assert!(top[0] > 15.0 && top[1] > 4.0 && top[2] > 4.0, "{top:?}");
    let train = game.engine.world.get::<se_vehicle::VehicleState>(cars[2]);
    let rail = train.unwrap().land.rail;
    assert_ne!(
        rail.links[0].rail, 0,
        "à cheval sur l'aiguillage : {rail:?}"
    );
    let arm = wheels[3].predicted_state().unwrap().land.arm;
    assert!(arm.slew.abs() > 0.5 && arm.links[0] > 0.1, "{arm:?}");
}

/// Un conducteur creuse le terrain : sa charge et le sol sont les mêmes chez lui.
#[test]
fn a_driver_digs_without_corrections() {
    let assets = std::env::temp_dir().join(format!("se_creuse_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(assets.join("scenes")).unwrap();
    let scene = assets.join("scenes/champ.sescene");
    let land = serde_json::json!({ "version": 2, "entities": [ { "components": {
        "Name": "champ", "Terrain": { "path": "champ.seterrain" } } } ] });
    std::fs::write(&scene, land.to_string()).unwrap();
    se_terrain::Terrain::flat("champ", Vec2::splat(80.0), 0.5, 0.0)
        .unwrap()
        .save(&assets.join("champ.seterrain"))
        .unwrap();
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        scene: Some(scene),
        ..ServerConfig::default()
    };
    let mut game = GameServer::new(&config).unwrap();
    let mut options = ClientOptions::new(game.net.local_addr().unwrap(), "Zoé");
    options.lag = LagSettings {
        latency: Duration::from_millis(50),
        jitter: Duration::from_millis(5),
        loss: 0.0,
    };
    let mut player = NetClient::connect(options).unwrap();
    let mut view = se_core::Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut view.registry).unwrap();
    register_vehicle_components(&mut view.registry).unwrap();
    se_terrain::install_terrain_solids(&mut view, assets.clone()).unwrap();
    se_physics::add_physics3d_systems(&mut view, se_physics::Physics3dConfig::default());
    let mut water = se_liquid::stream::FlowReceiver::default();
    let mut wheel = VehicleClient::new();

    let mut car = None;
    let mut started = Instant::now();
    let mut last = started;
    let mut full = 0.0f32;
    let deadline = started + Duration::from_secs(60);
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        let world = &mut game.engine.world;
        let here = world
            .query_filtered::<Entity, bevy_ecs::query::With<Player>>()
            .iter(world)
            .next();
        if let (None, Some(driver)) = (car, here) {
            let wish = Wish {
                example: Some("pelleteuse".into()),
                ..Wish::default()
            };
            let (command, id) =
                edit::create_command(world, wish.design().unwrap().0, &Place::default()).unwrap();
            command.apply_forward(world, &game.engine.registry).unwrap();
            let entity = entity_by_id(world, id).unwrap();
            enter_vehicle(world, driver, entity, Some(0)).unwrap();
            car = Some(entity);
            started = now;
        }
        let since = (now - started).as_secs_f32();
        // Bras tendu, dents en terre, balancier ramené, godet refermé, flèche levée.
        let (up, keys) = match since {
            t if car.is_none() || t < 1.5 => (0, 0),
            t if t < 2.2 => (0, BUTTON_THROTTLE_UP),
            t if t < 3.8 => (-1, 0),
            t if t < 5.4 => (0, BUTTON_THROTTLE_DOWN),
            t if t < 6.6 => (0, BUTTON_YAW_RIGHT),
            t if t < 7.6 => (1, 0),
            _ => (0, 0),
        };
        player.update(dt, drive_input(up, 0, BUTTON_HANDBRAKE | keys));
        let own = player
            .control()
            .and_then(|c| player.mirror_entity(c.state.net_id));
        wheel.update(
            &player,
            &WorldGround::new(&view.world, own),
            dt.as_secs_f32(),
        );
        player.sync_world(&mut view.world, &view.registry);
        wheel.sync_world(&player, &mut view.world, dt.as_secs_f32());
        water.update(&mut player, &mut view.world, dt.as_secs_f32());
        se_terrain::terrain_solids_system(&mut view.world);
        if let Some(s) = wheel.predicted_state() {
            full = full.max(s.land.arm.soil);
        }
        if car.is_some() && since > 10.0 {
            break;
        }
        assert!(now < deadline, "test trop long");
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    let real = game
        .engine
        .world
        .get::<se_vehicle::VehicleState>(car.unwrap())
        .unwrap()
        .land
        .arm
        .soil;
    let stats = wheel.stats();
    let seen = wheel.predicted_state().unwrap().land.arm.soil;
    let wear = |world: &mut World| {
        let mut query = world.query::<&se_terrain::TerrainWear>();
        query.iter(world).next().cloned().unwrap_or_default()
    };
    let (there, here) = (wear(&mut game.engine.world), wear(&mut view.world));
    println!(
        "godet : {real:.0} kg au serveur, {seen:.0} kg chez le conducteur (au plus {full:.0}) ; {} corrections sur {}, écart max {:.4} m ; trou {:.2} et {:.2} m³",
        stats.corrections,
        stats.reconciliations,
        stats.max_correction,
        there.dug(),
        here.dug()
    );
    assert!(real > 500.0 && (real - seen).abs() < 20.0, "{real} {seen}");
    assert!((full - real) < 0.2 * real, "{full} {real}");
    assert!((there.dug() - here.dug()).abs() < 0.03 * there.dug());
    assert!(
        stats.corrections * 10 <= stats.reconciliations && stats.max_correction < 0.1,
        "{stats:?}"
    );
    let _ = std::fs::remove_dir_all(&assets);
}
