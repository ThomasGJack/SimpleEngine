//! Phase 91 (Tamis) : banc d'essai du rendu de base avec beaucoup d'objets, hors écran,
//! avec le profil de chaque passe (temps GPU) et les objets dessinés ou écartés.
//!
//! `cargo run --release -p se_render --example tamis -- [--scene dense|ville|vram]
//! [--objects N] [--low|--high] [--size 1920x1080] [--fsr 0.67] [--no-cull]
//! [--capture] [--no-lueur] [--no-shadows] [--lights N] [--frames N] [--png image.png]
//! [--models N] [--tex 2048] [--budget 1024] [--no-stream] [--auto-quality 16.7]
//! [--ultra] [--taau 0.67] [--aa none|fxaa|smaa|taa] [--full-res-effects] [--unfused]
//! [--detail] [--no-lod] [--no-hlod] [--no-early] [--no-spread] [--latency N]
//! [--no-shadow-cache] [--walk] [--movers N] [--no-occlusion] [--merge-profile] [--set JSON] [--still]`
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
//! - `vram` (phase 94) : `--models` modèles uniques (256 par défaut), chacun avec sa propre
//!   texture de `--tex` pixels de côté (2048 : 16 Mo, 4 Go en tout), le long d'une avenue
//!   que la caméra parcourt en entier à `--speed` m/s (20 par défaut). Le streaming garde la mémoire vidéo des modèles sous
//!   `--budget` Mo ; le banc affiche le temps d'image médian, le 99e centile, le pire, les
//!   saccades (images plus de deux fois plus longues que la médiane) et la plus haute
//!   occupation. `--no-stream` : tout reste en mémoire vidéo (référence « avant »).
//! - `--no-cull` : tout est dessiné dans chaque vue (référence « avant »).
//! - `--auto-quality MS` : budget de temps par image (qualité baissée automatiquement).
//! - `--detail` (phase 92) : le mobilier de la ville devient des objets détaillés (rochers
//!   et bornes lisses de 2 000 à 4 600 triangles) au lieu de cubes.
//! - `--no-lod` : toujours le modèle complet (référence « avant » de la phase 92).
//! - `--set '{"ssr":{"enabled":false}}'` : change des champs de `PostSettings` (mêmes noms que
//!   `set_render_effect`).
//! - `--still` : une seule capture isolée, écrite dans `--png`, sans mesure.
//! - `--merge-profile` : profil de la pire image pendant la fusion des carrés lointains.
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
    AntiAliasing, Camera3d, Frame3d, FrameStats, ImageData, InstanceList, MaterialOverride,
    MeshData, ModelData, ModelInstance, OffscreenRenderer, PointLight, PostSettings, Quality,
    Upscaling, Vertex3d,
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
        detail: Vec::new(),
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

/// Texture unique d'un modèle du banc `vram` : damier coloré propre à `seed`.
fn unique_texture(side: u32, seed: u32) -> Result<ImageData> {
    let mut rgba = vec![0u8; (side * side * 4) as usize];
    let tint = [
        (seed.wrapping_mul(97) % 200 + 55) as u8,
        (seed.wrapping_mul(57) % 200 + 55) as u8,
        (seed.wrapping_mul(31) % 200 + 55) as u8,
    ];
    let cell = (side / 16).max(1);
    for y in 0..side {
        for x in 0..side {
            let dark = ((x / cell) + (y / cell)).is_multiple_of(2);
            let o = ((y * side + x) * 4) as usize;
            for k in 0..3 {
                rgba[o + k] = if dark { tint[k] / 3 } else { tint[k] };
            }
            rgba[o + 3] = 255;
        }
    }
    Ok(ImageData::from_rgba(side, side, rgba)?)
}

/// Banc `vram` : avenue de modèles uniques texturés, caméra qui avance.
fn vram_scene(
    renderer: &mut OffscreenRenderer,
    models: u32,
    side: u32,
) -> Result<(Vec<ModelInstance>, Camera3d)> {
    let ground = renderer.load_model(&ModelData::plane(60.0, [0.35, 0.36, 0.38, 1.0]))?;
    let mut instances = vec![ModelInstance::new(
        ground,
        Mat4::from_scale(Vec3::new(1.0, 1.0, 40.0)),
    )];
    for i in 0..models {
        let mut data = ModelData::cube(1.0, [1.0; 4]);
        data.images = vec![unique_texture(side, i)?];
        for m in &mut data.materials {
            m.base_color_texture = Some(0);
        }
        data.origin = format!("vram_{i}");
        let id = renderer.load_model(&data)?;
        let side_x = if i.is_multiple_of(2) { -5.0 } else { 5.0 };
        let z = -((i / 2) as f32) * 6.0;
        instances.push(ModelInstance::new(
            id,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(3.0),
                Quat::from_rotation_y(0.4),
                Vec3::new(side_x, 1.5, z),
            ),
        ));
    }
    let camera = Camera3d {
        far: 2000.0,
        ..Camera3d::look_at(Vec3::new(0.0, 1.7, 10.0), Vec3::new(0.0, 1.7, -100.0))
    };
    Ok((instances, camera))
}

/// Remplace dans `base` les champs présents dans `patch` (objets fusionnés).
fn merge(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(base), serde_json::Value::Object(patch)) => {
            for (key, value) in patch {
                merge(base.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (base, patch) => *base = patch,
    }
}

/// Médiane, 99e centile et pire temps d'une liste (ms).
fn percentiles(times: &[f64]) -> (f64, f64, f64) {
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = |q: f64| {
        sorted
            .get(((sorted.len() as f64 - 1.0) * q).round() as usize)
            .copied()
            .unwrap_or(0.0)
    };
    (at(0.5), at(0.99), sorted.last().copied().unwrap_or(0.0))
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
    if has("--no-stream") {
        post.streaming.enabled = false;
    }
    if let Some(mb) = value("--budget").and_then(|s| s.parse().ok()) {
        post.streaming.budget_mb = mb;
    }
    if let Some(ms) = value("--auto-quality").and_then(|s| s.parse().ok()) {
        post.budget.enabled = true;
        post.budget.target_ms = ms;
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
    if let Some(text) = value("--set") {
        let patch = serde_json::from_str(&text).context("--set attend un objet JSON")?;
        let mut all = serde_json::to_value(&post)?;
        merge(&mut all, patch);
        post = serde_json::from_value(all).context("--set : réglage inconnu")?;
    }
    let latency: usize = value("--latency").and_then(|s| s.parse().ok()).unwrap_or(0);
    let scene = value("--scene").unwrap_or_else(|| "dense".to_owned());
    let objects: usize = value("--objects")
        .and_then(|s| s.parse().ok())
        .unwrap_or(50_000);
    let frames: u32 = value("--frames").and_then(|s| s.parse().ok()).unwrap_or(30);
    let continuous = !has("--capture");
    let mut renderer = OffscreenRenderer::new(w, h).context("GPU indisponible")?;
    if scene == "vram" {
        let models: u32 = value("--models")
            .and_then(|s| s.parse().ok())
            .unwrap_or(256);
        let side: u32 = value("--tex").and_then(|s| s.parse().ok()).unwrap_or(2048);
        let frames: u32 = value("--frames").and_then(|s| s.parse().ok()).unwrap_or(0);
        let speed: f32 = value("--speed")
            .and_then(|s| s.parse().ok())
            .unwrap_or(20.0);
        return run_vram(
            &mut renderer,
            (models, side, frames, speed.max(0.1)),
            post,
            (w, h),
        );
    }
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
        other => {
            anyhow::bail!("scène « {other} » inconnue, scènes existantes : dense, ville, vram")
        }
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
            ..PointLight::default()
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
    // « Rémanence » : la liste dit ce qui change. `--relire` mesure sans.
    let keeps = !has("--relire");
    let instances = InstanceList::from(instances);
    let mut moving = instances.clone();
    let mut frame = Frame3d {
        post,
        upscaling,
        continuous,
        point_lights: &lights,
        unchanged: keeps.then(|| (&instances).into()),
        ..Frame3d::new(camera, &instances)
    };
    if has("--still") {
        let path = value("--png").unwrap_or_else(|| "tamis.png".to_owned());
        frame.continuous = false;
        std::fs::write(&path, renderer.render_3d(&frame)?.to_png()?)?;
        println!("image : {path}");
        return Ok(());
    }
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
        let mut pace = FrameStats::new(400);
        let mut worst = (0.0_f32, String::new());
        while calm < 10 && n < 400 {
            let begin = Instant::now();
            renderer.draw_3d(&frame)?;
            renderer.gpu().wait_idle()?;
            let ms = begin.elapsed().as_secs_f32() * 1000.0;
            pace.record(ms);
            let profile = renderer.gpu_and_renderer_3d()?.1.profile();
            let cells = profile.hlod_cells;
            if ms > worst.0 {
                worst = (ms, profile.summary());
            }
            calm = if cells == last { calm + 1 } else { 0 };
            last = cells;
            n += 1;
        }
        renderer.gpu().wait_idle()?;
        println!(
            "HLOD : {last} carrés fusionnés en {n} images ({:.0} ms)",
            t.elapsed().as_secs_f64() * 1000.0
        );
        let pace = pace.summary();
        println!(
            "pendant la fusion : médiane {:.2} ms, 95ᵉ centile {:.2} ms, pire {:.2} ms",
            pace.p50_ms, pace.p95_ms, pace.max_ms
        );
        if has("--merge-profile") {
            println!("pire image de la fusion ({:.2} ms) :\n{}", worst.0, worst.1);
        }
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
        for k in 1..=movers {
            let dx = (t * 2.0 + k as f32).sin() * 0.05;
            let m = &mut moving[k];
            m.transform = Mat4::from_translation(Vec3::new(dx, 0.0, 0.0)) * m.transform;
        }
        let shown = if movers > 0 { &moving } else { &instances };
        let f = Frame3d {
            camera: cam,
            instances: shown,
            unchanged: keeps.then(|| shown.into()),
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

/// Banc `vram` (phase 94) : parcours d'une avenue de modèles uniques, temps de chaque image.
fn run_vram(
    renderer: &mut OffscreenRenderer,
    (models, side, frames, speed): (u32, u32, u32, f32),
    post: PostSettings,
    (w, h): (u32, u32),
) -> Result<()> {
    // Une image vide d'abord : son budget sert déjà pendant le chargement.
    let warm_instances: Vec<ModelInstance> = Vec::new();
    let warm = Frame3d {
        post: post.clone(),
        ..Frame3d::new(Camera3d::default(), &warm_instances)
    };
    renderer.draw_3d(&warm)?;
    let load = Instant::now();
    let (instances, start) = vram_scene(renderer, models, side)?;
    let load_s = load.elapsed().as_secs_f64();
    let dt = 1.0 / 60.0;
    // Par défaut : assez d'images pour parcourir toute l'avenue.
    let length = (models / 2) as f32 * 6.0 + 20.0;
    let frames = if frames == 0 {
        (length / speed / dt).ceil() as u32
    } else {
        frames
    };
    let mut times = Vec::with_capacity(frames as usize);
    let mut worst_resident = 0.0f32;
    let mut over = 0u32;
    let mut last_profile = None;
    for i in 0..frames {
        let travel = Vec3::new(0.0, 0.0, -speed * dt * i as f32);
        let camera = Camera3d {
            position: start.position + travel,
            target: start.target + travel,
            ..start
        };
        let frame = Frame3d {
            post: post.clone(),
            continuous: i > 0,
            dt,
            time: i as f32 * dt,
            ..Frame3d::new(camera, &instances)
        };
        let begin = Instant::now();
        renderer.draw_3d(&frame)?;
        renderer.gpu().wait_idle()?;
        times.push(begin.elapsed().as_secs_f64() * 1000.0);
        let (_, r3d) = renderer.gpu_and_renderer_3d()?;
        let st = &r3d.profile().streaming;
        worst_resident = worst_resident.max(st.resident_mb);
        if st.enabled && st.resident_mb > st.budget_mb {
            over += 1;
        }
        last_profile = Some(r3d.profile().clone());
    }
    // Les premières images envoient ce qui est devant la caméra : mesurées à part.
    let settle = (frames as usize / 10).min(60);
    let (median, p99, worst) = percentiles(times.get(settle..).unwrap_or(&times));
    let stutters = times
        .iter()
        .skip(settle)
        .filter(|&&t| t > median * 2.0)
        .count();
    let (_, p99_start, worst_start) = percentiles(times.get(..settle).unwrap_or(&[]));
    let summary = renderer.gpu().adapter_summary();
    println!(
        "{summary} — scène vram, {models} modèles uniques, {speed} m/s, textures {side}x{side} ({:.0} Mo s'ils étaient tous chargés), {w}x{h}, streaming {}, chargement {load_s:.1} s",
        f64::from(models) * f64::from(side * side * 4) * 1.0 / (1024.0 * 1024.0),
        if post.streaming.enabled {
            format!("actif, budget {} Mo", post.streaming.budget_mb)
        } else {
            "coupé".to_owned()
        }
    );
    println!(
        "{frames} images : médiane {median:.2} ms, 99e centile {p99:.2} ms, pire {worst:.2} ms, {stutters} saccades (> 2× la médiane) ; {settle} premières images : 99e centile {p99_start:.2} ms, pire {worst_start:.2} ms"
    );
    if post.streaming.enabled {
        println!(
            "mémoire vidéo des modèles : plus haute occupation {worst_resident:.0} Mo pour un budget de {} Mo, {over} images au-dessus du budget",
            post.streaming.budget_mb
        );
    }
    if let Some(p) = last_profile {
        println!("{}", p.summary());
    }
    Ok(())
}
