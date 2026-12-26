//! Phase 210 : l'appareil photo réel suit les lois de l'optique (exposition, lentilles minces,
//! temps de pose), et une caméra qui n'en demande rien garde son image.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, CompareSettings, Frame3d, ImageData, LightScale, MaterialOverride,
    ModelData, ModelId, ModelInstance, Mover, OffscreenRenderer, PathTraceSettings, PhysicalCamera,
    PostSettings, Quality, Tonemap, blur_diameter, compare_images,
};

const SIZE: (u32, u32) = (640, 360);
const ASPECT: f32 = 640.0 / 360.0;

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

/// Objet qui brille de `light` unités, sans autre lumière.
fn glowing(model: ModelId, at: Vec3, size: Vec3, light: f32) -> ModelInstance {
    ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [light; 3],
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(model, Mat4::from_translation(at) * Mat4::from_scale(size))
    }
}

/// Image brute : ni courbe, ni lissage, vraie échelle de lumière.
fn raw(camera: PhysicalCamera) -> PostSettings {
    let mut post = PostSettings::off();
    post.anti_aliasing = AntiAliasing::None;
    post.tonemap = Tonemap::None;
    post.light_scale = LightScale::Real;
    post.quality = Quality::Ultra;
    post.camera = Some(camera);
    post
}

/// Caméra au centre, qui regarde vers −Z, avec le champ d'un 24 × 36 et de `focal` mm.
fn view(focal: f32) -> Camera3d {
    Camera3d {
        fov_y: 2.0 * (36.0 / ASPECT / 2.0 / focal).atan(),
        near: 0.05,
        ..Camera3d::look_at(Vec3::ZERO, Vec3::NEG_Z)
    }
}

fn frame<'a>(camera: Camera3d, scene: &'a [ModelInstance], post: &PostSettings) -> Frame3d<'a> {
    let mut frame = Frame3d {
        post: post.clone(),
        clear_color: [0.0, 0.0, 0.0, 1.0],
        ..Frame3d::new(camera, scene)
    };
    frame.light.intensity = 0.0;
    frame.light.ambient = Vec3::ZERO;
    frame
}

fn manual(aperture: f32, shutter: f32, iso: f32) -> PhysicalCamera {
    PhysicalCamera {
        aperture: Some(aperture),
        shutter: Some(shutter),
        iso: Some(iso),
        focus: Some(5.0),
        ..PhysicalCamera::default()
    }
}

/// Valeur (0 à 1, linéaire) d'un pixel.
fn linear(image: &ImageData, x: u32, y: u32) -> f32 {
    let v = f32::from(image.rgba()[((y * image.width() + x) * 4) as usize]) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[test]
fn one_stop_is_exactly_half_the_light() {
    let Some((mut r, _)) = renderer() else { return };
    // À 1/100 s, f/4 et 100 ISO, un gris de 40 unités (4000 cd/m²) est juste sous le blanc.
    let mut shot = |light: f32, camera: PhysicalCamera| {
        let mut f = frame(view(50.0), &[], &raw(camera));
        f.clear_color = [f64::from(light), f64::from(light), f64::from(light), 1.0];
        r.render_3d(&f).unwrap().rgba()[0]
    };
    let base = manual(4.0, 0.01, 100.0);
    let mut seen = Vec::new();
    for step in 0..12 {
        let light = 4.0 + 0.13 * step as f32;
        let full = shot(light, base);
        seen.push(full);
        // Un cran de moins sous une lumière double : la même image, au pas de l'écran près (moins
        // de 1 % à ces niveaux).
        for half in [
            manual(5.6, 0.01, 100.0),
            manual(4.0, 0.005, 100.0),
            manual(4.0, 0.01, 50.0),
        ] {
            let other = shot(light * 2.0, half);
            assert!(
                full.abs_diff(other) <= 1,
                "{light} : {full} puis {other}, {half:?}"
            );
        }
        assert!(
            shot(light * 1.03, base) > full,
            "l'image distingue 3 % à {light}"
        );
    }
    assert!(seen[0] > 150 && seen[11] < 255, "{seen:?}");
}

/// Étalement horizontal (pixels carrés) de la lumière d'un point. Un disque uniforme de rayon R a
/// une variance de R² / 4 par axe.
fn spread(image: &ImageData) -> f32 {
    let (mut sum, mut x1, mut x2) = (0.0f64, 0.0f64, 0.0f64);
    for y in 0..image.height() {
        for x in 0..image.width() {
            let l = f64::from(linear(image, x, y));
            sum += l;
            x1 += l * f64::from(x);
            x2 += l * f64::from(x) * f64::from(x);
        }
    }
    assert!(sum > 0.0, "point invisible");
    let mean = x1 / sum;
    (x2 / sum - mean * mean) as f32
}

#[test]
fn a_point_blurs_like_the_thin_lens_law() {
    let Some((r, _)) = renderer() else {
        return;
    };
    let size = (1280, 720);
    let mut r = OffscreenRenderer::with_gpu(r.gpu().clone(), size.0, size.1).unwrap();
    let cube = r.load_model(&ModelData::builtin("@cube").unwrap()).unwrap();
    // 85 mm à f/1,8, net à 3 m ; un point devant et deux derrière.
    let (focal, stop, focus) = (85.0, 1.8, 3.0);
    let mut camera = manual(stop, 0.01, 100.0);
    camera.focus = Some(focus);
    camera.depth_blur = true;
    camera.blades = 0;
    for distance in [1.7, 6.0, 25.0] {
        // Un petit carré lumineux de 2 pixels, réglé pour ne pas saturer une fois étalé.
        let side = 2.0 * distance * 36.0 / focal / size.0 as f32;
        let law = blur_diameter(focal, se_render::exact_aperture(stop), focus, distance) / 36.0
            * size.0 as f32;
        let light = 0.2 * law * law;
        let scene = [glowing(
            cube,
            Vec3::new(0.0, 0.0, -distance - side * 0.5),
            Vec3::splat(side),
            light,
        )];
        // Le point lui-même a une taille : son étalement, sans flou, est retiré.
        let sharp = PhysicalCamera {
            depth_blur: false,
            iso: Some(25.0),
            ..camera
        };
        let mut spread_of = |c| {
            let image = r.render_3d(&frame(view(focal), &scene, &raw(c))).unwrap();
            spread(&image)
        };
        let got = 4.0 * (spread_of(camera) - spread_of(sharp)).sqrt();
        eprintln!("à {distance} m : {got:.2} px, loi {law:.2} px");
        assert!((got / law - 1.0).abs() < 0.05, "{got} px pour {law} px");
    }
}

#[test]
fn a_moving_object_blurs_by_speed_times_pose() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    // Un carré blanc de 60 cm à 5 m, 50 mm : 1 m = 177,8 px.
    let px_per_m = 50.0 / 5.0 / 36.0 * SIZE.0 as f32;
    let dt = 1.0 / 60.0;
    for (speed, pose) in [
        (6.0f32, 1.0 / 60.0),
        (12.0, 1.0 / 60.0),
        (12.0, 1.0 / 125.0),
    ] {
        let mut camera = manual(4.0, pose, 100.0);
        camera.iso = Some(100.0 / 60.0 / pose);
        camera.motion_blur = true;
        let post = raw(camera);
        let mut image = None;
        for i in 0..3 {
            let x = (i - 2) as f32 * speed * dt;
            let scene = [glowing(
                cube,
                Vec3::new(x, 0.0, -5.3),
                Vec3::splat(0.6),
                1.5,
            )];
            let movers = [Mover {
                instance: 0,
                key: 1,
            }];
            let f = Frame3d {
                continuous: i > 0,
                dt,
                movers: &movers,
                ..frame(view(50.0), &scene, &post)
            };
            image = Some(r.render_3d(&f).unwrap());
        }
        let image = image.unwrap();
        // Longueur de chaque rampe : de 10 % à 90 % de la lumière, soit 80 % du flou.
        let row: Vec<f32> = (0..SIZE.0)
            .map(|x| (176..184).map(|y| linear(&image, x, y)).sum::<f32>())
            .collect();
        let top = row.iter().copied().fold(0.0, f32::max);
        let cross = |level: f32, rising: bool| {
            let n = row.len();
            let at = |i: usize| row[if rising { i } else { n - 1 - i }];
            let i = (1..n).find(|&i| at(i) >= level * top).unwrap();
            i as f32 - (at(i) - level * top) / (at(i) - at(i - 1)).max(1e-6)
        };
        let left = (cross(0.9, true) - cross(0.1, true)) / 0.8;
        let right = (cross(0.9, false) - cross(0.1, false)) / 0.8;
        let got = 0.5 * (left + right);
        let law = speed * pose * px_per_m;
        eprintln!("{speed} m/s, {pose:.4} s : {left:.2} et {right:.2} px, loi {law:.2} px");
        assert!((got / law - 1.0).abs() < 0.03, "{got} px pour {law} px");
    }
}

/// Un sujet net sur fond rayé, une barrière floue au premier plan et de petites lumières au loin.
fn still_life(cube: ModelId) -> Vec<ModelInstance> {
    let mut block = Vec::new();
    let mut add = |at: [f32; 3], size: [f32; 3], light: f32| {
        block.push(glowing(cube, at.into(), size.into(), light));
    };
    for i in 0..8 {
        let light = if i % 2 == 0 { 0.12 } else { 0.4 };
        add([i as f32 * 0.6 - 2.1, 0.0, -9.0], [0.6, 5.0, 0.1], light);
        let y = if i % 2 == 0 { 0.4 } else { -0.3 };
        add([i as f32 * 0.42 - 1.5, y, -7.5], [0.05, 0.05, 0.05], 12.0);
    }
    add([0.1, 0.0, -3.1], [0.35, 0.5, 0.2], 0.9);
    add([0.1, 0.05, -2.99], [0.2, 0.04, 0.02], 0.2);
    add([-0.2, -0.1, -1.75], [0.06, 0.8, 0.03], 0.6);
    add([0.3, -0.12, -1.75], [0.4, 0.03, 0.03], 0.3);
    block
}

#[test]
fn real_time_blur_matches_the_traced_lens() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let scene = still_life(cube);
    let mut camera = manual(1.4, 0.001, 100.0);
    camera.focus = Some(3.0);
    camera.depth_blur = true;
    let post = raw(camera);
    let f = frame(view(85.0), &scene, &post);
    let traced = match r.render_reference(
        &f,
        PathTraceSettings {
            samples: 256,
            ..PathTraceSettings::default()
        },
    ) {
        Ok(traced) => traced.image,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de ray tracing, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let real_time = r.render_3d(&f).unwrap();
    if let Some(dir) = std::env::var_os("SE_CAPTURES") {
        for (name, image) in [("reference", &traced), ("temps-reel", &real_time)] {
            let path = std::path::Path::new(&dir).join(format!("flou-{name}.png"));
            std::fs::write(path, image.to_png().unwrap()).unwrap();
        }
    }
    let gap = compare_images(&traced, &real_time, CompareSettings::default()).unwrap();
    eprintln!("écart visible moyen {:.4}", gap.mean);
    let (mut off, mut all) = (0.0, 0.0);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            off += (linear(&traced, x, y) - linear(&real_time, x, y)).abs();
            all += linear(&traced, x, y);
        }
    }
    eprintln!("écart moyen {:.2} % de la lumière", 100.0 * off / all);
    assert!(off / all < 0.05, "{:.2} %", 100.0 * off / all);
}

#[test]
fn a_camera_that_asks_nothing_changes_nothing() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let scene = still_life(cube);
    let mut plain = PostSettings::preset(Quality::Medium);
    plain.exposure.auto = true;
    let before = r.render_3d(&frame(view(50.0), &scene, &plain)).unwrap();
    plain.camera = Some(PhysicalCamera::default());
    let after = r.render_3d(&frame(view(50.0), &scene, &plain)).unwrap();
    assert!(before.rgba() == after.rgba());
}

#[test]
fn the_meter_reads_a_known_light_and_picks_real_settings() {
    let Some((mut r, _)) = renderer() else { return };
    let mut read = |nits: f64, camera: PhysicalCamera| {
        let mut f = frame(view(50.0), &[], &raw(camera));
        let l = nits / 100.0;
        f.clear_color = [l, l, l, 1.0];
        r.render_3d(&f).unwrap();
        let (gpu, renderer) = r.gpu_and_renderer_3d().unwrap();
        renderer.camera_reading(gpu).unwrap()
    };
    let auto = PhysicalCamera {
        metered: true,
        ..PhysicalCamera::default()
    };
    // Un mur à 4096 cd/m² : log2(4096 · 8) = 15 EV. La règle de 16 : f/16 et 1/100 s à 100 ISO.
    let sun = read(4096.0, auto);
    assert!((sun.scene_ev - 15.0).abs() < 0.05, "{sun:?}");
    assert!((sun.ev - 15.0).abs() < 0.05, "{sun:?}");
    assert!(sun.iso < 101.0 && sun.shutter < 1.0 / 1000.0, "{sun:?}");
    // Une pièce le soir : ouverture d'abord, puis la sensibilité.
    let room = read(12.0, auto);
    assert!((room.ev - 6.58).abs() < 0.1, "{room:?}");
    assert!(room.aperture < 2.0 && room.iso > 100.0, "{room:?}");
    // Un film à 1/48 s et f/2,8 en plein soleil : filtre gris, comme sur un tournage.
    let film = read(
        4096.0,
        PhysicalCamera {
            aperture: Some(2.8),
            shutter: Some(1.0 / 48.0),
            ..auto
        },
    );
    assert!((film.gray_filter - 6.4).abs() < 0.1, "{film:?}");
    assert!((film.ev - 15.0).abs() < 0.05, "{film:?}");
}

#[test]
fn exposure_settles_without_pumping() {
    let Some((mut r, _)) = renderer() else { return };
    let post = raw(PhysicalCamera {
        metered: true,
        ..PhysicalCamera::default()
    });
    let mut seen = Vec::new();
    for i in 0..90 {
        // Une lumière qui scintille de ±8 %, puis double à la 30e image.
        let flicker = 1.0 + 0.08 * f64::from(i % 3 - 1);
        let l = if i < 30 { 1.0 } else { 2.0 } * flicker;
        let mut f = frame(view(50.0), &[], &post);
        f.clear_color = [l, l, l, 1.0];
        f.continuous = i > 0;
        f.dt = 1.0 / 20.0;
        r.draw_3d(&f).unwrap();
        let (gpu, renderer) = r.gpu_and_renderer_3d().unwrap();
        seen.push(renderer.camera_reading(gpu).unwrap().ev);
    }
    assert!(
        seen[1..30].iter().all(|e| (e - seen[1]).abs() < 1e-3),
        "{seen:?}"
    );
    let change = seen[89] - seen[29];
    assert!((change - 1.0).abs() < 0.2, "{change} EV");
    assert!(
        seen[30..].windows(2).all(|w| w[1] >= w[0] - 0.02),
        "{seen:?}"
    );
    assert!(
        seen[75..].iter().all(|e| (e - seen[89]).abs() < 1e-3),
        "{seen:?}"
    );
}
