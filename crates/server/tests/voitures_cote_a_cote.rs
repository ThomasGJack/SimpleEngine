//! Deux joueurs roulent côte à côte avec 120 ms d'aller-retour : chacun doit voir l'autre là où
//! le serveur jugera leur choc, et non plusieurs mètres en arrière.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use glam::{DVec3, Vec2};
use se_command::entity_by_id;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Transform3d};
use se_net::{ClientOptions, LagSettings, NetClient, NetId, Player, ServerConfig};
use se_vehicle::controls::drive_input;
use se_vehicle::workshop::{Place, Wish, edit};
use se_vehicle::{
    VehicleClient, VehicleHull, WorldGround, enter_vehicle, register_vehicle_components,
};
use server::GameServer;

const NAMES: [&str; 2] = ["Alice", "Bob"];

fn at(world: &World, entity: Entity) -> DVec3 {
    world.get::<Transform3d>(entity).unwrap().position()
}

#[test]
fn each_driver_sees_the_other_where_the_hit_is_judged() {
    side_by_side(false, false);
}

/// Une image sur quatre dure trois fois plus que la durée annoncée à l'affichage : la voiture
/// d'à côté ne doit pas sembler accélérer, ni sauter en avant.
#[test]
fn a_long_frame_does_not_throw_the_other_car_forward() {
    side_by_side(true, false);
}

/// Tout s'arrête 0,4 s au départ (chargement, antivirus) : le retard pris ne reste pas.
#[test]
fn a_freeze_does_not_leave_the_players_late() {
    side_by_side(false, true);
}

/// Image annoncée à l'affichage quand elles sont irrégulières.
const FRAME: Duration = Duration::from_millis(16);

/// Un gel de la machine en pleine mesure retarde les commandes d'un joueur le temps que le serveur
/// les rattrape (deux à trois secondes) : l'écart est alors normal. Un gel de 80 ms suffit pour
/// 0,9 m ; avec des images irrégulières, 47 ms toutes les demi-secondes donnent 0,45 m de
/// médiane. La scène est rejouée, et la dernière fois rien n'est excusé.
fn side_by_side(uneven: bool, freeze: bool) {
    for _ in 0..2 {
        match race(uneven, freeze, Duration::from_millis(35)) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant la route : on recommence"),
        }
    }
    assert_eq!(race(uneven, freeze, Duration::MAX), None);
}

/// Joue et vérifie la scène. Rien n'est vérifié, et l'arrêt est renvoyé, si la machine s'est figée
/// plus de `frozen` entre deux tours de boucle, une fois les voitures lancées.
/// `uneven` : images irrégulières, toutes annoncées comme durant [`FRAME`].
/// `freeze` : un gel de 0,4 s, voulu, au départ des voitures.
fn race(uneven: bool, mut freeze: bool, frozen: Duration) -> Option<Duration> {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let udp = game.net.local_addr().unwrap();
    let mut players = NAMES.map(|name| {
        let mut options = ClientOptions::new(udp, name);
        options.lag = LagSettings {
            latency: Duration::from_millis(60),
            jitter: Duration::from_millis(5),
            loss: 0.0,
        };
        NetClient::connect(options).unwrap()
    });
    let mut registry = ComponentRegistry::with_base_components();
    register_vehicle_components(&mut registry).unwrap();
    let mut mirrors = [World::new(), World::new()];
    let mut wheels = [VehicleClient::new(), VehicleClient::new()];

    let mut cars: Vec<Entity> = Vec::new();
    // Position de chaque voiture sur le serveur, tick par tick.
    let mut truth: BTreeMap<u32, [DVec3; 2]> = BTreeMap::new();
    // (tick du choc, voiture vue, telle que reçue, telle que montrée)
    let mut seen: Vec<(f64, usize, DVec3, DVec3)> = Vec::new();
    let mut inside = 0.0f64;
    // Arrivée de la voiture d'en face chez chaque joueur, en ticks après sa création.
    let mut created = 0;
    let mut arrived = [None::<u32>; 2];
    let mut started = Instant::now();
    let mut last = Instant::now();
    let mut longest = Duration::ZERO;
    let (mut frame, mut last_frame) = (0u32, Instant::now());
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
            if here.len() == NAMES.len() {
                for (i, name) in NAMES.iter().enumerate() {
                    let wish = Wish {
                        example: Some("berline".to_owned()),
                        ..Wish::default()
                    };
                    let place = Place {
                        name: (*name).to_owned(),
                        at: Vec2::new(-30.0 + 4.0 * i as f32, 400.0),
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
                created = game.net.tick();
            }
        } else {
            truth.insert(game.net.tick(), [at(world, cars[0]), at(world, cars[1])]);
        }
        let since = (now - started).as_secs_f32();
        if freeze && !cars.is_empty() && since > 1.0 {
            freeze = false;
            std::thread::sleep(Duration::from_millis(400));
        } else if !cars.is_empty() && (1.6..8.0).contains(&since) {
            longest = longest.max(dt);
        }
        let long = if frame.is_multiple_of(4) { 3 } else { 1 };
        let show = !uneven || now - last_frame >= FRAME * long;
        if show {
            (frame, last_frame) = (frame + 1, now);
        }
        let shown_for = if uneven { FRAME } else { dt };
        for i in 0..2 {
            let gas = i8::from(!cars.is_empty() && since > 1.0);
            players[i].update(dt, drive_input(gas, 0, 0));
            let own = players[i]
                .control()
                .and_then(|c| players[i].mirror_entity(c.state.net_id));
            wheels[i].update(
                &players[i],
                &WorldGround::new(&mirrors[i], own),
                dt.as_secs_f32(),
            );
            if !show {
                continue;
            }
            players[i].sync_world(&mut mirrors[i], &registry);
            let other = cars
                .get(1 - i)
                .and_then(|car| game.engine.world.get::<NetId>(*car))
                .and_then(|id| players[i].mirror_entity(id.0));
            let raw = other.map(|e| at(&mirrors[i], e));
            if raw.is_some() {
                arrived[i].get_or_insert(game.net.tick() - created);
            }
            wheels[i].sync_world(&players[i], &mut mirrors[i], shown_for.as_secs_f32());
            // Une fois lancés ; la dernière seconde n'a pas encore sa vérité.
            if let (Some(raw), Some(other), Some(control)) = (raw, other, players[i].control())
                && (4.0..8.0).contains(&since)
            {
                let waiting = players[i].last_input_seq() - control.ack_input;
                let tick = f64::from(control.tick + waiting) - 1.0;
                let tick = tick + f64::from(players[i].tick_alpha());
                seen.push((tick, 1 - i, raw, at(&mirrors[i], other)));
                assert!(mirrors[i].get::<VehicleHull>(other).is_some(), "sans forme");
                // Le conducteur d'en face reste dans sa cabine.
                let rider = players[1 - i]
                    .player()
                    .and_then(|id| players[i].mirror_entity(id));
                let rider = at(&mirrors[i], rider.unwrap());
                inside = inside.max(rider.distance(at(&mirrors[i], other)));
            }
        }
        if !cars.is_empty() && since > 9.5 {
            break;
        }
        assert!(now < deadline, "test trop long");
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(2)));
    }
    if longest > frozen {
        return Some(longest);
    }
    let mut gaps: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
    for (tick, car, raw, shown) in seen {
        let before = tick.floor();
        let (Some(a), Some(b)) = (truth.get(&(before as u32)), truth.get(&(before as u32 + 1)))
        else {
            continue;
        };
        let real = a[car].lerp(b[car], tick - before);
        gaps[0].push(raw.distance(real));
        gaps[1].push(shown.distance(real));
    }
    let [raw, shown] = gaps.map(|mut g| {
        g.sort_by(f64::total_cmp);
        (g.len(), g[g.len() / 2], g[g.len() * 95 / 100])
    });
    println!("écart au serveur (images, médiane, 95 %) : reçu {raw:?}, montré {shown:?}");
    println!("plus long arrêt de la machine pendant la route : {longest:?}");
    println!("conducteur à {inside:.2} m du centre de sa voiture");
    println!("voiture d'en face arrivée après (ticks) : {arrived:?}");
    assert!(
        arrived.iter().all(|t| t.is_some_and(|t| t <= 30)),
        "la voiture d'à côté est restée invisible : {arrived:?} ticks"
    );
    assert!(raw.0 > 100 && raw.1 > 2.0, "{raw:?}");
    assert!(shown.1 < 0.35 && shown.2 < 0.8, "{shown:?}");
    assert!(inside > 0.0 && inside < 3.0, "{inside}");
    None
}
