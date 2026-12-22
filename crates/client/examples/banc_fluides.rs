//! Ville de 1 km inondée par un barrage rompu (phase 161) : temps d'un tick et d'une image
//! pendant la crue, caméra dans une rue.
//!
//! ```text
//! cargo run --release -p client --example banc_fluides -- [--quality medium,ultra]
//!     [--size 1920x1080] [--png dossier]
//! ```

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::view3d::{self, SceneModels};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::RenderInfo;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::OffscreenRenderer;
use serde_json::{Value, json};

/// Pâtés de maisons de 38 m, rues de 12 m.
const BLOCK: f32 = 50.0;
const HOUSE: f32 = 38.0;
const DAM: f32 = -30.0;
/// Images avant la mesure : shaders et éclairage indirect prêts.
const WARMUP: u32 = 60;
/// Images par tick, comme à 60 images par seconde.
const FRAMES: u32 = 3;

struct Options {
    qualities: Vec<String>,
    size: (u32, u32),
    png: Option<PathBuf>,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        qualities: vec!["medium".to_owned()],
        size: (1920, 1080),
        png: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--quality" => o.qualities = value.split(',').map(str::to_owned).collect(),
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1920x1080)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--png" => o.png = Some(value.into()),
            other => bail!("option « {other} » inconnue ; options : --quality, --size, --png"),
        }
    }
    Ok(o)
}

fn call(engine: &mut Engine, tool: &str, args: Value) -> Result<Value> {
    let (request, rx) = McpRequest::new("banc_fluides", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut CommandHistory::default(),
        run: &mut RunState::default(),
        log: &mut McpLog::default(),
        assets_root: &std::env::temp_dir(),
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    let content = rx
        .blocking_recv()
        .context("pas de réponse")?
        .map_err(|e| anyhow::anyhow!("{tool} : {e}"))?;
    Ok(match content.into_iter().next() {
        Some(ToolContent::Json(v)) => v,
        Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
        _ => Value::Null,
    })
}

fn block(engine: &mut Engine, at: [f32; 3], size: [f32; 3], color: [f32; 3]) -> Result<Value> {
    let made = call(
        engine,
        "create_entity",
        json!({ "components": {
            "Transform3d": { "translation": at, "scale": size },
            "Model3d": { "model": "@cube" },
            "Material3d": { "base_color": [color[0], color[1], color[2], 1.0] },
            "RigidBody3d": { "kind": "fixed" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        } }),
    )?;
    Ok(made["id"].clone())
}

/// Ville à sec derrière son barrage ; renvoie le barrage.
fn town(engine: &mut Engine) -> Result<Value> {
    call(
        engine,
        "create_entity",
        json!({ "components": { "Environment": { "time_of_day": 10.0 } } }),
    )?;
    let ground = [370.0, -0.5, 0.0];
    block(engine, ground, [1040.0, 1.0, 1040.0], [0.3, 0.3, 0.32])?;
    for x in 0..17 {
        for z in -9..=9 {
            let at = [30.0 + x as f32 * BLOCK, 6.0, (z as f32 + 0.5) * BLOCK];
            block(engine, at, [HOUSE, 12.0, HOUSE], [0.6, 0.45, 0.35])?;
        }
    }
    let dam = block(
        engine,
        [DAM, 5.0, 0.0],
        [2.0, 10.0, 1040.0],
        [0.5, 0.5, 0.5],
    )?;
    call(
        engine,
        "liquid_flow",
        json!({ "position": [370, 0, 0], "size": [1000, 1000], "cell": 2, "ground": "concrete",
                "pools": [{ "level": 8, "min": [-130, -500], "max": [DAM, 500] }] }),
    )?;
    Ok(dam)
}

fn main() -> Result<()> {
    let o = parse()?;
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1
    );
    for quality in &o.qualities {
        let mut engine = Engine::new(20.0)?;
        se_physics::register_physics_components(&mut engine.registry)?;
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_liquid::install_liquids(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        let mut models = SceneModels::new(std::env::temp_dir());
        let dam = town(&mut engine)?;
        call(
            &mut engine,
            "set_render_quality",
            json!({ "quality": quality }),
        )?;
        call(
            &mut engine,
            "create_entity",
            json!({ "components": {
                "Camera3d": {},
                "Transform3d": { "translation": [150.0, 7.0, 0.0], "rotation": [-8.0, 90.0, 0.0] }
            } }),
        )?;
        engine.tick();
        for _ in 0..WARMUP {
            view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
        }
        call(
            &mut engine,
            "delete_entity",
            json!({ "id": dam, "confirm": true }),
        )?;
        println!("\n{quality}");
        for stage in 1..=8 {
            let (mut ticks, mut worst_tick) = (0.0_f64, 0.0_f64);
            let (mut frames, mut worst_frame, mut gpu) = (0.0_f64, 0.0_f64, 0.0);
            let count = 60;
            for _ in 0..count {
                let begin = Instant::now();
                engine.tick();
                let ms = begin.elapsed().as_secs_f64() * 1e3;
                (ticks, worst_tick) = (ticks + ms, worst_tick.max(ms));
                for _ in 0..FRAMES {
                    let begin = Instant::now();
                    view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
                    renderer.gpu().wait_idle()?;
                    let ms = begin.elapsed().as_secs_f64() * 1e3;
                    (frames, worst_frame) = (frames + ms, worst_frame.max(ms));
                    gpu += engine
                        .world
                        .get_resource::<RenderInfo>()
                        .and_then(|i| i.profile["gpu_ms"].as_f64())
                        .unwrap_or(0.0);
                }
            }
            let n = f64::from(count);
            let shown = n * f64::from(FRAMES);
            println!(
                "  {:3} s de crue : tick {:.2} ms (pire {:.2}), image {:.2} ms (pire {:.2}), GPU {:.2} ms",
                stage * 3,
                ticks / n,
                worst_tick,
                frames / shown,
                worst_frame,
                gpu / shown
            );
            if let Some(dir) = &o.png {
                std::fs::create_dir_all(dir)?;
                let image = view3d::render_offscreen(
                    &mut renderer,
                    o.size,
                    &mut engine,
                    &mut models,
                    (None, None),
                )?;
                let path = dir.join(format!("crue_{quality}_{stage}.png"));
                std::fs::write(&path, image.to_png()?)?;
            }
        }
    }
    Ok(())
}
