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

use std::path::Path;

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
            game.engine.set_parallel_systems(if n == 1 {
                ParallelSystems::Never
            } else {
                ParallelSystems::Always
            });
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

/// Empreinte de l'état à chaque tick d'un serveur complet, sans joueur.
fn fingerprints(config: &str, ticks: usize, threads: usize) -> anyhow::Result<()> {
    set_worker_threads(threads);
    let mut config = ServerConfig::load(config)?;
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config)?;
    for tick in 0..ticks {
        game.tick();
        let hash = se_core::world_fingerprint(&mut game.engine.world, &game.engine.registry)?;
        println!("{tick} {:016x}", hash.total);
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
        _ => bail!(
            "usage : rejeu enregistrer DOSSIER TICKS SCÈNE… | rejeu rejouer DOSSIER 1,4,16 | \
             rejeu empreintes CONFIG TICKS FILS"
        ),
    }
}
