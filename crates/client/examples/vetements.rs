//! Vêtements vivants (phase 189) à l'écran, sans fenêtre : images pour l'œil ou coût.
//!
//! ```text
//! cargo run --release -p client --example vetements -- film dossier [--people 0,1,2,3] [--away 4] [--eye 1.5] [--seconds 4] [--size 1280x720]
//! cargo run --release -p client --example vetements -- cost [--bodies 10,100] [--size 1920x1080] [--stages] [--shot dossier]
//! ```
//!
//! `film` écrit les images d'une petite scène : corps réaliste qui court, marche et s'arrête,
//! personnages du catalogue, drapeau. `cost` donne le prix des tenues (deux vêtements par corps)
//! de près, en foule et au repos ; avec `--stages`, le temps de chaque étape du calcul ; avec
//! `--shot`, l'image de chaque mesure.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use client::clothes_view::LivingClothes;
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{DVec3, Vec3};
use se_core::Engine;
use se_ecs::{
    Camera3d, Clothes, ClothesReport, DirectionalLight, Environment, Garment, Model3d, Transform3d,
    WindCloth,
};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::json;

const FPS: u32 = 30;
/// Images sans aucun tissu calculé pour dire que tous sont posés, et la plus longue attente.
const SETTLED: u32 = 60;
const LONGEST: u32 = 7200;
const BODY: &str = "models/corps_reference.glb";

struct Options {
    folder: Option<PathBuf>,
    bodies: Vec<u32>,
    /// Personnages du film, par rang.
    people: Vec<usize>,
    /// Distance (m) de la caméra du film.
    away: Option<f64>,
    /// Sa hauteur (m).
    eye: f64,
    size: (u32, u32),
    seconds: f32,
    quality: Quality,
    /// Détaille le coût étape par étape.
    stages: bool,
    /// Dossier où écrire l'image de chaque mesure.
    shot: Option<PathBuf>,
}

fn parse() -> Result<Options> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let mut o = Options {
        folder: None,
        bodies: vec![10, 100],
        people: vec![0, 1, 2, 3],
        away: None,
        eye: 1.5,
        size: (1280, 720),
        seconds: 4.0,
        quality: Quality::High,
        stages: false,
        shot: None,
    };
    match mode.as_str() {
        "film" => o.folder = Some(args.next().context("film : dossier attendu")?.into()),
        "cost" => o.size = (1920, 1080),
        _ => bail!("mode « {mode} » inconnu ; modes : film, cost"),
    }
    while let Some(arg) = args.next() {
        if arg == "--stages" {
            o.stages = true;
            continue;
        }
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--bodies" => {
                o.bodies = (value.split(','))
                    .map(|n| n.trim().parse().context("--bodies : nombres attendus"))
                    .collect::<Result<_>>()?;
            }
            "--people" => {
                o.people = (value.split(','))
                    .map(|n| {
                        n.trim()
                            .parse()
                            .context("--people : rangs attendus (0 à 3)")
                    })
                    .collect::<Result<_>>()?;
            }
            "--shot" => o.shot = Some(value.into()),
            "--eye" => o.eye = value.parse()?,
            "--away" => o.away = Some(value.parse()?),
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1920x1080)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--seconds" => o.seconds = value.parse()?,
            "--quality" => {
                o.quality = Quality::parse(&value)
                    .with_context(|| format!("qualité « {value} » inconnue"))?;
            }
            other => bail!(
                "option « {other} » inconnue ; options : --bodies, --people, --away, --eye, --size, --seconds, --quality, --stages, --shot"
            ),
        }
    }
    Ok(o)
}

fn engine(assets: &Path) -> Result<Engine> {
    let mut engine = Engine::new(30.0)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_character::register_character_components(&mut engine.registry)?;
    se_wind::install_wind(&mut engine);
    se_nav::install_nav(&mut engine)?;
    se_anim::install_anim(&mut engine, assets.to_path_buf(), true)?;
    se_detail::install_detail(&mut engine);
    let mut ground = Transform3d::at(DVec3::new(0.0, 0.0, 0.0));
    ground.scale = Vec3::new(80.0, 1.0, 80.0);
    let mut floor = Model3d::new("@plan");
    floor.tint = [0.16, 0.18, 0.15, 1.0];
    engine.world.spawn((ground, floor));
    engine.world.spawn(DirectionalLight {
        direction: Vec3::new(-0.5, -1.0, -0.7),
        ..DirectionalLight::default()
    });
    Ok(engine)
}

fn camera(engine: &mut Engine, eye: [f64; 3], pitch: f32) {
    let mut at = Transform3d::at(DVec3::from(eye));
    at.rotation = Vec3::new(pitch, 0.0, 0.0);
    engine.world.spawn((Camera3d::default(), at));
}

fn garment(name: &str, change: impl Fn(&mut Garment)) -> Garment {
    let mut g = Garment::new(name);
    change(&mut g);
    g
}

fn person(
    engine: &mut Engine,
    (at, yaw): ([f64; 3], f32),
    clip: &str,
    pieces: Vec<Garment>,
) -> Result<()> {
    let mut place = Transform3d::at(DVec3::from(at));
    place.rotation = Vec3::new(0.0, yaw, 0.0);
    let entity = engine.world.spawn((place, Clothes { pieces })).id();
    let mut entity = engine.world.entity_mut(entity);
    entity.insert(Model3d::new(BODY));
    // Sans clip, le corps garde sa pose de repos.
    if !clip.is_empty() {
        let animator = json!({ "clip": clip });
        engine.registry.insert(&mut entity, "Animator", animator)?;
    }
    Ok(())
}

/// La petite scène du film, dans une brise.
fn stage(people: &[usize], (away, eye): (Option<f64>, f64), assets: &Path) -> Result<Engine> {
    let mut engine = engine(assets)?;
    engine.world.spawn(Environment {
        wind: [5.0, 0.0],
        gusts: 1.0,
        ..Environment::default()
    });
    // Chacun court ou marche sur place, vu de trois quarts, de face ou de dos.
    let outfits = [
        ("course", 235.0, vec![("tshirt", 1.5), ("short", 1.0)]),
        (
            "marche",
            200.0,
            vec![("tshirt", 1.0), ("veste", 1.2), ("pantalon", 1.0)],
        ),
        ("marche", 150.0, vec![("robe", 1.0)]),
        (
            "marche",
            30.0,
            vec![("chemise", 1.0), ("pantalon", 1.0), ("cape", 1.0)],
        ),
    ];
    let kept = (outfits.into_iter().enumerate())
        .filter(|(k, _)| people.contains(k))
        .map(|(_, outfit)| outfit);
    let middle = (people.len() as f64 - 1.0) * 0.5;
    for (k, (clip, yaw, pieces)) in kept.enumerate() {
        let pieces = (pieces.into_iter())
            .map(|(name, ease)| garment(name, |g| g.ease = ease))
            .collect();
        let at = [(k as f64 - middle) * 1.15, 0.0, 0.0];
        person(&mut engine, (at, yaw), clip, pieces)?;
    }
    engine.world.spawn((
        Transform3d::at(DVec3::new(-0.75, 2.9, -1.8)),
        WindCloth {
            color: [0.0, 0.02, 0.3],
            stripes: vec![[0.9; 3], [0.7, 0.0, 0.02]],
            ..WindCloth::default()
        },
    ));
    let away = away.unwrap_or(if people.len() > 2 { 4.0 } else { 3.1 });
    camera(&mut engine, [0.0, eye, away], -8.0);
    Ok(engine)
}

fn film(renderer: &mut OffscreenRenderer, o: &Options, folder: &Path, assets: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut engine = stage(&o.people, (o.away, o.eye), assets)?;
    let mut models = SceneModels::new(assets.to_path_buf());
    let post = PostSettings::preset(o.quality);
    let mut kept = 0;
    let most = (o.seconds * FPS as f32) as u32;
    for frame in 0..100_000 {
        engine.advance(Duration::from_secs_f64(1.0 / f64::from(FPS)));
        let ready = (engine.world.get_resource::<ClothesReport>())
            .is_some_and(|r| !r.0.is_empty() && r.0.values().all(|s| s.state != "taille"));
        if !ready {
            // Le tailleur travaille sur un autre fil : la scène attend.
            std::thread::sleep(Duration::from_millis(100));
        } else if kept % 10 == 0 {
            let report = &engine.world.resource::<ClothesReport>().0;
            for seen in report.values() {
                println!("{frame} : {seen:?}");
            }
        }
        let dressed = (engine.world.get_resource::<ClothesReport>())
            .is_some_and(|r| ready && r.0.values().all(|s| s.state != "habille"));
        let start = std::time::Instant::now();
        let image = with_offscreen_frame(renderer, o.size, &mut engine, &mut models, |r, f| {
            let mut f = f.clone();
            f.post = post.clone();
            f.time = frame as f32 / FPS as f32;
            if dressed {
                return r.render_3d(&f).map(Some);
            }
            r.draw_3d(&f)?;
            Ok::<_, RenderError>(None)
        })?;
        if let Some(image) = image {
            if let Some(clothes) = engine.world.get_non_send::<LivingClothes>() {
                println!(
                    "image {kept} : tissu {:.0} ms, processeur {:.1} ms, image entière {:.0} ms",
                    clothes.gpu_ms().unwrap_or(0.0),
                    clothes.cpu_ms(),
                    start.elapsed().as_secs_f64() * 1e3
                );
            }
            std::fs::write(folder.join(format!("{kept:04}.png")), image.to_png()?)?;
            kept += 1;
            if kept >= most {
                break;
            }
        }
    }
    Ok(())
}

fn median(all: &mut [f64]) -> (f64, f64) {
    all.sort_by(f64::total_cmp);
    let at = |part: f64| {
        let i = (all.len() as f64 * part) as usize;
        all.get(i.min(all.len().saturating_sub(1))).copied()
    };
    (at(0.5).unwrap_or(0.0), at(0.99).unwrap_or(0.0))
}

/// `bodies` corps en t-shirt et short, qui courent ou restent immobiles.
fn crowd(bodies: u32, clip: &str, assets: &Path) -> Result<Engine> {
    let mut engine = engine(assets)?;
    let side = (bodies as f32).sqrt().ceil();
    for i in 0..bodies {
        let x = (i as f32 % side - (side - 1.0) * 0.5) * 1.2;
        let z = -(i as f32 / side).floor() * 1.2;
        let at = [f64::from(x), 0.0, f64::from(z)];
        let pieces = vec![Garment::new("tshirt"), Garment::new("short")];
        person(&mut engine, (at, 20.0), clip, pieces)?;
    }
    camera(&mut engine, [0.0, 1.8, 3.4], -9.0);
    Ok(engine)
}

fn cost(renderer: &mut OffscreenRenderer, o: &Options, assets: &Path) -> Result<()> {
    for &bodies in &o.bodies {
        for (clip, name) in [("course", "en course"), ("", "immobiles")] {
            let mut engine = crowd(bodies, clip, assets)?;
            let mut models = SceneModels::new(assets.to_path_buf());
            let post = PostSettings::preset(o.quality);
            let mut found = (Vec::new(), Vec::new());
            let mut calm = 0;
            // Au repos : images depuis que plus aucun tissu n'est calculé, et avant cela.
            let (mut idle, mut settling) = (0, 0);
            for frame in 0..20_000 {
                engine.advance(Duration::from_secs_f64(1.0 / 60.0));
                with_offscreen_frame(renderer, o.size, &mut engine, &mut models, |r, f| {
                    let mut f = f.clone();
                    f.post = post.clone();
                    f.time = frame as f32 / 60.0;
                    r.draw_3d(&f)
                })?;
                renderer.gpu().wait_idle()?;
                let report = &engine.world.resource::<ClothesReport>().0;
                let ready = report.len() == bodies as usize
                    && (report.values()).all(|s| !matches!(s.state, "taille" | "habille"));
                if !ready {
                    if report.values().any(|s| s.state == "taille") {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    continue;
                }
                calm += 1;
                let wait = if clip.is_empty() {
                    // Une foule se pose quelques personnages à la fois : attendre le dernier.
                    let moving = report.values().any(|s| s.state == "simule");
                    idle = if moving { 0 } else { idle + 1 };
                    if idle < SETTLED && calm < LONGEST {
                        settling = calm;
                        continue;
                    }
                    settling
                } else {
                    120
                };
                if calm < wait {
                    continue;
                }
                let clothes = engine.world.get_non_send::<LivingClothes>();
                let clothes = clothes.context("aucune tenue calculée")?;
                found.0.push(f64::from(clothes.gpu_ms().unwrap_or(0.0)));
                found.1.push(clothes.cpu_ms());
                if calm > wait + 240 {
                    break;
                }
            }
            let mut states = std::collections::BTreeMap::new();
            for s in engine.world.resource::<ClothesReport>().0.values() {
                *states.entry(s.state).or_insert(0) += 1;
            }
            let ((gpu, gpu_most), (cpu, cpu_most)) = (median(&mut found.0), median(&mut found.1));
            println!(
                "{bodies} corps {name}, deux vêtements : carte graphique {gpu:.3} ms (pire {gpu_most:.3}), processeur {cpu:.3} ms (pire {cpu_most:.3}) ; {states:?}"
            );
            if clip.is_empty() {
                let seconds = settling.saturating_sub(SETTLED) as f32 / 60.0;
                match settling + 1 < LONGEST {
                    true => println!("    dernier tissu posé après {seconds:.1} s"),
                    false => println!("    des tissus bougent encore après {seconds:.1} s"),
                }
            }
            if let Some(folder) = &o.shot {
                std::fs::create_dir_all(folder)?;
                let image =
                    with_offscreen_frame(renderer, o.size, &mut engine, &mut models, |r, f| {
                        let mut f = f.clone();
                        f.post = post.clone();
                        r.render_3d(&f)
                    })?;
                let place = folder.join(format!("{bodies}-{}.png", name.replace(' ', "-")));
                std::fs::write(&place, image.to_png()?)?;
                println!("    image : {}", place.display());
            }
            if o.stages {
                stages(renderer, o, &mut engine, &mut models)?;
            }
        }
    }
    Ok(())
}

/// Temps de chaque étape du tissu, en moyenne sur dix images.
fn stages(
    renderer: &mut OffscreenRenderer,
    o: &Options,
    engine: &mut Engine,
    models: &mut SceneModels,
) -> Result<()> {
    const IMAGES: u32 = 10;
    let mut sum = std::collections::BTreeMap::new();
    for _ in 0..IMAGES {
        if let Some(mut clothes) = engine.world.get_non_send_mut::<LivingClothes>() {
            clothes.profile(true);
        }
        engine.advance(Duration::from_secs_f64(1.0 / 60.0));
        with_offscreen_frame(renderer, o.size, engine, models, |r, f| r.draw_3d(f))?;
        let clothes = engine.world.get_non_send::<LivingClothes>();
        for c in clothes.map(LivingClothes::stage_costs).unwrap_or_default() {
            let all = sum.entry(c.name).or_insert((0, 0, 0.0));
            *all = (all.0 + c.launches, all.1 + c.groups, all.2 + c.ms);
        }
    }
    if let Some(mut clothes) = engine.world.get_non_send_mut::<LivingClothes>() {
        clothes.profile(false);
    }
    for (name, (launches, groups, ms)) in sum {
        println!(
            "    {name:13} {:7.3} ms, {:4} lancements, {:6} groupes",
            ms / f64::from(IMAGES),
            launches / IMAGES,
            groups / IMAGES
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let o = parse()?;
    let assets = PathBuf::from("assets");
    if !assets.join(BODY).exists() {
        bail!("assets/{BODY} introuvable : lancer depuis la racine du dépôt");
    }
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!("{}", renderer.gpu().adapter_summary());
    match &o.folder {
        Some(folder) => film(&mut renderer, &o, folder, &assets),
        None => cost(&mut renderer, &o, &assets),
    }
}
