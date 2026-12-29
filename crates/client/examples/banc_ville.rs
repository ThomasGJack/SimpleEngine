//! Budget commun (phase 184) : une ville sous la pluie, avec sa foule, sa circulation et des
//! incendies. Chaque système passe à son tour au double, et la cadence ne doit pas y perdre plus
//! de 5 %.
//!
//! ```text
//! cargo run --release -p client --example banc_ville -- [--size 1920x1080] [--quality high]
//!     [--seconds 8] [--budget 16.6] [--settle 6] [--png dossier]
//! ```
//!
//! La ville est d'abord mesurée sans budget : son propre temps d'image devient le budget, le cas le
//! plus dur, car il ne reste aucune marge. `--budget` en donne un autre. Chaque double est ensuite
//! joué avec ce budget : temps d'image une fois la cadence retrouvée (`--settle` secondes au plus),
//! durée du retour sous le budget, et ce que le moteur a allégé en échange.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use client::detail_budget::follow;
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_detail::{Detail, DetailSettings};
use se_ecs::entity::Entity;
use se_ecs::{Animator, Camera3d, Model3d, Name, SmokeFire, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_nav::NavAgent;
use se_populate::{
    City, CityParams, TrafficCar, TrafficNetwork, TrafficParams, TrafficSim, install_traffic,
};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::{Value, json};

/// Images par seconde simulées, et par tick du jeu.
const FPS: u32 = 60;
const PER_TICK: u32 = 3;
/// Images jouées avant de mesurer : modèles, shaders, pluie installée.
const WARMUP: u32 = 90;
const READY: u32 = 5;
/// Côté de la ville (m).
const SIDE: f32 = 300.0;
/// Systèmes doublés tour à tour, et combien de chacun (la pluie en mm/h).
const SYSTEMS: [(&str, u32); 4] = [
    ("foule", 1500),
    // Le double doit tenir dans les rues, qui en acceptent environ 750.
    ("voitures", 350),
    ("pluie", 50),
    ("incendies", 4),
];
/// Perte de cadence admise (%).
const LOST: f64 = 5.0;
/// Images de la moyenne qui dit si le budget est tenu, et dépassement admis : celui que la qualité
/// automatique laisse passer.
const SMOOTH: usize = 6;
const OVER: f64 = 1.05;
type Counts = [u32; SYSTEMS.len()];

const WALKER: &str = "models/personnage_lod0.glb";
const CAR: &str = "models/vehicles/car.glb";
/// Copiés dans le dossier du banc : l'outil de ville y écrit son kit.
const ASSETS: [&str; 7] = [
    WALKER,
    "models/personnage_lod1.glb",
    "models/personnage_lod2.glb",
    "models/chapeau.glb",
    "models/sac.glb",
    CAR,
    "crowd.toml",
];

struct Options {
    size: (u32, u32),
    quality: Quality,
    seconds: u32,
    settle: u32,
    budget: Option<f32>,
    png: Option<PathBuf>,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        size: (1920, 1080),
        quality: Quality::High,
        seconds: 8,
        settle: 6,
        budget: None,
        png: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1920x1080)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--quality" => {
                o.quality = Quality::parse(&value)
                    .with_context(|| format!("qualité « {value} » inconnue"))?;
            }
            "--seconds" => o.seconds = value.parse::<u32>()?.max(1),
            "--settle" => o.settle = value.parse()?,
            "--budget" => o.budget = Some(value.parse()?),
            "--png" => o.png = Some(value.into()),
            other => bail!(
                "option « {other} » inconnue ; options : --size, --quality, --seconds, --settle, --budget, --png"
            ),
        }
    }
    Ok(o)
}

/// Dossier du banc, avec les modèles dont il se sert.
fn prepare() -> Result<PathBuf> {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let root = std::env::temp_dir().join("se-banc-ville");
    for file in ASSETS {
        let to = root.join(file);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from.join(file), &to).with_context(|| format!("copie de {file}"))?;
    }
    Ok(root)
}

/// La ville en cours de partie, et les outils qui l'ont construite.
struct Game {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    models: SceneModels,
    post: PostSettings,
    frame: u32,
}

impl Game {
    fn call(&mut self, tool: &str, args: Value) -> Result<()> {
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
        let _: Vec<ToolContent> = answer
            .blocking_recv()?
            .map_err(|e| anyhow!("{tool} : {e}"))?;
        Ok(())
    }

    fn new(o: &Options, root: &Path, counts: Counts, budget: Option<f32>) -> Result<Self> {
        let mut g = Self {
            engine: Engine::new(20.0)?,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            root: root.to_path_buf(),
            models: SceneModels::new(root.to_path_buf()),
            post: PostSettings::preset(o.quality),
            frame: 0,
        };
        let [walkers, cars, rain, fires] = counts;
        se_detail::install_detail(&mut g.engine);
        let params = CityParams {
            seed: 65,
            size: [SIDE, SIDE],
            floors: [2, 6],
            ..CityParams::default()
        };
        g.call(
            "city_generate",
            json!({ "params": params, "confirm": true }),
        )?;
        let city = City::generate(&params, &se_populate::default_kit())?;
        // Les piétons restent sur les trottoirs et traversent aux carrefours.
        for (center, half) in TrafficNetwork::from_city(&city)?.road_segments(3.0) {
            g.engine.world.spawn((
                se_nav::NavObstacle {
                    shape: se_nav::ObstacleShape::Box {
                        half_extents: [half.x, half.y],
                    },
                    height: 0.0,
                },
                Transform3d::from_xyz(center.x, 0.0, center.y),
            ));
        }
        g.call("nav_build", json!({}))?;
        g.call(
            "crowd_spawn",
            json!({
                "count": walkers, "seed": 65, "model": WALKER, "mode": "path",
                "min": [city.bounds.min.x, city.bounds.min.y],
                "max": [city.bounds.max.x, city.bounds.max.y]
            }),
        )?;
        let world = &mut g.engine.world;
        let mut walking = world.query::<(Entity, &NavAgent)>();
        let walking: Vec<_> = walking.iter(world).map(|(e, a)| (e, a.speed)).collect();
        for (k, (entity, speed)) in walking.into_iter().enumerate() {
            world.entity_mut(entity).insert(Animator {
                clip: "marche".to_owned(),
                time: (k as f32 * 0.37) % 1.0,
                speed: speed / 1.4,
                looping: true,
            });
        }
        let traffic = TrafficParams {
            seed: 65,
            cars,
            planes: 0,
            ..TrafficParams::default()
        };
        let traffic = TrafficSim::new(&city, traffic)?;
        install_traffic(&mut g.engine)?;
        let world = &mut g.engine.world;
        for index in 0..traffic.cars.len() as u32 {
            world.spawn((
                Name(format!("Voiture {index}")),
                Model3d::new(CAR),
                Transform3d::IDENTITY,
                TrafficCar { index },
            ));
        }
        world.insert_resource(traffic);
        // La caméra : le trottoir d'une rue du centre, les incendies au bout de la rue.
        let (x, z) = street(world);
        for i in 0..fires {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            world.spawn((
                Name(format!("Incendie {i}")),
                Transform3d::from_xyz(x + side * 5.0, 0.0, z + 18.0 - 9.0 * (i / 2) as f32),
                SmokeFire::fire(4000.0),
            ));
        }
        world.spawn((
            Camera3d {
                far: 2000.0,
                target: Some(Vec3::new(x - 1.0, 3.0, z - 60.0)),
                ..Camera3d::default()
            },
            Transform3d::from_xyz(x + 6.0, 1.7, z + 45.0),
        ));
        world.spawn(DetailSettings {
            frame_ms: budget,
            ..DetailSettings::default()
        });
        se_command::assign_ids(world, &g.engine.registry);
        g.call("set_time_of_day", json!({ "hour": 16.5, "day_length": 0 }))?;
        g.call(
            "set_sky",
            json!({ "stratus": 1, "cumulus": 0, "cirrus": 0, "rain": rain, "speed": 60 }),
        )?;
        // Le sol se mouille.
        g.engine.run_ticks(200);
        g.call("set_sky", json!({ "speed": 1 }))?;
        Ok(g)
    }

    /// Temps (ms) d'une image : processeur, tick compris, et carte graphique.
    fn image(
        &mut self,
        renderer: &mut OffscreenRenderer,
        o: &Options,
        shot: Option<&Path>,
    ) -> Result<(f64, f64)> {
        let start = Instant::now();
        if self.frame.is_multiple_of(PER_TICK) {
            self.engine.run_ticks(1);
        }
        let time = self.frame as f32 / FPS as f32;
        self.frame += 1;
        // Comme dans la fenêtre du jeu : la mesure de l'image d'avant règle celle-ci.
        let last = renderer.renderer_3d()?.profile();
        follow(&mut self.engine.world, &mut self.post, last);
        let post = &self.post;
        let image = with_offscreen_frame(
            renderer,
            o.size,
            &mut self.engine,
            &mut self.models,
            |r, f| {
                let mut f = f.clone();
                f.post = post.clone();
                f.time = time;
                if shot.is_some() {
                    return r.render_3d(&f).map(Some);
                }
                r.draw_3d(&f)?;
                Ok::<_, RenderError>(None)
            },
        )?;
        let cpu = start.elapsed().as_secs_f64() * 1e3;
        renderer.gpu().wait_idle()?;
        if let (Some(image), Some(path)) = (image, shot) {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, image.to_png()?)?;
        }
        let gpu = f64::from(renderer.renderer_3d()?.profile().gpu_ms);
        Ok((cpu, gpu))
    }
}

/// Croisement le plus près du centre.
fn street(world: &se_ecs::world::World) -> (f32, f32) {
    let near = |streets: &[se_populate::Street]| {
        let centers = streets.iter().map(|s| s.center);
        centers
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or_default()
    };
    world.get_resource::<TrafficSim>().map_or((0.0, 0.0), |s| {
        (near(&s.network.north_south), near(&s.network.east_west))
    })
}

struct Played {
    cpu: f64,
    gpu: f64,
    /// Temps moyen d'une image, processeur et carte côte à côte.
    image: f64,
    /// Temps avant de tenir le budget pour de bon (s) ; absent s'il ne l'est jamais.
    settled: Option<f64>,
    /// Ce qui a été allégé, avec l'erreur rendue en échange.
    eased: Vec<String>,
}

fn play(
    renderer: &mut OffscreenRenderer,
    o: &Options,
    root: &Path,
    (name, counts): (&str, Counts),
    budget: Option<f32>,
) -> Result<Played> {
    let mut game = Game::new(o, root, counts, budget)?;
    // Les shaders se préparent à côté du jeu, certains à la première image qui s'en sert : pluie et
    // feu manqueraient à la mesure si elle ne les attendait pas.
    for image in 0..WARMUP {
        game.image(renderer, o, None)?;
        if image % READY == 0 {
            renderer.renderer_3d()?.finish_pipelines();
        }
    }
    let settle = budget.map_or(0, |_| o.settle * FPS);
    let mut times = Vec::new();
    for _ in 0..settle + o.seconds * FPS {
        times.push(game.image(renderer, o, None)?);
    }
    let last = &times[settle as usize..];
    let mean =
        |of: &dyn Fn(&(f64, f64)) -> f64| last.iter().map(of).sum::<f64>() / last.len() as f64;
    // Un tick tombe sur une image sur trois : la moyenne en couvre toujours deux.
    let settled = budget.and_then(|budget| {
        let held = |w: &[(f64, f64)]| {
            let part = |of: fn(&(f64, f64)) -> f64| w.iter().map(of).sum::<f64>() / w.len() as f64;
            part(|t| t.0).max(part(|t| t.1)) <= f64::from(budget) * OVER
        };
        let late = times.windows(SMOOTH).rposition(|w| !held(w));
        let from = late.map_or(0, |i| i + SMOOTH);
        (from < times.len()).then(|| from as f64 / f64::from(FPS))
    });
    let mut eased = Vec::new();
    if let Some(detail) = game.engine.world.get_resource::<Detail>() {
        eased.extend(detail.report().systems.into_iter().filter_map(|s| s.eased));
        for other in detail.others() {
            if let Some(what) = &other.eased {
                eased.push(format!("{} : {what}", other.label));
            }
        }
    }
    if let Some(dir) = &o.png {
        game.image(renderer, o, Some(&dir.join(format!("ville-{name}.png"))))?;
    }
    Ok(Played {
        cpu: mean(&|t| t.0),
        gpu: mean(&|t| t.1),
        image: mean(&|t| t.0).max(mean(&|t| t.1)),
        settled,
        eased,
    })
}

fn say(name: &str, p: &Played) {
    println!(
        "{name:<22} {:6.2} ms par image (processeur {:.2}, carte {:.2})",
        p.image, p.cpu, p.gpu
    );
}

fn main() -> Result<()> {
    let o = parse()?;
    let root = prepare()?;
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, qualité {}, {} fils",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality.name(),
        se_core::worker_threads()
    );
    let all = SYSTEMS.map(|(_, n)| n);
    let list: Vec<_> = SYSTEMS.iter().map(|(s, n)| format!("{s} {n}")).collect();
    println!("ville : {}", list.join(", "));
    // Un passage pour rien : le premier paie des préparatifs que les suivants n'ont plus.
    play(&mut renderer, &o, &root, ("libre", all), None)?;
    let free = play(&mut renderer, &o, &root, ("libre", all), None)?;
    say("sans budget", &free);
    let budget = o.budget.unwrap_or(free.image as f32);
    println!("budget : {budget:.2} ms par image");
    let base = play(&mut renderer, &o, &root, ("budget", all), Some(budget))?;
    say("avec budget", &base);
    // Une image plus courte que le budget attend la suivante : la cadence est celle du budget.
    let pace = |p: &Played| p.image.max(f64::from(budget));
    let mut worst = 0.0_f64;
    for (k, (name, _)) in SYSTEMS.into_iter().enumerate() {
        let mut counts = all;
        counts[k] *= 2;
        let raw = play(&mut renderer, &o, &root, (name, counts), None)?;
        let held = play(
            &mut renderer,
            &o,
            &root,
            (&format!("{name}-budget"), counts),
            Some(budget),
        )?;
        say(&format!("{name} en double"), &held);
        let lost = 100.0 * (1.0 - pace(&base) / pace(&held));
        worst = worst.max(lost);
        println!(
            "    cadence perdue : {lost:.1} % (sans budget : {:.1} %) ; budget tenu {}",
            100.0 * (1.0 - free.image / raw.image),
            held.settled.map_or_else(
                || "jamais pour de bon".to_owned(),
                |s| format!("après {s:.2} s")
            )
        );
        if held.eased.is_empty() {
            println!("    rien d'allégé");
        }
        for line in &held.eased {
            println!("    allégé, {line}");
        }
    }
    println!(
        "au pire {worst:.1} % de cadence perdue (but : {LOST:.0} %) : {}",
        if worst <= LOST { "tenu" } else { "PAS TENU" }
    );
    Ok(())
}
