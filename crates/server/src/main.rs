//! Serveur de jeu SimpleEngine (phase 8) : headless, autoritaire, 20 Hz.
//!
//! ```text
//! cargo run -p server -- --headless [options]
//!
//!   --config F.seserver   configuration (défaut : assets/server.seserver s'il existe)
//!   --port N              port UDP (remplace la configuration)
//!   --bind IP             adresse d'écoute (défaut 0.0.0.0)
//!   --scene F.sescene     scène chargée au démarrage (remplace la configuration)
//!   --tick-rate HZ        fréquence logique
//!   --ticks N             s'arrête après N ticks
//!   --seconds N           s'arrête après N secondes
//!   --headless            accepté pour la cohérence ; le serveur n'a jamais de fenêtre
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use se_core::{ENGINE_NAME, ENGINE_VERSION, Engine};
use se_net::{
    NetServer, PROTOCOL_VERSION, Replicated, ReplicationRegistry, ServerConfig, ServerEvent,
};

const OPTIONS_LIST: &str =
    "--config, --port, --bind, --scene, --tick-rate, --ticks, --seconds, --headless";

struct Options {
    config: ServerConfig,
    ticks: Option<u64>,
    seconds: Option<f64>,
}

fn parse_value<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T> {
    let value = value.with_context(|| format!("{flag} attend une valeur"))?;
    value
        .parse()
        .map_err(|_| anyhow::anyhow!("{flag} : « {value} » n'est pas une valeur valide"))
}

fn default_config_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/server.seserver")
}

impl Options {
    fn parse() -> Result<Self> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let config_path = args
            .iter()
            .position(|a| a == "--config")
            .map(|i| {
                args.get(i + 1)
                    .cloned()
                    .context("--config attend un fichier .seserver")
            })
            .transpose()?
            .map(PathBuf::from);
        let mut config = match config_path {
            Some(path) => ServerConfig::load(&path)?,
            None if default_config_path().is_file() => ServerConfig::load(default_config_path())?,
            None => ServerConfig::default(),
        };
        let mut options = Self {
            config: ServerConfig::default(),
            ticks: None,
            seconds: None,
        };
        let mut it = args.into_iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--config" => {
                    it.next();
                }
                "--port" => config.port = parse_value("--port", it.next())?,
                "--bind" => config.bind = parse_value("--bind", it.next())?,
                "--scene" => {
                    config.scene = Some(it.next().context("--scene attend un fichier")?.into());
                }
                "--tick-rate" => config.tick_rate = parse_value("--tick-rate", it.next())?,
                "--ticks" => options.ticks = Some(parse_value("--ticks", it.next())?),
                "--seconds" => options.seconds = Some(parse_value("--seconds", it.next())?),
                "--headless" => {}
                other => {
                    bail!("option inconnue « {other} » ; options disponibles : {OPTIONS_LIST}")
                }
            }
        }
        options.config = config;
        Ok(options)
    }
}

fn main() -> Result<()> {
    let options = Options::parse()?;
    let config = &options.config;
    let mut engine = Engine::new(config.tick_rate)?;
    // Physique calculée côté serveur (phase 15) ; enregistre aussi ses composants de scène.
    se_physics::install_physics(&mut engine, se_physics::PhysicsConfig::default())?;
    if let Some(scene) = &config.scene {
        let count = engine.load_scene(scene)?;
        // Toutes les entités de la scène sont répliquées vers les clients.
        let entities = se_core::scene_entities(&mut engine.world, &engine.registry);
        for entity in entities {
            engine.world.entity_mut(entity).insert(Replicated);
        }
        println!("scène « {} » : {count} entités répliquées", scene.display());
    }
    let mut net = NetServer::bind(config, ReplicationRegistry::base())?;
    let addr = net
        .local_addr()
        .context("adresse locale du serveur inconnue")?;
    println!(
        "{ENGINE_NAME} {ENGINE_VERSION} — serveur « {} » sur UDP {addr}, protocole {PROTOCOL_VERSION}, {} Hz, {} places",
        config.name, config.tick_rate, config.slots
    );
    let step = engine.step();
    let started = Instant::now();
    let mut last = Instant::now();
    let mut next_tick = Instant::now();
    let mut report = Instant::now();
    let mut tick_time = Duration::ZERO;
    let mut tick_samples = 0u32;
    loop {
        let now = Instant::now();
        let dt = now - last;
        last = now;
        net.receive(dt, &mut engine.world);
        if now >= next_tick {
            let begin = Instant::now();
            net.apply_inputs(&mut engine.world, step.as_secs_f32());
            engine.tick();
            net.send(&mut engine.world, &engine.registry);
            tick_time += begin.elapsed();
            tick_samples += 1;
            next_tick += step;
            if now > next_tick + step * 5 {
                next_tick = now + step; // serveur gelé (débogueur…) : pas de rattrapage massif
            }
        }
        for event in net.drain_events() {
            match event {
                ServerEvent::PlayerJoined {
                    client_id,
                    name,
                    net_id,
                    resumed,
                } => println!(
                    "+ {name} (client {client_id}, entité {net_id}){}",
                    if resumed { ", session reprise" } else { "" }
                ),
                ServerEvent::Rejected { client_id, reason } => {
                    println!("refus du client {client_id} : {}", reason.message());
                }
                ServerEvent::Disconnected {
                    client_id,
                    name,
                    reason,
                } => println!(
                    "- {} (client {client_id}) : {reason}",
                    name.as_deref().unwrap_or("connexion sans handshake")
                ),
            }
        }
        if report.elapsed() >= Duration::from_secs(10) {
            println!(
                "tick {} — {} joueurs, tick moyen {:.2} ms, {} o d'instantanés au dernier tick",
                engine.tick_count(),
                net.player_count(),
                tick_time.as_secs_f64() * 1000.0 / f64::from(tick_samples.max(1)),
                net.bytes_sent_last_tick()
            );
            report = Instant::now();
            tick_time = Duration::ZERO;
            tick_samples = 0;
        }
        if options.ticks.is_some_and(|max| engine.tick_count() >= max)
            || options
                .seconds
                .is_some_and(|max| started.elapsed().as_secs_f64() >= max)
        {
            break;
        }
        // Le réseau est relevé ~1000 fois par seconde ; la logique reste à pas fixe.
        let until_tick = next_tick.saturating_duration_since(Instant::now());
        std::thread::sleep(until_tick.min(Duration::from_millis(1)));
    }
    net.shutdown();
    println!("arrêt du serveur après {} ticks", engine.tick_count());
    Ok(())
}
