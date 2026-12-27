//! Banc de charge de la physique (phase 117) :
//! `cargo run --release -p se_physics --example banc_physique -- [corps] [actifs] [fils…]`.
//! Avec le mot `sons` n'importe où, les chocs et les frottements sont relevés aussi ; avec
//! `simple`, le solveur maison (phase 174) remplace celui de Rapier.
//!
//! Sans liste de fils : 1, 2, 4… jusqu'au nombre de cœurs. Échoue si l'état final dépend du
//! nombre de fils.

use se_physics::load::{LoadScene, run};
use se_physics::{Physics3dConfig, SolverKind};

fn main() -> anyhow::Result<()> {
    let sounds = std::env::args().any(|a| a == "sons");
    let solver = if std::env::args().any(|a| a == "simple") {
        SolverKind::Simple
    } else {
        SolverKind::Rapier
    };
    let args = std::env::args()
        .skip(1)
        .filter(|a| a != "sons" && a != "simple")
        .map(|a| a.parse::<usize>())
        .collect::<Result<Vec<_>, _>>()?;
    let mut scene = LoadScene {
        sounds,
        ..LoadScene::default()
    };
    if let Some(n) = args.first() {
        scene.bodies = *n;
    }
    if let Some(n) = args.get(1) {
        scene.active = *n;
    }
    let mut threads: Vec<usize> = args.into_iter().skip(2).collect();
    if threads.is_empty() {
        let cores = std::thread::available_parallelism()?.get();
        threads.extend(std::iter::successors(Some(1), |n| Some(n * 2)).take_while(|n| *n < cores));
        threads.push(cores);
    }
    println!("fils  éveillés  médiane     p95     max   lecture  calcul  écriture  empreinte");
    let mut first: Option<String> = None;
    for n in threads {
        let r = run(
            &scene,
            &Physics3dConfig {
                threads: n,
                solver,
                ..Physics3dConfig::default()
            },
        );
        println!(
            "{:4}  {:8}  {:7.2} {:7.2} {:7.2}   {:7.2} {:7.2}   {:7.2}  {}",
            r.threads_used,
            r.active_bodies,
            r.median_ms,
            r.p95_ms,
            r.max_ms,
            r.sync_ms,
            r.step_ms,
            r.write_back_ms,
            r.fingerprint
        );
        let reference = first.get_or_insert_with(|| r.fingerprint.clone());
        anyhow::ensure!(
            *reference == r.fingerprint,
            "état différent avec {n} fils : {} au lieu de {reference}",
            r.fingerprint
        );
    }
    Ok(())
}
