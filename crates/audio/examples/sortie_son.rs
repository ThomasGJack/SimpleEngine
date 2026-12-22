//! Essai de la vraie carte son : joue une note et suit la sortie. Débrancher puis rebrancher
//! le casque pendant ce temps : le son doit revenir seul (phase 128).
//!
//! `cargo run -p se_audio --example sortie_son -- 30` (durée en secondes)

use std::time::{Duration, Instant};

use se_audio::{AudioEngine, Bus};

fn main() -> anyhow::Result<()> {
    let secs: u64 = std::env::args()
        .nth(1)
        .map_or(Ok(20), |s| s.parse())
        .map_err(|e| anyhow::anyhow!("durée en secondes attendue : {e}"))?;
    let mut audio = AudioEngine::new()?;
    let note: Vec<f32> = (0..secs * 48_000)
        .map(|i| 0.2 * (i as f32 / 48_000.0 * 330.0 * std::f32::consts::TAU).sin())
        .collect();
    audio.play_pcm(Bus::Effects, &note, 48_000)?;
    let start = Instant::now();
    let mut last = None;
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(50));
        let status = audio.device_status();
        if status != last {
            println!("{:5.1} s : {status:?}", start.elapsed().as_secs_f32());
            last = status;
        }
    }
    println!("crête mixée : {:?}", audio.take_levels().limiter);
    Ok(())
}
