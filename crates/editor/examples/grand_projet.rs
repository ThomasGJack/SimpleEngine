//! Phase 146 : temps d'une image de l'éditeur sur un grand projet.
//!
//! `cargo run --release -p editor --example grand_projet -- [--objects 100000] [--3d]
//! [--move] [--frames 300] [--capture image.png]`

use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use glam::{Vec2, Vec3};
use se_ecs::{Model3d, Name, Sprite, Transform, Transform3d};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1)
    };
    let number = |name: &str, default: u32| -> Result<u32> {
        value(name).map_or(Ok(default), |v| {
            v.parse()
                .with_context(|| format!("{name} attend un nombre, pas « {v} »"))
        })
    };
    let objects = number("--objects", 100_000)?;
    let frames = number("--frames", 300)?.max(1);
    // Un objet déplacé à chaque image, comme en le tirant à la souris.
    let moving = args.iter().any(|a| a == "--move");
    let in_3d = args.iter().any(|a| a == "--3d");

    let dir = std::env::temp_dir().join(format!("se_grand_projet_{}", std::process::id()));
    let mut state = EditorState::new(&dir, dir.join("mcp.toml"))?;
    let side = (f64::from(objects).sqrt().ceil() as u32).max(1);
    for i in 0..objects {
        let (x, z) = ((i % side) as f32 * 1.5, (i / side) as f32 * 1.5);
        let name = Name(format!("objet {i}"));
        let mut entity = if in_3d {
            state.engine.world.spawn((
                name,
                Transform3d {
                    translation: Vec3::new(x, 0.0, z),
                    ..Default::default()
                },
                Model3d::new("@cube"),
            ))
        } else {
            state.engine.world.spawn((
                name,
                Transform {
                    translation: Vec2::new(x, z),
                    ..Default::default()
                },
                Sprite::new("@white"),
            ))
        };
        entity.insert(se_command::EntityId(u64::from(i) + 1));
    }

    let mut editor = HeadlessEditor::new(state, (1920, 1080)).context("éditeur")?;
    editor.ui.welcome.open = false;
    editor.set_render_scale(1.0);
    let error = |e: String| anyhow!(e);
    editor.frames(30).map_err(error)?;
    editor.wait_gpu().map_err(error)?;

    let (mut update, mut viewport, mut interface) = (Vec::new(), Vec::new(), Vec::new());
    let mut total = Vec::new();
    for i in 0..frames {
        // Une sélection qui change et une liste qui défile : le pire cas pour l'interface.
        editor.state.selected = Some(se_command::EntityId(u64::from(i % objects.max(1)) + 1));
        if moving && let Some(e) = editor.state.entity(se_command::EntityId(1)) {
            let world = &mut editor.state.engine.world;
            if let Some(mut t) = world.get_mut::<Transform3d>(e) {
                t.translation.y = i as f32 * 0.01;
            }
            if let Some(mut t) = world.get_mut::<Transform>(e) {
                t.translation.y = i as f32 * 0.01;
            }
        }
        let start = Instant::now();
        editor.frame().map_err(error)?;
        editor.wait_gpu().map_err(error)?;
        total.push(start.elapsed());
        update.push(editor.times.update);
        viewport.push(editor.times.viewport);
        interface.push(editor.times.interface);
    }
    println!(
        "{objects} objets {}, {} : médiane / 99e centile en ms",
        if in_3d { "3D" } else { "2D" },
        editor.gpu.adapter.get_info().name
    );
    for (name, times) in [
        ("logique", &mut update),
        ("viewport", &mut viewport),
        ("interface", &mut interface),
        ("image entière, GPU compris", &mut total),
    ] {
        times.sort();
        let at = |q: usize| ms(times[(times.len() - 1) * q / 100]);
        println!("  {name:<28} {:7.2} / {:7.2}", at(50), at(99));
    }
    if let Some(profile) = editor.viewport.render_profile() {
        println!(
            "  moteur 3D : {:.2} ms de CPU, {:.2} ms de GPU",
            profile.cpu_ms, profile.gpu_ms
        );
        for stage in &profile.cpu_stages {
            println!("    {:<26} {:7.2}", stage.name, stage.ms);
        }
    }
    if let Some(path) = value("--capture") {
        editor
            .save_screenshot(std::path::Path::new(path))
            .map_err(error)?;
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
