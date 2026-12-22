//! Critère de la phase 161, par MCP : un barrage se rompt au-dessus d'une ville de 1 km, l'eau
//! suit les rues, et tous les clients voient la même inondation.
//!
//! `cargo test -p server --test ville_inondee -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_liquid::{Basins, stream::FlowReceiver};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;

const PLAYERS: usize = 6;
/// 20 Ko/s.
const LIMIT: u32 = 20 * 1024;
/// Ville : pâtés de maisons de 38 m, rues de 12 m, de x = 0 à 860 m.
const BLOCK: f32 = 50.0;
const HOUSE: f32 = 38.0;
/// Barrage, à 30 m des premières maisons.
const DAM: f32 = -30.0;

/// Coin de chaque pâté de maisons (centre).
fn houses() -> Vec<[f32; 2]> {
    (0..17)
        .flat_map(|x| (-9..=9).map(move |z| [30.0 + x as f32 * BLOCK, (z as f32 + 0.5) * BLOCK]))
        .collect()
}

fn town() -> Value {
    let solid = |name: &str, at: [f32; 3], half: [f32; 3]| {
        json!({ "components": { "Name": name, "Transform3d": { "translation": at },
                "Collider3d": { "shape": { "box": { "half_extents": half } } } } })
    };
    let mut entities = vec![
        solid("sol", [370.0, -0.5, 0.0], [520.0, 0.5, 520.0]),
        solid("barrage", [DAM, 5.0, 0.0], [1.0, 5.0, 520.0]),
    ];
    entities.extend(
        houses()
            .into_iter()
            .map(|[x, z]| solid("maison", [x, 6.0, z], [HOUSE / 2.0, 6.0, HOUSE / 2.0])),
    );
    json!({ "version": 2, "entities": entities })
}

struct Table {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
    /// Temps vécu par les clients depuis le premier tick.
    shown: Duration,
    /// Dernière image. Le serveur rattrape le temps passé à mesurer : les clients aussi.
    last: Instant,
}

impl Table {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_crue_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        let scene = assets.join("scenes/ville.sescene");
        std::fs::write(&scene, town().to_string()).unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 16,
            scene: Some(scene),
            player_model: Some("models/avatar.glb".into()),
            character: Some(json!({})),
            ..ServerConfig::default()
        };
        Self {
            game: GameServer::new(&config).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
            shown: Duration::ZERO,
            last: Instant::now(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (request, mut reply) = McpRequest::new("ia", tool, args);
        let mut context = ToolContext {
            engine: &mut self.game.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut context, request);
        let content = reply.try_recv().unwrap();
        match content
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
            .into_iter()
            .next()
        {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        }
    }
}

impl Table {
    fn id_of(&mut self, name: &str) -> u64 {
        let world = &mut self.game.engine.world;
        let mut query = world.query::<(&se_ecs::EntityId, &se_ecs::Name)>();
        query.iter(world).find(|(_, n)| n.0 == name).unwrap().0.0
    }
}

struct Screen {
    net: NetClient,
    engine: Engine,
    water: FlowReceiver,
}

impl Screen {
    fn new(port: u16, name: usize) -> Self {
        let to = ([127, 0, 0, 1], port).into();
        Self {
            net: NetClient::connect(ClientOptions::new(to, format!("joueur {name}"))).unwrap(),
            engine: Engine::new(20.0).unwrap(),
            water: FlowReceiver::default(),
        }
    }

    fn frame(&mut self, dt: Duration) {
        self.net.update(dt, MoveInput::default());
        self.net
            .sync_world(&mut self.engine.world, &self.engine.registry);
        self.water
            .update(&mut self.net, &mut self.engine.world, dt.as_secs_f32());
    }

    /// Profondeur vue par ce client.
    fn depth(&self, p: Vec3) -> f32 {
        depth(&self.engine, p)
    }
}

fn depth(engine: &Engine, p: Vec3) -> f32 {
    let basins = engine.world.get_resource::<Basins>();
    basins
        .and_then(|b| b.surface_at(p + Vec3::Y * 0.06))
        .map_or(0.0, |s| s.surface - p.y)
}

/// Fait vivre le serveur et les clients pendant `seconds` ; renvoie le plus gros débit d'un
/// joueur sur une seconde, et celui de l'eau seule en moyenne.
fn live(table: &mut Table, screens: &mut [Screen], seconds: f32) -> (u32, f64) {
    let first = table.game.net.tick();
    let ticks = (seconds * 20.0) as u32;
    let step = Duration::from_millis(50);
    let limit = Instant::now() + Duration::from_secs(120);
    let water = |table: &Table| {
        let stream = table
            .game
            .engine
            .world
            .get_resource::<se_liquid::stream::FlowStream>();
        stream.map_or(0, |s| s.bytes().values().copied().max().unwrap_or(0))
    };
    let before = water(table);
    let mut most = 0;
    loop {
        table.game.poll();
        let done = table.game.net.tick() - first;
        let now = Instant::now();
        let dt = (now - table.last).min((step * (first + done + 1)).saturating_sub(table.shown));
        table.last = now;
        table.shown += dt;
        for s in screens.iter_mut() {
            s.frame(dt);
        }
        for v in table.game.net.viewer_stats(&table.game.engine.world) {
            most = most.max(v.bytes_per_sec);
        }
        if done >= ticks {
            let sent = water(table).saturating_sub(before);
            return (most, sent as f64 / f64::from(seconds));
        }
        assert!(now < limit, "le serveur n'avance plus : {done} sur {ticks}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// Points au milieu des rues, tous les 25 m, jusqu'à `far` mètres.
fn street_points(far: f32) -> Vec<Vec3> {
    let mut out = Vec::new();
    for z in -4..=4 {
        let mut x = -20.0;
        while x < far {
            out.push(Vec3::new(x, 0.0, z as f32 * BLOCK));
            x += 25.0;
        }
    }
    out
}

/// Écarts entre les clients et le serveur (moyen, plus grand), et entre les clients. `past` :
/// ce que le serveur a calculé dans les trois dernières secondes. Le retard du réseau n'est pas
/// une erreur : une seconde et demie près des joueurs, le double à plus de 100 m, où les carrés
/// d'eau sont envoyés moins souvent.
fn compare(past: &[Vec<f32>], screens: &[Screen], points: &[Vec3]) -> (f32, f32, f32) {
    let (mut sum, mut most, mut apart) = (0.0, 0.0_f32, 0.0_f32);
    for (i, p) in points.iter().enumerate() {
        let late = if p.length() < 100.0 { 15 } else { past.len() };
        let past = &past[past.len() - late..];
        let low = past.iter().map(|t| t[i]).fold(f32::MAX, f32::min);
        let high = past.iter().map(|t| t[i]).fold(f32::MIN, f32::max);
        let gap = |d: f32| (low - d).max(d - high).max(0.0);
        let seen: Vec<f32> = screens.iter().map(|s| s.depth(*p)).collect();
        for d in &seen {
            sum += gap(*d);
            most = most.max(gap(*d));
            apart = apart.max((d - seen[0]).abs() - (high - low));
        }
    }
    (sum / (points.len() * screens.len()) as f32, most, apart)
}

/// Vit trois secondes en notant ce que calcule le serveur.
fn follow(table: &mut Table, screens: &mut [Screen], points: &[Vec3]) -> Vec<Vec<f32>> {
    (0..30)
        .map(|_| {
            live(table, screens, 0.1);
            points
                .iter()
                .map(|p| depth(&table.game.engine, *p))
                .collect()
        })
        .collect()
}

#[test]
fn a_broken_dam_floods_a_town_the_same_way_for_everyone() {
    let mut table = Table::new();
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..PLAYERS).map(|i| Screen::new(port, i)).collect();
    let made = table.call(
        "liquid_flow",
        json!({ "position": [370, 0, 0], "size": [1000, 1000], "ground": "concrete", "edges": "wall",
                "pools": [ { "level": 8, "min": [-130, -500], "max": [DAM, 500] } ] }),
    );
    let flow = made["id"].clone();
    live(&mut table, &mut screens, 4.0);
    assert!(
        screens
            .iter()
            .all(|s| *s.net.state() == ClientState::Connected),
        "tous les clients ne sont pas entrés"
    );
    let near = Vec3::new(DAM - 10.0, 0.0, 0.0);
    assert!((screens[0].depth(near) - 8.0).abs() < 0.05, "le lac est là");
    assert_eq!(screens[0].depth(Vec3::new(-10.0, 0.0, 0.0)), 0.0);
    let (_, calm) = live(&mut table, &mut screens, 2.0);
    println!("lac calme : {calm:.0} octets/s");
    assert!(calm < 1.0, "l'eau immobile ne coûte rien");

    // Le barrage cède.
    let dam = table.id_of("barrage");
    table.call("delete_entity", json!({ "id": dam, "confirm": true }));
    let (most, water) = live(&mut table, &mut screens, 15.0);
    let points = street_points(200.0);
    let past = follow(&mut table, &mut screens, &points);
    let (mean, far, apart) = compare(&past, &screens, &points);
    println!(
        "pendant la vague : {most} octets/s au plus (eau {water:.0}), écart moyen {:.1} cm, plus grand {:.0} cm, entre clients {:.1} cm",
        mean * 100.0,
        far * 100.0,
        apart * 100.0
    );
    assert!(most < LIMIT, "{most} octets/s");
    // Une vague de six mètres : quelques centimètres d'écart, même à son front, au loin.
    assert!(
        mean < 0.02 && far < 0.2 && apart < 0.1,
        "{mean} {far} {apart}"
    );

    // La suite, sans attendre : dix minutes de crue.
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    for _ in 0..12_000 {
        let tick = Instant::now();
        table.game.engine.tick();
        slowest = slowest.max(tick.elapsed());
    }
    println!(
        "10 minutes de crue : {:.2} ms par tick en moyenne, {:.1} ms au plus",
        start.elapsed().as_secs_f64() / 12.0,
        slowest.as_secs_f64() * 1e3
    );
    let state = table.call("liquid_state", json!({ "id": flow }));
    println!("{}", state["flows"][0]);
    assert_eq!(
        state["flows"][0]["lost_cubic_meters"].as_f64().unwrap(),
        0.0
    );
    for [x, z] in houses() {
        let inside = depth(&table.game.engine, Vec3::new(x, 12.0, z));
        assert_eq!(inside, 0.0, "l'eau est sur le toit en {x}, {z}");
    }
    let end = depth(&table.game.engine, Vec3::new(860.0, 0.0, 0.0));
    println!("au bout de la ville : {end:.2} m d'eau");
    assert!(end > 0.3, "{end}");
    live(&mut table, &mut screens, 8.0);
    let points = street_points(850.0);
    let past = follow(&mut table, &mut screens, &points);
    let (mean, far, apart) = compare(&past, &screens, &points);
    println!(
        "ville inondée : écart moyen {:.1} cm, plus grand {:.0} cm, entre clients {:.1} cm",
        mean * 100.0,
        far * 100.0,
        apart * 100.0
    );
    // De loin, la hauteur voyage par pas de 2 cm : deux joueurs ne diffèrent pas de deux pas.
    assert!(mean < 0.03 && apart < 0.04, "{mean} {apart}");
}
