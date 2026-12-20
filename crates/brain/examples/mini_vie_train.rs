//! Entraîne le cerveau des villageois de la ressource officielle `mini-vie` (phase 69) :
//! besoins → lieu à rejoindre, appris par stratégies d'évolution dans le village simplifié.
//!
//! `cargo run --release -p se_brain --example mini_vie_train`
//! (`OUT_ROOT` : racine des ressources, défaut `assets/resources` ; `GENERATIONS`.)

use glam::Vec2;
use se_brain::bench::{BENCH_PLACES, mini_vie_spec};
use se_brain::living::LivingPlace;
use se_brain::routine::{RoutineOptions, train_routine};
use se_brain::{Network, save_brain};

fn main() -> Result<(), String> {
    let root = std::env::var("OUT_ROOT").unwrap_or_else(|_| "assets/resources".into());
    let generations = std::env::var("GENERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let names: Vec<&str> = BENCH_PLACES.iter().map(|p| p.0).collect();
    let places: Vec<(String, Vec2, LivingPlace)> = BENCH_PLACES
        .iter()
        .map(|(n, p, need)| {
            (
                (*n).to_owned(),
                Vec2::from(*p),
                LivingPlace {
                    satisfies: vec![(*need).to_owned()],
                    ..LivingPlace::default()
                },
            )
        })
        .collect();
    let mut spec = mini_vie_spec(&names);
    spec.name = "villageois".into();
    let start = Network::random(&spec, 1);
    let t = std::time::Instant::now();
    let opts = RoutineOptions {
        generations,
        ..RoutineOptions::default()
    };
    let r = train_routine(&spec, &start, &places, &opts, |p| {
        if p.generation % 5 == 0 {
            println!("génération {} : satisfaction {:.3}", p.generation, p.score);
        }
    })?;
    println!(
        "satisfaction {:.3} → {:.3} en {:.1} s",
        r.start_score,
        r.score,
        t.elapsed().as_secs_f32()
    );
    save_brain(
        std::path::Path::new(&root),
        "mini-vie/data/villageois.sebrain",
        &mut spec,
        &r.net,
    )
    .map_err(|e| e.to_string())?;
    println!("enregistré : {root}/mini-vie/data/villageois.sebrain");
    Ok(())
}
