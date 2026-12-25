//! Images des dix essais de physique (phase 179), aux mêmes instants que les vidéos de
//! `docs/reference-physique/videos`.
//!
//! `cargo run -p client --example essais_physique -- <essai> <dossier> <t1> [t2…]` : une image
//! par instant (s). `… <essai> <dossier> film [images par seconde]` : l'essai entier.
//! La vidéo de référence reste figée 0,8 s au départ : son instant est `t + 0,8 s`.

use std::path::Path;

use anyhow::{Context, Result};
use client::capture::Capturer;
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, folder, times @ ..] = args.as_slice() else {
        anyhow::bail!("usage : essais_physique <essai> <dossier> <instants… | film [i/s]>");
    };
    let trial = se_trials::find(name).map_err(anyhow::Error::msg)?;
    let rate = se_trials::REFERENCE_RATE;
    let ticks: Vec<u32> = if times.first().is_some_and(|t| t == "film") {
        let speed: usize = times.get(1).map_or(Ok(30), |v| v.parse())?;
        (0..=trial.seconds.min(12) * rate)
            .step_by(rate as usize / speed.clamp(1, 60))
            .collect()
    } else {
        times
            .iter()
            .map(|t| Ok((t.parse::<f32>()? * rate as f32).round() as u32))
            .collect::<Result<_>>()?
    };
    let mut engine = se_trials::engine(rate, &Default::default()).map_err(anyhow::Error::msg)?;
    se_trials::spawn(&mut engine.world, trial.id).map_err(anyhow::Error::msg)?;
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut capturer = Capturer::new(assets, TextureFilter::Linear);
    std::fs::create_dir_all(folder)?;
    let view = ScreenshotRequest {
        width: 1920 / 2,
        height: 1080 / 2,
        center: None,
        view_height: None,
        eye: None,
        look_at: None,
    };
    let mut now = 0;
    for (i, tick) in ticks.into_iter().enumerate() {
        while now < tick {
            engine.tick();
            now += 1;
        }
        let png = capturer
            .capture(&mut engine, &view)
            .map_err(anyhow::Error::msg)?;
        let file = Path::new(folder).join(format!("{}_{i:04}.png", trial.id));
        std::fs::write(&file, png).with_context(|| file.display().to_string())?;
    }
    Ok(())
}
