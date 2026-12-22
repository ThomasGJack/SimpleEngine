//! Écran partagé (phase 131, GPU réel) : chaque vue montre ce que verrait sa caméra seule.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera2d, Camera3d, Frame3d, ImageData, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality, Sprite, ViewRect,
};

const SIZE: (u32, u32) = (320, 240);

fn region(image: &ImageData, (x, y, w, h): (u32, u32, u32, u32)) -> Vec<[u8; 4]> {
    let mut out = Vec::new();
    for row in y..y + h {
        for column in x..x + w {
            let i = ((row * image.width() + column) * 4) as usize;
            out.push(image.rgba()[i..i + 4].try_into().unwrap());
        }
    }
    out
}

fn different(a: &[[u8; 4]], b: &[[u8; 4]]) -> usize {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count()
}

/// Quatre caméras autour des mêmes objets : chaque quart est identique à la même caméra
/// rendue seule à cette taille, en images isolées comme en continu (TAA, exposition).
#[test]
fn each_view_matches_its_camera_alone() {
    let rects = ViewRect::layout(4);
    let places: Vec<_> = rects.iter().map(|r| r.pixels(SIZE)).collect();
    let cameras: Vec<Camera3d> = [(6.0, 0.0), (0.0, 6.0), (-6.0, 0.0), (0.0, -6.0)]
        .map(|(x, z)| Camera3d::look_at(Vec3::new(x, 3.0, z), Vec3::new(0.0, 0.5, 0.0)))
        .to_vec();
    let cube = ModelData::builtin("@cube").unwrap();
    let scene = |renderer: &mut OffscreenRenderer| {
        let id = renderer.load_model(&cube).unwrap();
        let tinted = |at: Vec3, scale: Vec3, tint| ModelInstance {
            tint,
            ..ModelInstance::new(id, Mat4::from_translation(at) * Mat4::from_scale(scale))
        };
        vec![
            tinted(
                Vec3::NEG_Y * 0.55,
                Vec3::new(12.0, 0.1, 12.0),
                [0.5, 0.5, 0.5, 1.0],
            ),
            tinted(Vec3::X * 1.5, Vec3::ONE, [1.0, 0.1, 0.1, 1.0]),
            tinted(Vec3::NEG_X * 1.5, Vec3::ONE, [0.1, 0.1, 1.0, 1.0]),
            tinted(Vec3::Z * 1.5, Vec3::ONE, [0.1, 1.0, 0.1, 1.0]),
        ]
    };
    for continuous in [false, true] {
        // Lueur est remplacée par les sondes de la scène en écran partagé : même réglage ici.
        let mut post = PostSettings::preset(Quality::Medium);
        post.lueur.enabled = false;
        post.shadows.cache = false;
        post.budget.enabled = false;
        let rounds = if continuous { 6 } else { 1 };
        let mut split = OffscreenRenderer::new(SIZE.0, SIZE.1).unwrap();
        let instances = scene(&mut split);
        let frames: Vec<Frame3d<'_>> = cameras
            .iter()
            .map(|c| Frame3d {
                post: post.clone(),
                continuous,
                ..Frame3d::new(*c, &instances)
            })
            .collect();
        let mut shared = None;
        for _ in 0..rounds {
            shared = Some(split.render_split_3d(&rects, &frames).unwrap());
        }
        let shared = shared.unwrap();
        if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
            let name = format!("split_{continuous}.png");
            std::fs::write(
                std::path::Path::new(&dir).join(name),
                shared.to_png().unwrap(),
            )
            .unwrap();
        }
        let mut views = Vec::new();
        for (camera, place) in cameras.iter().zip(&places) {
            let mut alone = OffscreenRenderer::new(place.2, place.3).unwrap();
            let instances = scene(&mut alone);
            let frame = Frame3d {
                post: post.clone(),
                continuous,
                ..Frame3d::new(*camera, &instances)
            };
            let mut image = None;
            for _ in 0..rounds {
                image = Some(alone.render_3d(&frame).unwrap());
            }
            let expected = region(&image.unwrap(), (0, 0, place.2, place.3));
            let got = region(&shared, *place);
            let diff = different(&expected, &got);
            assert!(
                diff * 100 < got.len(),
                "vue différente de la caméra seule : {diff} pixels sur {} (continu : {continuous})",
                got.len()
            );
            views.push(got);
        }
        assert!(
            different(&views[0], &views[2]) > views[0].len() / 50,
            "les vues opposées doivent différer"
        );
    }
}

/// En 2D : chaque vue suit sa caméra, l'interface passe par-dessus, le trait reste noir.
#[test]
fn sprites_split_with_overlay() {
    let mut r = OffscreenRenderer::new(200, 100).unwrap();
    let white = r
        .load_texture(&ImageData::from_rgba(1, 1, vec![255; 4]).unwrap())
        .unwrap();
    let sprite = |x: f32, color| Sprite {
        color,
        ..Sprite::new(white, glam::Vec2::new(x, 0.0), glam::Vec2::splat(10.0))
    };
    let world = [
        sprite(-20.0, [1.0, 0.0, 0.0, 1.0]),
        sprite(20.0, [0.0, 0.0, 1.0, 1.0]),
    ];
    let cameras = [-20.0, 20.0].map(|x| Camera2d::new(glam::Vec2::new(x, 0.0), 4.0));
    let hud = vec![sprite(0.0, [0.0, 1.0, 0.0, 1.0])];
    // L'interface : un carré vert en haut de l'écran entier.
    let hud_camera = Camera2d::new(glam::Vec2::new(0.0, -13.0), 20.0);
    r.set_overlay(hud_camera, hud);
    let image = r
        .render_split(&ViewRect::layout(2), &mut |v| {
            v.sprites.draw(
                v.gpu,
                v.encoder,
                v.target,
                v.size,
                &cameras[v.index],
                &world,
            )
        })
        .unwrap();
    let at = |x, y| region(&image, (x, y, 1, 1))[0];
    assert_eq!(at(40, 80), [255, 0, 0, 255]);
    assert_eq!(at(160, 80), [0, 0, 255, 255]);
    assert_eq!(at(100, 80), [0, 0, 0, 255], "trait entre les vues");
    assert_eq!(at(100, 2), [0, 255, 0, 255], "interface par-dessus");
}
