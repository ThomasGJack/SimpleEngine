//! Tests de rendu réels sur GPU (matériel ou logiciel, ex. lavapipe / WARP).
//!
//! Sans GPU disponible, les tests s'arrêtent avec un message, sauf si la variable
//! `SE_REQUIRE_GPU=1` est définie : ils échouent alors (utile en CI).

// Fichier de tests : `unwrap` autorisé, y compris dans les fonctions utilitaires.
#![allow(clippy::unwrap_used)]

use glam::Vec2;
use se_render::{Camera2d, ImageData, OffscreenRenderer, RenderError, Sprite, TextureFilter};

const SIZE: u32 = 64;

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(SIZE, SIZE) {
        Ok(r) => Some(r),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

/// Damier 4×4 noir / blanc opaque.
fn checker() -> ImageData {
    let mut rgba = Vec::new();
    for y in 0..4u32 {
        for x in 0..4u32 {
            let v = if (x + y) % 2 == 0 { 255 } else { 0 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    ImageData::from_rgba(4, 4, rgba).unwrap()
}

/// Nombre de pixels qui ne sont ni noirs ni blancs (signe d'un lissage).
fn blended_pixels(image: &ImageData) -> usize {
    image
        .rgba()
        .chunks(4)
        .filter(|p| p[0] > 8 && p[0] < 247)
        .count()
}

#[test]
fn nearest_and_linear_filters_differ() {
    let Some(mut r) = renderer() else { return };
    let texture = r.load_texture(&checker()).unwrap();
    // Caméra de 4 m de haut, sprite de 4 m : le damier remplit tout l'écran (16 px par texel).
    let camera = Camera2d::new(Vec2::ZERO, 4.0);
    let sprite = Sprite::new(texture, Vec2::ZERO, Vec2::splat(4.0));

    r.sprites_mut().set_default_filter(TextureFilter::Nearest);
    let nearest = r.render(&camera, &[sprite]).unwrap();
    r.sprites_mut().set_default_filter(TextureFilter::Linear);
    let linear = r.render(&camera, &[sprite]).unwrap();

    assert_eq!(blended_pixels(&nearest), 0, "nearest ne doit pas lisser");
    assert!(
        blended_pixels(&linear) > (SIZE * SIZE / 4) as usize,
        "linear doit lisser : {} pixels intermédiaires",
        blended_pixels(&linear)
    );

    // Le filtrage propre au sprite l'emporte sur celui par défaut.
    let forced = Sprite {
        filter: Some(TextureFilter::Nearest),
        ..sprite
    };
    assert_eq!(blended_pixels(&r.render(&camera, &[forced]).unwrap()), 0);
}

#[test]
fn y_up_and_texture_orientation() {
    let Some(mut r) = renderer() else { return };
    // Texture 1×2 : rouge en haut, vert en bas.
    let image = ImageData::from_rgba(1, 2, vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
    let texture = r.load_texture(&image).unwrap();
    r.sprites_mut().clear_color = [0.0, 0.0, 1.0, 1.0];
    let camera = Camera2d::new(Vec2::ZERO, 10.0);
    // Sprite de 2 m placé dans la moitié haute du monde (y > 0).
    let sprite = Sprite::new(texture, Vec2::new(0.0, 2.5), Vec2::splat(2.0));
    let out = r.render(&camera, &[sprite]).unwrap();

    let mid = SIZE / 2;
    // y monde 3.0 → 12 px sous le haut ; y monde 2.0 → 19 px sous le haut.
    assert_eq!(
        out.pixel(mid, 13),
        Some([255, 0, 0, 255]),
        "haut du sprite rouge"
    );
    assert_eq!(
        out.pixel(mid, 18),
        Some([0, 255, 0, 255]),
        "bas du sprite vert"
    );
    // Moitié basse de l'écran : fond bleu uniquement.
    assert_eq!(out.pixel(mid, SIZE - 4), Some([0, 0, 255, 255]));
}

#[test]
fn unknown_texture_is_reported() {
    let Some(mut r) = renderer() else { return };
    r.load_texture(&checker()).unwrap();
    let bad = Sprite::new(se_render::TextureId(5), Vec2::ZERO, Vec2::ONE);
    let err = r.render(&Camera2d::default(), &[bad]).unwrap_err();
    assert!(matches!(
        err,
        RenderError::UnknownTexture { requested: 5, .. }
    ));
    assert!(err.to_string().contains("textures chargées : 0"), "{err}");
}

#[test]
fn many_sprites_grow_instance_buffer() {
    let Some(mut r) = renderer() else { return };
    let texture = r.load_texture(&checker()).unwrap();
    let sprites: Vec<Sprite> = (0..1000)
        .map(|i| {
            Sprite::new(
                texture,
                Vec2::new((i % 40) as f32 * 0.25 - 5.0, 0.0),
                Vec2::ONE,
            )
        })
        .collect();
    let out = r.render(&Camera2d::default(), &sprites).unwrap();
    assert_eq!(out.width(), SIZE);
}

#[test]
fn rotation_turns_sprite_counterclockwise() {
    let Some(mut r) = renderer() else { return };
    // Texture 1×1 blanche ; sprite 4 m × 1 m couché, vu par une caméra de 8 m.
    let white = r
        .load_texture(&ImageData::from_rgba(1, 1, vec![255; 4]).unwrap())
        .unwrap();
    let camera = Camera2d::new(Vec2::ZERO, 8.0);
    let lying = Sprite::new(white, Vec2::ZERO, Vec2::new(4.0, 1.0));
    let standing = Sprite {
        rotation: std::f32::consts::FRAC_PI_2,
        ..lying
    };
    let is_white = |image: &ImageData, x: u32, y: u32| image.pixel(x, y).unwrap()[0] > 200;
    // 8 px par mètre : (44, 32) est à 1,5 m à droite du centre, (32, 20) à 1,5 m au-dessus.
    let a = r.render(&camera, &[lying]).unwrap();
    assert!(is_white(&a, 44, 32) && !is_white(&a, 32, 20));
    let b = r.render(&camera, &[standing]).unwrap();
    assert!(!is_white(&b, 44, 32) && is_white(&b, 32, 20));
}

#[test]
fn uv_rect_shows_spritesheet_frame_and_texture_can_be_replaced() {
    let Some(mut r) = renderer() else { return };
    // Bande 2×1 : rouge à gauche, vert à droite.
    let sheet = ImageData::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
    let texture = r.load_texture(&sheet).unwrap();
    let camera = Camera2d::new(Vec2::ZERO, 2.0);
    let mut sprite = Sprite::new(texture, Vec2::ZERO, Vec2::splat(2.0));
    sprite.uv = Sprite::uv_from_pixels([1, 0, 1, 1], (2, 1));
    let img = r.render(&camera, &[sprite]).unwrap();
    let p = img.pixel(32, 32).unwrap();
    assert!(p[1] > 200 && p[0] < 50, "frame 2 (verte) attendue : {p:?}");
    // Rechargement à chaud : même identifiant, nouvelle image (taille différente).
    let blue = ImageData::from_rgba(1, 1, vec![0, 0, 255, 255]).unwrap();
    r.replace_texture(texture, &blue).unwrap();
    sprite.uv = Sprite::FULL_UV;
    let p = r.render(&camera, &[sprite]).unwrap().pixel(32, 32).unwrap();
    assert!(
        p[2] > 200 && p[1] < 50,
        "texture remplacée attendue : {p:?}"
    );
    assert!(r.replace_texture(se_render::TextureId(99), &blue).is_err());
}

/// Phase 63 : temps GPU mesuré par horodatage quand l'adaptateur le permet.
#[test]
fn gpu_frame_time_is_measured_when_supported() {
    let Some(mut r) = renderer() else { return };
    assert_eq!(r.gpu_frame_ms(), None);
    let texture = r.load_texture(&checker()).unwrap();
    let sprites = vec![Sprite::new(texture, Vec2::ZERO, Vec2::ONE); 200];
    r.render(&Camera2d::default(), &sprites).unwrap();
    if r.gpu_timing_supported() {
        let ms = r.gpu_frame_ms().expect("temps GPU attendu après un rendu");
        assert!(ms > 0.0 && ms < 10_000.0, "temps GPU aberrant : {ms} ms");
    } else {
        assert_eq!(r.gpu_frame_ms(), None);
    }
}

#[test]
fn ktx2_bc7_texture_renders_like_its_source() {
    let Some(mut r) = renderer() else { return };
    // Quatre quadrants de couleurs franches 8×8, compressés en BC7 puis en KTX2 + zstd.
    let mut rgba = Vec::new();
    for y in 0..8u32 {
        for x in 0..8u32 {
            let c: [u8; 4] = match (x < 4, y < 4) {
                (true, true) => [240, 138, 60, 255],
                (false, true) => [40, 200, 90, 255],
                (true, false) => [30, 60, 220, 255],
                (false, false) => [250, 250, 250, 255],
            };
            rgba.extend_from_slice(&c);
        }
    }
    let blocks = se_render::ktx2::encode_bc7(8, 8, &rgba).unwrap();
    let file = se_render::ktx2::write_ktx2(
        &se_render::ktx2::Ktx2Texture {
            width: 8,
            height: 8,
            format: se_render::ktx2::TextureFormat::Bc7Srgb,
            data: blocks,
        },
        true,
    )
    .unwrap();
    let image = ImageData::from_ktx2_bytes(&file, "test.ktx2").unwrap();
    assert!(image.bc7_blocks().is_some());
    let bc = r
        .gpu()
        .device
        .features()
        .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
    eprintln!("BC7 lu par le GPU : {bc}");
    let texture = r.load_texture(&image).unwrap();
    r.sprites_mut().set_default_filter(TextureFilter::Nearest);
    let out = r
        .render(
            &Camera2d::new(Vec2::ZERO, 4.0),
            &[Sprite::new(texture, Vec2::ZERO, Vec2::splat(4.0))],
        )
        .unwrap();
    let close = |p: [u8; 4], q: [u8; 4]| p.iter().zip(q).all(|(a, b)| a.abs_diff(b) <= 3);
    let q = SIZE / 4;
    assert!(
        close(out.pixel(q, q).unwrap(), [240, 138, 60, 255]),
        "{:?}",
        out.pixel(q, q)
    );
    assert!(close(out.pixel(3 * q, q).unwrap(), [40, 200, 90, 255]));
    assert!(close(out.pixel(q, 3 * q).unwrap(), [30, 60, 220, 255]));
    assert!(close(
        out.pixel(3 * q, 3 * q).unwrap(),
        [250, 250, 250, 255]
    ));
}
