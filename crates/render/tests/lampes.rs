//! Phase 121 — Projecteurs, panneaux, tubes et profils mesurés, comparés à l'image de référence
//! et à des résultats calculables à la main.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test --release -p se_render --test lampes`.

#![allow(clippy::unwrap_used)]

use std::f32::consts::PI;
use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    AntiAliasing, CANDELA_PER_UNIT, Camera3d, DirectionalLight, Frame3d, ImageData, LampShape,
    LightProfile, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer, PathTraceSettings,
    PointLight, PostSettings, Quality, RenderError, Tonemap,
};

const SIZE: u32 = 128;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join(format!("lampes_{name}.png")),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

/// Lumière directe seule, sans traitement de l'image.
fn raw(quality: Quality) -> PostSettings {
    let mut s = PostSettings::preset(quality);
    s.tonemap = Tonemap::None;
    s.exposure.auto = false;
    s.exposure.compensation = 0.0;
    s.bloom.enabled = false;
    s.anti_aliasing = AntiAliasing::None;
    s.vignette.enabled = false;
    s.ssao.enabled = false;
    s.ssr.enabled = false;
    s.contact_shadows.enabled = false;
    s.lueur.enabled = false;
    s.gi.enabled = false;
    s.reflections.enabled = false;
    s.ray_tracing.ao = false;
    s.ray_tracing.reflections = false;
    s
}

fn frame<'a>(
    instances: &'a [ModelInstance],
    lights: &'a [PointLight],
    camera: Camera3d,
    quality: Quality,
) -> Frame3d<'a> {
    Frame3d {
        light: DirectionalLight {
            intensity: 0.0,
            ambient: Vec3::ZERO,
            ..DirectionalLight::default()
        },
        clear_color: [0.0, 0.0, 0.0, 1.0],
        post: raw(quality),
        point_lights: lights,
        ..Frame3d::new(camera, instances)
    }
}

fn linear(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Écart moyen au vert de la référence, rapporté à sa lumière moyenne, et rapport des moyennes.
fn gap(a: &ImageData, b: &ImageData) -> (f32, f32) {
    let (mut diff, mut sum_a, mut sum_b) = (0.0f32, 0.0f32, 0.0f32);
    for (p, q) in a.rgba().chunks(4).zip(b.rgba().chunks(4)) {
        let (p, q) = (linear(p[1]), linear(q[1]));
        diff += (p - q).abs();
        sum_a += p;
        sum_b += q;
    }
    (diff / sum_b, sum_a / sum_b)
}

/// Rend `lights` au-dessus d'un sol de rugosité donnée, en « bas » et en « haut », et compare
/// chaque image à la référence.
fn check(name: &str, lights: &[PointLight], (metallic, roughness): (f32, f32), limit: f32) {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let plane = renderer
        .load_model(&ModelData::plane(20.0, [1.0; 4]))
        .unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let material = Some(MaterialOverride {
        base_color: [0.6, 0.6, 0.6, 1.0],
        metallic,
        roughness,
        ..MaterialOverride::default()
    });
    let instances = [
        ModelInstance {
            material,
            ..ModelInstance::new(plane, Mat4::IDENTITY)
        },
        ModelInstance {
            material,
            ..ModelInstance::new(cube, Mat4::from_translation(Vec3::new(-1.1, 0.5, 0.6)))
        },
    ];
    // Un métal renvoie la lumière d'un objet à l'autre : seul, le sol n'a que la lampe.
    let instances = &instances[..if metallic > 0.5 { 1 } else { 2 }];
    let camera = Camera3d::look_at(Vec3::new(0.0, 4.0, 5.0), Vec3::new(0.0, 0.3, 0.0));
    let f = frame(instances, lights, camera, Quality::High);
    let reference = match renderer.render_reference(
        &f,
        PathTraceSettings {
            samples: 256,
            bounces: 1,
        },
    ) {
        Ok(r) => r,
        Err(RenderError::RayTracingUnavailable(_)) => return,
        Err(other) => panic!("{other}"),
    };
    save(&format!("{name}_reference"), &reference.image);
    for quality in [Quality::Low, Quality::High] {
        let f = frame(instances, lights, camera, quality);
        let image = renderer.render_3d(&f).unwrap();
        save(&format!("{name}_{quality:?}"), &image);
        let (gap, ratio) = gap(&image, &reference.image);
        println!("{name} {quality:?} : écart {gap:.3}, lumière ×{ratio:.3}");
        // Sans rayons, le bord des ombres vient d'une carte : il est moins juste.
        let limit = if quality == Quality::Low {
            limit + 0.08
        } else {
            limit
        };
        assert!(gap < limit, "{name} {quality:?} : {gap:.3} > {limit}");
    }
}

fn above(shape: LampShape, intensity: f32) -> PointLight {
    // Vers le bas, un peu incliné.
    let turn = Quat::from_rotation_y(0.5) * Quat::from_rotation_x(-1.3);
    PointLight {
        position: Vec3::new(0.3, 2.0, 0.2),
        color: Vec3::ONE,
        intensity,
        range: 60.0,
        shadows: true,
        shape: shape.oriented(turn),
        modelled: false,
    }
}

#[test]
fn spot_matches_the_reference() {
    check(
        "projecteur",
        &[above(LampShape::spot(30.0, 60.0), 6.0)],
        (0.0, 0.8),
        0.05,
    );
}

#[test]
fn panel_matches_the_reference() {
    let lamp = [above(LampShape::panel(1.6, 0.8), 6.0)];
    check("panneau", &lamp, (0.0, 0.9), 0.05);
    check("panneau_metal", &lamp, (1.0, 0.5), 0.2);
}

/// Loin, un panneau compte comme un point : sa lumière et son reflet restent ceux de la référence.
#[test]
fn far_panel_matches_the_reference() {
    let lamp = [above(LampShape::panel(0.2, 0.1), 6.0)];
    check("panneau_loin", &lamp, (0.0, 0.9), 0.05);
    check("panneau_loin_metal", &lamp, (1.0, 0.5), 0.2);
}

#[test]
fn tube_matches_the_reference() {
    let lamp = [above(LampShape::tube(1.8, 0.02), 3.0)];
    check("tube", &lamp, (0.0, 0.9), 0.06);
    check("tube_metal", &lamp, (1.0, 0.5), 0.2);
}

/// Un luminaire mesuré qui éclaire surtout sur les côtés, plus dans un sens que dans l'autre.
const STREET_LAMP: &str = "IESNA:LM-63-2002\nTILT=NONE\n1 1000 1 7 3 1 2 0 0 0\n1 1 100\n\
    0 15 30 45 60 75 90\n0 45 90\n\
    100 110 160 260 300 60 0\n100 105 130 170 160 30 0\n100 100 95 80 50 10 0\n";

#[test]
fn measured_profile_matches_the_reference() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let profile = LightProfile::parse(STREET_LAMP).unwrap();
    assert!((profile.candela - 300.0).abs() < 0.5);
    let plane = renderer
        .load_model(&ModelData::plane(20.0, [1.0; 4]))
        .unwrap();
    let (gpu, scene) = renderer.gpu_and_renderer_3d().unwrap();
    let id = scene.add_light_profile(gpu, profile).unwrap();
    let instances = [ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.6, 0.6, 0.6, 1.0],
            roughness: 1.0,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    }];
    let lights = [above(LampShape::profiled(id), 6.0)];
    let camera = Camera3d::look_at(Vec3::new(0.0, 4.0, 5.0), Vec3::new(0.0, 0.3, 0.0));
    let f = frame(&instances, &lights, camera, Quality::High);
    let image = renderer.render_3d(&f).unwrap();
    save("profil_High", &image);
    let settings = PathTraceSettings {
        samples: 64,
        bounces: 1,
    };
    if let Ok(r) = renderer.render_reference(&f, settings) {
        save("profil_reference", &r.image);
        let (gap, ratio) = gap(&image, &r.image);
        println!("profil : écart {gap:.3}, lumière ×{ratio:.3}");
        assert!(gap < 0.03, "{gap}");
    }
}

/// 1 000 lumens d'un panneau posé au plafond : au sol, l'éclairement en lux attendu.
#[test]
fn lumens_give_the_expected_lux() {
    let mut renderer = OffscreenRenderer::new(64, 64).unwrap();
    let plane = renderer
        .load_model(&ModelData::plane(20.0, [1.0; 4]))
        .unwrap();
    let instances = [ModelInstance {
        material: Some(MaterialOverride {
            base_color: [1.0; 4],
            roughness: 1.0,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    }];
    let shape = LampShape::panel(0.3, 0.3);
    // 3 m plus haut, un petit panneau de Φ lumens donne Φ/π/d² lux.
    let lights = [PointLight {
        position: Vec3::new(0.0, 3.0, 0.0),
        color: Vec3::ONE,
        intensity: shape.intensity_from_lumens(1_000.0, None),
        range: 100.0,
        shape: shape.oriented(Quat::from_rotation_x(-PI / 2.0)),
        ..PointLight::default()
    }];
    let camera = Camera3d {
        fov_y: 0.03,
        ..Camera3d::look_at(Vec3::new(1.0, 3.0, 0.0), Vec3::ZERO)
    };
    let f = frame(&instances, &lights, camera, Quality::Low);
    let image = renderer.render_3d(&f).unwrap();
    let pixel = linear(image.rgba()[(32 * 64 + 32) * 4 + 1]);
    let lux = pixel * PI * CANDELA_PER_UNIT;
    let expected = 1_000.0 / PI / 9.0;
    println!("{lux:.1} lux, attendu {expected:.1}");
    assert!((lux / expected - 1.0).abs() < 0.08, "{lux} {expected}");
}

/// Couleur moyenne autour de la colonne `x`, au milieu de l'image, par rapport au sol nu.
fn beside_bare_floor(image: &ImageData, bare: &ImageData, x: u32) -> [f32; 3] {
    let mean = |image: &ImageData, cx: u32| -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        for y in SIZE / 2 - 3..SIZE / 2 + 3 {
            for x in cx - 3..cx + 3 {
                let p = &image.rgba()[((y * SIZE + x) * 4) as usize..][..3];
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += linear(*v);
                }
            }
        }
        sum
    };
    let (seen, open) = (mean(image, x), mean(bare, x));
    std::array::from_fn(|c| seen[c] / open[c])
}

#[test]
fn glass_tints_the_sun_instead_of_casting_a_full_shadow() {
    let Ok(mut renderer) = OffscreenRenderer::new(SIZE, SIZE) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let place = |scale: Vec3, at: Vec3, material: MaterialOverride| {
        let mut i = ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(scale, Quat::IDENTITY, at),
        );
        i.material = Some(material);
        i
    };
    let floor = MaterialOverride {
        base_color: [0.5, 0.5, 0.5, 1.0],
        roughness: 1.0,
        ..MaterialOverride::default()
    };
    // Vitre rouge de 2 cm ; le soleil penché envoie sa lumière à côté d'elle, vue de dessus.
    let pane = MaterialOverride {
        shading: se_render::ShadingModel::Glass,
        base_color: [0.9, 0.25, 0.1, 1.0],
        opacity: 0.0,
        roughness: 0.0,
        ..MaterialOverride::default()
    };
    let instances = [
        place(
            Vec3::new(20.0, 0.1, 20.0),
            Vec3::new(0.0, -0.05, 0.0),
            floor,
        ),
        place(Vec3::new(1.6, 0.02, 1.6), Vec3::new(-3.2, 2.0, 0.0), pane),
    ];
    let camera = Camera3d::look_at(Vec3::new(0.0, 8.0, 0.01), Vec3::ZERO);
    // Champ de 53° : la vue couvre 8 m au sol, de -4 à 4.
    let camera = Camera3d {
        fov_y: 2.0 * 0.5f32.atan(),
        ..camera
    };
    let slope = 1.2 / 2.0;
    let mut f = frame(&instances, &[], camera, Quality::Low);
    f.light.intensity = 1.5;
    f.light.direction = Vec3::new(slope, -1.0, 0.0);
    // Le même sol sans la vitre.
    let bare = Frame3d {
        instances: &instances[..1],
        ..f.clone()
    };
    let bare = renderer.render_3d(&bare).unwrap();
    // Deux faces : 4 % de reflet et √couleur à chacune, à peu près droit devant.
    let expected = [0.9f32, 0.25, 0.1].map(|c| c * 0.96 * 0.96);
    let check = |name: &str, image: &ImageData, tolerance: f32| {
        save(&format!("vitre_{name}"), image);
        // La vitre est au bord gauche de la vue, sa lumière teintée un peu plus à droite.
        for (what, x) in [("lumière au sol", SIZE / 4), ("sol vu à travers", 6)] {
            let got = beside_bare_floor(image, &bare, x);
            println!("vitre, {name}, {what} : {got:.3?} pour {expected:.3?}");
            for (g, e) in got.iter().zip(expected) {
                assert!(
                    (g - e).abs() < tolerance,
                    "{name}, {what} : {got:?} au lieu de {expected:?}"
                );
            }
        }
    };
    let low = renderer.render_3d(&f).unwrap();
    check("bas", &low, 0.03);
    f.post = raw(Quality::High);
    f.ray_traced_shadows = true;
    let high = renderer.render_3d(&f).unwrap();
    check("haut", &high, 0.03);
    let settings = PathTraceSettings {
        samples: 64,
        bounces: 1,
    };
    if let Ok(r) = renderer.render_reference(&f, settings) {
        check("reference", &r.image, 0.04);
    }
}

/// Une vitre debout, soleil de biais : elle ne se fait pas d'ombre à elle-même par petits triangles.
#[test]
fn an_upright_pane_does_not_shade_itself() {
    let Ok(mut renderer) = OffscreenRenderer::new(SIZE, SIZE) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let mut pane = ModelInstance::new(cube, Mat4::from_scale(Vec3::new(4.0, 4.0, 0.006)));
    pane.material = Some(MaterialOverride {
        base_color: [0.6, 0.7, 0.7, 0.5],
        roughness: 1.0,
        ..MaterialOverride::default()
    });
    let instances = [pane];
    let camera = Camera3d::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
    let mut f = frame(&instances, &[], camera, Quality::Low);
    f.light.intensity = 3.0;
    f.light.direction = Vec3::new(0.7, -0.8, -0.35);
    let image = renderer.render_3d(&f).unwrap();
    save("vitre_debout", &image);
    let green = |x: u32, y: u32| image.rgba()[((y * SIZE + x) * 4 + 1) as usize];
    // La lumière varie doucement d'un bord à l'autre : on juge l'écart entre pixels voisins.
    let (mut least, mut step) = (u8::MAX, 0);
    for y in SIZE / 4..SIZE * 3 / 4 {
        for x in SIZE / 4..SIZE * 3 / 4 {
            let here = green(x, y);
            least = least.min(here);
            step = step
                .max(here.abs_diff(green(x + 1, y)))
                .max(here.abs_diff(green(x, y + 1)));
        }
    }
    println!("vitre debout : au moins {least}, {step} d'écart entre voisins");
    assert!(least > 20, "vitre non éclairée : {least}");
    assert!(step <= 4, "vitre tachée : {step} d'écart entre voisins");
}

/// Un feu de voiture : la lumière du modèle, éteinte, telle quelle ou à moitié.
#[test]
fn a_model_glows_as_much_as_asked() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let mut lamp = ModelData::plane(4.0, [0.2, 0.2, 0.2, 1.0]);
    lamp.materials[0].emissive = [0.8, 0.4, 0.2];
    let lamp = renderer.load_model(&lamp).unwrap();
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 0.01), Vec3::ZERO);
    for glow in [0.0, 0.5, 1.0] {
        let mut instance = ModelInstance::new(lamp, Mat4::IDENTITY);
        instance.material = Some(MaterialOverride {
            keep_model_color: true,
            glow,
            ..MaterialOverride::default()
        });
        let instances = [instance];
        let f = frame(&instances, &[], camera, Quality::Low);
        let image = renderer.render_3d(&f).unwrap();
        let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
        for (seen, own) in image.rgba()[at..at + 3].iter().zip([0.8, 0.4, 0.2]) {
            let (seen, wanted) = (linear(*seen), own * glow);
            assert!(
                (seen - wanted).abs() < 0.02,
                "{glow} : {seen} pour {wanted}"
            );
        }
    }
}

/// Une ampoule allumée : la lampe est au milieu d'une boule opaque, qui ne doit pas l'enfermer.
/// Une vraie caisse fermée, elle, garde la lumière.
#[test]
fn a_bulb_does_not_block_its_own_lamp() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let plane = renderer
        .load_model(&ModelData::plane(20.0, [1.0; 4]))
        .unwrap();
    let ball = renderer
        .load_model(&ModelData::sphere(1.0, [1.0; 4]))
        .unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let lamp = PointLight {
        position: Vec3::new(0.0, 2.5, 0.0),
        color: Vec3::ONE,
        intensity: 4.0,
        range: 60.0,
        shadows: true,
        ..above(LampShape::default(), 4.0)
    };
    let floor = ModelInstance::new(plane, Mat4::IDENTITY);
    let around = |model, size: f32| {
        ModelInstance::new(
            model,
            Mat4::from_translation(lamp.position) * Mat4::from_scale(Vec3::splat(size)),
        )
    };
    let bare = [floor];
    let bulb = [floor, around(ball, 0.16)];
    let crate_ = [floor, around(cube, 1.6)];
    // Le sol seul : ni l'ampoule ni la caisse ne sont dans l'image.
    let camera = Camera3d::look_at(Vec3::new(0.0, 1.5, 3.5), Vec3::new(0.0, 0.0, 1.5));
    let mut light = |instances: &[ModelInstance], quality: Option<Quality>| {
        let lamps = [lamp];
        let Some(quality) = quality else {
            let f = frame(instances, &lamps, camera, Quality::High);
            let settings = PathTraceSettings {
                samples: 32,
                bounces: 1,
            };
            return match renderer.render_reference(&f, settings) {
                Ok(r) => Some(mean_light(&r.image)),
                Err(RenderError::RayTracingUnavailable(_)) => None,
                Err(other) => panic!("{other}"),
            };
        };
        let mut f = frame(instances, &lamps, camera, quality);
        f.post.ray_tracing.path_lighting = quality == Quality::Ultra;
        Some(mean_light(&renderer.render_3d(&f).unwrap()))
    };
    for quality in [
        None,
        Some(Quality::Ultra),
        Some(Quality::High),
        Some(Quality::Low),
    ] {
        let Some(open) = light(&bare, quality) else {
            continue;
        };
        let lit = light(&bulb, quality).unwrap() / open;
        let shut = light(&crate_, quality).unwrap() / open;
        println!("{quality:?} : ampoule ×{lit:.3}, caisse ×{shut:.3} (sol nu {open:.3})");
        assert!(open > 0.02, "{quality:?} : sol noir");
        assert!((lit - 1.0).abs() < 0.03, "{quality:?} : ampoule ×{lit:.3}");
        // La carte d'ombre des qualités sans rayons ne voit pas les faces de dos d'une caisse.
        if quality.is_none() || quality == Some(Quality::Ultra) {
            assert!(
                shut < 0.05,
                "{quality:?} : la caisse laisse passer {shut:.3}"
            );
        }
    }
}

fn mean_light(image: &ImageData) -> f32 {
    let sum: f32 = image.rgba().chunks(4).map(|p| linear(p[1])).sum();
    sum / image.rgba().chunks(4).len() as f32
}
