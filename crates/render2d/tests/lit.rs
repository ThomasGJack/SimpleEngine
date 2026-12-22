//! Rendu 2D éclairé sur un vrai GPU (matériel ou lavapipe). Sans GPU : ignoré, sauf si
//! `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::Vec2;
use se_render::{Camera2d, ImageData, OffscreenRenderer};
use se_render2d::{Frame2d, Light2d, Occluder, Renderer2d, Sprite2d};

const SIZE: u32 = 64;

fn setup() -> Option<(OffscreenRenderer, Renderer2d)> {
    match OffscreenRenderer::new(SIZE, SIZE) {
        Ok(r) => {
            let r2 = Renderer2d::new(r.gpu(), r.format());
            Some((r, r2))
        }
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

fn render(r: &mut OffscreenRenderer, r2: &mut Renderer2d, frame: &Frame2d<'_>) -> ImageData {
    r.render_custom(&mut |gpu, enc, view, size| r2.draw(gpu, enc, view, size, frame))
        .unwrap()
}

/// Pixel au point monde `p` (caméra centrée en 0, 10 m de haut, image 64 px).
fn at(img: &ImageData, p: Vec2) -> u8 {
    let px = ((p.x / 10.0 + 0.5) * SIZE as f32) as u32;
    let py = ((0.5 - p.y / 10.0) * SIZE as f32) as u32;
    img.pixel(px.min(SIZE - 1), py.min(SIZE - 1)).unwrap()[0]
}

#[test]
fn unlit_frame_shows_full_color() {
    let Some((mut r, mut r2)) = setup() else {
        return;
    };
    let camera = Camera2d::new(Vec2::ZERO, 10.0);
    let floor = [Sprite2d::new(
        Renderer2d::WHITE,
        Vec2::ZERO,
        Vec2::splat(10.0),
    )];
    let img = render(&mut r, &mut r2, &Frame2d::unlit(&camera, &floor));
    assert_eq!(at(&img, Vec2::new(3.0, 3.0)), 255);
}

#[test]
fn light_falls_off_and_occluder_casts_shadow() {
    let Some((mut r, mut r2)) = setup() else {
        return;
    };
    let camera = Camera2d::new(Vec2::ZERO, 10.0);
    let floor = [Sprite2d::new(
        Renderer2d::WHITE,
        Vec2::ZERO,
        Vec2::splat(10.0),
    )];
    let light = Light2d {
        height: 3.0,
        ..Light2d::point(Vec2::new(-3.0, 0.0), 8.0)
    };
    let wall = Occluder {
        center: Vec2::new(-1.0, 0.0),
        size: Vec2::new(0.4, 3.0),
        rotation: 0.0,
    };
    let frame = Frame2d {
        lights: &[light],
        occluders: &[wall],
        ambient: [0.05; 3],
        lighting: true,
        shadows: true,
        ..Frame2d::unlit(&camera, &floor)
    };
    let img = render(&mut r, &mut r2, &frame);
    let near = at(&img, Vec2::new(-3.0, 1.0));
    let far_up = at(&img, Vec2::new(1.0, 3.8));
    let behind = at(&img, Vec2::new(1.0, 0.0));
    assert!(near > far_up, "atténuation : {near} > {far_up}");
    assert!(
        far_up > behind + 20,
        "ombre derrière le mur : {far_up} > {behind}"
    );
    assert_eq!(r2.stats().lights, 1);
    assert_eq!(r2.stats().occluders, 1);

    // Sans ombres, le point derrière le mur est éclairé.
    let no_shadow = render(
        &mut r,
        &mut r2,
        &Frame2d {
            shadows: false,
            ..frame
        },
    );
    assert!(at(&no_shadow, Vec2::new(1.0, 0.0)) > behind + 20);
}

#[test]
fn normal_map_changes_lighting_side() {
    let Some((mut r, mut r2)) = setup() else {
        return;
    };
    // Normale penchée vers la gauche (rouge faible) : éclairée par une lumière à gauche.
    let left = r2
        .load_normal_map(
            r.gpu(),
            &ImageData::from_rgba(1, 1, vec![20, 128, 160, 255]).unwrap(),
        )
        .unwrap();
    let camera = Camera2d::new(Vec2::ZERO, 10.0);
    let sprite = Sprite2d {
        normal: Some(left),
        ..Sprite2d::new(Renderer2d::WHITE, Vec2::ZERO, Vec2::splat(2.0))
    };
    let light_at = |x: f32| Light2d {
        height: 0.5,
        ..Light2d::point(Vec2::new(x, 0.0), 10.0)
    };
    let sprites = [sprite];
    let mut lit = |x: f32| {
        let lights = [light_at(x)];
        let frame = Frame2d {
            lights: &lights,
            ambient: [0.0; 3],
            lighting: true,
            ..Frame2d::unlit(&camera, &sprites)
        };
        at(&render(&mut r, &mut r2, &frame), Vec2::ZERO)
    };
    let lit_left = lit(-3.0);
    let lit_right = lit(3.0);
    assert!(lit_left > lit_right + 30, "{lit_left} > {lit_right}");
}

/// Phase 134 : une normal map compressée (deux canaux) éclaire comme l'image d'origine, que
/// le GPU lise son format ou qu'elle soit décodée sur le CPU.
#[test]
fn compressed_normal_maps_light_like_the_original() {
    use se_render::ktx2::{Ktx2Texture, TextureFormat, encode_image, write_ktx2};
    let Some((mut r, mut r2)) = setup() else {
        return;
    };
    let rgba = [60, 170, 228, 255].repeat(16);
    let original = ImageData::from_rgba(4, 4, rgba.clone()).unwrap();
    let mut lit = |image: &ImageData, x: f32| {
        let map = r2.load_normal_map(r.gpu(), image).unwrap();
        let sprites = [Sprite2d {
            normal: Some(map),
            ..Sprite2d::new(Renderer2d::WHITE, Vec2::ZERO, Vec2::splat(2.0))
        }];
        let camera = Camera2d::new(Vec2::ZERO, 10.0);
        let lights = [Light2d {
            height: 1.0,
            ..Light2d::point(Vec2::new(x, 0.5), 10.0)
        }];
        let frame = Frame2d {
            lights: &lights,
            ambient: [0.0; 3],
            lighting: true,
            ..Frame2d::unlit(&camera, &sprites)
        };
        at(&render(&mut r, &mut r2, &frame), Vec2::ZERO)
    };
    for format in TextureFormat::ALL.into_iter().filter(|f| f.is_normal()) {
        let file = write_ktx2(
            &Ktx2Texture {
                width: 4,
                height: 4,
                format,
                levels: vec![encode_image(format, 4, 4, &rgba).unwrap()],
            },
            true,
        )
        .unwrap();
        let compressed = ImageData::from_ktx2_bytes(&file, "normales").unwrap();
        for x in [-3.0, 3.0] {
            let (want, got) = (lit(&original, x), lit(&compressed, x));
            assert!(
                want.abs_diff(got) <= 3,
                "{} : {got} au lieu de {want}",
                format.name()
            );
        }
    }
}

#[test]
fn spot_light_only_lights_its_cone() {
    let Some((mut r, mut r2)) = setup() else {
        return;
    };
    let camera = Camera2d::new(Vec2::ZERO, 10.0);
    let floor = [Sprite2d::new(
        Renderer2d::WHITE,
        Vec2::ZERO,
        Vec2::splat(10.0),
    )];
    let spot = Light2d {
        cone: Some((0.0, 40f32.to_radians())),
        height: 2.0,
        ..Light2d::point(Vec2::new(-4.0, 0.0), 9.0)
    };
    let frame = Frame2d {
        lights: &[spot],
        ambient: [0.0; 3],
        lighting: true,
        ..Frame2d::unlit(&camera, &floor)
    };
    let img = render(&mut r, &mut r2, &frame);
    assert!(at(&img, Vec2::new(0.0, 0.0)) > 30);
    assert!(at(&img, Vec2::new(-4.0, 3.0)) < 5);
}
