//! Régularité des images quand le processeur est occupé, avec ou sans rang des fils (`se_threads`).
//!
//! ```text
//! cargo run --release -p client --example banc_fils -- [--seconds 8] [--load programme|chargement|aucun]
//! ```
//!
//! Une image toutes les 6,9 ms (144 par seconde) : 1 ms de travail sur le fil du jeu, puis 2 ms par
//! cœur partagées entre ses fils. Pendant ce temps, deux fils par cœur calculent sans arrêt :
//! `programme` les met dans un autre programme, `chargement` dans le jeu lui-même, au rang des
//! chargements. `SE_FILS=egaux` coupe le rang des fils.

use std::hint::black_box;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

const IMAGE: Duration = Duration::from_micros(6_944);

/// Calcule une quantité fixe de travail.
fn work(rounds: u64) {
    let mut x = 1.000_1_f64;
    for _ in 0..rounds {
        x = black_box(x * 1.000_000_1 + 1e-9);
    }
}

/// Tours de [`work`] en une milliseconde, sur une machine calme.
fn rounds_per_ms() -> u64 {
    const TRY: u64 = 2_000_000;
    let best = (0..20)
        .map(|_| {
            let started = Instant::now();
            work(TRY);
            started.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::MAX, f64::min);
    (TRY as f64 / best) as u64
}

/// Le programme gourmand se ferme avec le banc, même après une erreur.
struct Greedy(Child);

impl Drop for Greedy {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn burn(stop: &AtomicBool) -> u64 {
    let mut done = 0;
    while !stop.load(Ordering::Relaxed) {
        work(10_000);
        done += 10_000;
    }
    done
}

fn main() -> Result<()> {
    let cores = std::thread::available_parallelism()?.get();
    let (mut seconds, mut load) = (8.0, "programme".to_owned());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--seconds" => seconds = value.parse()?,
            "--load" => load = value,
            // Usage interne : ce programme est la charge, et s'arrête seul au bout de ce temps.
            "--burn" => {
                let stop = AtomicBool::new(false);
                let time = Duration::from_secs_f64(value.parse()?);
                std::thread::scope(|scope| {
                    for _ in 0..cores * 2 {
                        scope.spawn(|| burn(&stop));
                    }
                    std::thread::sleep(time);
                    stop.store(true, Ordering::Relaxed);
                });
                return Ok(());
            }
            other => bail!("option {other} inconnue : --seconds, --load"),
        }
    }
    let ms = rounds_per_ms();
    se_threads::game();
    se_core::start_workers();

    let stop = Arc::new(AtomicBool::new(false));
    let loaded = Arc::new(AtomicU64::new(0));
    let mut greedy = None;
    match load.as_str() {
        "programme" => {
            let time = (seconds + 5.0).to_string();
            let child = Command::new(std::env::current_exe()?)
                .args(["--burn", &time])
                .spawn()?;
            greedy = Some(Greedy(child));
        }
        "chargement" => {
            for _ in 0..cores * 2 {
                let (stop, loaded) = (Arc::clone(&stop), Arc::clone(&loaded));
                std::thread::spawn(move || {
                    se_threads::background();
                    loaded.fetch_add(burn(&stop), Ordering::Relaxed);
                });
            }
        }
        "aucun" => {}
        other => bail!("--load {other} inconnu : programme, chargement, aucun"),
    }
    std::thread::sleep(Duration::from_secs(1));

    let mut times = Vec::new();
    let mut shares = vec![0_u8; cores * 4];
    let begin = Instant::now();
    let mut due = begin;
    while begin.elapsed().as_secs_f64() < seconds {
        let now = Instant::now();
        if now < due {
            std::thread::sleep(due - now);
        }
        // Le temps compte depuis l'heure prévue : un réveil tardif retarde l'image aussi.
        work(ms);
        se_core::par_for_each_mut(&mut shares, 1, |_, _| work(ms / 2));
        times.push(due.elapsed().as_secs_f64() * 1000.0);
        due = (due + IMAGE).max(Instant::now());
    }
    stop.store(true, Ordering::Relaxed);
    drop(greedy);
    std::thread::sleep(Duration::from_millis(100));

    let late = times
        .iter()
        .filter(|t| **t > IMAGE.as_secs_f64() * 1000.0)
        .count();
    times.sort_by(f64::total_cmp);
    println!(
        "{} images, charge « {load} » : médiane {:.2} ms, 99 % {:.2} ms, pire {:.2} ms, en retard {:.1} %",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times[times.len() - 1],
        late as f64 * 100.0 / times.len() as f64
    );
    if load == "chargement" {
        println!(
            "chargements avancés pendant la mesure : {:.1} s de processeur",
            loaded.load(Ordering::Relaxed) as f64 / ms as f64 / 1000.0
        );
    }
    Ok(())
}
