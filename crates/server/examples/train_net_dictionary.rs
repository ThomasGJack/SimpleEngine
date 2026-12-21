//! Phase 100 : entraîne le **dictionnaire zstd** des messages fiables sur le vrai trafic du
//! serveur, puis l'écrit dans `crates/net/data/reliable.zdict`.
//!
//! Trois scènes tournent quelques secondes avec des bots et de vrais clients UDP : l'arène
//! 2D (sprites, combat), le village 3D (avatars animés) et une ville générée dont le mobilier
//! est répliqué. Les messages envoyés aux clients (apparitions, mises à jour, correctifs,
//! disparitions) sont capturés sans doublon (`NetServer::start_capture`), un sur cinq est
//! gardé pour l'évaluation, le reste entraîne le dictionnaire (`zstd::dict::from_samples`).
//! Le rapport compare la taille des lots de 10 messages sans dictionnaire, avec l'ancien
//! dictionnaire écrit à la main (phase 35) et avec le nouveau.
//!
//! `cargo run --release -p server --example train_net_dictionary [-- --dry-run]`
//!
//! Changer le dictionnaire impose d'incrémenter `PROTOCOL_VERSION` (serveur et client
//! doivent avoir le même).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::Vec2;
use se_net::compress::LEGACY_DICTIONARY;
use se_net::{ClientOptions, MoveInput, NetClient, PacketCodec, Replicated, ServerConfig};
use se_populate::{City, CityParams, default_kit, register_populate_components};
use serde_json::{Map, Value, json};
use server::GameServer;

/// Taille du dictionnaire (octets) : au-delà, le gain sur des lots de quelques messages
/// plafonne et le client garde plus de mémoire par connexion.
const DICTIONARY_SIZE: usize = 16 * 1024;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn tool(game: &mut GameServer, name: &str, a: Value) -> Result<Value> {
    let args: Map<String, Value> = a.as_object().cloned().unwrap_or_default();
    let (content, _) = server::mcp::call(game, name, &args).map_err(anyhow::Error::msg)?;
    match content.first() {
        Some(se_mcp::ToolContent::Json(v)) => Ok(v.clone()),
        _ => bail!("outil {name} : JSON attendu"),
    }
}

/// Fait tourner le serveur `seconds` s avec `bots` bots et 3 clients qui marchent ;
/// `setup` prépare le monde avant l'arrivée des clients. Rend les messages capturés.
fn capture(
    label: &str,
    mut config: ServerConfig,
    bots: usize,
    seconds: f64,
    setup: impl FnOnce(&mut GameServer) -> Result<()>,
) -> Result<Vec<Vec<u8>>> {
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config)?;
    setup(&mut game)?;
    game.net.start_capture();
    let udp = game.net.local_addr().context("adresse UDP")?;
    let mut players: Vec<NetClient> = ["Ana", "Ben", "Cyd"]
        .iter()
        .map(|n| NetClient::connect(ClientOptions::new(udp, *n)))
        .collect::<Result<_, _>>()?;
    tool(&mut game, "spawn_bots", json!({ "n": bots }))?;
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    let mut last = Instant::now();
    let mut t = 0.0f32;
    let mut shots = 0u32;
    while Instant::now() < end {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        t += dt.as_secs_f32();
        for (i, p) in players.iter_mut().enumerate() {
            let phase = t * 0.4 + i as f32;
            p.update(
                dt,
                MoveInput::new(phase.cos().signum() as i8, phase.sin().signum() as i8),
            );
        }
        // Un peu de combat (santé modifiée → correctifs) quand l'arène le permet.
        if t > shots as f32 * 0.5 + 2.0 {
            shots += 1;
            if let (Some(a), Some(b)) = (players[0].player(), players[1].player()) {
                let target = players[0].display_pose(b).map(|p| p.transform.translation);
                let _ = target.map(|aim| {
                    tool(
                        &mut game,
                        "combat_fire",
                        json!({ "shooter": a, "aim": [aim.x, aim.y] }),
                    )
                });
            }
        }
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    let messages = game.net.take_capture();
    println!("{label} : {} messages distincts capturés", messages.len());
    Ok(messages)
}

fn city_setup(game: &mut GameServer) -> Result<()> {
    let kit = default_kit();
    let city = City::generate(
        &CityParams {
            seed: 100,
            size: [300.0, 300.0],
            ..CityParams::default()
        },
        &kit,
    )?;
    register_populate_components(&mut game.engine.registry)?;
    for components in city.entities(&kit)? {
        let kind = components
            .get("CityPiece")
            .and_then(|p| p.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let mut entity = game.engine.world.spawn_empty();
        for (name, value) in components {
            if game.engine.registry.contains(&name) {
                game.engine.registry.insert(&mut entity, &name, value)?;
            }
        }
        if matches!(kind.as_str(), "lamp" | "tree" | "bench" | "fountain") {
            entity.insert(Replicated);
        }
    }
    Ok(())
}

/// Taille moyenne d'un lot de `batch` messages compressé avec `codec`.
fn batched_size(codec: &mut PacketCodec, messages: &[Vec<u8>], batch: usize) -> (usize, usize) {
    let (mut raw, mut wire) = (0, 0);
    for chunk in messages.chunks(batch) {
        let (packed, r) = codec.pack_reliable(chunk);
        raw += r;
        wire += packed.len();
    }
    (raw, wire)
}

fn main() -> Result<()> {
    let dry_run = std::env::args().any(|a| a == "--dry-run");
    let mut all = Vec::new();
    let mut arena = ServerConfig::load(assets().join("server.seserver"))?;
    arena.bot_area = Vec2::splat(60.0); // les clients voient toute la foule
    all.extend(capture("arène 2D", arena, 400, 8.0, |_| Ok(()))?);
    all.extend(capture(
        "village 3D",
        ServerConfig::load(assets().join("server3d.seserver"))?,
        300,
        8.0,
        |_| Ok(()),
    )?);
    let mut city = ServerConfig::load(assets().join("server3d.seserver"))?;
    city.scene = None;
    city.spawn = Vec2::ZERO;
    city.bot_area = Vec2::splat(120.0);
    all.extend(capture("ville", city, 300, 8.0, city_setup)?);
    all.sort();
    all.dedup();
    let kinds = |prefix: &str| {
        all.iter()
            .filter(|m| m.starts_with(prefix.as_bytes()))
            .count()
    };
    println!(
        "total : {} messages ({} apparitions, {} mises à jour, {} correctifs, {} disparitions)",
        all.len(),
        kinds("{\"spawn\""),
        kinds("{\"update\""),
        kinds("{\"patch\""),
        kinds("{\"despawn\"")
    );
    // Ordre mélangé de façon déterministe, puis 1 message sur 5 pour l'évaluation.
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|i| (*i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let (mut train, mut test) = (Vec::new(), Vec::new());
    for (n, i) in order.into_iter().enumerate() {
        if n % 5 == 0 {
            test.push(all[i].clone());
        } else {
            train.push(all[i].clone());
        }
    }
    let dictionary = zstd::dict::from_samples(&train, DICTIONARY_SIZE)
        .context("entraînement du dictionnaire zstd")?;
    let trained: &'static [u8] = Box::leak(dictionary.clone().into_boxed_slice());
    let empty: &'static [u8] = &[];
    for (label, dict) in [
        ("sans dictionnaire", empty),
        ("phase 35 (écrit à la main)", LEGACY_DICTIONARY),
        ("phase 100 (entraîné)", trained),
    ] {
        let mut codec = PacketCodec::with_dictionary(dict);
        for batch in [1, 10] {
            let (raw, wire) = batched_size(&mut codec, &test, batch);
            println!(
                "{label:<28} lots de {batch:>2} : {raw} o → {wire} o (÷ {:.2})",
                raw as f64 / wire.max(1) as f64
            );
        }
    }
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../net/data/reliable.zdict");
    if dry_run {
        println!(
            "--dry-run : dictionnaire de {} o non écrit",
            dictionary.len()
        );
    } else {
        std::fs::write(&out, &dictionary)?;
        println!(
            "dictionnaire de {} o écrit dans {}",
            dictionary.len(),
            out.display()
        );
    }
    Ok(())
}
