//! Phase 149 — Lumière de référence : le path tracer et le rendu temps réel comparés à des
//! résultats calculables à la main.
//!
//! - énergie : une surface blanche dans une lumière uniforme disparaît (elle renvoie exactement
//!   ce qu'elle reçoit), quels que soient sa rugosité et son matériau ;
//! - distance : l'éclairement d'une lampe suit 1/d² ;
//! - source étendue : une sphère lumineuse éclaire comme le dit la formule exacte ;
//! - texture, opacité et verre : couleur et part de lumière attendues ;
//! - mêmes formules : sans lumière indirecte, les deux rendus donnent la même image.
//!
//! Sans ray tracing (`SE_RAYTRACING=off` ou GPU ancien), les tests de la référence vérifient
//! seulement que le refus est expliqué.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test --release -p se_render --test lumiere`.

#![allow(clippy::unwrap_used)]

use std::f32::consts::PI;
use std::path::PathBuf;

use glam::{Mat4, Vec2, Vec3};
use se_render::{
    AntiAliasing, Camera3d, CompareSettings, DirectionalLight, Frame3d, HdrImage, ImageData,
    LiquidLook, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer, PathTraceSettings,
    PointLight, PostSettings, Quality, RenderError, ShadingModel, Tonemap, WEAR_CELLS,
    WaterSurface, WearCell, WearScratch, WearSkin, compare_images,
};

const SIZE: u32 = 96;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join(format!("lumiere_{name}.png")),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

/// Image sans aucun traitement après l'éclairage : pixel = lumière reçue.
fn raw_post() -> PostSettings {
    let mut s = PostSettings::preset(Quality::High);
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
    s.ray_tracing.enabled = false;
    s
}

fn no_sun() -> DirectionalLight {
    DirectionalLight {
        intensity: 0.0,
        ambient: Vec3::ZERO,
        ..DirectionalLight::default()
    }
}

fn frame(instances: &[ModelInstance], camera: Camera3d, sky: f64) -> Frame3d<'_> {
    Frame3d {
        light: no_sun(),
        clear_color: [sky, sky, sky, 1.0],
        post: raw_post(),
        ..Frame3d::new(camera, instances)
    }
}

/// Image de référence, ou `None` si ce GPU n'a pas de ray tracing (refus vérifié).
fn reference(
    renderer: &mut OffscreenRenderer,
    frame: &Frame3d<'_>,
    samples: u32,
    bounces: u32,
) -> Option<se_render::ReferenceImage> {
    match renderer.render_reference(frame, PathTraceSettings { samples, bounces }) {
        Ok(r) => {
            assert_eq!(r.samples, samples);
            Some(r)
        }
        Err(RenderError::RayTracingUnavailable(reason)) => {
            assert!(!reason.is_empty());
            println!("référence indisponible : {reason}");
            None
        }
        Err(other) => panic!("{other}"),
    }
}

/// Moyenne des pixels d'un disque centré (rayon en fraction de la hauteur).
fn disk_mean(hdr: &HdrImage, radius: f32) -> [f32; 3] {
    let (w, h) = (hdr.width as f32, hdr.height as f32);
    let mut sum = [0.0f64; 3];
    let mut n = 0.0;
    for y in 0..hdr.height {
        for x in 0..hdr.width {
            let d = ((x as f32 + 0.5 - w / 2.0) / h).hypot((y as f32 + 0.5 - h / 2.0) / h);
            if d <= radius {
                for (s, v) in sum.iter_mut().zip(hdr.pixel(x, y)) {
                    *s += f64::from(v);
                }
                n += 1.0;
            }
        }
    }
    sum.map(|s| (s / n) as f32)
}

/// Moyenne linéaire du centre d'une image finale rendue sans tone mapping.
fn center_linear(image: &ImageData) -> f32 {
    let (w, h) = (image.width(), image.height());
    let mut sum = 0.0f64;
    let mut n = 0.0;
    for y in h / 2 - 2..h / 2 + 2 {
        for x in w / 2 - 2..w / 2 + 2 {
            let v = f64::from(image.rgba()[((y * w + x) * 4 + 1) as usize]) / 255.0;
            sum += if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
            n += 1.0;
        }
    }
    (sum / n) as f32
}

fn white(metallic: f32, roughness: f32) -> MaterialOverride {
    MaterialOverride {
        base_color: [1.0; 4],
        metallic,
        roughness,
        ..MaterialOverride::default()
    }
}

/// Four blanc : la surface renvoie toute la lumière d'un ciel uniforme, à 1 % près.
#[test]
fn white_surface_keeps_energy() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let sphere = renderer
        .load_model(&ModelData::sphere(2.0, [1.0; 4]))
        .unwrap();
    // La sphère occupe un disque de rayon ~0,4 de l'image : on mesure jusqu'à la silhouette.
    let camera = Camera3d::look_at(Vec3::new(0.0, 0.0, 4.4), Vec3::ZERO);
    for metallic in [0.0, 1.0] {
        for roughness in [0.05, 0.25, 0.5, 0.75, 1.0] {
            let instances = [ModelInstance {
                material: Some(white(metallic, roughness)),
                ..ModelInstance::new(sphere, Mat4::IDENTITY)
            }];
            let f = frame(&instances, camera, 0.5);
            let Some(r) = reference(&mut renderer, &f, 256, 8) else {
                return;
            };
            assert_eq!(r.stats.instances, 1);
            let got = disk_mean(&r.hdr, 0.38)[1] / 0.5;
            println!("énergie métal {metallic} rugosité {roughness} : {got:.4}");
            assert!(
                (got - 1.0).abs() < 0.01,
                "métal {metallic}, rugosité {roughness} : {got:.4} au lieu de 1"
            );
        }
    }
}

/// Un verre parfait ne crée ni ne perd de lumière non plus.
#[test]
fn clear_glass_keeps_energy() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let sphere = renderer
        .load_model(&ModelData::sphere(2.0, [1.0; 4]))
        .unwrap();
    let camera = Camera3d::look_at(Vec3::new(0.0, 0.0, 4.4), Vec3::ZERO);
    let instances = [ModelInstance {
        material: Some(MaterialOverride {
            shading: ShadingModel::Glass,
            opacity: 0.0,
            ior: 1.5,
            ..white(0.0, 0.0)
        }),
        ..ModelInstance::new(sphere, Mat4::IDENTITY)
    }];
    let f = frame(&instances, camera, 0.5);
    let Some(r) = reference(&mut renderer, &f, 256, 8) else {
        return;
    };
    let got = disk_mean(&r.hdr, 0.38)[1] / 0.5;
    println!("énergie verre : {got:.4}");
    assert!((got - 1.0).abs() < 0.01, "verre : {got:.4} au lieu de 1");
}

/// Une vitre en simple feuille laisse voir derrière elle autant d'un côté que de l'autre : prise pour
/// la sortie d'un bloc de verre, elle réfléchissait tout au-delà de 41° (paysage noir à travers un
/// pare-brise, vu du volant).
#[test]
fn a_glass_sheet_is_clear_from_both_sides() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let sheet = renderer
        .load_model(&ModelData::plane(4.0, [1.0; 4]))
        .unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let glass = MaterialOverride {
        shading: ShadingModel::Glass,
        opacity: 0.0,
        ior: 1.5,
        ..white(0.0, 0.0)
    };
    let bright = MaterialOverride {
        base_color: [0.0, 0.0, 0.0, 1.0],
        emissive: [1.0; 3],
        ..white(0.0, 1.0)
    };
    // Regard à 60° de la normale : une face de verre d'indice 1,5 y reflète 8,9 % de la lumière.
    let expected = 1.0 - 0.0892;
    for side in [1.0, -1.0] {
        let instances = [
            ModelInstance {
                material: Some(glass),
                ..ModelInstance::new(sheet, Mat4::IDENTITY)
            },
            ModelInstance {
                material: Some(bright),
                ..ModelInstance::new(
                    cube,
                    Mat4::from_translation(Vec3::Y * -3.0 * side)
                        * Mat4::from_scale(Vec3::new(60.0, 0.1, 60.0)),
                )
            },
        ];
        let eye = Vec3::new(0.0, side, 3.0_f32.sqrt());
        let f = frame(&instances, Camera3d::look_at(eye, Vec3::ZERO), 0.0);
        let Some(r) = reference(&mut renderer, &f, 256, 8) else {
            return;
        };
        let got = disk_mean(&r.hdr, 0.03)[1];
        println!("vitre sans épaisseur, côté {side} : {got:.4}");
        assert!(
            (got - expected).abs() < 0.02,
            "côté {side} : {got:.4} au lieu de {expected}"
        );
    }
}

/// Une boîte blanche fermée ne change pas l'énergie : tous les rebonds comptent.
#[test]
fn bounces_add_up_in_a_closed_box() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    // Parois qui émettent 1 et renvoient une part `a` de la lumière : la lumière d'équilibre
    // est 1 + a + a² + … = 1 / (1 - a).
    let wall = MaterialOverride {
        base_color: [0.5, 0.5, 0.5, 1.0],
        metallic: 1.0,
        roughness: 1.0,
        emissive: [1.0; 3],
        ..MaterialOverride::default()
    };
    let instances: Vec<ModelInstance> = [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .flat_map(|axis| [axis, -axis])
        .map(|side| ModelInstance {
            material: Some(wall),
            ..ModelInstance::new(
                cube,
                Mat4::from_translation(side * 2.0)
                    * Mat4::from_scale(Vec3::splat(4.0) - side.abs() * 3.0),
            )
        })
        .collect();
    let camera = Camera3d::look_at(Vec3::new(0.4, 0.3, 0.9), Vec3::new(-0.2, -0.1, -1.0));
    let f = frame(&instances, camera, 0.0);
    let Some(r) = reference(&mut renderer, &f, 64, 32) else {
        return;
    };
    assert_eq!(r.stats.emitters, 6);
    let got = r.hdr.mean()[1];
    println!("boîte fermée : {got:.4}");
    // Part renvoyée : mesurée sur la même matière sous un ciel uniforme.
    let one = [ModelInstance {
        material: Some(MaterialOverride {
            emissive: [0.0; 3],
            ..wall
        }),
        ..ModelInstance::new(cube, Mat4::from_scale(Vec3::new(50.0, 0.1, 50.0)))
    }];
    // Albédo moyen sur toutes les directions : la caméra au-dessus du plan voit l'hémisphère ;
    // la radiance d'équilibre dépend de l'angle, d'où la tolérance.
    let top = Camera3d::look_at(Vec3::new(0.0, 3.0, 0.01), Vec3::ZERO);
    let albedo = reference(&mut renderer, &frame(&one, top, 1.0), 256, 8)
        .unwrap()
        .hdr
        .mean()[1];
    let expected = 1.0 / (1.0 - albedo);
    println!("albédo {albedo:.4}, équilibre attendu {expected:.4}");
    assert!((got / expected - 1.0).abs() < 0.05, "{got} / {expected}");
}

/// Lampe ponctuelle au-dessus d'un sol mat, à distance `d`, d'intensité `i`.
fn lamp(d: f32, i: f32) -> PointLight {
    PointLight {
        position: Vec3::new(0.0, d, 0.0),
        color: Vec3::ONE,
        intensity: i,
        range: 100.0,
        shadows: true,
        ..PointLight::default()
    }
}

/// Loi en 1/d² : une lampe deux fois plus loin et quatre fois plus forte éclaire pareil.
#[test]
fn point_light_follows_the_inverse_square_law() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let plane = renderer
        .load_model(&ModelData::plane(40.0, [1.0; 4]))
        .unwrap();
    let instances = [ModelInstance {
        material: Some(white(0.0, 1.0)),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    }];
    // Vue serrée du point sous la lampe.
    let camera = Camera3d {
        fov_y: 0.035,
        ..Camera3d::look_at(Vec3::new(1.5, 2.0, 0.0), Vec3::ZERO)
    };
    // L'image a 256 niveaux, et deux voisins s'écartent ici de 1,2 % : l'éclairement choisi donne
    // une valeur au milieu d'un niveau, pas à la limite de deux, où un arrondi suffit à basculer.
    let received = 1.507;
    let mut traced = Vec::new();
    let mut raster = Vec::new();
    for d in [0.5, 1.0, 2.0, 4.0, 8.0, 20.0] {
        let points = [lamp(d, received * d * d)];
        let f = Frame3d {
            point_lights: &points,
            ..frame(&instances, camera, 0.0)
        };
        raster.push((d, center_linear(&renderer.render_3d(&f).unwrap())));
        if let Some(r) = reference(&mut renderer, &f, 16, 1) {
            assert_eq!(r.stats.lights, 1);
            traced.push((d, disk_mean(&r.hdr, 0.1)[1]));
        }
    }
    println!("temps réel : {raster:?}\nréférence : {traced:?}");
    for list in [&raster, &traced] {
        for (d, value) in list {
            let ratio = value / list[1].1;
            assert!((ratio - 1.0).abs() < 0.01, "à {d} m : {ratio:.4}");
        }
    }
    // Les deux rendus donnent la même valeur, proche de E/π (mat parfait).
    if let Some((_, value)) = traced.first() {
        assert!(
            (raster[0].1 / value - 1.0).abs() < 0.01,
            "{raster:?} {traced:?}"
        );
        assert!((value * PI / received - 1.0).abs() < 0.06, "{value}");
    }
}

/// Une sphère lumineuse éclaire comme la formule exacte : E = π L (r/d)² sous elle.
#[test]
fn emissive_sphere_matches_the_exact_formula() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let plane = renderer
        .load_model(&ModelData::plane(40.0, [1.0; 4]))
        .unwrap();
    let sphere = renderer
        .load_model(&ModelData::sphere(1.0, [1.0; 4]))
        .unwrap();
    let camera = Camera3d {
        fov_y: 0.035,
        ..Camera3d::look_at(Vec3::new(1.5, 0.8, 0.0), Vec3::ZERO)
    };
    // Sol métallique de rugosité 1 et sol mat : les deux tirages (matériau, source) comptent.
    let ground = ModelInstance {
        material: Some(white(0.0, 1.0)),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    };
    let mut albedo = 0.0;
    for (radius, d) in [(0.5f32, 2.0f32), (0.1, 2.0), (1.0, 1.2)] {
        let radiance = 2.0;
        let instances = [
            ground,
            ModelInstance {
                material: Some(MaterialOverride {
                    base_color: [0.0, 0.0, 0.0, 1.0],
                    emissive: [radiance; 3],
                    ..MaterialOverride::default()
                }),
                ..ModelInstance::new(
                    sphere,
                    Mat4::from_translation(Vec3::Y * d)
                        * Mat4::from_scale(Vec3::splat(2.0 * radius)),
                )
            },
        ];
        let Some(r) = reference(&mut renderer, &frame(&instances, camera, 0.0), 512, 0) else {
            return;
        };
        assert_eq!(r.stats.emitters, 1);
        let irradiance = PI * radiance * (radius / d).powi(2);
        let got = disk_mean(&r.hdr, 0.5)[1] * PI / irradiance;
        println!("sphère r={radius} d={d} : {got:.4}");
        // Le sol n'est pas exactement mat (reflet de 4 %) : même rapport attendu partout.
        if albedo == 0.0 {
            albedo = got;
            assert!((got - 1.0).abs() < 0.06, "{got}");
        }
        assert!(
            (got / albedo - 1.0).abs() < 0.03,
            "r={radius} d={d} : {got}"
        );
    }
}

/// Texture de couleur, matériau du modèle et demi-transparence.
#[test]
fn textures_and_opacity_are_traced() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let mut model = ModelData::plane(4.0, [1.0; 4]);
    // Damier rouge / vert de 2 × 2 texels.
    model.images = vec![
        ImageData::from_rgba(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 255, 0, 0, 255,
            ],
        )
        .unwrap(),
    ];
    model.materials[0].base_color_texture = Some(0);
    model.materials[0].roughness = 1.0;
    let textured = renderer.load_model(&model).unwrap();
    // Le plan remplit l'image : centres des texels aux pixels 24 et 72.
    let camera = Camera3d {
        fov_y: 2.0 * 0.5f32.atan(),
        ..Camera3d::look_at(Vec3::new(0.0, 4.0, 0.01), Vec3::ZERO)
    };
    let instances = [ModelInstance::new(textured, Mat4::IDENTITY)];
    let f = frame(&instances, camera, 0.8);
    let Some(r) = reference(&mut renderer, &f, 64, 2) else {
        return;
    };
    save("texture", &r.image);
    let (a, b) = (r.hdr.pixel(24, 24), r.hdr.pixel(72, 24));
    assert!(a[0] > 5.0 * a[1] && b[1] > 5.0 * b[0], "{a:?} {b:?}");

    // Voile noir à 50 % devant un fond uniforme : la moitié de la lumière passe.
    let plane = renderer
        .load_model(&ModelData::plane(40.0, [1.0; 4]))
        .unwrap();
    let veil = [ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.0, 0.0, 0.0, 0.5],
            metallic: 1.0,
            roughness: 1.0,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    }];
    let r = reference(&mut renderer, &frame(&veil, camera, 0.8), 256, 2).unwrap();
    let got = r.hdr.mean()[1] / 0.8;
    println!("voile : {got:.4}");
    // Un métal noir garde un reflet rasant (F90 = 1), faible vu de face.
    assert!((got - 0.5).abs() < 0.02, "{got}");
}

/// Soleil seul, sans ciel : la lumière directe des deux rendus est la même, pixel par pixel.
#[test]
fn direct_light_is_identical_in_both_renderers() {
    let mut renderer = OffscreenRenderer::new(SIZE * 2, SIZE).unwrap();
    let sphere = renderer
        .load_model(&ModelData::sphere(1.0, [1.0; 4]))
        .unwrap();
    let mut instances = Vec::new();
    for (row, metallic) in [0.0, 1.0].into_iter().enumerate() {
        for (column, roughness) in [0.2, 0.4, 0.6, 1.0].into_iter().enumerate() {
            instances.push(ModelInstance {
                material: Some(MaterialOverride {
                    base_color: [0.9, 0.5, 0.2, 1.0],
                    ..white(metallic, roughness)
                }),
                ..ModelInstance::new(
                    sphere,
                    Mat4::from_translation(Vec3::new(
                        column as f32 * 1.1 - 1.65,
                        0.55 - row as f32 * 1.1,
                        0.0,
                    )),
                )
            });
        }
    }
    let camera = Camera3d {
        fov_y: 0.52,
        ..Camera3d::look_at(Vec3::new(0.0, 0.0, 4.6), Vec3::ZERO)
    };
    let mut f = Frame3d {
        light: DirectionalLight {
            direction: Vec3::new(-0.3, -0.4, -1.0).normalize(),
            intensity: 1.0,
            ambient: Vec3::ZERO,
            ..DirectionalLight::default()
        },
        ..frame(&instances, camera, 0.0)
    };
    f.post.shadows.enabled = false;
    let raster = renderer.render_3d(&f).unwrap();
    save("direct_temps_reel", &raster);
    let Some(r) = reference(&mut renderer, &f, 64, 0) else {
        return;
    };
    save("direct_reference", &r.image);
    let c = compare_images(&r.image, &raster, CompareSettings::default()).unwrap();
    save("direct_ecart", &c.heatmap);
    println!(
        "écart moyen {:.4}, p95 {:.4}, luminance {:.4}, zones {:?}",
        c.mean, c.p95, c.luminance_ratio, c.regions
    );
    // La silhouette est lissée dans la référence et crénelée ici : la lumière se compare à
    // l'intérieur des boules, rangée par rangée, pour qu'un métal faux ne se cache pas.
    let light = |image: &ImageData, x: u32, y: u32| {
        let at = (y * image.width() + x) as usize * 4;
        let color = &image.rgba()[at..at + 3];
        color
            .iter()
            .map(|c| (f32::from(*c) / 255.0).powf(2.2))
            .sum::<f32>()
    };
    for (row, name) in ["mat", "métal"].into_iter().enumerate() {
        let (mut seen, mut real) = (0.0_f32, 0.0_f32);
        for y in (row as u32 * SIZE / 2 + 2)..((row as u32 + 1) * SIZE / 2 - 2) {
            for x in 2..SIZE * 2 - 2 {
                let mut around = (y - 2..=y + 2).flat_map(|v| (x - 2..=x + 2).map(move |u| (u, v)));
                if around.all(|(u, v)| light(&r.image, u, v) > 0.012) {
                    seen += light(&raster, x, y);
                    real += light(&r.image, x, y);
                }
            }
        }
        let ratio = seen / real;
        println!("{name} : {ratio:.4}");
        assert!((ratio - 1.0).abs() < 0.01, "{name} : {ratio}");
    }
    assert!(c.mean < 0.03, "{}", c.mean);
}

/// Phase 206 : un cube rouillé, un autre peint, écaillé, poussiéreux et rayé, un troisième boueux
/// ont le même dessin dans les deux rendus, et les rayons ne les remplacent plus par des neufs.
#[test]
fn worn_objects_look_the_same_in_both_renderers() {
    let mut renderer = OffscreenRenderer::new(SIZE * 4, SIZE * 2).unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let skin = |painted, cell: WearCell, scratches| WearSkin {
        low: Vec3::splat(-0.5),
        size: Vec3::ONE,
        scale: 1.0,
        painted,
        chalk: 0.4,
        tarnish: [0.25, 0.08, 0.03],
        under: [0.5; 3],
        mud: [0.12, 0.08, 0.05],
        runs: 1.0,
        cells: [cell; WEAR_CELLS],
        scratches,
    };
    let clean = WearCell::default();
    let line = WearScratch {
        from: Vec3::new(-0.4, -0.3, 0.5),
        to: Vec3::new(0.4, 0.3, 0.5),
        axis: 2,
        width: 0.03,
        through: true,
        tarnish: 0.0,
    };
    let skins = [
        skin(
            false,
            WearCell {
                tarnish: 0.6,
                ..clean
            },
            Vec::new(),
        ),
        skin(
            true,
            WearCell {
                bare: 0.3,
                tarnish: 0.5,
                dust: 0.3,
                ..clean
            },
            vec![line],
        ),
        skin(true, WearCell { mud: 0.5, ..clean }, Vec::new()),
    ];
    let shapes = |worn: bool| -> Vec<ModelInstance> {
        (0..3u32)
            .map(|k| ModelInstance {
                material: Some(MaterialOverride {
                    base_color: [0.1, 0.25, 0.6, 1.0],
                    wear: worn.then_some(k),
                    ..white(0.0, 0.7)
                }),
                ..ModelInstance::new(
                    cube,
                    Mat4::from_translation(Vec3::new(k as f32 * 1.3 - 1.3, 0.0, 0.0)),
                )
            })
            .collect()
    };
    for (slot, skin) in (0..).zip(&skins) {
        renderer.renderer_3d().unwrap().set_wear(slot, skin);
    }
    let camera = Camera3d {
        fov_y: 0.42,
        ..Camera3d::look_at(Vec3::new(0.3, 0.4, 5.0), Vec3::ZERO)
    };
    let worn = shapes(true);
    let lit = |instances| Frame3d {
        light: DirectionalLight {
            direction: Vec3::new(-0.3, -0.4, -1.0).normalize(),
            intensity: 1.0,
            ambient: Vec3::ZERO,
            ..DirectionalLight::default()
        },
        ..frame(instances, camera, 0.0)
    };
    let mut f = lit(&worn);
    f.post.shadows.enabled = false;
    let raster = renderer.render_3d(&f).unwrap();
    save("usure_temps_reel", &raster);
    let Some(traced) = reference(&mut renderer, &f, 64, 0) else {
        return;
    };
    save("usure_reference", &traced.image);
    assert_eq!(
        renderer
            .renderer_3d()
            .unwrap()
            .reference_stats()
            .unwrap()
            .simplified,
        0
    );
    let compare =
        |a: &ImageData, b: &ImageData| compare_images(a, b, CompareSettings::default()).unwrap();
    let same = compare(&traced.image, &raster);
    save("usure_ecart", &same.heatmap);
    let new = shapes(false);
    let f = Frame3d {
        post: f.post.clone(),
        ..lit(&new)
    };
    let fresh = compare(&traced.image, &renderer.render_3d(&f).unwrap());
    println!(
        "écart {:.4} (neuf : {:.4}), luminance {:.4}",
        same.mean, fresh.mean, same.luminance_ratio
    );
    assert!(
        (same.luminance_ratio - 1.0).abs() < 0.02,
        "{}",
        same.luminance_ratio
    );
    assert!(
        same.mean < 0.03 && same.mean < 0.25 * fresh.mean,
        "{} {}",
        same.mean,
        fresh.mean
    );
}

/// Route la nuit, vue du siège, éclairée par les phares de la voiture : lumière renvoyée par un
/// éclairement donné, dans la géométrie normalisée à 30 m (lampe à 0,65 m, œil à 1,2 m). Mesures
/// publiées sur route sèche : 10 à 40 mcd/m²/lx selon que le revêtement est sombre ou clair.
#[test]
fn a_dry_road_sends_headlights_back_to_the_driver() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let plane = renderer
        .load_model(&ModelData::plane(400.0, [1.0; 4]))
        .unwrap();
    let away = Vec3::new(0.0, 0.0, 30.0);
    let camera = Camera3d {
        fov_y: 0.2f32.to_radians(),
        ..Camera3d::look_at(away + Vec3::Y * 1.2, Vec3::ZERO)
    };
    let received = 20.0;
    let lamp = away + Vec3::Y * 0.65;
    let lights = [PointLight {
        position: lamp,
        color: Vec3::ONE,
        intensity: received * lamp.length_squared(),
        range: 10_000.0,
        ..PointLight::default()
    }];
    for (name, color, roughness, real) in [
        ("goudron sombre", 0.05, 0.86, 5.0..20.0),
        ("béton clair", 0.3, 0.9, 20.0..50.0),
        ("peinture mate", 0.8, 0.9, 60.0..120.0),
    ] {
        let instances = [ModelInstance {
            material: Some(MaterialOverride {
                base_color: [color, color, color, 1.0],
                roughness,
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(plane, Mat4::IDENTITY)
        }];
        let mut f = frame(&instances, camera, 0.0);
        f.point_lights = &lights;
        if color > 0.5 {
            f.post.exposure.compensation = -2.0;
        }
        let gain = f.post.exposure.compensation.exp2();
        let seen = center_linear(&renderer.render_3d(&f).unwrap()) / gain;
        let returned = 1000.0 * seen / received;
        println!("{name} : {returned:.1} mcd/m²/lx");
        assert!(
            real.contains(&returned),
            "{name} : {returned} hors de {real:?}"
        );
        if let Some(r) = reference(&mut renderer, &f, 64, 1) {
            let exact = disk_mean(&r.hdr, 0.2)[1];
            assert!(
                (seen / exact - 1.0).abs() < 0.05,
                "{name} : {seen} contre {exact}"
            );
        }
    }
}

/// Le soleil bas et une lampe font briller un sol poli, mais plus une fois sous l'eau : elle a presque
/// le même indice que lui. Un fond de lac montrait une tache éblouissante, teintée en vert par l'eau.
#[test]
fn a_lake_bed_does_not_glare() {
    let mut renderer = OffscreenRenderer::new(SIZE, SIZE).unwrap();
    let bed = renderer
        .load_model(&ModelData::plane(60.0, [1.0; 4]))
        .unwrap();
    let camera = Camera3d::look_at(Vec3::new(0.0, 1.5, 8.0), Vec3::new(0.0, -0.3, 0.0));
    let lake = [WaterSurface {
        center: Vec3::ZERO,
        size: Vec2::splat(50.0),
        river: true,
        wave_height: 0.0,
        flow: Vec2::ZERO,
        depth: 3.0,
        ice: 0.0,
        look: LiquidLook::painted(Vec3::new(0.1, 0.3, 0.4)),
        wakes: None,
        flowing: None,
        sea: None,
    }];
    let lamps = [PointLight {
        position: Vec3::new(0.0, 1.5, -8.0),
        color: Vec3::ONE,
        intensity: 60.0,
        range: 100.0,
        ..PointLight::default()
    }];
    let mut brightest = |sun: f32, metallic: f32, wet: bool| {
        let instances = [ModelInstance {
            material: Some(MaterialOverride {
                base_color: [0.05, 0.05, 0.05, 1.0],
                roughness: 0.3,
                metallic,
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(bed, Mat4::from_translation(Vec3::Y * -0.3))
        }];
        let mut f = frame(&instances, camera, 0.0);
        f.light = DirectionalLight {
            direction: Vec3::new(0.0, -0.25, 1.0),
            color: Vec3::ONE,
            intensity: sun,
            ambient: Vec3::ZERO,
            ..f.light
        };
        if sun == 0.0 {
            f.point_lights = &lamps;
        }
        if wet {
            f.water = &lake;
        }
        let image = renderer.render_3d(&f).unwrap();
        save(&format!("fond_{sun}_{metallic}_{wet}"), &image);
        f32::from(
            image
                .rgba()
                .iter()
                .copied()
                .enumerate()
                .filter(|(i, _)| i % 4 != 3)
                .map(|(_, v)| v)
                .max()
                .unwrap(),
        )
    };
    for sun in [1.0, 0.0] {
        let (dry, wet, metal) = (
            brightest(sun, 0.0, false),
            brightest(sun, 0.0, true),
            brightest(sun, 1.0, true),
        );
        println!("soleil {sun} : sec {dry}, mouillé {wet}, métal mouillé {metal}");
        assert!(dry > 60.0, "{dry}");
        assert!(wet < 0.4 * dry, "{wet} contre {dry}");
        assert!(metal > 2.0 * wet, "{metal} contre {wet}");
    }
}
