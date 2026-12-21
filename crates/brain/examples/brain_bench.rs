//! Banc d'essai des mini vies sur cette machine (phase 69).
//!
//! `cargo run --release -p se_brain --example brain_bench` (`NPCS`, `THREADS`, `BATCH` facultatifs ;
//! mesure aussi les modèles `assets/talk/base.setalk` et `assets/talk/micro.setalk`).

use se_brain::bench::{BenchOptions, run_bench};

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn main() -> Result<(), String> {
    let r = run_bench(&BenchOptions {
        npcs: env("NPCS", 200),
        threads: env("THREADS", 1),
        batch: env("BATCH", 32),
        root: "assets".into(),
        petit_model: "talk/base.setalk".into(),
        micro_model: "talk/micro.setalk".into(),
        ..BenchOptions::default()
    })?;
    println!(
        "machine : {} cœurs, {}{}",
        r.machine.cores,
        r.machine
            .memory_mb
            .map_or_else(|| "mémoire inconnue".to_owned(), |mb| format!("{mb} Mo")),
        if r.weak { " (faible)" } else { "" }
    );
    println!(
        "{} mini vies ({} paramètres) : {:.3} ms par tick, pire {:.3} ms, {} au plus",
        r.npcs, r.brain_params, r.tick_ms, r.worst_tick_ms, r.max_npcs
    );
    for a in &r.advice {
        println!("- {a}");
    }
    println!(
        "dialogues : petit {}, micro {} → {}",
        words(r.petit_words_per_s),
        words(r.micro_words_per_s),
        r.tier.as_str()
    );
    Ok(())
}

/// Débit lisible (« 2220 mots/s », ou « absent » si le modèle n'a pas été mesuré).
fn words(rate: Option<f32>) -> String {
    rate.map_or_else(|| "absent".to_owned(), |w| format!("{w:.0} mots/s"))
}
