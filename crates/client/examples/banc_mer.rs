//! Coût de la mer (phase 196) : le large jusqu'à l'horizon, puis une plage avec ses rouleaux, chacun
//! avec et sans sa mer.
//!
//! ```text
//! cargo run --release -p client --example banc_mer -- [--quality high] [--size 1920x1080]
//!     [--frames 300] [--rounds 3] [--warmup 90] [--wind 15] [--place large|plage]
//!     [--png dossier] [--view 390]
//! ```
//!
//! `--view N` ne mesure rien : il dessine la mer telle qu'elle est à l'image N, dans le dossier de
//! `--png`.
//!
//! Les deux versions alternent, pour qu'une carte qui chauffe ou change de fréquence ne fausse pas
//! l'écart. Critères de la phase, en « haute » 1080p sur le PC fixe : moins de 1 ms pour le large,
//! moins de 2 ms pour la plage.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::prelude::Entity;
use se_ecs::{Camera3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::{Value, json};

/// Images par tick du jeu (60 images par seconde).
const PER_TICK: u32 = 3;

struct Options {
    quality: Quality,
    size: (u32, u32),
    frames: u32,
    rounds: u32,
    /// Images avant la mesure.
    warmup: u32,
    wind: f32,
    /// Un seul des deux lieux : la plage (vrai) ou le large (faux).
    only: Option<bool>,
    png: Option<PathBuf>,
    /// Image à montrer, sans mesure.
    view: Option<u32>,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        quality: Quality::High,
        size: (1920, 1080),
        frames: 300,
        rounds: 3,
        warmup: 90,
        wind: 15.0,
        only: None,
        png: None,
        view: None,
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
            "--warmup" => o.warmup = value.parse()?,
            "--wind" => o.wind = value.parse()?,
            "--place" => {
                o.only = match value.as_str() {
                    "large" => Some(false),
                    "plage" => Some(true),
                    other => bail!("lieu « {other} » inconnu ; lieux : large, plage"),
                }
            }
            "--png" => o.png = Some(value.into()),
            "--view" => o.view = Some(value.parse()?),
            other => bail!(
                "option « {other} » inconnue ; options : --quality, --size, --frames, --rounds, --warmup, --wind, --place, --png, --view"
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

    /// Le large ou la plage, sous le vent demandé, avec ou sans l'eau.
    fn new(root: PathBuf, beach: bool, wind: f32, water: bool) -> Result<Self> {
        let mut g = Self {
            engine: Engine::new(20.0)?,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            root,
        };
        // Sans les solides du terrain, la mer ne connaît pas le fond : ni rouleaux, ni sable mouillé.
        se_terrain::install_terrain_solids(&mut g.engine, &g.root)?;
        g.call("set_time_of_day", json!({"hour": 15, "day_length": 0}))?;
        let made = g.call("sea_create", json!({"wind": wind, "beach": beach}))?;
        if !water {
            g.call("delete_entity", json!({"id": made["id"], "confirm": true}))?;
        }
        g.engine.run_ticks(40);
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
    /// Image la plus chère de chaque poste, et sa moyenne une image sur [`EVERY`].
    most: BTreeMap<String, f64>,
    turns: BTreeMap<String, [f64; EVERY]>,
}

/// Le reflet d'une mer agitée est refait une image sur ce nombre.
const EVERY: usize = 4;

fn measure(
    o: &Options,
    renderer: &mut OffscreenRenderer,
    (beach, water): (bool, bool),
    round: u32,
) -> Result<Spent> {
    let place = if beach { "plage" } else { "large" };
    let name = format!("{place}-{}", if water { "mer" } else { "sans" });
    // Un dossier neuf à chaque fois : la plage refuse d'écraser son terrain.
    let root =
        std::env::temp_dir().join(format!("se-banc-mer-{}-{name}-{round}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    let mut game = Game::new(root.clone(), beach, o.wind, water)?;
    let post = PostSettings::preset(o.quality);
    let world = &mut game.engine.world;
    let camera = world
        .spawn((Camera3d::default(), Transform3d::default()))
        .id();
    // Au large, à hauteur de pont ; sur la plage, debout au bord, les rouleaux de face.
    if beach {
        aim(
            world,
            camera,
            Vec3::new(45.0, 5.0, 0.0),
            Vec3::new(-6.0, 90.0, 0.0),
        );
    } else {
        aim(
            world,
            camera,
            Vec3::new(0.0, 9.0, 0.0),
            Vec3::new(-6.0, 0.0, 0.0),
        );
    }
    let mut models = SceneModels::new(root.clone());
    let mut out = Spent {
        gpu: 0.0,
        cpu: 0.0,
        tick: 0.0,
        passes: BTreeMap::new(),
        most: BTreeMap::new(),
        turns: BTreeMap::new(),
    };
    let mut ticks = 0u32;
    let last = o.view.unwrap_or(o.warmup + o.frames).max(1);
    // Une vue seule n'a besoin que des images dont la sienne garde quelque chose.
    let first = o.view.map_or(0, |_| last.saturating_sub(o.warmup.max(1)));
    game.engine.run_ticks(u64::from(first.div_ceil(PER_TICK)));
    for frame in first..last {
        let counts = frame >= o.warmup;
        if frame % PER_TICK == 0 {
            let start = std::time::Instant::now();
            game.engine.run_ticks(1);
            if counts {
                out.tick += start.elapsed().as_secs_f64() * 1000.0;
                ticks += 1;
            }
        }
        let shot = o.png.as_ref().filter(|_| frame + 1 == last);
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
                let most = out.most.entry(pass.name.clone()).or_default();
                *most = most.max(f64::from(pass.ms));
                let turn = (frame - o.warmup) as usize % EVERY;
                out.turns.entry(pass.name.clone()).or_default()[turn] += f64::from(pass.ms);
            }
        }
    }
    drop((models, game));
    std::fs::remove_dir_all(&root)?;
    let n = f64::from(o.frames);
    out.gpu /= n;
    out.cpu /= n;
    out.tick /= f64::from(ticks.max(1));
    out.passes.values_mut().for_each(|ms| *ms /= n);
    let each = n / EVERY as f64;
    out.turns
        .values_mut()
        .for_each(|t| t.iter_mut().for_each(|ms| *ms /= each));
    Ok(out)
}

fn aim(world: &mut se_ecs::world::World, camera: Entity, at: Vec3, turn: Vec3) {
    if let Some(mut place) = world.get_mut::<Transform3d>(camera) {
        place.translation = at;
        place.rotation = turn;
    }
}

fn main() -> Result<()> {
    let o = parse()?;
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, {}, vent {} m/s, {} fois {} images",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality.name(),
        o.wind,
        o.rounds,
        o.frames
    );
    for (beach, limit) in [(false, 1.0), (true, 2.0)] {
        if o.only.is_some_and(|only| only != beach) {
            continue;
        }
        if o.view.is_some() {
            measure(&o, &mut renderer, (beach, true), 0)?;
        } else {
            compare(&o, &mut renderer, beach, limit)?;
        }
    }
    Ok(())
}

/// Écart entre la scène avec et sans sa mer, face à la limite de la phase (ms).
fn compare(o: &Options, renderer: &mut OffscreenRenderer, beach: bool, limit: f64) -> Result<()> {
    let place = if beach { "plage" } else { "large" };
    let mut gaps: Vec<f64> = Vec::new();
    let mut passes: BTreeMap<String, f64> = BTreeMap::new();
    let mut last = None;
    for round in 0..o.rounds {
        // Une fois sur deux dans l'autre ordre.
        let wet_first = round % 2 == 1;
        let first = measure(o, renderer, (beach, wet_first), round)?;
        let second = measure(o, renderer, (beach, !wet_first), round)?;
        let (dry, wet) = if wet_first {
            (second, first)
        } else {
            (first, second)
        };
        println!(
            "{place}, passage {} : GPU {:.2} ms sans la mer, {:.2} ms avec ; CPU {:.2} et {:.2} ; tick {:.2} et {:.2}",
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
        last = Some((dry, wet));
    }
    gaps.sort_unstable_by(f64::total_cmp);
    println!(
        "{place} : {:+.3} ms par image, limite {limit} (médiane de {} passages, de {:+.3} à {:+.3})",
        gaps[gaps.len() / 2],
        gaps.len(),
        gaps[0],
        gaps[gaps.len() - 1]
    );
    let mut passes: Vec<_> = passes.into_iter().collect();
    passes.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    for (name, ms) in passes.iter().filter(|p| p.1.abs() > 0.005) {
        println!("  {ms:+7.3} ms  {name}");
        // Dernier passage : sans la mer, avec, l'image la plus chère, puis une image sur quatre.
        if let Some((dry, wet)) = &last {
            let read = |all: &BTreeMap<String, f64>| all.get(name).copied().unwrap_or_default();
            let turns = wet.turns.get(name).copied().unwrap_or_default();
            println!(
                "             {:.3} puis {:.3}, au plus {:.3} ; une sur {EVERY} : {}",
                read(&dry.passes),
                read(&wet.passes),
                read(&wet.most),
                turns.map(|ms| format!("{ms:.3}")).join(" ")
            );
        }
    }
    Ok(())
}
