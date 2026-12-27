//! Phase 197, par MCP : une rivière née d'une phrase, une crue, et la même berge emportée chez les
//! deux joueurs qui la regardent.
//!
//! `cargo test -p server --test riviere_a_deux -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::LiquidFlow;
use se_ecs::entity::Entity;
use se_liquid::{stream::FlowReceiver, stream::FlowStream};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_physics::Physics3dConfig;
use se_terrain::TerrainWear;
use serde_json::{Value, json};
use server::GameServer;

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
    fn new(assets: &std::path::Path, scene: &str) -> Self {
        let assets = assets.to_owned();
        let scene = assets.join(scene);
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
        se_terrain::register_terrain_components(&mut engine.registry).unwrap();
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

fn worn(engine: &mut Engine) -> TerrainWear {
    let mut query = engine.world.query::<&TerrainWear>();
    (query.iter(&engine.world).next().cloned()).unwrap_or_default()
}

fn bytes(table: &Table) -> usize {
    let stream = table.game.engine.world.resource::<FlowStream>();
    stream.bytes().values().max().copied().unwrap_or(0) as usize
}

#[test]
fn two_players_see_the_same_bank_carried_away() {
    let assets = std::env::temp_dir().join(format!("se_riviere_a_deux_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(assets.join("scenes")).unwrap();
    let empty = r#"{ "version": 2, "entities": [] }"#;
    std::fs::write(assets.join("scenes/vide.sescene"), empty).unwrap();
    // L'auteur crée sa rivière et l'enregistre ; le serveur ouvre ensuite cette scène.
    let mut table = Table::new(&assets, "scenes/vide.sescene");
    // Une petite rivière : sa crue tient dans un test.
    let made = table.call(
        "river_create",
        json!({ "description": "une rivière de 8 m de large qui descend de la montagne à la mer",
                "seed": 3 }),
    );
    assert_eq!(made["flows_in_game"], true, "{made}");
    table.call("save_scene", json!({ "path": "scenes/riviere.sescene" }));
    let mut table = Table::new(&assets, "scenes/riviere.sescene");
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..2).map(|i| Screen::new(port, i)).collect();
    for _ in 0..100 {
        tick(&mut table, &mut screens);
    }
    assert!(
        screens
            .iter()
            .all(|s| *s.net.state() == ClientState::Connected)
    );
    table.call(
        "river_flood",
        json!({ "strength": 3, "minutes": 0.4, "wear": 200 }),
    );
    let before = bytes(&table);
    for _ in 0..720 {
        tick(&mut table, &mut screens);
    }
    println!(
        "crue : {} octets par joueur et par seconde",
        (bytes(&table) - before) / 36
    );
    // La crue est passée : la rivière finit de déposer, les joueurs reçoivent les derniers carreaux.
    let flow = (table.game.engine.world.query::<(Entity, &LiquidFlow)>())
        .iter(&table.game.engine.world)
        .map(|(e, _)| e)
        .next()
        .unwrap();
    let mut spread = table.game.engine.world.get_mut::<LiquidFlow>(flow).unwrap();
    spread.erosion = 0.0;
    for _ in 0..400 {
        tick(&mut table, &mut screens);
    }
    let real = worn(&mut table.game.engine);
    let deep = -real.extremes().0;
    println!(
        "berge creusée de {deep:.2} m, {:.0} m³ arrachés",
        real.dug()
    );
    assert!(deep > 0.5, "{deep}");
    let mut views = Vec::new();
    for s in &mut screens {
        let view = worn(&mut s.engine);
        let mut gap = 0.0_f32;
        for (key, _) in real.tiles() {
            let (low, high) = real.bounds(key);
            for step in 0..64 {
                let part = glam::Vec2::new((step % 8) as f32, (step / 8) as f32) / 8.0;
                let at = low + (high - low) * part;
                gap = gap.max((real.at(at.x, at.y) - view.at(at.x, at.y)).abs());
            }
        }
        println!(
            "joueur : écart au plus {gap:.3} m, {} carreaux",
            view.tiles().count()
        );
        assert!(gap < 0.05, "{gap}");
        views.push(view.extremes());
    }
    assert_eq!(views[0], views[1]);
    let _ = std::fs::remove_dir_all(&assets);
}
