//! Tout à la fois (phase 184) : personnages en chute, voitures, liquides versés, tissu, feu et
//! objets mous, sans fenêtre.
//!
//! ```text
//! cargo run --release -p client --example banc_scene -- [--size 1920x1080] [--quality high]
//!     [--seconds 8] [--mode cost|double|surge|camera|tick] [--budget 16.6] [--png dossier]
//! ```
//!
//! - `cost` : la scène entière, puis sans chaque système : la différence est son prix ; puis sans
//!   aucun de ceux qui se servent du détail variable, qui doivent tenir ensemble en 4 ms ;
//! - `double` : chaque système à son tour en double, et ce que la cadence y perd ;
//! - `surge` : toute la scène double d'un coup en pleine partie, sous le budget donné ou, sans lui,
//!   celui qu'elle tenait juste avant : durée du retour sous le budget et image la plus longue ;
//! - `camera` : la caméra s'approche puis recule ; chaque image est comparée à celle du calcul
//!   complet, et chaque passage d'une image à la suivante au même passage du calcul complet ;
//! - `tick` : le processeur seul, sans carte graphique : durée d'un tick, avec et sans chacun.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::detail_budget::follow;
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{DVec3, Vec2, Vec3};
use se_anim::flesh::Flesh;
use se_anim::{ActiveRagdoll, ReferenceFall};
use se_command::EntityId;
use se_core::Engine;
use se_destruction::SoftBody;
use se_detail::{Detail, DetailSettings, Pool};
use se_ecs::prelude::With;
use se_ecs::world::World;
use se_ecs::{
    Camera3d, DirectionalLight, LiquidSource, Model3d, RenderQuality, RenderSettings, SmokeFire,
    Transform3d, WindCloth,
};
use se_liquid::{LiquidDetail, LiquidEye};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer, Physics3dConfig};
use se_render::{ImageData, OffscreenRenderer, PostSettings, Quality, RenderError};
use se_vehicle::{
    GroundResource, RealCarParams, SimpleGround, Vehicle, VehicleAi, VehicleHull, VehicleParams,
    initial_state,
};

/// Images par seconde simulées, et images jouées avant de mesurer.
const FPS: u32 = 60;
const WARMUP: u32 = 60;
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
}

fn parse() -> Result<Options> {
    let mut o = Options {
        size: (1920, 1080),
        quality: Quality::High,
        seconds: 8,
        mode: "cost".to_owned(),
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
            "--mode" => o.mode = value,
            "--budget" => o.budget = Some(value.parse()?),
            "--png" => o.png = Some(value.into()),
            other => bail!(
                "option « {other} » inconnue ; options : --size, --quality, --seconds, --mode, --budget, --png"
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
        if i < flesh {
            body.insert(Flesh::default());
        }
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

/// Une partie en cours.
struct Game {
    engine: Engine,
    models: SceneModels,
    post: PostSettings,
    frame: u32,
    /// Tout au plus fin.
    whole: bool,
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
        let post = &self.post;
        with_offscreen_frame(
            renderer,
            size,
            &mut self.engine,
            &mut self.models,
            |r, f| {
                let mut f = f.clone();
                f.post = post.clone();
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
    Ok(())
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

/// Images de la moyenne qui dit si le budget est tenu : un tick y tombe toujours autant de fois.
const SMOOTH: usize = 6;
/// Dépassement admis : celui que la qualité automatique laisse passer.
const OVER: f64 = 1.05;

/// La charge double d'un coup : la scène entière une fois, puis chaque système seul.
fn surge(renderer: &mut OffscreenRenderer, o: &Options) -> Result<()> {
    let all = SYSTEMS.map(|(_, n)| n);
    blank(renderer, o)?;
    let budget = match o.budget {
        Some(ms) => ms,
        None => play(renderer, o, &all)?.mean(|c| c.cpu.max(c.gpu)) as f32,
    };
    println!("budget : {budget:.2} ms par image");
    let o = Options {
        budget: Some(budget),
        ..o.clone()
    };
    let mut cases = vec![("tout", all.map(|n| n * 2))];
    for (k, (name, _)) in SYSTEMS.into_iter().enumerate().take(FLESH) {
        let mut to = all;
        to[k] *= 2;
        if k == PEOPLE {
            to[FLESH] *= 2;
        }
        cases.push((name, to));
    }
    for (name, to) in cases {
        let mut game = Game::new(&o, &all, false)?;
        for _ in 0..WARMUP {
            game.draw(renderer, o.size, false)?;
        }
        renderer.gpu().wait_idle()?;
        renderer.renderer_3d()?.finish_pipelines();
        let mut times = Vec::new();
        let (before, after) = (o.seconds * FPS, o.seconds * FPS);
        for image in 0..before + after {
            if image == before {
                fill(&mut game.engine.world, &all, &to)?;
            }
            let start = Instant::now();
            game.advance();
            game.draw(renderer, o.size, false)?;
            let cpu = start.elapsed().as_secs_f64() * 1e3;
            renderer.gpu().wait_idle()?;
            let gpu = f64::from(renderer.renderer_3d()?.profile().gpu_ms);
            times.push(cpu.max(gpu));
        }
        let limit = f64::from(budget);
        let after = &times[before as usize..];
        let mean = |t: &[f64]| t.iter().sum::<f64>() / t.len().max(1) as f64;
        let late = (after.windows(SMOOTH)).rposition(|w| mean(w) > limit * OVER);
        let back = late.map_or(0, |i| i + SMOOTH);
        let back = if back < after.len() {
            format!("de retour après {:.2} s", back as f64 / f64::from(FPS))
        } else {
            format!("pas de retour en {} s", o.seconds)
        };
        let worst = after.iter().copied().fold(0.0, f64::max);
        println!(
            "{name:<12} doublé d'un coup : {:.2} puis {:.2} ms par image ; {back} (but : 0,25 s) ; image la plus longue {worst:.2} ms, {:.1} fois le budget (but : 2)",
            mean(&times[..before as usize]),
            mean(after),
            worst / limit
        );
    }
    Ok(())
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
    let counts = SYSTEMS.map(|(_, n)| n);
    let mut games = [Game::new(o, &counts, false)?, Game::new(o, &counts, true)?];
    let mut last: [Option<ImageData>; 2] = [None, None];
    let images = o.seconds * FPS;
    let (mut worst, mut sum, mut jump) = ((0.0, 0.0, 0), 0.0, (0.0, 0.0, 0));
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
        // Un saut : le détail variable change plus d'une image à l'autre que le calcul complet.
        if let [Some(a), Some(b)] = &last {
            let more = gap(a.rgba(), now[0].rgba()).1 - gap(b.rgba(), now[1].rgba()).1;
            if more > jump.1 {
                jump = (more, more, image);
            }
        }
        if let Some(dir) = o.png.as_ref().filter(|_| image % FPS == 0) {
            std::fs::create_dir_all(dir)?;
            for (shot, name) in now.iter().zip(["variable", "complet"]) {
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
        "surge" => surge(&mut renderer, &o),
        "camera" => camera(&mut renderer, &o),
        other => bail!("mode « {other} » inconnu ; modes : cost, double, surge, camera, tick"),
    }
}
