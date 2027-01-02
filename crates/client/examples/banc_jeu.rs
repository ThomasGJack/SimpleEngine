//! Temps de chaque passe sur la scène d'un jeu, caméra et voitures en mouvement, sans fenêtre.
//!
//! ```text
//! cargo run --release -p client --example banc_jeu -- --project demos/dernier-virage
//!     [--scene scenes/rassemblement.sescene] [--quality low,high] [--size 1600x900]
//!     [--frames 120] [--set '{"lueur":{"enabled":false}}'] [--png dossier] [--at 0,5]
//!     [--cine cine/travelling.secine] [--warmup 90] [--beside yes] [--shaders later] [--cache dossier]
//! ```
//!
//! La caméra suit le tracé d'une course (`TrackPoint`), voitures devant elle ; sans tracé, elle
//! tourne autour des véhicules garés. `--set` change des réglages du rendu, pour mesurer ce que
//! coûte un effet. `--cine` suit la caméra d'une cinématique, en huit extraits répartis sur sa
//! durée : même trajet, donc mêmes images d'une version à l'autre. `--warmup` : images d'attente
//! avant la mesure. `--at x,z` pose la caméra à cet endroit et ne la bouge plus (joueur à l'arrêt ;
//! l'eau et le ciel continuent) : la ligne « modèles » dit alors si la mémoire vidéo tient la
//! scène, ou si des modèles y entrent et en sortent sans fin. `--png` enregistre huit images réparties sur le parcours : lancer deux fois et
//! les comparer montre ce qu'un changement du moteur a fait à l'image. `--beside yes` charge les
//! modèles comme une fenêtre (préparés à côté) ; `--cache` y ajoute le cache des assets préparés
//! (images compressées), rempli avant la mesure.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::Vec3;
use se_cine::Cinematic;
use se_core::Engine;
use se_ecs::prelude::{Entity, With};
use se_ecs::{Camera3d, RenderInfo, Transform3d};
use se_race::TrackPoint;
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use se_vehicle::Vehicle;
use serde_json::Value;

/// Images avant la mesure : éclairage indirect installé, historiques remplis.
const WARMUP: u32 = 90;
/// Images par seconde simulées, et vitesse de la caméra (m/s).
const FPS: f32 = 60.0;
const SPEED: f32 = 40.0;
/// Images enregistrées par `--png`.
const SHOTS: u32 = 8;

struct Options {
    project: PathBuf,
    scene: Option<String>,
    qualities: Vec<Quality>,
    size: (u32, u32),
    frames: u32,
    set: Option<Value>,
    png: Option<PathBuf>,
    at: Option<Vec3>,
    cine: Option<Cinematic>,
    warmup: u32,
    /// Ne pas finir les shaders avant la mesure : sur un rendu logiciel, cela prend des minutes.
    shaders_later: bool,
    beside: bool,
    cache: Option<PathBuf>,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        project: PathBuf::new(),
        scene: None,
        qualities: vec![Quality::High],
        size: (1600, 900),
        frames: 120,
        set: None,
        png: None,
        at: None,
        cine: None,
        warmup: WARMUP,
        shaders_later: false,
        beside: false,
        cache: None,
    };
    let mut cine = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--project" => o.project = value.into(),
            "--scene" => o.scene = Some(value),
            "--quality" => {
                o.qualities = value
                    .split(',')
                    .map(|q| Quality::parse(q).with_context(|| format!("qualité « {q} » inconnue")))
                    .collect::<Result<_>>()?;
            }
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1600x900)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--frames" => o.frames = value.parse::<u32>()?.max(SHOTS),
            "--set" => o.set = Some(serde_json::from_str(&value)?),
            "--cine" => cine = Some(value),
            "--warmup" => o.warmup = value.parse()?,
            "--shaders" => o.shaders_later = value == "later",
            "--beside" => o.beside = value == "yes",
            "--cache" => {
                o.beside = true;
                o.cache = Some(value.into());
            }
            "--png" => o.png = Some(value.into()),
            "--at" => {
                let (x, z) = value
                    .split_once(',')
                    .context("--at : x,z attendu (ex. 0,5)")?;
                o.at = Some(Vec3::new(x.trim().parse()?, 0.0, z.trim().parse()?));
            }
            other => bail!(
                "option « {other} » inconnue ; options : --project, --scene, --quality, --size, --frames, --set, --png, --at, --cine, --warmup, --beside, --shaders, --cache"
            ),
        }
    }
    if o.project.as_os_str().is_empty() {
        bail!("--project attend le dossier d'un jeu, ex. demos/dernier-virage");
    }
    if let Some(name) = cine {
        let text = std::fs::read_to_string(o.project.join("assets").join(&name))
            .with_context(|| format!("cinématique « {name} » illisible dans les assets"))?;
        o.cine = Some(Cinematic::from_json(&text, &name)?);
    }
    Ok(o)
}

/// Parcours fermé, en points rapprochés.
struct Path(Vec<Vec3>);

impl Path {
    fn new(world: &mut se_ecs::world::World) -> Self {
        let mut points: Vec<(u32, Vec3)> = world
            .query::<(&TrackPoint, &Transform3d)>()
            .iter(world)
            .map(|(p, t)| (p.index, t.translation))
            .collect();
        points.sort_by_key(|(i, _)| *i);
        let ring: Vec<Vec3> = if points.len() >= 4 {
            points.into_iter().map(|(_, p)| p).collect()
        } else {
            let parked: Vec<Vec3> = world
                .query_filtered::<&Transform3d, With<Vehicle>>()
                .iter(world)
                .map(|t| t.translation)
                .collect();
            let center = parked.iter().sum::<Vec3>() / parked.len().max(1) as f32;
            (0..12)
                .map(|i| {
                    let a = i as f32 / 12.0 * std::f32::consts::TAU;
                    center + Vec3::new(a.cos() * 40.0, 0.0, a.sin() * 16.0)
                })
                .collect()
        };
        let n = ring.len();
        let at = |i: usize| ring[i % n];
        let mut dense = Vec::new();
        for i in 0..n {
            let (a, b, c, d) = (at(i + n - 1), at(i), at(i + 1), at(i + 2));
            for k in 0..64 {
                let t = k as f32 / 64.0;
                dense.push(
                    0.5 * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (3.0 * b - a - 3.0 * c + d) * t * t * t),
                );
            }
        }
        Self(dense)
    }

    /// Point à `distance` mètres du départ.
    fn at(&self, distance: f32) -> Vec3 {
        let n = self.0.len();
        let length: f32 = (0..n)
            .map(|i| self.0[i].distance(self.0[(i + 1) % n]))
            .sum();
        let mut left = distance.rem_euclid(length.max(1.0));
        for i in 0..n {
            let (a, b) = (self.0[i], self.0[(i + 1) % n]);
            let step = a.distance(b);
            if left <= step {
                return a.lerp(b, left / step.max(1e-6));
            }
            left -= step;
        }
        self.0[0]
    }
}

fn face(place: &mut Transform3d, from: Vec3, to: Vec3) {
    let ahead = (to - from).normalize_or(Vec3::NEG_Z);
    place.translation = from;
    place.rotation = Vec3::new(
        ahead.y.asin().to_degrees(),
        (-ahead.x).atan2(-ahead.z).to_degrees(),
        0.0,
    );
}

fn merge(all: &mut Value, patch: &Value) {
    match (all, patch) {
        (Value::Object(all), Value::Object(patch)) => {
            for (k, v) in patch {
                merge(all.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (all, patch) => *all = patch.clone(),
    }
}

fn settings(quality: Quality, patch: Option<&Value>) -> Result<PostSettings> {
    let mut all = serde_json::to_value(PostSettings::preset(quality))?;
    if let Some(patch) = patch {
        merge(&mut all, patch);
    }
    serde_json::from_value(all).context("--set : réglage inconnu")
}

/// Charge la scène sans les composants que seul le serveur du jeu connaît (portes, zones,
/// habitants…) : ils ne se dessinent pas.
fn load(engine: &mut Engine, path: &std::path::Path) -> Result<()> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("scène « {} » illisible", path.display()))?;
    let mut scene: Value = serde_json::from_str(&text)
        .with_context(|| format!("scène « {} » : JSON invalide", path.display()))?;
    let mut unknown = std::collections::BTreeSet::new();
    for entity in scene["entities"].as_array_mut().into_iter().flatten() {
        if let Some(components) = entity["components"].as_object_mut() {
            components.retain(|name, _| {
                let known = engine.registry.contains(name);
                if !known {
                    unknown.insert(name.clone());
                }
                known
            });
        }
    }
    if !unknown.is_empty() {
        let names: Vec<&str> = unknown.iter().map(String::as_str).collect();
        println!("composants du serveur ignorés : {}", names.join(", "));
    }
    let origin = format!("« {} »", path.display());
    let text = scene.to_string();
    se_core::load_scene_str(&mut engine.world, &engine.registry, &text, &origin)?;
    Ok(())
}

fn main() -> Result<()> {
    let o = parse()?;
    se_render::set_prepared_cache_dir(o.cache.clone());
    let assets = o.project.join("assets");
    let scene = match &o.scene {
        Some(scene) => scene.clone(),
        None => {
            let file = std::fs::read_dir(&o.project)?
                .filter_map(|e| Some(e.ok()?.path()))
                .find(|p| p.extension().is_some_and(|e| e == "seproj"))
                .context("aucun .seproj dans --project")?;
            let project: toml::Value = toml::from_str(&std::fs::read_to_string(file)?)?;
            project["start_scene"]
                .as_str()
                .context("start_scene absent du .seproj")?
                .to_owned()
        }
    };
    if let Some(dir) = &o.png {
        std::fs::create_dir_all(dir)?;
    }
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, {} images",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.frames
    );
    for quality in &o.qualities {
        let post = settings(*quality, o.set.as_ref())?;
        let mut engine = Engine::new(20.0)?;
        se_race::install(&mut engine)?;
        se_terrain::install_terrain_solids(&mut engine, &assets)?;
        load(&mut engine, &assets.join(&scene))?;
        let world = &mut engine.world;
        let path = Path::new(world);
        let race = world.query::<&TrackPoint>().iter(world).next().is_some();
        let cars: Vec<Entity> = world
            .query_filtered::<Entity, (With<Vehicle>, With<Transform3d>)>()
            .iter(world)
            .filter(|_| race)
            .collect();
        let camera = world
            .query_filtered::<Entity, (With<Camera3d>, With<Transform3d>)>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Camera3d::default(), Transform3d::default()))
                    .id()
            });
        let mut models = if o.beside {
            SceneModels::beside_game(assets.clone())
        } else {
            SceneModels::new(assets.clone())
        };
        // Toute la scène arrivée et ses images compressées, avant les images d'attente.
        let mut arriving = o.beside;
        while arriving {
            with_offscreen_frame(&mut renderer, o.size, &mut engine, &mut models, |r, f| {
                let mut f = f.clone();
                f.post = post.clone();
                r.draw_3d(&f)
            })?;
            arriving = models.coming().is_some() || se_render::images_to_lighten() > 0;
        }
        let mut passes: Vec<(String, f64)> = Vec::new();
        let mut stages: Vec<(String, f64)> = Vec::new();
        let (mut gpu, mut cpu, mut counts) = (0.0, 0.0, Value::Null);
        let mut shadows = (0u64, 0.0f64);
        // Secondes à finir les shaders avant la mesure, puis millisecondes à en attendre pendant.
        let mut shaders = (0.0, 0.0);
        let mut whole: Vec<f64> = Vec::new();
        let (mut moved, mut memory) = ((0, 0), String::new());
        for frame in 0..o.warmup + o.frames {
            // Le tour complet tient dans la mesure, à vitesse constante entre deux images.
            let time = frame as f32 / FPS;
            let jump = frame.saturating_sub(o.warmup) * SHOTS / o.frames;
            let along = time * SPEED * if race { 1.0 } else { 0.1 } + jump as f32 * 170.0;
            let world = &mut engine.world;
            for (i, car) in cars.iter().enumerate() {
                let ahead = along + 8.0 + i as f32 * 9.0;
                if let Some(mut place) = world.get_mut::<Transform3d>(*car) {
                    face(&mut place, path.at(ahead), path.at(ahead + 2.0));
                }
            }
            if let Some(mut place) = world.get_mut::<Transform3d>(camera) {
                let up = Vec3::Y * if race { 3.0 } else { 1.8 };
                let (from, to) = match o.at {
                    Some(at) => (at, at + Vec3::NEG_Z * 20.0),
                    None => (path.at(along), path.at(along + 20.0)),
                };
                face(&mut place, from + up, to + up * 0.6);
            }
            let every = o.frames / SHOTS;
            if let Some(cine) = &o.cine {
                let inside = frame.saturating_sub(o.warmup) % every;
                let start = f64::from(jump) * cine.duration / f64::from(SHOTS);
                let pose = cine.camera_at(start + f64::from(inside) / f64::from(FPS));
                let eye = pose
                    .eye
                    .context("la cinématique n'a pas de piste « eye »")?;
                if let Some(mut place) = world.get_mut::<Transform3d>(camera) {
                    place.translation = eye.into();
                }
                if let (Some(mut lens), Some(at)) =
                    (world.get_mut::<Camera3d>(camera), pose.look_at)
                {
                    lens.target = Some(at.into());
                }
            }
            let shot = (frame.checked_sub(o.warmup))
                .filter(|f| f % every == every - 1)
                .and(o.png.as_ref());
            if frame == o.warmup && !o.shaders_later {
                // Hors écran, une image attend ses shaders au lieu de montrer l'objet plus tard : ceux
                // que la caméra découvrirait pendant la mesure se finissent ici, et se comptent à part.
                let since = std::time::Instant::now();
                let gpu = renderer.gpu().clone();
                renderer.renderer_3d()?.prepare_pipelines(&gpu, &post);
                shaders = (since.elapsed().as_secs_f64(), 0.0);
            }
            let started = std::time::Instant::now();
            let image =
                with_offscreen_frame(&mut renderer, o.size, &mut engine, &mut models, |r, f| {
                    let mut f = f.clone();
                    f.post = post.clone();
                    f.time = time;
                    if shot.is_some() {
                        return r.render_3d(&f).map(Some);
                    }
                    r.draw_3d(&f)?;
                    Ok::<_, RenderError>(None)
                })?;
            let spent = started.elapsed().as_secs_f64() * 1000.0;
            renderer.gpu().wait_idle()?;
            if let (Some(image), Some(dir)) = (image, shot) {
                let name = format!("{}-{:03}.png", quality.name(), frame - o.warmup);
                std::fs::write(dir.join(name), image.to_png()?)?;
            }
            let profile = renderer.renderer_3d()?.profile();
            let streaming = &profile.streaming;
            if frame < o.warmup {
                moved = (streaming.loads_total, streaming.evictions_total);
                continue;
            }
            if frame + 1 == o.warmup + o.frames {
                memory = format!(
                    "modèles : {:.0} Mo sur {:.0} Mo permis, {:.0} Mo pour tout garder, {:.0} Mo utiles à cette vue, {} modèles flous ; {} envois et {} retraits pendant la mesure",
                    streaming.resident_mb,
                    streaming.budget_mb,
                    streaming.full_mb,
                    streaming.useful_mb,
                    streaming.degraded_models,
                    streaming.loads_total - moved.0,
                    streaming.evictions_total - moved.1
                );
            }
            whole.push(spent);
            shaders.1 += f64::from(profile.pipelines_ms);
            gpu += f64::from(profile.gpu_ms);
            cpu += f64::from(profile.cpu_ms);
            for stage in &profile.cpu_stages {
                match stages.iter_mut().find(|(n, _)| *n == stage.name) {
                    Some(known) => known.1 += f64::from(stage.ms),
                    None => stages.push((stage.name.clone(), f64::from(stage.ms))),
                }
            }
            for pass in &profile.passes {
                match passes.iter_mut().find(|(n, _)| *n == pass.name) {
                    Some(known) => known.1 += f64::from(pass.ms),
                    None => passes.push((pass.name.clone(), f64::from(pass.ms))),
                }
            }
            if let Some(info) = engine.world.get_resource::<RenderInfo>() {
                counts = info.profile.clone();
            }
            shadows.0 += profile.shadow_triangles;
            shadows.1 += f64::from(profile.shadow_sun_drawn);
        }
        let n = f64::from(o.frames);
        println!(
            "\n{scene}, {} : GPU {:.2} ms, CPU {:.2} ms",
            quality.name(),
            gpu / n,
            cpu / n
        );
        println!("  {memory}");
        println!(
            "  ombres : {:.0} triangles et {:.2} carte du soleil redessinés par image",
            shadows.0 as f64 / n,
            shadows.1 / n
        );
        println!(
            "  shaders : {:.2} s à les finir avant la mesure, {:.0} ms à en attendre pendant",
            shaders.0, shaders.1
        );
        let device = renderer.gpu().clone();
        if let Some(spared) = renderer.renderer_3d()?.spared_shadow_rays(&device) {
            let [sun, first, second] = spared.map(|share| share * 100.0);
            println!(
                "  pixels sans rayon d'ombre à la dernière image : soleil {sun:.0} %, lampes {first:.0} % et {second:.0} %"
            );
        }
        whole.sort_by(f64::total_cmp);
        println!(
            "  {:.2} ms de processeur pour une image courante (médiane, scène et dessin)",
            whole.get(whole.len() / 2).copied().unwrap_or_default()
        );
        passes.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (name, ms) in passes {
            println!("  {:7.3} ms  {name}", ms / n);
        }
        for (name, ms) in stages {
            println!("  processeur : {:7.3} ms  {name}", ms / n);
        }
        if let Some(counts) = counts.as_object_mut() {
            counts.remove("passes");
            println!("  {}", Value::Object(counts.clone()));
        }
    }
    Ok(())
}
