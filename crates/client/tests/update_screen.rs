//! Phase 13 : écran de mise à jour du client (bandeau de compte à rebours, puis écran plein
//! pendant le redémarrage), dessiné par l'UI en jeu par-dessus la scène.
//!
//! GPU requis si `SE_REQUIRE_GPU=1` (sinon ignoré sans GPU). Avec `SE_SHOT_DIR=dossier`,
//! écrit `phase13_ecran_mise_a_jour.png`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use client::update_screen::UpdateScreen;
use client::view::{SceneTextures, collect_sprites, load_image};
use glam::Vec2;
use se_core::Engine;
use se_net::UpdateNotice;
use se_render::{Camera2d, ImageData, OffscreenRenderer};

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn shot(
    engine: &mut Engine,
    r: &mut OffscreenRenderer,
    textures: &mut SceneTextures,
    screen: &mut UpdateScreen,
    notice: Option<&UpdateNotice>,
) -> ImageData {
    let mut load = |path: &Path| {
        let img = load_image(path)?;
        let size = (img.width(), img.height());
        r.load_texture(&img).map(|id| (id, size))
    };
    let mut sprites = collect_sprites(
        &mut engine.world,
        &engine.registry,
        1.0,
        textures,
        &mut load,
    )
    .unwrap();
    let camera = Camera2d::new(Vec2::ZERO, 14.0);
    sprites.extend(screen.sprites(notice, r, &camera, (640, 360)).unwrap());
    r.render(&camera, &sprites).unwrap()
}

/// Luminance moyenne d'une bande horizontale (0 = haut).
fn band(image: &ImageData, y0: u32, y1: u32) -> f32 {
    let mut sum = 0.0;
    let mut n = 0.0;
    for y in y0..y1 {
        for x in 0..image.width() {
            let p = image.pixel(x, y).unwrap();
            sum += f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2]);
            n += 3.0;
        }
    }
    sum / n
}

#[test]
fn countdown_banner_then_full_restart_screen() {
    let mut r = match OffscreenRenderer::new(640, 360) {
        Ok(r) => r,
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("rendu GPU ignoré : {e}");
            return;
        }
        Err(e) => panic!("GPU requis : {e}"),
    };
    let mut engine = Engine::new(20.0).unwrap();
    engine
        .load_scene(assets().join("scenes/net_arena.sescene"))
        .unwrap();
    let mut textures = SceneTextures::new(assets());
    let mut screen = UpdateScreen::new(assets());

    let plain = shot(&mut engine, &mut r, &mut textures, &mut screen, None);
    let countdown = UpdateNotice {
        message: "SimpleEngine 0.2 : nouveau protocole".into(),
        deadline: Instant::now() + Duration::from_secs(10),
        restarting: false,
    };
    let banner = shot(
        &mut engine,
        &mut r,
        &mut textures,
        &mut screen,
        Some(&countdown),
    );
    let restarting = UpdateNotice {
        restarting: true,
        ..countdown.clone()
    };
    let full = shot(
        &mut engine,
        &mut r,
        &mut textures,
        &mut screen,
        Some(&restarting),
    );

    // Le bandeau change le centre de l'image ; l'écran plein assombrit tout le haut.
    assert!((band(&plain, 150, 210) - band(&banner, 150, 210)).abs() > 3.0);
    assert!(band(&full, 0, 40) < band(&plain, 0, 40) * 0.5 + 1.0);

    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        let (w, h, gap) = (640, 360, 8);
        let total = w * 3 + gap * 2;
        let mut rgba = vec![255_u8; (total * h * 4) as usize];
        for (k, img) in [&plain, &banner, &full].iter().enumerate() {
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * total + x + k as u32 * (w + gap)) * 4) as usize;
                    rgba[i..i + 4].copy_from_slice(&img.pixel(x, y).unwrap());
                }
            }
        }
        let png = ImageData::from_rgba(total, h, rgba)
            .unwrap()
            .to_png()
            .unwrap();
        std::fs::write(Path::new(&dir).join("phase13_ecran_mise_a_jour.png"), png).unwrap();
    }
}
