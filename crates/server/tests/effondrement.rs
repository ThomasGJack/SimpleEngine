//! Critère de la phase 160, entièrement par MCP : un immeuble de 5 étages perd deux poteaux
//! devant 10 vrais clients. Seule la partie portée tombe, tous voient le même effondrement sous
//! 20 Ko/s, et la ruine est la même après un redémarrage du serveur.
//!
//! `cargo test -p server --test effondrement -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_command::{CommandHistory, EntityId};
use se_core::Engine;
use se_destruction::{DestructionReceiver, Fallen, Rubble, RubbleShards, StructurePart};
use se_ecs::Transform3d;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, NetId, ServerConfig};
use se_persist::{MemoryWorldStore, WorldSaver};
use se_physics::Physics3d;
use serde_json::{Value, json};
use server::{GameServer, ServerSetup, WorldPersistence};

const PLAYERS: usize = 10;
/// 20 Ko/s.
const LIMIT: u32 = 20 * 1024;

struct Table {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
    /// Temps vécu par les clients depuis le premier tick.
    shown: Duration,
    /// Dernier tick vu, et quand.
    beat: (u32, Instant),
}

impl Table {
    /// Démarre le serveur sur `store` : la scène d'abord, puis ce que la base a gardé.
    fn new(store: &MemoryWorldStore) -> Self {
        let assets = std::env::temp_dir().join(format!("se_effondrement_{}", std::process::id()));
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        let scene = assets.join("scenes/ville.sescene");
        std::fs::write(
            &scene,
            r#"{ "version": 2, "entities": [ { "components": { "Name": "sol",
              "Transform3d": { "translation": [0, -0.5, 0] },
              "Collider3d": { "shape": { "box": { "half_extents": [60, 0.5, 60] } } } } } ] }"#,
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
    receiver: DestructionReceiver,
}

impl Screen {
    fn new(port: u16, name: usize) -> Self {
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
        }
    }

    fn frame(&mut self, dt: Duration) {
        self.net.update(dt, MoveInput::default());
        self.net
            .sync_world(&mut self.engine.world, &self.engine.registry);
        self.receiver
            .update(&mut self.net, &mut self.engine.world, dt.as_secs_f32());
    }
}

/// Fait vivre le serveur et les clients pendant `seconds` du temps du serveur : les clients ne
/// le devancent pas, même si une version de débogage calcule moins vite que 20 Hz. Renvoie le
/// plus gros débit d'un joueur sur une seconde.
fn live(table: &mut Table, screens: &mut [Screen], seconds: f32) -> u32 {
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
struct Seen {
    place: Vec3,
    fallen: bool,
    rubble: Option<Rubble>,
    shards: RubbleShards,
}

fn seen(world: &bevy_ecs::world::World, e: bevy_ecs::entity::Entity) -> Seen {
    Seen {
        place: world.get::<Transform3d>(e).unwrap().translation,
        fallen: world.get::<Fallen>(e).is_some(),
        rubble: world.get::<Rubble>(e).cloned(),
        shards: world.get::<RubbleShards>(e).cloned().unwrap_or_default(),
    }
}

/// Éléments porteurs du serveur.
fn ruins(table: &mut Table) -> BTreeMap<EntityId, (NetId, Seen)> {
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
fn gap(name: &str, a: &Seen, b: &Seen) -> f32 {
    assert_eq!(a.rubble, b.rubble, "{name} : pas la même découpe");
    let numbers = |s: &Seen| s.shards.loose.iter().map(|l| l.shard).collect::<Vec<_>>();
    assert_eq!(numbers(a), numbers(b), "{name} : pas les mêmes morceaux");
    assert_eq!(a.shards.gone, b.shards.gone, "{name}");
    let pairs = a.shards.loose.iter().zip(&b.shards.loose);
    pairs
        .map(|(x, y)| x.position.distance(y.position))
        .fold(a.place.distance(b.place), f32::max)
}

#[test]
fn un_immeuble_perd_deux_poteaux_devant_10_joueurs_et_reste_en_ruine() {
    let store = MemoryWorldStore::new();
    let mut table = Table::new(&store);
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..PLAYERS).map(|i| Screen::new(port, i)).collect();
    let made = table.call(
        "structure_object",
        json!({ "kind": "building", "position": [0, 0, -14] }),
    );
    let parts: BTreeMap<EntityId, String> = made["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let id = serde_json::from_value(p["id"].clone()).unwrap();
            (id, p["name"].as_str().unwrap().to_owned())
        })
        .collect();
    live(&mut table, &mut screens, 6.0);
    assert!(
        screens
            .iter()
            .all(|s| *s.net.state() == ClientState::Connected),
        "tous les clients ne sont pas entrés"
    );
    let state = table.call("structure_state", json!({}));
    assert_eq!(state["fallen"], json!([]));
    assert_eq!(state["broken"], json!([]));

    for (id, name) in &parts {
        if name.ends_with("poteau A1 étage 0") || name.ends_with("poteau A2 étage 0") {
            table.call("delete_entity", json!({ "id": id, "confirm": true }));
        }
    }
    let mut peak = 0;
    for second in 1..=12 {
        let rate = live(&mut table, &mut screens, 1.0);
        println!("seconde {second} : {:.1} Ko/s", rate as f32 / 1024.0);
        peak = peak.max(rate);
    }
    println!("débit au plus fort : {:.1} Ko/s", peak as f32 / 1024.0);

    // Seule tombe la partie que portaient les deux poteaux : la travée A.
    let truth = ruins(&mut table);
    let down = |s: &Seen| {
        let count = s.rubble.as_ref().map_or(1, |r| usize::from(r.pieces));
        s.fallen || s.shards.loose.len() + s.shards.gone.len() > count / 2
    };
    for (id, name) in &parts {
        let mut words = name.split(' ').skip(1);
        let (what, at) = (words.next().unwrap(), words.next().unwrap());
        let carried = match what {
            "poteau" | "poutre" => at == "A1" || at == "A2",
            _ => at.starts_with('A'),
        };
        let fell = truth.get(id).is_none_or(|(_, s)| down(s));
        assert_eq!(fell, carried, "{name}");
    }

    // Les 10 joueurs voient la même ruine.
    let (mut worst, mut shards) = (0.0_f32, 0);
    for s in &screens {
        for (id, (net, there)) in &truth {
            let entity = s.net.mirror_entity(net.0).unwrap();
            let here = seen(&s.engine.world, entity);
            worst = worst.max(gap(&parts[id], there, &here));
            shards += here.shards.loose.len();
        }
    }
    println!("{shards} morceaux vus, écart le plus grand {worst:.4} m");
    assert!(worst < 0.15, "{worst} m");
    assert!(peak < LIMIT, "{peak} octets/s");

    // Arrêt, puis nouveau départ sur la même base.
    drop(screens);
    let written = table.game.save_world().unwrap();
    table.game.net.shutdown();
    drop(table);
    println!(
        "{written} objets au dernier lot, {} en base",
        store.snapshot().len()
    );
    let mut table = Table::new(&store);
    assert_eq!(table.game.building.ruins, truth.len());
    let mut worst = [0.0_f32; 2];
    for (step, worst) in worst.iter_mut().enumerate() {
        // Au premier tick, puis 5 s plus tard.
        for _ in 0..(100 * step).max(1) {
            table.game.tick();
        }
        let after = ruins(&mut table);
        assert_eq!(after.len(), truth.len(), "des éléments ont disparu");
        for (id, (_, before)) in &truth {
            let (_, now) = &after[id];
            assert_eq!(before.fallen, now.fallen, "{}", parts[id]);
            *worst = worst.max(gap(&parts[id], before, now));
        }
    }
    println!(
        "après redémarrage : écart le plus grand {:.4} m, {:.4} m après 5 s",
        worst[0], worst[1]
    );
    assert!(worst[0] < 0.02, "{} m", worst[0]);
    // Les quelques morceaux qui bougeaient encore à l'arrêt finissent de se poser.
    assert!(worst[1] < 0.2, "{} m", worst[1]);
}
