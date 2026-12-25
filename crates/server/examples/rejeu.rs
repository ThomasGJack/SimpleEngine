//! Enregistre des parties, puis les rejoue avec un autre programme et compare l'empreinte de
//! l'état à chaque tick (phase 218). Sert à prouver qu'un changement du cœur ne change rien.
//!
//! ```text
//! cargo run --release -p server --example rejeu -- enregistrer DOSSIER 300 scene1.sescene …
//! cargo run --release -p server --example rejeu -- rejouer DOSSIER 1,2,4,8,16
//! ```
//!
//! Une ville se peuple au démarrage du serveur, pas depuis une scène enregistrée. Pour elle, on
//! écrit l'empreinte de chaque tick avant, puis après, et on compare les deux textes :
//!
//! ```text
//! cargo run --release -p server --example rejeu -- empreintes assets/ville_rp.seserver 400 4
//! ```
//!
//! La première commande se lance avant le changement, la seconde après. Sortie non nulle au
//! premier écart, avec le tick et les composants qui diffèrent.
//!
//! `vitesse CONFIG TICKS FILS` compare la durée du tick quand les systèmes tournent l'un après
//! l'autre, en parallèle, et avec le réglage automatique, puis donne les étapes les plus longues.
//! `octets CONFIG TICKS JOUEURS` écrit ce qui part à chaque tick vers des joueurs automatiques.

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, bail};
use se_core::{ParallelSystems, ReplayOptions, Session, set_worker_threads};
use se_net::ServerConfig;
use server::GameServer;

const SEED: u64 = 7;

fn server() -> anyhow::Result<GameServer> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver"))?;
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    GameServer::new(&config)
}

fn record(dir: &Path, ticks: usize, scenes: &[String]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    for scene in scenes {
        let mut game = server()?;
        let entities = se_core::load_scene(&mut game.engine.world, &game.engine.registry, scene)?;
        game.engine.start_recording(ticks, SEED)?;
        for _ in 0..ticks {
            game.engine.tick();
        }
        let session = game.engine.stop_recording()?;
        if session.ticks.len() != ticks {
            bail!(
                "{scene} : {} ticks enregistrés sur {ticks}",
                session.ticks.len()
            );
        }
        let name = Path::new(scene)
            .file_stem()
            .context("nom de scène vide")?
            .to_string_lossy()
            .into_owned();
        std::fs::write(dir.join(format!("{name}.sesession")), session.to_json()?)?;
        println!("{name} : {entities} entités, {ticks} ticks enregistrés");
    }
    Ok(())
}

/// Dès deux fils, les systèmes tournent en parallèle à coup sûr : le réglage automatique pourrait
/// y renoncer, et la preuve ne prouverait rien.
fn systems_on(threads: usize) -> ParallelSystems {
    if threads == 1 {
        ParallelSystems::Never
    } else {
        ParallelSystems::Always
    }
}

fn replay(dir: &Path, threads: &[usize]) -> anyhow::Result<()> {
    let mut files: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "sesession"))
        .collect();
    files.sort();
    if files.is_empty() {
        bail!("aucune partie enregistrée dans {}", dir.display());
    }
    for file in &files {
        let origin = file.display().to_string();
        let session = Session::from_json(&std::fs::read_to_string(file)?, &origin)?;
        for &n in threads {
            set_worker_threads(n);
            let mut game = server()?;
            game.engine.set_parallel_systems(systems_on(n));
            let report = game
                .engine
                .replay_session(&session, ReplayOptions::default())?;
            if let Some(d) = report.divergence {
                bail!("{origin}, {n} fils : écart {d:?}");
            }
            println!("{origin}, {n} fils : {} ticks identiques", report.ticks);
        }
    }
    Ok(())
}

fn full_server(config: &str) -> anyhow::Result<GameServer> {
    let mut config = ServerConfig::load(config)?;
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    GameServer::new(&config)
}

/// Durée d'un tick d'un serveur complet, sans joueur, selon la façon de lancer les systèmes. Les
/// trois serveurs avancent à tour de rôle, pour subir les mêmes aléas de la machine.
fn speed(config: &str, ticks: usize, threads: usize) -> anyhow::Result<()> {
    set_worker_threads(threads);
    let modes = [
        ParallelSystems::Never,
        ParallelSystems::Always,
        ParallelSystems::Auto,
    ];
    let mut games = Vec::new();
    for mode in modes {
        let mut game = full_server(config)?;
        game.engine.set_parallel_systems(mode);
        games.push((mode, game, Vec::with_capacity(ticks)));
    }
    // Les premiers ticks installent la partie, et le réglage automatique ne choisit qu'ensuite.
    const WARMUP: usize = 120;
    for tick in 0..WARMUP + ticks {
        for (_, game, times) in &mut games {
            let start = Instant::now();
            game.tick();
            if tick >= WARMUP {
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
    for (mode, game, times) in &mut games {
        times.sort_by(f64::total_cmp);
        let at = |share: f64| times[((times.len() - 1) as f64 * share) as usize];
        println!(
            "{:<7} médiane {:.3} ms, 95 % sous {:.3} ms",
            format!("{mode:?}"),
            at(0.5),
            at(0.95)
        );
        if *mode == ParallelSystems::Never {
            let report = game.engine.tick_profile().report();
            println!(
                "  dont {:.3} ms dans les systèmes, ECS autour d'eux compris ({:.3} ms) :",
                report.total.mean_ms, report.ecs_ms
            );
            let mut stages = report.stages;
            stages.sort_by(|a, b| b.mean_ms.total_cmp(&a.mean_ms));
            for stage in stages.iter().filter(|s| s.mean_ms >= 0.02) {
                println!("  {:>7.3} ms  {}", stage.mean_ms, stage.name);
            }
        }
    }
    Ok(())
}

/// Empreinte de l'état à chaque tick d'un serveur complet, sans joueur.
fn fingerprints(config: &str, ticks: usize, threads: usize) -> anyhow::Result<()> {
    set_worker_threads(threads);
    let mut game = full_server(config)?;
    game.engine.set_parallel_systems(systems_on(threads));
    for tick in 0..ticks {
        game.tick();
        let hash = se_core::world_fingerprint(&mut game.engine.world, &game.engine.registry)?;
        println!("{tick} {:016x}", hash.total);
    }
    Ok(())
}

/// Octets préparés à chaque tick pour `bots` joueurs automatiques d'un serveur complet : un
/// changement de l'envoi se compare tick par tick, sans dépendre de la vitesse de la machine.
fn sent(config: &str, ticks: usize, bots: usize) -> anyhow::Result<()> {
    let mut game = full_server(config)?;
    game.net.spawn_bots(&mut game.engine.world, bots);
    for tick in 0..ticks {
        game.tick();
        println!("{tick} {}", game.net.bytes_sent_last_tick());
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode, dir, ticks, scenes @ ..] if mode == "enregistrer" && !scenes.is_empty() => {
            record(Path::new(dir), ticks.parse()?, scenes)
        }
        [mode, dir, threads] if mode == "rejouer" => {
            let threads = threads
                .split(',')
                .map(str::parse)
                .collect::<Result<Vec<usize>, _>>()?;
            replay(Path::new(dir), &threads)
        }
        [mode, config, ticks, threads] if mode == "empreintes" => {
            fingerprints(config, ticks.parse()?, threads.parse()?)
        }
        [mode, config, ticks, threads] if mode == "vitesse" => {
            speed(config, ticks.parse::<usize>()?.max(1), threads.parse()?)
        }
        [mode, config, ticks, bots] if mode == "octets" => {
            sent(config, ticks.parse()?, bots.parse()?)
        }
        _ => bail!(
            "usage : rejeu enregistrer DOSSIER TICKS SCÈNE… | rejeu rejouer DOSSIER 1,4,16 | \
             rejeu empreintes CONFIG TICKS FILS | rejeu vitesse CONFIG TICKS FILS | \
             rejeu octets CONFIG TICKS JOUEURS"
        ),
    }
}
