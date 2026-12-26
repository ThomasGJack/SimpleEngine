//! Phase 193 : personnages créés d'une phrase, rendus par l'aperçu du moteur.
//!
//! `cargo run --release -p client --example visages -- [--out dossier] [--size L H] [--face]
//! [--turn degrés] "une phrase" "une autre"…`

use anyhow::{Context, Result};
use client::character_view::CharacterRenderer;
use glam::{Mat4, Vec3};
use se_character::{Catalog, Figure};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut out, mut size, mut face, mut turn) =
        ("/tmp/w/visages".to_owned(), (300, 400), false, 25.0f32);
    let mut texts = Vec::new();
    while let Some(a) = args.next() {
        let mut next = || args.next().with_context(|| format!("valeur après {a}"));
        match a.as_str() {
            "--out" => out = next()?,
            "--size" => size = (next()?.parse()?, next()?.parse()?),
            "--face" => face = true,
            "--turn" => turn = next()?.parse()?,
            _ => texts.push(a),
        }
    }
    std::fs::create_dir_all(&out)?;
    let root = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"));
    let catalog = Catalog::load(&root)?;
    let mut renderer = CharacterRenderer::new(&root);
    for (k, text) in texts.iter().enumerate() {
        let (figure, report) = Figure::from_description(text, k as u64, &catalog);
        let character = figure.to_character(&catalog);
        let p = character.proportions;
        let camera = face.then(|| {
            let target = Vec3::new(0.0, 1.655 * p.taille, 0.0);
            let angle = turn.to_radians();
            let eye = target + Vec3::new(angle.sin(), 0.04, angle.cos()) * 1.0;
            se_render::Camera3d {
                fov_y: 24f32.to_radians(),
                ..se_render::Camera3d::look_at(eye, target)
            }
        });
        let image = renderer.render(
            size,
            &[(character, Mat4::IDENTITY, None)],
            Some(&figure),
            None,
            camera,
        )?;
        std::fs::write(format!("{out}/{k}.png"), image.to_png()?)?;
        println!("{k} : {text} ; compris {:?}", report.understood);
    }
    Ok(())
}
