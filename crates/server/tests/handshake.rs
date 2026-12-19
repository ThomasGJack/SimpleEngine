//! Validation de la phase 31 (2/2) : **deux joueurs se serrent la main en réseau**.
//!
//! Vrai serveur (`assets/server3d.seserver`, avatars `personnage.glb`), deux vrais clients
//! UDP (Alice, Bob) avec leur monde miroir, et une IA qui pilote tout en HTTP MCP :
//! `list_players` (ID d'entité des avatars) puis `anim_start_interaction`.
//!
//! Le serveur place les deux avatars face à face et fixe le tick de départ ; le composant
//! `Interaction` est répliqué. Chaque client calcule le temps du clip à partir du tick serveur
//! affiché ([`se_net::NetClient::display_tick`]) : vérifié ici, les deux mains se rejoignent
//! (< 10 cm) sur chaque écran, et les deux clients jouent le même instant (< 1 tick d'écart).
//!
//! `SE_SHOT_DIR=dossier` écrit la poignée de main vue par Alice (GPU réel).
//! `cargo test -p server --test handshake -- --nocapture`

#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_anim::{AnimAssets, Interaction, advance_local, evaluate_entity, register_anim_components};
use se_command::CommandHistory;
use se_ecs::ComponentRegistry;
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Avatars du miroir qui serrent la main : (entité, interaction).
fn shaking(world: &mut World) -> Vec<(Entity, Interaction)> {
    let mut q = world.query::<(Entity, &Interaction)>();
    let mut out: Vec<_> = q
        .iter(world)
        .filter(|(_, i)| i.started())
        .map(|(e, i)| (e, i.clone()))
        .collect();
    out.sort_by_key(|(_, i)| i.partner);
    out
}

/// Main droite (côté +X du modèle, comme l'IK de l'interaction).
fn right_hand(world: &World, entity: Entity) -> glam::Vec3 {
    evaluate_entity(world, entity, 0.0, None)
        .unwrap()
        .position("main.G")
        .unwrap()
}

#[test]
fn two_players_shake_hands_over_the_network() {
    let mut config = ServerConfig::load(assets().join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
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
        let players = loop {
            let list = ai.call("list_players", json!({"bots": false}));
            if list["total"] == 2 {
                break list;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        };
        // Laisse les joueurs apparaître chez les deux clients.
        thread::sleep(Duration::from_millis(800));
        let ids: Vec<u64> = players["players"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["entity_id"].as_u64().unwrap())
            .collect();
        let started = ai.call("anim_start_interaction", json!({"a": ids[0], "b": ids[1]}));
        tx.send(started).unwrap();
        thread::sleep(Duration::from_millis(1500));
        tx.send(ai.call("anim_inspect", json!({"id": ids[0]})))
            .unwrap();
    });

    let mut replies = Vec::new();
    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut samples = 0;
    let mut worst_gap: f32 = 0.0;
    let mut worst_sync: f32 = 0.0;
    let mut max_time: f32 = 0.0;
    let mut finished_at: Option<Instant> = None;
    let mut shot_taken = false;
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        for (p, mirror) in players.iter_mut().zip(mirrors.iter_mut()) {
            p.update(dt, MoveInput::default());
            p.sync_world(mirror, &registry);
            advance_local(mirror, dt.as_secs_f32(), p.display_tick());
        }
        while let Ok(v) = rx.try_recv() {
            replies.push(v);
        }
        // Mesures à poids d'IK plein (entre 0,5 s et 2,5 s du clip de 3 s).
        let pairs: Vec<Vec<(Entity, Interaction)>> =
            mirrors.iter_mut().map(|m| shaking(m)).collect();
        if pairs.iter().all(|p| p.len() == 2) {
            let times: Vec<f32> = pairs.iter().map(|p| p[0].1.time).collect();
            for (k, p) in pairs.iter().enumerate() {
                // Les deux avatars d'un même écran : même instant exactement.
                assert!((p[0].1.time - p[1].1.time).abs() < 1e-6, "{p:?}");
                if p[0].1.hand_weight() >= 1.0 {
                    let a = right_hand(&mirrors[k], p[0].0);
                    let b = right_hand(&mirrors[k], p[1].0);
                    worst_gap = worst_gap.max(a.distance(b));
                    samples += 1;
                }
            }
            worst_sync = worst_sync.max((times[0] - times[1]).abs());
            max_time = max_time.max(times[0]);
            if let Ok(dir) = std::env::var("SE_SHOT_DIR")
                && !shot_taken
                && times[0] > 1.3
            {
                shot_taken = true;
                shoot(&mut mirrors[0], &pairs[0], &PathBuf::from(dir));
            }
        } else if max_time > 2.5 && finished_at.is_none() {
            finished_at = Some(Instant::now());
        }
        if ai.is_finished() && finished_at.is_some_and(|t| t.elapsed() > Duration::from_millis(300))
        {
            break;
        }
        assert!(Instant::now() < deadline, "test trop long ({max_time} s)");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    while let Ok(v) = rx.try_recv() {
        replies.push(v);
    }
    for p in &players {
        assert_eq!(p.state(), &ClientState::Connected);
    }
    println!("IA : {}", replies[0]);
    println!(
        "IA (anim_inspect, interaction) : {}",
        replies[1]["interaction"]
    );
    println!(
        "{samples} mesures : écart des mains max {:.1} cm, écart de temps entre clients max {:.1} ms, temps max {max_time:.2} s",
        worst_gap * 100.0,
        worst_sync * 1000.0
    );
    assert!(replies[1]["interaction"]["start_tick"].as_u64().unwrap() > 0);
    assert!(samples > 20, "{samples} mesures");
    assert!(worst_gap < 0.10, "mains à {worst_gap} m");
    assert!(
        worst_sync < 0.05,
        "clients décalés de {worst_sync} s (> 1 tick)"
    );
    assert!(max_time > 2.5, "clip pas joué jusqu'au bout ({max_time} s)");
    // L'interaction est retirée partout à la fin (le serveur l'enlève, répliqué).
    let mut q = game.engine.world.query::<&Interaction>();
    assert_eq!(q.iter(&game.engine.world).count(), 0);
    for m in &mut mirrors {
        assert!(shaking(m).is_empty());
    }
}

/// Capture de l'écran d'Alice (monde miroir) pendant la poignée de main.
fn shoot(mirror: &mut World, pair: &[(Entity, Interaction)], dir: &std::path::Path) {
    let grip = glam::Vec3::from(pair[0].1.grip.unwrap());
    let place = |i: &Interaction| {
        let p = i.place.unwrap();
        glam::Vec3::new(p[0], 0.0, p[2])
    };
    // Vue de profil : perpendiculaire à la ligne entre les deux joueurs.
    let side = glam::Vec3::Y
        .cross(place(&pair[1].1) - place(&pair[0].1))
        .normalize_or_zero();
    let eye = grip + side * 3.4 + glam::Vec3::new(0.0, 0.1, 0.0);
    let mut engine = se_core::Engine::new(20.0).unwrap();
    register_anim_components(&mut engine.registry).unwrap();
    std::mem::swap(&mut engine.world, mirror);
    let request = se_mcp::ScreenshotRequest {
        width: 1280,
        height: 720,
        center: None,
        view_height: None,
        eye: Some(eye.to_array()),
        look_at: Some([grip.x, grip.y - 0.25, grip.z]),
    };
    let png = render(&mut engine, &request);
    std::mem::swap(&mut engine.world, mirror);
    if let Some(png) = png {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("poignee_de_main_reseau.png"), png).unwrap();
    }
}

fn render(engine: &mut se_core::Engine, request: &se_mcp::ScreenshotRequest) -> Option<Vec<u8>> {
    let mut capturer = client::capture::Capturer::new(assets(), se_render::TextureFilter::Linear);
    match capturer.capture(engine, request) {
        Ok(png) => Some(png),
        Err(e) => {
            println!("capture impossible : {e}");
            None
        }
    }
}
