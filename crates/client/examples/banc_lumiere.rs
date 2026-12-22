//! Temps de chaque passe sur les scènes d'essai de la lumière (`assets/scenes/lumiere/`), en
//! images de jeu qui s'enchaînent, caméra en mouvement lent.
//!
//! ```text
//! cargo run --release -p client --example banc_lumiere -- [--quality ultra,medium]
//!     [--scene rue_mouillee_nuit] [--size 1920x1080] [--frames 120]
//! ```
//!
//! Écrit un tableau par scène et préréglage : temps moyen de l'image, puis de chaque passe.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::view3d::{self, SceneModels};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{Camera3d, RenderInfo, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContext, handle_request};
use se_render::OffscreenRenderer;
use serde_json::{Value, json};

/// Images avant la mesure : éclairage indirect installé, shaders prêts.
const WARMUP: u32 = 90;

struct Options {
    qualities: Vec<String>,
    scene: Option<String>,
    size: (u32, u32),
    frames: u32,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        qualities: vec!["ultra".to_owned()],
        scene: None,
        size: (1920, 1080),
        frames: 120,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--quality" => o.qualities = value.split(',').map(str::to_owned).collect(),
            "--scene" => o.scene = Some(value),
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1920x1080)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--frames" => {
                o.frames = value
                    .parse::<u32>()
                    .context("--frames : entier attendu")?
                    .max(1);
            }
            other => {
                bail!(
                    "option « {other} » inconnue ; options : --quality, --scene, --size, --frames"
                )
            }
        }
    }
    Ok(o)
}

fn call(engine: &mut Engine, assets: &std::path::Path, tool: &str, args: Value) -> Result<()> {
    let (request, rx) = McpRequest::new("banc_lumiere", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut CommandHistory::default(),
        run: &mut RunState::default(),
        log: &mut McpLog::default(),
        assets_root: assets,
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    rx.blocking_recv()
        .context("pas de réponse")?
        .map_err(|e| anyhow::anyhow!("{tool} : {e}"))?;
    Ok(())
}

/// Avance la caméra de quelques millimètres : l'image change, comme dans un jeu.
fn nudge(engine: &mut Engine, frame: u32) {
    let side = if frame.is_multiple_of(2) {
        0.004
    } else {
        -0.004
    };
    let mut cameras = engine
        .world
        .query_filtered::<&mut Transform3d, bevy_ecs::prelude::With<Camera3d>>();
    for mut camera in cameras.iter_mut(&mut engine.world) {
        camera.translation.x += side;
    }
}

fn main() -> Result<()> {
    let o = parse()?;
    let assets = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"));
    let mut scenes: Vec<String> = std::fs::read_dir(assets.join("scenes/lumiere"))?
        .filter_map(|e| e.ok()?.path().file_stem()?.to_str().map(str::to_owned))
        .filter(|name| o.scene.as_ref().is_none_or(|s| s == name))
        .collect();
    scenes.sort();
    if scenes.is_empty() {
        bail!("aucune scène de ce nom dans assets/scenes/lumiere");
    }
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, {} images",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.frames
    );
    for scene in &scenes {
        for quality in &o.qualities {
            let mut engine = Engine::new(20.0)?;
            let mut models = SceneModels::new(assets.clone());
            call(
                &mut engine,
                &assets,
                "load_scene",
                json!({"path": format!("scenes/lumiere/{scene}.sescene"), "confirm": true}),
            )?;
            call(
                &mut engine,
                &assets,
                "set_render_quality",
                json!({ "quality": quality }),
            )?;
            let mut passes: Vec<(String, f64)> = Vec::new();
            let mut gpu = 0.0;
            let mut total = 0.0;
            for frame in 0..WARMUP + o.frames {
                nudge(&mut engine, frame);
                let begin = Instant::now();
                view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
                renderer.gpu().wait_idle()?;
                if frame < WARMUP {
                    continue;
                }
                total += begin.elapsed().as_secs_f64() * 1000.0;
                let Some(info) = engine.world.get_resource::<RenderInfo>() else {
                    continue;
                };
                gpu += info.profile["gpu_ms"].as_f64().unwrap_or(0.0);
                for pass in info.profile["passes"].as_array().into_iter().flatten() {
                    let name = pass["name"].as_str().unwrap_or("?");
                    let ms = pass["ms"].as_f64().unwrap_or(0.0);
                    match passes.iter_mut().find(|(n, _)| n == name) {
                        Some(known) => known.1 += ms,
                        None => passes.push((name.to_owned(), ms)),
                    }
                }
            }
            let n = f64::from(o.frames);
            println!(
                "\n{scene}, {quality} : image {:.2} ms, GPU {:.2} ms",
                total / n,
                gpu / n
            );
            passes.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (name, ms) in passes {
                println!("  {:7.3} ms  {name}", ms / n);
            }
        }
    }
    Ok(())
}
