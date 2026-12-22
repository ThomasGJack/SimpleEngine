//! Phase 161, par MCP : un seau versé et une cuve percée sur le serveur, vus par deux clients qui
//! refont les mêmes gouttes chez eux.
//!
//! `cargo test -p server --test gouttes_partagees -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use se_command::CommandHistory;
use se_core::Engine;
use se_liquid::{LiquidDrops, stream::FlowReceiver, stream::FlowStream};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};
use serde_json::{Value, json};
use server::GameServer;

/// Sol de 40 m.
const HALF: [f32; 3] = [20.0, 0.5, 20.0];

fn ground() -> Value {
    json!({ "version": 2, "entities": [ { "components": {
        "Name": "sol", "Transform3d": { "translation": [0.0, -0.5, 0.0] },
        "Collider3d": { "shape": { "box": { "half_extents": HALF } } } } } ] })
}

struct Table {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
    /// Dernière image. Le serveur rattrape le temps passé à mesurer : les clients aussi.
    last: Instant,
}

impl Table {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_gouttes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        let scene = assets.join("scenes/sol.sescene");
        std::fs::write(&scene, ground().to_string()).unwrap();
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

struct Screen {
    net: NetClient,
    engine: Engine,
    water: FlowReceiver,
}

impl Screen {
    fn new(port: u16, name: usize) -> Self {
        let to = ([127, 0, 0, 1], port).into();
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
        // Le décor, que le client lit dans la même scène.
        let sol = Collider3d::new(ColliderShape3d::Box {
            half_extents: HALF.into(),
        });
        let at = se_ecs::Transform3d {
            translation: glam::Vec3::NEG_Y * 0.5,
            ..se_ecs::Transform3d::default()
        };
        engine.world.spawn((sol, at));
        engine.tick();
        Self {
            net: NetClient::connect(ClientOptions::new(to, format!("joueur {name}"))).unwrap(),
            engine,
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
}

/// Nombre de gouttes, et hauteur moyenne.
fn seen(engine: &mut Engine) -> (usize, f32) {
    let mut query = engine.world.query::<&LiquidDrops>();
    let heights: Vec<f32> = (query.iter(&engine.world))
        .flat_map(|d| d.drops.iter().map(|d| d.at.y))
        .collect();
    let count = heights.len();
    (count, heights.iter().sum::<f32>() / count.max(1) as f32)
}

/// Fait vivre le serveur et les clients un tick. Les clients vivent au temps du serveur : sur une
/// machine trop lente pour tenir 20 ticks par seconde, l'horloge du mur les ferait courir devant.
fn tick(table: &mut Table, screens: &mut [Screen]) {
    let before = table.game.net.tick();
    let limit = Instant::now() + Duration::from_secs(20);
    let mut left = Duration::from_millis(50);
    loop {
        table.game.poll();
        let now = Instant::now();
        let ticked = table.game.net.tick() != before;
        let dt = if ticked {
            left
        } else {
            left.min(now - table.last)
        };
        left -= dt;
        table.last = now;
        for s in screens.iter_mut() {
            s.frame(dt);
        }
        if ticked {
            break;
        }
        assert!(now < limit, "le serveur n'avance plus");
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[test]
fn two_players_see_the_same_bucket_and_the_same_leak() {
    let mut table = Table::new();
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..2).map(|i| Screen::new(port, i)).collect();
    for _ in 0..60 {
        tick(&mut table, &mut screens);
    }
    assert!(
        screens
            .iter()
            .all(|s| *s.net.state() == ClientState::Connected)
    );
    let tank = table.call(
        "liquid_tank",
        json!({ "position": [2, 1, 0], "size": [0.4, 0.5, 0.4],
                "contents": [{ "liquid": "eau", "liters": 60 }] }),
    );
    table.call(
        "liquid_source",
        json!({ "from": tank["id"], "radius": 0.01 }),
    );
    table.call(
        "liquid_pour",
        json!({ "position": [0, 2.5, 0], "liters": 5 }),
    );
    let mut fullest = [0; 2];
    let mut gap: f32 = 0.0;
    let mut past = Vec::new();
    for _ in 0..14 {
        tick(&mut table, &mut screens);
        for (most, s) in fullest.iter_mut().zip(&mut screens) {
            *most = seen(&mut s.engine).0.max(*most);
        }
        let real = seen(&mut table.game.engine).1;
        let views: Vec<_> = screens.iter_mut().map(|s| seen(&mut s.engine)).collect();
        println!("serveur à {real:.2} m, clients {views:.2?}");
        // Un client a au plus cinq ticks de retard : il voit ce qui vient de se passer.
        past.push(real);
        let recent = &past[past.len().saturating_sub(6)..];
        let high = recent.iter().copied().fold(real, f32::max) + 0.03;
        for (count, height) in views {
            if count > 1000 && real > 0.6 {
                gap = gap.max(height - high).max(real - 0.1 - height);
            }
        }
    }
    println!("écart de hauteur {gap:.2} m");
    assert!(gap <= 0.0, "{gap}");
    assert!(fullest.iter().all(|n| *n >= 1500), "{fullest:?}");
    for _ in 0..80 {
        tick(&mut table, &mut screens);
    }
    let real = seen(&mut table.game.engine);
    println!("ensuite : serveur {real:?}");
    for s in &mut screens {
        let view = seen(&mut s.engine);
        println!("client {view:?}");
        // Il ne reste que le jet, avec autant de gouttes à la même hauteur.
        assert!((view.0 as f32 / real.0 as f32 - 1.0).abs() < 0.35);
        assert!((view.1 - real.1).abs() < 0.15);
    }
    let stream = table
        .game
        .engine
        .world
        .get_resource::<FlowStream>()
        .unwrap();
    let most = stream.bytes().values().max().copied().unwrap_or(0);
    println!("{most} octets par joueur en 5 s");
    assert!(most < 40_000, "{most}");
}
