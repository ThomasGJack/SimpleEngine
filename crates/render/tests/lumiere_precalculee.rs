//! Lumière précalculée d'un décor fixe : la pièce à une fenêtre est calculée une fois, puis
//! comparée à l'image de référence, avec et sans ce calcul, en qualité basse et moyenne.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test -p se_render --test lumiere_precalculee -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use glam::{DVec3, Mat4, Quat, Vec3};
use se_render::{
    BakeSettings, BakedLight, Baker, Camera3d, CompareSettings, Frame3d, ImageData, LampShape,
    LightProbe, MeterSettings, ModelData, ModelId, ModelInstance, OffscreenRenderer,
    PathTraceSettings, PointLight, PostSettings, Quality, Sky, Solids, compare_images,
};

const W: u32 = 320;
const H: u32 = 200;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = PathBuf::from(dir).join(format!("{name}.png"));
        image::RgbaImage::from_raw(image.width(), image.height(), image.rgba().to_vec())
            .unwrap()
            .save(path)
            .unwrap();
    }
}

fn block(cube: ModelId, low: Vec3, high: Vec3, tint: [f32; 3]) -> ModelInstance {
    ModelInstance {
        tint: [tint[0], tint[1], tint[2], 1.0],
        ..ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(high - low, Quat::IDENTITY, (low + high) * 0.5),
        )
    }
}

/// Deux pièces de 3 m de haut séparées par une cloison de 10 cm ; une fenêtre à l'est, rien dans la
/// seconde ; une caisse, une étagère et un sol au-dehors.
fn scene(cube: ModelId) -> Vec<ModelInstance> {
    let wall = [0.85, 0.82, 0.78];
    let floor = [0.75, 0.55, 0.35];
    let v = |x, y, z| Vec3::new(x, y, z);
    let b = |low, high, tint| block(cube, low, high, tint);
    vec![
        b(v(-7.2, -0.2, -3.2), v(3.2, 0.0, 3.2), floor),
        b(v(-7.2, 3.0, -3.2), v(3.2, 3.2, 3.2), wall),
        // Cloison rouge, entre les deux pièces.
        b(v(-3.1, 0.0, -3.0), v(-3.0, 3.0, 3.0), [0.85, 0.2, 0.15]),
        b(v(-7.2, 0.0, -3.2), v(-7.0, 3.0, 3.2), wall),
        b(v(-7.2, 0.0, -3.2), v(3.2, 3.0, -3.0), wall),
        b(v(-7.2, 0.0, 3.0), v(3.2, 3.0, 3.2), wall),
        // Mur est autour de la fenêtre.
        b(v(3.0, 0.0, -3.2), v(3.2, 1.0, 3.2), wall),
        b(v(3.0, 2.2, -3.2), v(3.2, 3.0, 3.2), wall),
        b(v(3.0, 1.0, -3.2), v(3.2, 2.2, -1.0), wall),
        b(v(3.0, 1.0, 1.0), v(3.2, 2.2, 3.2), wall),
        // Caisse et étagère.
        b(v(-1.9, 0.0, -2.1), v(-1.0, 0.8, -1.2), [0.3, 0.45, 0.8]),
        b(v(-0.2, 1.3, -3.0), v(1.5, 1.34, -2.6), [0.9, 0.9, 0.9]),
        b(v(3.5, -0.2, -10.0), v(16.0, -0.1, 10.0), [0.3, 0.45, 0.2]),
    ]
}

fn camera() -> Camera3d {
    Camera3d {
        fov_y: 75f32.to_radians(),
        ..Camera3d::look_at(Vec3::new(2.4, 1.7, 2.4), Vec3::new(-3.0, 1.0, -3.0))
    }
}

fn view(instances: &[ModelInstance], quality: Quality, baked: bool) -> Frame3d<'_> {
    let sky = Sky {
        sun_direction: Vec3::new(-0.7, -0.65, 0.2).normalize(),
        cloud_cover: 0.0,
        fog_density: 0.0,
        ..Sky::default()
    };
    let mut post = PostSettings::preset(quality);
    post.exposure.auto = false;
    post.exposure.compensation = 2.5;
    post.vignette.enabled = false;
    post.baked_light = baked;
    Frame3d {
        light: sky.light(),
        post,
        sky: Some(sky),
        ..Frame3d::new(camera(), instances)
    }
}

fn bake(renderer: &mut OffscreenRenderer, frame: &Frame3d<'_>) -> BakedLight {
    let cube = ModelData::cube(1.0, [1.0; 4]);
    let mut solids = Solids::new(DVec3::ZERO);
    for i in frame.instances {
        solids.add(&cube, i.transform);
    }
    let settings = BakeSettings {
        // Assez pour juger l'image sur un processeur ; une carte graphique va plus loin.
        precision: 0.04,
        bounces: 6,
        air_points: 120,
        detail: 3,
        voxel: 0.5,
        tolerance: 0.12,
        ..BakeSettings::default()
    };
    let mut baker = Baker::new(solids, settings).unwrap();
    let start = std::time::Instant::now();
    let key = (renderer
        .bake_light(frame, &mut baker, &mut |p| {
            if std::env::var("SE_SHOT_DIR").is_ok() {
                println!("{:.1} s {p:?}", start.elapsed().as_secs_f32());
            }
            true
        })
        .unwrap())
    .unwrap();
    let light = baker.finish(key);
    println!(
        "calcul : {:.1} s, {} Ko, {:?}",
        start.elapsed().as_secs_f32(),
        light.bytes() / 1024,
        light.stats
    );
    light
}

#[test]
fn a_baked_room_is_closer_to_the_reference() {
    let mut renderer = OffscreenRenderer::new(W, H).expect("GPU (lavapipe en CI)");
    if !renderer.gpu().ray_tracing().ray_query {
        println!("pas de lancer de rayons : rien à calculer ici");
        return;
    }
    let cube = (renderer.load_model(&ModelData::cube(1.0, [1.0; 4]))).unwrap();
    let instances = scene(cube);
    let path = PathTraceSettings {
        samples: 192,
        bounces: 6,
    };
    let baked = bake(&mut renderer, &view(&instances, Quality::Low, false));
    let reference = renderer
        .render_reference(&view(&instances, Quality::Medium, false), path)
        .unwrap();
    save("reference", &reference.image);
    // Au pied des murs et dans la pièce sans fenêtre : ni fuite, ni trou.
    for (at, normal) in [
        (Vec3::new(1.0, 0.0, -2.99), Vec3::Y),
        (Vec3::new(1.0, 0.0, -2.5), Vec3::Y),
        (Vec3::new(1.0, 2.99, -3.0), Vec3::Z),
        (Vec3::new(1.0, 2.5, -3.0), Vec3::Z),
        (Vec3::new(2.95, 1.5, -3.0), Vec3::Z),
        (Vec3::new(-2.9, 0.0, 0.0), Vec3::Y),
        (Vec3::new(-3.5, 0.0, 0.0), Vec3::Y),
    ] {
        println!(
            "{at} {normal} : {:?}",
            baked.light_at(at.as_dvec3(), normal)
        );
    }
    let dark = baked.light_at(DVec3::new(-3.5, 0.0, 0.0), Vec3::Y).0;
    let lit = baked.light_at(DVec3::new(-2.9, 0.0, 0.0), Vec3::Y).0;
    assert!(
        dark.max_element() < 0.02 * lit.max_element(),
        "{dark} {lit}"
    );
    let mut gaps = Vec::new();
    for (name, quality) in [("bas", Quality::Low), ("moyen", Quality::Medium)] {
        for on in [false, true] {
            let mut frame = view(&instances, quality, on);
            frame.baked = Some(&baked);
            let image = renderer.render_3d(&frame).unwrap();
            let status = renderer.renderer_3d().unwrap().baked_status().clone();
            assert_eq!(status.active, on, "{status:?}");
            let lueur = renderer.renderer_3d().unwrap().lueur_stats().active;
            assert_eq!(lueur, !on && quality == Quality::Medium);
            let side = if on { "apres" } else { "avant" };
            save(&format!("{name}_{side}"), &image);
            let c = compare_images(&reference.image, &image, CompareSettings::default()).unwrap();
            println!(
                "{name} {side} : écart moyen {:.3}, visible {:.0} %, luminance x{:.2}",
                c.mean,
                c.visible * 100.0,
                c.luminance_ratio
            );
            gaps.push(c.mean);
        }
    }
    assert!(gaps[1] < gaps[0] * 0.6, "bas : {gaps:?}");
    assert!(gaps[3] < gaps[2], "moyen : {gaps:?}");

    // Le soir, la lumière du calcul ne vaut plus : retour à l'éclairage en direct.
    let mut evening = view(&instances, Quality::Medium, true);
    evening.baked = Some(&baked);
    evening.light.direction = Vec3::new(-0.9, -0.1, 0.2);
    renderer.render_3d(&evening).unwrap();
    let three = renderer.renderer_3d().unwrap();
    assert!(!three.baked_status().active && three.lueur_stats().active);

    // Des lampes sans carte d'ombre : le champ de distance de Lueur reste, sans sa lumière.
    let lamps: Vec<PointLight> = (0..12)
        .map(|i| PointLight {
            position: Vec3::new(-2.5 + i as f32 * 0.4, 2.0, 1.0),
            intensity: 0.01,
            ..PointLight::default()
        })
        .collect();
    let mut night = view(&instances, Quality::Medium, true);
    night.baked = Some(&baked);
    night.point_lights = &lamps;
    renderer.render_3d(&night).unwrap();
    let three = renderer.renderer_3d().unwrap();
    assert!(three.baked_status().active && three.lueur_stats().active);
}

/// Le jeu ajoute lui-même la lumière directe des lampes : celle d'un panneau, qui est aussi une
/// surface lumineuse du décor, ne doit pas être comptée une seconde fois.
#[test]
fn the_direct_light_of_a_panel_is_not_measured_twice() {
    let mut renderer = OffscreenRenderer::new(64, 64).expect("GPU (lavapipe en CI)");
    if !renderer.gpu().ray_tracing().ray_query {
        println!("pas de lancer de rayons : rien à mesurer ici");
        return;
    }
    let cube = (renderer.load_model(&ModelData::cube(1.0, [1.0; 4]))).unwrap();
    let instances = [
        block(
            cube,
            Vec3::new(-4.0, -0.2, -4.0),
            Vec3::new(4.0, 0.0, 4.0),
            [0.7; 3],
        ),
        block(
            cube,
            Vec3::new(-2.2, 0.0, -2.0),
            Vec3::new(-2.0, 3.0, 2.0),
            [0.7; 3],
        ),
    ];
    let lamps = [PointLight {
        position: Vec3::new(0.0, 2.5, 0.0),
        intensity: 20.0,
        range: 20.0,
        shape: LampShape::panel(1.2, 0.4)
            .oriented(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        ..PointLight::default()
    }];
    let mut frame = view(&instances, Quality::Low, false);
    frame.sky = None;
    frame.clear_color = [0.0, 0.0, 0.0, 1.0];
    frame.light.intensity = 0.0;
    frame.light.ambient = Vec3::ZERO;
    frame.point_lights = &lamps;
    let (position, normal) = (Vec3::new(-0.5, 0.0, 0.3), Vec3::Y);
    let probes = [
        LightProbe::Received { position, normal },
        LightProbe::Bounced { position, normal },
    ];
    let settings = MeterSettings {
        bounces: &[0, 4],
        precision: 0.005,
        max_samples: 1 << 16,
    };
    let rows = renderer.measure_light(&frame, &probes, &settings).unwrap();
    let [direct, none, all, bounced] =
        [rows[0][0], rows[0][1], rows[1][0], rows[1][1]].map(|l| l.value());
    println!("direct {direct}, rien {none}, tout {all}, rebonds {bounced}");
    assert!(direct > 0.1 && bounced > 0.0, "{direct} {bounced}");
    assert!(none < 1e-4 * direct, "{none} {direct}");
    assert!(
        (direct + bounced - all).abs() < 0.03 * all,
        "{direct} + {bounced} : {all}"
    );
}
