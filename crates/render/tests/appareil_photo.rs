//! Phase 210 : l'appareil photo réel suit les lois de l'optique (exposition, lentilles minces,
//! temps de pose), et une caméra qui n'en demande rien garde son image.

#![allow(clippy::unwrap_used)]

use se_render::optics::{
    MOVES, POINTS, blur_against_traced, frame, manual, motion_blur, point_blur, raw, still_life,
    view,
};
use se_render::{ModelData, ModelId, OffscreenRenderer, PhysicalCamera, PostSettings, Quality};

fn renderer() -> Option<(OffscreenRenderer, ModelId)> {
    let mut r = match OffscreenRenderer::new(640, 360) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let cube = r.load_model(&ModelData::builtin("@cube").unwrap()).unwrap();
    Some((r, cube))
}

#[test]
fn one_stop_is_exactly_half_the_light() {
    let Some((mut r, _)) = renderer() else { return };
    // À 1/100 s, f/4 et 100 ISO, un gris de 40 unités (4000 cd/m²) est juste sous le blanc.
    let mut shot = |light: f32, camera: PhysicalCamera| {
        let mut f = frame(view(50.0), &[], &raw(camera));
        f.clear_color = [f64::from(light), f64::from(light), f64::from(light), 1.0];
        r.render_3d(&f).unwrap().rgba()[0]
    };
    let base = manual(4.0, 0.01, 100.0);
    let mut seen = Vec::new();
    for step in 0..12 {
        let light = 4.0 + 0.13 * step as f32;
        let full = shot(light, base);
        seen.push(full);
        // Un cran de moins sous une lumière double : la même image, au pas de l'écran près (moins
        // de 1 % à ces niveaux).
        for half in [
            manual(5.6, 0.01, 100.0),
            manual(4.0, 0.005, 100.0),
            manual(4.0, 0.01, 50.0),
        ] {
            let other = shot(light * 2.0, half);
            assert!(
                full.abs_diff(other) <= 1,
                "{light} : {full} puis {other}, {half:?}"
            );
        }
        assert!(
            shot(light * 1.03, base) > full,
            "l'image distingue 3 % à {light}"
        );
    }
    assert!(seen[0] > 150 && seen[11] < 255, "{seen:?}");
}

#[test]
fn a_point_blurs_like_the_thin_lens_law() {
    let Some((r, _)) = renderer() else { return };
    for (distance, t) in POINTS.into_iter().zip(point_blur(r.gpu()).unwrap()) {
        eprintln!("à {distance} m : {:.2} px, loi {:.2} px", t.measured, t.law);
        assert!(t.gap() < 0.05, "à {distance} m : {t:?}");
    }
}

#[test]
fn a_moving_object_blurs_by_speed_times_pose() {
    let Some((r, _)) = renderer() else { return };
    for (essai, t) in MOVES.into_iter().zip(motion_blur(r.gpu()).unwrap()) {
        eprintln!("{essai:?} : {:.2} px, loi {:.2} px", t.measured, t.law);
        assert!(t.gap() < 0.03, "{essai:?} : {t:?}");
    }
}

#[test]
fn real_time_blur_matches_the_traced_lens() {
    let Some((r, _)) = renderer() else { return };
    let blur = match blur_against_traced(r.gpu()) {
        Ok(blur) => blur,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de ray tracing, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    if let Some(dir) = std::env::var_os("SE_CAPTURES") {
        for (name, image) in [("reference", &blur.traced), ("temps-reel", &blur.real_time)] {
            let path = std::path::Path::new(&dir).join(format!("flou-{name}.png"));
            std::fs::write(path, image.to_png().unwrap()).unwrap();
        }
    }
    eprintln!("écart moyen {:.2} % de la lumière", 100.0 * blur.gap);
    assert!(blur.gap < 0.05, "{:.2} %", 100.0 * blur.gap);
}

#[test]
fn a_camera_that_asks_nothing_changes_nothing() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let scene = still_life(cube);
    let mut plain = PostSettings::preset(Quality::Medium);
    plain.exposure.auto = true;
    let before = r.render_3d(&frame(view(50.0), &scene, &plain)).unwrap();
    plain.camera = Some(PhysicalCamera::default());
    let after = r.render_3d(&frame(view(50.0), &scene, &plain)).unwrap();
    assert!(before.rgba() == after.rgba());
}

#[test]
fn the_meter_reads_a_known_light_and_picks_real_settings() {
    let Some((mut r, _)) = renderer() else { return };
    let mut read = |nits: f64, camera: PhysicalCamera| {
        let mut f = frame(view(50.0), &[], &raw(camera));
        let l = nits / 100.0;
        f.clear_color = [l, l, l, 1.0];
        r.render_3d(&f).unwrap();
        let (gpu, renderer) = r.gpu_and_renderer_3d().unwrap();
        renderer.camera_reading(gpu).unwrap()
    };
    let auto = PhysicalCamera {
        metered: true,
        ..PhysicalCamera::default()
    };
    // Un mur à 4096 cd/m² : log2(4096 · 8) = 15 EV. La règle de 16 : f/16 et 1/100 s à 100 ISO.
    let sun = read(4096.0, auto);
    assert!((sun.scene_ev - 15.0).abs() < 0.05, "{sun:?}");
    assert!((sun.ev - 15.0).abs() < 0.05, "{sun:?}");
    assert!(sun.iso < 101.0 && sun.shutter < 1.0 / 1000.0, "{sun:?}");
    // Une pièce le soir : ouverture d'abord, puis la sensibilité.
    let room = read(12.0, auto);
    assert!((room.ev - 6.58).abs() < 0.1, "{room:?}");
    assert!(room.aperture < 2.0 && room.iso > 100.0, "{room:?}");
    // Un film à 1/48 s et f/2,8 en plein soleil : filtre gris, comme sur un tournage.
    let film = read(
        4096.0,
        PhysicalCamera {
            aperture: Some(2.8),
            shutter: Some(1.0 / 48.0),
            ..auto
        },
    );
    assert!((film.gray_filter - 6.4).abs() < 0.1, "{film:?}");
    assert!((film.ev - 15.0).abs() < 0.05, "{film:?}");
}

#[test]
fn exposure_settles_without_pumping() {
    let Some((mut r, _)) = renderer() else { return };
    let post = raw(PhysicalCamera {
        metered: true,
        ..PhysicalCamera::default()
    });
    let mut seen = Vec::new();
    for i in 0..90 {
        // Une lumière qui scintille de ±8 %, puis double à la 30e image.
        let flicker = 1.0 + 0.08 * f64::from(i % 3 - 1);
        let l = if i < 30 { 1.0 } else { 2.0 } * flicker;
        let mut f = frame(view(50.0), &[], &post);
        f.clear_color = [l, l, l, 1.0];
        f.continuous = i > 0;
        f.dt = 1.0 / 20.0;
        r.draw_3d(&f).unwrap();
        let (gpu, renderer) = r.gpu_and_renderer_3d().unwrap();
        seen.push(renderer.camera_reading(gpu).unwrap().ev);
    }
    assert!(
        seen[1..30].iter().all(|e| (e - seen[1]).abs() < 1e-3),
        "{seen:?}"
    );
    let change = seen[89] - seen[29];
    assert!((change - 1.0).abs() < 0.2, "{change} EV");
    assert!(
        seen[30..].windows(2).all(|w| w[1] >= w[0] - 0.02),
        "{seen:?}"
    );
    assert!(
        seen[75..].iter().all(|e| (e - seen[89]).abs() < 1e-3),
        "{seen:?}"
    );
}
