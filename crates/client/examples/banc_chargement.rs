//! Banc de chargement (phase 101, Élan 4) : la ville de la démo RP, sans fenêtre ni GPU.
//!
//! 1. Construit la ville (`city_generate` par MCP, comme l'IA : ~50 000 entités et le kit de
//!    modèles `.glb`) et des objets statiques (`--props`, défaut 200 000), puis la sauvegarde
//!    en `.sescene`.
//! 2. Mesure le **chargement** : lecture de la scène (séquentielle avec `--threads 1`, puis
//!    sur tous les fils), décodage des modèles de la scène (un par un, puis en parallèle),
//!    décodage de textures (`--textures`, PNG 1024², sans cache, en parallèle, puis depuis
//!    le cache des assets préparés).
//! 3. Écrit un rapport JSON.
//!
//! ```text
//! cargo run --release -p client --example banc_chargement
//! cargo run --release -p client --example banc_chargement -- --props 1000000 --out c.json
//! ```

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{ComponentRegistry, Model3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Options {
    city: f32,
    props: u32,
    textures: u32,
    runs: u32,
    seed: u64,
    out: PathBuf,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        city: 1000.0,
        props: 200_000,
        textures: 16,
        runs: 3,
        seed: 7,
        out: "banc_chargement.json".into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .with_context(|| format!("{arg} : valeur manquante"))
        };
        match arg.as_str() {
            "--city" => o.city = value()?.parse().context("--city : nombre attendu")?,
            "--props" => o.props = value()?.parse().context("--props : entier attendu")?,
            "--textures" => o.textures = value()?.parse().context("--textures : entier attendu")?,
            "--runs" => o.runs = value()?.parse().context("--runs : entier attendu")?,
            "--seed" => o.seed = value()?.parse().context("--seed : entier attendu")?,
            "--out" => o.out = value()?.into(),
            other => bail!(
                "option « {other} » inconnue ; options : --city M, --props N, --textures N, \
                 --runs N, --seed S, --out f.json"
            ),
        }
    }
    Ok(o)
}

fn mcp(engine: &mut Engine, assets: &Path, tool: &str, args: Value) -> Result<String> {
    let mut history = CommandHistory::default();
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let (request, rx) = McpRequest::new("banc_chargement", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut history,
        run: &mut run,
        log: &mut log,
        assets_root: assets,
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    let reply = rx
        .blocking_recv()
        .with_context(|| format!("pas de réponse de {tool}"))?
        .map_err(|e| anyhow::anyhow!("{tool} : {e}"))?;
    Ok(reply
        .into_iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => Some(t),
            _ => None,
        })
        .unwrap_or_default())
}

/// Générateur pseudo-aléatoire déterministe (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn build_city(o: &Options, dir: &Path) -> Result<(PathBuf, ComponentRegistry)> {
    let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
    let text = mcp(
        &mut engine,
        dir,
        "city_generate",
        json!({ "params": { "seed": o.seed, "size": [o.city, o.city], "floors": [2, 6] },
                "confirm": true }),
    )?;
    println!("{}", text.lines().next().unwrap_or(""));
    let mut rng = Rng(o.seed | 1);
    let props: Vec<(Transform3d, Model3d)> = (0..o.props)
        .map(|_| {
            let x = (rng.unit() - 0.5) * (o.city + 1800.0);
            let z = (rng.unit() - 0.5) * (o.city + 1800.0);
            (Transform3d::from_xyz(x, 0.0, z), Model3d::new("@arbre"))
        })
        .collect();
    engine.world.spawn_batch(props);
    let path = dir.join("ville.sescene");
    engine.save_scene(&path)?;
    Ok((path, engine.registry.clone()))
}

fn best_ms(runs: u32, mut f: impl FnMut() -> Result<()>) -> Result<f64> {
    let mut best = f64::MAX;
    for _ in 0..runs.max(1) {
        let t = Instant::now();
        f()?;
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(best)
}

fn load_scene_ms(
    path: &Path,
    registry: &ComponentRegistry,
    runs: u32,
    threads: usize,
) -> Result<(f64, usize)> {
    se_core::set_worker_threads(threads);
    let mut count = 0;
    let ms = best_ms(runs, || {
        let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
        engine.registry = registry.clone();
        count = engine.load_scene(path)?;
        Ok(())
    })?;
    se_core::set_worker_threads(0);
    Ok((ms, count))
}

fn scene_models(path: &Path, registry: &ComponentRegistry, assets: &Path) -> Result<Vec<PathBuf>> {
    let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
    engine.registry = registry.clone();
    engine.load_scene(path)?;
    let mut models = client::view3d::SceneModels::new(assets);
    let missing = models.missing_models(&mut engine.world).unwrap_or_default();
    Ok(missing
        .into_iter()
        .map(|p| {
            if p.starts_with('@') {
                PathBuf::from(p)
            } else {
                assets.join(p)
            }
        })
        .collect())
}

fn make_textures(dir: &Path, n: u32, seed: u64) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut rng = Rng(seed | 3);
    let mut out = Vec::new();
    for i in 0..n {
        let path = dir.join(format!("texture_{i}.png"));
        if !path.exists() {
            // Bruit doux (texture de matériau) : PNG d'environ 1 à 2 Mo.
            let size = 1024u32;
            let mut rgba = Vec::with_capacity((size * size * 4) as usize);
            for y in 0..size {
                for x in 0..size {
                    let n = (rng.next() & 15) as u8;
                    rgba.extend_from_slice(&[
                        (x / 4) as u8 ^ n,
                        (y / 4) as u8 ^ n,
                        ((x + y) / 8) as u8,
                        255,
                    ]);
                }
            }
            let image = se_render::ImageData::from_rgba(size, size, rgba)?;
            std::fs::write(&path, image.to_png()?)?;
        }
        out.push(path);
    }
    Ok(out)
}

fn decode_textures(paths: &[PathBuf], parallel: bool) -> Result<()> {
    let decode = |path: &PathBuf| se_render::ImageData::from_png_file(path).map(|_| ());
    if parallel {
        for r in se_core::par_map(paths, 1, |_, p| decode(p)) {
            r?;
        }
    } else {
        for p in paths {
            decode(p)?;
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let o = parse()?;
    let dir = std::env::temp_dir().join("simpleengine_banc_chargement");
    std::fs::create_dir_all(&dir)?;
    let t = Instant::now();
    let (scene, registry) = build_city(&o, &dir)?;
    let scene_bytes = std::fs::metadata(&scene)?.len();
    println!(
        "ville construite et sauvegardée en {:.1} s ({:.1} Mo)",
        t.elapsed().as_secs_f64(),
        scene_bytes as f64 / 1e6
    );

    let threads = se_core::worker_threads();
    let (scene_seq, entities) = load_scene_ms(&scene, &registry, o.runs, 1)?;
    let (scene_par, _) = load_scene_ms(&scene, &registry, o.runs, 0)?;
    println!(
        "scène : {entities} entités ; 1 fil {scene_seq:.0} ms, {threads} fils {scene_par:.0} ms"
    );

    let models = scene_models(&scene, &registry, &dir)?;
    let models_seq = best_ms(o.runs, || {
        for p in &models {
            client::view3d::load_model_data(p)?;
        }
        Ok(())
    })?;
    let models_par = best_ms(o.runs, || {
        for r in client::view3d::decode_models_parallel(&models) {
            r?;
        }
        Ok(())
    })?;
    println!(
        "modèles : {} ; un par un {models_seq:.0} ms, en parallèle {models_par:.0} ms",
        models.len()
    );

    let textures = make_textures(&dir.join("textures"), o.textures, o.seed)?;
    se_render::set_prepared_cache_dir(None);
    let tex_seq = best_ms(o.runs, || decode_textures(&textures, false))?;
    let tex_par = best_ms(o.runs, || decode_textures(&textures, true))?;
    let cache = dir.join("prepared");
    let _ = std::fs::remove_dir_all(&cache);
    se_render::set_prepared_cache_dir(Some(cache.clone()));
    let t = Instant::now();
    decode_textures(&textures, true)?;
    let tex_fill = t.elapsed().as_secs_f64() * 1000.0;
    let tex_cached = best_ms(o.runs, || decode_textures(&textures, true))?;
    se_render::set_prepared_cache_dir(None);
    let cache_stats = se_render::prepared_cache_stats(&cache);
    println!(
        "textures : {} PNG 1024² ; une par une {tex_seq:.0} ms, en parallèle {tex_par:.0} ms, \
         remplissage du cache {tex_fill:.0} ms, depuis le cache {tex_cached:.0} ms",
        textures.len()
    );

    let before = scene_seq + models_seq + tex_seq;
    let after = scene_par + models_par + tex_cached;
    println!(
        "chargement complet : séquentiel sans cache {before:.0} ms -> parallèle + cache \
         {after:.0} ms (x{:.2})",
        before / after.max(1e-9)
    );
    let report = json!({
        "version": 1,
        "bench": "banc_chargement",
        "threads": threads,
        "entities": entities,
        "scene_bytes": scene_bytes,
        "scene_ms": { "one_thread": scene_seq, "parallel": scene_par },
        "models": { "count": models.len(), "sequential_ms": models_seq, "parallel_ms": models_par },
        "textures": {
            "count": textures.len(), "sequential_ms": tex_seq, "parallel_ms": tex_par,
            "cache_fill_ms": tex_fill, "cached_ms": tex_cached, "cache": cache_stats,
        },
        "total_ms": { "sequential_no_cache": before, "parallel_cached": after },
    });
    std::fs::write(&o.out, serde_json::to_string_pretty(&report)?)
        .with_context(|| format!("écriture de {} impossible", o.out.display()))?;
    println!("rapport : {}", o.out.display());
    Ok(())
}
