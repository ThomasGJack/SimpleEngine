//! Coût de la pluie (phase 194) : la même route, sous le même ciel gris, sèche puis sous
//! l'averse, avec ses flaques, ses vitres mouillées et les gerbes de six voitures qui roulent.
//!
//! ```text
//! cargo run --release -p client --example banc_pluie -- [--quality high] [--size 1920x1080]
//!     [--frames 300] [--rounds 3] [--rain 20] [--png dossier]
//! ```
//!
//! Sec et mouillé alternent, pour qu'une carte qui chauffe ou change de fréquence ne fausse pas
//! l'écart. Critère de la phase : moins de 1 ms de plus en « haute » 1080p sur le PC fixe.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::prelude::{Entity, With};
use se_ecs::{Camera3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::{Value, json};

/// Images avant la mesure.
const WARMUP: u32 = 90;
/// Images par tick du jeu (60 images par seconde).
const PER_TICK: u32 = 3;
const CARS: usize = 6;

struct Options {
    quality: Quality,
    size: (u32, u32),
    frames: u32,
    rounds: u32,
    rain: f32,
    png: Option<PathBuf>,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        quality: Quality::High,
        size: (1920, 1080),
        frames: 300,
        rounds: 3,
        rain: 20.0,
        png: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--quality" => {
                o.quality = Quality::parse(&value)
                    .with_context(|| format!("qualité « {value} » inconnue"))?;
            }
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1920x1080)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--frames" => o.frames = value.parse::<u32>()?.max(1),
            "--rounds" => o.rounds = value.parse::<u32>()?.max(1),
            "--rain" => o.rain = value.parse()?,
            "--png" => o.png = Some(value.into()),
            other => bail!(
                "option « {other} » inconnue ; options : --quality, --size, --frames, --rounds, --rain, --png"
            ),
        }
    }
    Ok(o)
}

/// Le jeu et les outils qui le préparent.
struct Game {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
}

impl Game {
    fn call(&mut self, tool: &str, args: Value) -> Result<Value> {
        let (request, answer) = McpRequest::new("banc", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let reply = answer
            .blocking_recv()?
            .map_err(|e| anyhow!("{tool} : {e}"))?;
        Ok(reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null))
    }

    /// Une route entre des immeubles, une vitrine, six voitures lancées.
    fn new(root: PathBuf, rain: f32) -> Result<Self> {
        let mut g = Self {
            engine: Engine::new(20.0)?,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            root,
        };
        let mut place = |name: String, model: &str, at: [f32; 3], scale: [f32; 3], look: Value| {
            g.call(
                "create_entity",
                json!({"components": {
                    "Name": name, "Model3d": {"model": model}, "Material3d": look,
                    "Transform3d": {"translation": at, "scale": scale}
                }}),
            )
            .map(|_| ())
        };
        let road = json!({"base_color": [0.1, 0.1, 0.1, 1.0], "roughness": 0.9});
        place(
            "sol".into(),
            "@plan",
            [0.0; 3],
            [3000.0, 1.0, 3000.0],
            road,
        )?;
        for i in 0..40 {
            let (side, z) = (if i % 2 == 0 { -1.0 } else { 1.0 }, -20.0 * (i / 2) as f32);
            let wall = json!({"base_color": [0.55, 0.4, 0.3, 1.0], "roughness": 0.8});
            place(
                format!("immeuble {i}"),
                "@cube",
                [side * 18.0, 6.0, z],
                [12.0, 12.0, 14.0],
                wall,
            )?;
            let glass = json!({
                "base_color": [0.95, 0.97, 0.97, 1.0], "roughness": 0.02,
                "shading": "glass", "opacity": 0.05
            });
            place(
                format!("vitrine {i}"),
                "@cube",
                [side * 11.8, 1.6, z],
                [0.02, 2.4, 10.0],
                glass,
            )?;
        }
        g.call("set_time_of_day", json!({"hour": 15, "day_length": 0}))?;
        g.call(
            "set_sky",
            json!({"stratus": 1, "cumulus": 0, "cirrus": 0, "rain": rain, "speed": 60}),
        )?;
        g.engine.run_ticks(200);
        g.call("set_sky", json!({"speed": 1}))?;
        for i in 0..CARS {
            let x = if i % 2 == 0 { -2.5 } else { 2.5 };
            let car = g.call(
                "vehicle_spawn",
                json!({"preset": "berline", "position": [x, 0, 40.0 + 9.0 * i as f32], "yaw": 0}),
            )?["id"]
                .clone();
            g.call("vehicle_drive", json!({"id": car, "throttle": 1}))?;
        }
        g.engine.run_ticks(80);
        Ok(g)
    }
}

/// Temps moyens (ms) d'une version de la scène.
struct Spent {
    gpu: f64,
    cpu: f64,
    /// Un tick du jeu.
    tick: f64,
    passes: BTreeMap<String, f64>,
}

fn measure(o: &Options, renderer: &mut OffscreenRenderer, rain: f32, name: &str) -> Result<Spent> {
    let root = std::env::temp_dir().join("se-banc-pluie");
    std::fs::create_dir_all(&root)?;
    let mut game = Game::new(root.clone(), rain)?;
    let post = PostSettings::preset(o.quality);
    let world = &mut game.engine.world;
    let camera = world
        .spawn((Camera3d::default(), Transform3d::default()))
        .id();
    let mut models = SceneModels::new(root);
    let mut out = Spent {
        gpu: 0.0,
        cpu: 0.0,
        tick: 0.0,
        passes: BTreeMap::new(),
    };
    let mut ticks = 0u32;
    for frame in 0..WARMUP + o.frames {
        let counts = frame >= WARMUP;
        if frame % PER_TICK == 0 {
            let start = std::time::Instant::now();
            game.engine.run_ticks(1);
            if counts {
                out.tick += start.elapsed().as_secs_f64() * 1000.0;
                ticks += 1;
            }
        }
        let world = &mut game.engine.world;
        // Derrière la dernière voiture, dans sa brume.
        let last = world
            .query_filtered::<&Transform3d, With<se_vehicle::Vehicle>>()
            .iter(world)
            .map(|t| t.translation)
            .max_by(|a, b| a.z.total_cmp(&b.z))
            .unwrap_or(Vec3::ZERO);
        aim(world, camera, last + Vec3::new(1.0, 1.6, 9.0));
        let shot = o.png.as_ref().filter(|_| frame + 1 == WARMUP + o.frames);
        let time = frame as f32 / 60.0;
        let image =
            with_offscreen_frame(renderer, o.size, &mut game.engine, &mut models, |r, f| {
                let mut f = f.clone();
                f.post = post.clone();
                f.time = time;
                if shot.is_some() {
                    return r.render_3d(&f).map(Some);
                }
                r.draw_3d(&f)?;
                Ok::<_, RenderError>(None)
            })?;
        renderer.gpu().wait_idle()?;
        if let (Some(image), Some(dir)) = (image, shot) {
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join(format!("{name}.png")), image.to_png()?)?;
        }
        if counts {
            let profile = renderer.renderer_3d()?.profile();
            out.gpu += f64::from(profile.gpu_ms);
            out.cpu += f64::from(profile.cpu_ms);
            for pass in &profile.passes {
                *out.passes.entry(pass.name.clone()).or_default() += f64::from(pass.ms);
            }
        }
    }
    let n = f64::from(o.frames);
    out.gpu /= n;
    out.cpu /= n;
    out.tick /= f64::from(ticks.max(1));
    out.passes.values_mut().for_each(|ms| *ms /= n);
    Ok(out)
}

fn aim(world: &mut se_ecs::world::World, camera: Entity, at: Vec3) {
    if let Some(mut place) = world.get_mut::<Transform3d>(camera) {
        place.translation = at;
        place.rotation = Vec3::new(-6.0, 0.0, 0.0);
    }
}

fn main() -> Result<()> {
    let o = parse()?;
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, {}, {} mm/h, {} fois {} images",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality.name(),
        o.rain,
        o.rounds,
        o.frames
    );
    let mut gaps: Vec<f64> = Vec::new();
    let mut passes: BTreeMap<String, f64> = BTreeMap::new();
    for round in 0..o.rounds {
        // Une fois sur deux dans l'autre ordre.
        let wet_first = round % 2 == 1;
        let first = measure(&o, &mut renderer, if wet_first { o.rain } else { 0.0 }, "a")?;
        let second = measure(&o, &mut renderer, if wet_first { 0.0 } else { o.rain }, "b")?;
        let (dry, wet) = if wet_first {
            (second, first)
        } else {
            (first, second)
        };
        println!(
            "passage {} : GPU {:.2} ms sec, {:.2} ms sous la pluie ; CPU {:.2} et {:.2} ; tick {:.2} et {:.2}",
            round + 1,
            dry.gpu,
            wet.gpu,
            dry.cpu,
            wet.cpu,
            dry.tick,
            wet.tick
        );
        gaps.push(wet.gpu - dry.gpu);
        for (name, ms) in &wet.passes {
            let before = dry.passes.get(name).copied().unwrap_or_default();
            *passes.entry(name.clone()).or_default() += (ms - before) / f64::from(o.rounds);
        }
    }
    gaps.sort_unstable_by(f64::total_cmp);
    println!(
        "pluie : {:+.3} ms par image (médiane de {} passages, de {:+.3} à {:+.3})",
        gaps[gaps.len() / 2],
        gaps.len(),
        gaps[0],
        gaps[gaps.len() - 1]
    );
    let mut passes: Vec<_> = passes.into_iter().collect();
    passes.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    for (name, ms) in passes.iter().filter(|p| p.1.abs() > 0.005) {
        println!("  {ms:+7.3} ms  {name}");
    }
    Ok(())
}
