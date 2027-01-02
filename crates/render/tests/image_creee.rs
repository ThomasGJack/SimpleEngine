//! Image créée entre deux vraies : comparée à la vraie image du milieu, calculée par le moteur.
//!
//! `SE_SHOT_DIR=dossier` enregistre les images. Sans GPU, les essais sont ignorés, sauf si
//! `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    AntiAliasing, Camera3d, Frame3d, ImageData, ModelData, ModelId, ModelInstance, Mover,
    OffscreenRenderer, PostSettings,
};

const SIZE: (u32, u32) = (640, 360);
/// Temps entre deux vraies images (s).
const REAL: f32 = 1.0 / 40.0;

fn renderer() -> Option<(OffscreenRenderer, ModelId)> {
    let mut r = match OffscreenRenderer::new(SIZE.0, SIZE.1) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let cube = r.load_model(&ModelData::builtin("@cube").unwrap()).unwrap();
    Some((r, cube))
}

fn block(cube: ModelId, at: Mat4, size: Vec3, tint: [f32; 4]) -> ModelInstance {
    ModelInstance {
        tint,
        ..ModelInstance::new(cube, at * Mat4::from_scale(size))
    }
}

/// Une rue : façade à lames claires et sombres, marquage, piliers proches, et une voiture rayée
/// dont une roue tourne. Rend les objets et ceux qui bougent.
fn street(cube: ModelId, time: f32, speed: f32) -> (Vec<ModelInstance>, Vec<Mover>) {
    let place = |x: f32, y: f32, z: f32| Mat4::from_translation(Vec3::new(x, y, z));
    let mut out = vec![block(
        cube,
        place(0.0, -0.05, 0.0),
        Vec3::new(80.0, 0.1, 40.0),
        [0.25, 0.25, 0.27, 1.0],
    )];
    for i in -30..30 {
        let x = i as f32 + 0.5;
        let light = if i % 2 == 0 { 0.85 } else { 0.35 };
        let tint = [light, light * 0.95, light * 0.85, 1.0];
        out.push(block(
            cube,
            place(x, 1.5, -4.0),
            Vec3::new(0.9, 3.0, 0.3),
            tint,
        ));
        let mark = [0.9, 0.9, 0.9, 1.0];
        out.push(block(
            cube,
            place(x, 0.01, 2.2),
            Vec3::new(0.5, 0.02, 0.15),
            mark,
        ));
        if i % 4 == 0 {
            let post = [0.15, 0.35, 0.2, 1.0];
            out.push(block(
                cube,
                place(x, 1.0, 3.4),
                Vec3::new(0.12, 2.0, 0.12),
                post,
            ));
        }
    }
    let still = out.len();
    let x = time * speed;
    out.push(block(
        cube,
        place(x, 0.85, 0.0),
        Vec3::new(4.2, 1.3, 1.8),
        [0.8, 0.05, 0.04, 1.0],
    ));
    for i in 0..9 {
        let at = place(x - 1.8 + i as f32 * 0.4, 0.85, 0.91);
        out.push(block(
            cube,
            at,
            Vec3::new(0.12, 0.9, 0.02),
            [0.95, 0.9, 0.2, 1.0],
        ));
    }
    let wheel = place(x + 1.2, 0.5, 1.0) * Mat4::from_quat(Quat::from_rotation_z(-time * 6.0));
    out.push(block(cube, wheel, Vec3::new(0.7, 0.12, 0.1), [0.9; 4]));
    let movers = (still..out.len())
        .map(|i| Mover {
            instance: i as u32,
            key: i as u64,
        })
        .collect();
    (out, movers)
}

struct Shot {
    name: &'static str,
    /// Vitesse de la voiture (m/s).
    car: f32,
    camera: fn(f32) -> Camera3d,
}

fn look(eye: Vec3, yaw: f32) -> Camera3d {
    let ahead = Quat::from_rotation_y(yaw.to_radians()) * Vec3::new(0.0, -0.1, -1.0);
    Camera3d::look_at(eye, eye + ahead)
}

const SHOTS: [Shot; 4] = [
    Shot {
        name: "voiture",
        car: 14.0,
        camera: |_| look(Vec3::new(0.0, 1.8, 7.0), 0.0),
    },
    Shot {
        name: "regard",
        car: 0.0,
        camera: |t| look(Vec3::new(0.0, 1.8, 7.0), t * 120.0),
    },
    Shot {
        name: "pas-de-cote",
        car: 0.0,
        camera: |t| look(Vec3::new(t * 6.0, 1.8, 7.0), 0.0),
    },
    Shot {
        name: "tout-ensemble",
        car: 10.0,
        camera: |t| look(Vec3::new(t * 3.0, 1.8, 7.0 - t * 5.0), t * 60.0),
    },
];

fn draw(
    r: &mut OffscreenRenderer,
    cube: ModelId,
    shot: &Shot,
    time: f32,
    first: bool,
) -> ImageData {
    let (scene, movers) = street(cube, time, shot.car);
    let mut post = PostSettings::off();
    post.anti_aliasing = AntiAliasing::Smaa;
    r.render_3d(&Frame3d {
        post,
        continuous: !first,
        dt: REAL,
        movers: &movers,
        ..Frame3d::new((shot.camera)(time), &scene)
    })
    .unwrap()
}

/// Écart en décibels (plus c'est grand, plus les images se ressemblent), et part des pixels
/// nettement faux.
fn compare(a: &ImageData, b: &ImageData) -> (f64, f64) {
    let (mut sum, mut wrong) = (0.0, 0_u32);
    let pixels = |i: &ImageData| i.rgba().as_chunks::<4>().0.to_vec();
    for (p, q) in pixels(a).iter().zip(&pixels(b)) {
        let mut most = 0;
        for c in 0..3 {
            let d = i32::from(p[c]) - i32::from(q[c]);
            sum += f64::from(d * d);
            most = most.max(d.abs());
        }
        wrong += u32::from(most > 48);
    }
    let pixels = f64::from(SIZE.0 * SIZE.1);
    let mse: f64 = sum / (pixels * 3.0);
    (
        10.0 * (255.0_f64 * 255.0 / mse.max(1e-6)).log10(),
        f64::from(wrong) / pixels,
    )
}

fn save(name: &str, image: &ImageData) {
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
}

/// Moyenne simple de deux images : ce que fait une création sans vitesses.
fn mixed(a: &ImageData, b: &ImageData) -> ImageData {
    let pixels = a.rgba().iter().zip(b.rgba());
    let mixed = pixels.map(|(x, y)| ((u16::from(*x) + u16::from(*y)) / 2) as u8);
    ImageData::from_rgba(SIZE.0, SIZE.1, mixed.collect()).unwrap()
}

#[test]
fn a_created_image_looks_like_the_real_one_in_the_middle() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    for shot in &SHOTS {
        r.set_frame_creation(true).unwrap();
        let mut images = Vec::new();
        for i in 0..3_u8 {
            let time = (f32::from(i) - 1.0) * REAL;
            images.push(draw(&mut r, cube, shot, time, i == 0));
        }
        let created = r.created_image().unwrap().unwrap();
        r.set_frame_creation(false).unwrap();
        let truth = draw(&mut r, cube, shot, 0.5 * REAL, true);
        let (close, wrong) = compare(&created, &truth);
        let (mix, mix_wrong) = compare(&mixed(&images[1], &images[2]), &truth);
        let (kept, kept_wrong) = compare(&images[2], &truth);
        println!(
            "{} : image créée {close:.1} dB, {:.2} % de pixels faux ; simple mélange {mix:.1} dB, {:.2} % ; image répétée {kept:.1} dB, {:.2} %",
            shot.name,
            wrong * 100.0,
            mix_wrong * 100.0,
            kept_wrong * 100.0
        );
        for (name, image) in [
            ("avant", &images[1]),
            ("creee", &created),
            ("vraie", &truth),
            ("apres", &images[2]),
        ] {
            save(&format!("{}-{name}", shot.name), image);
        }
        assert!(close > mix + 5.0 && close > kept + 5.0, "{}", shot.name);
        assert!(wrong < 0.01, "{} : {wrong}", shot.name);
    }
}

#[test]
fn a_still_scene_gives_the_same_image() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let shot = Shot {
        name: "immobile",
        car: 0.0,
        camera: |_| look(Vec3::new(0.0, 1.8, 7.0), 0.0),
    };
    r.set_frame_creation(true).unwrap();
    draw(&mut r, cube, &shot, 0.0, true);
    assert!(
        r.created_image().unwrap().is_none(),
        "une image isolée n'a pas de milieu"
    );
    let real = draw(&mut r, cube, &shot, 0.0, false);
    let created = r.created_image().unwrap().unwrap();
    assert_eq!(compare(&created, &real).1, 0.0);
    assert!(compare(&created, &real).0 > 50.0);
    // Changement de plan : rien à créer.
    draw(&mut r, cube, &shot, 0.0, true);
    assert!(r.created_image().unwrap().is_none());
}

/// Suite d'images pour une vidéo de démonstration, dans `SE_SHOT_DIR` : vraies images à 30 par
/// seconde (`vraie-N`) et images créées juste avant chacune (`creee-N`).
#[test]
#[ignore = "produit les images d'une vidéo"]
fn frames_for_a_video() {
    if std::env::var_os("SE_SHOT_DIR").is_none() {
        return;
    }
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let shot = Shot {
        name: "video",
        car: 9.0,
        camera: |t| {
            let turn = (t * 2.6).sin() * 22.0;
            look(Vec3::new(t * 3.0, 1.8, 7.0), turn)
        },
    };
    r.set_frame_creation(true).unwrap();
    for i in 0..75_u8 {
        let time = f32::from(i) / 30.0 - 1.25;
        let real = draw(&mut r, cube, &shot, time, i == 0);
        save(&format!("vraie-{i:03}"), &real);
        let created = r.created_image().unwrap().unwrap_or(real);
        save(&format!("creee-{i:03}"), &created);
    }
}
