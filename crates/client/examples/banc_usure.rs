//! Coût de l'usure (phase 206) : les mêmes 500 objets autour du joueur, neufs puis usés, sales et
//! rayés, avec un calendrier qui avance et trente caisses d'acier qui glissent.
//!
//! ```text
//! cargo run --release -p client --example banc_usure -- [--quality high] [--size 1920x1080]
//!     [--frames 300] [--rounds 3] [--png dossier]
//! ```
//!
//! Trois versions se relaient, pour qu'une carte qui chauffe ou change de fréquence ne fausse pas
//! l'écart : objets neufs, objets neufs aussi mats que des objets usés, objets usés. Un métal neuf
//! brille et coûte des rayons de reflet qu'un métal rouillé ne demande plus : seul l'écart entre
//! « mat » et « usé » dit ce que coûte le dessin de l'usure. Critère de la phase, sur le PC fixe : moins de 0,3 ms par image et moins de 0,2 ms par
//! tick.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::prelude::Entity;
use se_ecs::{Camera3d, Material3d, Transform3d, Wear, YearClock};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::{Value, json};

/// Images avant la mesure.
const WARMUP: u32 = 90;
/// Images par tick du jeu (60 images par seconde).
const PER_TICK: u32 = 3;
const CARS: usize = 20;
/// Caisses posées.
const CRATES: usize = 450;
/// Caisses d'acier lancées sur une tôle.
const SLIDING: usize = 30;

/// Version de la scène.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    New,
    /// Neuf, mais sans éclat.
    Matte,
    Worn,
}

impl Kind {
    const ALL: [Self; 3] = [Self::New, Self::Matte, Self::Worn];

    fn name(self) -> &'static str {
        match self {
            Self::New => "neuf",
            Self::Matte => "mat",
            Self::Worn => "use",
        }
    }
}

struct Options {
    quality: Quality,
    size: (u32, u32),
    frames: u32,
    rounds: u32,
    png: Option<PathBuf>,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        quality: Quality::High,
        size: (1920, 1080),
        frames: 300,
        rounds: 3,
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
            "--png" => o.png = Some(value.into()),
            other => bail!(
                "option « {other} » inconnue ; options : --quality, --size, --frames, --rounds, --png"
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

    /// Une cour pleine de caisses, de bidons et de voitures .
    fn new(root: PathBuf, kind: Kind) -> Result<Self> {
        let worn = kind == Kind::Worn;
        let mut g = Self {
            engine: Engine::new(20.0)?,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            root,
        };
        se_physics::install_physics3d(&mut g.engine, se_physics::Physics3dConfig::default())?;
        if worn {
            se_wear::install_wear(&mut g.engine);
        }
        let ground = json!({"components": {
            "Name": "sol", "Model3d": {"model": "@plan"},
            "Material3d": {"base_color": [0.22, 0.21, 0.19, 1.0], "roughness": 0.9},
            "Transform3d": {"scale": [300, 1, 300]},
            "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.05, 0.5]}}, "offset": [0, -0.05, 0]},
            "RealMaterial": {"material": "aluminium"}
        }});
        g.call("create_entity", ground)?;
        g.call("set_time_of_day", json!({"hour": 15, "day_length": 0}))?;
        let mut ids = Vec::new();
        for i in 0..CRATES {
            // Rangs de part et d'autre d'une allée, du plus près au plus loin.
            let (row, column) = ((i / 18) as f32, (i % 18) as f32 - 8.5);
            let side = if column < 0.0 { -1.0 } else { 1.0 };
            let size = 0.7 + 0.1 * ((i * 7) % 6) as f32;
            let at = [column * 1.5 + side * 2.0, size * 0.5, -3.0 - 1.9 * row];
            let made = g.call(
                "create_entity",
                json!({"components": {
                    "Name": format!("caisse {i}"), "Model3d": {"model": "@cube"},
                    "Transform3d": {"translation": at, "scale": [size, size, size]},
                    "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}},
                    "RigidBody3d": {"kind": "fixed"}
                }}),
            )?["id"]
                .clone();
            let material = ["acier", "wood_oak_white_white", "aluminium", "copper"][i % 4];
            g.call("matter_apply", json!({"id": made, "material": material}))?;
            ids.push(made);
        }
        for i in 0..SLIDING {
            let made = g.call(
                "create_entity",
                json!({"components": {
                    "Name": format!("glisseuse {i}"), "Model3d": {"model": "@cube"},
                    "Transform3d": {"translation": [(i % 6) as f32 * 0.8 - 2.0, 0.3, 4.0 - 1.2 * (i / 6) as f32], "scale": [0.5, 0.5, 0.5]},
                    "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "density": 2000},
                    "RigidBody3d": {"kind": "dynamic", "velocity": [0, 0, -3]},
                    "RealMaterial": {"material": "steel"}
                }}),
            )?["id"]
                .clone();
            ids.push(made);
        }
        for i in 0..CARS {
            let (side, row) = (if i % 2 == 0 { -1.0 } else { 1.0 }, (i / 2) as f32);
            let car = g.call(
                "vehicle_spawn",
                json!({"preset": "berline", "position": [side * 22.0, 0, 2.0 - 6.0 * row], "yaw": 90}),
            )?["id"]
                .clone();
            ids.push(car);
        }
        if worn {
            g.call(
                "wear_age",
                json!({"ids": ids, "text": "vieille, rayée, abandonnée depuis dix ans en ville"}),
            )?;
            g.call(
                "wear_dirty",
                json!({"ids": ids, "with": "mud", "amount": 150}),
            )?;
            // Une journée de jeu en vingt minutes.
            let clock = YearClock {
                seconds_per_day: 1200.0,
                ..YearClock::default()
            };
            let world = &mut g.engine.world;
            for mut e in world.query::<&mut se_ecs::Environment>().iter_mut(world) {
                e.year = Some(clock);
            }
        }
        g.engine.run_ticks(5);
        if kind == Kind::Matte {
            let world = &mut g.engine.world;
            for mut m in world.query::<&mut Material3d>().iter_mut(world) {
                m.metallic = 0.0;
                m.roughness = 0.9;
            }
        }
        Ok(g)
    }

    /// Octets d'un objet usé dans une sauvegarde : le plus lourd, et la moyenne.
    fn weight(&mut self) -> Result<(usize, usize)> {
        let world = &mut self.engine.world;
        let sizes = world
            .query::<&Wear>()
            .iter(world)
            .map(|w| Ok(serde_json::to_string(w)?.len()))
            .collect::<Result<Vec<usize>>>()?;
        let sum: usize = sizes.iter().sum();
        Ok((
            sizes.iter().copied().max().unwrap_or(0),
            sum / sizes.len().max(1),
        ))
    }
}

/// Temps moyens (ms) d'une version de la scène.
struct Spent {
    gpu: f64,
    cpu: f64,
    /// Un tick du jeu, et la part de l'usure.
    tick: f64,
    wear: f64,
    /// Octets par objet dans une sauvegarde.
    weight: (usize, usize),
    passes: BTreeMap<String, f64>,
}

fn measure(o: &Options, renderer: &mut OffscreenRenderer, kind: Kind) -> Result<Spent> {
    let root = std::env::temp_dir().join("se-banc-usure");
    std::fs::create_dir_all(&root)?;
    let mut game = Game::new(root.clone(), kind)?;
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
        wear: 0.0,
        weight: game.weight()?,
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
                out.wear += (game.engine.world)
                    .get_resource::<se_wear::system::Wearing>()
                    .map_or(0.0, |w| f64::from(w.report.ms));
            }
        }
        let world = &mut game.engine.world;
        // Un pas lent dans l'allée.
        aim(
            world,
            camera,
            Vec3::new(0.0, 1.7, 7.0 - 0.01 * frame as f32),
        );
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
            std::fs::write(dir.join(format!("{}.png", kind.name())), image.to_png()?)?;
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
    out.wear /= f64::from(ticks.max(1));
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
        "{}, {}x{}, {}, {} fois {} images",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality.name(),
        o.rounds,
        o.frames
    );
    let mut gaps: Vec<f64> = Vec::new();
    let mut shiny: Vec<f64> = Vec::new();
    let mut passes: BTreeMap<String, f64> = BTreeMap::new();
    for round in 0..o.rounds {
        // Chacune passe la première à son tour.
        let mut spent = BTreeMap::new();
        for k in 0..Kind::ALL.len() {
            let kind = Kind::ALL[(k + round as usize) % Kind::ALL.len()];
            spent.insert(kind.name(), measure(&o, &mut renderer, kind)?);
        }
        println!("passage {}", round + 1);
        for (name, s) in &spent {
            println!(
                "  {name:<5} GPU {:.2} ms, CPU {:.2} ms, tick {:.3} ms dont usure {:.4} ; {} octets au plus, {} en moyenne",
                s.gpu, s.cpu, s.tick, s.wear, s.weight.0, s.weight.1
            );
        }
        let [new, matte, worn] = Kind::ALL.map(|k| &spent[k.name()]);
        gaps.push(worn.gpu - matte.gpu);
        shiny.push(worn.gpu - new.gpu);
        for (name, ms) in &worn.passes {
            let before = matte.passes.get(name).copied().unwrap_or_default();
            *passes.entry(name.clone()).or_default() += (ms - before) / f64::from(o.rounds);
        }
    }
    for (what, gaps) in [
        ("usure, à éclat égal", &mut gaps),
        ("face à des objets neufs et brillants", &mut shiny),
    ] {
        gaps.sort_unstable_by(f64::total_cmp);
        println!(
            "{what} : {:+.3} ms par image (médiane de {} passages, de {:+.3} à {:+.3})",
            gaps[gaps.len() / 2],
            gaps.len(),
            gaps[0],
            gaps[gaps.len() - 1]
        );
    }
    let mut passes: Vec<_> = passes.into_iter().collect();
    passes.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    for (name, ms) in passes.iter().filter(|p| p.1.abs() > 0.005) {
        println!("  {ms:+7.3} ms  {name}");
    }
    Ok(())
}
