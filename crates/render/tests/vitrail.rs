//! Validation phase 75 (Vitrail) sur un vrai GPU (lavapipe en CI, ta carte en local) :
//! - deux vitres qui se traversent : chaque moitié montre la bonne vitre devant (comme
//!   deux vitres posées l'une derrière l'autre), quel que soit l'ordre d'envoi ;
//! - 1000 objets transparents qui se croisent : même image quel que soit l'ordre d'envoi
//!   (aucune erreur d'ordre), en mode exact comme en mode approché ; temps par image
//!   affiché.
//!
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Instant;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, ImageData, MaterialOverride, ModelData, ModelId,
    ModelInstance, OffscreenRenderer, PostSettings, Quality, ShadingModel, TransparencyMode,
};

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join(format!("{name}.png")),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

fn glass(color: [f32; 3], alpha: f32) -> MaterialOverride {
    MaterialOverride {
        shading: ShadingModel::Unlit,
        base_color: [color[0], color[1], color[2], alpha],
        ..MaterialOverride::default()
    }
}

/// Vitre fine (cube aplati) tournée de `angle` radians autour de Y, centrée en `z`.
fn pane(model: ModelId, angle: f32, z: f32, material: MaterialOverride) -> ModelInstance {
    let mut i = ModelInstance::new(
        model,
        Mat4::from_scale_rotation_translation(
            Vec3::new(4.0, 2.5, 0.02),
            Quat::from_rotation_y(angle),
            Vec3::new(0.0, 1.5, z),
        ),
    );
    i.material = Some(material);
    i
}

fn settings(mode: TransparencyMode) -> PostSettings {
    let mut post = PostSettings::preset(Quality::Low);
    post.transparency.mode = mode;
    post.transparency.fragments_per_pixel = 16;
    post.transparency.max_layers = 32;
    post
}

fn render(
    renderer: &mut OffscreenRenderer,
    instances: &[ModelInstance],
    mode: TransparencyMode,
) -> ImageData {
    let camera = Camera3d::look_at(Vec3::new(0.0, 1.5, 6.0), Vec3::new(0.0, 1.5, 0.0));
    let frame = Frame3d {
        light: DirectionalLight {
            shadows: false,
            ..DirectionalLight::default()
        },
        clear_color: [0.9, 0.9, 0.9, 1.0],
        post: settings(mode),
        ..Frame3d::new(camera, instances)
    };
    renderer.render_3d(&frame).unwrap()
}

fn pixel(image: &ImageData, x: usize, y: usize) -> [i32; 3] {
    let w = image.width() as usize;
    let p = &image.rgba()[(y * w + x) * 4..][..3];
    [i32::from(p[0]), i32::from(p[1]), i32::from(p[2])]
}

fn close(a: [i32; 3], b: [i32; 3], tolerance: i32) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= tolerance)
}

/// Écart moyen et part des pixels qui diffèrent de plus de 6 niveaux.
fn difference(a: &ImageData, b: &ImageData) -> (f64, f64) {
    let (mut sum, mut bad, mut n) = (0.0f64, 0usize, 0usize);
    for (p, q) in a
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0)
    {
        let d = (0..3)
            .map(|k| (i32::from(p[k]) - i32::from(q[k])).abs())
            .max()
            .unwrap_or(0);
        sum += f64::from(d);
        bad += usize::from(d > 6);
        n += 1;
    }
    (sum / n as f64, bad as f64 / n as f64)
}

#[test]
fn crossing_panes_show_the_right_one_in_front_on_each_side() {
    let Ok(mut renderer) = OffscreenRenderer::new(480, 270) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let model = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let red = glass([1.0, 0.05, 0.05], 0.6);
    let blue = glass([0.05, 0.1, 1.0], 0.6);
    // Références : vitres parallèles, rouge devant ou bleue devant.
    let red_front = render(
        &mut renderer,
        &[pane(model, 0.0, 0.5, red), pane(model, 0.0, -0.5, blue)],
        TransparencyMode::Exact,
    );
    let blue_front = render(
        &mut renderer,
        &[pane(model, 0.0, 0.5, blue), pane(model, 0.0, -0.5, red)],
        TransparencyMode::Exact,
    );
    let (cx, cy) = (240, 135);
    let ref_red = pixel(&red_front, cx, cy);
    let ref_blue = pixel(&blue_front, cx, cy);
    println!("rouge devant {ref_red:?}, bleue devant {ref_blue:?}");
    assert!(
        ref_red[0] > ref_blue[0] + 20 && ref_blue[2] > ref_red[2] + 20,
        "références trop proches : {ref_red:?} / {ref_blue:?}"
    );
    // Vitres qui se traversent au centre : à gauche la rouge est devant, à droite la bleue.
    let crossing = [pane(model, 0.35, 0.0, red), pane(model, -0.35, 0.0, blue)];
    let reversed = [crossing[1], crossing[0]];
    for mode in [TransparencyMode::Exact, TransparencyMode::Weighted] {
        let a = render(&mut renderer, &crossing, mode);
        let b = render(&mut renderer, &reversed, mode);
        save(&format!("vitres_croisees_{}", mode.name()), &a);
        let (mean, bad) = difference(&a, &b);
        println!(
            "{} : écart moyen selon l'ordre {mean:.3}, pixels différents {bad:.4}",
            mode.name()
        );
        assert!(
            bad < 0.002,
            "mode {} : l'image dépend de l'ordre d'envoi ({:.2} % des pixels)",
            mode.name(),
            bad * 100.0
        );
        let (left, right) = (pixel(&a, cx - 80, cy), pixel(&a, cx + 80, cy));
        println!("{} : gauche {left:?}, droite {right:?}", mode.name());
        if mode == TransparencyMode::Exact {
            // Exact : chaque côté vaut la référence « une vitre devant l'autre ».
            let (front_left, front_right) = if close(left, ref_red, 12) {
                (ref_red, ref_blue)
            } else {
                (ref_blue, ref_red)
            };
            assert!(
                close(left, front_left, 12) && close(right, front_right, 12),
                "ordre faux : gauche {left:?}, droite {right:?} (attendus {front_left:?} / {front_right:?})"
            );
            assert!(
                !close(left, right, 12),
                "les deux côtés devraient différer : {left:?} / {right:?}"
            );
        } else {
            // Approché : mélange sans erreur grossière (couleur entre les deux références).
            for p in [left, right] {
                assert!(
                    p[0] >= ref_blue[0].min(ref_red[0]) - 25
                        && p[0] <= ref_red[0].max(ref_blue[0]) + 25,
                    "mélange approché hors bornes : {p:?}"
                );
            }
        }
    }
}

/// Graine simple (déterministe).
fn lcg(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 33) as f32) / (1u64 << 31) as f32
}

#[test]
fn thousand_crossing_transparent_objects_have_no_order_errors() {
    let Ok(mut renderer) = OffscreenRenderer::new(640, 360) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let model = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let mut seed = 75u64;
    let mut objects = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let pos = Vec3::new(
            (lcg(&mut seed) - 0.5) * 8.0,
            lcg(&mut seed) * 4.0,
            (lcg(&mut seed) - 0.5) * 6.0,
        );
        let rot = Quat::from_euler(
            glam::EulerRot::XYZ,
            lcg(&mut seed) * 6.3,
            lcg(&mut seed) * 6.3,
            lcg(&mut seed) * 6.3,
        );
        let scale = Vec3::new(
            0.15 + lcg(&mut seed) * 0.6,
            0.15 + lcg(&mut seed) * 0.6,
            0.02 + lcg(&mut seed) * 0.2,
        );
        let color = [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)];
        let mut i = ModelInstance::new(
            model,
            Mat4::from_scale_rotation_translation(scale, rot, pos),
        );
        // Verre, eau, fumée, feuillage : opacités variées, éclairés ou non.
        let mut m = glass(color, 0.15 + lcg(&mut seed) * 0.6);
        if lcg(&mut seed) > 0.5 {
            m.shading = ShadingModel::Standard;
        }
        i.material = Some(m);
        objects.push(i);
    }
    let reversed: Vec<ModelInstance> = objects.iter().rev().copied().collect();
    for mode in [TransparencyMode::Exact, TransparencyMode::Weighted] {
        let a = render(&mut renderer, &objects, mode);
        let b = render(&mut renderer, &reversed, mode);
        save(&format!("mille_transparents_{}", mode.name()), &a);
        let (mean, bad) = difference(&a, &b);
        // Temps par image (rendu soumis puis attendu).
        let begin = Instant::now();
        for _ in 0..3 {
            render(&mut renderer, &objects, mode);
        }
        let ms = begin.elapsed().as_secs_f64() * 1000.0 / 3.0;
        println!(
            "{} — 1000 transparents, {} : {ms:.1} ms par image (avec relecture), écart selon l'ordre {mean:.3}, pixels différents {bad:.4}, {:?}",
            renderer.gpu().adapter_summary(),
            mode.name(),
            renderer.renderer_3d().unwrap().vitrail_stats()
        );
        assert!(
            bad < 0.002,
            "mode {} : l'image dépend de l'ordre d'envoi ({:.2} % des pixels)",
            mode.name(),
            bad * 100.0
        );
        // L'image n'est pas vide : beaucoup de pixels colorés par les transparents.
        let tinted = a
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (i32::from(p[0]) - i32::from(p[2])).abs() > 12)
            .count();
        assert!(
            tinted > 640 * 360 / 5,
            "trop peu de transparents visibles : {tinted}"
        );
    }
}

/// Phase 183 : le voile laisse voir ce qui est derrière lui, dans les deux modes, et ne se voit
/// pas à travers un objet opaque.
#[test]
fn a_veil_tints_what_is_behind_and_hides_behind_solid_objects() {
    let Ok(mut renderer) = OffscreenRenderer::new(320, 180) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let solid = pane(cube, 0.0, 0.0, glass([0.8, 0.1, 0.1], 1.0));
    let veil = MaterialOverride {
        shading: ShadingModel::Veil,
        base_color: [0.1, 0.1, 0.8, 0.3],
        ..MaterialOverride::default()
    };
    for mode in [TransparencyMode::Exact, TransparencyMode::Weighted] {
        let alone = render(&mut renderer, std::slice::from_ref(&solid), mode);
        let front = [solid, pane(cube, 0.0, 1.0, veil)];
        let front = render(&mut renderer, &front, mode);
        let (bare, tinted) = (pixel(&alone, 160, 90), pixel(&front, 160, 90));
        assert!(
            tinted[2] > bare[2] + 5 && tinted[0] < bare[0] && tinted[0] > 60,
            "{mode:?} : {bare:?} puis {tinted:?}"
        );
        let behind = [solid, pane(cube, 0.0, -1.0, veil)];
        let behind = render(&mut renderer, &behind, mode);
        assert!(
            close(bare, pixel(&behind, 160, 90), 1),
            "{mode:?} : voile caché visible"
        );
    }
}

/// Un voile sert à voir au travers : hors du cadre, entre le soleil et le sol, il ne change rien à
/// l'image, avec des cartes d'ombre ou des rayons. Une vitre teintée au même endroit l'assombrit.
#[test]
fn a_veil_casts_no_shadow() {
    let Ok(mut renderer) = OffscreenRenderer::new(320, 180) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let plate = |y: f32, material| ModelInstance {
        material: Some(material),
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::Y * y) * Mat4::from_scale(Vec3::new(20.0, 0.1, 20.0)),
        )
    };
    let floor = plate(0.0, MaterialOverride::default());
    let veil = MaterialOverride {
        shading: ShadingModel::Veil,
        ..glass([0.1, 0.1, 0.8], 0.5)
    };
    let tinted = MaterialOverride {
        shading: ShadingModel::Glass,
        ..glass([0.1, 0.1, 0.8], 0.5)
    };
    let mut look = |instances: &[ModelInstance], rays: bool| {
        let mut post = settings(TransparencyMode::Exact);
        post.ray_tracing.enabled = rays;
        let frame = Frame3d {
            light: DirectionalLight {
                direction: Vec3::NEG_Y,
                ..DirectionalLight::default()
            },
            post,
            ..Frame3d::new(
                Camera3d::look_at(Vec3::new(0.0, 2.0, 3.0), Vec3::ZERO),
                instances,
            )
        };
        renderer.render_3d(&frame).unwrap()
    };
    for rays in [false, true] {
        let bare = pixel(&look(&[floor], rays), 160, 90);
        let veiled = pixel(&look(&[floor, plate(6.0, veil)], rays), 160, 90);
        let shaded = pixel(&look(&[floor, plate(6.0, tinted)], rays), 160, 90);
        assert!(
            close(bare, veiled, 1),
            "rayons {rays} : {bare:?} puis {veiled:?} sous un voile"
        );
        assert!(
            shaded[0] + 10 < bare[0],
            "rayons {rays} : {bare:?} puis {shaded:?} sous une vitre"
        );
    }
}
