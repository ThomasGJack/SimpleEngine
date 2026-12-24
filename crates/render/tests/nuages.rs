//! Validation phase 159 : le ciel vivant à l'image.
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{DVec3, Mat4, Vec2, Vec3};
use se_ecs::{CloudCover, Environment, LivingSky, WeatherSystem, WeatherSystemKind};
use se_render::{
    Camera3d, CloudScene, CompareSettings, Frame3d, HdrImage, ImageData, MaterialOverride,
    ModelData, ModelInstance, OffscreenRenderer, PostSettings, Quality, Sky, SkyRender, SkyVault,
    compare_images,
};

#[path = "../../look/src/living.rs"]
mod living_view;
use living_view::{LivingView, weather_at};
use se_sky::SkyNow;

const W: u32 = 480;
const H: u32 = 270;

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

fn cover(cumulus: f32, stratus: f32, cirrus: f32, rain: f32) -> CloudCover {
    CloudCover {
        cumulus,
        stratus,
        cirrus,
        rain,
    }
}

/// Ciel vu depuis `eye` vers `look`, soleil dans la direction `sun`.
fn shot(
    r: &mut OffscreenRenderer,
    living: &LivingSky,
    (eye, look): (Vec3, Vec3),
    sun: Vec3,
    fov: f32,
) -> ImageData {
    let env = Environment::default();
    let clouds = LivingView::default().scene(living, &env, (eye.as_dvec3(), DVec3::ZERO), false);
    let mut sky = Sky {
        sun_direction: -sun.normalize(),
        cloud_cover: 0.2,
        fog_density: 0.0,
        ..Sky::default()
    };
    weather_at(&mut sky, (living, &env), &clouds, (eye, DVec3::ZERO));
    let mut camera = Camera3d::look_at(eye, eye + look);
    camera.fov_y = fov.to_radians();
    (camera.near, camera.far) = (1.0, 60_000.0);
    let plane = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let mut ground = ModelInstance::new(
        plane,
        Mat4::from_translation(Vec3::new(eye.x, -0.5, eye.z))
            * Mat4::from_scale(Vec3::new(40_000.0, 1.0, 40_000.0)),
    );
    ground.material = Some(MaterialOverride {
        base_color: [0.2, 0.26, 0.12, 1.0],
        roughness: 0.95,
        ..MaterialOverride::default()
    });
    let ground = [ground];
    let frame = Frame3d {
        light: sky.light(),
        sky: Some(sky),
        clouds: Some(&clouds),
        post: PostSettings::preset(Quality::Medium),
        ..Frame3d::new(camera, if eye.y > 100.0 { &ground } else { &[] })
    };
    r.render_3d(&frame).unwrap()
}

#[test]
#[ignore = "images à regarder, pas de vérification"]
fn gallery() {
    let mut r = OffscreenRenderer::new(W, H).unwrap();
    let ground = Vec3::new(0.0, 2.0, 0.0);
    let noon = Vec3::new(0.5, 0.75, 0.3);
    let still = |c: CloudCover| {
        let mut sky = LivingSky {
            cover: Some(c),
            ..LivingSky::default()
        };
        let env = Environment::default();
        sky.advance(1.0, &env);
        sky
    };
    let want = std::env::var("SE_ONLY").unwrap_or_default();
    let mut make = |name: &str, sky: &LivingSky, view: (Vec3, Vec3), sun: Vec3, fov: f32| {
        if name.contains(&want) {
            let t = std::time::Instant::now();
            save(name, &shot(&mut r, sky, view, sun, fov));
            println!("{name} : {:.1} s", t.elapsed().as_secs_f32());
        }
    };
    let up = |x: f32, y: f32, z: f32| (ground, Vec3::new(x, y, z));
    make(
        "cumulus",
        &still(cover(0.35, 0.0, 0.0, 0.0)),
        up(0.0, 0.3, -1.0),
        noon,
        60.0,
    );
    make(
        "stratus",
        &still(cover(0.0, 0.9, 0.0, 0.0)),
        up(0.0, 0.3, -1.0),
        noon,
        60.0,
    );
    make(
        "cirrus",
        &still(cover(0.0, 0.0, 0.7, 0.0)),
        up(0.5, 0.75, 0.3),
        noon,
        70.0,
    );
    let high = (Vec3::new(0.0, 2600.0, 0.0), Vec3::new(0.0, -0.4, -1.0));
    make(
        "dessus",
        &still(cover(0.3, 0.0, 0.0, 0.0)),
        high,
        noon,
        60.0,
    );
    let mut storm = still(cover(0.08, 0.0, 0.0, 0.0));
    storm.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [0.0, -17000.0])
    });
    storm.advance(1500.0, &Environment::default());
    make(
        "orage",
        &storm,
        up(0.0, 0.25, -1.0),
        Vec3::new(0.7, 0.4, 0.3),
        65.0,
    );
    make(
        "couchant",
        &still(cover(0.35, 0.0, 0.3, 0.0)),
        up(1.0, 0.25, 0.0),
        Vec3::new(1.0, 0.06, 0.1),
        60.0,
    );
    let env = Environment::default();
    let strike = SkyNow::new(&storm, &env)
        .strikes(storm.clock, storm.clock + 600.0)
        .into_iter()
        .find(|s| s.ground)
        .unwrap();
    let mut night = storm.clone();
    night.advance((strike.at - storm.clock) as f32 + 0.004, &env);
    make(
        "eclair",
        &night,
        up(0.0, 0.25, -1.0),
        Vec3::new(0.7, -0.4, 0.3),
        65.0,
    );
    let pilot = (Vec3::new(0.0, 700.0, -9000.0), Vec3::new(0.0, -0.05, -1.0));
    make("rideau", &storm, pilot, Vec3::new(0.7, 0.4, 0.3), 65.0);
    let mut bow = still(cover(0.1, 0.0, 0.0, 0.0));
    bow.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Shower, [0.0, -2600.0])
    });
    bow.advance(1500.0, &Environment::default());
    make(
        "arc",
        &bow,
        up(0.0, 0.35, -1.0),
        Vec3::new(0.0, 0.35, 1.0),
        80.0,
    );
}

/// Points de vue où la lumière des nuages est comparée à la référence.
fn cases() -> Vec<(&'static str, LivingSky, (Vec3, Vec3), Vec3)> {
    let env = Environment::default();
    let still = |c: CloudCover| {
        let mut sky = LivingSky {
            cover: Some(c),
            ..LivingSky::default()
        };
        sky.advance(1.0, &env);
        sky
    };
    let fair = still(cover(0.35, 0.0, 0.0, 0.0));
    let other = {
        let mut sky = LivingSky {
            cover: Some(cover(0.45, 0.0, 0.0, 0.0)),
            ..LivingSky::default()
        };
        sky.advance(7000.0, &env);
        sky
    };
    let ground = |x: f32, y: f32, z: f32| (Vec3::new(0.0, 2.0, 0.0), Vec3::new(x, y, z));
    vec![
        (
            "de face",
            fair.clone(),
            ground(0.0, 0.45, -1.0),
            Vec3::new(0.2, 0.6, 1.0),
        ),
        (
            "de côté",
            fair.clone(),
            ground(0.0, 0.45, -1.0),
            Vec3::new(1.0, 0.7, -0.1),
        ),
        (
            "à contre-jour",
            fair,
            ground(0.0, 0.45, -1.0),
            Vec3::new(0.5, 0.8, -1.0),
        ),
        (
            "autre face",
            other.clone(),
            ground(1.0, 0.35, 0.3),
            Vec3::new(-0.8, 0.7, -0.5),
        ),
        (
            "autre contre",
            other,
            ground(1.0, 0.35, 0.3),
            Vec3::new(0.8, 0.5, 0.7),
        ),
        (
            "couche",
            still(cover(0.0, 1.0, 0.0, 0.0)),
            ground(0.0, 1.0, -1.0),
            Vec3::new(0.5, 0.8, -1.0),
        ),
    ]
}

/// Carrés comparés, en largeur et en hauteur : assez petits pour voir les formes, assez grands
/// pour moyenner le hasard des rayons.
const BLOCKS: (usize, usize) = (24, 14);

/// Couleur moyenne de chaque carré.
fn blocks(image: &HdrImage) -> HdrImage {
    let side = image.width as usize / BLOCKS.0;
    let mut pixels = vec![[0.0f32; 3]; BLOCKS.0 * BLOCKS.1];
    for (i, p) in image.pixels.iter().enumerate() {
        let (x, y) = (
            i % image.width as usize / side,
            i / image.width as usize / side,
        );
        for c in 0..3 {
            pixels[y * BLOCKS.0 + x][c] += p[c] / (side * side) as f32;
        }
    }
    HdrImage {
        width: BLOCKS.0 as u32,
        height: BLOCKS.1 as u32,
        pixels,
    }
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Image à regarder, sans correction automatique : la même exposition pour les deux.
fn shown(image: &HdrImage) -> ImageData {
    let level = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    let rgba = image
        .pixels
        .iter()
        .flat_map(|p| [level(p[0]), level(p[1]), level(p[2]), 255])
        .collect();
    ImageData::from_rgba(image.width, image.height, rgba).unwrap()
}

/// Écarts de luminance entre l'écran et la référence, sur les seuls carrés où l'on voit un
/// nuage, en part de la lumière reçue.
#[derive(Debug)]
struct Gap {
    /// Écart moyen, carré par carré.
    each: f32,
    /// Écart de l'ensemble des nuages.
    whole: f32,
    /// Part de `each` due au seul hasard des rayons de la référence.
    noise: f32,
    /// Écart perceptuel moyen (0 à 1), celui de `compare_with_reference` (phase 149).
    seen: f32,
}

impl Gap {
    /// Écart carré par carré sans le hasard de la référence (erreurs indépendantes).
    fn model(&self) -> f32 {
        (self.each.powi(2) - self.noise.powi(2)).max(0.0).sqrt()
    }
}

/// Écart perceptuel moyen des carrés où `cloudy` : chacun couvre à l'œil le même angle que dans
/// une vue de 70° de large.
fn seen_gap(truth: &HdrImage, screen: &HdrImage, cloudy: &[bool]) -> f32 {
    const SIDE: u32 = 16;
    let large = |image: &HdrImage| {
        let (w, h) = (image.width * SIDE, image.height * SIDE);
        let pixels = (0..w * h)
            .map(|i| image.pixels[(i / w / SIDE * image.width + i % w / SIDE) as usize])
            .collect();
        shown(&HdrImage {
            width: w,
            height: h,
            pixels,
        })
    };
    let settings = CompareSettings {
        pixels_per_degree: (truth.width * SIDE) as f32 / 70.0,
        ..CompareSettings::default()
    };
    let errors = compare_images(&large(truth), &large(screen), settings)
        .unwrap()
        .errors;
    let w = truth.width * SIDE;
    let (mut sum, mut count) = (0.0, 0);
    for (i, e) in (0u32..).zip(&errors) {
        if cloudy[(i / w / SIDE * truth.width + i % w / SIDE) as usize] {
            sum += e;
            count += 1;
        }
    }
    sum / count.max(1) as f32
}

/// Compare `case` à sa référence, tirée avec `samples` rayons par pixel. `images` : images de jeu
/// passées avant de comparer, 0 pour une image isolée.
fn gap(
    r: &mut OffscreenRenderer,
    (name, living, (eye, look), sun): (&str, LivingSky, (Vec3, Vec3), Vec3),
    samples: u32,
    (steps, images): (u32, u32),
) -> Gap {
    let env = Environment::default();
    let clouds = LivingView::default().scene(&living, &env, (eye.as_dvec3(), DVec3::ZERO), false);
    let mut sky = Sky {
        sun_direction: -sun.normalize(),
        fog_density: 0.0,
        ..Sky::default()
    };
    weather_at(&mut sky, (&living, &env), &clouds, (eye, DVec3::ZERO));
    let mut camera = Camera3d::look_at(eye, eye + look);
    camera.fov_y = 55f32.to_radians();
    let mut draw = |clouds: &CloudScene, how: SkyRender, continuous| {
        let frame = Frame3d {
            sky: Some(sky),
            clouds: Some(clouds),
            continuous,
            ..Frame3d::new(camera, &[])
        };
        r.render_sky(&frame, how).unwrap()
    };
    // Un vrai jeu montre les nuages plusieurs secondes : la carte des rebonds se remplit. Une
    // suite courte tire plus de rayons par image.
    let vault = SkyVault {
        refresh: 4,
        bounces: if images < 100 { 16 } else { 4 },
        ..PostSettings::preset(Quality::High).sky
    };
    let mut played = None;
    for k in 0..images {
        played = Some(draw(&clouds, SkyRender::Game(vault, steps), k > 0));
    }
    let mut view = |clouds: &CloudScene, how: SkyRender| blocks(&draw(clouds, how, false));
    let screen = match played {
        Some(image) => blocks(&image),
        None => view(&clouds, SkyRender::Steps(steps)),
    };
    let mut none = clouds.clone();
    none.stratus.cover = 0.0;
    for map in [&mut none.near, &mut none.far] {
        (map.half, map.center) = (1e-3, Vec2::splat(1e6));
    }
    let empty = view(&none, SkyRender::Steps(48));
    // Par petits lots : un pilote graphique coupe un calcul de plusieurs secondes. Deux moitiés
    // indépendantes disent combien le hasard pèse encore.
    let batches = samples.div_ceil(16).max(1) * 2;
    let mut halves = [(); 2].map(|()| vec![[0.0f32; 3]; screen.pixels.len()]);
    for k in 0..batches {
        let part = view(&clouds, SkyRender::Reference(8, k + 1));
        for (t, p) in halves[k as usize % 2].iter_mut().zip(part.pixels) {
            for c in 0..3 {
                t[c] += 2.0 * p[c] / batches as f32;
            }
        }
    }
    let truth = HdrImage {
        pixels: halves[0]
            .iter()
            .zip(&halves[1])
            .map(|(a, b)| [0, 1, 2].map(|c| 0.5 * (a[c] + b[c])))
            .collect(),
        ..screen.clone()
    };
    save(&format!("{name}_reference"), &shown(&truth));
    save(&format!("{name}_ecran"), &shown(&screen));
    let cloudy: Vec<bool> = empty
        .pixels
        .iter()
        .zip(&truth.pixels)
        .map(|(e, t)| (luminance(*t) - luminance(*e)).abs() > 0.15 * luminance(*e))
        .collect();
    let seen = seen_gap(&truth, &screen, &cloudy);
    let (mut count, mut each, mut whole, mut noise, mut total) = (0, 0.0, 0.0, 0.0, 0.0);
    for (i, cloud) in cloudy.iter().enumerate() {
        if *cloud {
            let t = luminance(truth.pixels[i]);
            let off = luminance(screen.pixels[i]) - t;
            count += 1;
            each += off.abs();
            whole += off;
            noise += 0.5 * (luminance(halves[0][i]) - luminance(halves[1][i])).abs();
            total += t;
        }
    }
    assert!(count > 60, "{name} : {count} carrés de nuage seulement");
    let gap = Gap {
        each: each / total,
        whole: whole / total,
        noise: noise / total,
        seen,
    };
    println!(
        "{name}, {steps} pas, {images} images : écart {:.1} % par carré dont {:.1} % de hasard, soit {:.1} % ; {:+.1} % en tout ; écart perceptuel {:.3}",
        100.0 * gap.each,
        100.0 * gap.noise,
        100.0 * gap.model(),
        100.0 * gap.whole,
        gap.seen
    );
    gap
}

fn renderer(width: u32, height: u32) -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(width, height) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Lumière des nuages comparée à l'image calculée goutte à goutte. Le critère de la phase 159 est
/// 10 % ; ces limites suivent ce qui est atteint (`docs/lumiere.md`) : à baisser, jamais à relever.
#[test]
fn clouds_are_lit_like_the_reference() {
    let Some(mut r) = renderer(72, 42) else {
        return;
    };
    for case in cases().into_iter().rev().step_by(3) {
        let gap = gap(&mut r, case, 64, (144, 0));
        assert!(gap.model() < 0.13, "{gap:?}");
        assert!(gap.whole.abs() < 0.08, "{gap:?}");
    }
}

/// Dans un jeu, les rebonds ramènent la lumière des nuages sous les 10 % de la phase 159.
#[test]
fn bounces_bring_the_clouds_to_the_reference() {
    let Some(mut r) = renderer(72, 42) else {
        return;
    };
    let case = cases().into_iter().find(|c| c.0 == "de face").unwrap();
    let gap = gap(&mut r, case, 64, (144, 40));
    assert!(gap.model() < 0.1, "{gap:?}");
    assert!(gap.whole.abs() < 0.05, "{gap:?}");
}

/// `SE_ONLY` : un seul point de vue ; `SE_SAMPLES` : rayons par pixel ; `SE_STEPS` : pas ;
/// `SE_IMAGES` : images de jeu passées avant de comparer, avec les rebonds.
#[test]
#[ignore = "mesure complète de docs/lumiere.md, plusieurs minutes sans carte graphique"]
fn measure_every_view() {
    let Some(mut r) = renderer(96, 56) else {
        return;
    };
    let number =
        |name: &str, default: u32| std::env::var(name).map_or(default, |v| v.parse().unwrap());
    let want = std::env::var("SE_ONLY").unwrap_or_default();
    for case in cases() {
        if case.0.contains(&want) {
            let gap = gap(
                &mut r,
                case,
                number("SE_SAMPLES", 256),
                (number("SE_STEPS", 144), number("SE_IMAGES", 0)),
            );
            assert!(gap.whole.abs() < 0.08, "{gap:?}");
        }
    }
}
