//! Tout à la fois (phase 184) : personnages en chute, voitures, liquides versés, tissu, feu et
//! objets mous, sans fenêtre sauf `surge` et `image`.
//!
//! ```text
//! cargo run --release -p client --example banc_scene -- [--size 1920x1080] [--quality high]
//!     [--seconds 8] [--mode cost|double|surge|image|levels|camera|sway|tick] [--budget 16.6] [--png dossier]
//!     [--beside 4] [--without tissus,chair] [--repeat 8] [--present vsync|fast|immediate] [--latency 1|2|3]
//! ```
//!
//! `--repeat` : en mode `surge`, ne double que toute la scène, autant de fois. L'image la plus longue
//! varie du simple au double d'une fois à l'autre : une seule ne dit rien.
//!
//! `--present` et `--latency` : façon de montrer les images (`surge` et `image`), et combien peuvent
//! attendre leur tour. Pour savoir si une image longue vient du moteur ou de l'affichage. Autour de
//! chaque image longue, le banc donne le travail et les pauses de la carte : un long travail accuse
//! l'image (ou un autre programme qui prend la carte), une longue pause accuse ce qui l'alimente ou
//! la montre.
//!
//! `--without` retire des systèmes en mode `camera` ou `sway` (`--without tissus,chair`), pour
//! trouver d'où vient un écart.
//!
//! `--beside` réserve des fils aux liquides, calculés à côté du jeu (0 : ceux du jeu ;
//! sans cette option, comme dans un jeu).
//!
//! - `cost` : la scène entière, puis sans chaque système : la différence est son prix ; puis sans
//!   aucun de ceux qui se servent du détail variable, qui doivent tenir ensemble en 4 ms ;
//! - `double` : chaque système à son tour en double, et ce que la cadence y perd ;
//! - `surge` : toute la scène double d'un coup en pleine partie, sous le budget donné ou, sans lui,
//!   celui qu'elle tenait juste avant : durée du retour sous le budget et image la plus longue. Dans
//!   une vraie fenêtre, en temps réel, avec le rendu sur son propre fil comme dans un jeu ;
//! - `image` : la même fenêtre sans budget ni double : ce que coûte une image, passe par passe, et
//!   les images refusées par la carte. Pour comparer deux versions du moteur ;
//! - `levels` : la scène à chaque palier de la qualité automatique : ce que la carte y gagne, et les
//!   passes qui coûtent encore ;
//! - `camera` : la caméra s'approche puis recule ; chaque image est comparée à celle du calcul
//!   complet, et chaque passage d'une image à la suivante au même passage du calcul complet ;
//! - `sway` : le même trajet, calcul complet des deux côtés, mais objets mous, tissus et liquides
//!   posés un dixième de millimètre plus loin d'un côté : l'écart que la scène se fait à elle-même,
//!   sous lequel celui du détail variable ne veut rien dire ;
//! - `tick` : le processeur seul, sans carte graphique : durée d'un tick, avec et sans chacun.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::detail_budget::follow;
use client::frame_blend::{Picture, Shown};
use client::render_thread::{DisplayClock, run_beside};
use client::view3d::{SceneModels, render_window_kept, with_offscreen_frame};
use glam::{DVec3, Vec2, Vec3};
use se_anim::flesh::Flesh;
use se_anim::{ActiveRagdoll, ReferenceFall};
use se_command::EntityId;
use se_core::{Engine, TickProfile};
use se_destruction::SoftBody;
use se_detail::{Detail, DetailSettings, Pool};
use se_ecs::prelude::{Or, With};
use se_ecs::world::World;
use se_ecs::{
    Camera3d, DirectionalLight, LiquidSource, Model3d, RenderQuality, RenderSettings, SmokeFire,
    Transform3d, WindCloth,
};
use se_liquid::{LiquidDetail, LiquidEye};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer, Physics3dConfig};
use se_render::{
    FrameStatus, GpuImage, ImageData, OffscreenRenderer, PostSettings, PresentChoice, Quality,
    RenderError, RenderProfile, WindowRenderer,
};
use se_vehicle::{
    GroundResource, RealCarParams, SimpleGround, Vehicle, VehicleAi, VehicleHull, VehicleParams,
    initial_state,
};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId, WindowLevel};

/// Images par seconde simulées, et images jouées avant de mesurer.
const FPS: u32 = 60;
const WARMUP: u32 = 60;
/// Images de la caméra avant que le rendu ait son passé.
const SETTLED: u32 = FPS / 2;
/// Systèmes de la scène, et combien de chacun. La chair est celle des premiers personnages.
const SYSTEMS: [(&str, u32); 7] = [
    ("personnages", 10),
    ("voitures", 10),
    ("liquides", 2),
    ("tissus", 4),
    ("feux", 2),
    ("objets mous", 8),
    ("chair", 10),
];
const PEOPLE: usize = 0;
const FLESH: usize = 6;
/// Ceux qui se servent du détail variable et se retirent sans toucher au reste de l'image. Les
/// roues s'en servent aussi : leur prix est dans le tick des voitures.
const SHARED: [usize; 4] = [2, 3, 5, FLESH];
type Counts = [u32; SYSTEMS.len()];

#[derive(Clone)]
struct Options {
    size: (u32, u32),
    quality: Quality,
    seconds: u32,
    mode: String,
    budget: Option<f32>,
    png: Option<PathBuf>,
    /// Systèmes retirés de la scène (`camera` et `sway`), séparés par des virgules.
    without: String,
    repeat: u32,
    present: PresentChoice,
    latency: u32,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        size: (1920, 1080),
        quality: Quality::High,
        seconds: 8,
        mode: "cost".to_owned(),
        budget: None,
        png: None,
        without: String::new(),
        repeat: 0,
        present: PresentChoice::Immediate,
        latency: 2,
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
            "--mode" => o.mode = value,
            "--budget" => o.budget = Some(value.parse()?),
            "--png" => o.png = Some(value.into()),
            "--without" => o.without = value,
            "--repeat" => o.repeat = value.parse()?,
            "--present" => {
                o.present = PresentChoice::parse(&value)
                    .with_context(|| format!("affichage « {value} » inconnu"))?;
            }
            "--latency" => o.latency = value.parse::<u32>()?.clamp(1, 3),
            "--beside" => se_core::set_beside_threads(value.parse()?),
            other => bail!(
                "option « {other} » inconnue ; options : --size, --quality, --seconds, --mode, --budget, --png, --beside, --without, --repeat, --present, --latency"
            ),
        }
    }
    Ok(o)
}

fn cube(at: Vec3, size: Vec3) -> (Transform3d, Model3d, Collider3d) {
    let mut place = Transform3d::from_xyz(at.x, at.y, at.z);
    place.scale = size;
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::splat(0.5),
    };
    (
        place,
        Model3d::new("models/building/cube.glb"),
        Collider3d::new(shape).in_layer(CollisionLayer::Terrain),
    )
}

fn scene(
    counts: &Counts,
    assets: &std::path::Path,
    settings: DetailSettings,
    quality: RenderQuality,
) -> Result<Engine> {
    let mut engine = Engine::new(20.0)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_destruction::register_destruction_components(&mut engine.registry)?;
    se_nav::install_nav(&mut engine)?;
    se_vehicle::install(&mut engine)?;
    se_liquid::install_liquids(&mut engine);
    se_wind::install_wind(&mut engine);
    se_destruction::install_physics_with_destruction(&mut engine, Physics3dConfig::default());
    se_anim::install_anim(&mut engine, assets.to_path_buf(), true)?;
    se_detail::install_detail(&mut engine);
    let world = &mut engine.world;
    // Sinon la finesse des liquides suivrait la carte détectée, pas la qualité demandée.
    world.spawn(RenderSettings {
        quality: Some(quality),
        ..RenderSettings::default()
    });
    world.insert_resource(LiquidDetail::default());
    world.spawn(settings);
    world.insert_resource(GroundResource::new(SimpleGround::flat()));
    world.spawn(cube(
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(120.0, 0.2, 120.0),
    ));
    world.spawn(DirectionalLight {
        direction: Vec3::new(-0.5, -1.0, -0.4),
        ..DirectionalLight::default()
    });
    fill(world, &[0; SYSTEMS.len()], counts)?;
    world.spawn((Camera3d::default(), Transform3d::default()));
    aim(&mut engine, NEAR);
    Ok(engine)
}

/// Pose ce qui manque pour passer de `from` à `to` de chaque système.
fn fill(world: &mut World, from: &Counts, to: &Counts) -> Result<()> {
    let [people, cars, pours, cloths, fires, softs, _] =
        std::array::from_fn(|k| from[k]..to[k].max(from[k]));
    let flesh = to[FLESH];
    let mut id = 100 + u64::from(from.iter().sum::<u32>());
    let mut next = || {
        id += 1;
        EntityId(id)
    };
    let row = |i: u32, wide: u32, gap: f32| {
        Vec3::new(
            ((i % wide) as f32 - (wide - 1) as f32 * 0.5) * gap,
            0.0,
            -((i / wide) as f32) * gap,
        )
    };
    let fall = ReferenceFall::Flat.scene();
    for i in people {
        let set = fall.staged(row(i, 5, 2.2).as_dvec3(), i as f32 * 67.0, "", None)?;
        let mut body = world.spawn((
            next(),
            set.transform,
            Model3d::new("models/corps_reference.glb"),
            ActiveRagdoll {
                launch: Some(set.launch),
                down_time: 1e6,
                ..ActiveRagdoll::default()
            },
        ));
        // Sans composant, un corps humain a sa chair : il faut la cacher pour la retirer.
        body.insert(Flesh {
            shown: i < flesh,
            ..Flesh::default()
        });
    }
    let params =
        VehicleParams::RealCar(RealCarParams::preset("berline").map_err(anyhow::Error::msg)?);
    for i in cars {
        let at = Vec2::new(row(i, 10, 5.0).x, -22.0 + row(i, 10, 8.0).z);
        let state = initial_state(&params, &SimpleGround::flat(), at, None, 0.0);
        let mut vehicle = Vehicle::new(params.kind());
        vehicle.params = params.clone();
        world.spawn((
            next(),
            vehicle,
            state,
            Transform3d::from_xyz(at.x, state.position.y, at.y),
            VehicleHull::of_params(&params),
            Model3d::new("models/vehicles/berline.glb"),
            VehicleAi::new(i.into(), Vec2::new(-50.0, -55.0), Vec2::new(50.0, -14.0)),
        ));
    }
    for i in pours {
        let at = row(i, 4, 0.5) + Vec3::new(0.0, 0.5, 3.0);
        world.spawn(cube(at - Vec3::Y * 0.3, Vec3::new(0.4, 0.4, 0.4)));
        let radius = 0.01;
        let rate = 6e-5;
        world.spawn((
            next(),
            Transform3d::from_xyz(at.x, at.y + 0.25, at.z),
            LiquidSource {
                jet: Some([0.0, -rate / (std::f32::consts::PI * radius * radius), 0.0]),
                liquid: Some(if i % 2 == 0 { "water" } else { "honey" }.to_owned()),
                radius,
                ..LiquidSource::new(rate)
            },
        ));
    }
    for i in cloths {
        let at = row(i, 8, 1.8) + Vec3::new(0.0, 3.0, -9.0);
        world.spawn((
            next(),
            Transform3d::from_xyz(at.x, at.y, at.z),
            WindCloth::default(),
        ));
    }
    for i in fires {
        let at = row(i, 4, 3.0) + Vec3::new(7.5, 0.0, -4.0);
        world.spawn((
            next(),
            Transform3d::from_xyz(at.x, at.y, at.z),
            SmokeFire::fire(100.0),
        ));
    }
    for i in softs {
        let at = row(i, 4, 1.0) + Vec3::new(-7.0, 1.5 + i as f32 * 0.1, -1.0);
        world.spawn((
            next(),
            Transform3d::from_xyz(at.x, at.y, at.z),
            SoftBody {
                young: Some(0.1),
                density: Some(100.0),
                damping: 0.3,
                ..SoftBody::new(ColliderShape3d::Sphere { radius: 0.3 })
            },
        ));
    }
    Ok(())
}

/// Recul de la caméra dans les mesures de coût.
const NEAR: f32 = 0.12;

/// Place de la caméra, du plus près (0) au plus loin (1).
fn view(away: f32) -> DVec3 {
    DVec3::new(
        0.0,
        f64::from(1.6 + away * 8.0),
        f64::from(4.5 + away * 40.0),
    )
}

/// Caméra du plus près (0) au plus loin (1).
fn aim(engine: &mut Engine, away: f32) {
    let world = &mut engine.world;
    let mut query = world.query_filtered::<&mut Transform3d, With<Camera3d>>();
    for mut eye in query.iter_mut(world) {
        *eye = Transform3d::at(view(away));
        eye.rotation = Vec3::new(-12.0, 0.0, 0.0);
    }
}

/// Écarte d'un rien ce que le détail variable simule.
fn nudge(engine: &mut Engine) {
    /// Un centième de pixel au plus près de la caméra, en 640x360.
    const BY: f32 = 1e-4;
    type Eased = Or<(With<SoftBody>, With<WindCloth>, With<LiquidSource>)>;
    let world = &mut engine.world;
    let mut query = world.query_filtered::<&mut Transform3d, Eased>();
    for mut at in query.iter_mut(world) {
        at.translate(Vec3::X * BY);
    }
}

/// Une partie en cours.
struct Game {
    engine: Engine,
    models: SceneModels,
    post: PostSettings,
    frame: u32,
    /// Tout au plus fin.
    whole: bool,
    /// Palier de la qualité automatique, imposé (mode `levels`).
    level: u8,
}

fn asked(quality: Quality) -> RenderQuality {
    match quality {
        Quality::Low => RenderQuality::Low,
        Quality::Medium => RenderQuality::Medium,
        Quality::High => RenderQuality::High,
        Quality::Ultra => RenderQuality::Ultra,
    }
}

impl Game {
    fn new(o: &Options, counts: &Counts, everything: bool) -> Result<Self> {
        let assets = PathBuf::from("assets");
        let settings = DetailSettings {
            everything,
            frame_ms: o.budget,
            ..DetailSettings::default()
        };
        Ok(Self {
            engine: scene(counts, &assets, settings, asked(o.quality))?,
            models: SceneModels::new(assets),
            post: PostSettings::preset(o.quality),
            frame: 0,
            whole: everything,
            level: 0,
        })
    }

    fn advance(&mut self) {
        // Le calcul complet attend chaque écoulement : son temps ne compte pas.
        let world = &mut self.engine.world;
        if self.whole
            && let Some(LiquidDetail::Full { cells, .. }) = world.get_resource().copied()
        {
            world.insert_resource(LiquidDetail::Full { cells, live: false });
        }
        let step = Duration::from_secs_f64(1.0 / f64::from(FPS));
        self.engine.advance(step);
        self.frame += 1;
    }

    fn draw(
        &mut self,
        renderer: &mut OffscreenRenderer,
        size: (u32, u32),
        read: bool,
    ) -> Result<Option<ImageData>> {
        let time = self.frame as f32 / FPS as f32;
        // Comme dans la fenêtre du jeu : la mesure de l'image d'avant règle celle-ci.
        let last = renderer.renderer_3d()?.profile();
        follow(&mut self.engine.world, &mut self.post, last);
        let (post, level) = (&self.post, self.level);
        with_offscreen_frame(
            renderer,
            size,
            &mut self.engine,
            &mut self.models,
            |r, f| {
                let mut f = f.clone();
                f.post = post.clone();
                se_render::apply_level(&mut f.post, level);
                f.time = time;
                if read {
                    return r.render_3d(&f).map(Some);
                }
                r.draw_3d(&f)?;
                Ok::<_, RenderError>(None)
            },
        )
    }
}

/// Temps d'une image (ms) : processeur (tick et préparation), dont tick, et carte graphique.
#[derive(Clone, Copy, Default)]
struct Cost {
    cpu: f64,
    tick: f64,
    gpu: f64,
}

struct Played {
    /// Temps du processeur par étape de l'image, cumulés.
    stages: Vec<(String, f64)>,
    costs: Vec<Cost>,
    shared: Vec<Shared>,
}

/// Un système du socle pendant le passage.
struct Shared {
    label: &'static str,
    pool: Pool,
    /// Coût mesuré (ms), moyen et le plus haut.
    mean: f32,
    most: f32,
    /// Tolérance la plus haute.
    tolerance: f32,
}

impl Played {
    fn stage(&self, name: &str) -> f64 {
        let found = self.stages.iter().find(|(known, _)| known == name);
        found.map_or(0.0, |(_, sum)| sum / self.costs.len().max(1) as f64)
    }

    /// Étapes de l'image que `without` paie le moins : où va le prix d'un système.
    fn dearer(&self, again: &Self, without: &Self) -> String {
        let more =
            |name: &str| f64::midpoint(self.stage(name), again.stage(name)) - without.stage(name);
        let mut all: Vec<_> = self.stages.iter().map(|(n, _)| (n, more(n))).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        let list: Vec<String> = (all.iter().take(5))
            .map(|(name, ms)| format!("{name} {ms:+.2}"))
            .collect();
        list.join(", ")
    }

    fn mean(&self, of: impl Fn(&Cost) -> f64) -> f64 {
        self.costs.iter().map(of).sum::<f64>() / self.costs.len().max(1) as f64
    }

    /// Le centième le plus lent.
    fn slow(&self, of: impl Fn(&Cost) -> f64) -> f64 {
        let mut all: Vec<f64> = self.costs.iter().map(of).collect();
        all.sort_by(f64::total_cmp);
        let at = all.len() * 99 / 100;
        all.get(at).copied().unwrap_or_default()
    }

    /// Temps d'une image quand processeur et carte travaillent côte à côte.
    fn image(&self) -> f64 {
        self.mean(|c| c.cpu).max(self.mean(|c| c.gpu))
    }
}

fn play(renderer: &mut OffscreenRenderer, o: &Options, counts: &Counts) -> Result<Played> {
    let mut game = Game::new(o, counts, false)?;
    let mut out = Played {
        stages: Vec::new(),
        costs: Vec::new(),
        shared: Vec::new(),
    };
    // Les modèles et les shaders se préparent avant que le temps ne parte.
    for _ in 0..WARMUP {
        game.draw(renderer, o.size, false)?;
    }
    renderer.gpu().wait_idle()?;
    renderer.renderer_3d()?.finish_pipelines();
    let images = o.seconds * FPS;
    for image in 0..images {
        let start = Instant::now();
        game.advance();
        let tick = start.elapsed().as_secs_f64() * 1e3;
        game.draw(renderer, o.size, false)?;
        let cpu = start.elapsed().as_secs_f64() * 1e3;
        let profile = renderer.renderer_3d()?.profile();
        // Ce qui précède le moteur de rendu : lire le monde, préparer chaque objet.
        let before = (cpu - tick - f64::from(profile.cpu_ms)).max(0.0);
        let stages = profile.cpu_stages.iter();
        let stages = stages.map(|s| (s.name.as_str(), f64::from(s.ms)));
        for (name, ms) in stages.chain([("préparation de la scène", before)]) {
            match out.stages.iter_mut().find(|(known, _)| known == name) {
                Some((_, sum)) => *sum += ms,
                None => out.stages.push((name.to_owned(), ms)),
            }
        }
        renderer.gpu().wait_idle()?;
        out.costs.push(Cost {
            cpu,
            tick,
            gpu: f64::from(renderer.renderer_3d()?.profile().gpu_ms),
        });
        if let Some(detail) = game.engine.world.get_resource::<Detail>() {
            for s in detail.report().systems {
                let part = s.measured_ms / images as f32;
                match out.shared.iter_mut().find(|k| k.label == s.label) {
                    Some(k) => {
                        k.mean += part;
                        k.most = k.most.max(s.measured_ms);
                        k.tolerance = k.tolerance.max(s.tolerance);
                    }
                    None => out.shared.push(Shared {
                        label: s.label,
                        pool: s.pool,
                        mean: part,
                        most: s.measured_ms,
                        tolerance: s.tolerance,
                    }),
                }
            }
        }
        if let Some(dir) = o.png.as_ref().filter(|_| image % FPS == FPS / 2)
            && let Some(shot) = game.draw(renderer, o.size, true)?
        {
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join(format!("scene-{image:04}.png")), shot.to_png()?)?;
        }
    }
    Ok(out)
}

fn say(name: &str, p: &Played) {
    println!(
        "{name:<26} processeur {:6.2} ms (99 % sous {:6.2}), dont tick {:5.2} ; carte {:6.2} ms (99 % sous {:6.2})",
        p.mean(|c| c.cpu),
        p.slow(|c| c.cpu),
        p.mean(|c| c.tick),
        p.mean(|c| c.gpu),
        p.slow(|c| c.gpu),
    );
}

/// Un passage pour rien : le premier paie des préparatifs que les suivants n'ont plus.
fn blank(renderer: &mut OffscreenRenderer, o: &Options) -> Result<()> {
    let short = Options {
        seconds: 1,
        png: None,
        ..o.clone()
    };
    play(renderer, &short, &SYSTEMS.map(|(_, n)| n)).map(drop)
}

fn cost(renderer: &mut OffscreenRenderer, o: &Options) -> Result<()> {
    let all = SYSTEMS.map(|(_, n)| n);
    let quiet = Options {
        png: None,
        ..o.clone()
    };
    blank(renderer, &quiet)?;
    let whole = play(renderer, o, &all)?;
    say("tout", &whole);
    for s in &whole.shared {
        // Un système du jeu ne mesure pas son temps : son coût se lit par différence, plus bas.
        let time = match s.pool {
            Pool::Game => "part du jeu, non mesuré".to_owned(),
            // Les liquides comptent un tick, les autres une image.
            Pool::Cpu => format!("{:.3} ms de processeur (au plus {:.3})", s.mean, s.most),
            Pool::Gpu => format!("{:.3} ms de carte (au plus {:.3})", s.mean, s.most),
        };
        println!(
            "    {} : {time}, erreur tolérée ×{:.2}",
            s.label, s.tolerance
        );
    }
    let mut without = Vec::new();
    for k in 0..SYSTEMS.len() {
        let mut counts = all;
        counts[k] = 0;
        without.push(play(renderer, &quiet, &counts)?);
    }
    let mut bare = all;
    for k in SHARED {
        bare[k] = 0;
    }
    let bare = play(renderer, &quiet, &bare)?;
    // La scène entière avant et après : leur différence dit ce que vaut chaque prix.
    let again = play(renderer, &quiet, &all)?;
    say("tout, à la fin", &again);
    let (mut cpu, mut gpu) = (0.0, 0.0);
    for ((name, _), without) in SYSTEMS.into_iter().zip(&without) {
        let more =
            |of: fn(&Cost) -> f64| f64::midpoint(whole.mean(of), again.mean(of)) - without.mean(of);
        let (c, t, g) = (more(|c| c.cpu), more(|c| c.tick), more(|c| c.gpu));
        (cpu, gpu) = (cpu + c, gpu + g);
        println!(
            "    {name:<12} coûtent {c:+6.2} ms de processeur (dont tick {t:+5.2}), {g:+6.2} ms de carte par image"
        );
        println!("        hors tick : {}", whole.dearer(&again, without));
    }
    println!("    somme        {cpu:+6.2} ms de processeur, {gpu:+6.2} ms de carte par image");
    // Retirées d'un coup : la somme des différences compterait leur bruit plusieurs fois.
    let more = |of: fn(&Cost) -> f64| f64::midpoint(whole.mean(of), again.mean(of)) - bare.mean(of);
    let names = SHARED.map(|k| SYSTEMS[k].0).join(", ");
    println!(
        "    À DÉTAIL VARIABLE ({names}), ensemble : {:+6.2} ms de processeur, {:+6.2} ms de carte par image (but : 4 ms)",
        more(|c| c.cpu),
        more(|c| c.gpu)
    );
    println!("        hors tick : {}", whole.dearer(&again, &bare));
    Ok(())
}

/// Coût de la carte à chaque palier de la qualité automatique, la scène rejouée à l'identique ; le
/// palier 0 est repris à la fin : l'écart entre ses deux passages est le bruit de l'essai.
fn levels(renderer: &mut OffscreenRenderer, o: &Options) -> Result<()> {
    blank(renderer, o)?;
    let all = SYSTEMS.map(|(_, n)| n);
    let mut full = None;
    for level in (0..=se_render::MAX_BUDGET_LEVEL).chain([0]) {
        let mut game = Game::new(o, &all, false)?;
        game.level = level;
        // La lumière suit plus vite, et coûte plus, pendant les deux premières secondes d'une scène
        // qui bouge : elles ne comptent pas.
        for _ in 0..3 * FPS {
            game.advance();
            game.draw(renderer, o.size, false)?;
        }
        renderer.gpu().wait_idle()?;
        renderer.renderer_3d()?.finish_pipelines();
        let errors = renderer.gpu().health.report().validation_errors;
        let mut profile = Profile::default();
        for _ in 0..o.seconds * FPS {
            game.advance();
            game.draw(renderer, o.size, false)?;
            renderer.gpu().wait_idle()?;
            profile.add(renderer.renderer_3d()?.profile());
        }
        let refused = renderer.gpu().health.report().validation_errors - errors;
        let gpu = mean(&profile.gpu);
        let full = *full.get_or_insert(gpu);
        println!(
            "palier {level} : carte {gpu:.2} ms ({:+.1} %), {refused} erreurs de la carte",
            100.0 * (gpu / full.max(1e-6) - 1.0)
        );
        println!("    {}", dearest(&profile.passes, profile.images));
        if let Some(dir) = &o.png
            && let Some(shot) = game.draw(renderer, o.size, true)?
        {
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join(format!("palier-{level}.png")), shot.to_png()?)?;
        }
    }
    Ok(())
}

/// Les douze passes les plus chères, en ms par image.
fn dearest(all: &[(String, f64)], images: u32) -> String {
    let mut all = all.to_vec();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let list: Vec<String> = (all.iter().take(12))
        .map(|(name, ms)| format!("{name} {:.2}", ms / f64::from(images.max(1))))
        .collect();
    list.join(", ")
}

fn double(renderer: &mut OffscreenRenderer, o: &Options) -> Result<()> {
    let all = SYSTEMS.map(|(_, n)| n);
    blank(renderer, o)?;
    let base = play(renderer, o, &all)?;
    say("tout", &base);
    for (k, (name, _)) in SYSTEMS.into_iter().enumerate().take(FLESH) {
        let mut counts = all;
        counts[k] *= 2;
        if k == PEOPLE {
            counts[FLESH] *= 2;
        }
        let twice = play(renderer, o, &counts)?;
        say(&format!("{name} en double"), &twice);
        let lost = 100.0 * (1.0 - base.image() / twice.image());
        println!("    cadence perdue : {lost:.1} %");
        for s in twice.shared.iter().filter(|s| s.tolerance > 1.0) {
            println!(
                "    {} : erreur tolérée ×{:.2} au plus",
                s.label, s.tolerance
            );
        }
    }
    Ok(())
}

/// Pendant un tick, une image sort au rythme de l'écran. Sur un écran à 60 images/s, elle durerait
/// 12,5 ms et dépasserait d'office un budget plus court : l'essai joue au moins sur un écran rapide.
const FAST_SCREEN: Duration = Duration::from_micros(5_556);
/// Une image longue dépasse le budget de ce facteur.
const LONG: f64 = 1.5;
/// Images de la moyenne qui dit si le budget est tenu.
const SMOOTH: usize = 6;
/// Dépassement admis : celui que la qualité automatique laisse passer.
const OVER: f64 = 1.05;

/// Le rendu d'une image : palier de la qualité automatique, carte, shaders, étape la plus chère.
struct Note {
    level: u8,
    gpu: f32,
    /// Son numéro pour la carte.
    image: u64,
    pipelines: f32,
    dearest: (String, f32),
}

impl Note {
    fn new(renderer: &mut WindowRenderer) -> Self {
        let Ok(three) = renderer.renderer_3d() else {
            return Self {
                level: 0,
                gpu: 0.0,
                image: 0,
                pipelines: 0.0,
                dearest: (String::new(), 0.0),
            };
        };
        let p = three.profile();
        let dearest = (p.cpu_stages.iter()).max_by(|a, b| a.ms.total_cmp(&b.ms));
        Self {
            level: p.budget.level,
            gpu: p.gpu_ms,
            image: three.gpu_image(),
            pipelines: p.pipelines_ms,
            dearest: dearest.map_or((String::new(), 0.0), |s| (s.name.clone(), s.ms)),
        }
    }
}

/// Scène jouée en temps réel dans la fenêtre, comme dans un jeu (phase 122) : pendant un tick, un
/// second fil montre des images intermédiaires.
struct Live {
    engine: Engine,
    models: SceneModels,
    shown: Option<Shown>,
    clock: DisplayClock,
    last_frame: Instant,
    last_drawn: Instant,
    last_shown: Instant,
    /// Temps entre deux images montrées pendant un tick : un peu moins que l'écran, comme le
    /// client (`FramePacing::interval`).
    gap: Duration,
    /// Durées (ms) entre deux images montrées.
    times: Vec<f64>,
    /// Quand chacune a été montrée.
    moments: Vec<Moment>,
    /// Dans chacune (ms) : moteur de rendu, attente de la surface, total passé à la faire.
    parts: Vec<[f64; 3]>,
    /// Ce qui se passe avant chacune, depuis l'image d'avant.
    leads: Vec<Lead>,
    /// Ce que le rendu dit de chaque image.
    notes: Vec<Note>,
    /// Passage de chaque image sur la carte.
    cards: BTreeMap<u64, GpuImage>,
    /// Images montrées pendant qu'un tick se calculait.
    beside: usize,
}

/// Temps (ms) passé hors de l'image, entre celle d'avant et son début.
#[derive(Clone, Copy, Default)]
struct Lead {
    /// Lecture de l'état avant le tick.
    read: f64,
    /// Fin du tick, une fois montrée la dernière image faite pendant ce temps.
    tick: f64,
    /// Attente du fil de rendu après la fin du tick.
    join: f64,
    /// Images commencées pendant le tick mais non montrées.
    refused: usize,
}

/// Moment d'une image par rapport aux ticks.
#[derive(Clone, Copy, PartialEq)]
enum Moment {
    Beside,
    AfterTick,
    Between,
}

impl Live {
    fn new(o: &Options, counts: &Counts, budget: Option<f32>, gap: Duration) -> Result<Self> {
        let o = Options {
            budget,
            ..o.clone()
        };
        let game = Game::new(&o, counts, false)?;
        let now = Instant::now();
        Ok(Self {
            engine: game.engine,
            models: game.models,
            shown: None,
            clock: DisplayClock::default(),
            last_frame: now,
            last_drawn: now,
            last_shown: now,
            gap,
            times: Vec::new(),
            moments: Vec::new(),
            parts: Vec::new(),
            leads: Vec::new(),
            notes: Vec::new(),
            cards: BTreeMap::new(),
            beside: 0,
        })
    }

    /// Les cinq images les plus longues : rang, moment, durée, et ce que l'image y prend. Le reste
    /// est une attente : fin du tick, carte graphique.
    fn longest(&self) -> String {
        let mut all: Vec<usize> = (0..self.times.len()).collect();
        all.sort_by(|a, b| self.times[*b].total_cmp(&self.times[*a]));
        let say = |i: usize| {
            let moment = match self.moments[i] {
                Moment::Beside => "pendant un tick",
                Moment::AfterTick => "après un tick",
                Moment::Between => "entre deux",
            };
            let [render, wait, whole] = self.parts[i];
            let note = &self.notes[i];
            let lead = self.leads[i];
            let lead = if moment == "après un tick" {
                format!(
                    "avant elle : lecture {:.1}, fin du tick {:.1}, fil de rendu {:.1}, {} refusées ; ",
                    lead.read, lead.tick, lead.join, lead.refused
                )
            } else {
                String::new()
            };
            let before = i.checked_sub(1).map_or(0.0, |b| self.times[b]);
            format!(
                "n° {i} {moment} {:.1} ms (image {whole:.1}, dont rendu {render:.1} et attente de \
                 la surface {wait:.1}, {} {:.1}, shaders {:.1} ; {lead}palier {} ; image d'avant {before:.1} ; \
                 carte {})",
                self.times[i],
                note.dearest.0,
                note.dearest.1,
                note.pipelines,
                note.level,
                self.card(i)
            )
        };
        let list: Vec<String> = all.into_iter().take(5).map(say).collect();
        list.join(" ; ")
    }

    /// La carte autour de l'image `i` : travail et pause d'avant (ms) des trois images que
    /// l'attente de la surface peut concerner, puis de la sienne.
    fn card_around(&self, i: usize) -> Vec<Option<(f64, f64)>> {
        let image = self.notes[i].image;
        (image.saturating_sub(3)..=image)
            .map(|n| {
                let own = self.cards.get(&n)?;
                let before = self.cards.get(&n.checked_sub(1)?)?;
                Some((own.end_ms - own.start_ms, own.start_ms - before.end_ms))
            })
            .collect()
    }

    /// Durée à l'écran (ms) de chaque image suivie par la carte : sans synchronisation verticale,
    /// une image se montre quand la carte la finit. Le processeur, lui, remet parfois deux images
    /// coup sur coup puis attend, sans que l'écran le voie. Rend celles de `before`, puis les
    /// suivantes ; la première d'entre elles compte depuis la fin de la dernière de `before`.
    /// Une image non suivie allonge la suivante : l'écart n'est jamais caché.
    fn on_screen(&self, before: &[Note]) -> [Vec<f64>; 2] {
        let mut last: Option<f64> = None;
        [before, &self.notes].map(|notes| {
            let mut times = Vec::new();
            for card in notes.iter().filter_map(|n| self.cards.get(&n.image)) {
                times.extend(last.map(|last| card.end_ms - last));
                last = Some(card.end_ms);
            }
            times
        })
    }

    fn card(&self, i: usize) -> String {
        let say = |c: &Option<(f64, f64)>| {
            c.map_or("?".to_owned(), |(work, idle)| {
                format!("{work:.1} après {idle:.1} de pause")
            })
        };
        let all: Vec<String> = self.card_around(i).iter().map(say).collect();
        all.join(", ")
    }

    /// Images nettement plus longues que les autres : combien, et ce qu'y prend l'affichage.
    fn say_waits(&self) {
        let mut sorted = self.times.clone();
        sorted.sort_by(f64::total_cmp);
        let usual = sorted.get(sorted.len() / 2).copied().unwrap_or_default();
        let long: Vec<usize> = (0..self.times.len())
            .filter(|i| self.times[*i] > usual * 2.0)
            .collect();
        let waits: Vec<f64> = long.iter().map(|i| self.parts[*i][1]).collect();
        let renders: Vec<f64> = long.iter().map(|i| self.parts[*i][0]).collect();
        println!(
            "    {} images de plus de deux fois la médiane, dont attente de la surface {:.1} ms et rendu {:.1} en moyenne",
            long.len(),
            mean(&waits),
            mean(&renders)
        );
        let around: Vec<(f64, f64)> = (long.iter())
            .map(|i| {
                let known = self.card_around(*i).into_iter().flatten();
                known.fold((0.0, 0.0), |(w, p), (work, idle)| {
                    (work.max(w), idle.max(p))
                })
            })
            .collect();
        let (work, idle): (Vec<f64>, Vec<f64>) = around.into_iter().unzip();
        println!(
            "    sur la carte autour d'elles : plus long travail {:.1} ms, plus longue pause {:.1} en moyenne ({} images suivies sur {})",
            mean(&work),
            mean(&idle),
            (self.notes.iter())
                .filter(|n| self.cards.contains_key(&n.image))
                .count(),
            self.times.len()
        );
        println!("    les plus longues : {}", self.longest());
    }

    /// Chaque changement de palier de la qualité automatique : instant, durée de l'image, carte.
    fn levels(&self) -> String {
        let (mut clock, mut last, mut list) = (0.0, None, Vec::new());
        for (note, ms) in self.notes.iter().zip(&self.times) {
            clock += ms / 1e3;
            if last != Some(note.level) {
                let (level, gpu) = (note.level, note.gpu);
                list.push(format!(
                    "{level} à {clock:.2} s ({ms:.1} ms, carte {gpu:.1})"
                ));
            }
            last = Some(note.level);
        }
        list.join(", ")
    }

    fn count(&mut self, at: Instant, moment: Moment, (part, note): ([f64; 3], Note), lead: Lead) {
        self.leads.push(lead);
        self.notes.push(note);
        self.moments.push(moment);
        self.parts.push(part);
        let gap = at.saturating_duration_since(self.last_shown);
        self.times.push(gap.as_secs_f64() * 1e3);
        self.last_shown = at;
    }

    /// Un tour de la boucle du jeu : la logique due, les images montrées pendant ce temps, puis
    /// l'image de ce tour. Même suite que `advance_game` et `draw_window` du client.
    fn turn(&mut self, renderer: &mut Option<WindowRenderer>) -> Result<()> {
        let now = Instant::now();
        // Comme la fenêtre du jeu : une image très longue ne déclenche pas de rattrapage énorme.
        let elapsed = (now - self.last_frame).min(Duration::from_millis(250));
        self.last_frame = now;
        let step = self.engine.step();
        let position = self.engine.tick_count() as f64 - 1.0 + f64::from(self.engine.alpha());
        let after = position + elapsed.as_secs_f64() / step.as_secs_f64();
        let goal = self.engine.tick_count() as f64;
        let mut ticked = None;
        let mut lead = Lead::default();
        match self.shown.take().filter(|_| after >= goal) {
            Some(mut shown) => {
                let started = Instant::now();
                if !self.clock.lag().is_zero()
                    && shown.at < goal
                    && let Picture::Scene3d(frame) = &mut shown.picture
                    && let Some(renderer) = renderer.as_mut()
                {
                    let Engine {
                        world, registry, ..
                    } = &mut self.engine;
                    frame.aim_at_tick(renderer, world, registry, &mut self.models)?;
                    shown.goal = Some(goal);
                }
                let extraction = started.elapsed();
                let (clock, last) = (self.clock, self.last_drawn);
                let engine = &mut self.engine;
                // Le moteur de rendu est prêté à l'autre fil, comme dans le client.
                let Some(own) = renderer.take() else {
                    return Ok(());
                };
                let beside = run_beside(
                    last + self.gap,
                    self.gap,
                    (own, shown, last, Vec::new(), 0),
                    || {
                        engine.advance(elapsed);
                        Instant::now()
                    },
                    move |(renderer, shown, last, parts, refused), at| {
                        let to = clock.shown(after, at.duration_since(now), step, 1.0);
                        let dt = at.duration_since(*last).as_secs_f32();
                        let drawn = matches!(
                            shown.draw(renderer, None, to, dt),
                            Ok(FrameStatus::Presented)
                        );
                        if drawn {
                            *last = at;
                            parts.push((parts_of(renderer, at), Note::new(renderer)));
                        } else {
                            *refused += 1;
                        }
                        drawn
                    },
                );
                let (ended, images) = (beside.result, beside.shown);
                let Some((own, shown, last, parts, refused)) = beside.state else {
                    return Ok(());
                };
                *renderer = Some(own);
                let ms = |d: Duration| d.as_secs_f64() * 1e3;
                let since = images.last().copied().unwrap_or(started + extraction);
                lead = Lead {
                    read: if images.is_empty() {
                        ms(extraction)
                    } else {
                        0.0
                    },
                    tick: ms(ended.saturating_duration_since(since)),
                    join: ms(ended.max(since).elapsed()),
                    refused,
                };
                let spent = ended.saturating_duration_since(started + extraction);
                ticked = Some(spent + extraction * 2);
                self.last_drawn = last;
                self.beside += images.len();
                for (at, part) in images.into_iter().zip(parts) {
                    self.count(at, Moment::Beside, part, Lead::default());
                }
                self.shown = Some(shown);
            }
            None => {
                let started = Instant::now();
                if self.engine.advance(elapsed) > 0 {
                    ticked = Some(started.elapsed());
                }
            }
        }
        if let Some(spent) = ticked {
            self.clock.ticked(spent, step);
        }
        let Some(renderer) = renderer.as_mut() else {
            return Ok(());
        };
        let tick = self.engine.tick_count() as f64;
        let position = tick - 1.0 + f64::from(self.engine.alpha());
        let at = self.clock.shown(position, now.elapsed(), step, 1.0);
        let alpha = (at - (tick - 1.0)).clamp(0.0, 1.0);
        let drawn_at = Instant::now();
        let dt = drawn_at.duration_since(self.last_drawn).as_secs_f32();
        if let Some(shown) = self.shown.take() {
            shown.recycle(&mut self.models);
        }
        let Engine {
            world, registry, ..
        } = &mut self.engine;
        let (_, frame) = render_window_kept(
            renderer,
            world,
            registry,
            alpha as f32,
            &mut self.models,
            dt,
        )?;
        self.last_drawn = drawn_at;
        self.shown = Some(Shown {
            picture: Picture::Scene3d(Box::new(frame)),
            at: tick - 1.0 + alpha,
            goal: None,
            overlay: None,
        });
        let moment = if ticked.is_some() {
            Moment::AfterTick
        } else {
            Moment::Between
        };
        let part = (parts_of(renderer, drawn_at), Note::new(renderer));
        self.count(Instant::now(), moment, part, lead);
        for card in renderer.renderer_3d()?.take_gpu_images() {
            self.cards.insert(card.image, card);
        }
        Ok(())
    }
}

/// Où passe la dernière image, commencée à `at` (ms) : rendu, attente de la surface, total.
fn parts_of(renderer: &mut WindowRenderer, at: Instant) -> [f64; 3] {
    let render = renderer
        .renderer_3d()
        .map_or(0.0, |three| f64::from(three.profile().cpu_ms));
    let wait = f64::from(renderer.surface_wait_ms());
    [render, wait, at.elapsed().as_secs_f64() * 1e3]
}

fn mean(times: &[f64]) -> f64 {
    times.iter().sum::<f64>() / times.len().max(1) as f64
}

/// Où en est l'essai de la charge doublée.
enum Stage {
    /// Images de chauffe restantes.
    Warm(u32),
    /// Mesure avant le double, puis après, depuis cet instant.
    Before(Instant),
    After(Instant),
}

/// La charge double d'un coup, dans une vraie fenêtre : la scène entière, puis chaque système seul.
/// Le premier passage, sans budget, donne le temps d'image de la scène.
struct Surge {
    options: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    gap: Duration,
    live: Option<Live>,
    stage: Stage,
    budget: Option<f32>,
    cases: std::vec::IntoIter<(&'static str, Counts)>,
    case: Option<(&'static str, Counts)>,
    before: Vec<f64>,
    /// Ce que le rendu dit des mêmes images : la carte finit les dernières après le double.
    notes_before: Vec<Note>,
    /// Temps mis à ajouter les objets, compris dans l'image qui suit.
    added: Duration,
    /// Mode `image` : ce que le rendu dit de chaque image.
    profile: Option<Profile>,
    error: Option<anyhow::Error>,
}

/// Temps du rendu cumulés sur l'essai du mode `image`.
#[derive(Default)]
struct Profile {
    images: u32,
    cpu: f64,
    submit: f64,
    gpu: Vec<f64>,
    passes: Vec<(String, f64)>,
    stages: Vec<(String, f64)>,
    /// Erreurs de la carte avant la mesure.
    errors: u64,
}

impl Profile {
    fn add(&mut self, p: &RenderProfile) {
        self.images += 1;
        self.cpu += f64::from(p.cpu_ms);
        self.submit += f64::from(p.submit_ms);
        self.gpu.push(f64::from(p.gpu_ms));
        for (all, new) in [
            (&mut self.passes, &p.passes),
            (&mut self.stages, &p.cpu_stages),
        ] {
            for pass in new {
                match all.iter_mut().find(|(name, _)| *name == pass.name) {
                    Some((_, ms)) => *ms += f64::from(pass.ms),
                    None => all.push((pass.name.clone(), f64::from(pass.ms))),
                }
            }
        }
    }

    fn say(&self, times: &[f64], ticks: &TickProfile, errors: u64) {
        let mut sorted = times.to_vec();
        sorted.sort_by(f64::total_cmp);
        let at = |part: usize| sorted.get(sorted.len() * part / 100).copied();
        let images = f64::from(self.images.max(1));
        println!(
            "IMAGE {:.2} ms (médiane {:.2}, 99 % sous {:.2}, au plus {:.2}) ; rendu {:.2} ms de processeur dont envoi {:.2} ; carte {:.2} ms ; tick {:.2} ms ; {} images, {} erreurs de la carte",
            mean(times),
            at(50).unwrap_or_default(),
            at(99).unwrap_or_default(),
            sorted.last().copied().unwrap_or_default(),
            self.cpu / images,
            self.submit / images,
            mean(&self.gpu),
            ticks.mean_ms(),
            times.len(),
            errors.saturating_sub(self.errors)
        );
        for (what, all) in [("carte", &self.passes), ("processeur", &self.stages)] {
            println!("    {what} : {}", dearest(all, self.images));
        }
    }
}

impl Surge {
    fn new(options: Options) -> Self {
        let all = SYSTEMS.map(|(_, n)| n);
        let mut cases = vec![("tout", all.map(|n| n * 2))];
        let each = if options.repeat == 0 { FLESH } else { 0 };
        for _ in 1..options.repeat {
            cases.extend_from_within(..1);
        }
        for (k, (name, _)) in SYSTEMS.into_iter().enumerate().take(each) {
            let mut to = all;
            to[k] *= 2;
            if k == PEOPLE {
                to[FLESH] *= 2;
            }
            cases.push((name, to));
        }
        Self {
            budget: options.budget,
            window: None,
            renderer: None,
            gap: FAST_SCREEN * 3 / 4,
            live: None,
            stage: Stage::Warm(0),
            cases: cases.into_iter(),
            case: None,
            before: Vec::new(),
            notes_before: Vec::new(),
            added: Duration::ZERO,
            profile: (options.mode == "image").then(Profile::default),
            options,
            error: None,
        }
    }

    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let (w, h) = self.options.size;
        let look = Window::default_attributes()
            .with_title("banc_scene")
            .with_decorations(false)
            // Cachée par une autre, la fenêtre ne montre plus ses images au même rythme.
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(PhysicalSize::new(w, h));
        let window = Arc::new(event_loop.create_window(look)?);
        let mut renderer = WindowRenderer::new(Arc::clone(&window))?;
        let shown = renderer.set_present(self.options.present);
        renderer.set_frame_latency(self.options.latency);
        let (gpu, three) = renderer.gpu_and_3d()?;
        three.follow_gpu_images(gpu);
        println!(
            "affichage {shown:?}, {} images en attente au plus",
            self.options.latency
        );
        let screen = window.current_monitor();
        if let Some(mhz) = screen.and_then(|m| m.refresh_rate_millihertz()) {
            let screen = Duration::from_secs_f64(1e3 / f64::from(mhz.max(20_000)));
            println!("écran à {:.0} images/s", 1.0 / screen.as_secs_f64());
            self.gap = screen.min(FAST_SCREEN) * 3 / 4;
        }
        let (gw, gh) = renderer.size();
        println!(
            "fenêtre {gw}x{gh}, images pendant un tick au rythme d'un écran à {:.0} images/s, {}, {} fils",
            0.75 / self.gap.as_secs_f64(),
            renderer.gpu().adapter_summary(),
            se_core::worker_threads()
        );
        (self.window, self.renderer) = (Some(window), Some(renderer));
        Ok(())
    }

    /// Une image ; `false` quand tout est joué.
    fn step(&mut self) -> Result<bool> {
        if self.renderer.is_none() {
            return Ok(true);
        }
        let all = SYSTEMS.map(|(_, n)| n);
        let length = Duration::from_secs(self.options.seconds.into());
        let live = match &mut self.live {
            Some(live) => live,
            None => {
                if self.budget.is_some() {
                    self.case = self.cases.next();
                    if self.case.is_none() {
                        return Ok(false);
                    }
                }
                self.stage = Stage::Warm(WARMUP);
                (self.live).insert(Live::new(&self.options, &all, self.budget, self.gap)?)
            }
        };
        live.turn(&mut self.renderer)?;
        let Some(renderer) = &mut self.renderer else {
            bail!("moteur de rendu perdu");
        };
        if let (Some(profile), Stage::Before(since)) = (&mut self.profile, &self.stage) {
            if since.elapsed() >= length {
                let errors = renderer.gpu().health.report().validation_errors;
                let ticks = live.engine.world.get_resource::<TickProfile>();
                profile.say(&live.times, ticks.context("tick non mesuré")?, errors);
                live.say_waits();
                return Ok(false);
            }
            profile.add(renderer.renderer_3d()?.profile());
        }
        match self.stage {
            Stage::Warm(0) => {
                live.times.clear();
                live.moments.clear();
                live.parts.clear();
                live.leads.clear();
                live.notes.clear();
                if let Some(profile) = &mut self.profile {
                    profile.errors = renderer.gpu().health.report().validation_errors;
                }
                self.stage = Stage::Before(Instant::now());
            }
            Stage::Warm(n) => {
                if n % 5 == 0 {
                    renderer.renderer_3d()?.finish_pipelines();
                }
                self.stage = Stage::Warm(n - 1);
            }
            Stage::Before(since) if since.elapsed() >= length => {
                self.before = std::mem::take(&mut live.times);
                self.notes_before = std::mem::take(&mut live.notes);
                live.moments.clear();
                live.parts.clear();
                live.leads.clear();
                match self.case {
                    Some((_, to)) => {
                        live.beside = 0;
                        let started = Instant::now();
                        fill(&mut live.engine.world, &all, &to)?;
                        self.added = started.elapsed();
                        self.stage = Stage::After(Instant::now());
                    }
                    None => {
                        let budget = mean(&self.before);
                        println!("budget : {budget:.2} ms par image");
                        self.budget = Some(budget as f32);
                        self.live = None;
                    }
                }
            }
            Stage::After(since) if since.elapsed() >= length => {
                if let (Some((name, _)), Some(budget)) = (self.case, self.budget) {
                    report(name, f64::from(budget), &self.before, &live.times);
                    let [before, shown] = live.on_screen(&self.notes_before);
                    println!(
                        "{:<12} {} images suivies sur la carte, sur {}",
                        "",
                        shown.len(),
                        live.times.len()
                    );
                    report("  à l'écran", f64::from(budget), &before, &shown);
                    let longest = shown.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
                    if let Some((i, ms)) = longest {
                        println!("{:<12} la plus longue à l'écran : n° {i}, {ms:.2} ms", "");
                    }
                    let long = |moment: Moment| {
                        let images = live.times.iter().zip(&live.moments);
                        let of = images.filter(|(_, m)| **m == moment);
                        of.filter(|(ms, _)| **ms > f64::from(budget) * LONG).count()
                    };
                    println!(
                        "{:<12} images de plus de {LONG} budget : {} pendant un tick, {} juste après, {} entre deux",
                        "",
                        long(Moment::Beside),
                        long(Moment::AfterTick),
                        long(Moment::Between)
                    );
                    println!("{:<12} les plus longues : {}", "", live.longest());
                    println!("{:<12} paliers de qualité : {}", "", live.levels());
                    println!(
                        "{:<12} {} images, dont {} montrées pendant un tick ; ajout des objets : {:.2} ms",
                        "",
                        live.times.len(),
                        live.beside,
                        self.added.as_secs_f64() * 1e3
                    );
                }
                self.live = None;
            }
            Stage::Before(_) | Stage::After(_) => {}
        }
        Ok(true)
    }
}

/// Instant (s) dès lequel toute demi-seconde tient sous `limit` en moyenne : le retour de la charge
/// elle-même, qu'un seul à-coup ordinaire ne repousse pas.
fn calm(times: &[f64], limit: f64) -> Option<f64> {
    /// Une demi-seconde (ms).
    const HALF: f64 = 500.0;
    let (mut from, mut clock) = (Some(0.0), 0.0);
    for i in 0..times.len() {
        let (mut sum, mut count) = (0.0, 0);
        for ms in &times[i..] {
            sum += ms;
            count += 1;
            if sum >= HALF {
                break;
            }
        }
        // La fin de l'essai ne remplit plus une demi-seconde.
        if sum < HALF {
            break;
        }
        clock += times[i] / 1e3;
        if sum / f64::from(count) > limit {
            from = None;
        } else {
            from = from.or(Some(clock));
        }
    }
    from
}

/// Retour sous le budget et image la plus longue après le double.
fn report(name: &str, limit: f64, before: &[f64], after: &[f64]) {
    // Les à-coups d'avant le double : ce que la scène fait déjà sans lui.
    let over = |times: &[f64]| {
        let slow = times.windows(SMOOTH).filter(|w| mean(w) > limit * OVER);
        100.0 * slow.count() as f64 / times.windows(SMOOTH).len().max(1) as f64
    };
    let longest = |times: &[f64]| times.iter().copied().fold(0.0, f64::max);
    let late = (after.windows(SMOOTH)).rposition(|w| mean(w) > limit * OVER);
    let back = late.map_or(0, |i| i + SMOOTH);
    let back = if after.len() < SMOOTH {
        "trop peu d'images pour juger du retour".to_owned()
    } else if back < after.len() {
        let spent = after[..back].iter().fold(0.0, |a, t| a + t) / 1e3;
        format!("de retour après {spent:.2} s")
    } else {
        "pas de retour pendant l'essai".to_owned()
    };
    let worst = longest(after);
    println!(
        "{name:<12} doublé d'un coup : {:.2} puis {:.2} ms par image ; {back} (but : 0,25 s) ; image la plus longue {worst:.2} ms, {:.1} fois le budget (but : 2)",
        mean(before),
        mean(after),
        worst / limit
    );
    if let Some(calm) = calm(after, limit * OVER) {
        println!(
            "{:<12} moyenne d'une demi-seconde sous le budget dès {calm:.2} s, à-coups compris",
            ""
        );
    }
    println!(
        "{:<12} au-dessus du budget : {:.0} % du temps avant, {:.0} % après ; image la plus longue avant : {:.2} ms",
        "",
        over(before),
        over(after),
        longest(before)
    );
}

impl ApplicationHandler for Surge {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(e) = self.open(event_loop)
        {
            self.error = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Un dernier tour vient après la demande de sortie : le relevé sortirait deux fois.
        if event_loop.exiting() {
            return;
        }
        match self.step() {
            Ok(true) => {}
            Ok(false) => event_loop.exit(),
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }
}

fn surge(o: &Options) -> Result<()> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = Surge::new(o.clone());
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

/// Écart moyen (0 à 255) entre deux images, et part (%) des pixels à plus de `SEEN`.
fn gap(a: &[u8], b: &[u8]) -> (f64, f64) {
    /// Écart d'un canal qui se voit d'une image à l'autre.
    const SEEN: u8 = 16;
    let (mut sum, mut seen) = (0_u64, 0_u64);
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let most = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
        sum += u64::from(most);
        seen += u64::from(most > SEEN);
    }
    let pixels = (a.len() / 4).max(1) as f64;
    (sum as f64 / pixels, 100.0 * seen as f64 / pixels)
}

fn camera(renderer: &mut OffscreenRenderer, o: &Options) -> Result<()> {
    let counts = SYSTEMS.map(|(name, n)| if o.without.contains(name) { 0 } else { n });
    let sway = o.mode == "sway";
    let mut games = [Game::new(o, &counts, sway)?, Game::new(o, &counts, true)?];
    // Sans budget demandé, l'essai ne juge que les simulations : sur une carte lente, la qualité
    // automatique baisserait l'image d'un seul des deux jeux.
    if o.budget.is_none() {
        for game in &mut games {
            game.post.budget.enabled = false;
        }
    }
    if sway {
        nudge(&mut games[0].engine);
    }
    let mut last: [Option<ImageData>; 2] = [None, None];
    let images = o.seconds * FPS;
    let (mut worst, mut sum, mut jump) = ((0.0, 0.0, 0), 0.0, (0.0, 0.0, 0));
    // Les premières images n'ont pas toutes le même passé (reflets, lumière reprise de l'image
    // d'avant) : deux calculs identiques y diffèrent déjà. Elles ont leur propre ligne.
    let (mut settled, mut settled_jump) = ((0.0, 0), (0.0, 0));
    for image in 0..images {
        let turn = f64::from(image) / f64::from(images) * std::f64::consts::TAU;
        let away = (0.5 - 0.5 * turn.cos()) as f32;
        let mut now = Vec::with_capacity(2);
        for game in &mut games {
            aim(&mut game.engine, away);
            game.advance();
            let shot = game.draw(renderer, o.size, true)?;
            now.push(shot.context("image vide")?);
        }
        let (mean, seen) = gap(now[0].rgba(), now[1].rgba());
        sum += mean;
        if seen > worst.1 {
            worst = (mean, seen, image);
        }
        if image >= SETTLED && seen > settled.0 {
            settled = (seen, image);
            // Le pire écart, à regarder : réécrit à chaque fois qu'il grandit.
            if let Some(dir) = &o.png {
                std::fs::create_dir_all(dir)?;
                for (shot, name) in now.iter().zip(["pire-1", "pire-2"]) {
                    std::fs::write(dir.join(format!("{name}.png")), shot.to_png()?)?;
                }
                println!("    image {image} : {seen:.2} % des pixels");
            }
        }
        // Un saut : le détail variable change plus d'une image à l'autre que le calcul complet.
        if let [Some(a), Some(b)] = &last {
            let more = gap(a.rgba(), now[0].rgba()).1 - gap(b.rgba(), now[1].rgba()).1;
            if more > jump.1 {
                jump = (more, more, image);
            }
            if image >= SETTLED && more > settled_jump.0 {
                settled_jump = (more, image);
            }
        }
        if let Some(dir) = o.png.as_ref().filter(|_| image % FPS == 0) {
            std::fs::create_dir_all(dir)?;
            for (shot, name) in now
                .iter()
                .zip([if sway { "decale" } else { "variable" }, "complet"])
            {
                std::fs::write(
                    dir.join(format!("camera-{image:04}-{name}.png")),
                    shot.to_png()?,
                )?;
            }
        }
        last = [Some(now.remove(0)), Some(now.remove(0))];
    }
    println!(
        "écart au calcul complet : {:.3} sur 255 en moyenne ; au pire {:.2} % des pixels, image {}",
        sum / f64::from(images.max(1)),
        worst.1,
        worst.2
    );
    println!(
        "d'une image à la suivante : au plus {:.2} % des pixels changent de plus que dans le calcul complet, image {}",
        jump.1, jump.2
    );
    println!(
        "passé la première demi-seconde : au pire {:.2} % des pixels, image {} ; d'une image à la suivante {:.2} %, image {}",
        settled.0, settled.1, settled_jump.0, settled_jump.1
    );
    Ok(())
}

/// Les simulations du processeur seules, sans image : durée moyenne et la plus longue d'un tick
/// (ms). Les liquides, d'ordinaire calculés à côté, y sont attendus.
fn ticks(o: &Options, counts: &Counts) -> Result<(f64, f64)> {
    let mut game = Game::new(o, counts, false)?;
    let cells = match o.quality {
        Quality::Low => 0,
        Quality::Medium => 6_000,
        Quality::High => 16_000,
        Quality::Ultra => 40_000,
    };
    if cells > 0 {
        let detail = LiquidDetail::Full { cells, live: false };
        game.engine.world.insert_resource(detail);
    }
    let (eye, ahead) = (view(NEAR), Vec3::new(0.0, -0.208, -0.978));
    let (width, height) = (o.size.0 as f32, o.size.1 as f32);
    let fov = Camera3d::default().fov.to_radians();
    let eye = se_detail::Eye::new(eye, ahead, fov, width, height);
    game.engine.world.insert_resource(LiquidEye(Some(eye)));
    let count = o.seconds * 20;
    let (mut sum, mut most) = (0.0, 0.0_f64);
    for _ in 0..count {
        let start = Instant::now();
        game.engine.run_ticks(1);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        (sum, most) = (sum + ms, most.max(ms));
        // Au rythme du jeu : ce qui se calcule à côté a le temps entre deux ticks pour finir.
        std::thread::sleep(game.engine.step().saturating_sub(start.elapsed()));
    }
    Ok((sum / f64::from(count), most))
}

fn tick(o: &Options) -> Result<()> {
    let all = SYSTEMS.map(|(_, n)| n);
    let (whole, most) = ticks(o, &all)?;
    println!(
        "un tick de toute la scène : {whole:.2} ms en moyenne, {most:.2} au plus (÷ 3 par image à 60 images/s)"
    );
    for (k, (name, _)) in SYSTEMS.into_iter().enumerate().take(FLESH) {
        let mut counts = all;
        counts[k] = 0;
        let (without, most) = ticks(o, &counts)?;
        let mut alone = [0; SYSTEMS.len()];
        alone[k] = all[k];
        if k == PEOPLE {
            alone[FLESH] = all[FLESH];
        }
        let (alone, _) = ticks(o, &alone)?;
        println!(
            "    {name:<12} coûtent {:+6.2} ms par tick, {alone:.2} seuls ; sans eux, {most:.2} au plus",
            whole - without
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let o = parse()?;
    if !PathBuf::from("assets/models/corps_reference.glb").exists() {
        bail!("assets/models/corps_reference.glb introuvable : lancer depuis la racine du dépôt");
    }
    if o.mode == "tick" {
        return tick(&o);
    }
    if o.mode == "surge" || o.mode == "image" {
        return surge(&o);
    }
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, qualité {}, {} fils",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality.name(),
        se_core::worker_threads()
    );
    match o.mode.as_str() {
        "cost" => cost(&mut renderer, &o),
        "double" => double(&mut renderer, &o),
        "levels" => levels(&mut renderer, &o),
        "camera" | "sway" => camera(&mut renderer, &o),
        other => {
            bail!(
                "mode « {other} » inconnu ; modes : cost, double, surge, image, levels, camera, sway, tick"
            )
        }
    }
}
