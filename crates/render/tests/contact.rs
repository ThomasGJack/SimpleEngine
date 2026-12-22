//! Ombres de contact en espace écran : elles ne retirent que la lumière du soleil, et leur
//! dessin est continu (phase 105, contours en pointillés au pied des objets).
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, Frame3d, ModelData, ModelInstance, OffscreenRenderer, PostSettings,
    Quality,
};

const WIDTH: usize = 480;
const HEIGHT: usize = 270;

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(WIDTH as u32, HEIGHT as u32) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

/// Luminosité (0..255) de chaque pixel de la scène : boules, cubes et cylindres posés au sol.
fn shot(r: &mut OffscreenRenderer, instances: &[ModelInstance], sun: bool, on: bool) -> Vec<i32> {
    let mut post = PostSettings::preset(Quality::Medium);
    post.exposure.auto = false;
    post.anti_aliasing = AntiAliasing::None;
    post.gi.enabled = false;
    post.lueur.enabled = false;
    post.reflections.enabled = false;
    post.ssao.enabled = false;
    post.ssr.enabled = false;
    post.shadows.enabled = sun;
    post.contact_shadows.enabled = on;
    post.contact_shadows.intensity = 1.0;
    let camera = Camera3d::look_at(Vec3::new(0.0, 1.7, 5.0), Vec3::new(0.0, 0.3, 0.0));
    let frame = Frame3d {
        post,
        ..Frame3d::new(camera, instances)
    };
    let image = r.render_3d(&frame).unwrap();
    image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2])) / 3)
        .collect()
}

#[test]
fn contact_shadows_only_remove_sunlight_and_have_no_dots() {
    let Some(mut r) = renderer() else { return };
    let ground = r
        .load_model(&ModelData::plane(40.0, [0.6, 0.6, 0.6, 1.0]))
        .unwrap();
    let cube = r.load_model(&ModelData::cube(1.0, [0.7; 4])).unwrap();
    let ball = r.load_model(&ModelData::sphere(1.0, [0.7; 4])).unwrap();
    let at = |model, x: f32, z: f32| {
        ModelInstance::new(model, Mat4::from_translation(Vec3::new(x, 0.5, z)))
    };
    let instances = [
        ModelInstance::new(ground, Mat4::IDENTITY),
        at(cube, -2.0, 0.0),
        at(ball, 0.0, 0.5),
        at(cube, 2.0, -1.0),
        at(ball, 1.2, 1.5),
    ];
    let sunny = shot(&mut r, &instances, false, false);
    let without = shot(&mut r, &instances, true, false);
    let with = shot(&mut r, &instances, true, true);

    // Au cœur d'une ombre portée, le soleil n'arrive déjà plus : rien à retirer.
    let dark: Vec<usize> = (0..sunny.len())
        .filter(|&i| sunny[i] - without[i] > 60)
        .collect();
    assert!(dark.len() > 500, "ombres portées : {} pixels", dark.len());
    let deepest = dark.iter().map(|&i| without[i]).min().unwrap();
    let wrong = dark
        .iter()
        .filter(|&&i| without[i] < deepest + 10 && without[i] - with[i] > 6)
        .count();
    // Un pixel du bord peut garder quelques niveaux de soleil : le contact a le droit de les ôter.
    assert!(
        wrong * 1000 <= dark.len(),
        "ombre assombrie deux fois sur {wrong} pixels parmi {}",
        dark.len()
    );

    // Sans ombre portée, chaque contact se voit seul, par zones continues : presque aucun
    // pixel sombre isolé.
    let contact = shot(&mut r, &instances, false, true);
    let marked = |x: usize, y: usize| sunny[y * WIDTH + x] - contact[y * WIDTH + x] > 10;
    let (mut total, mut alone) = (0, 0);
    for y in 1..HEIGHT - 1 {
        for x in 1..WIDTH - 1 {
            if !marked(x, y) {
                continue;
            }
            total += 1;
            let near = (y - 1..=y + 1)
                .flat_map(|v| (x - 1..=x + 1).map(move |u| (u, v)))
                .filter(|&(u, v)| marked(u, v))
                .count();
            // Le pixel lui-même et un voisin au plus.
            alone += usize::from(near <= 2);
        }
    }
    println!(
        "contact : {total} pixels, {alone} isolés, {} dans l'ombre",
        dark.len()
    );
    assert!(
        total > 50,
        "aucune ombre de contact visible ({total} pixels)"
    );
    assert!(alone * 20 < total, "{alone} pixels isolés sur {total}");
}
