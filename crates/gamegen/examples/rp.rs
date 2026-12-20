//! Démo phase 47 : une phrase → un mini-jeu RP multijoueur, joué par 3 vrais clients.
//! Alice se fait embaucher comme policière, Bob comme médecin, Chloé reste sur la place.
//! Écrit le projet généré et `rp_genere.png` (vue du monde serveur) dans le dossier donné.
//!
//! `cargo run -p se_gamegen --example rp -- <dossier>`

use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use client::capture::Capturer;
use glam::Vec2;
use se_core::Engine;
use se_gamegen::{create_game, load_project, write_core_script};
use se_mcp::ScreenshotRequest;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_render::TextureFilter;
use serde_json::Value;
use server::{GameServer, ServerSetup};

const DESCRIPTION: &str = "Un petit serveur RP pour 16 joueurs dans un port de pêche, \
avec un policier, un médecin et un pêcheur.";

fn position(c: &NetClient) -> Option<Vec2> {
    Some(c.display_transform(c.player()?)?.translation)
}

fn axis(v: f32) -> i8 {
    if v > 0.3 {
        1
    } else if v < -0.3 {
        -1
    } else {
        0
    }
}

fn main() -> Result<()> {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "rp_demo".into()));
    let dir = out.join("jeu");
    let _ = std::fs::remove_dir_all(&dir);
    let engine_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let (project, written) = create_game(DESCRIPTION, &dir, 7, Some(&engine_assets))?;
    println!("« {DESCRIPTION} »");
    println!(
        "→ {} ({}) : {} lieux, {} PNJ, {} quêtes, {} fichiers",
        project.spec.title,
        project.spec.template.as_str(),
        project.level.zones.len(),
        project.npcs.len(),
        project.quests.len(),
        written.files.len()
    );
    let mut project = load_project(&dir)?;
    project.economy.pay_interval_secs = 1;
    write_core_script(&project, &dir)?;

    let mut config = ServerConfig::load(&written.server_config)?;
    let port = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.port();
    config.port = port;
    let mut server = GameServer::with_setup(
        &config,
        ServerSetup {
            resources: Some(&written.resources),
            ..ServerSetup::default()
        },
    )?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let names = ["Alice", "Bob", "Chloé"];
    let mut clients: Vec<NetClient> = names
        .iter()
        .map(|n| NetClient::connect(ClientOptions::new(addr, *n)))
        .collect::<Result<_, _>>()?;
    let door = |role: &str| {
        project
            .npcs
            .iter()
            .find(|n| n.role == role)
            .map(|n| Vec2::from(n.position))
    };
    let targets = [door("policier"), door("médecin"), None];
    let mut last = Instant::now();
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(14) {
        std::thread::sleep(Duration::from_millis(5));
        server.poll();
        let now = Instant::now();
        for (c, t) in clients.iter_mut().zip(targets) {
            let input = match (c.state() == &ClientState::Connected, position(c), t) {
                (true, Some(p), Some(t)) if (t - p).length() > 0.8 => {
                    let d = t - p;
                    MoveInput::new(axis(d.x), axis(d.y))
                }
                _ => MoveInput::default(),
            };
            c.update(now - last, input);
        }
        last = now;
    }
    let scene = se_core::world_to_scene(&mut server.engine.world, &server.engine.registry)?;
    for e in &scene.entities {
        let name = e
            .components
            .get("Name")
            .and_then(Value::as_str)
            .unwrap_or("");
        if names.contains(&name) {
            println!(
                "{name:6} {}",
                e.components.get("Data").cloned().unwrap_or_default()
            );
        }
    }
    let scene_path = dir.join("assets/scenes/capture.sescene");
    std::fs::write(&scene_path, serde_json::to_string_pretty(&scene)?)?;
    let mut engine = Engine::new(20.0)?;
    se_script::register_script_component(&mut engine.registry)?;
    engine.load_scene(&scene_path)?;
    let mut capturer = Capturer::new(dir.join("assets"), TextureFilter::Nearest);
    let png = capturer
        .capture(
            &mut engine,
            &ScreenshotRequest {
                width: 1280,
                height: 720,
                center: Some([0.0, 0.0]),
                view_height: Some(50.0),
                eye: None,
                look_at: None,
            },
        )
        .map_err(anyhow::Error::msg)
        .context("capture")?;
    std::fs::write(out.join("rp_genere.png"), png)?;
    println!("capture : {}", out.join("rp_genere.png").display());
    Ok(())
}
