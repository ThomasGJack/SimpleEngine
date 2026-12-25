//! Vitesse d'une scène : logique, rendu et carte graphique.
//!
//! Sert à l'exemple `perf_bench` et au tableau de fidélité, avec les mêmes calculs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use se_core::Engine;
use se_debug::PerfBaseline;
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;

use crate::capture::Capturer;
use crate::demo::spin_scene;

/// Joue `ticks` ticks de `scene`, en dessine un sur quatre en 1280×720 et mesure « tick »,
/// « rendu » et « gpu » (les deux derniers seulement avec une carte graphique). Rend aussi le
/// nombre d'entités.
///
/// # Errors
/// Scène introuvable ou invalide.
pub fn bench(scene: &Path, ticks: u32) -> Result<(PerfBaseline, usize)> {
    let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
    engine.add_fixed_systems(spin_scene);
    let count = engine
        .load_scene(scene)
        .with_context(|| format!("scène « {} »", scene.display()))?;
    let assets = scene
        .parent()
        .and_then(Path::parent)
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
    let mut samples: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut add = |metric: &str, ms: f64| samples.entry(metric.into()).or_default().push(ms);
    for i in 0..ticks {
        let start = Instant::now();
        engine.tick();
        add("tick", start.elapsed().as_secs_f64() * 1000.0);
        if gpu && i % 4 == 0 {
            let start = Instant::now();
            gpu = capturer.capture(&mut engine, &request).is_ok();
            add("rendu", start.elapsed().as_secs_f64() * 1000.0);
            if let Some(ms) = capturer.gpu_frame_ms() {
                add("gpu", ms);
            }
        }
    }
    let name = scene
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((PerfBaseline::from_samples(&name, &samples), count))
}
