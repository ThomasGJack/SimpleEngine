//! Un serveur piloté par MCP et de vrais clients devant des bâtiments qui s'effondrent.

#![allow(clippy::unwrap_used, dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_command::{CommandHistory, EntityId};
use se_core::Engine;
use se_destruction::{DestructionReceiver, Fallen, Rubble, RubbleShards, StructurePart};
use se_ecs::Transform3d;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, MoveInput, NetClient, NetId, ServerConfig};
use se_persist::{MemoryWorldStore, WorldSaver};
use se_physics::Physics3d;
use serde_json::{Value, json};
use server::{GameServer, ServerSetup, WorldPersistence};

/// 20 Ko/s.
pub const LIMIT: u32 = 20 * 1024;

pub struct Table {
    pub game: GameServer,
    pub history: CommandHistory,
    pub run: RunState,
    pub log: McpLog,
    pub assets: PathBuf,
    /// Temps vécu par les clients depuis le premier tick.
    pub shown: Duration,
    /// Dernier tick vu, et quand.
    pub beat: (u32, Instant),
}

impl Table {
    /// Démarre le serveur sur `store` : la scène d'abord, puis ce que la base a gardé.
    pub fn new(store: &MemoryWorldStore) -> Self {
        Self::on_ground(store, 60.0)
    }

    /// Comme [`Self::new`], sur un sol qui s'étend à `reach` mètres au nord et au sud.
    pub fn on_ground(store: &MemoryWorldStore, reach: f32) -> Self {
        let assets = std::env::temp_dir().join(format!("se_effondrement_{}", std::process::id()));
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        let scene = assets.join("scenes/ville.sescene");
        std::fs::write(
            &scene,
            serde_json::json!({ "version": 2, "entities": [ { "components": { "Name": "sol",
              "Transform3d": { "translation": [0, -0.5, 0] },
              "Collider3d": { "shape": { "box": { "half_extents": [60, 0.5, reach] } } } } } ] })
            .to_string(),
        )
        .unwrap();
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
            game: GameServer::with_setup(
                &config,
                ServerSetup {
                    world_persistence: Some(WorldPersistence::new(
                        WorldSaver::new(store.clone(), Duration::from_millis(50)).unwrap(),
                        "memory",
                    )),
                    ..ServerSetup::default()
                },
            )
            .unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
            shown: Duration::ZERO,
            beat: (0, Instant::now()),
        }
    }

    pub fn call(&mut self, tool: &str, args: Value) -> Value {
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

pub struct Screen {
    pub net: NetClient,
    pub engine: Engine,
    pub receiver: DestructionReceiver,
    /// Ce que le joueur tient enfoncé.
    pub input: MoveInput,
}

impl Screen {
    pub fn new(port: u16, name: usize) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        engine.world.insert_resource(Physics3d::default());
        let to = ([127, 0, 0, 1], port).into();
        Self {
            net: NetClient::connect(ClientOptions::new(to, format!("joueur {name}"))).unwrap(),
            engine,
            receiver: DestructionReceiver::default(),
            input: MoveInput::default(),
        }
    }

    pub fn frame(&mut self, dt: Duration) {
        self.net.update(dt, self.input);
        self.net
            .sync_world(&mut self.engine.world, &self.engine.registry);
        self.receiver
            .update(&mut self.net, &mut self.engine.world, dt.as_secs_f32());
    }
}

/// Fait vivre le serveur et les clients pendant `seconds` du temps du serveur : les clients ne
/// le devancent pas, même si une version de débogage calcule moins vite que 20 Hz. Renvoie le
/// plus gros débit d'un joueur sur une seconde.
pub fn live(table: &mut Table, screens: &mut [Screen], seconds: f32) -> u32 {
    let first = table.game.net.tick();
    let ticks = (seconds * 20.0) as u32;
    let step = Duration::from_millis(50);
    let limit = Instant::now() + Duration::from_secs(60);
    let mut most = 0;
    loop {
        table.game.poll();
        let done = table.game.net.tick() - first;
        let now = Instant::now();
        // Une seule horloge pour toute la partie, celle du serveur : sur une machine chargée, il
        // prend du retard puis enchaîne ses ticks, et les clients vivent exactement ce temps.
        if table.beat.0 != first + done {
            table.beat = (first + done, now);
        }
        let within = (now - table.beat.1).min(step);
        let dt = (step * (first + done) + within).saturating_sub(table.shown);
        table.shown += dt;
        for s in screens.iter_mut() {
            s.frame(dt);
        }
        for v in table.game.net.viewer_stats(&table.game.engine.world) {
            most = most.max(v.bytes_per_sec);
        }
        if done >= ticks {
            return most;
        }
        assert!(
            now < limit,
            "le serveur n'avance plus : {done} ticks sur {ticks}"
        );
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// Ce qui reste d'un élément : sa place, tombé ou non, et ses morceaux détachés.
#[derive(Debug, Clone)]
pub struct Seen {
    pub place: Vec3,
    pub fallen: bool,
    pub rubble: Option<Rubble>,
    pub shards: RubbleShards,
}

pub fn seen(world: &bevy_ecs::world::World, e: bevy_ecs::entity::Entity) -> Seen {
    Seen {
        place: world.get::<Transform3d>(e).unwrap().translation,
        fallen: world.get::<Fallen>(e).is_some(),
        rubble: world.get::<Rubble>(e).cloned(),
        shards: world.get::<RubbleShards>(e).cloned().unwrap_or_default(),
    }
}

/// Éléments porteurs du serveur.
pub fn ruins(table: &mut Table) -> BTreeMap<EntityId, (NetId, Seen)> {
    let world = &mut table.game.engine.world;
    let mut query =
        world.query_filtered::<(&EntityId, &NetId, bevy_ecs::entity::Entity), bevy_ecs::query::With<StructurePart>>();
    let all: Vec<_> = query.iter(world).map(|(i, n, e)| (*i, *n, e)).collect();
    all.into_iter()
        .map(|(id, net, e)| (id, (net, seen(world, e))))
        .collect()
}

/// Plus grand écart de place entre deux états d'un même élément ; panique s'ils ne sont pas
/// brisés de la même façon.
pub fn gap(name: &str, a: &Seen, b: &Seen) -> f32 {
    assert_eq!(a.rubble, b.rubble, "{name} : pas la même découpe");
    let numbers = |s: &Seen| s.shards.loose.iter().map(|l| l.shard).collect::<Vec<_>>();
    assert_eq!(numbers(a), numbers(b), "{name} : pas les mêmes morceaux");
    assert_eq!(a.shards.gone, b.shards.gone, "{name}");
    let pairs = a.shards.loose.iter().zip(&b.shards.loose);
    pairs
        .map(|(x, y)| x.position.distance(y.position))
        .fold(a.place.distance(b.place), f32::max)
}
