//! Mémoire des ombres : les rayons vers le décor immobile sont repris de l'image d'avant. L'image
//! doit rester celle où tous les rayons sont lancés ; il faut une carte graphique à ray tracing.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, ImageData, MaterialOverride, ModelData, ModelId,
    ModelInstance, OffscreenRenderer, PointLight, PostSettings, Quality, ShadingModel,
};

const W: u32 = 240;
const H: u32 = 135;

fn save(name: &str, image: &ImageData) {
    if let Some(dir) = std::env::var_os("SE_SAVE_RENDERS") {
        let path = std::path::Path::new(&dir).join(format!("ombres_{name}.png"));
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

/// Seules les ombres changent d'une image à l'autre : ni reflets, ni occlusion, ni exposition.
fn post(memory: bool) -> PostSettings {
    let mut s = PostSettings::preset(Quality::High);
    s.exposure.auto = false;
    s.lueur.enabled = false;
    s.ray_tracing.reflections = false;
    s.ray_tracing.ao = false;
    s.ray_tracing.bounce_light = false;
    s.ray_tracing.shadow_memory = memory;
    s
}

fn lamp(position: Vec3) -> PointLight {
    PointLight {
        position,
        range: 9.0,
        intensity: 6.0,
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

/// Joue `images` images et rend la dernière ; `play(k)` donne caméra, soleil, objets et lampes.
fn play(
    stage: &mut Stage,
    memory: bool,
    images: std::ops::Range<u16>,
    scene: impl Fn(u16, &mut Vec<ModelInstance>) -> (Camera3d, Vec3, Vec<PointLight>),
) -> (ImageData, [f32; 3]) {
    let mut last = None;
    for k in images {
        let mut instances = stage.instances.clone();
        let (camera, sun, lamps) = scene(k, &mut instances);
        let frame = Frame3d {
            light: DirectionalLight {
                direction: sun.normalize(),
                ..DirectionalLight::default()
            },
            post: post(memory),
            point_lights: &lamps,
            continuous: true,
            ..Frame3d::new(camera, &instances)
        };
        last = Some(stage.renderer.render_3d(&frame).unwrap());
    }
    let gpu = stage.renderer.gpu().clone();
    let three = stage.renderer.renderer_3d().unwrap();
    assert_eq!(
        three.ray_tracing_stats().shadow_memory,
        memory
            && gpu
                .device
                .features()
                .contains(wgpu::Features::SHADER_EARLY_DEPTH_TEST)
    );
    (
        last.unwrap(),
        three.spared_shadow_rays(&gpu).unwrap_or_default(),
    )
}

const SUN: Vec3 = Vec3::new(-0.5, -0.8, 0.35);
const NIGHT: Vec3 = Vec3::new(0.0, -1.0, 0.0);

/// Part des pixels épargnés (soleil, lampes), écart dû à la mémoire, grain des rayons.
type Compared = ([f32; 3], (f32, f32), (f32, f32));

/// Compare la mémoire à tous les rayons sur la même suite d'images, et au grain d'une autre suite.
fn compare(
    name: &str,
    images: u16,
    scene: impl Fn(u16, &mut Vec<ModelInstance>) -> (Camera3d, Vec3, Vec<PointLight>) + Copy,
) -> Option<Compared> {
    let mut stages = [stage()?, stage()?, stage()?];
    let (kept, share) = play(&mut stages[0], true, 0..images, scene);
    let (full, _) = play(&mut stages[1], false, 0..images, scene);
    // Même dernière image, mais un autre tirage des rayons.
    let (other, _) = play(&mut stages[2], false, 3..images, scene);
    save(&format!("{name}_memoire"), &kept);
    save(&format!("{name}_rayons"), &full);
    let (gaps, grain) = (gap(&kept, &full, 6), gap(&other, &full, 6));
    println!("{name} : épargnés {share:?}, écart {gaps:?}, grain des rayons {grain:?}");
    Some((share, gaps, grain))
}

#[test]
fn still_scenery_keeps_its_image_with_few_rays() {
    let Some((share, gaps, grain)) = compare("immobile", 24, |_, _| (eye(0.0), SUN, Vec::new()))
    else {
        return;
    };
    assert!(share[0] > 0.6, "{share:?}");
    assert!(
        gaps.0 < grain.0 + 0.1 && gaps.1 < grain.1 + 0.002,
        "{gaps:?} {grain:?}"
    );
}

#[test]
fn a_travelling_camera_keeps_its_image() {
    let Some((share, gaps, grain)) = compare("camera", 24, |k, _| {
        (eye(f32::from(k) * 0.06), SUN, Vec::new())
    }) else {
        return;
    };
    assert!(share[0] > 0.5, "{share:?}");
    assert!(
        gaps.0 < grain.0 + 0.15 && gaps.1 < grain.1 + 0.004,
        "{gaps:?} {grain:?}"
    );
}

#[test]
fn what_moves_casts_its_shadow_at_once() {
    let Some(probe) = stage() else { return };
    let cube = probe.cube;
    let Some((share, gaps, grain)) = compare("mobile", 24, move |k, list| {
        let x = -3.0 + 0.2 * f32::from(k);
        list.push(block(cube, Vec3::new(x, 0.9, 1.5), Vec3::splat(0.9)));
        (eye(0.0), SUN, Vec::new())
    }) else {
        return;
    };
    assert!(share[0] > 0.5, "{share:?}");
    assert!(
        gaps.0 < grain.0 + 0.15 && gaps.1 < grain.1 + 0.004,
        "{gaps:?} {grain:?}"
    );
}

#[test]
fn lamps_keep_their_shadows_and_a_moved_one_changes_at_once() {
    let Some((share, gaps, grain)) = compare("lampes", 24, |_, _| {
        let lamps = vec![
            lamp(Vec3::new(-2.0, 2.2, 1.0)),
            lamp(Vec3::new(3.0, 1.8, 0.5)),
        ];
        (eye(0.0), NIGHT, lamps)
    }) else {
        return;
    };
    assert!(share[1] > 0.4, "{share:?}");
    assert!(
        gaps.0 < grain.0 + 0.15 && gaps.1 < grain.1 + 0.004,
        "{gaps:?} {grain:?}"
    );
    // La première lampe saute ailleurs à la dernière image.
    let Some((_, gaps, grain)) = compare("lampe_deplacee", 24, |k, _| {
        let x = if k < 22 { -2.0 } else { 0.5 };
        let lamps = vec![lamp(Vec3::new(x, 2.2, 1.0)), lamp(Vec3::new(3.0, 1.8, 0.5))];
        (eye(0.0), NIGHT, lamps)
    }) else {
        return;
    };
    assert!(
        gaps.0 < grain.0 + 0.15 && gaps.1 < grain.1 + 0.004,
        "{gaps:?} {grain:?}"
    );
}

/// Un muret retiré du décor emporte son ombre tout de suite.
#[test]
fn removed_scenery_takes_its_shadow_away() {
    let Some((share, gaps, grain)) = compare("retire", 24, |k, list| {
        if k >= 20 {
            list.remove(3);
        }
        (eye(0.0), SUN, Vec::new())
    }) else {
        return;
    };
    // Le reste de la cour garde ses réponses.
    assert!(share[0] > 0.4, "{share:?}");
    assert!(
        gaps.0 < grain.0 + 0.15 && gaps.1 < grain.1 + 0.004,
        "{gaps:?} {grain:?}"
    );
}

/// Une vitre teintée laisse passer une part du soleil : immobile ou en marche, sa couleur reste.
#[test]
fn glass_still_tints_the_light() {
    let Some(probe) = stage() else { return };
    let cube = probe.cube;
    let Some((share, gaps, grain)) = compare("vitre", 20, move |k, list| {
        let pane = |x: f32| {
            let mut pane = block(cube, Vec3::new(x, 1.2, 2.0), Vec3::new(1.5, 1.5, 0.05));
            pane.material = Some(MaterialOverride {
                base_color: [0.3, 0.8, 0.4, 0.5],
                shading: ShadingModel::Glass,
                ..MaterialOverride::default()
            });
            pane
        };
        list.push(pane(-3.0));
        list.push(pane(1.0 + 0.1 * f32::from(k)));
        list.push(block(
            cube,
            Vec3::new(3.5 - 0.1 * f32::from(k), 0.6, 3.0),
            Vec3::splat(0.8),
        ));
        (eye(0.0), SUN, Vec::new())
    }) else {
        return;
    };
    assert!(share[0] > 0.4, "{share:?}");
    assert!(
        gaps.0 < grain.0 + 0.15 && gaps.1 < grain.1 + 0.004,
        "{gaps:?} {grain:?}"
    );
}

/// Un pixel découpé n'écrit pas de profondeur : ce qui est derrière, dessiné ensuite, reste visible.
#[test]
fn cut_leaves_show_what_is_behind() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../demos/dernier-virage/assets/models/decors/sol_touffes_1.glb"
    );
    let tufts = ModelData::from_glb_file(path).unwrap();
    let image = |memory: bool| {
        let mut stage = stage()?;
        let tufts = stage.renderer.load_model(&tufts).unwrap();
        stage.instances.insert(
            0,
            ModelInstance::new(tufts, Mat4::from_scale(Vec3::splat(2.0))),
        );
        let scene = |_: u16, _: &mut Vec<ModelInstance>| (eye(0.0), SUN, Vec::new());
        Some(play(&mut stage, memory, 0..6, scene).0)
    };
    let (Some(kept), Some(full)) = (image(true), image(false)) else {
        return;
    };
    save("decoupe_memoire", &kept);
    save("decoupe_recalcul", &full);
    let (mean, far) = gap(&kept, &full, 12);
    assert!(mean < 1.0 && far < 0.005, "{mean} {far}");
}
