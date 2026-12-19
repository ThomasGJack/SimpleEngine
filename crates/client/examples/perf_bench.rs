//! Banc de performance (phase 63) : mesure une scène et la compare à une référence.
//!
//! ```text
//! cargo run --release -p client --example perf_bench -- [--scene S.sescene] [--ticks N]
//!     [--out REF.seperf] [--check REF.seperf] [--threshold POURCENT]
//! ```
//!
//! Mesure « tick » (logique à pas fixe, scène qui tourne), et si un GPU est disponible
//! « rendu » (rendu hors écran 1280×720 + relecture) et « gpu » (horodatages wgpu).
//! `--out` écrit la référence ; `--check` compare et sort en erreur (code 1) en cas de
//! régression. Utilisé par `scripts/perf-check.sh`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::capture::Capturer;
use client::demo::spin_scene;
use se_core::Engine;
use se_debug::{PerfBaseline, PerfReport};
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;

struct Options {
    scene: PathBuf,
    ticks: u32,
    out: Option<PathBuf>,
    check: Option<PathBuf>,
    threshold: f64,
}

fn parse() -> Result<Options> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut o = Options {
        scene: root.join("assets/scenes/sprites_1000.sescene"),
        ticks: 400,
        out: None,
        check: None,
        threshold: se_debug::perf::DEFAULT_THRESHOLD_PCT,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .with_context(|| format!("{arg} attend une valeur"))
        };
        match arg.as_str() {
            "--scene" => o.scene = value()?.into(),
            "--ticks" => o.ticks = value()?.parse().context("--ticks : entier attendu")?,
            "--out" => o.out = Some(value()?.into()),
            "--check" => o.check = Some(value()?.into()),
            "--threshold" => {
                o.threshold = value()?.parse().context("--threshold : nombre attendu")?;
            }
            other => bail!(
                "option « {other} » inconnue ; options : --scene, --ticks, --out, --check, --threshold"
            ),
        }
    }
    Ok(o)
}

fn main() -> Result<()> {
    let o = parse()?;
    let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
    engine.add_fixed_systems(spin_scene);
    let count = engine
        .load_scene(&o.scene)
        .with_context(|| format!("scène « {} »", o.scene.display()))?;
    let assets = o
        .scene
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut capturer = Capturer::new(assets, TextureFilter::Nearest);
    let request = ScreenshotRequest {
        width: 1280,
        height: 720,
        center: None,
        view_height: None,
        eye: None,
        look_at: None,
    };
    let mut gpu = capturer.capture(&mut engine, &request).is_ok();
    if !gpu {
        println!("pas de GPU : seules les métriques « tick » sont mesurées");
    }
    let mut samples: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for i in 0..o.ticks {
        let start = Instant::now();
        engine.tick();
        samples
            .entry("tick".into())
            .or_default()
            .push(start.elapsed().as_secs_f64() * 1000.0);
        if gpu && i % 4 == 0 {
            let start = Instant::now();
            gpu = capturer.capture(&mut engine, &request).is_ok();
            samples
                .entry("rendu".into())
                .or_default()
                .push(start.elapsed().as_secs_f64() * 1000.0);
            if let Some(ms) = capturer.gpu_frame_ms() {
                samples.entry("gpu".into()).or_default().push(ms);
            }
        }
    }
    let name = o
        .scene
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let current = PerfBaseline::from_samples(&name, &samples);
    println!("{count} entités, {} ticks :", o.ticks);
    for (metric, m) in &current.metrics {
        println!(
            "  {metric:<6} moyenne {:.3} ms, 95 % {:.3} ms, max {:.3} ms ({} mesures)",
            m.mean_ms, m.p95_ms, m.max_ms, m.samples
        );
    }
    if let Some(out) = &o.out {
        current.save(out)?;
        println!("référence écrite : {}", out.display());
    }
    if let Some(check) = &o.check {
        let baseline = PerfBaseline::load(check)?;
        let report = PerfReport::compare(&baseline, &current, o.threshold);
        println!("{}", report.summary());
        if !report.passed {
            bail!("régression de performance détectée");
        }
    }
    Ok(())
}
