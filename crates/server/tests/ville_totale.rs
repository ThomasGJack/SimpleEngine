//! Tout en même temps : une petite ville créée par MCP où l'électricité, le feu, le gaz, l'eau,
//! la météo, la casse, les véhicules et les habitants agissent ensemble, avec quatre joueurs
//! en ligne, puis sauvegardée et rechargée en pleine action.
//!
//! `SE_VILLE` : secondes de jeu (60 par défaut) ; `SE_GRAINE` : graine des accidents ;
//! `SE_COUTS` : bilan après chaque ajout à la ville.
#![allow(clippy::unwrap_used)]

mod joueurs;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_ecs::query::{Has, Without};
use bevy_ecs::world::World;
use joueurs::{differences, poses};
use se_command::CommandHistory;
use se_core::TickProfile;
use se_ecs::{Heat, LiquidTank, Power, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerSetup};

const TICK: Duration = Duration::from_millis(50);
const PLAYERS: usize = 4;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.roll(10_000) as f32 / 10_000.0
    }
}

/// Ce que l'on peut abîmer, allumer ou couper.
#[derive(Default)]
struct Town {
    breakers: Vec<u64>,
    wood: Vec<u64>,
    walls: Vec<u64>,
    valves: Vec<u64>,
    cars: Vec<u64>,
    tanks: Vec<u64>,
}

struct Play {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
    seats: Vec<(NetClient, World)>,
    ticks: Vec<f64>,
    refused: BTreeMap<String, usize>,
}

impl Play {
    fn new(game: GameServer, assets: PathBuf) -> Self {
        let udp = game.net.local_addr().unwrap();
        let seats = (0..PLAYERS)
            .map(|i| {
                let options = ClientOptions::new(udp, format!("joueur{i}"));
                (NetClient::connect(options).unwrap(), World::new())
            })
            .collect();
        Self {
            game,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
            seats,
            ticks: Vec::new(),
            refused: BTreeMap::new(),
        }
    }

    fn call(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let (request, rx) = McpRequest::new("ia", name, args);
        let mut ctx = ToolContext {
            engine: &mut self.game.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        Ok(match rx.blocking_recv().unwrap()?.remove(0) {
            ToolContent::Json(v) => v,
            ToolContent::Text(t) => serde_json::from_str(&t).unwrap_or(Value::Null),
            ToolContent::Png(_) => Value::Null,
        })
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        self.call(name, args.clone())
            .unwrap_or_else(|e| panic!("{name} {args} : {e}"))
    }

    fn id(&mut self, name: &str, args: Value) -> u64 {
        let answer = self.tool(name, args.clone());
        answer["id"]
            .as_u64()
            .unwrap_or_else(|| panic!("{name} {args} : {answer}"))
    }

    fn tick(&mut self) {
        self.game.net.receive(TICK, &mut self.game.engine.world);
        let start = Instant::now();
        self.game.tick();
        self.ticks.push(start.elapsed().as_secs_f64() * 1000.0);
        for (net, world) in &mut self.seats {
            net.update(TICK, MoveInput::default());
            net.sync_world(world, &self.game.engine.registry);
        }
        std::thread::sleep(Duration::from_millis(4));
    }

    fn seconds(&mut self, seconds: usize) {
        (0..seconds * 20).for_each(|_| self.tick());
    }

    /// Un accident tiré au sort. L'objet a pu brûler ou casser : un refus est normal.
    fn trouble(&mut self, town: &Town, dice: &mut Dice) {
        let pick = |dice: &mut Dice, of: &[u64]| of[dice.roll(of.len())];
        let near = [dice.range(-30.0, 30.0), 0.5, dice.range(-30.0, 30.0)];
        let (name, args) = match dice.roll(10) {
            0 | 1 => (
                "heat_object",
                json!({ "id": pick(dice, &town.wood), "ignite": true }),
            ),
            2 | 3 => (
                "electric_device",
                json!({ "id": pick(dice, &town.breakers), "closed": dice.roll(2) == 0 }),
            ),
            4 => (
                "destruction_hit",
                json!({ "id": pick(dice, &town.walls), "mass": 200, "speed": 25 }),
            ),
            5 => (
                "gas_blast",
                json!({ "position": near, "tnt": dice.range(0.05, 1.0) }),
            ),
            6 => (
                "gas_link",
                json!({ "id": pick(dice, &town.valves), "open": dice.range(0.0, 1.0) }),
            ),
            7 => ("electric_strike", json!({ "position": near })),
            8 => (
                "heat_spray",
                json!({ "target": pick(dice, &town.wood), "liters": 40,
                    "liters_per_minute": 600, "agent": if dice.roll(2) == 0 { "foam" } else { "water" } }),
            ),
            _ => (
                "vehicle_drive",
                json!({ "id": pick(dice, &town.cars), "throttle": 1,
                    "steer": dice.roll(3) as i32 - 1 }),
            ),
        };
        if let Err(e) = self.call(name, args) {
            let key: String = e.chars().filter(|c| !c.is_ascii_digit()).take(80).collect();
            *self.refused.entry(format!("{name} : {key}")).or_default() += 1;
        }
    }

    /// Mémoire, objets et temps de tick depuis le dernier bilan.
    fn report(&mut self, title: &str) {
        let mut times = std::mem::take(&mut self.ticks);
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
        let at = |p: f64| {
            times
                .get(((times.len() as f64 - 1.0) * p) as usize)
                .copied()
                .unwrap_or(0.0)
        };
        let entities = self.game.engine.world.entities().count_spawned();
        println!(
            "{title} : {entities} entités, {:.0} Mo, tick {mean:.1} ms (95 % {:.1}, pire {:.1})",
            memory(),
            at(0.95),
            at(1.0)
        );
        let profile = self.game.engine.world.resource::<TickProfile>();
        for stage in profile.hottest(10) {
            println!(
                "    {:>6.2} ms, pire {:>6.2} : {}",
                stage.mean_ms, stage.max_ms, stage.name
            );
        }
    }
}

/// Mémoire du processus (Mo) ; 0 hors de Linux.
fn memory() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            let line = s.lines().find(|l| l.starts_with("VmRSS"))?;
            line.split_whitespace().nth(1)?.parse::<f64>().ok()
        })
        .map_or(0.0, |kb| kb / 1024.0)
}

/// Avec `SE_COUTS`, ce que coûte la ville à chaque ajout.
fn cost(p: &mut Play, added: &str) {
    if std::env::var_os("SE_COUTS").is_some() {
        p.seconds(3);
        p.report(added);
    }
}

/// Huit maisons, leurs circuits, meubles, bouteilles de gaz et cuves ; un lac, un orage, des
/// voitures et des passants.
fn build(p: &mut Play) -> Town {
    let mut town = Town::default();
    p.tool("set_wind", json!({ "beaufort": 4, "from": "ouest" }));
    let source = p.id(
        "electric_device",
        json!({ "kind": "generator", "name": "centrale", "watts": 2e5, "position": [0, 1, 0] }),
    );
    for house in 0..8 {
        let (x, z) = (
            (house % 4) as f32 * 14.0 - 21.0,
            (house / 4) as f32 * 24.0 - 12.0,
        );
        for (dx, dz, yaw) in [(0.0, -3.0, 0.0), (-3.0, 0.0, 90.0), (3.0, 0.0, 90.0)] {
            town.walls.push(p.id(
                "destruction_object",
                json!({ "kind": "wall", "position": [x + dx, 0, z + dz], "size": [5.6, 2.6, 0.2],
                    "yaw": yaw, "name": format!("mur {house}") }),
            ));
        }
        p.tool(
            "heat_room",
            json!({ "position": [x, 0, z], "size": [6, 2.6, 6], "opening": [1, 2] }),
        );
        for (what, size, at) in [
            ("table", [1.6, 0.05, 0.9], [x, 0.8, z]),
            ("rideau", [1.2, 2.0, 0.02], [x + 0.8, 1.2, z - 2.5]),
            ("caisse", [0.6, 0.6, 0.6], [x - 1.8, 0.3, z + 1.0]),
        ] {
            let mut parts = json!({
                "Name": format!("{what} {house}"),
                "Transform3d": { "translation": at, "scale": size },
                "Model3d": { "model": "@cube" },
                "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            });
            if what == "caisse" {
                parts["RigidBody3d"] = json!({});
            }
            let id = p.id("create_entity", json!({ "components": parts }));
            let material = if what == "rideau" { "cotton" } else { "oak" };
            p.tool("matter_apply", json!({ "id": id, "material": material }));
            town.wood.push(id);
        }
        let breaker = p.id(
            "electric_device",
            json!({ "kind": "breaker", "amps": 16, "position": [x - 2.5, 1.5, z - 2.5] }),
        );
        p.tool("electric_cable", json!({ "from": source, "to": breaker }));
        for kind in ["lamp", "heater", "appliance"] {
            let device = p.id(
                "electric_device",
                json!({ "kind": kind, "position": [x + 1.0, 2.3, z] }),
            );
            p.tool("electric_cable", json!({ "from": breaker, "to": device }));
        }
        town.breakers.push(breaker);
        let bottle = p.id(
            "gas_volume",
            json!({ "kind": "tank", "gas": "propane", "mass": 2, "position": [x + 2.2, 0.5, z + 1.5],
                "size": [0.3, 0.6, 0.3], "shape": "cylinder" }),
        );
        town.valves.push(p.id(
            "gas_link",
            json!({ "from": bottle, "diameter": 0.004, "open": 0 }),
        ));
        town.tanks.push(p.id(
            "liquid_tank",
            json!({ "position": [x, 0, z + 4.5], "size": [1, 1, 1],
                "contents": [{ "liquid": "eau", "liters": 800 }],
                "outlet": { "diameter": 0.02, "open": house % 2 == 0 } }),
        ));
    }
    cost(p, "maisons");
    p.tool(
        "liquid_surface",
        json!({ "position": [0, 0.3, 60], "size": [60, 30], "depth": 3, "wave_height": 0.2 }),
    );
    cost(p, "lac");
    p.tool(
        "soft_body",
        json!({ "shape": "ball", "position": [4, 3, 0], "material": "mousse" }),
    );
    cost(p, "corps mou");
    for i in 0..2 {
        town.cars.push(p.id(
            "vehicle_spawn",
            json!({ "kind": "car", "position": [i * 8 - 20, 0, 30], "bot": true,
                "area": [40, 15] }),
        ));
    }
    cost(p, "voitures");
    p.tool("nav_build", json!({ "min": [-50, -40], "max": [50, 40] }));
    p.tool(
        "crowd_spawn",
        json!({ "count": 40, "min": [-40, -35], "max": [40, 35], "nearest": 0 }),
    );
    cost(p, "passants");
    p.tool(
        "add_weather",
        json!({ "kind": "storm", "x": 0, "z": 0, "to_x": 1, "to_z": 0, "speed": 0, "radius": 400,
            "rain": 20, "lightning": 20, "minutes": 0, "grown": true }),
    );
    town
}

/// Ce qui doit survivre au rechargement, en quelques nombres.
fn census(game: &mut GameServer) -> BTreeMap<&'static str, f64> {
    let world = &mut game.engine.world;
    let lit = world
        .query::<&Power>()
        .iter(world)
        .filter(|p| p.watts > 1.0)
        .count();
    let (mut warm, mut burning) = (0, 0);
    for h in world.query::<&Heat>().iter(world) {
        warm += 1;
        burning += usize::from(h.burning());
    }
    let water: f64 = world
        .query::<&LiquidTank>()
        .iter(world)
        .map(LiquidTank::volume)
        .sum();
    let placed = world.query::<&Transform3d>().iter(world).count();
    BTreeMap::from([
        ("appareils alimentés", lit as f64),
        ("objets chauds", warm as f64),
        ("feux", burning as f64),
        ("litres en cuve", water * 1000.0),
        ("objets placés", placed as f64),
    ])
}

/// Nom et genre de chaque objet sous son numéro, joueurs à part.
fn named(game: &mut GameServer) -> BTreeMap<u64, String> {
    let world = &mut game.engine.world;
    let mut query = world.query_filtered::<(
        &se_ecs::EntityId,
        Option<&se_ecs::Name>,
        Has<Power>,
        Has<LiquidTank>,
    ), Without<se_net::Player>>();
    query
        .iter(world)
        .map(|(id, name, power, tank)| {
            let name = name.map_or("", |n| n.0.as_str());
            (id.0, format!("{name} {power} {tank}"))
        })
        .collect()
}

#[test]
fn a_whole_town_in_trouble_stays_the_same_for_everyone() {
    let setting = |name: &str, default: u64| {
        std::env::var(name)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(default)
    };
    let seconds = setting("SE_VILLE", 60) as usize;
    let mut dice = Dice(setting("SE_GRAINE", 0x5E_155));
    let dir = std::env::temp_dir().join(format!("se-ville-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    let scene = dir.join("scenes/ville.sescene");
    let floor = json!({ "Name": "sol", "Transform3d": { "translation": [0, -0.5, 0] },
        "RealMaterial": { "material": "concrete" },
        "Collider3d": { "shape": { "box": { "half_extents": [150, 0.5, 150] } } } });
    let text = json!({ "version": 2, "entities": [
        { "components": floor }, { "components": { "Environment": { "time_of_day": 21.0 } } }
    ] });
    std::fs::write(&scene, text.to_string()).unwrap();
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let config = ServerConfig {
        port: 0,
        scene: Some(scene),
        player_model: Some("@capsule".into()),
        ..ServerConfig::default()
    };
    let mut p = Play::new(GameServer::new(&config).unwrap(), assets.clone());
    p.seconds(2);
    p.report("sol nu");
    let town = build(&mut p);
    p.seconds(5);
    p.report("ville calme");
    for part in 0..4 {
        for _ in 0..seconds / 4 {
            p.trouble(&town, &mut dice);
            p.seconds(1);
        }
        p.report(&format!("accidents {}/4", part + 1));
        println!("    {:?}", census(&mut p.game));
        let stopped = p.game.engine.disabled_systems();
        assert!(stopped.is_empty(), "systèmes arrêtés : {stopped:?}");
        if part == 1 {
            let before = census(&mut p.game);
            let names = named(&mut p.game);
            let Play { game, refused, .. } = p;
            game.shutdown_for_update("mise à jour", &dir).unwrap();
            let setup = ServerSetup {
                restore: Some(&dir),
                ..ServerSetup::default()
            };
            let mut back = GameServer::with_setup(&config, setup).unwrap();
            assert!(back.restored);
            let after = census(&mut back);
            println!("avant {before:?}\naprès {after:?}");
            assert_eq!(named(&mut back), names, "numéros changés par la reprise");
            p = Play::new(back, assets.clone());
            p.refused = refused;
            p.seconds(2);
            p.report("rechargée");
            println!("    {:?}", census(&mut p.game));
        }
    }
    println!("refus : {:#?}", p.refused);
    // Une cuve qui se vide change à chaque tick : un joueur a toujours un instant de retard.
    for tank in &town.tanks {
        p.tool(
            "liquid_tank",
            json!({ "id": tank, "outlet": { "diameter": 0.02, "open": false } }),
        );
    }
    // Le calme : plus d'accident, chacun doit finir par voir le même monde.
    let mut wrong = Vec::new();
    for _ in 0..15 {
        let before = poses(&mut p.game.engine.world);
        p.seconds(1);
        wrong = (0..p.seats.len())
            .flat_map(|i| {
                let (net, world) = &p.seats[i];
                differences(&mut p.game, (net, world), &before)
                    .into_iter()
                    .map(move |d| format!("joueur {i} : {d}"))
            })
            .collect();
        if wrong.is_empty() {
            break;
        }
    }
    println!("{} écarts entre joueurs et serveur", wrong.len());
    wrong.truncate(20);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}
