//! Démo phase 67 : des piétons à personnalité apprennent à traverser une rue d'une ville
//! générée, puis une vidéo vue de dessus est rendue (`ffmpeg` requis pour le .mp4).
//!
//! `cargo run --release -p se_brain --example pietons -- <dossier_sortie> [générations]`

mod env;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use env::{Crossing, Street, StreetSim};
use se_brain::{Network, TrainProgress, evaluate_custom, train_custom};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "pietons_out".into()));
    let generations: u32 = args.next().and_then(|g| g.parse().ok()).unwrap_or(300);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let street = Street::from_city(7)?;
    println!(
        "rue z = {:.1}, chaussée {:.1} m, tronçon x {:.0}..{:.0}, passage à x = {:.0}",
        street.center_z,
        street.half_road * 2.0,
        street.x_min,
        street.x_max,
        street.crossing_x
    );
    if std::env::var("PILOTE").is_ok() {
        let spec = env::spec(1);
        let net = Network::random(&spec, 1);
        for g in [0usize, 1, 3] {
            println!("geste imposé {}", env::GESTURES[g]);
            profile_forced(&street, &net, Some(g));
        }
        return Ok(());
    }
    let spec = env::spec(generations);
    let net = Network::random(&spec, 11);
    let make = |map| Crossing::new(map, &street);
    let progress = Mutex::new(TrainProgress::default());
    let start = std::time::Instant::now();
    let trained = train_custom(&spec, &net, &make, &progress, &AtomicBool::new(false))?;
    if let Ok(p) = progress.lock() {
        for c in &p.curve {
            println!(
                "  génération {:>4} : récompense {:>7.2}, réussite {:>3.0} %",
                c.generation,
                c.eval_reward,
                c.success_rate * 100.0
            );
        }
        println!("  état {:?} {}", p.state, p.message);
    }
    let r = evaluate_custom(&spec, &trained, &make, 1_000_000, 200)?;
    println!(
        "entraîné en {:.1} min : {:.0} % arrivent sans accident (200 essais jamais vus)",
        start.elapsed().as_secs_f32() / 60.0,
        r.success_rate * 100.0
    );
    let mut spec_out = spec.clone();
    se_brain::save_brain(&out, "pieton.sebrain", &mut spec_out, &trained)
        .map_err(|e| e.to_string())?;
    let trained = se_brain::load_brain(&out, "pieton.sebrain")
        .map_err(|e| e.to_string())?
        .net;
    profile(&street, &trained);
    render::video(&street, &trained, &out)?;
    Ok(())
}

/// Comportement par profil : part de traversée hors passage, accidents, temps.
fn profile(street: &Street, net: &Network) {
    profile_forced(street, net, None);
}

fn profile_forced(street: &Street, net: &Network, forced: Option<usize>) {
    for (name, prudence, impatience) in [
        ("prudent", 0.95, 0.1),
        ("moyen", 0.5, 0.5),
        ("pressé", 0.25, 0.85),
        ("casse-cou", 0.02, 1.0),
    ] {
        let (mut jay, mut road, mut hits, mut arrived, mut time) = (0u32, 0u32, 0, 0, 0u32);
        for seed in 0..200u64 {
            let mut sim = StreetSim::new(street.clone(), 5_000 + seed);
            sim.forced = forced;
            sim.spawn_pedestrian(prudence, impatience);
            for _ in 0..1200 {
                sim.step(net);
                if sim.peds[0].done {
                    break;
                }
            }
            let p = &sim.peds[0];
            jay += p.jaywalk_ticks;
            road += p.road_ticks;
            hits += u32::from(p.hit);
            arrived += u32::from(p.done && !p.hit);
            time += sim.tick;
        }
        println!(
            "{name:>10} : hors passage {:.0} % du temps sur la chaussée, accidents {hits} / 200, arrivés {arrived} / 200, durée moyenne {:.1} s",
            100.0 * jay as f32 / road.max(1) as f32,
            time as f32 * env::DT / 200.0
        );
    }
}

mod render;
