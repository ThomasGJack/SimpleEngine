//! Géométrie massive (phase 21) sur GPU réel : culling, LOD, imposteurs, streaming.
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Camera3d, DirectionalLight, FieldSettings, Frame3d, ImageData, ModelData, ModelInstance,
    OffscreenRenderer, PointLight, PostSettings, Quality, ScatterSettings, Tonemap,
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

/// La nuit, une lampe éclaire un décor massif comme un objet ordinaire, de près et en imposteur,
/// et un mur lui fait de l'ombre.
#[test]
fn a_lamp_lights_a_field_like_any_object() {
    let Some(mut r) = renderer(128, 128) else {
        return;
    };
    let mut cube = ModelData::builtin("@cube").unwrap();
    for m in &mut cube.materials {
        (m.base_color, m.roughness) = ([0.5, 0.5, 0.5, 1.0], 1.0);
    }
    let cube_id = r.load_model(&cube).unwrap();
    let object = ModelInstance::new(cube_id, Mat4::IDENTITY);
    // Entre la lampe et le décor, hors de l'image.
    let wall = ModelInstance::new(
        cube_id,
        Mat4::from_translation(Vec3::new(2.0, 3.0, 5.0))
            * Mat4::from_scale(Vec3::new(3.0, 3.0, 0.2)),
    );
    let shot = |r: &mut OffscreenRenderer, name: &str, things: &[ModelInstance], lit, clusters| {
        let mut post = PostSettings::preset(Quality::Low);
        post.tonemap = Tonemap::None;
        post.exposure.auto = false;
        post.exposure.compensation = 0.0;
        post.bloom.enabled = false;
        post.lueur.enabled = false;
        post.gi.enabled = false;
        post.shadows.enabled = true;
        post.shadows.point_shadows = true;
        post.myriade.enabled = clusters;
        let lamp = PointLight {
            position: Vec3::new(4.0, 6.0, 10.0),
            color: Vec3::ONE,
            intensity: 150.0,
            range: 60.0,
            shadows: things.contains(&wall),
            ..PointLight::default()
        };
        let image = r
            .render_3d(&Frame3d {
                light: DirectionalLight {
                    intensity: 0.0,
                    ambient: Vec3::ZERO,
                    ..DirectionalLight::default()
                },
                clear_color: [0.0, 0.0, 0.0, 1.0],
                post,
                point_lights: if lit {
                    std::slice::from_ref(&lamp)
                } else {
                    &[]
                },
                ..Frame3d::new(camera(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO), things)
            })
            .unwrap();
        std::fs::write(
            format!("../../target/massive_lampe_{name}.png"),
            image.to_png().unwrap(),
        )
        .ok();
        let at = (64 * 128 + 64) * 4;
        f32::from(image.rgba()[at + 1])
    };
    let wanted = [false, true].map(|clusters| shot(&mut r, "objet", &[object], true, clusters));
    assert!(wanted[0] > 60.0, "{wanted:?}");
    for (name, distance) in [("proche", 1000.0), ("imposteur", 0.5)] {
        let one = vec![se_render::ScatterInstance::default()];
        let settings = FieldSettings {
            lod1_distance: Some(distance),
            impostor_distance: Some(distance),
            ..FieldSettings::default()
        };
        let field = r.add_field(&cube, one, settings).unwrap();
        for (wanted, clusters) in wanted.into_iter().zip([false, true]) {
            let dark = shot(&mut r, name, &[], false, clusters);
            let lit = shot(&mut r, name, &[], true, clusters);
            let shaded = shot(&mut r, &format!("{name}_ombre"), &[wall], true, clusters);
            eprintln!("{name}, grappes {clusters} : objet {wanted}, champ {lit}, ombre {shaded}");
            assert!(dark < 2.0, "{name} : {dark} sans lampe");
            assert!(
                (lit - wanted).abs() < 0.08 * wanted,
                "{name} : {lit} / {wanted}"
            );
            assert!(
                shaded < 0.1 * lit,
                "{name} : {shaded} derrière le mur, {lit} sans"
            );
        }
        r.renderer_3d().unwrap().massive_mut().remove_field(field);
    }
}

/// Un modèle préparé une fois et semé dans deux champs donne la même image, à l'octet, que deux
/// champs qui préparent chacun le leur.
#[test]
fn fields_that_share_a_model_look_the_same() {
    let Some(mut shared) = renderer(320, 180) else {
        return;
    };
    let mut apart = renderer(320, 180).unwrap();
    let groves = [-60.0, 60.0].map(|x| {
        ScatterSettings {
            count: 400,
            center: Vec3::new(x, 0.0, 0.0),
            area: Vec2::splat(100.0),
            seed: 3,
            scale: (0.8, 1.3),
        }
        .generate()
    });
    let settings = FieldSettings {
        crown_shade: true,
        ..FieldSettings::default()
    };
    let tree = ModelData::broadleaf_tree();
    let (gpu, three) = shared.gpu_and_renderer_3d().unwrap();
    let massive = three.massive_mut();
    let model = std::sync::Arc::new(massive.field_model(gpu, &tree, true).unwrap());
    for grove in groves {
        massive.add_field_of(gpu, &model, grove.clone(), settings);
        apart.add_field(&tree, grove, settings).unwrap();
    }
    let cam = camera(Vec3::new(0.0, 8.0, 70.0), Vec3::ZERO);
    let frame = Frame3d::new(cam, &[]);
    let [a, b] = [&mut shared, &mut apart].map(|r| r.render_3d(&frame).unwrap());
    assert!(green_pixels(&a) > 1000);
    assert_eq!(a.rgba(), b.rgba());
}
