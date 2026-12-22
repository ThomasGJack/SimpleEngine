//! Jeu de voiture créé depuis une phrase (phase 171), avec des captures sans fenêtre.
//!
//! ```text
//! cargo run -p client --example course -- DOSSIER "course de 8 voitures sur une île"
//! ```
//!
//! Écrit le projet dans `DOSSIER/projet`, puis `menu.png`, `depart.png`, `course.png` et
//! `carte.png` : l'IA conduit la voiture du joueur.

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use client::capture::Capturer;
use se_race::brief::Brief;
use se_race::project::{SCENE_FILE, build_project};
use se_race::{RaceState, start_race};
use se_render::{ScreenshotRequest, TextureFilter};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().context("dossier de sortie attendu")?);
    let sentence = args
        .next()
        .unwrap_or_else(|| "fais-moi un jeu de course avec 8 voitures sur une île".to_owned());
    let brief = Brief::from_text(&sentence);
    let project = build_project(&brief)?;
    let assets = out.join("projet/assets");
    for (path, bytes) in &project.files {
        let path = assets.join(path);
        std::fs::create_dir_all(path.parent().unwrap_or(&assets))?;
        std::fs::write(path, bytes)?;
    }
    for (path, bytes) in &project.scene.files {
        let path = assets.join(path);
        std::fs::create_dir_all(path.parent().unwrap_or(&assets))?;
        std::fs::write(path, bytes)?;
    }
    println!(
        "« {} » : {:.0} m, {} voitures, {} entités",
        brief.game.title,
        project.length,
        brief.game.cars.len(),
        project.scene.entities.len()
    );
    let mut engine = se_core::Engine::new(20.0)?;
    se_race::install(&mut engine)?;
    engine.load_scene(assets.join(SCENE_FILE))?;
    let mut capturer = Capturer::new(assets, TextureFilter::Linear);
    let mut shot = |engine: &mut se_core::Engine, name: &str, eye, look_at| -> Result<()> {
        let png = capturer
            .capture(
                engine,
                &ScreenshotRequest {
                    width: 1280,
                    height: 720,
                    center: None,
                    view_height: None,
                    eye,
                    look_at,
                },
            )
            .map_err(|e| anyhow!(e))?;
        std::fs::write(out.join(name), png)?;
        println!("{name}");
        Ok(())
    };
    engine.run_ticks(2);
    shot(&mut engine, "menu.png", None, None)?;
    let (mut min, mut max) = (glam::Vec3::MAX, glam::Vec3::MIN);
    for n in &project.nodes {
        min = min.min(n.position.as_vec3());
        max = max.max(n.position.as_vec3());
    }
    let center = (min + max) * 0.5;
    let size = (max - min).length();
    shot(
        &mut engine,
        "carte.png",
        Some([center.x, size * 0.62, center.z + size * 0.62]),
        Some(center.to_array()),
    )?;
    for mut s in engine
        .world
        .query::<&mut RaceState>()
        .iter_mut(&mut engine.world)
    {
        s.autopilot = true;
    }
    start_race(&mut engine.world).map_err(|e| anyhow!(e))?;
    engine.run_ticks(45);
    shot(&mut engine, "depart.png", None, None)?;
    engine.run_ticks(320);
    let car = engine
        .world
        .query::<(&se_race::RaceCar, &se_ecs::Transform3d)>()
        .iter(&engine.world)
        .find(|(c, _)| c.slot == 1)
        .map(|(_, t)| t.translation)
        .unwrap_or_default();
    shot(
        &mut engine,
        "voiture.png",
        Some((car + glam::Vec3::new(4.0, 1.8, 3.4)).to_array()),
        Some(car.to_array()),
    )?;
    shot(&mut engine, "course.png", None, None)?;
    Ok(())
}
