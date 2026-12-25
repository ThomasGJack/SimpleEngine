//! Validation de la phase 22 : une IA change l'heure, la météo et la saison par MCP (HTTP)
//! sur un serveur où 100 vrais clients UDP sont connectés ; les 100 clients voient la même
//! météo et la même heure que le serveur.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::Ai;
use glam::DVec2;
use se_command::CommandHistory;
use se_ecs::{
    Environment, IceCover, LivingSky, PlantView, Planting, Season, Transform3d, Water, Weather,
    WeatherSystem, WeatherSystemKind,
};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_sky::{Basins, Ground, GroundKind, SkyNow, spells};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

const CLIENTS: usize = 100;

/// Étape demandée par l'IA : l'environnement attendu, puis le fil principal vérifie.
enum Step {
    Expect(Environment, mpsc::Sender<()>),
    Done,
}

fn server_environment(game: &mut GameServer) -> Option<Environment> {
    let world = &mut game.engine.world;
    let mut query = world.query::<&Environment>();
    query.iter(world).next().copied()
}

#[test]
fn hundred_clients_share_weather_and_time() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.slots = 128;
    let mut game = GameServer::new(&config).unwrap();
    let mut mcp_config = McpConfig::with_client("claude-code");
    mcp_config.port = 0;
    let token = mcp_config.clients[0].token.clone();
    let server = McpServer::start_http_with_tools(mcp_config, server_tool_defs()).unwrap();
    let mcp_addr = server.addr().unwrap();
    game.mcp = Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: assets,
    });
    let udp = game.net.local_addr().unwrap();
    let mut clients: Vec<NetClient> = (0..CLIENTS)
        .map(|i| NetClient::connect(ClientOptions::new(udp, format!("joueur{i}"))).unwrap())
        .collect();

    let (tx, rx) = mpsc::channel::<Step>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let start = Instant::now();
        while ai.call("list_players", json!({}))["total"] != CLIENTS {
            assert!(start.elapsed() < Duration::from_secs(30), "clients absents");
            thread::sleep(Duration::from_millis(100));
        }
        // Pas encore d'environnement : l'outil le dit sans erreur.
        let none = ai.call_text("get_environment", json!({}));
        assert!(none.contains("aucune entité"), "{none}");

        let check = |ai: &mut Ai, tx: &mpsc::Sender<Step>| -> Value {
            let env: Value = ai.call("get_environment", json!({}));
            let expected = Environment {
                time_of_day: env["time_of_day"].as_f64().unwrap() as f32,
                day_length: env["day_length"].as_f64().unwrap() as f32,
                weather: Weather::parse(env["weather"].as_str().unwrap()).unwrap(),
                season: Season::parse(env["season"].as_str().unwrap()).unwrap(),
                wind: [
                    env["wind"][0].as_f64().unwrap() as f32,
                    env["wind"][1].as_f64().unwrap() as f32,
                ],
                snow: 0.0,
                ..Environment::default()
            };
            let (done_tx, done_rx) = mpsc::channel();
            tx.send(Step::Expect(expected, done_tx)).unwrap();
            done_rx.recv_timeout(Duration::from_secs(20)).unwrap();
            env
        };

        // Heure figée à 18 h 30, puis chaque météo.
        let r = ai.call("set_time_of_day", json!({"hour": 18.5, "day_length": 0}));
        assert_eq!(r["time_of_day"], 18.5);
        for weather in ["rain", "storm", "fog", "snow", "cloudy", "clear"] {
            let r = ai.call("set_weather", json!({ "weather": weather }));
            assert_eq!(r["weather"], weather);
            let env = check(&mut ai, &tx);
            assert_eq!(env["weather"], weather);
        }
        ai.call("set_season", json!({"season": "autumn"}));
        ai.call("set_wind", json!({"x": 6.0, "z": -2.0}));
        ai.call("set_time_of_day", json!({"hour": 7.25}));
        let env = check(&mut ai, &tx);
        assert_eq!(env["season"], "autumn");
        // Erreur lisible : météo inconnue → liste des météos possibles.
        let err = ai.call_error("set_weather", json!({"weather": "grêle"}));
        assert!(err.contains("clear") && err.contains("snow"), "{err}");
        // L'heure qui avance (journée de 2 min) reste synchronisée.
        ai.call("set_time_of_day", json!({"hour": 12.0, "day_length": 120}));
        check(&mut ai, &tx);
        tx.send(Step::Done).unwrap();
    });

    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut pending: Option<(Environment, mpsc::Sender<()>)> = None;
    let mut checks = 0;
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        for c in &mut clients {
            c.update(dt, MoveInput::default());
        }
        match rx.try_recv() {
            Ok(Step::Expect(env, done)) => pending = Some((env, done)),
            Ok(Step::Done) => break,
            Err(_) => {}
        }
        if let Some((expected, _)) = &pending {
            let server_env = server_environment(&mut game).unwrap();
            assert_eq!(server_env.weather, expected.weather);
            let agree = clients.iter().all(|c| {
                c.environment().is_some_and(|e| {
                    e.weather == expected.weather
                        && e.season == expected.season
                        && e.wind == expected.wind
                        && e.day_length == expected.day_length
                        // Au plus une seconde de jeu d'écart avec l'heure du serveur.
                        && (e.time_of_day - server_env.time_of_day).abs() < 0.5
                })
            });
            if agree {
                let (_, done) = pending.take().unwrap();
                done.send(()).unwrap();
                checks += 1;
            }
        }
        assert!(Instant::now() < deadline, "test trop long");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    assert_eq!(checks, 8);
    for c in &clients {
        assert_eq!(c.state(), &ClientState::Connected);
    }
    println!("{CLIENTS} clients : même météo, même heure, même saison ({checks} vérifications)");
}

/// Phase 159 : un orage est au même endroit, avec les mêmes éclairs, pour un joueur présent
/// depuis le début et pour un autre arrivé pendant l'averse.
#[test]
fn a_storm_is_the_same_for_everyone_even_latecomers() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let mut sky = LivingSky {
        speed: 60.0,
        ..LivingSky::default()
    };
    sky.add(WeatherSystem {
        velocity: Some([15.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [-9000.0, 0.0])
    });
    game.engine.world.spawn((Environment::default(), sky));
    let udp = game.net.local_addr().unwrap();
    let join = |name: &str| {
        let client = NetClient::connect(ClientOptions::new(udp, name.to_owned())).unwrap();
        // Chaque joueur a son monde, où le ciel avance tout seul entre deux nouvelles.
        (client, se_core::Engine::new(20.0).unwrap())
    };
    let mut players = vec![join("présent")];
    let start = Instant::now();
    let mut last = start;
    // Neuf secondes suffisent ; un serveur ralenti par la machine a le temps d'y arriver aussi.
    let sky_clock = |game: &mut GameServer| {
        let world = &mut game.engine.world;
        world.query::<&LivingSky>().single(world).unwrap().clock
    };
    while start.elapsed() < Duration::from_secs(9)
        || (sky_clock(&mut game) <= 420.0 && start.elapsed() < Duration::from_secs(30))
    {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        if players.len() == 1 && start.elapsed() > Duration::from_secs(5) {
            players.push(join("retardataire"));
        }
        for (client, engine) in &mut players {
            client.update(dt, MoveInput::default());
            client.sync_world(&mut engine.world, &engine.registry);
            engine.advance(dt);
        }
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    let look = |world: &mut se_ecs::world::World| {
        let mut query = world.query::<(&Environment, &LivingSky)>();
        let (env, sky) = query.iter(world).next().unwrap();
        (*env, sky.clone())
    };
    let (env, truth) = look(&mut game.engine.world);
    assert!(truth.clock > 400.0, "{}", truth.clock);
    let strikes =
        |sky: &LivingSky, env: &Environment| SkyNow::new(sky, env).strikes(0.0, truth.clock - 60.0);
    let rain = |sky: &LivingSky, env: &Environment| SkyNow::new(sky, env).sample(-3000.0, 0.0).rain;
    // Flaque d'une cuvette de 4 cm sous l'orage, rejouée depuis le ciel de chacun (phase 194).
    let corner = DVec2::new(-3016.0, -16.0);
    let puddle = |sky: &LivingSky, env: &Environment| {
        let heights = (0..32 * 32).map(|i| {
            let (x, z) = ((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5);
            0.04 * (x.hypot(z) / 5.0).min(1.0)
        });
        let basins = Basins::new(32, 1.0, heights.collect(), vec![GroundKind::Hard; 32 * 32]);
        let mut ground = Ground::new(corner, basins);
        let middle = corner + 16.0;
        for spell in spells(sky, env, &[middle], (middle, 100.0), 0.0) {
            let rain = spell.rain.first().copied().unwrap_or_default();
            ground.step(rain, spell.drying, spell.seconds);
        }
        [middle, middle + 3.0, middle + 9.0].map(|at| ground.at(at))
    };
    let wet = puddle(&truth, &env);
    assert!(wet[0].depth > 1.0, "{wet:?}");
    let told = strikes(&truth, &env);
    assert!(!told.is_empty());
    for (_, engine) in &mut players {
        let (env, sky) = look(&mut engine.world);
        // 60 s de ciel passent en une seconde : un cinquième de seconde d'écart au plus.
        assert!(
            (sky.clock - truth.clock).abs() < 12.0,
            "{} {}",
            sky.clock,
            truth.clock
        );
        let seen = strikes(&sky, &env);
        assert_eq!(seen.len(), told.len());
        for (a, b) in seen.iter().zip(&told) {
            assert!(a.at == b.at && a.position.distance(b.position) < 0.5);
        }
        // L'orage passe : sa pluie change de 0,6 mm/h par seconde de ciel. Elle se compare donc au
        // même instant, l'écart d'horloge étant déjà vérifié plus haut.
        let sky = LivingSky {
            clock: truth.clock,
            ..sky
        };
        assert!((rain(&sky, &env) - rain(&truth, &env)).abs() < 0.1);
        for (a, b) in puddle(&sky, &env).iter().zip(&wet) {
            let gap = (a.depth - b.depth).abs().max((a.film - b.film).abs());
            assert!(gap < 0.2, "{a:?} au lieu de {b:?} (mm)");
        }
    }
}

/// Phase 162 : date, neige, glace et forêt lointaine sont les mêmes chez un joueur arrivé au
/// milieu de l'hiver, puis au printemps.
#[test]
fn seasons_reach_a_latecomer_even_from_far_away() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let call = |game: &mut GameServer, name: &str, args: Value| {
        let engine = &mut game.engine;
        se_gameplay::call_direct(&mut engine.world, &engine.registry, name, &args).unwrap()
    };
    let january = json!({"climate": "boreal", "month": 1, "day": 1, "year_minutes": 60});
    call(&mut game, "season.set", january);
    let far = json!({"kind": "forest", "x": 700, "width": 100});
    call(&mut game, "plants.create", far);
    let world = &mut game.engine.world;
    let lake: Water = serde_json::from_value(json!({"size": [60, 60], "depth": 4})).unwrap();
    let id = world.resource_mut::<se_ecs::IdAllocator>().allocate();
    world.spawn((
        id,
        Transform3d {
            translation: glam::Vec3::new(-700.0, 0.0, 0.0),
            ..Transform3d::default()
        },
        lake,
    ));
    call(&mut game, "season.skip", json!({"days": 30}));

    let udp = game.net.local_addr().unwrap();
    let mut client = NetClient::connect(ClientOptions::new(udp, "tard".to_owned())).unwrap();
    let mut engine = se_core::Engine::new(20.0).unwrap();
    let mut play = |game: &mut GameServer, engine: &mut se_core::Engine| {
        let start = Instant::now();
        let mut last = start;
        while start.elapsed() < Duration::from_secs(5) {
            game.poll();
            let dt = last.elapsed();
            last = Instant::now();
            client.update(dt, MoveInput::default());
            client.sync_world(&mut engine.world, &engine.registry);
            engine.advance(dt);
            thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
        }
    };
    let look = |engine: &mut se_core::Engine| {
        let world = &mut engine.world;
        let env = *world.query::<&Environment>().single(world).unwrap();
        let ice = world
            .query::<(&Water, &IceCover)>()
            .iter(world)
            .next()
            .map_or(0.0, |(_, ice)| ice.thickness);
        let (_, view) = world
            .query::<(&Planting, &PlantView)>()
            .single(world)
            .unwrap();
        (env, ice, view.clone())
    };
    let same = |game: &mut GameServer, engine: &mut se_core::Engine| {
        let (truth, ice, view) = look(&mut game.engine);
        let (env, seen_ice, seen) = look(engine);
        let day = |env: &Environment| env.year.unwrap().day;
        // Un jour dure 10 secondes : une seconde de retard au plus.
        assert!((day(&env) - day(&truth)).abs() < 0.1, "{env:?} {truth:?}");
        assert_eq!(env.season, truth.season);
        assert!((env.snow - truth.snow).abs() < 0.05, "{env:?} {truth:?}");
        assert!((seen_ice - ice).abs() < 0.02, "{seen_ice} {ice}");
        assert_eq!(seen.zones.len(), view.zones.len());
        (truth, ice, seen)
    };
    play(&mut game, &mut engine);
    let (env, ice, winter) = same(&mut game, &mut engine);
    assert!(env.snow > 0.9 && ice > IceCover::BEARS, "{env:?} {ice}");

    call(&mut game, "season.skip", json!({"days": 170}));
    play(&mut game, &mut engine);
    let (env, ice, summer) = same(&mut game, &mut engine);
    assert!(env.snow < 0.1 && ice < 0.01, "{env:?} {ice}");
    assert_ne!(winter, summer, "la forêt a changé chez le joueur");
}
