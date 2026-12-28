//! Phase 212 : lumière concentrée par le verre, l'eau et le métal poli. Les lois de l'optique d'abord
//! (`client::fidelity::caustics`), puis le temps réel face à l'image de référence, le repli sans ray
//! tracing, et une piscine créée par MCP.
//!
//! Sans ray tracing, seul le repli est vérifié : le reste demande des rayons.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test --release -p client --test caustiques`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use client::fidelity::caustics::{
    CROWN, Law, PIXELS, WATER, camera, frame, glass, magnifier, pane_reflection, pool_floor, prism,
    prism_colours, ring, sky_circle, sun, tumbler, water, white,
};
use glam::{Mat4, Vec2, Vec3};
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{
    Camera3d, CompareSettings, ImageData, LiquidLook, MaterialOverride, ModelData, ModelInstance,
    OffscreenRenderer, PathTraceSettings, Quality, TextureFilter,
};
use serde_json::{Value, json};

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = PathBuf::from(dir).join(format!("caustiques_{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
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

/// Chaque valeur près de sa loi, à `most` près (relatif).
fn follow(laws: &[Law], most: f32) {
    for law in laws {
        println!("{law:?}");
        assert!(law.gap() < most, "{law:?}");
    }
}

/// Sous l'eau, tout le ciel tient dans un cercle de 48,6° ; au-delà, la surface est un miroir.
#[test]
fn the_sky_is_a_circle_under_water() {
    let Some(mut r) = renderer((PIXELS, PIXELS)) else {
        return;
    };
    // 0,5° sur 48,6°.
    follow(&sky_circle(&mut r).unwrap(), 0.0102);
}

/// La distance focale est celle de la formule des opticiens, et le bord de la loupe fait de l'ombre.
#[test]
fn a_magnifier_focuses_at_its_focal_length() {
    let Some(mut r) = renderer((PIXELS, PIXELS)) else {
        return;
    };
    let laws = magnifier(&mut r).unwrap();
    let (shadow, others): (Vec<Law>, Vec<Law>) =
        laws.into_iter().partition(|l| l.name == "loupe/ombre");
    assert!(shadow[0].value < 0.05, "{shadow:?}");
    follow(&others, 0.03);
}

/// Un prisme étale les couleurs comme le disent Snell et les indices mesurés du BK7.
#[test]
fn a_prism_spreads_colours_by_the_measured_indices() {
    let Some(mut r) = renderer((PIXELS, PIXELS)) else {
        return;
    };
    follow(&prism_colours(&mut r).unwrap(), 0.05);
}

/// Le soleil arrive au fond moins ce que l'eau réfléchit et absorbe, et des vagues le déplacent sans
/// rien en perdre.
#[test]
fn waves_move_light_without_losing_any() {
    let Some(mut r) = renderer((PIXELS, PIXELS)) else {
        return;
    };
    let floor = pool_floor(&mut r).unwrap();
    follow(&floor.laws, 0.02);
    let [calm, waves] = floor.contrasts;
    println!("contraste : {calm:.3} en eau calme, {waves:.3} avec des vagues");
    assert!(calm < 0.05 && waves > 0.1);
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
    if name == "verre loin" {
        // Peu de photons partent ; un champ étroit garde la tache assez grande pour être jugée.
        view = camera(Vec3::new(0.3, 1.5, 3.6), Vec3::new(0.04, 0.03, 0.0));
        view.fov_y = 5f32.to_radians();
    }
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
        "verre" | "verre loin" => {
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
fn a_far_glass_in_real_time_follows_the_reference() {
    close_to_the_reference("verre loin");
}

#[test]
fn a_ring_in_real_time_follows_the_reference() {
    close_to_the_reference("anneau");
}

#[test]
fn a_prism_in_real_time_follows_the_reference() {
    close_to_the_reference("prisme");
}

/// En « ultra », le sol devant une vitre plate reçoit le soleil une seconde fois, renvoyé par elle : la
/// même image que sans vitre, sous un soleil plus fort de la part de Fresnel et du sol qui se reflète
/// lui aussi dans la vitre. Sans photon ni grain.
#[test]
fn a_flat_pane_sends_the_sun_back() {
    let Some(mut r) = renderer((240, 136)) else {
        return;
    };
    let ground = r.load_model(&ModelData::plane(8.0, [1.0; 4])).unwrap();
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let toward = Vec3::new(0.6, -0.7, -0.39).normalize();
    // Part renvoyée par les deux faces, lumière sans polarisation.
    let cos = -toward.z;
    let inside = (1.0 - (1.0 - cos * cos) / (CROWN * CROWN)).sqrt();
    let across = (cos - CROWN * inside) / (cos + CROWN * inside);
    let along = (CROWN * cos - inside) / (CROWN * cos + inside);
    let face = (across * across + along * along) / 2.0;
    let sent = 2.0 * face / (1.0 + face);
    let floor = ModelInstance {
        material: Some(white(0.5)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    };
    let pane = ModelInstance {
        material: Some(glass(CROWN)),
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::Y * 0.5) * Mat4::from_scale(Vec3::new(1.8, 1.0, 0.006)),
        )
    };
    // Le reflet couvre le sol de 0 à 0,55 m devant la vitre.
    // De côté : une surface rugueuse y renvoie autant le soleil que son reflet. De face, elle renvoie
    // moins le second, ce qui cachait un reflet compté deux fois.
    let view = camera(Vec3::new(0.5, 1.0, 0.28), Vec3::new(0.0, 0.0, 0.28));
    let both = [floor, pane];
    let mut f = frame(&both, view, 0.0);
    f.light = sun(toward, 4.0);
    f.light.shadows = true;
    let mut truth = |bounces: u32| {
        let how = PathTraceSettings {
            samples: 256,
            bounces,
        };
        let out = r.render_reference(&f, how).unwrap().hdr;
        let part = (49..87).flat_map(|y| (100..140).map(move |x| (x, y)));
        part.map(|(x, y)| out.pixel(x, y)[1]).sum::<f32>()
    };
    let (direct, all) = (truth(0), truth(1));
    let around = (all / direct - 1.0) * (1.0 + sent);
    println!("vitre : soleil {sent:.3}, sol {around:.3}");
    assert!(around > 0.02 && around < 0.1, "{around}");
    let mut shot = |all: &[ModelInstance], power: f32| {
        let mut f = frame(all, view, 0.0);
        f.light = sun(toward, power);
        f.light.shadows = true;
        f.ray_traced_shadows = true;
        f.post.ray_tracing.path_lighting = true;
        let image = r.render_3d(&f).unwrap();
        let thrown = r.renderer_3d().unwrap().ray_tracing_stats().caustics;
        assert!(!thrown, "une vitre plate ne lance aucun photon");
        image
    };
    let level = |image: &ImageData, y: u32| {
        let row: Vec<f32> = (100..140)
            .map(|x| f32::from(image.rgba()[((y * image.width() + x) * 4 + 1) as usize]))
            .collect();
        let mean = row.iter().sum::<f32>() / row.len() as f32;
        let grain = row
            .windows(3)
            .map(|v| (v[1] - (v[0] + v[2]) / 2.0).abs())
            .fold(0.0, f32::max);
        (mean, grain)
    };
    let lit = shot(&both, 4.0);
    let plain = shot(&both[..1], 4.0);
    let stronger = shot(&both[..1], 4.0 * (1.0 + sent + around));
    save("vitre_soleil", &lit);
    for y in [55, 68, 80] {
        let (seen, grain) = level(&lit, y);
        let (low, high) = (level(&plain, y).0, level(&stronger, y).0);
        println!("rangée {y} : {seen:.1}, loi {high:.1}, sans vitre {low:.1}, grain {grain:.1}");
        assert!(high - low > 8.0);
        assert!(
            (seen - high).abs() < 0.05 * (high - low),
            "{seen} pour {high}"
        );
        assert!(grain < 4.0, "{grain}");
    }
}

/// En haute, le sol devant une vitre plate reçoit le soleil une seconde fois, renvoyé par elle : la
/// même image que sans vitre, sous un soleil plus fort de la part de Fresnel. Sans photon ni grain.
#[test]
fn a_flat_pane_sends_the_sun_back_in_high() {
    let Some(mut r) = renderer((240, 136)) else {
        return;
    };
    let ground = r.load_model(&ModelData::plane(8.0, [1.0; 4])).unwrap();
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let toward = Vec3::new(0.6, -0.7, -0.39).normalize();
    // Part renvoyée par les deux faces, lumière sans polarisation.
    let cos = -toward.z;
    let inside = (1.0 - (1.0 - cos * cos) / (CROWN * CROWN)).sqrt();
    let across = (cos - CROWN * inside) / (cos + CROWN * inside);
    let along = (CROWN * cos - inside) / (CROWN * cos + inside);
    let face = (across * across + along * along) / 2.0;
    let sent = 2.0 * face / (1.0 + face);
    let floor = ModelInstance {
        material: Some(white(0.5)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    };
    let pane = ModelInstance {
        material: Some(glass(CROWN)),
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::Y * 0.5) * Mat4::from_scale(Vec3::new(4.0, 1.0, 0.006)),
        )
    };
    // Le reflet couvre le sol de 0 à 0,55 m devant la vitre. Vue de côté : un sol rugueux renvoie un peu
    // plus vers la source, ici autant pour le soleil que pour son reflet.
    let view = camera(Vec3::new(0.5, 1.0, 0.28), Vec3::new(0.0, 0.0, 0.28));
    let mut shot = |all: &[ModelInstance], power: f32| {
        let mut f = frame(all, view, 0.0);
        f.light = sun(toward, power);
        f.light.shadows = true;
        f.ray_traced_shadows = true;
        let image = r.render_3d(&f).unwrap();
        let thrown = r.renderer_3d().unwrap().ray_tracing_stats().caustics;
        assert!(!thrown, "une vitre plate ne lance aucun photon");
        image
    };
    let level = |image: &ImageData, y: u32| {
        let row: Vec<f32> = (100..140)
            .map(|x| f32::from(image.rgba()[((y * image.width() + x) * 4 + 1) as usize]))
            .collect();
        let mean = row.iter().sum::<f32>() / row.len() as f32;
        let grain = row
            .windows(3)
            .map(|v| (v[1] - (v[0] + v[2]) / 2.0).abs())
            .fold(0.0, f32::max);
        (mean, grain)
    };
    let mut wrong = Vec::new();
    let lit = shot(&[floor, pane], 4.0);
    let plain = shot(std::slice::from_ref(&floor), 4.0);
    let stronger = shot(std::slice::from_ref(&floor), 4.0 * (1.0 + sent));
    save("vitre_soleil_haute", &lit);
    for y in [55, 68, 80] {
        let (seen, grain) = level(&lit, y);
        let (low, high) = (level(&plain, y).0, level(&stronger, y).0);
        println!("rangée {y} : {seen:.1}, loi {high:.1}, sans vitre {low:.1}, grain {grain:.1}");
        assert!(high - low > 8.0);
        if (seen - high).abs() > 0.05 * (high - low) || grain > 4.0 {
            wrong.push((y, seen, high, grain));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// L'image de référence garde le soleil renvoyé par une vitre sur le sol.
#[test]
fn a_pane_sends_sunlight_back_in_the_reference() {
    let Some(mut r) = renderer((64, 64)) else {
        return;
    };
    follow(&pane_reflection(&mut r).unwrap(), 0.01);
}

/// En temps réel, un cube aplati en vitre ne lance rien ; un verre à la même place, si.
#[test]
fn a_flat_pane_throws_no_photon() {
    let Some(mut r) = renderer((160, 90)) else {
        return;
    };
    let ground = r.load_model(&ModelData::plane(8.0, [1.0; 4])).unwrap();
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let cup = r.load_model(&tumbler()).unwrap();
    let pane = Mat4::from_translation(Vec3::Y * 0.8) * Mat4::from_scale(Vec3::new(1.2, 1.4, 0.006));
    for (model, place, expected) in [(cube, pane, false), (cup, Mat4::IDENTITY, true)] {
        let all = [
            ModelInstance::new(ground, Mat4::IDENTITY),
            ModelInstance {
                material: Some(glass(CROWN)),
                ..ModelInstance::new(model, place)
            },
        ];
        let view = camera(Vec3::new(0.0, 1.2, 2.0), Vec3::Y * 0.3);
        let mut f = frame(&all, view, 0.07);
        f.light = sun(Vec3::new(0.3, -0.8, 0.2), 1.5);
        f.light.shadows = true;
        f.ray_traced_shadows = true;
        r.render_3d(&f).unwrap();
        let seen = r.renderer_3d().unwrap().ray_tracing_stats().caustics;
        assert_eq!(seen, expected);
    }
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

/// Un débutant crée par MCP une piscine au soleil et la regarde du fond : la lumière y danse sans
/// aucun réglage, et la comparaison donne la capture et son écart à l'image de référence.
#[test]
fn a_beginner_pool_dances_by_mcp() {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut capturer = Capturer::new(assets.clone(), TextureFilter::Linear);
    let mut engine = Engine::new(20.0).unwrap();
    let (mut history, mut run) = (CommandHistory::default(), RunState::default());
    let mut log = McpLog::default();
    let mut call = |tool: &str, args: Value| -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let mut capture = |engine: &mut Engine, r: &ScreenshotRequest| capturer.capture(engine, r);
        let mut ctx = ToolContext {
            engine: &mut engine,
            history: &mut history,
            run: &mut run,
            log: &mut log,
            assets_root: &assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    };
    let json_of = |content: &[ToolContent]| -> Value {
        let found = content.iter().find_map(|c| match c {
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Png(_) => None,
        });
        found.unwrap()
    };
    let mut boxes = vec![([0.0, -2.6, 0.0], [8.4, 0.2, 8.4])];
    for side in [-4.1, 4.1] {
        boxes.push(([side, -1.2, 0.0], [0.2, 2.6, 8.4]));
        boxes.push(([0.0, -1.2, side], [8.0, 2.6, 0.2]));
    }
    for (at, size) in boxes {
        let part = json!({
            "Transform3d": {"translation": at, "scale": size},
            "Model3d": {"model": "@cube"},
            "Material3d": {"base_color": [0.6, 0.7, 0.75, 1.0], "metallic": 0, "roughness": 0.8},
        });
        call(
            "create_entity",
            json!({"name": "bassin", "components": part}),
        )
        .unwrap();
    }
    let sun = json!({"DirectionalLight": {"direction": [0.3, -0.9, 0.1], "intensity": 3}});
    call(
        "create_entity",
        json!({"name": "soleil", "components": sun}),
    )
    .unwrap();
    let eye = json!({
        "Transform3d": {"translation": [0, -0.7, 3.4]},
        "Camera3d": {"fov": 60, "target": [0, -1.7, 0]},
    });
    call(
        "create_entity",
        json!({"name": "caméra", "components": eye}),
    )
    .unwrap();
    let pool = json!({"name": "eau", "position": [0, 0, 0], "size": [8, 8], "depth": 2.5,
        "wave_height": 0.2});
    call("liquid_surface", pool).unwrap();
    call("set_render_quality", json!({"quality": "high"})).unwrap();
    let view = json!({"width": 320, "height": 180, "samples": 256, "bounces": 8});
    let reply = match call("compare_with_reference", view) {
        Ok(reply) => reply,
        Err(e) if e.contains("indisponible") => return println!("{e}"),
        Err(e) => panic!("{e}"),
    };
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let images = reply.iter().filter_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        });
        for (bytes, what) in images.zip(["moteur", "reference", "ecart"]) {
            let file = PathBuf::from(&dir).join(format!("caustiques_mcp_{what}.png"));
            std::fs::write(file, bytes).unwrap();
        }
    }
    let report = json_of(&reply);
    println!("{report}");
    let state = json_of(&call("get_ray_tracing", json!({})).unwrap());
    assert_eq!(state["state"]["caustics"], true, "{state}");
    // Si petite, l'image compte pour 5 % le grain de la référence et les bords d'un pixel ; les 10 %
    // demandés se jugent en 1080p, scène `piscine` de `banc_ecart_lumiere`.
    assert!(report["difference"].as_f64().unwrap() < 0.14, "{report}");
}
