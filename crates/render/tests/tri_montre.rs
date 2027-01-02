//! « Ce que le moteur dessine » : le bilan du tri d'une caméra dit, objet par objet, la même chose
//! que l'image que cette caméra dessine.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Fate, Frame3d, ModelData, ModelInstance, OffscreenRenderer, PostSettings, Quality,
};

#[test]
fn the_report_says_what_the_image_draws() {
    let mut r = match OffscreenRenderer::new(320, 180) {
        Ok(r) => r,
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            return;
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    };
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let at = |size: Vec3, p: Vec3| {
        ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, p),
        )
    };
    let wall = at(Vec3::new(14.0, 12.0, 1.0), Vec3::new(0.0, 6.0, 0.0));
    let mut instances = vec![wall];
    let mut expected = vec![Fate::Drawn];
    let mut put = |size: f32, p: Vec3, fate| {
        instances.push(at(Vec3::splat(size), p));
        expected.push(fate);
    };
    for k in 0..40 {
        let (x, y) = ((k % 8) as f32 - 3.5, (k / 8) as f32 + 2.0);
        put(0.6, Vec3::new(x, y, -4.0), Fate::Hidden);
        put(0.6, Vec3::new(x, y, 25.0), Fate::Outside);
    }
    for x in [-1.0, 0.0, 1.0] {
        put(0.5, Vec3::new(x, 1.0, 4.0), Fate::Drawn);
        put(0.002, Vec3::new(x, 2.0, 4.0), Fate::Small);
    }
    // Un objet disparu laisse une place vide, qui ne compte pas.
    instances.push(ModelInstance::ABSENT);
    expected.push(Fate::Drawn);
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 12.0), Vec3::new(0.0, 2.0, 0.0));
    let mut post = PostSettings::preset(Quality::Low);
    post.culling.min_screen_px = 1.0;
    post.culling.occlusion = true;
    // Une première image vue d'ailleurs : le bilan ne dépend pas de la caméra de l'image.
    let above = Camera3d::look_at(Vec3::new(30.0, 40.0, 30.0), Vec3::ZERO);
    let frame = |camera| Frame3d {
        post: post.clone(),
        ..Frame3d::new(camera, &instances)
    };
    let before = r.render_3d(&frame(above)).unwrap();
    let (gpu, r3d) = r.gpu_and_renderer_3d().unwrap();
    let report = r3d.sort_report(gpu, &instances, &camera, (320, 180), &post.culling);
    let after = r.render_3d(&frame(above)).unwrap();
    assert!(
        before.rgba() == after.rgba(),
        "montrer le tri change l'image"
    );

    r.render_3d(&frame(camera)).unwrap();
    let (gpu, r3d) = r.gpu_and_renderer_3d().unwrap();
    let profile = r3d.collect_profile(gpu).clone();
    if !profile.occlusion {
        eprintln!("GPU sans calcul ni dessin indirect : objets cachés non testés");
        return;
    }
    assert!(report.occlusion);
    assert_eq!(report.fates, expected);
    assert_eq!(
        (report.drawn, report.outside, report.hidden, report.small),
        (4, 40, 40, 3)
    );
    assert_eq!(
        report.hidden,
        profile.main_occluded,
        "{}",
        profile.summary()
    );
    assert_eq!(report.triangles, 87 * 12);
    assert_eq!(report.triangles_drawn, 4 * 12);
}
