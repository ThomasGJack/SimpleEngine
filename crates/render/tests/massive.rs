//! Géométrie massive (phase 21) sur GPU réel : culling, LOD, imposteurs, streaming.
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3};
use se_render::{
    Camera3d, FieldSettings, Frame3d, ImageData, ModelData, OffscreenRenderer, ScatterSettings,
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

fn green_pixels(image: &ImageData) -> usize {
    image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[1] > p[0] + 8 && p[1] > p[2])
        .count()
}

fn camera(eye: Vec3, target: Vec3) -> Camera3d {
    Camera3d {
        far: 5000.0,
        ..Camera3d::look_at(eye, target)
    }
}

#[test]
fn forest_uses_all_three_levels_and_culls_behind_camera() {
    let Some(mut r) = renderer(320, 180) else {
        return;
    };
    let trees = ScatterSettings {
        count: 100_000,
        center: Vec3::ZERO,
        area: Vec2::splat(2000.0),
        seed: 1,
        scale: (0.8, 1.3),
    }
    .generate();
    let field = r
        .add_field(&ModelData::pine_tree(), trees, FieldSettings::default())
        .unwrap();
    // Caméra au bord de la forêt, regard vers le centre : près, moyen et loin à la fois.
    let cam = camera(Vec3::new(0.0, 12.0, 1000.0), Vec3::new(0.0, 0.0, 0.0));
    let image = r.render_3d(&Frame3d::new(cam, &[])).unwrap();
    std::fs::create_dir_all("../../target").ok();
    std::fs::write("../../target/massive_forest.png", image.to_png().unwrap()).ok();
    let counts = r.massive_visible_counts().unwrap();
    assert_eq!(counts.len(), 1);
    let (id, [lod0, lod1, impostors]) = counts[0];
    assert_eq!(id, field);
    eprintln!("LOD0 {lod0}, LOD1 {lod1}, imposteurs {impostors}");
    assert!(
        lod0 > 0 && lod1 > 0 && impostors > 0,
        "{lod0} {lod1} {impostors}"
    );
    let drawn = (lod0 + lod1 + impostors) as usize;
    // Le culling enlève tout ce qui est derrière ou hors champ.
    assert!(drawn < 60_000, "{drawn} occurrences dessinées sur 100 000");
    assert!(
        impostors > lod0,
        "les lointains doivent être des imposteurs"
    );
    let green = green_pixels(&image);
    assert!(
        green > 320 * 180 / 5,
        "forêt peu visible : {green} pixels verts"
    );
}

#[test]
fn impostor_looks_like_the_mesh_from_far_away() {
    let Some(mut r) = renderer(128, 128) else {
        return;
    };
    let one = vec![se_render::ScatterInstance {
        position: Vec3::ZERO,
        yaw: 0.4,
        scale: 1.0,
        ..Default::default()
    }];
    let near = FieldSettings {
        lod1_distance: Some(1000.0),
        impostor_distance: Some(1000.0),
        ..FieldSettings::default()
    };
    let far = FieldSettings {
        lod1_distance: Some(1.0),
        impostor_distance: Some(1.0),
        thin_distance: Some(0.0),
        ..FieldSettings::default()
    };
    let cam = camera(Vec3::new(14.0, 4.0, 14.0), Vec3::new(0.0, 4.0, 0.0));
    let a = r
        .add_field(&ModelData::pine_tree(), one.clone(), near)
        .unwrap();
    let mesh = r.render_3d(&Frame3d::new(cam, &[])).unwrap();
    r.renderer_3d().unwrap().massive_mut().remove_field(a);
    r.add_field(&ModelData::pine_tree(), one, far).unwrap();
    let impostor = r.render_3d(&Frame3d::new(cam, &[])).unwrap();
    std::fs::write("../../target/massive_mesh.png", mesh.to_png().unwrap()).ok();
    std::fs::write(
        "../../target/massive_impostor.png",
        impostor.to_png().unwrap(),
    )
    .ok();
    assert_eq!(r.massive_visible_counts().unwrap()[0].1, [0, 0, 1]);
    let (gm, gi) = (green_pixels(&mesh) as f32, green_pixels(&impostor) as f32);
    assert!(gm > 500.0, "{gm}");
    // Même silhouette à ±25 % près.
    assert!(
        (gi / gm - 1.0).abs() < 0.25,
        "maillage {gm} px, imposteur {gi} px"
    );
}

#[test]
fn streaming_only_keeps_nearby_cells() {
    let Some(mut r) = renderer(64, 64) else {
        return;
    };
    let trees = ScatterSettings {
        count: 50_000,
        center: Vec3::ZERO,
        area: Vec2::splat(4000.0),
        seed: 3,
        scale: (1.0, 1.0),
    }
    .generate();
    let settings = FieldSettings {
        draw_distance: 300.0,
        ..FieldSettings::default()
    };
    r.add_field(&ModelData::broadleaf_tree(), trees, settings)
        .unwrap();
    let cam = camera(
        Vec3::new(-1500.0, 10.0, -1500.0),
        Vec3::new(-1400.0, 0.0, -1500.0),
    );
    r.render_3d(&Frame3d::new(cam, &[])).unwrap();
    let stats = r.renderer_3d().unwrap().massive().stats();
    assert_eq!(stats.instances, 50_000);
    assert!(stats.resident_instances > 0);
    assert!(stats.resident_instances < 5_000, "{stats:?}");
    // La caméra traverse la carte : l'ancienne zone est libérée.
    let cam = camera(
        Vec3::new(1500.0, 10.0, 1500.0),
        Vec3::new(1400.0, 0.0, 1500.0),
    );
    r.render_3d(&Frame3d::new(cam, &[])).unwrap();
    let after = r.renderer_3d().unwrap().massive().stats();
    assert!(after.resident_instances < 5_000, "{after:?}");
    assert!(after.resident_cells > 0);
}
