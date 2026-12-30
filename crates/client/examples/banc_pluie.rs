//! Coût de la pluie (phase 194) : la même route, sous le même ciel gris, sèche puis sous
//! l'averse, avec ses flaques, ses vitres mouillées et les gerbes de six voitures qui roulent.
//!
//! ```text
//! cargo run --release -p client --example banc_pluie -- [--quality high] [--size 1920x1080]
//!     [--frames 300] [--rounds 3] [--rain 20] [--png dossier] [--objects 1900]
//!     [--without gerbes,gouttes]
//! ```
//!
//! `--objects` ajoute autant de petits objets cachés sous la route : les rayons les rangent aussi.
//!
//! `--without` retire un morceau de l'averse, pour savoir ce qu'il coûte : `gerbes` (eau des
//! roues), `gouttes` (gouttes et éclaboussures), `rideaux` (pluie lointaine sous les nuages),
//! `flaques` (l'eau des creux et ses ronds ; le sol reste mouillé), `reflets` (reflets tracés, au sec comme sous la pluie).
//!
//! Sec et mouillé alternent, pour qu'une carte qui chauffe ou change de fréquence ne fausse pas
//! l'écart. Critère de la phase : moins de 1 ms de plus en « haute » 1080p sur le PC fixe.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{Mat4, Vec3};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::prelude::{Entity, With};
use se_ecs::{Camera3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{ModelInstance, OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::{Value, json};

/// Images avant la mesure.
const WARMUP: u32 = 90;
/// Images par tick du jeu (60 images par seconde).
const PER_TICK: u32 = 3;
const CARS: usize = 6;
/// Place (Z, en m) de la dernière voiture au début de la mesure ; la file avance vers −Z.
const START: f32 = 40.0;

struct Options {
    quality: Quality,
    size: (u32, u32),
    frames: u32,
    rounds: u32,
    rain: f32,
    png: Option<PathBuf>,
    without: Vec<String>,
    objects: u16,
}

/// Morceaux que `--without` sait retirer.
const PARTS: [&str; 5] = ["gerbes", "gouttes", "rideaux", "flaques", "reflets"];

impl Options {
    fn lacks(&self, part: &str) -> bool {
        self.without.iter().any(|w| w == part)
    }
}

fn parse() -> Result<Options> {
    let mut o = Options {
        quality: Quality::High,
        size: (1920, 1080),
        frames: 300,
        rounds: 3,
        rain: 20.0,
        png: None,
        without: Vec::new(),
        objects: 0,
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
            "--objects" => o.objects = value.parse()?,
            "--png" => o.png = Some(value.into()),
            "--without" => {
                o.without = value.split(',').map(str::to_owned).collect();
                if let Some(bad) = o.without.iter().find(|w| !PARTS.contains(&w.as_str())) {
                    bail!(
                        "« {bad} » inconnu ; --without retire : {}",
                        PARTS.join(", ")
                    );
                }
            }
            other => bail!(
                "option « {other} » inconnue ; options : --quality, --size, --frames, --rounds, --rain, --png, --objects, --without"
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
        place("sol".into(), "@plan", [0.0; 3], [3000.0, 1.0, 3000.0], road)?;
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
        // Sur le mouillé, elles prennent moins vite leur élan : la mesure part du même endroit.
        for _ in 0..400 {
            if g.last_car().z < START {
                break;
            }
            g.engine.run_ticks(1);
        }
        Ok(g)
    }

    /// Place de la dernière voiture de la file.
    fn last_car(&mut self) -> Vec3 {
        let world = &mut self.engine.world;
        world
            .query_filtered::<&Transform3d, With<se_vehicle::Vehicle>>()
            .iter(world)
            .map(|t| t.translation)
            .max_by(|a, b| a.z.total_cmp(&b.z))
            .unwrap_or(Vec3::ZERO)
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

fn measure(o: &Options, renderer: &mut OffscreenRenderer, rain: f32) -> Result<Spent> {
    let name = if rain > 0.0 { "pluie" } else { "sec" };
    let root = std::env::temp_dir().join("se-banc-pluie");
    std::fs::create_dir_all(&root)?;
    let mut game = Game::new(root.clone(), rain)?;
    let mut post = PostSettings::preset(o.quality);
    if o.lacks("reflets") {
        post.ray_tracing.reflections = false;
        post.ssr.enabled = false;
    }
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
        // Derrière la dernière voiture, dans sa brume.
        let last = game.last_car();
        aim(
            &mut game.engine.world,
            camera,
            last + Vec3::new(1.0, 1.6, 9.0),
        );
        let shot = o.png.as_ref().filter(|_| frame + 1 == WARMUP + o.frames);
        let time = frame as f32 / 60.0;
        let image =
            with_offscreen_frame(renderer, o.size, &mut game.engine, &mut models, |r, f| {
                let mut all = f.instances.to_vec();
                if let Some(first) = f.instances.first() {
                    all.extend((0..o.objects).map(|i| ModelInstance {
                        transform: Mat4::from_translation(Vec3::new(
                            f32::from(i % 50),
                            -30.0,
                            f32::from(i / 50),
                        )) * Mat4::from_scale(Vec3::splat(0.01)),
                        ..*first
                    }));
                }
                let mut f = f.clone();
                f.instances = &all;
                f.post = post.clone();
                f.time = time;
                let mut clouds = f.clouds.cloned();
                if let Some(clouds) = &mut clouds {
                    if o.lacks("gerbes") {
                        clouds.water.wheels.clear();
                    }
                    if o.lacks("flaques") {
                        clouds.water.tiles.clear();
                        (clouds.water.pond, clouds.water.rings) = (-100.0, 0.0);
                    }
                    if o.lacks("rideaux") {
                        clouds.stratus.rain = 0.0;
                        clouds.raining = false;
                    }
                }
                f.clouds = clouds.as_ref();
                if o.lacks("gouttes")
                    && let Some(sky) = &mut f.sky
                {
                    (sky.rain_rate, sky.precipitation) = (0.0, 0.0);
                }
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
            for stage in &profile.cpu_stages {
                let name = format!("CPU : {}", stage.name);
                *out.passes.entry(name).or_default() += f64::from(stage.ms);
            }
        }
    }
    let n = f64::from(o.frames);
    let rays = renderer.renderer_3d()?.ray_tracing_stats();
    println!(
        "  {name} : dernière voiture à {:.0} m, {} objets pour les rayons, structures refaites {:?} fois",
        game.last_car().z,
        rays.instances,
        rays.rebuilds
    );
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
    // En « ultra », le programme de lumière taillé à la scène dès la première image, comme pour un
    // joueur dont la partie a commencé.
    renderer.renderer_3d()?.fit_light_now = true;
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
    // Par passe : au sec, puis sous la pluie.
    let mut passes: BTreeMap<String, [f64; 2]> = BTreeMap::new();
    for round in 0..o.rounds {
        // Une fois sur deux dans l'autre ordre.
        let wet_first = round % 2 == 1;
        let first = measure(&o, &mut renderer, if wet_first { o.rain } else { 0.0 })?;
        let second = measure(&o, &mut renderer, if wet_first { 0.0 } else { o.rain })?;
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
        for (k, spent) in [&dry, &wet].into_iter().enumerate() {
            for (name, ms) in &spent.passes {
                passes.entry(name.clone()).or_default()[k] += ms / f64::from(o.rounds);
            }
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
    let gap = |p: &[f64; 2]| p[1] - p[0];
    passes.sort_by(|a, b| gap(&b.1).abs().total_cmp(&gap(&a.1).abs()));
    for (name, p) in passes.iter().filter(|p| p.1[0].max(p.1[1]) > 0.005) {
        println!(
            "  {:+7.3} ms  ({:.3} au sec, {:.3} mouillé)  {name}",
            gap(p),
            p[0],
            p[1]
        );
    }
    Ok(())
}
