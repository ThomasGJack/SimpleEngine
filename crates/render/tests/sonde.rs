//! Sonde de réflexion posée d'office (scène sans `ReflectionProbe`) : sur un terrain vallonné,
//! elle reste au-dessus du sol. Dessous, elle ne voyait que le ciel à travers le terrain, et les
//! reflets devenaient bien trop clairs.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, DirectionalLight, Frame3d, ImageData, MaterialOverride, ModelData,
    ModelInstance, OffscreenRenderer, PostSettings, Quality, ReflectionProbe,
};

const SIZE: u32 = 256;

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(SIZE, SIZE) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

/// Hauteur du terrain : une colline de 12 m au milieu d'une plaine.
fn height(x: f32, z: f32) -> f32 {
    12.0 * (-(x * x + z * z) / 1500.0).exp()
}

fn terrain() -> ModelData {
    let mut model = ModelData::plane(200.0, [0.12, 0.2, 0.06, 1.0]);
    let n = 80u32;
    let mesh = &mut model.meshes[0];
    let first = mesh.vertices[0];
    mesh.vertices.clear();
    mesh.indices.clear();
    for i in 0..(n + 1) * (n + 1) {
        let x = (i % (n + 1)) as f32 * 2.5 - 100.0;
        let z = (i / (n + 1)) as f32 * 2.5 - 100.0;
        let (dx, dz) = (
            height(x + 0.5, z) - height(x - 0.5, z),
            height(x, z + 0.5) - height(x, z - 0.5),
        );
        let mut v = first;
        v.position = [x, height(x, z), z];
        v.normal = Vec3::new(-dx, 1.0, -dz).normalize().to_array();
        mesh.vertices.push(v);
    }
    for z in 0..n {
        for x in 0..n {
            let i = z * (n + 1) + x;
            mesh.indices
                .extend([i, i + n + 1, i + 1, i + 1, i + n + 1, i + n + 2]);
        }
    }
    model
}

/// Écart moyen (0..255) entre deux images, et luminosité moyenne de la première.
fn compare(a: &ImageData, b: &ImageData) -> (f32, f32) {
    let n = a.rgba().len() as f32;
    let gap: f32 = (a.rgba().iter().zip(b.rgba()))
        .map(|(a, b)| (f32::from(*a) - f32::from(*b)).abs())
        .sum();
    let light: f32 = a.rgba().iter().map(|a| f32::from(*a)).sum();
    (gap / n, light / n)
}

#[test]
fn the_default_probe_stays_above_a_hilly_ground() {
    let Some(mut r) = renderer() else { return };
    let ground = r.load_model(&terrain()).unwrap();
    let ball = r.load_model(&ModelData::sphere(1.0, [1.0; 4])).unwrap();
    let place = Vec3::new(40.0, height(40.0, 0.0) + 2.0, 0.0);
    let chrome = MaterialOverride {
        metallic: 1.0,
        roughness: 0.05,
        base_color: [0.9, 0.9, 0.9, 1.0],
        ..MaterialOverride::default()
    };
    let instances = [
        ModelInstance::new(ground, Mat4::IDENTITY),
        ModelInstance {
            material: Some(chrome),
            ..ModelInstance::new(
                ball,
                Mat4::from_translation(place) * Mat4::from_scale(Vec3::splat(4.0)),
            )
        },
    ];
    let mut post = PostSettings::preset(Quality::Medium);
    post.exposure.auto = false;
    post.anti_aliasing = AntiAliasing::None;
    post.lueur.enabled = false;
    post.ssr.enabled = false;
    assert!(post.reflections.enabled);
    let mut shot = |name: &str, probe: Option<Vec3>| {
        let camera = Camera3d::look_at(place + Vec3::new(0.0, 0.5, 7.0), place);
        let frame = Frame3d {
            post: post.clone(),
            clear_color: [0.6, 0.75, 0.95, 1.0],
            reflection_probe: probe.map(|position| ReflectionProbe { position }),
            ..Frame3d::new(camera, &instances)
        };
        let image = r.render_3d(&frame).unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            let path = std::path::Path::new(&dir).join(format!("sonde_{name}.png"));
            std::fs::write(path, image.to_png().unwrap()).unwrap();
        }
        image
    };
    let top = height(0.0, 0.0);
    let expected = shot("au_dessus", Some(Vec3::new(0.0, top + 1.5, 0.0)));
    let buried = shot("enterree", Some(Vec3::new(0.0, 1.5, 0.0)));
    let default = shot("d_office", None);
    let (wrong, too_bright) = compare(&buried, &expected);
    let (gap, light) = compare(&default, &expected);
    println!(
        "écart à la sonde bien placée : {gap:.2} (enterrée : {wrong:.2}), luminosité {light:.1} \
         (enterrée : {too_bright:.1})"
    );
    assert!(wrong > 3.0, "l'essai ne montre plus le défaut : {wrong}");
    assert!(gap < 0.5, "la sonde posée d'office est mal placée : {gap}");
}

/// Les faces d'une sonde sont des images en miroir : prises sans précaution, elles éclairaient chaque
/// surface par derrière, et un sol en plein soleil était noir dans le chrome.
#[test]
fn a_sunlit_floor_stays_sunlit_in_a_mirror() {
    let Some(mut r) = renderer() else { return };
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let ball = r.load_model(&ModelData::sphere(1.0, [1.0; 4])).unwrap();
    let chrome = MaterialOverride {
        metallic: 1.0,
        roughness: 0.05,
        base_color: [1.0; 4],
        ..MaterialOverride::default()
    };
    let instances = [
        ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::NEG_Y) * Mat4::from_scale(Vec3::new(80.0, 2.0, 80.0)),
        ),
        ModelInstance {
            material: Some(chrome),
            ..ModelInstance::new(
                ball,
                Mat4::from_translation(Vec3::new(3.0, 1.5, 0.0))
                    * Mat4::from_scale(Vec3::splat(2.0)),
            )
        },
    ];
    let mut post = PostSettings::preset(Quality::Medium);
    post.exposure.auto = false;
    post.anti_aliasing = AntiAliasing::None;
    post.lueur.enabled = false;
    post.ssr.enabled = false;
    post.ssao.enabled = false;
    let at = Vec3::new(3.0, 1.5, 0.0);
    let frame = Frame3d {
        post,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        light: DirectionalLight {
            direction: Vec3::new(0.2, -1.0, -0.1),
            color: Vec3::ONE,
            intensity: 1.0,
            ambient: Vec3::splat(0.02),
            shadows: false,
        },
        reflection_probe: Some(ReflectionProbe {
            position: Vec3::new(0.0, 2.0, 0.0),
        }),
        ..Frame3d::new(Camera3d::look_at(at + Vec3::Z * 5.0, at), &instances)
    };
    let image = r.render_3d(&frame).unwrap();
    let green = |x: u32, y: u32| f32::from(image.rgba()[((y * SIZE + x) * 4 + 1) as usize]);
    // Sous le milieu de la boule, le sol reflété ; en bas de l'image, le sol lui-même.
    let (mirrored, floor) = (green(SIZE / 2, SIZE / 2 + 20), green(8, SIZE - 8));
    assert!(floor > 60.0, "sol mal éclairé : {floor}");
    assert!(
        mirrored > 0.8 * floor,
        "sol au soleil : {floor}, dans le chrome : {mirrored}"
    );
}

/// Une sonde lue comme si tout était très loin montrait au pied d'un mur la fenêtre vue du milieu de
/// la pièce.
#[test]
fn a_floor_reflects_what_is_really_in_front_of_it() {
    let Some(mut r) = renderer() else { return };
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.02, 0.02, 0.02, 1.0]))
        .unwrap();
    let block = |at: [f32; 3], size: [f32; 3], material: MaterialOverride| ModelInstance {
        material: Some(material),
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::from(at)) * Mat4::from_scale(Vec3::from(size)),
        )
    };
    let dark = MaterialOverride {
        base_color: [0.02, 0.02, 0.02, 1.0],
        roughness: 1.0,
        ..MaterialOverride::default()
    };
    let shiny = |roughness: f32| MaterialOverride {
        base_color: [1.0; 4],
        metallic: 1.0,
        roughness,
        ..MaterialOverride::default()
    };
    let window = MaterialOverride {
        emissive: [2.0; 3],
        ..dark
    };
    let room = |roughness: f32| {
        [
            block([0.0, -0.1, 0.0], [8.0, 0.2, 8.0], shiny(roughness)),
            block([0.0, 2.0, -4.1], [8.0, 4.0, 0.2], dark),
            block([0.0, 2.4, -3.99], [3.0, 0.8, 0.04], window),
        ]
    };
    let mut post = PostSettings::preset(Quality::Medium);
    post.exposure.auto = false;
    post.anti_aliasing = AntiAliasing::None;
    post.lueur.enabled = false;
    post.ssr.enabled = false;
    post.bloom.enabled = false;
    let eye = Vec3::new(0.0, 1.5, 3.0);
    let camera = Camera3d::look_at(eye, Vec3::new(0.0, 0.3, -1.5));
    // Un sol satiné étale son reflet : un peu de la fenêtre arrive jusqu'au mur, jamais la fenêtre
    // entière.
    for (roughness, least, most) in [(0.03, 150.0, 0.25), (0.4, 100.0, 0.55)] {
        let instances = room(roughness);
        let frame = Frame3d {
            post: post.clone(),
            clear_color: [0.0, 0.0, 0.0, 1.0],
            light: DirectionalLight {
                intensity: 0.0,
                ambient: Vec3::ZERO,
                ..DirectionalLight::default()
            },
            reflection_probe: Some(ReflectionProbe {
                position: Vec3::new(0.0, 1.5, 0.0),
            }),
            ..Frame3d::new(camera, &instances)
        };
        let image = r.render_3d(&frame).unwrap();
        let forward = (camera.target - camera.position).normalize();
        let up = Vec3::X.cross(forward);
        let scale = 0.5 * SIZE as f32 / (0.5 * camera.fov_y).tan();
        // Luminosité du sol à la distance `z`, au milieu de l'image.
        let floor = |z: f32| {
            let to = Vec3::new(0.0, 0.0, z) - eye;
            let y = 0.5 * SIZE as f32 - scale * to.dot(up) / to.dot(forward);
            f32::from(image.rgba()[((y as u32 * SIZE + SIZE / 2) * 4 + 1) as usize])
        };
        let (foot, facing) = (floor(-3.5), floor(0.31));
        assert!(
            facing > least,
            "rugosité {roughness}, la fenêtre manque dans le reflet : {facing}"
        );
        assert!(
            foot < most * facing,
            "rugosité {roughness}, le pied du mur reflète la fenêtre : {foot} pour {facing}"
        );
    }
}
