//! Phase 33 : 1000 personnages animés par le chemin foule, rendus sur un vrai GPU (lavapipe
//! en CI). Vérifie qu'aucune pose n'est calculée sur le CPU, que le nombre d'appels de dessin
//! reste petit, et mesure le temps CPU d'une image.
//!
//! `SE_SHOT_DIR=dossier` enregistre `foule.png` et `foule_lod.png` (couleurs de débogage).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Instant;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, CrowdAgent, CrowdConfig, Frame3d, ModelData, ModelInstance, OffscreenRenderer,
    Skeleton,
};

fn models() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models")
}

fn load(name: &str) -> ModelData {
    ModelData::from_glb_file(models().join(name)).unwrap()
}

#[test]
fn thousand_animated_characters_without_cpu_poses() {
    let Ok(mut renderer) = OffscreenRenderer::new(1280, 720) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let parts = [load("chapeau.glb"), load("sac.glb")];
    let lods: Vec<ModelData> = (0..3)
        .map(|i| {
            load(&format!("personnage_lod{i}.glb"))
                .merge_parts(&parts)
                .unwrap()
        })
        .collect();
    let ground = renderer
        .load_model(&ModelData::plane(200.0, [0.25, 0.45, 0.2, 1.0]))
        .unwrap();
    let (gpu, three) = renderer.gpu_and_3d().unwrap();
    let begin = Instant::now();
    let model = three.load_crowd_model(gpu, "personnage", &lods).unwrap();
    println!(
        "chargement (texture d'animation + atlas d'imposteurs) : {:?}",
        begin.elapsed()
    );
    let crowd = three.crowd().unwrap();
    let walk = crowd.clip_index(model, "marche").unwrap();
    let triangles = crowd.lod_triangles(model).unwrap();
    println!("triangles par LOD (avec chapeau et sac) : {triangles:?}");
    assert!(triangles[0] > triangles[1] && triangles[1] > triangles[2]);
    assert!(
        crowd
            .clip_index(model, "danse")
            .unwrap_err()
            .to_string()
            .contains("marche")
    );

    let mut agents = Vec::with_capacity(1000);
    for i in 0..1000u64 {
        let (x, z) = ((i % 40) as f32, (i / 40) as f32);
        let position = Vec3::new((x - 19.5) * 1.7, 0.0, 8.0 - z * 3.6);
        let mut agent = CrowdAgent::new(
            model,
            i + 1,
            Mat4::from_rotation_translation(Quat::from_rotation_y(i as f32 * 0.7), position),
        );
        agent.clip = Some(walk);
        agent.time = i as f32 * 0.137;
        // Quelques amis à mi-distance et au loin : LOD 0 quand même.
        agent.priority = matches!(i, 410 | 415 | 905);
        agents.push(agent);
    }
    let instances = [ModelInstance::new(ground, Mat4::IDENTITY)];
    let camera = Camera3d {
        far: 300.0,
        ..Camera3d::look_at(Vec3::new(0.0, 7.0, 17.0), Vec3::new(0.0, 0.0, -25.0))
    };
    let frame = Frame3d {
        crowd: &agents,
        ..Frame3d::new(camera, &instances)
    };

    let poses_before = Skeleton::cpu_pose_samples();
    let mut times = Vec::new();
    let mut image = None;
    for _ in 0..3 {
        let t = Instant::now();
        image = Some(renderer.render_3d(&frame).unwrap());
        times.push(t.elapsed());
    }
    assert_eq!(
        Skeleton::cpu_pose_samples(),
        poses_before,
        "le chemin foule ne doit calculer aucune pose sur le CPU"
    );
    let (_, three) = renderer.gpu_and_3d().unwrap();
    let stats = three.crowd().unwrap().stats().clone();
    println!("{stats:?}");
    println!("images (relecture comprise, lavapipe) : {times:?}");
    assert_eq!(stats.total, 1000);
    assert_eq!(stats.cpu_pose_samples, 0);
    assert!(
        stats.per_level.iter().all(|&n| n > 0),
        "{:?}",
        stats.per_level
    );
    assert_eq!(stats.friends, 3);
    // 3 LOD + imposteurs, plus 3 passes d'ombre : 7 appels pour 1000 personnages.
    assert!(
        stats.draw_calls <= 7,
        "{} appels de dessin",
        stats.draw_calls
    );
    assert!(stats.cpu_ms < 50.0, "préparation CPU {} ms", stats.cpu_ms);

    let image = image.unwrap();
    // Des personnages sont visibles : beaucoup de pixels ni ciel ni sol.
    let rgba = image.rgba();
    let busy = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let [r, g, b] = [p[0], p[1], p[2]].map(i32::from);
            !(b > r + 30 && b > g) && !(g > r + 25 && g > b)
        })
        .count();
    assert!(busy > 20_000, "{busy} pixels de personnages");

    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("foule.png"), image.to_png().unwrap()).unwrap();
        let (_, three) = renderer.gpu_and_3d().unwrap();
        let crowd = three.crowd_mut().unwrap();
        crowd.set_config(CrowdConfig {
            debug_colors: true,
            ..*crowd.config()
        });
        let debug = renderer.render_3d(&frame).unwrap();
        std::fs::write(dir.join("foule_lod.png"), debug.to_png().unwrap()).unwrap();
    }
}
