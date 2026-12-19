//! Démo phase 17 : rend un modèle `.glb` hors écran et écrit un PNG.
//!
//! `cargo run -p se_render --example model3d -- assets/models/village.glb sortie.png [largeur hauteur]`

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use se_render::{Camera3d, Frame3d, ModelData, ModelInstance, OffscreenRenderer};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let input = args
        .first()
        .map_or("assets/models/village.glb", String::as_str);
    let output = args.get(1).map_or("model3d.png", String::as_str);
    let width: u32 = args
        .get(2)
        .map_or(Ok(1280), |s| s.parse())
        .context("largeur")?;
    let height: u32 = args
        .get(3)
        .map_or(Ok(720), |s| s.parse())
        .context("hauteur")?;

    let model = ModelData::from_glb_file(input)?;
    println!(
        "{input} : {} maillages, {} triangles, {} matériaux, {} textures",
        model.meshes.len(),
        model.triangle_count(),
        model.materials.len(),
        model.images.len()
    );
    let mut renderer = OffscreenRenderer::new(width, height)?;
    println!("GPU : {}", renderer.gpu().adapter_summary());
    let id = renderer.load_model(&model)?;
    let (min, max) = model.bounds().context("modèle vide")?;
    let camera = Camera3d::framing(
        min,
        max,
        Vec3::new(0.9, 0.75, 1.3),
        width as f32 / height as f32,
    );
    let instances = [ModelInstance::new(id, Mat4::IDENTITY)];
    let image = renderer.render_3d(&Frame3d::new(camera, &instances))?;
    std::fs::write(output, image.to_png()?).with_context(|| format!("écriture de {output}"))?;
    println!("image écrite : {output}");
    Ok(())
}
