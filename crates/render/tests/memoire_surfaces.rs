//! Mémoire des surfaces : la lumière des surfaces immobiles est reprise de l'image d'avant. L'image
//! doit rester celle où elle est recalculée ; il faut une carte graphique à ray tracing.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, ImageData, MaterialOverride, ModelData, ModelId,
    ModelInstance, OffscreenRenderer, PointLight, PostSettings, Quality,
};

const W: u32 = 240;
const H: u32 = 135;

fn save(name: &str, image: &ImageData) {
    if let Some(dir) = std::env::var_os("SE_SAVE_RENDERS") {
        let path = std::path::Path::new(&dir).join(format!("surfaces_{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
}

struct Stage {
    renderer: OffscreenRenderer,
    instances: Vec<ModelInstance>,
    cube: ModelId,
}

/// Cour : sol, rangée de murets, poteau fin, et un mur troué par un écart entre deux blocs.
fn stage() -> Option<Stage> {
    let mut renderer = OffscreenRenderer::new(W, H).ok()?;
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return None;
    }
    let ground = renderer
        .load_model(&ModelData::plane(60.0, [0.7, 0.7, 0.7, 1.0]))
        .ok()?;
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [0.8, 0.75, 0.7, 1.0]))
        .ok()?;
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    for k in 0..6_u8 {
        let x = -5.0 + 2.0 * f32::from(k);
        instances.push(block(
            cube,
            Vec3::new(x, 0.6, -2.0),
            Vec3::new(0.8, 1.2, 0.5),
        ));
    }
    instances.push(block(
        cube,
        Vec3::new(1.5, 1.5, 1.0),
        Vec3::new(0.06, 3.0, 0.06),
    ));
    Some(Stage {
        renderer,
        instances,
        cube,
    })
}

fn block(model: ModelId, center: Vec3, size: Vec3) -> ModelInstance {
    ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.8, 0.75, 0.7, 1.0],
            roughness: 0.9,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(
            model,
            Mat4::from_translation(center) * Mat4::from_scale(size),
        )
    }
}

/// Ni reflets ni exposition : seule la lumière reçue change d'une image à l'autre.
fn post(memory: bool) -> PostSettings {
    let mut s = PostSettings::preset(Quality::High);
    s.exposure.auto = false;
    s.ray_tracing.reflections = false;
    s.ray_tracing.ao = false;
    s.ray_tracing.bounce_light = false;
    s.ray_tracing.surface_memory = memory;
    s
}

fn lamp(position: Vec3) -> PointLight {
    PointLight {
        position,
        range: 9.0,
        intensity: 8.0,
        ..PointLight::default()
    }
}

fn eye(x: f32) -> Camera3d {
    Camera3d::look_at(Vec3::new(x, 3.0, 7.0), Vec3::new(0.6 * x, 0.3, -1.5))
}

/// Écart moyen, et part des pixels qui s'écartent de plus de `limit` niveaux.
fn gap(a: &ImageData, b: &ImageData, limit: u8) -> (f32, f32) {
    let (mut sum, mut far) = (0.0, 0_u32);
    for (x, y) in a.rgba().chunks(4).zip(b.rgba().chunks(4)) {
        let d = (0..3).map(|k| x[k].abs_diff(y[k])).max().unwrap();
        sum += f32::from(d);
        far += u32::from(d > limit);
    }
    let n = (W * H) as f32;
    (sum / n, far as f32 / n)
}

type Scene = (Camera3d, Vec3, Vec<PointLight>);

/// Joue `images` images et rend la dernière, avec la part des surfaces reprises.
fn play(
    stage: &mut Stage,
    memory: bool,
    images: std::ops::Range<u16>,
    scene: impl Fn(u16, &mut Vec<ModelInstance>) -> Scene,
) -> (ImageData, f32) {
    let mut last = None;
    for k in images {
        let mut instances = stage.instances.clone();
        let (camera, sun, lamps) = scene(k, &mut instances);
        let frame = Frame3d {
            light: DirectionalLight {
                direction: sun.normalize(),
                // Presque la nuit : la cour n'est éclairée que par ses lampes.
                intensity: 0.02,
                ambient: Vec3::splat(0.01),
                ..DirectionalLight::default()
            },
            post: post(memory),
            point_lights: &lamps,
            // Sans ciel clair, qui noierait les ombres des lampes.
            clear_color: [0.001, 0.0015, 0.003, 1.0],
            continuous: true,
            ..Frame3d::new(camera, &instances)
        };
        last = Some(stage.renderer.render_3d(&frame).unwrap());
    }
    let gpu = stage.renderer.gpu().clone();
    let three = stage.renderer.renderer_3d().unwrap();
    (last.unwrap(), three.kept_surfaces(&gpu).unwrap_or_default())
}

const NIGHT: Vec3 = Vec3::new(0.0, -1.0, 0.0);

/// Écart moyen, et part des pixels nettement différents.
type Gap = (f32, f32);

/// Compare la lumière reprise à la lumière recalculée sur la même suite d'images ; `None` sans
/// carte graphique à rayons. Rend la part reprise, l'écart, et le grain entre deux tirages.
fn compare(
    name: &str,
    images: u16,
    scene: impl Fn(u16, &mut Vec<ModelInstance>) -> Scene + Copy,
) -> Option<(f32, Gap, Gap)> {
    let mut stages = [stage()?, stage()?, stage()?];
    let (kept, share) = play(&mut stages[0], true, 0..images, scene);
    let (full, _) = play(&mut stages[1], false, 0..images, scene);
    let (other, _) = play(&mut stages[2], false, 3..images, scene);
    save(&format!("{name}_memoire"), &kept);
    save(&format!("{name}_recalcul"), &full);
    let (gaps, grain) = (gap(&kept, &full, 6), gap(&other, &full, 6));
    let bright = kept.rgba().chunks(4).filter(|p| p[0] > 250).count();
    assert!(bright < (W * H / 10) as usize, "image brûlée : {bright}");
    println!("{name} : reprises {share:.3}, écart {gaps:?}, grain {grain:?}");
    Some((share, gaps, grain))
}

fn lamps() -> Vec<PointLight> {
    vec![
        lamp(Vec3::new(-2.0, 2.2, 1.0)),
        lamp(Vec3::new(3.0, 1.8, 0.5)),
        lamp(Vec3::new(0.5, 2.5, -2.0)),
    ]
}

#[test]
fn still_surfaces_keep_their_light() {
    let Some((share, gaps, grain)) = compare("immobile", 32, |_, _| (eye(0.0), NIGHT, lamps()))
    else {
        return;
    };
    assert!(share > 0.8, "{share}");
    assert!(
        gaps.0 < grain.0 + 0.6 && gaps.1 < grain.1 + 0.005,
        "{gaps:?} {grain:?}"
    );
}

#[test]
fn a_travelling_camera_keeps_its_image() {
    let Some((share, gaps, grain)) = compare("camera", 32, |k, _| {
        (eye(f32::from(k) * 0.06), NIGHT, lamps())
    }) else {
        return;
    };
    assert!(share > 0.4, "{share}");
    assert!(
        gaps.0 < grain.0 + 0.6 && gaps.1 < grain.1 + 0.005,
        "{gaps:?} {grain:?}"
    );
}

#[test]
fn what_moves_casts_its_shadow_at_once() {
    let Some(probe) = stage() else { return };
    let cube = probe.cube;
    let Some((_, gaps, grain)) = compare("mobile", 32, move |k, list| {
        let x = -3.0 + 0.15 * f32::from(k);
        list.push(block(cube, Vec3::new(x, 0.9, 1.5), Vec3::splat(0.9)));
        (eye(0.0), NIGHT, lamps())
    }) else {
        return;
    };
    assert!(
        gaps.0 < grain.0 + 0.6 && gaps.1 < grain.1 + 0.005,
        "{gaps:?} {grain:?}"
    );
}

#[test]
fn a_lamp_switched_off_goes_dark_at_once() {
    let Some((_, gaps, grain)) = compare("eteinte", 32, |k, _| {
        let mut lamps = lamps();
        lamps.truncate(if k < 29 { 3 } else { 2 });
        (eye(0.0), NIGHT, lamps)
    }) else {
        return;
    };
    assert!(
        gaps.0 < grain.0 + 0.6 && gaps.1 < grain.1 + 0.005,
        "{gaps:?} {grain:?}"
    );
}

/// Au-delà de seize, les lampes passent par Myriade : leur lumière est gardée aussi.
#[test]
fn a_street_of_lamps_keeps_its_image() {
    let Some((share, gaps, grain)) = compare("rue", 32, |k, _| {
        let lamps = (0..40_u8).map(|i| PointLight {
            range: 6.0,
            intensity: 3.0,
            ..lamp(Vec3::new(
                -14.0 + 4.0 * f32::from(i % 8),
                2.2,
                4.0 - 4.0 * f32::from(i / 8),
            ))
        });
        (eye(f32::from(k) * 0.06), NIGHT, lamps.collect())
    }) else {
        return;
    };
    assert!(share > 0.5, "{share}");
    assert!(
        gaps.0 < grain.0 + 0.6 && gaps.1 < grain.1 + 0.005,
        "{gaps:?} {grain:?}"
    );
}
