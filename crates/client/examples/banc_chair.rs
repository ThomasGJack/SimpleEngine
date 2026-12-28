//! Coût de la chair et des muscles (phase 181), sans fenêtre : des corps tombent de 1,9 m, puis
//! restent au sol.
//!
//! ```text
//! cargo run --release -p client --example banc_chair -- [--bodies 10,100] [--size 1920x1080]
//!     [--quality high] [--png dossier] [--draw no]
//!     [--keep-shadows no]
//! ```
//!
//! `--draw no` : sans dessin, pour ne mesurer que le processeur.
//!
//! `--keep-shadows no` : toutes les ombres sont redessinées à chaque image, avec et sans chair.
//! Sinon un corps avec sa chair garde les siennes au repos, et l'écart flatte la chair.
//!
//! Chaque chute est jouée deux fois, chair montrée puis cachée (`Flesh::shown`) : la physique est
//! la même, et la différence d'une image à l'autre est le prix entier de la chair (décor lu,
//! calcul, dessin). « calcul » : la seule avance de la chair et des muscles.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{DVec3, Vec3};
use se_anim::flesh::Flesh;
use se_anim::{ActiveRagdoll, ReferenceFall};
use se_core::Engine;
use se_detail::Detail;
use se_ecs::{Camera3d, DirectionalLight, Model3d, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};

/// Images par seconde simulées.
const FPS: u32 = 60;
/// Images de la chute : du départ au corps presque arrêté.
const FALL: u32 = 120;
/// Images laissées aux corps pour s'arrêter, puis images mesurées au repos.
const SETTLE: u32 = 600;
const REST: u32 = 120;
/// Écart (m) entre deux corps.
const GAP: f32 = 2.2;
/// Images jouées avant de lancer la chute : modèles et shaders prêts.
const WARMUP: u32 = 30;

struct Options {
    bodies: Vec<u32>,
    size: (u32, u32),
    quality: Quality,
    png: Option<PathBuf>,
    draw: bool,
    keep_shadows: bool,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        bodies: vec![10, 100],
        size: (1920, 1080),
        quality: Quality::High,
        png: None,
        draw: true,
        keep_shadows: true,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--bodies" => {
                o.bodies = value
                    .split(',')
                    .map(|n| n.trim().parse().context("--bodies : nombres attendus"))
                    .collect::<Result<_>>()?;
            }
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
            "--draw" => o.draw = value != "no",
            "--keep-shadows" => o.keep_shadows = value != "no",
            "--png" => o.png = Some(value.into()),
            other => {
                bail!(
                    "option « {other} » inconnue ; options : --bodies, --size, --quality, --png, --draw, --keep-shadows"
                )
            }
        }
    }
    Ok(o)
}

/// Temps d'une image (ms).
#[derive(Clone, Copy, Default)]
struct Cost {
    tick: f64,
    cpu: f64,
    gpu: f64,
    flesh: f64,
    /// Cartes d'ombre redessinées.
    shadows: f64,
}

/// Médiane et pire centième d'une grandeur.
fn spread(costs: &[Cost], of: impl Fn(&Cost) -> f64) -> (f64, f64) {
    let mut all: Vec<f64> = costs.iter().map(of).collect();
    all.sort_by(f64::total_cmp);
    let at = |part: f64| {
        let i = (all.len() as f64 * part) as usize;
        all.get(i.min(all.len().saturating_sub(1)))
            .copied()
            .unwrap_or_default()
    };
    (at(0.5), at(0.99))
}

fn scene(bodies: u32, shown: bool, assets: &std::path::Path) -> Result<Engine> {
    let mut engine = Engine::new(20.0)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_nav::install_nav(&mut engine)?;
    se_anim::install_anim(&mut engine, assets.to_path_buf(), true)?;
    se_detail::install_detail(&mut engine);
    let world = &mut engine.world;
    let side = (bodies as f32).sqrt().ceil();
    let half = side * GAP * 0.5 + 6.0;
    let mut ground = Transform3d::at(DVec3::new(0.0, -0.1, 0.0));
    ground.scale = Vec3::new(half * 2.0, 0.2, half * 2.0);
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::splat(0.5),
    };
    world.spawn((
        ground,
        Model3d::new("models/building/cube.glb"),
        Collider3d::new(shape).in_layer(CollisionLayer::Terrain),
    ));
    world.spawn(DirectionalLight {
        direction: Vec3::new(-0.5, -1.0, -0.4),
        ..DirectionalLight::default()
    });
    let fall = ReferenceFall::Flat.scene();
    for i in 0..bodies {
        let cell = Vec3::new(i as f32 % side, 0.0, (i as f32 / side).floor());
        let at = (cell - Vec3::new(side - 1.0, 0.0, side - 1.0) * 0.5) * GAP;
        let set = fall.staged(at.as_dvec3(), i as f32 * 67.0, "", None)?;
        world.spawn((
            set.transform,
            Model3d::new("models/corps_reference.glb"),
            ActiveRagdoll {
                launch: Some(set.launch),
                down_time: 1e6,
                ..ActiveRagdoll::default()
            },
            Flesh {
                shown,
                ..Flesh::default()
            },
        ));
    }
    // Dix corps remplissent l'image ; au-delà, la vue recule un peu et les derniers sont loin.
    let away = if bodies <= 10 { 2.8 } else { 7.0 };
    let mut eye = Transform3d::at(DVec3::new(0.0, 2.6, f64::from(half - 6.0 + away)));
    eye.rotation = Vec3::new(-24.0, 0.0, 0.0);
    world.spawn((Camera3d::default(), eye));
    Ok(engine)
}

/// Joue la chute ; renvoie le coût des images de la chute, puis de celles au repos.
fn play(
    renderer: &mut OffscreenRenderer,
    o: &Options,
    bodies: u32,
    shown: bool,
    assets: &std::path::Path,
) -> Result<[Vec<Cost>; 2]> {
    let mut engine = scene(bodies, shown, assets)?;
    let mut models = SceneModels::new(assets.to_path_buf());
    let mut post = PostSettings::preset(o.quality);
    post.shadows.cache = o.keep_shadows;
    let mut costs = [Vec::new(), Vec::new()];
    for frame in 0..WARMUP + FALL + SETTLE + REST {
        let played = frame.checked_sub(WARMUP);
        let start = Instant::now();
        if played.is_some() {
            engine.advance(Duration::from_secs_f64(1.0 / f64::from(FPS)));
        }
        let tick = start.elapsed().as_secs_f64() * 1e3;
        let falling = played.is_some_and(|f| f < FALL);
        let resting = played.is_some_and(|f| f >= FALL + SETTLE);
        // Pendant que les corps finissent de se poser, une image sur quatre suffit.
        if !falling && !resting && frame % 4 != 0 {
            continue;
        }
        let shot = played
            .filter(|f| [FALL / 3, FALL - 1, FALL + SETTLE].contains(f))
            .and(o.png.as_ref());
        let start = Instant::now();
        let image = with_offscreen_frame(renderer, o.size, &mut engine, &mut models, |r, f| {
            let mut f = f.clone();
            f.post = post.clone();
            f.time = frame as f32 / FPS as f32;
            if shot.is_some() {
                return r.render_3d(&f).map(Some);
            }
            if o.draw {
                r.draw_3d(&f)?;
            }
            Ok::<_, RenderError>(None)
        })?;
        let cpu = start.elapsed().as_secs_f64() * 1e3;
        renderer.gpu().wait_idle()?;
        if let (Some(image), Some(dir)) = (image, shot) {
            std::fs::create_dir_all(dir)?;
            let name = format!(
                "{bodies}-{}-{frame:03}.png",
                if shown { "chair" } else { "os" }
            );
            std::fs::write(dir.join(name), image.to_png()?)?;
            continue;
        }
        let report = engine.world.get_resource::<Detail>().map(Detail::report);
        let flesh = report
            .iter()
            .flat_map(|r| &r.systems)
            .find(|s| s.name == "flesh");
        let profile = renderer.renderer_3d()?.profile();
        let cost = Cost {
            tick,
            cpu,
            gpu: f64::from(profile.gpu_ms),
            shadows: f64::from(profile.shadow_maps_rendered),
            flesh: flesh.map_or(0.0, |s| f64::from(s.measured_ms)),
        };
        if falling {
            costs[0].push(cost);
        } else if resting {
            costs[1].push(cost);
        }
    }
    Ok(costs)
}

fn main() -> Result<()> {
    let o = parse()?;
    let assets = PathBuf::from("assets");
    if !assets.join("models/corps_reference.glb").exists() {
        bail!("assets/models/corps_reference.glb introuvable : lancer depuis la racine du dépôt");
    }
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, qualité {}",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality.name()
    );
    for &bodies in &o.bodies {
        let with = play(&mut renderer, &o, bodies, true, &assets)?;
        let without = play(&mut renderer, &o, bodies, false, &assets)?;
        for (k, name) in ["en chute", "au repos"].into_iter().enumerate() {
            let gap = |of: fn(&Cost) -> f64| spread(&with[k], of).0 - spread(&without[k], of).0;
            let (flesh, worst) = spread(&with[k], |c| c.flesh);
            println!(
                "{bodies} corps {name} : calcul {flesh:.3} ms (pire {worst:.3}) ; image {:+.3} ms de processeur, {:+.3} ms de carte graphique ; tick {:.2} ms",
                gap(|c| c.cpu),
                gap(|c| c.gpu),
                spread(&with[k], |c| c.tick).1,
            );
            // Un corps au repos avec sa chair garde aussi son ombre : l'écart peut être négatif.
            let whole = |costs: &[Cost]| (spread(costs, |c| c.cpu).0, spread(costs, |c| c.gpu).0);
            let ((cpu, gpu), (bare_cpu, bare_gpu)) = (whole(&with[k]), whole(&without[k]));
            println!(
                "    image entière : {cpu:.3} ms de processeur et {gpu:.3} ms de carte graphique avec la chair, {bare_cpu:.3} et {bare_gpu:.3} sans ; ombres redessinées : {} et {}",
                spread(&with[k], |c| c.shadows).0,
                spread(&without[k], |c| c.shadows).0,
            );
        }
    }
    Ok(())
}
