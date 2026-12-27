//! Ce que des animaux ajoutent à une image entière, calcul et dessin (phase 199) : la même
//! prairie vide, avec cent cerfs proches, avec cinq mille étourneaux, avec cinq mille sardines.
//! Les nuées sont comparées à la même vue du ciel sans elles.
//!
//! `cargo run --release -p client --example banc_animaux_image -- [qualité] [images] [passages]
//! [dossier]` : `high`, 300 et 3 par défaut, en 1920x1080 ; `dossier` reçoit une image de chaque
//! version. Les versions se relaient, pour qu'une carte qui chauffe ne fausse pas l'écart.

#![allow(clippy::print_stdout)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::Vec3;
use se_core::Engine;
use se_ecs::{Camera3d, HerdMember, Transform3d};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::{Value, json};

const SIZE: (u32, u32) = (1920, 1080);
/// Images avant la mesure.
const WARMUP: u32 = 90;
/// Images par tick du jeu (60 images par seconde).
const PER_TICK: u32 = 3;
const KINDS: [&str; 5] = ["vide", "ciel", "cerfs", "etourneaux", "sardines"];

/// Les nuées volent haut : la même vue sans elles sert de référence.
fn looks_up(kind: &str) -> bool {
    !matches!(kind, "vide" | "cerfs")
}

/// Temps moyens (ms).
#[derive(Default)]
struct Spent {
    gpu: f64,
    /// Préparer l'image et envoyer ses ordres de dessin.
    cpu: f64,
    passes: BTreeMap<String, f64>,
}

fn spawn(engine: &mut Engine, components: &Value) -> Result<()> {
    let mut entity = engine.world.spawn_empty();
    for (name, value) in components.as_object().into_iter().flatten() {
        engine.registry.insert(&mut entity, name, value.clone())?;
    }
    let entity = entity.id();
    se_ecs::ensure_id(&mut engine.world, entity);
    Ok(())
}

fn scene(assets: &Path, kind: &str) -> Result<Engine> {
    let mut engine = Engine::new(20.0)?;
    se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())?;
    se_anim::install_anim(&mut engine, assets, true)?;
    let config = se_gameplay::GameplayConfig::new(assets.join("resources"));
    se_gameplay::install(&mut engine, config)?;
    let ground = json!({
        "Model3d": {"model": "@cube"},
        "Material3d": {"base_color": [0.075, 0.09, 0.03, 1.0], "roughness": 0.95},
        "Transform3d": {"translation": [0, -0.5, 0], "scale": [1000, 1, 1000]},
        "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}
    });
    spawn(&mut engine, &ground)?;
    let flock = |species: &str| {
        json!({
            "Transform3d": {"translation": [0, 45, -110]},
            "Flock": {"species": species, "count": 5000, "radius": 60.0, "seed": 1}
        })
    };
    match kind {
        "cerfs" => {
            for (i, x) in [-14.0, 14.0].into_iter().enumerate() {
                let herd = json!({
                    "Transform3d": {"translation": [x, 0, -26]},
                    "Herd": {"species": "deer", "ages": [0, 50], "home": [x, -26], "range": 8, "seed": i}
                });
                spawn(&mut engine, &herd)?;
            }
        }
        "etourneaux" => spawn(&mut engine, &flock("starling"))?,
        "sardines" => spawn(&mut engine, &flock("sardine"))?,
        _ => {}
    }
    // Les animaux du troupeau apparaissent, et leurs pas s'installent.
    engine.run_ticks(60);
    Ok(engine)
}

fn measure(
    renderer: &mut OffscreenRenderer,
    (assets, kind): (&Path, &str),
    (quality, frames): (Quality, u32),
    png: Option<&Path>,
) -> Result<Spent> {
    let mut engine = scene(assets, kind)?;
    let world = &mut engine.world;
    let animals = world.query::<&HerdMember>().iter(world).count();
    if kind == "cerfs" {
        println!("  {animals} cerfs");
    }
    let up = if looks_up(kind) { 20.0 } else { -6.0 };
    let mut place = Transform3d::from_xyz(0.0, 3.0, 0.0);
    place.rotation = Vec3::new(up, 0.0, 0.0);
    world.spawn((Camera3d::default(), place));
    let post = PostSettings::preset(quality);
    let mut models = SceneModels::new(assets.to_path_buf());
    let mut out = Spent::default();
    for frame in 0..WARMUP + frames {
        if frame % PER_TICK == 0 {
            engine.tick();
        }
        let shot = png.filter(|_| frame + 1 == WARMUP + frames);
        let start = Instant::now();
        let image = with_offscreen_frame(renderer, SIZE, &mut engine, &mut models, |r, f| {
            let mut f = f.clone();
            f.post = post.clone();
            f.time = frame as f32 / 60.0;
            if shot.is_some() {
                return r.render_3d(&f).map(Some);
            }
            r.draw_3d(&f)?;
            Ok::<_, RenderError>(None)
        })?;
        let cpu = start.elapsed().as_secs_f64() * 1000.0;
        renderer.gpu().wait_idle()?;
        if let (Some(image), Some(dir)) = (image, shot) {
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join(format!("{kind}.png")), image.to_png()?)?;
        } else if frame >= WARMUP {
            let profile = renderer.renderer_3d()?.profile();
            out.gpu += f64::from(profile.gpu_ms);
            out.cpu += cpu;
            for pass in &profile.passes {
                *out.passes.entry(pass.name.clone()).or_default() += f64::from(pass.ms);
            }
        }
    }
    let n = f64::from(frames - u32::from(png.is_some()));
    out.gpu /= n;
    out.cpu /= n;
    out.passes.values_mut().for_each(|ms| *ms /= n);
    Ok(out)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let quality = args.next().unwrap_or_else(|| "high".to_owned());
    let quality =
        Quality::parse(&quality).with_context(|| format!("qualité « {quality} » inconnue"))?;
    let mut number = |or: u32| args.next().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (frames, rounds) = (number(300).max(2), number(3).max(1));
    let folder = args.next().map(PathBuf::from);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut renderer = OffscreenRenderer::new(SIZE.0, SIZE.1).context("pas de carte graphique")?;
    println!(
        "{}, 1920x1080, {}, {rounds} fois {frames} images",
        renderer.gpu().adapter_summary(),
        quality.name()
    );
    // Une première scène pour rien : les programmes graphiques se préparent.
    measure(&mut renderer, (&assets, "cerfs"), (quality, 2), None)?;
    let mut gaps: BTreeMap<&str, Vec<(f64, f64)>> = BTreeMap::new();
    for round in 0..rounds as usize {
        println!("passage {}", round + 1);
        let mut spent = BTreeMap::new();
        for k in 0..KINDS.len() {
            let kind = KINDS[(k + round) % KINDS.len()];
            let png = folder.as_deref().filter(|_| round == 0);
            let s = measure(&mut renderer, (&assets, kind), (quality, frames), png)?;
            println!(
                "  {kind:<10} carte {:.3} ms, processeur {:.3} ms",
                s.gpu, s.cpu
            );
            spent.insert(kind, s);
        }
        for kind in &KINDS[2..] {
            let empty = &spent[if looks_up(kind) { "ciel" } else { "vide" }];
            let s = &spent[kind];
            let gap = (s.gpu - empty.gpu, s.cpu - empty.cpu);
            gaps.entry(kind).or_default().push(gap);
            let mut passes: Vec<_> = (s.passes.iter())
                .map(|(name, ms)| {
                    (
                        ms - empty.passes.get(name).copied().unwrap_or_default(),
                        name,
                    )
                })
                .collect();
            passes.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
            let shown: Vec<_> = (passes.iter().take(4))
                .map(|(ms, name)| format!("{name} {ms:+.3}"))
                .collect();
            println!("    {kind} en plus, carte : {}", shown.join(", "));
        }
    }
    for (kind, mut all) in gaps {
        all.sort_unstable_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        let (gpu, cpu) = all[all.len() / 2];
        println!(
            "{kind} en plus (médiane) : carte {gpu:+.3} ms, processeur {cpu:+.3} ms par image"
        );
    }
    Ok(())
}
