//! Validation phase 2 : la scène de 1000 sprites se charge et s'affiche (rendu GPU réel
//! hors écran). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use client::demo::spin_scene;
use client::view::{SceneTextures, collect_sprites, find_asset_root, sprite_bounds};
use glam::Vec2;
use se_core::Engine;
use se_render::{Camera2d, ImageData, OffscreenRenderer};

fn renderer(width: u32, height: u32) -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(width, height) {
        Ok(r) => Some(r),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

fn scene_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenes/sprites_1000.sescene")
}

fn render(
    engine: &mut Engine,
    r: &mut OffscreenRenderer,
    textures: &mut SceneTextures,
) -> (ImageData, usize) {
    let alpha = engine.alpha();
    let mut load = |path: &Path| {
        let image = ImageData::from_png_file(path)?;
        let size = (image.width(), image.height());
        r.load_texture(&image).map(|id| (id, size))
    };
    let sprites = collect_sprites(
        &mut engine.world,
        &engine.registry,
        alpha,
        textures,
        &mut load,
    )
    .unwrap();
    let (min, max) = sprite_bounds(&sprites).unwrap();
    let camera = Camera2d::new((min + max) * 0.5, (max - min).y * 1.1);
    (r.render(&camera, &sprites).unwrap(), sprites.len())
}

/// Pixels nettement plus clairs que le fond (sombre).
fn lit_pixels(image: &ImageData) -> usize {
    image
        .rgba()
        .chunks(4)
        .filter(|p| p[0] > 60 || p[1] > 60)
        .count()
}

#[test]
fn scene_of_1000_sprites_loads_and_renders() {
    let Some(mut r) = renderer(640, 400) else {
        return;
    };
    let mut engine = Engine::new(20.0).unwrap();
    assert_eq!(engine.load_scene(scene_path()).unwrap(), 1000);
    let mut textures = SceneTextures::new(find_asset_root(&scene_path()));
    let (image, count) = render(&mut engine, &mut r, &mut textures);
    assert_eq!(count, 1000);
    assert_eq!(textures.len(), 1, "une seule texture partagée");
    let lit = lit_pixels(&image);
    // 40 × 25 sprites de 0,4 m tous les 0,5 m : environ la moitié de l'écran est couverte.
    let ratio = lit as f64 / f64::from(640 * 400);
    assert!(
        ratio > 0.25 && ratio < 0.9,
        "proportion de pixels allumés : {ratio}"
    );
}

#[test]
fn rendering_interpolates_between_ticks() {
    let Some(mut r) = renderer(64, 64) else {
        return;
    };
    let mut engine = Engine::new(20.0).unwrap();
    engine.add_fixed_systems(spin_scene);
    let text = r#"{"version":1,"entities":[{"components":{
        "Transform":{"translation":[3.0,0.0]},
        "Sprite":{"image":"test/smiley_16.png"}}}]}"#;
    se_core::load_scene_str(&mut engine.world, &engine.registry, text, "test").unwrap();
    let root = scene_path()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let mut textures = SceneTextures::new(root);
    engine.run_ticks(1);
    let before = engine
        .world
        .query::<&se_core::PreviousTransform>()
        .single(&engine.world)
        .unwrap()
        .0;
    // Demi-tick écoulé : le sprite affiché est à mi-chemin entre les deux ticks.
    engine.advance(Duration::from_millis(25));
    let alpha = engine.alpha();
    assert!((alpha - 0.5).abs() < 1e-3);
    let mut load = |path: &Path| {
        let image = ImageData::from_png_file(path)?;
        let size = (image.width(), image.height());
        r.load_texture(&image).map(|id| (id, size))
    };
    let sprites = collect_sprites(
        &mut engine.world,
        &engine.registry,
        alpha,
        &mut textures,
        &mut load,
    )
    .unwrap();
    let current = engine
        .world
        .query::<&se_ecs::Transform>()
        .single(&engine.world)
        .unwrap();
    let expected = before.translation.lerp(current.translation, 0.5);
    assert!(sprites[0].position.distance(expected) < 1e-5);
    assert!(sprites[0].position.distance(current.translation) > 1e-4);
    assert_ne!(sprites[0].position, Vec2::new(3.0, 0.0));
}
