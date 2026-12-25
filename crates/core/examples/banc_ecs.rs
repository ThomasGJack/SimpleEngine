//! Banc de l'ECS seul (phase 218, étape 2) : ce que coûtent les entités elles-mêmes, sans aucune
//! règle de jeu. Il dit quoi améliorer en premier dans l'ECS, et prouve ensuite qu'on ne perd
//! rien.
//!
//! ```text
//! cargo run --release -p se_core --example banc_ecs
//! cargo run --release -p se_core --example banc_ecs -- --comparer avant.json
//! ```
//!
//! Options : `--objets 100000,1000000`, `--fils 1,2,4,8,16` (nombre de fils des lignes
//! parallèles ; chaque valeur tourne dans son propre programme, car la réserve de fils se fixe
//! une fois), `--passages 9` (mesures par ligne), `--out f.json` (défaut `banc_ecs.json`),
//! `--comparer f.json` (écart de chaque ligne avec une mesure faite sur la même machine).
//!
//! Chaque ligne donne le passage le plus rapide et le passage médian. Le premier varie peu d'un
//! lancement à l'autre : c'est lui qui se compare.

use std::collections::BTreeMap;
use std::path::PathBuf;

use se_core::{EcsBenchLine, ecs_bench};
use serde::{Deserialize, Serialize};

type BoxError = Box<dyn std::error::Error>;

#[derive(Serialize, Deserialize, Default)]
struct Report {
    engine: String,
    os: String,
    cores: usize,
    lines: Vec<EcsBenchLine>,
}

struct Options {
    objects: Vec<usize>,
    threads: Vec<usize>,
    passes: usize,
    out: PathBuf,
    compare: Option<PathBuf>,
    /// Programme lancé par le banc pour un nombre de fils : écrit ses lignes sur la sortie.
    child: bool,
}

fn list(text: &str) -> Result<Vec<usize>, BoxError> {
    text.split(',')
        .map(|n| match n.trim().parse() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(format!("« {n} » : entier positif attendu").into()),
        })
        .collect()
}

fn parse() -> Result<Options, BoxError> {
    let mut o = Options {
        objects: vec![100_000, 1_000_000],
        threads: vec![1, 2, 4, 8, 16],
        passes: 9,
        out: "banc_ecs.json".into(),
        compare: None,
        child: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("{arg} : valeur manquante"))
        };
        match arg.as_str() {
            "--objets" => o.objects = list(&value()?)?,
            "--fils" => o.threads = list(&value()?)?,
            "--passages" => o.passes = value()?.parse::<usize>()?.max(1),
            "--out" => o.out = value()?.into(),
            "--comparer" => o.compare = Some(value()?.into()),
            "--enfant" => o.child = true,
            other => {
                return Err(format!(
                    "option « {other} » inconnue ; options : --objets, --fils, --passages, \
                     --out, --comparer"
                )
                .into());
            }
        }
    }
    Ok(o)
}

fn spawn_child(o: &Options, threads: usize) -> Result<Vec<EcsBenchLine>, BoxError> {
    let objects: Vec<String> = o.objects.iter().map(ToString::to_string).collect();
    let output = std::process::Command::new(std::env::current_exe()?)
        .args(["--enfant", "--fils", &threads.to_string()])
        .args(["--objets", &objects.join(",")])
        .args(["--passages", &o.passes.to_string()])
        .stderr(std::process::Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(format!("mesure à {threads} fils : {}", output.status).into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn main() -> Result<(), BoxError> {
    let o = parse()?;
    if o.child {
        println!(
            "{}",
            serde_json::to_string(&ecs_bench(&o.objects, o.threads[0], o.passes)?)?
        );
        return Ok(());
    }
    let mut report = Report {
        engine: se_core::ENGINE_VERSION.to_owned(),
        os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        cores: std::thread::available_parallelism()?.get(),
        lines: Vec::new(),
    };
    let before: BTreeMap<(String, usize, usize), f64> = match &o.compare {
        Some(path) => serde_json::from_str::<Report>(&std::fs::read_to_string(path)?)?
            .lines
            .into_iter()
            .map(|l| ((l.name, l.objects, l.threads), l.best_ms))
            .collect(),
        None => BTreeMap::new(),
    };
    println!(
        "{:<46} {:>9} {:>4} {:>10} {:>10} {:>8}",
        "ligne", "objets", "fils", "mieux ms", "médian ms", "ns/élém."
    );
    for &threads in &o.threads {
        for l in spawn_child(&o, threads)? {
            let gap = before
                .get(&(l.name.clone(), l.objects, l.threads))
                .map(|b| format!("  {:+.1} %", (l.best_ms / b - 1.0) * 100.0))
                .unwrap_or_default();
            println!(
                "{:<46} {:>9} {:>4} {:>10.3} {:>10.3} {:>8.1}{gap}",
                l.name, l.objects, l.threads, l.best_ms, l.median_ms, l.ns_each
            );
            report.lines.push(l);
        }
    }
    std::fs::write(&o.out, serde_json::to_string_pretty(&report)? + "\n")?;
    println!("rapport : {}", o.out.display());
    Ok(())
}
