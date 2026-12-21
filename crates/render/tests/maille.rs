//! Maille (phase 72) sur GPU réel : parcours hiérarchique, rastérisation logicielle, LOD
//! continu, streaming des niveaux, scène de 500 millions de triangles.
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR` : captures.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use se_render::{
    Camera3d, Frame3d, ImageData, MailleInstance, MailleMesh, MailleSettings, OffscreenRenderer,
    PostSettings, rock_mesh,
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

fn rock(subdivisions: u32) -> Arc<MailleMesh> {
    Arc::new(MailleMesh::from_lod_mesh(&rock_mesh(subdivisions, 3), "rocher").unwrap())
}

/// Grille `n × n` de rochers espacés de `step` mètres.
fn grid(n: u32, step: f32) -> Vec<MailleInstance> {
    let half = (n as f32 - 1.0) * step * 0.5;
    (0..n * n)
        .map(|i| {
            let (x, z) = ((i % n) as f32 * step - half, (i / n) as f32 * step - half);
            MailleInstance::new(
                Vec3::new(x, 1.0, z),
                i as f32 * 0.7,
                1.0 + (i % 5) as f32 * 0.1,
            )
        })
        .collect()
}

fn frame(eye: Vec3, target: Vec3) -> Frame3d<'static> {
    let mut f = Frame3d::new(
        Camera3d {
            far: 4000.0,
            ..Camera3d::look_at(eye, target)
        },
        &[],
    );
    f.post = PostSettings::off();
    f
}

fn rock_pixels(image: &ImageData) -> usize {
    // Fond bleu ciel : un rocher est gris-brun (rouge ≥ bleu).
    image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] + 4 >= p[2])
        .count()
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

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).ok();
        std::fs::write(format!("{dir}/{name}"), image.to_png().unwrap()).ok();
    }
}

/// Rend quelques images (le streaming ajoute un niveau par image) puis la dernière.
fn settle(r: &mut OffscreenRenderer, f: &Frame3d<'_>, frames: usize) -> ImageData {
    for _ in 0..frames {
        r.render_3d(f).unwrap();
    }
    r.render_3d(f).unwrap()
}

#[test]
fn clusters_are_culled_and_split_between_hardware_and_software() {
    let Some(mut r) = renderer(640, 360) else {
        return;
    };
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    if !r3.maille().is_supported() {
        eprintln!("Maille indisponible sur ce GPU : test ignoré");
        return;
    }
    r3.maille_mut()
        .add_model(gpu, rock(5), grid(10, 6.0), MailleSettings::default())
        .unwrap();
    // Premier rocher à 4 m : gros clusters en matériel, rochers du fond en logiciel.
    let f = frame(Vec3::new(1.0, 2.5, 31.0), Vec3::new(0.0, 0.0, 0.0));
    let image = settle(&mut r, &f, 8);
    save("maille_rochers.png", &image);
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    let stats = r3.maille().read_frame_stats(gpu).unwrap();
    eprintln!("{stats:?}");
    assert!(rock_pixels(&image) > 640 * 360 / 10, "rochers absents");
    assert!(!stats.overflow);
    assert!(
        stats.hardware_clusters > 0 && stats.software_clusters > 0,
        "{stats:?}"
    );
    assert!(
        stats.drawn_triangles * 2 < stats.scene_triangles,
        "LOD + culling : {stats:?}"
    );
    // Regarder ailleurs : tout est éliminé par le cône de vue.
    let away = frame(Vec3::new(0.0, 6.0, 40.0), Vec3::new(0.0, 6.0, 100.0));
    r.render_3d(&away).unwrap();
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    let stats = r3.maille().read_frame_stats(gpu).unwrap();
    assert_eq!(stats.drawn_triangles, 0, "{stats:?}");
}

#[test]
fn software_raster_matches_hardware_and_lod_has_no_visible_jump() {
    let Some(mut r) = renderer(320, 180) else {
        return;
    };
    let f = frame(Vec3::new(3.0, 5.0, 30.0), Vec3::new(0.0, 0.0, 0.0));
    let mut shots = Vec::new();
    // (seuil en pixels, rayon logiciel) : référence complète en matériel, LOD 1 px en matériel,
    // LOD 1 px avec rastérisation logicielle.
    for (threshold, software) in [(0.05, 0.0), (1.0, 0.0), (1.0, 10.0)] {
        let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
        if !r3.maille().is_supported() {
            return;
        }
        for id in r3.maille().model_ids() {
            r3.maille_mut().remove_model(id);
        }
        let settings = MailleSettings {
            threshold,
            software_radius: software,
            streaming: false,
            ..MailleSettings::default()
        };
        r3.maille_mut()
            .add_model(gpu, rock(5), grid(6, 6.0), settings)
            .unwrap();
        shots.push(settle(&mut r, &f, 1));
    }
    save("maille_reference.png", &shots[0]);
    save("maille_lod.png", &shots[1]);
    save("maille_logiciel.png", &shots[2]);
    let lod = mean_diff(&shots[0], &shots[1]);
    let sw = mean_diff(&shots[1], &shots[2]);
    eprintln!("écart LOD {lod:.3}, écart logiciel {sw:.3}");
    assert!(lod < 1.5, "LOD 1 px trop visible : {lod}");
    assert!(sw < 2.0, "rastérisation logicielle ≠ matérielle : {sw}");
}

#[test]
fn streaming_loads_fine_levels_only_when_close() {
    let Some(mut r) = renderer(256, 144) else {
        return;
    };
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    if !r3.maille().is_supported() {
        return;
    }
    let mesh = rock(6);
    let top = mesh.top_level();
    r3.maille_mut()
        .add_model(
            gpu,
            mesh,
            vec![MailleInstance::new(Vec3::ZERO, 0.0, 1.0)],
            MailleSettings::default(),
        )
        .unwrap();
    let far = frame(Vec3::new(0.0, 0.0, 800.0), Vec3::ZERO);
    settle(&mut r, &far, 12);
    let far_stats = r.renderer_3d().unwrap().maille().stats();
    let near = frame(Vec3::new(0.0, 0.0, 2.5), Vec3::ZERO);
    let image = settle(&mut r, &near, 12);
    let near_stats = r.renderer_3d().unwrap().maille().stats();
    eprintln!("loin {far_stats:?}\nprès {near_stats:?}");
    assert!(far_stats.resident_levels[0] > 0 && far_stats.resident_levels[0] <= top);
    assert_eq!(near_stats.resident_levels[0], 0);
    assert!(near_stats.resident_bytes > far_stats.resident_bytes * 4);
    assert!(rock_pixels(&image) > 256 * 144 / 4);
    // On repart : les niveaux fins sont libérés.
    settle(&mut r, &far, 12);
    let back = r.renderer_3d().unwrap().maille().stats();
    assert!(back.resident_bytes < near_stats.resident_bytes);
}

/// Critère de la phase : 500 millions de triangles. Le temps d'image est mesuré ici sur le GPU
/// de la machine (lavapipe en CI : pas de 60 FPS attendu) ; la mesure de référence se fait
/// avec `cargo run --release -p se_render --example maille`.
#[test]
fn half_a_billion_triangles_scene() {
    let Some(mut r) = renderer(640, 360) else {
        return;
    };
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    if !r3.maille().is_supported() {
        return;
    }
    let mesh = rock(6);
    let per = mesh.triangle_count() as u64;
    let n = 80; // 6400 rochers × 81 920 triangles = 524 millions
    r3.maille_mut()
        .add_model(gpu, mesh, grid(n, 5.0), MailleSettings::default())
        .unwrap();
    let f = frame(Vec3::new(0.0, 14.0, 230.0), Vec3::new(0.0, 0.0, 0.0));
    settle(&mut r, &f, 8);
    let start = Instant::now();
    let image = r.render_3d(&f).unwrap();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    save("maille_500_millions.png", &image);
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    let stats = r3.maille().read_frame_stats(gpu).unwrap();
    eprintln!("{ms:.1} ms ; {stats:?}");
    assert!(stats.scene_triangles >= 500_000_000);
    assert_eq!(stats.scene_triangles, per * u64::from(n * n));
    assert!(!stats.overflow, "{stats:?}");
    // Le coût suit les pixels, pas la scène : quelques millions de triangles au plus.
    assert!(stats.drawn_triangles < 8_000_000, "{stats:?}");
    assert!(rock_pixels(&image) > 640 * 360 / 5);
}
