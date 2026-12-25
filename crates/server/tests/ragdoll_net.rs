//! Validation de la phase 33 bis : **un PNJ poussé dans un escalier se rattrape avec les
//! bras, tombe, puis se relève, de façon identique sur deux clients en réseau**, et l'IA
//! déclenche la scène par MCP.
//!
//! Vrai serveur (scène `assets/scenes/ragdoll33bis.sescene` : palier, escalier de 8 marches
//! de 15 cm en boîtes `Collider3d`, PNJ `personnage.glb` avec `ActiveRagdoll`), deux vrais
//! clients UDP (Alice, Bob) avec leur monde miroir, et une IA en HTTP MCP :
//! `query_entities` → `ragdoll_push` (2,5 m/s vers le bas des marches) → `ragdoll_state`.
//!
//! Le serveur décide (muscles, chute, relevé) et réplique `ActiveRagdoll` ; chaque client
//! affiche la pose physique reçue. Vérifié : les deux clients voient la même suite d'états
//! (chute → au sol → relevé → debout), les mains touchent le sol avant la tête, et
//! le PNJ se relève plus bas dans l'escalier, au même endroit chez les deux clients.
//!
//! `SE_SHOT_DIR=dossier` écrit la chute vue par Alice (GPU réel).
//! `cargo test -p server --test ragdoll_net -- --nocapture`

#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use se_anim::{ActiveRagdoll, AnimAssets, RagdollState, advance_local, register_anim_components};
use se_command::CommandHistory;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Name, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn npc(world: &mut World) -> Option<(Entity, ActiveRagdoll, Transform3d)> {
    let mut q = world.query::<(Entity, &Name, &ActiveRagdoll, &Transform3d)>();
    q.iter(world)
        .find(|(_, n, _, _)| n.0 == "pnj")
        .map(|(e, _, r, t)| (e, r.clone(), *t))
}

/// Ce que voit un client.
#[derive(Default, Debug)]
struct Seen {
    states: Vec<RagdollState>,
    hands_first: Option<bool>,
    final_root: Option<glam::Vec3>,
    falls: u32,
    /// Chaque nœud du corps, à la dernière image où il était au sol.
    lying: Vec<[f32; 3]>,
}

const HANDS: [&str; 2] = ["main.G", "main.D"];

fn observe(world: &mut World, seen: &mut Seen) {
    let Some((_, rag, t)) = npc(world) else {
        return;
    };
    if seen.states.last() != Some(&rag.state)
        && !(seen.states.is_empty() && rag.state == RagdollState::Standing)
    {
        seen.states.push(rag.state);
    }
    seen.falls = rag.falls;
    seen.final_root = Some(t.translation);
    if rag.state == RagdollState::Down {
        seen.lying.clone_from(&rag.points);
    }
    if matches!(rag.state, RagdollState::Falling | RagdollState::Down)
        && seen.hands_first.is_none()
        && let Some(assets) = world.get_resource::<AnimAssets>()
        && let Ok(skeleton) = assets.skeleton("models/personnage.glb")
    {
        let height = |name: &str| {
            let i = skeleton.nodes.iter().position(|n| n.name == name)?;
            let p = glam::Vec3::from(*rag.points.get(i)?);
            let floor = stair_height(p.z);
            Some(p.y - floor)
        };
        let hand = HANDS
            .iter()
            .filter_map(|h| height(h))
            .fold(f32::MAX, f32::min);
        let head = height("tete").unwrap_or(f32::MAX);
        if hand < 0.12 || head < 0.12 {
            seen.hands_first = Some(hand < 0.12 && hand <= head);
        }
    }
}

/// Hauteur des marches de la scène (palier à 1,2 m au-delà de z = −4,4).
fn stair_height(z: f32) -> f32 {
    if z < -4.4 {
        return 1.2;
    }
    let k = ((-z - 2.0) / 0.3).ceil().clamp(0.0, 8.0);
    0.15 * k
}

#[test]
fn npc_pushed_down_the_stairs_falls_and_gets_up_on_two_clients() {
    let mut config = ServerConfig::load(assets().join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = Some(assets().join("scenes/ragdoll33bis.sescene"));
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
        assets_root: assets(),
    });
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = ["Alice", "Bob"]
        .iter()
        .map(|name| NetClient::connect(ClientOptions::new(udp, *name)).unwrap())
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_anim_components(&mut registry).unwrap();
    let mut mirrors: Vec<World> = (0..2)
        .map(|_| {
            let mut w = World::new();
            w.insert_resource(AnimAssets::new(assets()));
            w
        })
        .collect();

    let (tx, rx) = mpsc::channel::<Value>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let start = Instant::now();
        loop {
            let list = ai.call("list_players", json!({"bots": false}));
            if list["total"] == 2 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        }
        thread::sleep(Duration::from_millis(800));
        let found = ai.call("query_entities", json!({"name_contains": "pnj"}));
        let id = found["entities"][0]["id"].as_u64().unwrap();
        let pushed = ai.call_text(
            "ragdoll_push",
            json!({"id": id, "velocity": [0.0, 0.0, 2.5]}),
        );
        tx.send(json!(pushed)).unwrap();
        let start = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(250));
            let state = ai.call("ragdoll_state", json!({"id": id}));
            if state["state"] == "standing" && state["falls"] == 1 {
                tx.send(state).unwrap();
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "pas relevé : {state}"
            );
        }
    });

    let mut replies = Vec::new();
    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut seen: Vec<Seen> = (0..2).map(|_| Seen::default()).collect();
    let mut done_at: Option<Instant> = None;
    let mut shots = 0;
    let shot_dir = std::env::var("SE_SHOT_DIR").ok().map(PathBuf::from);
    let mut falling_since: Option<Instant> = None;
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        for ((p, mirror), s) in players
            .iter_mut()
            .zip(mirrors.iter_mut())
            .zip(seen.iter_mut())
        {
            p.update(dt, MoveInput::default());
            p.sync_world(mirror, &registry);
            advance_local(mirror, dt.as_secs_f32(), p.display_tick());
            observe(mirror, s);
        }
        while let Ok(v) = rx.try_recv() {
            replies.push(v);
        }
        if let Some(dir) = &shot_dir
            && let Some((_, rag, _)) = npc(&mut mirrors[0])
        {
            if rag.state == RagdollState::Falling && falling_since.is_none() {
                falling_since = Some(Instant::now());
            }
            let due = match shots {
                0 => falling_since.is_some_and(|t| t.elapsed() > Duration::from_millis(350)),
                1 => rag.state == RagdollState::Down,
                2 => rag.state == RagdollState::GettingUp && rag.timer > 0.6,
                _ => false,
            };
            if due {
                let name = ["ragdoll_chute", "ragdoll_au_sol", "ragdoll_releve"][shots];
                shoot(&mut mirrors[0], dir, name);
                shots += 1;
            }
        }
        if replies.len() == 2 && done_at.is_none() {
            done_at = Some(Instant::now());
        }
        if ai.is_finished() && done_at.is_some_and(|t| t.elapsed() > Duration::from_millis(600)) {
            break;
        }
        assert!(Instant::now() < deadline, "test trop long : {seen:?}");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    for p in &players {
        assert_eq!(p.state(), &ClientState::Connected);
    }
    let server_root = npc(&mut game.engine.world).unwrap().2.translation;
    println!("IA : {}", replies[0]);
    println!("IA (ragdoll_state) : {}", replies[1]);
    println!("serveur : relevé en {server_root}");
    for (name, s) in ["Alice", "Bob"].iter().zip(&seen) {
        println!("{name} : {s:?}");
    }
    use RagdollState::{Down, Falling, GettingUp, Standing, Stumbling};
    for s in &seen {
        // Poussée forte : la phase « titube » ne dure qu'un tick (elle peut tomber entre
        // deux instantanés), la suite est la même partout.
        let mut tail: Vec<_> = s
            .states
            .iter()
            .copied()
            .filter(|x| *x != Stumbling)
            .collect();
        // Mal parti pour se relever sur une marche, il se repose et essaie ailleurs, une fois
        // au plus : la chute compte toujours pour une.
        if let Some(retry) = tail.windows(2).position(|w| w == [GettingUp, Falling]) {
            let down = usize::from(tail.get(retry + 2) == Some(&Down));
            tail.drain(retry..retry + 2 + down);
        }
        assert_eq!(tail, vec![Falling, Down, GettingUp, Standing], "{s:?}");
        assert_eq!(s.falls, 1);
        assert_eq!(s.hands_first, Some(true), "mains d'abord : {s:?}");
        let root = s.final_root.unwrap();
        assert!(
            root.distance(server_root) < 0.02,
            "client {root} ≠ serveur {server_root}"
        );
    }
    // Phase 181 : le corps entier est couché pareil chez les deux joueurs, pas que sa racine.
    let [alice, bob] = [&seen[0].lying, &seen[1].lying];
    assert!(!alice.is_empty() && alice.len() == bob.len());
    let gap = (alice.iter().zip(bob))
        .map(|(a, b)| glam::Vec3::from(*a).distance(glam::Vec3::from(*b)))
        .fold(0.0, f32::max);
    println!("plus grand écart entre les deux corps couchés : {gap:.4} m");
    assert!(gap < 0.02, "corps couchés à {gap} m l'un de l'autre");
    assert!(
        server_root.y < 1.0,
        "relevé plus bas dans l'escalier : {server_root}"
    );
    assert!(server_root.z > -4.4, "{server_root}");
}

/// Capture de l'écran d'Alice (monde miroir).
fn shoot(mirror: &mut World, dir: &std::path::Path, name: &str) {
    let mut engine = se_core::Engine::new(20.0).unwrap();
    register_anim_components(&mut engine.registry).unwrap();
    std::mem::swap(&mut engine.world, mirror);
    let request = se_mcp::ScreenshotRequest {
        width: 1280,
        height: 720,
        center: None,
        view_height: None,
        eye: Some([3.6, 2.2, -1.2]),
        look_at: Some([0.0, 0.6, -3.4]),
    };
    let mut capturer = client::capture::Capturer::new(assets(), se_render::TextureFilter::Linear);
    let png = capturer.capture(&mut engine, &request);
    std::mem::swap(&mut engine.world, mirror);
    match png {
        Ok(png) => {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("{name}.png")), png).unwrap();
        }
        Err(e) => println!("capture impossible : {e}"),
    }
}
