//! Phase 156 : ce que l'IA crée par MCP pendant une partie en ligne (ballon, vérin, explosion,
//! feu) se voit chez les joueurs.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use bevy_ecs::world::World;
use se_command::CommandHistory;
use se_ecs::{ComponentRegistry, Model3d, Name, SmokeFire, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContext, handle_request};
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;

const TICK: Duration = Duration::from_millis(50);

struct Table {
    game: GameServer,
    client: NetClient,
    seen: World,
    registry: ComponentRegistry,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Table {
    fn tool(&mut self, name: &str, args: Value) {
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
        rx.blocking_recv().unwrap().unwrap();
    }

    fn play(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.game.net.receive(TICK, &mut self.game.engine.world);
            self.game.tick();
            self.client.update(TICK, MoveInput::default());
            self.client.sync_world(&mut self.seen, &self.registry);
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Objets que le joueur voit : nom, pose, modèle ou feu.
    fn visible(&mut self) -> Vec<(String, Transform3d, bool, bool)> {
        let mut query = self
            .seen
            .query::<(&Name, &Transform3d, Option<&Model3d>, Option<&SmokeFire>)>();
        query
            .iter(&self.seen)
            .map(|(n, t, m, f)| (n.0.clone(), *t, m.is_some(), f.is_some_and(|f| f.enabled)))
            .collect()
    }
}

#[test]
fn what_the_ai_creates_while_playing_is_seen_by_the_players() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se-gaz-net-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let scene = dir.join("sol.sescene");
    let ground = json!({ "version": 1, "entities": [{ "components": {
        "Name": "sol",
        "Transform3d": { "translation": [0, -0.5, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [30, 0.5, 30] } } }
    }}]});
    std::fs::write(&scene, ground.to_string()).unwrap();
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = Some(scene);
    let game = GameServer::new(&config).unwrap();
    let options = ClientOptions::new(game.net.local_addr().unwrap(), "joueur");
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut table = Table {
        game,
        client: NetClient::connect(options).unwrap(),
        seen: World::new(),
        registry,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets,
    };
    table.play(60);
    assert!(table.visible().iter().any(|v| v.0 == "sol"));

    table.tool(
        "gas_volume",
        json!({ "name": "ballon", "kind": "balloon", "gas": "hélium", "position": [3, 1, 0] }),
    );
    table.tool(
        "gas_piston",
        json!({ "name": "vérin", "position": [-3, 0.5, 0], "pressure": 6 }),
    );
    table.tool(
        "gas_blast",
        json!({ "name": "boum", "position": [15, 1, 0], "tnt": 0.01 }),
    );
    table.tool(
        "fire_create",
        json!({ "name": "foyer", "text": "feu de camp", "position": [0, 0, 8] }),
    );
    table.tool(
        "fire_create",
        json!({ "name": "grenade", "text": "grosse explosion", "position": [-15, 0, 0] }),
    );
    table.play(20);
    let seen = table.visible();
    let balloon = seen.iter().find(|v| v.0 == "ballon").unwrap();
    assert!(balloon.2 && balloon.1.translation.y > 1.1, "{balloon:?}");
    // Le corps du vérin et sa tige.
    assert_eq!(
        seen.iter().filter(|v| v.0.contains("vérin") && v.2).count(),
        2
    );
    assert!(seen.iter().any(|v| v.0 == "boum" && v.3));
    assert!(seen.iter().any(|v| v.0 == "grenade" && v.3));
    assert!(seen.iter().any(|v| v.0 == "foyer" && v.3));

    // Une explosion finie ne se rejoue pas chez un joueur qui arrive ; un feu, si.
    table.play(620);
    let seen = table.visible();
    assert!(
        !seen
            .iter()
            .any(|v| (v.0 == "boum" || v.0 == "grenade") && v.3)
    );
    assert!(seen.iter().any(|v| v.0 == "foyer" && v.3));
    // La charge a disparu du monde : une longue partie n'accumule pas d'objets invisibles.
    assert!(!seen.iter().any(|v| v.0 == "boum"), "{seen:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
