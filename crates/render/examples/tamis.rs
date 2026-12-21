//! Phase 91 (Tamis) : banc d'essai du rendu de base avec beaucoup d'objets, hors écran,
//! avec le profil de chaque passe (temps GPU) et les objets dessinés ou écartés.
//!
//! `cargo run --release -p se_render --example tamis -- [--scene dense|ville]
//! [--objects N] [--low|--high] [--size 1920x1080] [--fsr 0.67] [--no-cull]
//! [--capture] [--no-lueur] [--no-shadows] [--lights N] [--frames N] [--png image.png]
//! [--ultra] [--taau 0.67] [--aa none|fxaa|smaa|taa] [--full-res-effects] [--unfused]
//! [--detail] [--no-lod] [--no-hlod] [--no-early] [--no-spread] [--latency N]
//! [--no-shadow-cache] [--walk] [--movers N] [--no-occlusion]`
//!
//! Phase 96 : `--taau` rend la scène plus petite et l'agrandit par la TAA (upscaling
//! temporel) ; `--full-res-effects` remet SSAO et SSR en pleine résolution et `--unfused`
//! garde la passe finale séparée (références « avant » du post-traitement).
//!
//! - `dense` : 1000 cubes opaques serrés devant la caméra (banc de la phase 75).
//! - `ville` : `--objects` objets (50 000 par défaut) sur une ville de 1 km, caméra dans
//!   une rue : la plupart des objets sont hors champ, loin ou minuscules.
//! - `--capture` : images isolées (`continuous = false`), comme une capture d'écran :
//!   toutes les sondes et Lueur repartent de zéro à chaque image (ancien banc Vitrail).
//! - `--no-cull` : tout est dessiné dans chaque vue (référence « avant »).
//! - `--detail` (phase 92) : le mobilier de la ville devient des objets détaillés (rochers
//!   et bornes lisses de 2 000 à 4 600 triangles) au lieu de cubes.
//! - `--no-lod` : toujours le modèle complet (référence « avant » de la phase 92).
//! - `--no-hlod` : pas de fusion des carrés lointains (HLOD).
//! - `--no-occlusion` : pas d'occlusion Hi-Z sur le GPU (référence « avant » de la phase 93).
//! - Phase 97 : `--no-early` coupe la soumission anticipée de Lueur, `--no-spread` met à
//!   jour toutes les cascades de Lueur à chaque image ; `--latency N` garde N images en
//!   vol comme un jeu (sans : attente du GPU après chaque image, temps de bout en bout).
//!   Le temps de chaque image donne la médiane, le 99ᵉ centile et les saccades.
//! - Phase 95 : `--no-shadow-cache` redessine toutes les cartes d'ombre à chaque image
//!   (référence « avant ») ; `--walk` fait marcher la caméra (1,5 m/s à 60 images/s, en
//!   tournant lentement) ; `--movers N` fait bouger N petits objets à chaque image.

use std::time::Instant;

use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use se_render::{
    AntiAliasing, Camera3d, Frame3d, FrameStats, MaterialOverride, MeshData, ModelData,
    ModelInstance, OffscreenRenderer, PointLight, PostSettings, Quality, Upscaling, Vertex3d,
};

/// Objet lisse détaillé : sphère déformée (`bumps` > 0, rocher) ou colonne arrondie.
fn detailed(rings: u32, segments: u32, column: bool) -> ModelData {
    let mut vertices = Vec::new();
    for r in 0..=rings {
        let theta = std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..segments {
            let phi = std::f32::consts::TAU * s as f32 / segments as f32;
            let dir = match r {
                0 => Vec3::Y,
                r if r == rings => Vec3::NEG_Y,
                _ => Vec3::new(
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ),
            };
            let (position, normal) = if column {
                // Colonne : rayon 0,15, hauteur 1, extrémités arrondies.
                let y = 0.5 + 0.5 * dir.y.signum() * dir.y.abs().powf(0.2);
                (
                    Vec3::new(dir.x * 0.15, y.clamp(0.0, 1.0), dir.z * 0.15),
                    dir,
                )
            } else {
                let bump = 1.0 + 0.08 * (phi * 5.0).sin() * (theta * 4.0).cos();
                (dir * 0.5 * bump + Vec3::Y * 0.5, dir)
            };
            vertices.push(Vertex3d {
                position: position.to_array(),
                normal: normal.to_array(),
                uv: [s as f32 / segments as f32, r as f32 / rings as f32],
            });
        }
    }
    // UV en ruban (u = 0) : pas de couture, les niveaux de détail peuvent tout simplifier.
    for v in &mut vertices {
        v.uv = [0.0, v.uv[1]];
    }
    let mut indices = Vec::new();
    for r in 0..rings {
        for s in 0..segments {
            let a = r * segments + s;
            let b = r * segments + (s + 1) % segments;
            indices.extend([a, a + segments, b, b, a + segments, b + segments]);
        }
    }
    let mut model = ModelData::cube(1.0, [1.0; 4]);
    model.origin = if column { "borne" } else { "rocher" }.to_owned();
    model.meshes = vec![MeshData {
        name: model.origin.clone(),
        vertices,
        indices,
        material: 0,
        skin: Vec::new(),
        morph_targets: Vec::new(),
    }];
    model
}

fn lcg(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 33) as f32) / (1u64 << 31) as f32
}

fn tinted(model: se_render::ModelId, transform: Mat4, color: [f32; 3]) -> ModelInstance {
    let mut i = ModelInstance::new(model, transform);
    i.material = Some(MaterialOverride {
        base_color: [color[0], color[1], color[2], 1.0],
        ..MaterialOverride::default()
    });
    i
}

/// 1000 cubes opaques serrés (banc Vitrail en opaque).
fn dense(cube: se_render::ModelId, ground: se_render::ModelId) -> (Vec<ModelInstance>, Camera3d) {
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    let mut seed = 75u64;
    for _ in 0..1000 {
        let pos = Vec3::new(
            (lcg(&mut seed) - 0.5) * 8.0,
            0.3 + lcg(&mut seed) * 4.0,
            (lcg(&mut seed) - 0.5) * 6.0,
        );
        let rot = Quat::from_euler(
            glam::EulerRot::XYZ,
            lcg(&mut seed) * 6.3,
            lcg(&mut seed) * 6.3,
            lcg(&mut seed) * 6.3,
        );
        let scale = Vec3::new(
            0.15 + lcg(&mut seed) * 0.6,
            0.15 + lcg(&mut seed) * 0.6,
            0.02 + lcg(&mut seed) * 0.2,
        );
        let color = [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)];
        instances.push(tinted(
            cube,
            Mat4::from_scale_rotation_translation(scale, rot, pos),
            color,
        ));
    }
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 7.0), Vec3::new(0.0, 1.8, 0.0));
    (instances, camera)
}

/// Ville de 1 km : immeubles en îlots, mobilier urbain, petits objets.
fn city(
    cube: se_render::ModelId,
    ground: se_render::ModelId,
    objects: usize,
    props: &[se_render::ModelId],
) -> (Vec<ModelInstance>, Camera3d) {
    let mut instances = vec![ModelInstance::new(
        ground,
        Mat4::from_scale(Vec3::new(20.0, 1.0, 20.0)),
    )];
    let mut seed = 91u64;
    let block = 40.0;
    let street = 12.0;
    let blocks = 20;
    let half = blocks as f32 * (block + street) * 0.5;
    let buildings = objects / 10;
    for _ in 0..buildings {
        let bx = (lcg(&mut seed) * blocks as f32).floor();
        let bz = (lcg(&mut seed) * blocks as f32).floor();
        let x = -half + bx * (block + street) + street + lcg(&mut seed) * (block - 8.0);
        let z = -half + bz * (block + street) + street + lcg(&mut seed) * (block - 8.0);
        let w = 4.0 + lcg(&mut seed) * 8.0;
        let d = 4.0 + lcg(&mut seed) * 8.0;
        let h = 4.0 + lcg(&mut seed) * 40.0;
        let g = 0.4 + lcg(&mut seed) * 0.4;
        instances.push(tinted(
            cube,
            Mat4::from_scale_rotation_translation(
                Vec3::new(w, h, d),
                Quat::IDENTITY,
                Vec3::new(x, h * 0.5, z),
            ),
            [g, g * 0.95, g * 0.9],
        ));
    }
    // Mobilier et petits objets dans les rues et les cours.
    while instances.len() < objects + 1 {
        let x = (lcg(&mut seed) - 0.5) * 2.0 * half;
        let z = (lcg(&mut seed) - 0.5) * 2.0 * half;
        let s = 0.1 + lcg(&mut seed) * lcg(&mut seed) * 1.5;
        let color = [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)];
        let turn = lcg(&mut seed) * 6.3;
        let model = if props.is_empty() {
            cube
        } else {
            props[instances.len() % props.len()]
        };
        // Les objets détaillés ont leur base à y = 0 ; le cube est centré.
        let lift = if props.is_empty() { s * 0.5 } else { 0.0 };
        instances.push(tinted(
            model,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(s),
                Quat::from_rotation_y(turn),
                Vec3::new(x, lift, z),
            ),
            color,
        ));
    }
    let camera = Camera3d {
        far: 2000.0,
        ..Camera3d::look_at(Vec3::new(-half + 6.0, 1.7, 0.0), Vec3::new(0.0, 4.0, 0.0))
    };
    (instances, camera)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let (w, h) = value("--size")
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1920u32, 1080u32));
    let quality = if has("--low") {
        Quality::Low
    } else if has("--ultra") {
        Quality::Ultra
    } else if has("--high") {
        Quality::High
    } else {
        Quality::Medium
    };
    let mut post = PostSettings::preset(quality);
    if has("--no-lueur") {
        post.lueur.enabled = false;
    }
    if has("--no-shadows") {
        post.shadows.enabled = false;
    }
    if has("--no-cull") {
        post.culling.enabled = false;
    }
    if has("--full-res-effects") {
        post.half_res_effects = false;
    }
    if has("--unfused") {
        // Netteté invisible (< 1/255) : force la passe finale séparée d'avant la phase 96.
        post.sharpen = 1e-4;
    }
    if let Some(aa) = value("--aa") {
        post.anti_aliasing = match aa.as_str() {
            "none" => AntiAliasing::None,
            "fxaa" => AntiAliasing::Fxaa,
            "smaa" => AntiAliasing::Smaa,
            "taa" => AntiAliasing::Taa,
            other => anyhow::bail!("AA « {other} » inconnu, valeurs : none, fxaa, smaa, taa"),
        };
    }
    if has("--no-shadow-cache") {
        post.shadows.cache = false;
    }
    if has("--no-lod") {
        post.culling.lod_error_px = 0.0;
    }
    if has("--no-occlusion") {
        post.culling.occlusion = false;
    }
    if has("--no-hlod") {
        post.culling.hlod_distance = 0.0;
    }
    if has("--no-early") {
        post.cadence.early_submit = false;
    }
    if has("--no-spread") {
        post.cadence.spread_lueur = false;
    }
    let latency: usize = value("--latency").and_then(|s| s.parse().ok()).unwrap_or(0);
    let scene = value("--scene").unwrap_or_else(|| "dense".to_owned());
    let objects: usize = value("--objects")
        .and_then(|s| s.parse().ok())
        .unwrap_or(50_000);
    let frames: u32 = value("--frames").and_then(|s| s.parse().ok()).unwrap_or(30);
    let continuous = !has("--capture");
    let mut renderer = OffscreenRenderer::new(w, h).context("GPU indisponible")?;
    let cube = renderer.load_model(&ModelData::cube(1.0, [1.0; 4]))?;
    let ground = renderer.load_model(&ModelData::plane(60.0, [0.35, 0.36, 0.38, 1.0]))?;
    let (instances, camera) = match scene.as_str() {
        "ville" => {
            let props = if has("--detail") {
                let t = Instant::now();
                let props = vec![
                    renderer.load_model(&detailed(48, 96, false))?,
                    renderer.load_model(&detailed(24, 48, true))?,
                ];
                println!(
                    "objets détaillés chargés (niveaux de détail compris) en {:.0} ms",
                    t.elapsed().as_secs_f64() * 1000.0
                );
                props
            } else {
                Vec::new()
            };
            city(cube, ground, objects, &props)
        }
        "dense" => dense(cube, ground),
        other => anyhow::bail!("scène « {other} » inconnue, scènes existantes : dense, ville"),
    };
    let n_lights: usize = value("--lights").and_then(|s| s.parse().ok()).unwrap_or(0);
    let lights: Vec<PointLight> = (0..n_lights)
        .map(|i| PointLight {
            position: camera.position
                + Vec3::new(4.0 + i as f32 * 6.0, 3.0, (i % 2) as f32 * 6.0 - 3.0),
            color: Vec3::new(1.0, 0.8, 0.6),
            intensity: 20.0,
            range: 12.0,
            shadows: true,
        })
        .collect();
    let upscaling = match (value("--fsr"), value("--taau")) {
        (Some(s), _) => Upscaling::fsr(s.parse().context("--fsr attend une échelle")?),
        (None, Some(s)) => Upscaling::temporal(s.parse().context("--taau attend une échelle")?),
        (None, None) => Upscaling::default(),
    };
    let walk = has("--walk");
    let movers: usize = value("--movers")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
        .min(instances.len().saturating_sub(1));
    let mut moving = instances.clone();
    let mut frame = Frame3d {
        post,
        upscaling,
        continuous,
        point_lights: &lights,
        ..Frame3d::new(camera, &instances)
    };
    // Chauffe : la première image est toujours une capture isolée (caches vides).
    for i in 0..5 {
        frame.continuous = continuous && i > 0;
        renderer.draw_3d(&frame)?;
        renderer.gpu().wait_idle()?;
    }
    // Phase 92 : les carrés lointains se fusionnent (HLOD) au fil des images ; on attend
    // qu'il n'y en ait plus de nouveaux pendant 10 images (400 images au plus).
    if continuous && frame.post.culling.hlod_distance > 0.0 {
        let t = Instant::now();
        let (mut last, mut calm, mut n) = (0, 0, 0);
        while calm < 10 && n < 400 {
            renderer.draw_3d(&frame)?;
            let cells = renderer.gpu_and_renderer_3d()?.1.profile().hlod_cells;
            calm = if cells == last { calm + 1 } else { 0 };
            last = cells;
            n += 1;
        }
        renderer.gpu().wait_idle()?;
        println!(
            "HLOD : {last} carrés fusionnés en {n} images ({:.0} ms)",
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
    // Chauffe de Lueur : en régime calme (après la convergence rapide d'une demi-seconde
    // simulée), le travail est réparti sur plusieurs images.
    for _ in 0..40 {
        renderer.draw_3d(&frame)?;
        renderer.gpu().wait_idle()?;
    }
    let mut stats = FrameStats::new(frames as usize);
    let mut in_flight = std::collections::VecDeque::new();
    let begin = Instant::now();
    let mut last = begin;
    for step in 0..frames {
        let t = step as f32 / 60.0;
        let mut cam = camera;
        if walk {
            let yaw = Quat::from_rotation_y(t * 0.15);
            let forward = yaw * (camera.target - camera.position);
            cam.position = camera.position + forward.normalize_or_zero() * (1.5 * t);
            cam.target = cam.position + forward;
        }
        for (k, m) in moving.iter_mut().enumerate().skip(1).take(movers) {
            let dx = (t * 2.0 + k as f32).sin() * 0.05;
            m.transform = Mat4::from_translation(Vec3::new(dx, 0.0, 0.0)) * m.transform;
        }
        let f = Frame3d {
            camera: cam,
            instances: if movers > 0 { &moving } else { &instances },
            ..frame.clone()
        };
        renderer.draw_3d(&f)?;
        if latency == 0 {
            renderer.gpu().wait_idle()?;
        } else {
            // Comme un jeu : au plus `latency` images en vol.
            in_flight.push_back(renderer.gpu().queue.submit(std::iter::empty()));
            if in_flight.len() > latency
                && let Some(index) = in_flight.pop_front()
            {
                let _ = renderer.gpu().device.poll(wgpu::PollType::Wait {
                    submission_index: Some(index),
                    timeout: None,
                });
            }
        }
        let now = Instant::now();
        stats.record((now - last).as_secs_f32() * 1000.0);
        last = now;
    }
    renderer.gpu().wait_idle()?;
    let ms = begin.elapsed().as_secs_f64() * 1000.0 / f64::from(frames.max(1));
    let cadence = stats.summary();
    let summary = renderer.gpu().adapter_summary();
    let (gpu, r3d) = renderer.gpu_and_renderer_3d()?;
    let profile = r3d.collect_profile(gpu).clone();
    println!(
        "{summary} — scène {scene}, {} objets, {w}x{h}, préréglage {quality:?}, {upscaling:?}, {}, culling {}, cache d'ombres {}{}{} : {ms:.2} ms par image ({:.1} FPS)",
        instances.len(),
        if continuous {
            "images continues"
        } else {
            "captures isolées"
        },
        if frame.post.culling.enabled {
            "actif"
        } else {
            "coupé"
        },
        if frame.post.shadows.cache {
            "actif"
        } else {
            "coupé"
        },
        if walk { ", caméra qui marche" } else { "" },
        if movers > 0 {
            format!(", {movers} objets qui bougent")
        } else {
            String::new()
        },
        1000.0 / ms
    );
    println!(
        "cadence : médiane {:.2} ms, 95ᵉ centile {:.2} ms, 99ᵉ centile {:.2} ms, pire {:.2} ms, écart type {:.2} ms, {} saccades ; {} ; Lueur : {} cascade(s) à la dernière image ; images en vol : {}",
        cadence.p50_ms,
        cadence.p95_ms,
        cadence.p99_ms,
        cadence.max_ms,
        cadence.jitter_ms,
        cadence.stutters,
        if profile.early_submit {
            "Lueur soumis en avance"
        } else {
            "un seul lot"
        },
        profile.lueur_cascades_updated,
        if latency == 0 {
            "1 (attente après chaque image)".to_owned()
        } else {
            latency.to_string()
        },
    );
    println!("{}", profile.summary());
    if let Some(path) = value("--png") {
        std::fs::write(&path, renderer.render_3d(&frame)?.to_png()?)?;
        println!("image : {path}");
    }
    Ok(())
}
