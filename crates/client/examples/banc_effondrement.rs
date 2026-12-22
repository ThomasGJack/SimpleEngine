//! Immeuble qui s'effondre (phase 160) : temps d'un tick et d'une image pendant la chute.
//!
//! Un immeuble de cinq étages perd les poteaux d'une façade au rez-de-chaussée ; ce qu'ils
//! portaient tombe et se brise. Mesure 12 s de jeu à partir de la rupture.
//!
//! ```text
//! cargo run --release -p client --example banc_effondrement -- [--quality high,ultra]
//!     [--size 1920x1080] [--png dossier]
//! ```

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::view3d::{self, SceneModels};
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::OffscreenRenderer;
use serde_json::{Value, json};

/// Images avant la mesure : shaders et éclairage indirect prêts.
const WARMUP: u32 = 60;
/// Images par tick, comme à 60 images par seconde.
const FRAMES: u32 = 3;
/// Durée mesurée, à partir de la rupture (s).
const SECONDS: u32 = 12;

struct Options {
    qualities: Vec<String>,
    size: (u32, u32),
    png: Option<PathBuf>,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        qualities: vec!["high".to_owned()],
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
    let (request, rx) = McpRequest::new("banc_effondrement", tool, args);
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

/// Sol, soleil et immeuble ; renvoie les poteaux du rez-de-chaussée de la façade gauche.
fn town(engine: &mut Engine) -> Result<Vec<Value>> {
    call(
        engine,
        "create_entity",
        json!({ "components": { "Environment": { "time_of_day": 10.5, "season": "summer" } } }),
    )?;
    let ground = call(
        engine,
        "create_entity",
        json!({ "components": {
            "Transform3d": { "translation": [0, -0.5, 0], "scale": [60, 1, 60] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            "RigidBody3d": { "kind": "fixed" }
        } }),
    )?;
    call(
        engine,
        "matter_apply",
        json!({ "id": ground["id"], "material": "asphalt" }),
    )?;
    let made = call(
        engine,
        "structure_object",
        json!({ "kind": "building", "position": [0, 0, 0] }),
    )?;
    let parts = made["parts"].as_array().context("immeuble sans éléments")?;
    let name = |part: &Value| part["name"].as_str().unwrap_or_default().to_owned();
    let posts: Vec<Value> = parts
        .iter()
        .filter(|p| name(p).contains("poteau A") && name(p).ends_with("étage 0"))
        .map(|p| p["id"].clone())
        .collect();
    if posts.is_empty() {
        bail!("aucun poteau A au rez-de-chaussée de l'immeuble");
    }
    Ok(posts)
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
        se_destruction::register_destruction_components(&mut engine.registry)?;
        se_heat::install_heat(&mut engine);
        se_gas::install_gas(&mut engine);
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        let mut models = SceneModels::new(std::env::temp_dir());
        let posts = town(&mut engine)?;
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
                "Transform3d": { "translation": [-19.0, 9.0, 17.0], "rotation": [-7.0, -45.0, 0.0] }
            } }),
        )?;
        engine.run_ticks(40);
        for _ in 0..WARMUP {
            view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
        }
        for id in posts {
            call(
                &mut engine,
                "delete_entity",
                json!({ "id": id, "confirm": true }),
            )?;
        }
        let (mut ticks, mut frames) = (Vec::new(), Vec::new());
        for tick in 0..SECONDS * 20 {
            let begin = Instant::now();
            engine.tick();
            ticks.push(begin.elapsed().as_secs_f64() * 1e3);
            for _ in 0..FRAMES {
                let begin = Instant::now();
                view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
                renderer.gpu().wait_idle()?;
                frames.push(begin.elapsed().as_secs_f64() * 1e3);
            }
            if let Some(dir) = o.png.as_ref().filter(|_| tick % 40 == 20) {
                std::fs::create_dir_all(dir)?;
                let image = view3d::render_offscreen(
                    &mut renderer,
                    o.size,
                    &mut engine,
                    &mut models,
                    (None, None),
                )?;
                let path = dir.join(format!("effondrement_{quality}_{tick}.png"));
                std::fs::write(&path, image.to_png()?)?;
            }
        }
        let state = call(&mut engine, "structure_state", json!({}))?;
        let fallen = state["fallen"].as_array().map_or(0, Vec::len);
        if fallen == 0 {
            bail!("rien n'est tombé : {}", state["totals"]);
        }
        let mean = |all: &[f64]| all.iter().sum::<f64>() / all.len().max(1) as f64;
        let worst = |all: &[f64]| all.iter().copied().fold(0.0, f64::max);
        println!(
            "{quality} : tick {:.2} ms (pire {:.2}), image {:.2} ms (pire {:.2}), {fallen} éléments tombés, {}",
            mean(&ticks),
            worst(&ticks),
            mean(&frames),
            worst(&frames),
            state["totals"]
        );
    }
    Ok(())
}
