//! Phase 11 : la ressource de démo (`assets/resources/demo`) est modifiée pendant que le
//! moteur tourne, puis `restart demo` est tapé dans la console : nouvelle couleur (orange → vert) et nouveau
//! rayon s'appliquent, les satellites gardent leur angle (l'état vit dans l'ECS).
//!
//! Rendu GPU vérifié s'il y a un GPU (sinon ignoré, sauf `SE_REQUIRE_GPU=1`). Avec
//! `SE_SHOT_DIR=dossier`, la capture avant/après est écrite dans `phase11_avant_apres.png`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::console::execute_line;
use client::view::{SceneTextures, collect_sprites};
use glam::Vec2;
use se_core::Engine;
use se_ecs::{Name, Transform};
use se_render::{Camera2d, ImageData, OffscreenRenderer};
use se_resources::{ResourceManager, Side};
use se_script::{ScriptHost, register_script_component, run_scripts};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let dest = to.join(p.file_name().unwrap());
        if p.is_dir() {
            copy_dir(&p, &dest);
        } else {
            std::fs::copy(&p, &dest).unwrap();
        }
    }
}

fn satellites(engine: &mut Engine) -> Vec<(String, f32, f32)> {
    let mut q = engine.world.query::<(&Name, &Transform)>();
    let mut v: Vec<_> = q
        .iter(&engine.world)
        .filter(|(n, _)| n.0.starts_with("satellite"))
        .map(|(n, t)| {
            let p = t.translation;
            (n.0.clone(), p.y.atan2(p.x), p.length())
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn render(engine: &mut Engine, r: &mut OffscreenRenderer, t: &mut SceneTextures) -> ImageData {
    let mut load = |path: &Path| {
        ImageData::from_png_file(path).and_then(|i| {
            let size = (i.width(), i.height());
            r.load_texture(&i).map(|id| (id, size))
        })
    };
    let sprites = collect_sprites(&mut engine.world, &engine.registry, 1.0, t, &mut load).unwrap();
    r.render(&Camera2d::new(Vec2::ZERO, 8.0), &sprites).unwrap()
}

/// Pixels qui vérifient `pred`, hors du sprite central (seuls les satellites comptent).
fn count(image: &ImageData, pred: impl Fn([u8; 4]) -> bool) -> usize {
    let (cx, cy) = (image.width() / 2, image.height() / 2);
    (0..image.height())
        .flat_map(|y| (0..image.width()).map(move |x| (x, y)))
        .filter(|&(x, y)| x.abs_diff(cx) > 40 || y.abs_diff(cy) > 40)
        .filter(|&(x, y)| image.pixel(x, y).is_some_and(&pred))
        .count()
}

fn side_by_side(before: &ImageData, after: &ImageData) -> ImageData {
    let (w, h, gap) = (before.width(), before.height(), 8);
    let total = w * 2 + gap;
    let mut rgba = vec![255_u8; (total * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * total + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&before.pixel(x, y).unwrap());
            let j = ((y * total + x + w + gap) * 4) as usize;
            rgba[j..j + 4].copy_from_slice(&after.pixel(x, y).unwrap());
        }
    }
    ImageData::from_rgba(total, h, rgba).unwrap()
}

#[test]
fn console_restart_applies_new_code_and_keeps_state() {
    let tmp = std::env::temp_dir().join(format!("se_p11_demo_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let res = tmp.join("resources");
    copy_dir(&repo().join("assets/resources"), &res);

    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let mut manager = ResourceManager::scan(&res, Side::Local).unwrap();
    let mut host = ScriptHost::new(res.clone(), engine.registry.clone()).unwrap();
    manager.install_filter(&mut host);
    engine.add_fixed_systems(run_scripts);
    engine
        .load_scene(repo().join("assets/scenes/resources_demo.sescene"))
        .unwrap();
    let reports = manager.start_all(&mut host);
    assert!(reports.iter().all(|r| r.errors.is_empty()), "{reports:?}");
    engine.world.insert_non_send(host);
    engine.world.insert_non_send(manager);

    engine.run_ticks(15); // 0,75 s à 1 rad/s
    let before = satellites(&mut engine);
    assert_eq!(before.len(), 4);
    for (_, _, r) in &before {
        assert!((r - 2.5).abs() < 1e-3);
    }
    let mut gpu = OffscreenRenderer::new(360, 360).map_err(|e| e.to_string());
    if std::env::var("SE_REQUIRE_GPU").as_deref() == Ok("1") {
        assert!(
            gpu.is_ok(),
            "GPU requis : {gpu:?}",
            gpu = gpu.as_ref().err()
        );
    }
    let mut textures = SceneTextures::new(repo().join("assets"));
    let shot_before = gpu
        .as_mut()
        .ok()
        .map(|r| render(&mut engine, r, &mut textures));

    // L'IA (ou un humain) modifie la ressource pendant que le moteur tourne.
    let couleurs = res.join("demo/server/couleurs.luau");
    let text = std::fs::read_to_string(&couleurs).unwrap();
    std::fs::write(
        &couleurs,
        text.replace("{ 0.94, 0.54, 0.24, 1.0 }", "{ 0.35, 1.0, 0.45, 1.0 }"),
    )
    .unwrap();
    let orbite = res.join("demo/server/orbite.luau");
    let text = std::fs::read_to_string(&orbite).unwrap();
    std::fs::write(
        &orbite,
        text.replace("RADIUS: number = 2.5", "RADIUS: number = 3.5"),
    )
    .unwrap();
    let out = execute_line(&mut engine, "restart demo");
    assert!(
        out.contains("redémarrée") && !out.contains("erreur"),
        "{out}"
    );

    engine.run_ticks(1);
    let after_one = satellites(&mut engine);
    for (b, a) in before.iter().zip(&after_one) {
        // Angle conservé (+ 1 tick à 1 rad/s), rayon nouveau.
        assert!((a.1 - b.1 - 0.05).abs() < 1e-3, "{b:?} → {a:?}");
        assert!((a.2 - 3.5).abs() < 1e-3, "{a:?}");
    }
    engine.run_ticks(4);

    if let (Ok(r), Some(before_img)) = (gpu.as_mut(), shot_before) {
        let after_img = render(&mut engine, r, &mut textures);
        let orange = |p: [u8; 4]| p[0] > 180 && p[1] > 60 && p[1] < 170 && p[2] < 90;
        let green = |p: [u8; 4]| p[1] > 150 && u16::from(p[0]) + 40 < u16::from(p[1]) && p[2] < 110;
        let (o, g) = (count(&before_img, orange), count(&before_img, green));
        assert!(o > 50 && g == 0, "avant : orange {o}, vert {g}");
        let (o, g) = (count(&after_img, orange), count(&after_img, green));
        assert!(g > 50 && o == 0, "après : orange {o}, vert {g}");
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            let path = Path::new(&dir).join("phase11_avant_apres.png");
            std::fs::write(
                &path,
                side_by_side(&before_img, &after_img).to_png().unwrap(),
            )
            .unwrap();
        }
    }
}
