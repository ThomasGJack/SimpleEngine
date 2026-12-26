//! Coût de la peau, des yeux et des cheveux (phase 193), sans fenêtre : un visage en gros plan,
//! puis cinquante personnages entre 10 et 20 m.
//!
//! ```text
//! cargo run --release -p client --example banc_visages -- [--size 1920x1080] [--quality high]
//!     [--frames 240] [--warmup 180] [--only visage|foule] [--png dossier]
//!     [--phrase "femme brune"] [--hair no]
//! ```
//!
//! Ce fichier ne se sert que de composants anciens : copié dans une version précédente du moteur,
//! il y mesure la même scène, et la différence est le prix de la phase.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{DVec3, Vec3};
use se_character::{Catalog, Figure};
use se_core::Engine;
use se_ecs::{Camera3d, DirectionalLight, Model3d, Transform3d};
use se_render::{OffscreenRenderer, PostSettings, Quality};

/// Images dessinées avant de mesurer : modèles, shaders et cheveux prêts.
const WARMUP: u32 = 180;

/// Aspects de la foule : toutes les teintes, toutes les coiffures.
const PEOPLE: [&str; 10] = [
    "femme blonde aux cheveux longs, peau claire",
    "homme noir aux cheveux courts, barbe courte",
    "femme noire aux cheveux afro",
    "vieil homme chauve à la peau claire",
    "femme rousse, queue de cheval",
    "homme brun aux cheveux bouclés, peau mate",
    "femme brune, chignon, peau mate",
    "homme blond aux cheveux courts",
    "femme asiatique aux cheveux longs noirs",
    "homme aux cheveux gris, moustache",
];

fn scene(close: bool, (phrase, hair): (Option<&str>, bool), assets: &Path) -> Result<Engine> {
    let mut engine = Engine::new(20.0)?;
    se_character::register_character_components(&mut engine.registry)?;
    let catalog = Catalog::load(assets)?;
    let world = &mut engine.world;
    let mut ground = Transform3d::at(DVec3::new(0.0, -0.1, 0.0));
    ground.scale = Vec3::new(80.0, 0.2, 80.0);
    world.spawn((ground, Model3d::new("models/building/cube.glb")));
    world.spawn(DirectionalLight {
        direction: Vec3::new(0.55, -0.6, -0.7),
        ..DirectionalLight::default()
    });
    for i in 0..if close { 1 } else { 50 } {
        let text = phrase.unwrap_or(PEOPLE[i % PEOPLE.len()]);
        let (mut figure, _) = Figure::from_description(text, i as u64, &catalog);
        if !hair {
            figure.hair.style = "chauve".to_owned();
        }
        let mut character = figure.to_character(&catalog);
        character.parts.remove("chapeau");
        let at = if close {
            DVec3::ZERO
        } else {
            let (row, column) = ((i / 10) as f64, (i % 10) as f64);
            DVec3::new((column - 4.5) * (1.0 + 0.2 * row), 0.0, -10.5 - 2.2 * row)
        };
        world.spawn((Transform3d::at(at), character, figure));
    }
    let eye = if close {
        DVec3::new(0.0, 1.66, 0.62)
    } else {
        DVec3::new(0.0, 1.8, 0.0)
    };
    let mut place = Transform3d::at(eye);
    place.rotation = Vec3::new(if close { 0.0 } else { -3.0 }, 0.0, 0.0);
    let camera = Camera3d {
        fov: 40.0,
        ..Camera3d::default()
    };
    world.spawn((camera, place));
    Ok(engine)
}

fn median(all: &mut [f64]) -> f64 {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or_default()
}

fn main() -> Result<()> {
    let (mut size, mut quality) = ((1920u32, 1080u32), Quality::High);
    let (mut frames, mut warmup) = (240u32, WARMUP);
    let (mut png, mut only, mut phrase) = (None::<PathBuf>, None::<String>, None::<String>);
    let mut hair = true;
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
            // Le même aspect pour tous.
            "--phrase" => phrase = Some(value),
            // Mêmes personnages, même cadre, sans cheveux : leur prix se lit par différence.
            "--hair" => hair = value != "no",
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
    for (name, close) in [("visage", true), ("foule", false)] {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let mut engine = scene(close, (phrase.as_deref(), hair), &assets)?;
        let mut models = SceneModels::new(assets.clone());
        let (mut cpu, mut gpu) = (Vec::new(), Vec::new());
        let mut passes: Vec<(String, Vec<f64>)> = Vec::new();
        for frame in 0..warmup + frames {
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
                let profile = renderer.renderer_3d()?.profile();
                gpu.push(f64::from(profile.gpu_ms));
                for pass in &profile.passes {
                    let ms = f64::from(pass.ms);
                    match passes.iter_mut().find(|(name, _)| *name == pass.name) {
                        Some((_, all)) => all.push(ms),
                        None => passes.push((pass.name.to_string(), vec![ms])),
                    }
                }
            }
        }
        println!(
            "{name} : carte graphique {:.3} ms, processeur {:.3} ms",
            median(&mut gpu),
            median(&mut cpu)
        );
        // Une image seule varie trop : la médiane de chaque passe se compare d'une version à l'autre.
        for (name, all) in &mut passes {
            println!("  {name} : {:.3} ms", median(all));
        }
        let profile = renderer.renderer_3d()?.profile();
        println!("{profile:?}");
        if let Some(dir) = &png {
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
    Ok(())
}
