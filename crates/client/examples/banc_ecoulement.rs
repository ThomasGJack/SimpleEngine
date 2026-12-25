//! Liquides versés côte à côte, calculés pendant que l'image se dessine : coût d'une image et
//! du calcul au rythme d'une partie, et images d'une vidéo.
//!
//! ```text
//! cargo run --release -p client --example banc_ecoulement -- [--liquids honey,water]
//!     [--seconds 6] [--rate 15] [--quality ultra] [--size 1280x720] [--cells 40000]
//!     [--png dossier] [--scene cascade]
//! ```
//!
//! `--scene cascade` : au lieu des becs, un ruisseau de 8 l/s tombe d'une marche de 50 cm, de la
//! nappe au volume et du volume à la nappe.
//!
//! `--rate` : débit de chaque bec (ml/s). Sans `--png`, le banc tient le rythme de 60 images par
//! seconde et mesure ; avec, il enregistre chaque image à la place.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::view3d::{self, SceneModels};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::RenderInfo;
use se_liquid::{LiquidDetail, LiquidDrops};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::OffscreenRenderer;
use serde_json::{Value, json};

const RATE: f64 = 60.0;
/// Images avant la mesure : shaders et éclairage indirect prêts.
const WARMUP: u32 = 90;
/// Hauteur des becs au-dessus du fond (m), et leur rayon.
const FALL: f32 = 0.09;
const RADIUS: f32 = 0.005;
/// Côté d'un bac, hauteur de ses parois, écart entre deux (m).
const SIDE: f32 = 0.08;
const WALL: f32 = 0.014;
const APART: f32 = 0.094;

struct Options {
    liquids: Vec<String>,
    seconds: f64,
    rate: f32,
    quality: String,
    size: (u32, u32),
    /// Cellules de liquide au plus ; sans lui, la qualité décide.
    cells: Option<usize>,
    png: Option<PathBuf>,
    cascade: bool,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        liquids: vec!["honey".to_owned(), "water".to_owned()],
        seconds: 6.0,
        rate: 15.0,
        quality: "ultra".to_owned(),
        size: (1280, 720),
        cells: None,
        png: None,
        cascade: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--liquids" => o.liquids = value.split(',').map(str::to_owned).collect(),
            "--seconds" => o.seconds = value.parse()?,
            "--rate" => o.rate = value.parse()?,
            "--quality" => o.quality = value,
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1280x720)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--cells" => o.cells = Some(value.parse()?),
            "--png" => o.png = Some(value.into()),
            "--scene" => match value.as_str() {
                "cascade" => o.cascade = true,
                "becs" => o.cascade = false,
                _ => bail!("scène « {value} » inconnue ; scènes : becs, cascade"),
            },
            other => bail!(
                "option « {other} » inconnue ; options : --liquids, --seconds, --rate, --quality, --size, --cells, --png, --scene"
            ),
        }
    }
    Ok(o)
}

fn call(engine: &mut Engine, tool: &str, args: Value) -> Result<Value> {
    let (request, rx) = McpRequest::new("banc_ecoulement", tool, args);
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

fn create(engine: &mut Engine, components: Value) -> Result<Value> {
    let made = call(engine, "create_entity", json!({ "components": components }))?;
    Ok(made["id"].clone())
}

/// Bloc fixe, en matériau de la bibliothèque ou en verre.
fn block(engine: &mut Engine, at: [f32; 3], size: [f32; 3], matter: Option<&str>) -> Result<()> {
    let mut parts = json!({
        "Transform3d": { "translation": at, "scale": size },
        "Model3d": { "model": "@cube" },
        "RigidBody3d": { "kind": "fixed" },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
    });
    if matter.is_none() {
        parts["Material3d"] = json!({ "shading": "glass", "base_color": [0.8, 0.9, 0.95, 1.0],
                                      "opacity": 0.03, "roughness": 0.02 });
    }
    let id = create(engine, parts)?;
    if let Some(matter) = matter {
        call(
            engine,
            "matter_apply",
            json!({ "id": id, "material": matter }),
        )?;
    }
    Ok(())
}

/// Un ruisseau, une marche, et la suite du ruisseau en bas.
fn cascade(engine: &mut Engine, o: &Options) -> Result<()> {
    create(
        engine,
        json!({ "Environment": { "time_of_day": 10.5, "season": "summer" } }),
    )?;
    let stone = Some("ardoise");
    block(engine, [0.0, -0.51, 0.0], [20.0, 1.0, 20.0], Some("terre"))?;
    block(engine, [-0.75, 0.25, 0.0], [1.5, 0.5, 0.5], stone)?;
    block(engine, [0.75, 0.0, 0.0], [1.5, 0.02, 0.5], stone)?;
    for side in [-1.0, 1.0] {
        block(
            engine,
            [-0.75, 0.33, side * 0.275],
            [1.5, 0.66, 0.05],
            stone,
        )?;
        block(engine, [0.75, 0.04, side * 0.275], [1.5, 0.12, 0.05], stone)?;
    }
    block(engine, [-1.525, 0.33, 0.0], [0.05, 0.66, 0.6], stone)?;
    create(
        engine,
        json!({ "Transform3d": { "translation": [0.0, 0.0, 0.0] },
                "LiquidFlow": { "size": [3.0, 0.5], "cell": 0.05,
                                "edges": ["wall", "open", "wall", "wall"] } }),
    )?;
    create(
        engine,
        json!({ "Transform3d": { "translation": [-0.6, 0.55, 0.0] },
                "LiquidSource": { "rate": 0.008, "radius": 0.15 } }),
    )?;
    create(
        engine,
        json!({ "Camera3d": {},
                "Transform3d": { "translation": [1.2, 1.15, -1.05],
                                 "rotation": [-32.0, 128.0, 0.0] } }),
    )?;
    call(
        engine,
        "set_render_quality",
        json!({ "quality": o.quality }),
    )?;
    Ok(())
}

/// Un bac et un bec par liquide, sur une planche d'ardoise.
fn stage(engine: &mut Engine, o: &Options) -> Result<()> {
    create(
        engine,
        json!({ "Environment": { "time_of_day": 10.5, "season": "summer" } }),
    )?;
    block(engine, [0.0, -0.51, 0.0], [20.0, 1.0, 20.0], Some("noyer"))?;
    let wide = o.liquids.len() as f32 * APART;
    block(
        engine,
        [0.0, 0.0, 0.0],
        [wide + 0.03, 0.01, 0.13],
        Some("ardoise"),
    )?;
    create(
        engine,
        json!({ "Transform3d": { "translation": [0.0, 0.5, 0.7], "scale": [6.0, 1.2, 0.05] },
                "Model3d": { "model": "@cube" },
                "Material3d": { "base_color": [0.05, 0.075, 0.1, 1.0], "roughness": 0.9 } }),
    )?;
    let floor = 0.005;
    let speed = o.rate * 1e-6 / (std::f32::consts::PI * RADIUS * RADIUS);
    for (i, liquid) in o.liquids.iter().enumerate() {
        // La caméra regarde vers +Z : le premier liquide est à gauche.
        let x = wide / 2.0 - (i as f32 + 0.5) * APART;
        for s in [-1.0, 1.0] {
            let y = floor + WALL / 2.0;
            block(
                engine,
                [x + s * SIDE / 2.0, y, 0.0],
                [0.002, WALL, SIDE],
                None,
            )?;
            block(engine, [x, y, s * SIDE / 2.0], [SIDE, WALL, 0.002], None)?;
        }
        let y = floor + FALL;
        let spout = create(
            engine,
            json!({ "Transform3d": { "translation": [x, y + 0.02, 0.0],
                                     "scale": [2.6 * RADIUS, 0.04, 2.6 * RADIUS] },
                    "Model3d": { "model": "@cylinder" } }),
        )?;
        call(
            engine,
            "matter_apply",
            json!({ "id": spout, "material": "acier" }),
        )?;
        create(
            engine,
            json!({ "Transform3d": { "translation": [x, y, 0.0] },
                    "LiquidSource": { "rate": o.rate * 1e-6, "radius": RADIUS,
                                      "jet": [0.0, -speed, 0.0], "liquid": liquid } }),
        )?;
    }
    let away = 0.115 + 0.75 * wide / 2.0;
    create(
        engine,
        json!({ "Camera3d": {},
                "Transform3d": { "translation": [0.0, 0.045 + 0.55 * away, -away],
                                 "rotation": [-27.0, 180.0, 0.0] } }),
    )?;
    call(
        engine,
        "set_render_quality",
        json!({ "quality": o.quality }),
    )?;
    Ok(())
}

/// Moyenne et pire valeur (ms).
#[derive(Default)]
struct Cost(f64, f64, u32);

impl Cost {
    fn add(&mut self, ms: f64) {
        *self = Self(self.0 + ms, self.1.max(ms), self.2 + 1);
    }
}

impl std::fmt::Display for Cost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:.2} ms (pire {:.2})",
            self.0 / f64::from(self.2.max(1)),
            self.1
        )
    }
}

fn main() -> Result<()> {
    let o = parse()?;
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, qualité {}, {} fils",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality,
        se_core::worker_threads()
    );
    let mut engine = Engine::new(RATE)?;
    se_physics::register_physics_components(&mut engine.registry)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_liquid::install_liquids(&mut engine);
    engine.world.insert_resource(LiquidDetail::default());
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    let mut models = SceneModels::new(std::env::temp_dir());
    if o.cascade {
        cascade(&mut engine, &o)?;
    } else {
        stage(&mut engine, &o)?;
    }
    for _ in 0..WARMUP {
        view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
    }
    // Les images d'avance encore en file compteraient dans la première mesurée.
    renderer.gpu().wait_idle()?;
    let begin = Instant::now();
    renderer.renderer_3d()?.finish_pipelines();
    println!(
        "  shaders encore en préparation après {WARMUP} images : {:.0} ms",
        begin.elapsed().as_secs_f64() * 1e3
    );
    if let Some(dir) = &o.png {
        std::fs::create_dir_all(dir)?;
    }
    let frame = Duration::from_secs_f64(1.0 / RATE);
    let mut due = Instant::now() + frame;
    let mut late = 0;
    for second in 1..=(o.seconds.ceil() as u32) {
        let (mut ticks, mut images, mut flow, mut gpu) = (
            Cost::default(),
            Cost::default(),
            Cost::default(),
            Cost::default(),
        );
        let mut cells = 0;
        for n in 0..RATE as u32 {
            // Filmé image par image, le calcul prend son temps : rien ne doit l'alléger.
            let chosen = engine.world.get_resource::<LiquidDetail>().copied();
            let chosen = o.cells.or(match chosen {
                Some(LiquidDetail::Full { cells, .. }) => Some(cells),
                _ => None,
            });
            if let Some(cells) = chosen {
                let live = o.png.is_none();
                (engine.world).insert_resource(LiquidDetail::Full { cells, live });
            }
            let begin = Instant::now();
            engine.tick();
            ticks.add(begin.elapsed().as_secs_f64() * 1e3);
            if let Some(dir) = &o.png {
                let image = view3d::with_offscreen_frame(
                    &mut renderer,
                    o.size,
                    &mut engine,
                    &mut models,
                    |r, f| r.render_3d(f),
                )?;
                let path = dir.join(format!("{:04}.png", (second - 1) * RATE as u32 + n));
                std::fs::write(&path, image.to_png()?)?;
            } else {
                view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
                renderer.gpu().wait_idle()?;
            }
            images.add(begin.elapsed().as_secs_f64() * 1e3);
            let made = renderer.renderer_3d()?.profile().pipelines_created;
            if made > 0 {
                println!("  seconde {second}, image {n} : {made} shaders créés pendant l'image");
            }
            gpu.add(
                engine
                    .world
                    .get_resource::<RenderInfo>()
                    .and_then(|i| i.profile["gpu_ms"].as_f64())
                    .unwrap_or(0.0),
            );
            // Tous les versements avancent en même temps : le plus long compte.
            let mut query = engine.world.query::<&LiquidDrops>();
            let costs: Vec<(f32, usize)> = (query.iter(&engine.world))
                .filter_map(LiquidDrops::flowing_cost)
                .collect();
            flow.add(f64::from(costs.iter().fold(0.0_f32, |m, c| m.max(c.0))) * 1e3);
            cells = costs.iter().map(|c| c.1).sum();
            if o.png.is_none() {
                let now = Instant::now();
                if now > due {
                    late += 1;
                    due = now;
                } else {
                    std::thread::sleep(due - now);
                }
                due += frame;
            }
        }
        println!(
            "  {second:2} s : image {images}, dont tick {ticks}, GPU {gpu} ; écoulement {flow} dans \
             son fil, {cells} cellules, {late} images en retard"
        );
    }
    Ok(())
}
