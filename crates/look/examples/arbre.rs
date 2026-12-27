//! Dessine un arbre demandé en une phrase, sans fenêtre (phase 178).
//!
//! `cargo run --release -p se_look --example arbre -- "un vieux sapin enneigé" sapin.png`
//! Options : `--distance 30` (m), `--taille 1280x720`, `--leger` (version semée par milliers),
//! `--morceau '{"log":{"from":1.0,"to":4.0}}'`, `--niveau 2` (force un niveau de détail), `--graine 7`, `--angle 40`, `--haut` (regarde la mi-hauteur au lieu du pied, de près).

use std::time::Instant;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use se_look::tree_model;
use se_render::{Camera3d, Frame3d, ModelData, ModelInstance, OffscreenRenderer, Sky};
use se_tree::{Detail, Piece, Recipe, Shape};

fn triangles(meshes: &[se_render::MeshData]) -> usize {
    meshes.iter().map(|m| m.indices.len() / 3).sum()
}

fn main() -> Result<()> {
    let (mut texts, mut distance, mut size) = (Vec::new(), None, (1280, 720));
    let (mut detail, mut seed, mut angle, mut high) = (Detail::Near, None, 35.0f32, false);
    let (mut level, mut aim) = (None, None);
    let mut piece = Piece::Whole;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().context("il manque une valeur");
        match a.as_str() {
            "--distance" => distance = Some(value()?.parse::<f32>()?),
            "--graine" => seed = Some(value()?.parse()?),
            "--angle" => angle = value()?.parse()?,
            "--morceau" => piece = serde_json::from_str(&value()?)?,
            "--leger" => detail = Detail::Stand,
            "--niveau" => level = Some(value()?.parse::<usize>()?),
            "--vise" => aim = Some(value()?.parse::<f32>()?),
            "--haut" => high = true,
            "--taille" => {
                let v = value()?;
                let (w, h) = v.split_once('x').context("--taille LxH")?;
                size = (w.parse()?, h.parse()?);
            }
            _ => texts.push(a),
        }
    }
    let [phrase, png] = texts.as_slice() else {
        anyhow::bail!("usage : arbre \"un vieux sapin enneigé\" image.png [options]");
    };
    let recipe = Recipe::from_phrase(phrase, seed)?;
    let start = Instant::now();
    let shape = Shape {
        recipe: recipe.clone(),
        piece,
    };
    let growth = shape.grow()?;
    let grown = start.elapsed();
    let mesh = growth.mesh(detail);
    let (low, top) = mesh.bounds();
    println!(
        "{phrase} : {:.1} m, tronc {:.0} cm, {} ans, {} nœuds, {} triangles ; pousse {:.2} s, total {:.2} s ; boîte {low:.1} {top:.1}",
        growth.height,
        growth.trunk * 100.0,
        recipe.age,
        growth.nodes.len(),
        mesh.triangles(),
        grown.as_secs_f32(),
        start.elapsed().as_secs_f32(),
    );
    let mut renderer = OffscreenRenderer::new(size.0, size.1)?;
    let start = Instant::now();
    let mut model = tree_model(&shape, detail, phrase)?;
    println!(
        "modèle prêt en {:.2} s, niveaux de détail et images compris",
        start.elapsed().as_secs_f32()
    );
    if let Some(level) = level {
        let mut levels = std::mem::take(&mut model.lods);
        for l in &levels {
            println!(
                "écart {:.3} m : {} triangles",
                l.error,
                triangles(&l.meshes)
            );
        }
        if level > 0 {
            model.meshes = levels.remove(level - 1).meshes;
        }
    }
    let tree = renderer.load_model(&model)?;
    println!(
        "arbre dans la carte graphique en {:.2} s depuis la recette",
        start.elapsed().as_secs_f32()
    );
    let white = recipe.snow > 0.0;
    let color = if white {
        [0.80, 0.83, 0.88, 1.0]
    } else {
        [0.10, 0.13, 0.045, 1.0]
    };
    let ground = renderer.load_model(&ModelData::plane(2000.0, color))?;
    // Ce qui est tombé est couché.
    let place = match piece {
        Piece::Top { .. } | Piece::Log { .. } => {
            Mat4::from_translation(Vec3::new(-1.0, growth.trunk * 0.5, 0.0))
                * Mat4::from_rotation_z(-85f32.to_radians())
        }
        _ => Mat4::IDENTITY,
    };
    let models = [
        ModelInstance::new(ground, Mat4::IDENTITY),
        ModelInstance::new(tree, place),
    ];
    let fov = 45f32.to_radians();
    let away = distance.unwrap_or(growth.height * 1.45 + 1.5);
    let a = angle.to_radians();
    let eye = Vec3::new(a.sin() * away, 1.7f32.min(growth.height), a.cos() * away);
    let target = if let Some(aim) = aim {
        Vec3::Y * aim
    } else if distance.is_some_and(|d| d < growth.height * 0.8) && !high {
        Vec3::Y * 1.9
    } else {
        Vec3::Y * growth.height * 0.52
    };
    let sky = Sky {
        sun_direction: Vec3::new(-0.55, -0.62, -0.42).normalize(),
        cloud_cover: 0.25,
        ..Sky::default()
    };
    let frame = Frame3d {
        light: sky.light(),
        sky: Some(sky),
        ..Frame3d::new(
            Camera3d {
                fov_y: fov,
                far: 3000.0,
                ..Camera3d::look_at(eye, target)
            },
            &models,
        )
    };
    for _ in 0..3 {
        renderer.render_3d(&frame)?;
    }
    std::fs::write(png, renderer.render_3d(&frame)?.to_png()?)?;
    println!("image : {png}");
    Ok(())
}
