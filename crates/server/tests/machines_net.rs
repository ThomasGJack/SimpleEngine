//! Phase 209 en ligne : deux joueurs voient chaque roue d'une machine au même angle, sans que rien
//! ne soit envoyé tant qu'elle tourne rond. Vrai serveur et vrais clients UDP.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use se_command::CommandHistory;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, EntityId, MachineMotion, MachinePart, MachineTurn};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, MoveInput, NetClient, NetId, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;
use std::collections::BTreeMap;

const TICK: Duration = Duration::from_millis(50);

struct Room {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Room {
    /// Serveur vide, avec un sol.
    fn new(name: &str) -> Self {
        let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        config.slots = 16;
        // Un sol en 3D : c'est lui qui fait naître les joueurs dans le même espace.
        let dir =
            std::env::temp_dir().join(format!("se-machines-net-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let scene = dir.join("scenes/machines.sescene");
        let floor = json!({ "Name": "sol", "Transform3d": { "translation": [0, -0.5, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [30, 0.5, 30] } } } });
        std::fs::write(
            &scene,
            json!({ "version": 1, "entities": [{ "components": floor }] }).to_string(),
        )
        .unwrap();
        config.scene = Some(scene);
        let game = GameServer::new(&config).unwrap();
        Self {
            game,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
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
        match rx.blocking_recv().unwrap().unwrap().remove(0) {
            ToolContent::Json(v) => v,
            ToolContent::Text(t) => serde_json::from_str(&t).unwrap_or(Value::Null),
            ToolContent::Png(_) => Value::Null,
        }
    }
}

/// Angle de chaque pièce au tick `now`, par identifiant réseau. Chez un joueur, les liens le citent ;
/// chez le serveur, ils citent l'entité.
fn angles(world: &mut World, now: f64) -> BTreeMap<u32, f64> {
    let mut motions = world.query::<(Option<&EntityId>, &NetId, &MachineMotion)>();
    let motions: BTreeMap<u64, MachineMotion> = (motions.iter(world))
        .map(|(id, net, m)| (id.map_or(u64::from(net.0), |id| id.0), m.clone()))
        .collect();
    let mut turns = world.query::<(&NetId, &MachineTurn)>();
    turns
        .iter(world)
        .filter_map(|(net, turn)| {
            let motion = motions.get(&turn.lead.0)?;
            let angle = motion.angle(turn.group as usize, now, TICK.as_secs_f64());
            Some((net.0, turn.place(angle)))
        })
        .collect()
}

#[test]
fn two_players_see_every_wheel_at_the_same_angle() {
    let mut room = Room::new("moulin");
    let udp = room.game.net.local_addr().unwrap();
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..2)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let mut made = Value::Null;
    let mut rewritten = 0;
    let mut last = MachineMotion::default();
    for tick in 0..700 {
        match tick {
            60 => {
                made = room.tool(
                    "machine_create",
                    json!({ "what": "un moulin à eau et une scie", "position": [0, 0, 6] }),
                );
            }
            // Le bois devient dur : la machine ralentit chez tout le monde.
            500 => {
                let saw = made["parts"].as_array().unwrap();
                let saw = saw.iter().find(|p| p["kind"] == "tool").unwrap();
                room.tool(
                    "machine_set",
                    json!({ "id": saw["id"], "size": { "load": 2 } }),
                );
            }
            _ => {}
        }
        room.game.net.receive(TICK, &mut room.game.engine.world);
        room.game.tick();
        for (client, world) in &mut players {
            client.update(TICK, MoveInput::default());
            client.sync_world(world, &registry);
        }
        let world = &mut room.game.engine.world;
        let mut query = world.query::<&MachineMotion>();
        if let Some(motion) = query.iter(world).find(|m| !m.turns.is_empty())
            && *motion != last
        {
            last = motion.clone();
            // Lancée, elle ne se raconte plus.
            rewritten += usize::from((400..500).contains(&tick));
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    let now = room.game.engine.world.resource::<se_core::Tick>().0 as f64;
    let truth = angles(&mut room.game.engine.world, now);
    assert!(truth.len() > 6, "{truth:?}");
    let mut fastest: f64 = 0.0;
    let seen: Vec<_> = players.iter_mut().map(|(_, w)| angles(w, now)).collect();
    for (id, angle) in &truth {
        fastest = fastest.max(angle.abs());
        let both = [seen[0].get(id), seen[1].get(id)];
        let [Some(a), Some(b)] = both else {
            panic!("pièce {id} : {both:?}");
        };
        assert!((a - b).abs() < 0.02, "pièce {id} : {a} et {b}");
        assert!((a - angle).abs() < 0.05, "pièce {id} : {a} pour {angle}");
    }
    assert!(fastest > 100.0, "{fastest}");
    assert!(rewritten <= 6, "{rewritten} envois en cinq secondes");
    // Les réglages aussi passent.
    let mut parts = players[1].1.query::<&MachinePart>();
    assert_eq!(
        parts.iter(&players[1].1).count(),
        truth.len(),
        "chaque pièce est chez le joueur"
    );
}
