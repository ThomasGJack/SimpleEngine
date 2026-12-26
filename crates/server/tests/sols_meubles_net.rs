//! Phase 176 : une voiture lancée s'enlise dans la neige profonde ; deux joueurs voient les mêmes
//! ornières que le serveur.
//!
//! `cargo test -p server --test sols_meubles_net -- --nocapture`
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use glam::{DVec3, IVec2, Vec2};
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_grains::GroundBed;
use se_grains::stream::{GroundReceiver, GroundStream};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_vehicle::{
    RealCarParams, SimpleGround, Vehicle, VehicleControls, VehicleKind, VehicleParams,
    VehicleState, initial_state,
};
use serde_json::json;
use server::GameServer;

const DEEP: f64 = 0.45;

struct Player {
    net: NetClient,
    engine: Engine,
    ground: GroundReceiver,
}

impl Player {
    fn join(port: u16, name: &str) -> Self {
        let to = ([127, 0, 0, 1], port).into();
        let mut engine = Engine::new(20.0).unwrap();
        se_grains::install_loose_ground(&mut engine);
        Self {
            net: NetClient::connect(ClientOptions::new(to, name)).unwrap(),
            engine,
            ground: GroundReceiver::default(),
        }
    }

    fn bed(&mut self) -> Option<GroundBed> {
        let world = &mut self.engine.world;
        world.query::<&GroundBed>().iter(world).next().cloned()
    }
}

fn run(game: &mut GameServer, players: &mut [Player], ticks: u32) {
    for _ in 0..ticks {
        let before = game.net.tick();
        let limit = Instant::now() + Duration::from_secs(20);
        while game.net.tick() == before {
            assert!(Instant::now() < limit, "le serveur n'avance plus");
            game.poll();
            std::thread::sleep(Duration::from_millis(3));
        }
        for p in players.iter_mut() {
            p.net
                .update(Duration::from_millis(50), MoveInput::default());
            p.net.sync_world(&mut p.engine.world, &p.engine.registry);
            p.ground.update(&mut p.net, &mut p.engine.world);
        }
    }
}

/// Plus grand écart de hauteur entre deux reliefs (m).
fn gap(a: &GroundBed, b: &GroundBed) -> f32 {
    let size = a.bed.size();
    assert_eq!(size, b.bed.size());
    (0..size.x * size.y)
        .map(|i| IVec2::new(i % size.x, i / size.x))
        .map(|c| (a.bed.top(c).unwrap() - b.bed.top(c).unwrap()).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_car_gets_stuck_in_deep_snow_and_two_players_see_the_same_ruts() {
    let folder = std::env::temp_dir().join(format!("se_neige_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let scene = folder.join("neige.sescene");
    let content = json!({ "version": 2, "entities": [
        { "components": { "Name": "sol",
            "Transform3d": { "translation": [0.0, -0.5, 0.0] },
            "Collider3d": { "shape": { "box": { "half_extents": [60.0, 0.5, 120.0] } } } } },
        { "components": { "Name": "neige",
            "Transform3d": { "translation": [0.0, 0.0, -42.0] },
            "LooseGround": { "soil": "snow", "size": [16.0, 80.0], "depth": DEEP } } },
    ] });
    std::fs::write(&scene, content.to_string()).unwrap();
    let mut game = GameServer::new(&ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        slots: 4,
        scene: Some(scene),
        player_model: Some("@capsule".into()),
        ..ServerConfig::default()
    })
    .unwrap();
    let port = game.net.local_addr().unwrap().port();
    let mut players = vec![Player::join(port, "un")];
    run(&mut game, &mut players, 30);
    assert_eq!(*players[0].net.state(), ClientState::Connected);

    // Elle arrive de la route à 50 km/h.
    let mut vehicle = Vehicle::new(VehicleKind::Car);
    vehicle.params = VehicleParams::RealCar(RealCarParams::preset("propulsion").unwrap());
    let flat = SimpleGround::flat();
    let mut state = initial_state(&vehicle.params, &flat, Vec2::new(0.0, 4.0), None, 0.0);
    state.velocity.z = -14.0;
    let car = game.engine.world.spawn((
        vehicle,
        state,
        Transform3d::default(),
        VehicleControls {
            throttle: 1,
            ..VehicleControls::default()
        },
    ));
    let car: Entity = car.id();
    let place = |game: &GameServer| *game.engine.world.get::<VehicleState>(car).unwrap();
    for _ in 0..11 {
        run(&mut game, &mut players, 20);
        let s = place(&game);
        println!(
            "z {:.1} m, y {:.2}, {:.1} m/s",
            s.position.z, s.position.y, s.speed
        );
    }
    let there = place(&game);
    println!(
        "après 11 s : z {:.1} m, {:.1} m/s",
        there.position.z, there.speed
    );
    // Un second joueur arrive après la bataille.
    players.push(Player::join(port, "deux"));
    run(&mut game, &mut players, 100);
    let stuck = place(&game);
    println!(
        "après 16 s : z {:.1} m, {:.1} m/s",
        stuck.position.z, stuck.speed
    );
    assert!(
        (-65.0..-10.0).contains(&stuck.position.z),
        "{}",
        stuck.position.z
    );
    assert!(there.position.distance(stuck.position) < 1.0);

    game.engine
        .world
        .entity_mut(car)
        .insert(VehicleControls::default());
    run(&mut game, &mut players, 60);
    let world = &mut game.engine.world;
    let mut beds = world.query_filtered::<&GroundBed, With<se_ecs::LooseGround>>();
    let real = beds.iter(world).next().unwrap().clone();
    let deepest = (-30..=30)
        .filter_map(|i| real.height(DVec3::new(f64::from(i) * 0.05, 0.0, -2.5)))
        .fold(f64::MAX, f64::min);
    println!("fond des ornières à {deepest:.2} m");
    assert!(deepest < DEEP - 0.12, "{deepest}");
    println!("octets : {:?}", world.resource::<GroundStream>().bytes());
    for p in &mut players {
        let seen = p.bed().unwrap();
        let size = real.bed.size();
        let far: Vec<IVec2> = (0..size.x * size.y)
            .map(|i| IVec2::new(i % size.x, i / size.x))
            .filter(|c| (real.bed.top(*c).unwrap() - seen.bed.top(*c).unwrap()).abs() > 0.0012)
            .collect();
        println!(
            "{} colonnes : {:?}",
            far.len(),
            far.iter().take(5).collect::<Vec<_>>()
        );
        let gap = gap(&real, &seen);
        println!("écart avec le serveur : {:.2} mm", gap * 1000.0);
        assert!(gap < 0.0012, "{gap}");
    }
    let (a, b) = (players[0].bed().unwrap(), players[1].bed().unwrap());
    assert!(gap(&a, &b) < 1e-4, "{}", gap(&a, &b));
    let sent = game.engine.world.resource::<GroundStream>().bytes().clone();
    println!("octets par joueur : {sent:?}");
    assert!(sent.values().all(|b| *b < 120_000), "{sent:?}");
}
