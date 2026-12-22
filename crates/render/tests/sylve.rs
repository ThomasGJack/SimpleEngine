//! Maille Sylve (phase 73) sur GPU réel : forêt d'un million d'arbres en vraie géométrie,
//! vent, ombres du soleil, volume au loin.
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR` : captures.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;

use glam::Mat4;
use glam::{Vec2, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, MailleInstance, MailleMesh, MailleSettings, ModelData, ModelId,
    ModelInstance, OffscreenRenderer, PostSettings, Sky, TreeSettings, tree_mesh,
};

fn renderer(w: u32, h: u32) -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(w, h) {
        Ok(r) => Some(r),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

fn tree() -> Arc<MailleMesh> {
    let mesh = tree_mesh(&TreeSettings::default());
    Arc::new(MailleMesh::from_lod_mesh_with_volume(&mesh, "feuillu").unwrap())
}

/// Réglages des forêts (ceux du client pour un `ScatterField` Maille).
fn forest_settings(mesh: &MailleMesh, shadows: bool) -> MailleSettings {
    MailleSettings {
        visible_capacity: 1 << 21,
        wind: 0.04,
        wind_height: (mesh.bounds.0.y + mesh.bounds.1).max(0.5),
        volume_radius: 4.0,
        double_sided: true,
        shadows,
        ..MailleSettings::default()
    }
}

/// Forêt `n × n`, un arbre tous les `step` mètres (jitter déterministe), avec une clairière
/// de `clearing` mètres de rayon au centre.
fn forest(n: u32, step: f32, clearing: f32) -> Vec<MailleInstance> {
    let half = (n as f32 - 1.0) * step * 0.5;
    (0..n * n)
        .filter_map(|i| {
            let h = i.wrapping_mul(2_654_435_761);
            let jx = (h & 0xff) as f32 / 255.0 - 0.5;
            let jz = ((h >> 8) & 0xff) as f32 / 255.0 - 0.5;
            let (x, z) = (
                (i % n) as f32 * step - half + jx * step * 0.6,
                (i / n) as f32 * step - half + jz * step * 0.6,
            );
            (Vec2::new(x, z).length() >= clearing).then(|| {
                MailleInstance::new(
                    Vec3::new(x, 0.0, z),
                    (h >> 16) as f32 * 0.001,
                    0.8 + ((h >> 24) & 0xff) as f32 / 255.0 * 0.5,
                )
            })
        })
        .collect()
}

/// Vue depuis une clairière, à hauteur d'homme, vers la lisière.
fn frame(time: f32, ground: &[ModelInstance]) -> Frame3d<'_> {
    let mut f = Frame3d::new(
        Camera3d {
            far: 6000.0,
            ..Camera3d::look_at(Vec3::new(0.0, 1.7, 8.0), Vec3::new(0.0, 3.0, -30.0))
        },
        ground,
    );
    let sky = Sky {
        sun_direction: Vec3::new(-0.5, -0.6, -0.3).normalize(),
        wind: Vec2::new(6.0, 2.0),
        time,
        ..Sky::default()
    };
    f.light = sky.light();
    f.sky = Some(sky);
    f.post = PostSettings::off();
    f
}

/// Sol de 10 km.
fn ground(gpu: &se_render::GpuContext, r3: &mut se_render::Renderer3d) -> Vec<ModelInstance> {
    let id: ModelId = r3
        .load_model(gpu, &ModelData::plane(10_000.0, [0.3, 0.35, 0.2, 1.0]))
        .unwrap();
    vec![ModelInstance::new(id, Mat4::IDENTITY)]
}

fn mean_diff(a: &ImageData, b: &ImageData) -> f64 {
    let sum: u64 = a
        .rgba()
        .iter()
        .zip(b.rgba())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    sum as f64 / a.rgba().len() as f64
}

fn foliage_pixels(image: &ImageData) -> usize {
    image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[1] > p[2] + 4)
        .count()
}

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).ok();
        std::fs::write(format!("{dir}/{name}"), image.to_png().unwrap()).ok();
    }
}

#[test]
fn million_trees_with_wind_shadows_and_volume() {
    let Some(mut r) = renderer(480, 270) else {
        return;
    };
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    if !r3.maille().is_supported() {
        eprintln!("Maille indisponible sur ce GPU : test ignoré");
        return;
    }
    let ground = ground(gpu, r3);
    let mesh = tree();
    let per_tree = mesh.triangle_count();
    let trees = forest(1001, 4.0, 14.0);
    assert!(trees.len() >= 1_000_000, "{}", trees.len());
    let id = r3
        .maille_mut()
        .add_model(
            gpu,
            mesh.clone(),
            trees.clone(),
            forest_settings(&mesh, true),
        )
        .unwrap();

    // Images continues : la pyramide de profondeur de l'image précédente écarte les arbres
    // cachés ; une image isolée repart de zéro et les dessine tous (phase 105).
    let mut calm = frame(0.0, &ground);
    calm.continuous = true;
    for _ in 0..6 {
        r.render_3d(&calm).unwrap();
    }
    let start = Instant::now();
    let still = r.render_3d(&calm).unwrap();
    eprintln!("image : {:?}", start.elapsed());
    save("sylve_foret.png", &still);
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    let stats = r3.maille().read_frame_stats(gpu).unwrap();
    eprintln!("{per_tree} triangles par arbre, {stats:?}");
    assert!(!stats.overflow, "{stats:?}");
    assert!(stats.scene_triangles >= per_tree as u64 * 1_000_000);
    // Volume au loin + arbres cachés éliminés : quelques millions de triangles au plus.
    assert!(stats.drawn_triangles < 10_000_000, "{stats:?}");
    assert!(foliage_pixels(&still) > 480 * 270 / 5, "forêt absente");

    // Le vent anime toute la forêt : deux instants différents donnent deux images.
    let mut gust = frame(1.3, &ground);
    gust.continuous = true;
    for _ in 0..2 {
        r.render_3d(&gust).unwrap();
    }
    let windy = r.render_3d(&gust).unwrap();
    save("sylve_vent.png", &windy);
    let wind = mean_diff(&still, &windy);

    // Ombres : sans elles, la forêt est plus claire.
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    r3.maille_mut().remove_model(id);
    r3.maille_mut()
        .add_model(gpu, mesh.clone(), trees, forest_settings(&mesh, false))
        .unwrap();
    for _ in 0..6 {
        r.render_3d(&calm).unwrap();
    }
    let unshadowed = r.render_3d(&calm).unwrap();
    save("sylve_sans_ombre.png", &unshadowed);
    let shadow = mean_diff(&still, &unshadowed);
    eprintln!("écart vent {wind:.3}, écart ombres {shadow:.3}");
    assert!(wind > 0.5, "le vent ne bouge rien : {wind}");
    assert!(
        shadow > 0.5,
        "les arbres ne projettent pas d'ombre : {shadow}"
    );
}

#[test]
fn far_trees_use_the_volume_level() {
    let Some(mut r) = renderer(256, 144) else {
        return;
    };
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    if !r3.maille().is_supported() {
        return;
    }
    let mesh = tree();
    let mut settings = forest_settings(&mesh, false);
    settings.streaming = false;
    r3.maille_mut()
        .add_model(gpu, mesh, forest(20, 6.0, 0.0), settings)
        .unwrap();
    // Forêt vue à 3 km : chaque arbre fait moins de 4 px, il ne reste que les volumes.
    let mut far = frame(0.0, &[]);
    far.camera = Camera3d {
        far: 8000.0,
        ..Camera3d::look_at(Vec3::new(0.0, 300.0, 3000.0), Vec3::ZERO)
    };
    r.render_3d(&far).unwrap();
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    let stats = r3.maille().read_frame_stats(gpu).unwrap();
    eprintln!("{stats:?}");
    assert!(stats.drawn_triangles > 0, "{stats:?}");
    assert!(stats.drawn_triangles <= 400 * 8, "{stats:?}");
}
