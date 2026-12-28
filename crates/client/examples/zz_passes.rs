//! Immeuble qui s'effondre (phase 160) : temps d'un tick et d'une image pendant la chute.
//!
//! Un immeuble de cinq étages perd les poteaux d'une façade au rez-de-chaussée ; ce qu'ils
//! portaient tombe et se brise. Mesure 12 s de jeu à partir de la rupture.
//!
//! `--scene casse` (phase 204) frappe à la place une vitre, une planche et un mur au même tick.
//!
//! ```text
//! cargo run --release -p client --example banc_effondrement -- [--quality high,ultra]
//!     [--size 1920x1080] [--png dossier] [--scene immeuble|casse]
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
    /// Une vitre, une planche et un mur au lieu de l'immeuble.
    small: bool,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        qualities: vec!["high".to_owned()],
        size: (1920, 1080),
        png: None,
        small: false,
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
            "--scene" => {
                o.small = match value.as_str() {
                    "casse" => true,
                    "immeuble" => false,
                    other => bail!("scène « {other} » inconnue ; scènes : immeuble, casse"),
                }
            }
            other => {
                bail!("option « {other} » inconnue ; options : --quality, --size, --png, --scene")
            }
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

/// Sol et soleil.
fn ground(engine: &mut Engine) -> Result<()> {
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
    Ok(())
}

/// Immeuble ; renvoie les poteaux du rez-de-chaussée de la façade gauche.
fn town(engine: &mut Engine) -> Result<Vec<Value>> {
    ground(engine)?;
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

/// Vitre, planche et mur, puis le choc que chacun reçoit.
fn objects(engine: &mut Engine) -> Result<Vec<Value>> {
    ground(engine)?;
    let mut blows = Vec::new();
    for (kind, material, x, size, mass) in [
        ("pane", "glass", -3.0, [1.2, 1.4, 0.006], 1.0),
        ("floor", "pine", 0.0, [1.5, 0.03, 0.2], 20.0),
        ("wall", "brick", 4.0, [3.0, 2.2, 0.2], 200.0),
    ] {
        let made = call(
            engine,
            "destruction_object",
            json!({ "kind": kind, "material": material, "position": [x, 0.4, 0], "size": size }),
        )?;
        blows.push(json!({ "id": made["id"], "mass": mass, "speed": 15.0 }));
    }
    Ok(blows)
}

/// Temps des images et des ticks de la petite casse, comparés à la même vue avant les chocs.
fn small_breaks(
    o: &Options,
    quality: &str,
    renderer: &mut OffscreenRenderer,
    engine: &mut Engine,
    blows: &[Value],
) -> Result<()> {
    let mut models = SceneModels::new(std::env::temp_dir());
    let seen = std::cell::RefCell::new(Vec::<Vec<(String, f32)>>::new());
    let mut run = |engine: &mut Engine, count: u32| -> Result<(Vec<f64>, Vec<f64>)> {
        let (mut ticks, mut frames) = (Vec::new(), Vec::new());
        for _ in 0..count {
            let begin = Instant::now();
            engine.tick();
            ticks.push(begin.elapsed().as_secs_f64() * 1e3);
            if ticks.len() == 1
                && let Some(p) = engine.world.get_resource::<se_physics::Physics3d>()
            {
                let s = p.stats();
                println!(
                    "TICK {:.2} dont physique {:.2} ({} sous-pas, {} fils)",
                    ticks[0], s.step_ms, s.substeps, s.threads
                );
            }
            for _ in 0..FRAMES {
                let begin = Instant::now();
                view3d::draw_offscreen(renderer, o.size, engine, &mut models)?;
                renderer.gpu().wait_idle()?;
                frames.push(begin.elapsed().as_secs_f64() * 1e3);
                let p = renderer.renderer_3d()?.profile();
                let mut all = vec![
                    ("TOTAL GPU".to_owned(), p.gpu_ms),
                    ("CPU".to_owned(), p.cpu_ms),
                    ("CPU envoi".to_owned(), p.submit_ms),
                ];
                all.extend(p.passes.iter().map(|x| (format!("gpu {}", x.name), x.ms)));
                all.extend(
                    p.cpu_stages
                        .iter()
                        .map(|x| (format!("cpu {}", x.name), x.ms)),
                );
                seen.borrow_mut().push(all);
            }
        }
        Ok((ticks, frames))
    };
    run(engine, WARMUP)?;
    seen.borrow_mut().clear();
    let before = run(engine, 20)?;
    {
        let all = seen.borrow();
        let mut sums = std::collections::BTreeMap::<String, f64>::new();
        for (name, ms) in all.iter().flatten() {
            *sums.entry(name.clone()).or_default() += f64::from(*ms) / all.len() as f64;
        }
        for (name, ms) in sums.iter().filter(|(_, ms)| **ms >= 0.005) {
            println!("PASSE {quality} | {name} | {ms:.3}");
        }
    }
    seen.borrow_mut().clear();
    for blow in blows {
        let out = call(engine, "destruction_hit", blow.clone())?;
        if out["breaks"] != true {
            bail!("rien n'a cassé : {out}");
        }
    }
    let falling = run(engine, 40)?;
    for (k, image) in seen.borrow().iter().take(4).enumerate() {
        let hors = falling.1[k] - f64::from(image[1].1);
        let line: Vec<String> = image
            .iter()
            .filter(|(_, ms)| *ms >= 0.1)
            .map(|(n, ms)| format!("{n} {ms:.2}"))
            .collect();
        println!(
            "APRES CASSE {quality} image {k} ({:.2} ms, hors rendu {hors:.2}) : {}",
            falling.1[k],
            line.join(", ")
        );
    }
    run(engine, 3)?;
    let resting = run(engine, 40)?;
    let median = |all: &[f64]| {
        let mut all = all.to_vec();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(0.0)
    };
    for (name, (ticks, frames)) in [("avant", before), ("chute", falling), ("repos", resting)] {
        let first: Vec<String> = frames.iter().take(6).map(|f| format!("{f:.2}")).collect();
        println!(
            "{quality} {name} : tick {:.3} ms (premier {:.2}), image {:.2} ms, premières {}",
            median(&ticks),
            ticks.first().copied().unwrap_or(0.0),
            median(&frames),
            first.join(" ")
        );
    }
    Ok(())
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
    for (rank, quality) in o.qualities.iter().enumerate() {
        let here = rank % 2 == 1;
        se_render::NEUF.store(here, std::sync::atomic::Ordering::Relaxed);
        println!(
            "---- passage {rank} : {}",
            if here { "NEUF" } else { "MAIN" }
        );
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
        let (posts, eye) = if o.small {
            (objects(&mut engine)?, [0.5, 2.0, 8.0])
        } else {
            (town(&mut engine)?, [-19.0, 9.0, 17.0])
        };
        let turn = if o.small {
            [-5.0, 0.0, 0.0]
        } else {
            [-7.0, -45.0, 0.0]
        };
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
                "Transform3d": { "translation": eye, "rotation": turn }
            } }),
        )?;
        engine.run_ticks(40);
        if o.small {
            small_breaks(&o, quality, &mut renderer, &mut engine, &posts)?;
            continue;
        }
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
