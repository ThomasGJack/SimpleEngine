//! Tout à la fois (phase 184) : personnages en chute, voitures, liquides versés, tissu, feu et
//! objets mous, sans fenêtre.
//!
//! ```text
//! cargo run --release -p client --example banc_scene -- [--size 1920x1080] [--quality high]
//!     [--seconds 8] [--mode cost|double|camera] [--budget 16.6] [--png dossier]
//! ```
//!
//! - `cost` : la scène entière, puis sans chaque système : la différence est son prix ;
//! - `double` : chaque système à son tour en double, et ce que la cadence y perd ;
//! - `camera` : la caméra s'approche puis recule ; chaque image est comparée à celle du calcul
//!   complet, et chaque passage d'une image à la suivante au même passage du calcul complet.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{DVec3, Vec2, Vec3};
use se_anim::flesh::Flesh;
use se_anim::{ActiveRagdoll, ReferenceFall};
use se_command::EntityId;
use se_core::Engine;
use se_destruction::SoftBody;
use se_detail::{Detail, DetailSettings};
use se_ecs::prelude::With;
use se_ecs::{
    Camera3d, DirectionalLight, LiquidSource, Model3d, SmokeFire, Transform3d, WindCloth,
};
use se_liquid::LiquidDetail;
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer, Physics3dConfig};
use se_render::{ImageData, OffscreenRenderer, PostSettings, Quality, RenderError};
use se_vehicle::{
    GroundResource, RealCarParams, SimpleGround, Vehicle, VehicleAi, VehicleHull, VehicleParams,
    initial_state,
};

/// Images par seconde simulées, et images jouées avant de mesurer.
const FPS: u32 = 60;
const WARMUP: u32 = 60;
/// Systèmes de la scène, et combien de chacun.
const SYSTEMS: [(&str, u32); 6] = [
    ("personnages", 10),
    ("voitures", 10),
    ("liquides", 2),
    ("tissus", 4),
    ("feux", 2),
    ("objets mous", 8),
];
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

fn scene(counts: &Counts, assets: &std::path::Path, settings: DetailSettings) -> Result<Engine> {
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
    let [people, cars, pours, cloths, fires, softs] = *counts;
    let world = &mut engine.world;
    // La qualité du rendu choisira la finesse.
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
    let mut id = 100;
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
    for i in 0..people {
        let set = fall.staged(row(i, 5, 2.2).as_dvec3(), i as f32 * 67.0, "", None)?;
        world.spawn((
            next(),
            set.transform,
            Model3d::new("models/corps_reference.glb"),
            ActiveRagdoll {
                launch: Some(set.launch),
                down_time: 1e6,
                ..ActiveRagdoll::default()
            },
            Flesh::default(),
        ));
    }
    let params =
        VehicleParams::RealCar(RealCarParams::preset("berline").map_err(anyhow::Error::msg)?);
    for i in 0..cars {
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
    for i in 0..pours {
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
    for i in 0..cloths {
        let at = row(i, 8, 1.8) + Vec3::new(0.0, 3.0, -9.0);
        world.spawn((
            next(),
            Transform3d::from_xyz(at.x, at.y, at.z),
            WindCloth::default(),
        ));
    }
    for i in 0..fires {
        let at = row(i, 4, 3.0) + Vec3::new(7.5, 0.0, -4.0);
        world.spawn((
            next(),
            Transform3d::from_xyz(at.x, at.y, at.z),
            SmokeFire::fire(100.0),
        ));
    }
    for i in 0..softs {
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
    world.spawn((Camera3d::default(), Transform3d::default()));
    aim(&mut engine, 0.12);
    Ok(engine)
}

/// Caméra du plus près (0) au plus loin (1).
fn aim(engine: &mut Engine, away: f32) {
    let world = &mut engine.world;
    let mut query = world.query_filtered::<&mut Transform3d, With<Camera3d>>();
    for mut eye in query.iter_mut(world) {
        *eye = Transform3d::at(DVec3::new(
            0.0,
            f64::from(1.6 + away * 8.0),
            f64::from(4.5 + away * 40.0),
        ));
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

impl Game {
    fn new(o: &Options, counts: &Counts, everything: bool) -> Result<Self> {
        let assets = PathBuf::from("assets");
        let settings = DetailSettings {
            everything,
            frame_ms: o.budget,
            ..DetailSettings::default()
        };
        Ok(Self {
            engine: scene(counts, &assets, settings)?,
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
    /// Systèmes du socle : nom, coût mesuré moyen, le plus haut, tolérance la plus haute.
    shared: Vec<(&'static str, f32, f32, f32)>,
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
                match out.shared.iter_mut().find(|k| k.0 == s.label) {
                    Some(k) => {
                        k.1 += part;
                        k.2 = k.2.max(s.measured_ms);
                        k.3 = k.3.max(s.tolerance);
                    }
                    None => out.shared.push((s.label, part, s.measured_ms, s.tolerance)),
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
    for (label, mean, most, tolerance) in &whole.shared {
        // Un système du jeu ne mesure pas son temps : son coût se lit par différence, plus bas.
        let time = if *most > 0.0 {
            format!("{mean:.3} ms mesurés par le socle (au plus {most:.3})")
        } else {
            "non mesuré par le socle".to_owned()
        };
        println!("    {label} : {time}, erreur tolérée ×{tolerance:.2}");
    }
    let mut without = Vec::new();
    for k in 0..SYSTEMS.len() {
        let mut counts = all;
        counts[k] = 0;
        without.push(play(renderer, &quiet, &counts)?);
    }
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
    println!("    ensemble     {cpu:+6.2} ms de processeur, {gpu:+6.2} ms de carte par image");
    Ok(())
}

fn double(renderer: &mut OffscreenRenderer, o: &Options) -> Result<()> {
    let all = SYSTEMS.map(|(_, n)| n);
    blank(renderer, o)?;
    let base = play(renderer, o, &all)?;
    say("tout", &base);
    for (k, (name, _)) in SYSTEMS.into_iter().enumerate() {
        let mut counts = all;
        counts[k] *= 2;
        let twice = play(renderer, o, &counts)?;
        say(&format!("{name} en double"), &twice);
        let lost = 100.0 * (1.0 - base.image() / twice.image());
        println!("    cadence perdue : {lost:.1} %");
        for (label, _, _, tolerance) in twice.shared.iter().filter(|s| s.3 > 1.0) {
            println!("    {label} : erreur tolérée ×{tolerance:.2} au plus");
        }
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

fn main() -> Result<()> {
    let o = parse()?;
    if !PathBuf::from("assets/models/corps_reference.glb").exists() {
        bail!("assets/models/corps_reference.glb introuvable : lancer depuis la racine du dépôt");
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
        "camera" => camera(&mut renderer, &o),
        other => bail!("mode « {other} » inconnu ; modes : cost, double, camera"),
    }
}
