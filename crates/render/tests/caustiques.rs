//! Phase 212 — lumière concentrée par le verre, l'eau et le métal poli, comparée aux lois de
//! l'optique : cercle de ciel vu sous l'eau, distance focale d'une loupe, couleurs d'un prisme,
//! énergie au fond d'une eau calme puis agitée.
//!
//! Sans ray tracing, les tests ne vérifient rien : ces calculs demandent des rayons.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test --release -p se_render --test caustiques`.

#![allow(clippy::unwrap_used)]

use std::f32::consts::PI;
use std::path::PathBuf;

use glam::{Mat4, Quat, Vec2, Vec3};
use se_render::{
    AntiAliasing, Camera3d, CompareSettings, DirectionalLight, Frame3d, ImageData, LightProbe,
    LiquidLook, MaterialOverride, MeterSettings, ModelData, ModelInstance, OffscreenRenderer,
    PathTraceSettings, PostSettings, Quality, ShadingModel, Tonemap, Vertex3d, WaterSurface,
};

const CROWN: f32 = 1.5168;
const WATER: f32 = 1.333;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = PathBuf::from(dir).join(format!("caustiques_{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
}

/// Aucun traitement après l'éclairage, soleil sans largeur.
fn raw_post() -> PostSettings {
    let mut s = PostSettings::preset(Quality::High);
    s.tonemap = Tonemap::None;
    s.exposure.auto = false;
    s.exposure.compensation = 0.0;
    s.bloom.enabled = false;
    s.anti_aliasing = AntiAliasing::None;
    s.vignette.enabled = false;
    s.ray_tracing.shadow_softness = 0.0;
    s
}

fn sun(direction: Vec3, intensity: f32) -> DirectionalLight {
    DirectionalLight {
        direction: direction.normalize(),
        color: Vec3::ONE,
        intensity,
        ambient: Vec3::ZERO,
        ..DirectionalLight::default()
    }
}

fn frame<'a>(instances: &'a [ModelInstance], camera: Camera3d, sky: f64) -> Frame3d<'a> {
    Frame3d {
        light: sun(Vec3::NEG_Y, 0.0),
        clear_color: [sky, sky, sky, 1.0],
        post: raw_post(),
        ..Frame3d::new(camera, instances)
    }
}

fn camera(position: Vec3, target: Vec3) -> Camera3d {
    Camera3d {
        position,
        target,
        ..Camera3d::default()
    }
}

/// Rendu, ou `None` si ce GPU n'a pas de ray tracing.
fn renderer(size: (u32, u32)) -> Option<OffscreenRenderer> {
    let r = OffscreenRenderer::new(size.0, size.1).unwrap();
    let support = r.gpu().ray_tracing();
    if !support.ray_query {
        println!("sans ray tracing : {}", support.reason);
        return None;
    }
    Some(r)
}

fn white(color: f32) -> MaterialOverride {
    MaterialOverride {
        base_color: [color, color, color, 1.0],
        metallic: 0.0,
        roughness: 1.0,
        ..MaterialOverride::default()
    }
}

fn glass(ior: f32) -> MaterialOverride {
    MaterialOverride {
        shading: ShadingModel::Glass,
        base_color: [1.0; 4],
        metallic: 0.0,
        roughness: 0.0,
        opacity: 0.0,
        ior,
        ..MaterialOverride::default()
    }
}

/// Eau claire : `sigma` par mètre.
fn water(center: Vec3, size: Vec2, depth: f32, waves: f32, sigma: f32) -> WaterSurface {
    WaterSurface {
        center,
        size,
        river: false,
        wave_height: waves,
        flow: Vec2::ZERO,
        depth,
        ice: 0.0,
        look: LiquidLook::new(WATER, |d| [(-d * sigma).exp(); 3], |_| [0.0; 3], None),
        wakes: None,
        flowing: None,
    }
}

/// Modèle d'un seul maillage.
fn model(name: &str, vertices: Vec<Vertex3d>, indices: Vec<u32>) -> ModelData {
    let mut m = ModelData::cube(1.0, [1.0; 4]);
    name.clone_into(&mut m.origin);
    m.meshes[0].vertices = vertices;
    m.meshes[0].indices = indices;
    m
}

/// Surface de révolution autour de Y ; chaque morceau : rayon, hauteur, normale (rayon, Y).
fn turned(name: &str, pieces: &[Vec<[f32; 4]>], sides: u32) -> ModelData {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for piece in pieces {
        let start = vertices.len() as u32;
        for [r, y, nr, ny] in piece {
            for k in 0..=sides {
                let (s, c) = (2.0 * PI * k as f32 / sides as f32).sin_cos();
                vertices.push(Vertex3d {
                    position: [r * c, *y, r * s],
                    normal: [nr * c, *ny, nr * s],
                    uv: [0.0, 0.0],
                });
            }
        }
        for i in 0..piece.len() as u32 - 1 {
            for k in 0..sides {
                let a = start + i * (sides + 1) + k;
                let b = a + sides + 1;
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    model(name, vertices, indices)
}

/// Loupe biconvexe : rayon de ses faces, demi-largeur.
fn lens(radius: f32, half: f32) -> ModelData {
    let steps = 48;
    let edge = (radius * radius - half * half).sqrt();
    let top: Vec<[f32; 4]> = (0..=steps)
        .map(|i| {
            let r = half * (1.0 - i as f32 / steps as f32);
            let y = (radius * radius - r * r).sqrt();
            [r, y - edge, r / radius, y / radius]
        })
        .collect();
    let bottom: Vec<[f32; 4]> = top
        .iter()
        .rev()
        .map(|[r, y, a, b]| [*r, -y, *a, -b])
        .collect();
    turned("loupe", &[bottom, top], 96)
}

/// Prisme équilatéral, arête vers le haut, le long de Z.
fn prism(side: f32, length: f32) -> ModelData {
    let h = side * 3f32.sqrt() / 2.0;
    let p = [
        Vec2::new(-side / 2.0, -h / 3.0),
        Vec2::new(side / 2.0, -h / 3.0),
        Vec2::new(0.0, 2.0 * h / 3.0),
    ];
    let (mut v, mut t) = (Vec::new(), Vec::new());
    let mut push = |corners: &[Vec3], n: Vec3| {
        let at = v.len() as u32;
        v.extend(corners.iter().map(|c| Vertex3d {
            position: c.to_array(),
            normal: n.to_array(),
            uv: [0.0; 2],
        }));
        for k in 1..corners.len() as u32 - 1 {
            t.extend([at, at + k, at + k + 1]);
        }
    };
    let z = length / 2.0;
    for k in 0..3 {
        let (a, b) = (p[k], p[(k + 1) % 3]);
        let n = Vec3::new(b.y - a.y, a.x - b.x, 0.0).normalize();
        push(&[a.extend(-z), b.extend(-z), b.extend(z), a.extend(z)], n);
    }
    push(&[p[0].extend(z), p[1].extend(z), p[2].extend(z)], Vec3::Z);
    push(
        &[p[2].extend(-z), p[1].extend(-z), p[0].extend(-z)],
        Vec3::NEG_Z,
    );
    let mut m = model("prisme", v, t);
    // Faces tournées vers l'extérieur, quel que soit le sens choisi plus haut.
    let mesh = &mut m.meshes[0];
    for t in mesh.indices.chunks_mut(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize]);
        let [p, q, r] = [a, b, c].map(|v| Vec3::from(v.position));
        if (q - p).cross(r - p).dot(Vec3::from(a.normal)) < 0.0 {
            t.swap(1, 2);
        }
    }
    m
}

/// Part réfléchie (Fresnel) sous l'angle `t` en passant de `n1` à `n2`.
fn fresnel(t: f32, n1: f32, n2: f32) -> f32 {
    let s = n1 / n2 * t.sin();
    if s >= 1.0 {
        return 1.0;
    }
    let (ci, ct) = (t.cos(), (1.0 - s * s).sqrt());
    let rs = (n1 * ci - n2 * ct) / (n1 * ci + n2 * ct);
    let rp = (n1 * ct - n2 * ci) / (n1 * ct + n2 * ci);
    0.5 * (rs * rs + rp * rp)
}

/// Sous l'eau, tout le ciel tient dans un cercle de 48,6° ; au-delà, la surface est un miroir.
#[test]
fn the_sky_is_a_circle_under_water() {
    let Some(mut r) = renderer((32, 32)) else {
        return;
    };
    let ground = r.load_model(&ModelData::plane(60.0, [1.0; 4])).unwrap();
    let floor = [ModelInstance {
        transform: Mat4::from_translation(Vec3::new(0.0, -5.0, 0.0)),
        material: Some(white(0.0)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    }];
    let eye = Vec3::new(0.0, -1.0, 0.0);
    let pools = [water(Vec3::ZERO, Vec2::splat(60.0), 5.0, 0.0, 0.0)];
    let mut f = frame(&floor, camera(eye, eye + Vec3::new(0.01, 1.0, 0.0)), 1.0);
    f.water = &pools;
    let angles: Vec<f32> = (0..60).map(|k| 45.5 + 0.1 * k as f32).collect();
    let probes: Vec<LightProbe> = [10.0, 30.0]
        .iter()
        .chain(&angles)
        .map(|a: &f32| {
            let (s, c) = a.to_radians().sin_cos();
            LightProbe::Seen {
                position: eye + Vec3::new(s, c, 0.0),
                eye,
            }
        })
        .collect();
    let how = MeterSettings {
        bounces: &[1],
        precision: 0.01,
        max_samples: 1 << 15,
    };
    let read = r.measure_light(&f, &probes, &how).unwrap();
    for (light, a) in read[0].iter().zip([10.0f32, 30.0]) {
        let law = 1.0 - fresnel(a.to_radians(), WATER, 1.0);
        let got = light.value();
        println!("ciel à {a}° : {got:.4}, loi {law:.4}");
        assert!((got - law).abs() < 0.01, "à {a}° : {got} pour {law}");
    }
    let edge = (read[0][2..].iter().zip(&angles))
        .filter(|(l, _)| l.value() > 0.02)
        .map(|(_, a)| *a)
        .fold(0.0, f32::max);
    let law = (1.0 / WATER).asin().to_degrees();
    println!("bord du cercle : {edge:.2}°, loi {law:.2}°");
    assert!((edge - law).abs() < 0.5);
}

/// Au centre de la tache d'une loupe, l'éclairement suit 1 / (1 - z / f)² : sa distance focale est
/// celle de la formule des opticiens, et la lumière y est la plus vive.
#[test]
fn a_magnifier_focuses_at_its_focal_length() {
    let Some(mut r) = renderer((32, 32)) else {
        return;
    };
    let (radius, half) = (1.0f32, 0.06f32);
    let ground = r.load_model(&ModelData::plane(4.0, [1.0; 4])).unwrap();
    let loupe = r.load_model(&lens(radius, half)).unwrap();
    let thick = 2.0 * (radius - (radius * radius - half * half).sqrt());
    let n = CROWN;
    let focal = 1.0 / ((n - 1.0) * (2.0 / radius - (n - 1.0) * thick / (n * radius * radius)));
    let heights = [0.7, 1.0, 1.3];
    let mut all = vec![ModelInstance {
        material: Some(white(0.5)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    }];
    let place = |k: usize| (k as f32 - 1.0) * 0.4;
    for (k, h) in heights.iter().enumerate() {
        all.push(ModelInstance {
            transform: Mat4::from_translation(Vec3::new(place(k), h * focal, 0.0)),
            material: Some(glass(n)),
            ..ModelInstance::new(loupe, Mat4::IDENTITY)
        });
    }
    let mut f = frame(&all, camera(Vec3::new(0.0, 2.0, 2.0), Vec3::ZERO), 0.0);
    f.light = sun(Vec3::NEG_Y, 1.0);
    let mut probes: Vec<LightProbe> = (0..3)
        .map(|k| LightProbe::Received {
            position: Vec3::new(place(k), 0.0, 0.0),
            normal: Vec3::Y,
        })
        .collect();
    // En plein soleil, puis dans l'ombre du bord de la loupe la plus basse.
    probes.extend(
        [0.2, -0.4 + 0.045, -0.4 - 0.045].map(|x| LightProbe::Received {
            position: Vec3::new(x, 0.0, 0.0),
            normal: Vec3::Y,
        }),
    );
    let how = MeterSettings {
        bounces: &[0],
        precision: 0.01,
        max_samples: 1 << 18,
    };
    let read = &r.measure_light(&f, &probes, &how).unwrap()[0];
    for l in read {
        println!("éclairement {:.3} ± {:.3}", l.value(), l.error);
    }
    assert!((read[3].value() - 1.0).abs() < 0.01, "plein soleil");
    assert!(
        read[4].value().max(read[5].value()) < 0.05,
        "ombre de la loupe"
    );
    let kept = (1.0 - fresnel(0.0, 1.0, n)).powi(2);
    for (k, h) in [(0, 0.7f32), (2, 1.3)] {
        let side = if h < 1.0 { -1.0 } else { 1.0 };
        let got = h * focal / (1.0 + side * (kept / read[k].value()).sqrt());
        println!("distance focale {got:.4} m, formule {focal:.4} m");
        assert!((got / focal - 1.0).abs() < 0.03);
    }
    assert!(read[1].value() > 10.0 * read[0].value());
}

/// Longueurs d'onde : comme `wave_color` et `ior_at` de `water.wgsl`.
fn colors(l: f32) -> [f32; 3] {
    let lobe = |m: f32, low: f32, high: f32| {
        let t = (l * 1000.0 - m) * if l * 1000.0 < m { low } else { high };
        (-0.5 * t * t).exp()
    };
    let x = 1.056 * lobe(599.8, 0.0264, 0.0323) + 0.362 * lobe(442.0, 0.0624, 0.0374)
        - 0.065 * lobe(501.1, 0.0490, 0.0382);
    let y = 0.821 * lobe(568.8, 0.0213, 0.0247) + 0.286 * lobe(530.9, 0.0613, 0.0322);
    let z = 1.217 * lobe(437.0, 0.0845, 0.0278) + 0.681 * lobe(459.0, 0.0385, 0.0725);
    [
        (3.2406 * x - 1.5372 * y - 0.4986 * z) * 2.341_09,
        (-0.9689 * x + 1.8758 * y + 0.0415 * z) * 2.952_35,
        (0.0557 * x - 0.2040 * y + 1.0570 * z) * 3.108_55,
    ]
}

fn bent(d: Vec3, n: Vec3, eta: f32) -> Vec3 {
    let c = -d.dot(n);
    eta * d + (eta * c - (1.0 - eta * eta * (1.0 - c * c)).sqrt()) * n
}

/// Un prisme de verre ordinaire étale les couleurs comme le disent Snell et les indices mesurés du
/// BK7 (Schott : 1,51432 dans le rouge à 656,3 nm, 1,52238 dans le bleu à 486,1 nm).
#[test]
fn a_prism_spreads_colours_by_the_measured_indices() {
    let Some(mut r) = renderer((32, 32)) else {
        return;
    };
    let ground = r.load_model(&ModelData::plane(8.0, [1.0; 4])).unwrap();
    let side = 0.05;
    let shape = r.load_model(&prism(side, 0.4)).unwrap();
    // Mur vertical face au rayon dévié.
    let wall = 2.0;
    let turned = Mat4::from_rotation_z(PI / 2.0);
    // Le soleil rasant se reflète sous la base et repart dans la même direction que le faisceau : une
    // plaque noire l'arrête.
    let block = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let base = -side * 3f32.sqrt() / 6.0;
    let all = [
        ModelInstance {
            transform: Mat4::from_scale_rotation_translation(
                Vec3::new(side, 0.002, 0.4),
                Quat::IDENTITY,
                Vec3::new(0.0, base - 0.002, 0.0),
            ),
            material: Some(white(0.0)),
            ..ModelInstance::new(block, Mat4::IDENTITY)
        },
        ModelInstance {
            transform: Mat4::from_translation(Vec3::new(wall, 0.0, 0.0)) * turned,
            material: Some(white(0.5)),
            ..ModelInstance::new(ground, Mat4::IDENTITY)
        },
        ModelInstance {
            material: Some(glass(CROWN)),
            ..ModelInstance::new(shape, Mat4::IDENTITY)
        },
    ];
    // Déviation minimale : le rayon traverse le prisme parallèlement à sa base.
    let inside = (CROWN * 0.5).asin();
    let slope = inside - PI / 6.0;
    let d = Vec3::new(slope.cos(), slope.sin(), 0.0);
    let (n1, n2) = (
        Vec3::new(-(PI / 6.0).cos(), 0.5, 0.0),
        Vec3::new((PI / 6.0).cos(), 0.5, 0.0),
    );
    let turn = |n: f32| {
        let out = bent(bent(d, n1, 1.0 / n), -n2, n);
        out.y / out.x
    };
    // Indice à chaque longueur d'onde, par la formule de Sellmeier du fabricant.
    let bk7 = |l: f32| {
        let s = l * l;
        (1.0 + 1.039_612_1 * s / (s - 0.006_000_698_7)
            + 0.231_792_34 * s / (s - 0.020_017_914)
            + 1.010_469_5 * s / (s - 103.560_65))
            .sqrt()
    };
    assert!((bk7(0.6563) - 1.51432).abs() < 2e-5 && (bk7(0.4861) - 1.52238).abs() < 2e-5);
    // Place moyenne de chaque couleur sur le mur, au point de sortie près.
    let mut sums = [[0.0f32; 2]; 3];
    for i in 0..3000 {
        let l = 0.4 + 0.3 * (i as f32 + 0.5) / 3000.0;
        for (sum, c) in sums.iter_mut().zip(colors(l)) {
            sum[0] += c;
            // Le faisceau sort au milieu de la face.
            sum[1] += c * turn(bk7(l)) * (wall - side / 4.0);
        }
    }
    let law = sums.map(|[w, y]| y / w);
    let mut f = frame(&all, camera(Vec3::new(0.0, 0.3, 2.0), Vec3::ZERO), 0.0);
    f.light = sun(d, 1.0);
    let step = 0.006;
    let height = |k: usize| law[1] + ((k % 32) as f32 - 15.5) * step;
    // Six mesures par hauteur, le long du prisme : le grain des photons s'y efface.
    let probes: Vec<LightProbe> = (0..192)
        .map(|k| LightProbe::Received {
            position: Vec3::new(wall, height(k), ((k / 32) as f32 - 2.5) * 0.02),
            normal: Vec3::NEG_X,
        })
        .collect();
    let how = MeterSettings {
        bounces: &[0],
        precision: 0.015,
        max_samples: 1 << 18,
    };
    let read = &r.measure_light(&f, &probes, &how).unwrap()[0];
    // Le soleil qui passe sous le prisme éclaire tout le mur : on le retranche.
    let direct = read[0].color;
    let mut got = [[0.0f32; 2]; 3];
    for (k, l) in read.iter().enumerate() {
        for ((sum, c), d) in got.iter_mut().zip(l.color).zip(direct) {
            sum[0] += c - d;
            sum[1] += (c - d) * height(k);
        }
    }
    let got = got.map(|[w, y]| y / w);
    let (measured, expected) = (got[2] - got[0], law[2] - law[0]);
    println!("du rouge au bleu : {measured:.5} m, loi {expected:.5} m (places {got:?}, {law:?})");
    assert!((measured / expected - 1.0).abs() < 0.05);
}

/// Le soleil arrive au fond moins ce que l'eau réfléchit et absorbe, et des vagues le déplacent sans
/// rien en perdre.
#[test]
fn waves_move_light_without_losing_any() {
    let Some(mut r) = renderer((96, 96)) else {
        return;
    };
    let ground = r.load_model(&ModelData::plane(20.0, [1.0; 4])).unwrap();
    let floor = [ModelInstance {
        transform: Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
        material: Some(white(0.5)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    }];
    let size = Vec2::splat(6.0);
    // Soleil à 40° et eau trouble : Fresnel, Snell et Beer-Lambert.
    let tilt = 40f32.to_radians();
    let murky = [water(Vec3::ZERO, size, 1.0, 0.0, 0.3)];
    let mut f = frame(
        &floor,
        camera(Vec3::new(0.0, -0.1, 0.0), Vec3::new(0.0, -1.0, 0.01)),
        0.0,
    );
    f.light = sun(Vec3::new(tilt.sin(), -tilt.cos(), 0.0), 1.0);
    f.water = &murky;
    let probes: Vec<LightProbe> = (0..64)
        .map(|k| LightProbe::Received {
            position: Vec3::new(
                (k % 8) as f32 * 0.1 - 0.35,
                -1.0,
                (k / 8) as f32 * 0.1 - 0.35,
            ),
            normal: Vec3::Y,
        })
        .collect();
    let how = MeterSettings {
        bounces: &[0],
        precision: 0.02,
        max_samples: 1 << 18,
    };
    let read = &r.measure_light(&f, &probes, &how).unwrap()[0];
    let got = read.iter().map(se_render::ProbeLight::value).sum::<f32>() / 64.0;
    let wet = (tilt.sin() / WATER).asin();
    let law = tilt.cos() * (1.0 - fresnel(tilt, 1.0, WATER)) * (-0.3 / wet.cos()).exp();
    println!("fond d'une eau trouble : {got:.4}, loi {law:.4}");
    assert!((got / law - 1.0).abs() < 0.02);
    f.water = &[];

    // Soleil au zénith, eau pure : chaque pixel couvre la même aire du fond.
    f.light = sun(Vec3::NEG_Y, 1.0);
    let how = PathTraceSettings {
        samples: 1024,
        bounces: 0,
    };
    let floor = [ModelInstance {
        transform: Mat4::from_translation(Vec3::new(0.0, -3.0, 0.0)),
        ..floor[0].clone()
    }];
    f.instances = &floor;
    // Part que le fond renvoie, lue à sec sous un ciel uniforme de 1.
    let mut under_sky = frame(&floor, f.camera, 1.0);
    under_sky.light = sun(Vec3::NEG_Y, 0.0);
    let sky = PathTraceSettings {
        samples: 256,
        bounces: 1,
    };
    let dry = r.render_reference(&under_sky, sky).unwrap();
    let dry = (0..9216)
        .map(|k| dry.hdr.pixel(k % 96, k / 96)[1])
        .sum::<f32>()
        / 9216.0;
    let law = dry / PI * (1.0 - fresnel(0.0, 1.0, WATER));
    for waves in [0.0, 0.25] {
        let pool = [water(Vec3::ZERO, size * 2.0, 3.0, waves, 0.0)];
        let f = Frame3d {
            water: &pool,
            time: 3.0,
            ..f.clone()
        };
        let out = r.render_reference(&f, how).unwrap();
        let mut sum = 0.0;
        let mut squares = 0.0;

        // Par carrés de 8 pixels : le grain des photons s'y efface, pas le dessin des vagues.
        for k in 0..144 {
            let v = (0..64)
                .map(|i| out.hdr.pixel(k % 12 * 8 + i % 8, k / 12 * 8 + i / 8)[1] / 64.0)
                .sum::<f32>();
            sum += v / 144.0;
            squares += v * v / 144.0;
        }
        let contrast = (squares - sum * sum).max(0.0).sqrt() / sum;
        println!("vagues de {waves} m : {sum:.5}, loi {law:.5}, contraste {contrast:.3}");
        save(&format!("fond_{waves}"), &out.image);
        assert!((sum / law - 1.0).abs() < 0.02);
        assert_eq!(contrast > 0.1, waves > 0.0, "contraste {contrast}");
    }
}

/// Verre à boire plein : paroi de 3 mm, fond épais.
fn tumbler() -> ModelData {
    let (out, inside, low, high) = (0.035f32, 0.032f32, 0.012f32, 0.11f32);
    let n = |a: [f32; 2], b: [f32; 2], nr: f32, ny: f32| {
        vec![[a[0], a[1], nr, ny], [b[0], b[1], nr, ny]]
    };
    turned(
        "verre",
        &[
            n([0.0, 0.0], [out, 0.0], 0.0, -1.0),
            n([out, 0.0], [out, high], 1.0, 0.0),
            n([out, high], [inside, high], 0.0, 1.0),
            n([inside, high], [inside, low], -1.0, 0.0),
            n([inside, low], [0.0, low], 0.0, 1.0),
        ],
        64,
    )
}

/// Anneau de métal poli : cylindre creux posé sur la table.
fn ring() -> ModelData {
    let (out, inside, high) = (0.05f32, 0.046f32, 0.03f32);
    let n = |a: [f32; 2], b: [f32; 2], nr: f32, ny: f32| {
        vec![[a[0], a[1], nr, ny], [b[0], b[1], nr, ny]]
    };
    turned(
        "anneau",
        &[
            n([out, 0.0], [out, high], 1.0, 0.0),
            n([out, high], [inside, high], 0.0, 1.0),
            n([inside, high], [inside, 0.0], -1.0, 0.0),
            n([inside, 0.0], [out, 0.0], 0.0, -1.0),
        ],
        96,
    )
}

fn mean_light(image: &ImageData) -> f32 {
    let sum: u32 = image.rgba().chunks(4).map(|p| u32::from(p[1])).sum();
    sum as f32 / (255 * image.width() * image.height()) as f32
}

/// En temps réel, piscine, verre plein, bague et prisme restent à moins de 10 % de la référence.
fn close_to_the_reference(name: &str) {
    let Some(mut r) = renderer((320, 180)) else {
        return;
    };
    let table = r.load_model(&ModelData::plane(8.0, [1.0; 4])).unwrap();
    let mut all = vec![ModelInstance {
        material: Some(white(0.5)),
        ..ModelInstance::new(table, Mat4::IDENTITY)
    }];
    let mut pools = Vec::new();
    let mut toward = Vec3::new(0.6, -0.8, 0.2);
    let mut view = camera(Vec3::new(0.05, 0.28, 0.3), Vec3::new(0.05, 0.02, 0.0));
    match name {
        "piscine" => {
            all[0].transform = Mat4::from_translation(Vec3::new(0.0, -2.5, 0.0));
            let block = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
            for (x, z) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                all.push(ModelInstance {
                    transform: Mat4::from_translation(Vec3::new(x * 4.1, -1.2, z * 4.1))
                        * Mat4::from_scale(Vec3::new(
                            if x == 0.0 { 8.4 } else { 0.2 },
                            2.8,
                            if z == 0.0 { 8.4 } else { 0.2 },
                        )),
                    material: Some(white(0.5)),
                    ..ModelInstance::new(block, Mat4::IDENTITY)
                });
            }
            pools.push(water(Vec3::ZERO, Vec2::splat(8.0), 2.5, 0.25, 0.1));
            view = camera(Vec3::new(0.0, -0.6, 3.0), Vec3::new(0.0, -2.0, 0.0));
            toward = Vec3::new(0.3, -0.9, 0.1);
        }
        "verre" => {
            let shape = r.load_model(&tumbler()).unwrap();
            all.push(ModelInstance {
                material: Some(glass(CROWN)),
                ..ModelInstance::new(shape, Mat4::from_translation(Vec3::Y * 5e-4))
            });
        }
        "anneau" => {
            let shape = r.load_model(&ring()).unwrap();
            all.push(ModelInstance {
                material: Some(MaterialOverride {
                    base_color: [1.0, 0.77, 0.34, 1.0],
                    metallic: 1.0,
                    roughness: 0.05,
                    ..MaterialOverride::default()
                }),
                ..ModelInstance::new(shape, Mat4::from_translation(Vec3::Y * 5e-4))
            });
        }
        _ => {
            let shape = r.load_model(&prism(0.05, 0.12)).unwrap();
            all.push(ModelInstance {
                material: Some(glass(CROWN)),
                ..ModelInstance::new(shape, Mat4::from_translation(Vec3::Y * 0.06))
            });
        }
    }
    // Ciel de midi : environ 15 % de la lumière du soleil.
    let sky = 0.07;
    let mut f = frame(&all, view, f64::from(sky));
    f.light = sun(toward, 1.5);
    f.light.ambient = Vec3::splat(sky);
    f.light.shadows = true;
    f.ray_traced_shadows = true;
    f.water = &pools;
    f.time = 3.0;
    f.post.ray_tracing.shadow_softness = 0.53;
    let how = PathTraceSettings {
        samples: 512,
        bounces: 8,
    };
    for quality in [Quality::High, Quality::Ultra] {
        f.post.ray_tracing.path_lighting = quality == Quality::Ultra;
        let report = r
            .compare_with_reference(&f, how, CompareSettings::default())
            .unwrap();
        let c = &report.comparison;
        assert!(mean_light(&report.realtime) > 0.02, "{name} : image noire");
        println!(
            "{name} {quality:?} : écart {:.3}, 95 % sous {:.3}, lumière ×{:.3}",
            c.mean, c.p95, c.luminance_ratio
        );
        save(&format!("{name}_{quality:?}"), &report.realtime);
        save(&format!("{name}_{quality:?}_ecart"), &c.heatmap);
        save(&format!("{name}_reference"), &report.reference.image);
        assert!(c.mean < 0.10, "{name} {quality:?} : {}", c.mean);
    }
}

#[test]
fn a_pool_in_real_time_follows_the_reference() {
    close_to_the_reference("piscine");
}

#[test]
fn a_glass_in_real_time_follows_the_reference() {
    close_to_the_reference("verre");
}

#[test]
fn a_ring_in_real_time_follows_the_reference() {
    close_to_the_reference("anneau");
}

#[test]
fn a_prism_in_real_time_follows_the_reference() {
    close_to_the_reference("prisme");
}

/// Sans ray tracing, l'eau dessine elle-même la lumière qui danse au fond, sans en ajouter ni en
/// retirer plus d'un dixième ; en eau trouble, des rayons se voient.
#[test]
fn without_rays_the_pool_still_dances() {
    let mut r = OffscreenRenderer::new(320, 180).unwrap();
    let ground = r.load_model(&ModelData::plane(20.0, [1.0; 4])).unwrap();
    let floor = [ModelInstance {
        transform: Mat4::from_translation(Vec3::new(0.0, -2.5, 0.0)),
        material: Some(white(0.5)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    }];
    let mut look = |name: &str, sigma: f32, waves: f32, on: bool, view: Camera3d| {
        let mut pool = [water(Vec3::ZERO, Vec2::splat(12.0), 2.5, waves, sigma)];
        if sigma > 0.2 {
            pool[0].look = LiquidLook::new(
                WATER,
                |d| [(-d * sigma).exp(); 3],
                |d| [0.3 * (1.0 - (-d * sigma).exp()); 3],
                None,
            );
        }
        let mut f = frame(&floor, view, 0.07);
        f.light = sun(Vec3::new(0.3, -0.9, 0.1), 1.5);
        f.light.ambient = Vec3::splat(0.07);
        f.water = &pool;
        f.time = 3.0;
        f.post.ray_tracing.enabled = false;
        f.post.ray_tracing.caustics = on;
        let image = r.render_3d(&f).unwrap();
        save(&format!("repli_{name}"), &image);
        // Par carrés de 8 pixels, au milieu de l'image.
        let v: Vec<f32> = (0..200)
            .map(|k| {
                (0..64)
                    .map(|i| {
                        let (x, y) = (80 + k % 20 * 8 + i % 8, 80 + k / 20 * 8 + i / 8);
                        let g = f32::from(image.rgba()[((y * 320 + x) * 4 + 1) as usize]) / 255.0;
                        g.powf(2.2) / 64.0
                    })
                    .sum::<f32>()
            })
            .collect();
        let mean = v.iter().sum::<f32>() / 200.0;
        let spread = v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / 200.0;
        println!("{name} : {mean:.4}, contraste {:.3}", spread.sqrt() / mean);
        (mean, spread.sqrt() / mean)
    };
    let above = camera(Vec3::new(0.0, 3.0, 4.0), Vec3::new(0.0, -2.5, -0.5));
    let below = camera(Vec3::new(0.0, -0.8, 4.0), Vec3::new(0.0, -2.2, 0.0));
    for (name, view) in [("dessus", above), ("dessous", below)] {
        let plain = look(&format!("{name}_sans"), 0.05, 0.25, false, view);
        let dancing = look(name, 0.05, 0.25, true, view);
        assert!((dancing.0 / plain.0 - 1.0).abs() < 0.1, "{name}");
        assert!(dancing.1 > plain.1 + 0.01, "{name}");
        // Une eau calme ne danse pas.
        let calm = look(&format!("{name}_calme"), 0.05, 0.0, true, view);
        let still = look(&format!("{name}_calme_sans"), 0.05, 0.0, false, view);
        assert!((calm.0 - still.0).abs() < 1e-4, "{name}");
    }
    let up = camera(Vec3::new(0.0, -2.0, 4.0), Vec3::new(-0.8, -0.8, 0.0));
    look("trouble", 0.4, 0.25, true, up);
}
