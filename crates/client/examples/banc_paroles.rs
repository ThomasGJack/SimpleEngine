//! Coût des visages qui parlent et ressentent (phase 200), sans fenêtre : dix visages en gros plan, puis
//! cent personnages qui parlent entre 3 et 25 m. Chaque scène est mesurée visage vivant, puis au repos.
//!
//! ```text
//! cargo run --release -p client --example banc_paroles -- [--size 1920x1080] [--quality high]
//!     [--frames 240] [--warmup 180] [--only gros-plan|cent] [--png dossier]
//! ```
//!
//! Les émotions passent par le registre des composants : copié dans une version précédente du moteur,
//! le banc y mesure les mêmes scènes, et la différence est le prix de la phase.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{DVec3, Vec3};
use se_character::{Catalog, Figure, LipSync};
use se_core::{Engine, FixedStep, Tick};
use se_ecs::{Camera3d, DirectionalLight, Transform3d};
use se_render::{OffscreenRenderer, PostSettings, Quality};
use serde_json::json;

const LINES: [&str; 5] = [
    "Je te l'avais dit, il ne fallait pas venir ici ce soir, maintenant nous sommes perdus.",
    "Papa m'a promis une belle pomme et un bon pain, mais je n'ai rien vu venir de la matinée.",
    "Regarde là-bas, quelqu'un arrive sur la route, et il n'a pas l'air de vouloir discuter.",
    "Bob bumped into my lamp and broke the bulb, so we will climb the stairs in the dark.",
    "Quelle joie de te revoir enfin, tu m'as manqué pendant toutes ces longues années !",
];
const FEELINGS: [&str; 8] = [
    "joie",
    "tristesse",
    "peur",
    "colere",
    "surprise",
    "degout",
    "gene",
    "fatigue",
];

fn scene(close: bool, alive: bool, assets: &std::path::Path) -> Result<Engine> {
    let mut engine = Engine::new(20.0)?;
    se_character::register_character_components(&mut engine.registry)?;
    let catalog = Catalog::load(assets)?;
    engine.world.spawn(DirectionalLight {
        direction: Vec3::new(0.55, -0.6, -0.7),
        ..DirectionalLight::default()
    });
    for i in 0..if close { 10 } else { 100u32 } {
        let text = [
            "femme brune",
            "homme blond barbu",
            "femme noire",
            "vieil homme",
        ][i as usize % 4];
        let (figure, _) = Figure::from_description(text, u64::from(i), &catalog);
        let mut character = figure.to_character(&catalog);
        character.parts.remove("chapeau");
        let at = if close {
            // Deux rangées de cinq têtes, dans le cadre.
            let (row, column) = (f64::from(i / 5), f64::from(i % 5));
            DVec3::new((column - 2.0) * 0.42, row * 0.42, -1.15 - row * 0.35)
        } else {
            let (row, column) = (f64::from(i / 10), f64::from(i % 10));
            DVec3::new((column - 4.5) * (0.7 + 0.2 * row), 0.0, -3.0 - 2.4 * row)
        };
        let entity = engine
            .world
            .spawn((Transform3d::at(at), character, figure))
            .id();
        if !alive {
            continue;
        }
        let mut lip = LipSync::from_text(LINES[i as usize % LINES.len()], 1.0);
        lip.time = f32::from(u8::try_from(i % 10).unwrap_or(0)) * 0.1;
        engine.world.entity_mut(entity).insert(lip);
        if engine.registry.contains("Expression") {
            let feelings: Vec<_> = (0..2)
                .map(|k| {
                    let emotion = FEELINGS[(i as usize + k * 3) % FEELINGS.len()];
                    json!({ "emotion": emotion, "strength": 0.7 })
                })
                .collect();
            let value = json!({ "feelings": feelings });
            let expression = engine.registry.decode("Expression", &value.to_string())?;
            expression.insert_into(&mut engine.world.entity_mut(entity));
        }
    }
    let eye = DVec3::new(0.0, if close { 1.85 } else { 1.75 }, 0.0);
    let mut place = Transform3d::at(eye);
    place.rotation = Vec3::new(if close { 0.0 } else { -4.0 }, 0.0, 0.0);
    let camera = Camera3d {
        fov: 50.0,
        ..Camera3d::default()
    };
    engine.world.spawn((camera, place));
    Ok(engine)
}

fn median(all: &mut [f64]) -> f64 {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or_default()
}

fn main() -> Result<()> {
    let (mut size, mut quality) = ((1920u32, 1080u32), Quality::High);
    let (mut frames, mut warmup) = (240u32, 180u32);
    let (mut png, mut only) = (None::<PathBuf>, None::<String>);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--size" => {
                let (w, h) = value.split_once('x').context("LARGEURxHAUTEUR attendu")?;
                size = (w.parse()?, h.parse()?);
            }
            "--quality" => {
                quality = Quality::parse(&value)
                    .with_context(|| format!("qualité « {value} » inconnue"))?;
            }
            "--frames" => frames = value.parse()?,
            "--warmup" => warmup = value.parse()?,
            "--only" => only = Some(value),
            "--png" => png = Some(value.into()),
            other => bail!("option inconnue : {other}"),
        }
    }
    let assets = PathBuf::from("assets");
    let mut renderer = OffscreenRenderer::new(size.0, size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, qualité {}",
        renderer.gpu().adapter_summary(),
        size.0,
        size.1,
        quality.name()
    );
    let post = PostSettings::preset(quality);
    for (name, close) in [("gros-plan", true), ("cent", false)] {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let mut costs = Vec::new();
        for alive in [true, false] {
            let mut engine = scene(close, alive, &assets)?;
            let mut models = SceneModels::new(assets.clone());
            let (mut cpu, mut gpu) = (Vec::new(), Vec::new());
            for frame in 0..warmup + frames {
                // Trois images par tick ; la phrase recommence avant de finir.
                engine.world.insert_resource(FixedStep(0.05));
                engine.world.insert_resource(Tick(u64::from(frame / 3)));
                let world = &mut engine.world;
                for mut lip in world.query::<&mut LipSync>().iter_mut(world) {
                    if frame % 3 == 0 {
                        lip.time = (lip.time + 0.05) % 3.5;
                    }
                }
                let start = Instant::now();
                with_offscreen_frame(&mut renderer, size, &mut engine, &mut models, |r, f| {
                    let mut f = f.clone();
                    f.post = post.clone();
                    f.continuous = true;
                    f.time = frame as f32 / 60.0;
                    r.draw_3d(&f)
                })?;
                let spent = start.elapsed().as_secs_f64() * 1e3;
                renderer.gpu().wait_idle()?;
                if frame >= warmup {
                    cpu.push(spent);
                    gpu.push(f64::from(renderer.renderer_3d()?.profile().gpu_ms));
                }
            }
            let (gpu, cpu) = (median(&mut gpu), median(&mut cpu));
            let state = if alive {
                "parle et ressent"
            } else {
                "au repos"
            };
            println!("{name}, {state} : carte graphique {gpu:.3} ms, processeur {cpu:.3} ms");
            costs.push([gpu, cpu]);
            if let Some(dir) = png.as_ref().filter(|_| alive) {
                std::fs::create_dir_all(dir)?;
                let image =
                    with_offscreen_frame(&mut renderer, size, &mut engine, &mut models, |r, f| {
                        let mut f = f.clone();
                        f.post = post.clone();
                        f.continuous = true;
                        r.render_3d(&f)
                    })?;
                std::fs::write(dir.join(format!("{name}.png")), image.to_png()?)?;
            }
        }
        println!(
            "{name}, écart : carte graphique {:+.3} ms, processeur {:+.3} ms",
            costs[0][0] - costs[1][0],
            costs[0][1] - costs[1][1]
        );
    }
    Ok(())
}
