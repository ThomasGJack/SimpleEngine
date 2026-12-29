//! Phase 104 — Rayons : validation du ray tracing matériel complet sur un vrai GPU
//! (lavapipe en CI, NVIDIA / AMD en local) :
//!
//! - reflets ray tracés : un sol presque miroir reflète le cube rouge posé dessus, y compris
//!   sa face cachée de la caméra (le SSR ne voit que l'écran) ;
//! - occlusion ambiante ray tracée : le coin entre deux murs s'assombrit ;
//! - ombres douces : la pénombre s'élargit avec la taille du soleil ;
//! - path tracing temps réel : les échantillons s'accumulent tant que la caméra ne bouge pas
//!   et repartent de zéro quand elle bouge ; l'image n'est jamais noire ;
//! - repli propre : sur un GPU sans ray tracing (ou `SE_RAYTRACING=off`), les mêmes réglages
//!   donnent le rendu classique sans erreur et l'état explique pourquoi.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test --release -p se_render --test rayons -- --nocapture`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, CrowdAgent, DirectionalLight, Frame3d, ImageData, MaterialOverride, ModelData,
    ModelInstance, Mover, OffscreenRenderer, PostSettings, Quality, ShadingModel,
};

const W: u32 = 256;
const H: u32 = 160;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join(format!("rayons_{name}.png")),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

/// Moyenne RGB d'un rectangle (fractions de l'image).
fn mean(image: &ImageData, x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 3] {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let rgba = image.rgba();
    let mut sum = [0.0f32; 3];
    let mut n = 0.0f32;
    for y in (y0 * h as f32) as usize..(y1 * h as f32) as usize {
        for x in (x0 * w as f32) as usize..(x1 * w as f32) as usize {
            let i = (y * w + x) * 4;
            for c in 0..3 {
                sum[c] += f32::from(rgba[i + c]);
            }
            n += 1.0;
        }
    }
    sum.map(|v| v / n.max(1.0))
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Réglages légers (pas de TAA ni de Lueur : seul le ray tracing change entre deux images).
fn settings(rt: bool) -> PostSettings {
    let mut s = PostSettings::preset(Quality::Low);
    s.ssao.enabled = false;
    s.ssr.enabled = false;
    s.ssr.intensity = 1.0;
    s.ray_tracing.enabled = rt;
    // Portée large : l'occlusion se mesure sur une zone de l'image, pas au ras du mur.
    s.ray_tracing.ao_radius = 1.5;
    s
}

struct Scene {
    instances: Vec<ModelInstance>,
}

/// Sol presque miroir, cube rouge, deux murs en coin.
fn scene(renderer: &mut OffscreenRenderer) -> Scene {
    let plane = renderer
        .load_model(&ModelData::plane(40.0, [0.6, 0.6, 0.6, 1.0]))
        .unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0, 1.0, 1.0, 1.0]))
        .unwrap();
    let mirror = MaterialOverride {
        base_color: [0.5, 0.5, 0.5, 1.0],
        metallic: 1.0,
        roughness: 0.05,
        ..MaterialOverride::default()
    };
    let block = |center: Vec3, size: Vec3, color: [f32; 4]| ModelInstance {
        material: Some(MaterialOverride {
            base_color: color,
            roughness: 0.9,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(center) * Mat4::from_scale(size),
        )
    };
    Scene {
        instances: vec![
            ModelInstance {
                material: Some(mirror),
                ..ModelInstance::new(plane, Mat4::IDENTITY)
            },
            block(
                Vec3::new(0.0, 0.75, 0.0),
                Vec3::splat(1.5),
                [0.9, 0.05, 0.05, 1.0],
            ),
            // Coin : mur du fond et mur de gauche.
            block(
                Vec3::new(-1.0, 1.5, -4.0),
                Vec3::new(8.0, 3.0, 0.3),
                [0.8, 0.8, 0.8, 1.0],
            ),
            block(
                Vec3::new(-5.0, 1.5, -1.0),
                Vec3::new(0.3, 3.0, 6.0),
                [0.8, 0.8, 0.8, 1.0],
            ),
        ],
    }
}

fn camera() -> Camera3d {
    Camera3d::look_at(Vec3::new(3.5, 2.5, 6.0), Vec3::new(-1.0, 0.6, -1.0))
}

fn light() -> DirectionalLight {
    DirectionalLight {
        direction: Vec3::new(-0.3, -1.0, -0.45).normalize(),
        ..DirectionalLight::default()
    }
}

fn frame<'a>(instances: &'a [ModelInstance], post: PostSettings, camera: Camera3d) -> Frame3d<'a> {
    Frame3d {
        light: light(),
        post,
        continuous: true,
        ..Frame3d::new(camera, instances)
    }
}

/// Rend plusieurs images continues (historique du débruitage) et garde la dernière.
fn settle(renderer: &mut OffscreenRenderer, f: &Frame3d<'_>, frames: u32) -> ImageData {
    for _ in 1..frames {
        renderer.draw_3d(f).unwrap();
    }
    renderer.render_3d(f).unwrap()
}

#[test]
fn ray_traced_reflections_ao_and_shadows_or_clean_fallback() {
    let Ok(mut renderer) = OffscreenRenderer::new(W, H) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let support = renderer.gpu().ray_tracing();
    println!(
        "{} : ray tracing {} ({})",
        renderer.gpu().adapter_summary(),
        support.ray_query,
        support.reason
    );
    let s = scene(&mut renderer);
    let off = settle(
        &mut renderer,
        &frame(&s.instances, settings(false), camera()),
        2,
    );
    save("off", &off);
    // Assez d'images pour que la lumière rebondie (un rebond de plus par image) soit installée :
    // les images suivantes se comparent alors entre elles.
    let on = settle(
        &mut renderer,
        &frame(&s.instances, settings(true), camera()),
        72,
    );
    save("on", &on);
    let stats = renderer.renderer_3d().unwrap().ray_tracing_stats().clone();
    println!("{}", stats.to_json());

    if !support.ray_query {
        // Repli : rien n'est tracé, le rendu reste le rendu classique, l'état dit pourquoi.
        assert!(
            !stats.shadows && !stats.reflections && !stats.ao,
            "{stats:?}"
        );
        assert!(stats.status.contains("repli"), "{}", stats.status);
        assert!(!stats.fallbacks.is_empty(), "{stats:?}");
        let diff =
            (luma(mean(&on, 0.0, 0.0, 1.0, 1.0)) - luma(mean(&off, 0.0, 0.0, 1.0, 1.0))).abs();
        assert!(
            diff < 1.0,
            "le repli doit donner le rendu classique ({diff})"
        );
        return;
    }
    assert!(
        stats.shadows && stats.reflections && stats.ao && stats.denoise,
        "{stats:?}"
    );
    assert_eq!(
        stats.trace_size,
        [W.div_ceil(2), H.div_ceil(2)],
        "mi-résolution"
    );
    assert!(stats.instances >= 4, "{stats:?}");

    // Reflet du cube rouge dans le sol, juste devant lui (bas de l'image, au centre).
    let floor = (0.38, 0.72, 0.6, 0.9);
    let red_off = mean(&off, floor.0, floor.1, floor.2, floor.3);
    let red_on = mean(&on, floor.0, floor.1, floor.2, floor.3);
    println!("sol devant le cube : sans RT {red_off:?}, avec RT {red_on:?}");
    let redness = |c: [f32; 3]| c[0] - 0.5 * (c[1] + c[2]);
    assert!(
        redness(red_on) > redness(red_off) + 8.0,
        "le sol miroir doit refléter le cube rouge : {red_off:?} → {red_on:?}"
    );

    // Occlusion : le pied du coin (mur du fond + mur de gauche + sol) s'assombrit, à
    // reflets et exposition égaux (seule l'AO change entre les deux images).
    let mut with_ao = settings(true);
    with_ao.exposure.auto = false;
    let mut no_ao = with_ao.clone();
    no_ao.ray_tracing.ao = false;
    let occluded = settle(&mut renderer, &frame(&s.instances, with_ao, camera()), 12);
    let without = settle(&mut renderer, &frame(&s.instances, no_ao, camera()), 12);
    let corner = (0.39, 0.45, 0.45, 0.5);
    let c_off = luma(mean(&without, corner.0, corner.1, corner.2, corner.3));
    let c_on = luma(mean(&occluded, corner.0, corner.1, corner.2, corner.3));
    let open = (0.75, 0.62, 0.85, 0.7);
    let o_off = luma(mean(&without, open.0, open.1, open.2, open.3));
    let o_on = luma(mean(&occluded, open.0, open.1, open.2, open.3));
    println!("coin : sans AO {c_off:.1}, avec AO {c_on:.1} ; sol dégagé {o_off:.1} → {o_on:.1}");
    // L'occlusion ne retire que la lumière rebondie : le soleil garde ses propres ombres.
    assert!(
        c_on < c_off - 2.0,
        "l'AO RT doit assombrir le coin ({c_off} → {c_on})"
    );
    assert!(
        (o_on - o_off).abs() < 3.0,
        "l'AO ne touche pas le sol dégagé ({o_off} → {o_on})"
    );

    // Ombres douces : un grand soleil adoucit le bord de l'ombre du cube (plus de pixels
    // intermédiaires entre ombre et lumière sur le sol).
    let mut sharp = settings(true);
    sharp.ray_tracing.reflections = false;
    sharp.ray_tracing.ao = false;
    sharp.ray_tracing.shadow_softness = 0.0;
    let mut soft = sharp.clone();
    soft.ray_tracing.shadow_softness = 6.0;
    soft.ray_tracing.shadow_samples = 8;
    let a = settle(&mut renderer, &frame(&s.instances, sharp, camera()), 1);
    let b = settle(&mut renderer, &frame(&s.instances, soft, camera()), 1);
    save("ombre_nette", &a);
    save("ombre_douce", &b);
    assert_ne!(a.rgba(), b.rgba(), "la taille du soleil change la pénombre");
}

#[test]
fn real_time_path_tracing_accumulates_and_restarts_when_camera_moves() {
    let Ok(mut renderer) = OffscreenRenderer::new(W, H) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let support = renderer.gpu().ray_tracing();
    let s = scene(&mut renderer);
    let mut post = settings(true);
    post.ray_tracing.path_tracing = true;
    post.ray_tracing.path_bounces = 2;
    let f = frame(&s.instances, post.clone(), camera());
    let first = settle(&mut renderer, &f, 1);
    let stats = renderer.renderer_3d().unwrap().ray_tracing_stats().clone();
    if !support.ray_query {
        assert!(
            !stats.path_tracing && !stats.fallbacks.is_empty(),
            "{stats:?}"
        );
        return;
    }
    assert!(stats.path_tracing && stats.path_samples == 1, "{stats:?}");
    let later = settle(&mut renderer, &f, 9);
    let n = renderer
        .renderer_3d()
        .unwrap()
        .ray_tracing_stats()
        .path_samples;
    assert_eq!(n, 10, "un échantillon par image continue");
    save("path_1", &first);
    save("path_10", &later);
    let lit = luma(mean(&later, 0.0, 0.0, 1.0, 1.0));
    assert!(lit > 20.0, "image path tracée trop sombre ({lit})");
    // Le bruit baisse : écart moyen entre pixels voisins plus faible après 10 échantillons.
    let noise = |img: &ImageData| {
        let rgba = img.rgba();
        let w = img.width() as usize;
        let mut sum = 0.0f32;
        for y in (H as usize / 2)..(H as usize * 3 / 4) {
            for x in 1..w {
                let i = (y * w + x) * 4;
                sum += (f32::from(rgba[i]) - f32::from(rgba[i - 4])).abs();
            }
        }
        sum
    };
    println!(
        "bruit : 1 éch. {:.0}, 10 éch. {:.0}",
        noise(&first),
        noise(&later)
    );
    assert!(
        noise(&later) <= noise(&first) * 1.05,
        "l'accumulation réduit le bruit"
    );

    // La caméra bouge : on repart de zéro.
    let moved = frame(
        &s.instances,
        post.clone(),
        Camera3d::look_at(Vec3::new(4.0, 2.5, 6.0), Vec3::new(-1.0, 0.6, -1.0)),
    );
    settle(&mut renderer, &moved, 1);
    let n = renderer
        .renderer_3d()
        .unwrap()
        .ray_tracing_stats()
        .path_samples;
    assert_eq!(n, 1, "la caméra a bougé : accumulation relancée");

    // Plafond d'échantillons : l'image se fige.
    post.ray_tracing.path_max_samples = 16;
    let capped = frame(&s.instances, post, camera());
    settle(&mut renderer, &capped, 24);
    let n = renderer
        .renderer_3d()
        .unwrap()
        .ray_tracing_stats()
        .path_samples;
    assert_eq!(n, 16, "plafond respecté");
}

#[test]
fn capture_frame_traces_more_rays_without_history() {
    let Ok(mut renderer) = OffscreenRenderer::new(W, H) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let s = scene(&mut renderer);
    // Image unique (capture MCP) : pas d'historique, mais un résultat propre quand même.
    let f = Frame3d {
        light: light(),
        post: PostSettings::preset(Quality::Ultra),
        ..Frame3d::new(camera(), &s.instances)
    };
    let image = renderer.render_3d(&f).unwrap();
    save("capture_ultra", &image);
    let lit = luma(mean(&image, 0.0, 0.0, 1.0, 1.0));
    assert!(lit > 20.0, "capture trop sombre ({lit})");
}

/// Phases 92 et 104 : les objets lointains fusionnés (HLOD) restent dans les ombres et les
/// reflets ray tracés.
#[test]
fn merged_far_objects_stay_in_ray_traced_shadows_and_reflections() {
    let Ok(mut renderer) = OffscreenRenderer::new(W, H) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("pas de ray tracing matériel : test ignoré");
        return;
    }
    let plane = renderer
        .load_model(&ModelData::plane(400.0, [0.6, 0.6, 0.6, 1.0]))
        .unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let mut instances = vec![ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.5, 0.5, 0.5, 1.0],
            metallic: 1.0,
            roughness: 0.05,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    }];
    // Rangée de tours rouges à une centaine de mètres.
    for k in 0..12 {
        instances.push(ModelInstance {
            material: Some(MaterialOverride {
                base_color: [0.9, 0.05, 0.05, 1.0],
                roughness: 0.9,
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(
                cube,
                Mat4::from_translation(Vec3::new(k as f32 * 8.0 - 44.0, 10.0, -100.0))
                    * Mat4::from_scale(Vec3::new(5.0, 20.0, 5.0)),
            )
        });
    }
    let view = Camera3d {
        far: 600.0,
        ..Camera3d::look_at(Vec3::new(0.0, 12.0, 0.0), Vec3::new(0.0, 0.0, -90.0))
    };
    let mut apart = settings(true);
    apart.culling.hlod_distance = 0.0;
    let mut merged = settings(true);
    merged.culling.hlod_distance = 50.0;
    let a = settle(&mut renderer, &frame(&instances, apart, view), 30);
    let b = settle(&mut renderer, &frame(&instances, merged, view), 60);
    save("hlod_separes", &a);
    save("hlod_fusionnes", &b);
    let profile = renderer.renderer_3d().unwrap().profile().clone();
    assert!(profile.hlod_merged >= 12, "{}", profile.summary());
    let traced = renderer
        .renderer_3d()
        .unwrap()
        .ray_tracing_stats()
        .instances;
    assert_eq!(traced, 1 + profile.hlod_cells, "{}", profile.summary());
    let changed = a
        .rgba()
        .chunks(4)
        .zip(b.rgba().chunks(4))
        .filter(|(x, y)| (0..3).any(|c| x[c].abs_diff(y[c]) > 24))
        .count();
    println!("fusion des tours : {changed} pixels changent");
    assert!(
        changed * 50 < (W * H) as usize,
        "la fusion change {changed} pixels des ombres ou reflets"
    );
}

/// Petits objets loin sous le sol, que rien ne montre : ils ne font que compter.
fn hidden(model: se_render::ModelId, count: u16) -> impl Iterator<Item = ModelInstance> {
    (0..count).map(move |i| {
        let place = Vec3::new(f32::from(i % 50), -30.0, f32::from(i / 50));
        let size = Mat4::from_scale(Vec3::splat(0.1));
        ModelInstance::new(model, Mat4::from_translation(place) * size)
    })
}

/// Phase 65 : dans une grande scène, ce qui bouge a sa propre TLAS. Le décor n'est refait qu'au départ de l'objet, et
/// l'image est au bit près celle d'une scène construite d'un bloc.
#[test]
fn moving_objects_leave_the_scenery_structure_alone_without_changing_the_image() {
    let build = || {
        let mut renderer = OffscreenRenderer::new(W, H).ok()?;
        let mut instances = scene(&mut renderer).instances;
        let car = renderer
            .load_model(&ModelData::cube(1.0, [0.1, 0.3, 0.9, 1.0]))
            .unwrap();
        // Même modèle, garée : elle reste dans le décor.
        instances.push(ModelInstance::new(
            car,
            Mat4::from_translation(Vec3::new(-2.5, 0.5, 2.0)),
        ));
        instances.extend(hidden(car, 2_001));
        instances.push(ModelInstance::new(car, Mat4::IDENTITY));
        Some((renderer, instances))
    };
    let (Some((mut moved, mut instances)), Some((mut still, _))) = (build(), build()) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !moved.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return;
    }
    let mut post = settings(true);
    post.lueur.enabled = true;
    let last = instances.len() - 1;
    let mut started = [0; 2];
    for i in 0..12u16 {
        let x = 1.6 + 0.05 * f32::from(i);
        instances[last].transform = Mat4::from_translation(Vec3::new(x, 0.5, 1.5));
        moved
            .draw_3d(&frame(&instances, post.clone(), camera()))
            .unwrap();
        if i == 2 {
            started = moved.renderer_3d().unwrap().ray_tracing_stats().rebuilds;
        }
    }
    let stats = moved.renderer_3d().unwrap().ray_tracing_stats().clone();
    assert_eq!(stats.rebuilds[0], started[0], "décor refait : {stats:?}");
    assert_eq!(stats.rebuilds[1], started[1] + 9, "{stats:?}");
    assert_eq!(stats.instances as usize, instances.len());

    // Même nombre d'images (le bruit des rayons en dépend), objet immobile dès le départ : tout
    // est dans la TLAS du décor. La capture est isolée, sans historique, et sans Lueur.
    for _ in 0..12 {
        still
            .draw_3d(&frame(&instances, post.clone(), camera()))
            .unwrap();
    }
    let rebuilds = still.renderer_3d().unwrap().ray_tracing_stats().rebuilds;
    assert_eq!(rebuilds, [1, 1]);
    let capture = Frame3d {
        continuous: false,
        ..frame(&instances, settings(true), camera())
    };
    let a = moved.render_3d(&capture).unwrap();
    let b = still.render_3d(&capture).unwrap();
    save("mobile", &a);
    let differing = a.rgba().iter().zip(b.rgba()).filter(|(x, y)| x != y);
    assert_eq!(differing.count(), 0, "l'image change avec deux TLAS");

    // Même chose pour l'image de référence, qui lit les objets par leur numéro dans les TLAS.
    let mut path = settings(true);
    path.ray_tracing.path_tracing = true;
    let capture = Frame3d {
        continuous: false,
        ..frame(&instances, path, camera())
    };
    let a = moved.render_3d(&capture).unwrap();
    let b = still.render_3d(&capture).unwrap();
    save("mobile_reference", &a);
    let differing = a.rgba().iter().zip(b.rgba()).filter(|(x, y)| x != y);
    assert_eq!(differing.count(), 0, "la référence change avec deux TLAS");
    assert!(
        moved
            .renderer_3d()
            .unwrap()
            .ray_tracing_stats()
            .path_tracing
    );
}

/// Phase 194 : une petite scène qui bouge tient dans une seule structure. Des objets arrivent puis
/// partent, et elle passe deux fois la limite : l'image, historique compris, reste au bit près celle
/// d'une scène qui ne la passe jamais, et une seule reconstruction s'ajoute à chaque passage.
#[test]
fn crossing_the_one_structure_limit_does_not_change_the_image() {
    let run = |count: fn(u16) -> u16| {
        let mut renderer = OffscreenRenderer::new(W, H).ok()?;
        if !renderer.gpu().ray_tracing().ray_query {
            return None;
        }
        let mut instances = scene(&mut renderer).instances;
        let cube = ModelData::cube(1.0, [0.1, 0.3, 0.9, 1.0]);
        let car = renderer.load_model(&cube).unwrap();
        let first = instances.len();
        let mut images = Vec::new();
        let mut rebuilds = Vec::new();
        let mut slowest = 0.0f32;
        for i in 0..18u16 {
            instances.truncate(first);
            let x = 1.6 + 0.05 * f32::from(i);
            let place = Mat4::from_translation(Vec3::new(x, 0.5, 1.5));
            instances.push(ModelInstance::new(car, place));
            instances.extend(hidden(car, count(i)));
            let f = frame(&instances, settings(true), camera());
            images.push(renderer.render_3d(&f).unwrap());
            let r = renderer.renderer_3d().unwrap();
            rebuilds.push(r.ray_tracing_stats().rebuilds);
            if i > 2 {
                slowest = slowest.max(r.profile().cpu_ms);
            }
        }
        Some((images, rebuilds, slowest))
    };
    let steady = run(|_| 1_900);
    let crossing = run(|i| if (6..12).contains(&i) { 2_010 } else { 1_900 });
    let (Some(steady), Some(crossing)) = (steady, crossing) else {
        eprintln!("pas de ray tracing : test ignoré");
        return;
    };
    for (i, (a, b)) in steady.0.iter().zip(&crossing.0).enumerate() {
        let differing = a.rgba().iter().zip(b.rgba()).filter(|(x, y)| x != y);
        assert_eq!(differing.count(), 0, "l'image {i} change");
    }
    eprintln!(
        "processeur, image la plus lente : {:.2} ms sans passage, {:.2} avec ; structures refaites {:?}",
        steady.2, crossing.2, crossing.1
    );
    // Au-delà de la limite, seule la petite structure est refaite.
    assert_eq!(crossing.1[6][0], crossing.1[5][0] + 1, "{:?}", crossing.1);
    assert!(crossing.1[7..12].iter().all(|r| r[0] == crossing.1[7][0]));
}

/// Un objet mou se déforme sans que son repère bouge : les rayons suivent sa nouvelle forme. Sa
/// structure refaite sans celle qui la contient, l'image entière était refusée par le pilote.
#[test]
fn an_object_reshaped_in_place_keeps_its_rays() {
    let cube = ModelData::cube(1.0, [0.9, 0.1, 0.1, 1.0]);
    let mut flat = cube.clone();
    for v in &mut flat.meshes[0].vertices {
        v.position[1] *= 0.3;
    }
    let build = |model: &ModelData| {
        let mut renderer = OffscreenRenderer::new(W, H).ok()?;
        let mut instances = scene(&mut renderer).instances;
        let soft = renderer.load_model(model).unwrap();
        instances.push(ModelInstance::new(
            soft,
            Mat4::from_translation(Vec3::new(1.6, 0.5, 1.5)),
        ));
        Some((renderer, instances, soft))
    };
    let (Some((mut bent, instances, soft)), Some((mut known, _, _))) = (build(&cube), build(&flat))
    else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !bent.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return;
    }
    let post = settings(true);
    for squash in [1.0, 0.8, 0.5, 0.3] {
        let mut vertices = cube.meshes[0].vertices.clone();
        for v in &mut vertices {
            v.position[1] *= squash;
        }
        let (gpu, three) = bent.gpu_and_renderer_3d().unwrap();
        three.update_mesh_vertices(gpu, soft, 0, &vertices).unwrap();
        bent.draw_3d(&frame(&instances, post.clone(), camera()))
            .unwrap();
        known
            .draw_3d(&frame(&instances, post.clone(), camera()))
            .unwrap();
    }
    let report = bent.gpu().health.report();
    assert_eq!(report.validation_errors, 0, "{:?}", report.last_error);
    let capture = Frame3d {
        continuous: false,
        ..frame(&instances, post, camera())
    };
    let (a, b) = (
        bent.render_3d(&capture).unwrap(),
        known.render_3d(&capture).unwrap(),
    );
    save("deforme_sur_place", &a);
    let off = a.rgba().iter().zip(b.rgba()).filter(|(x, y)| x != y);
    assert_eq!(off.count(), 0, "l'image garde l'ancienne forme");
}

/// Phase 105 : dès la première image d'une grande scène, les objets lointains qui vont être
/// fusionnés attendent hors de la structure des rayons ; ceux d'un carré qui bouge y restent.
#[test]
fn far_scenery_waits_for_its_merge_outside_the_ray_structure() {
    let Ok(mut renderer) = OffscreenRenderer::new(64, 40) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return;
    }
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let side = 150_u16;
    let mut instances: Vec<ModelInstance> = (0..side * side)
        .map(|k| {
            let at = |v: u16| f32::from(v) * 4.0 - 300.0;
            ModelInstance::new(
                cube,
                Mat4::from_translation(Vec3::new(at(k % side), 0.5, at(k / side))),
            )
        })
        .collect();
    let view = Camera3d {
        far: 900.0,
        ..Camera3d::look_at(Vec3::new(0.0, 12.0, 0.0), Vec3::new(0.0, 0.0, -90.0))
    };
    let mut post = settings(true);
    post.culling.hlod_distance = 50.0;
    let mut traced = |instances: &[ModelInstance]| {
        renderer
            .draw_3d(&frame(instances, post.clone(), view))
            .unwrap();
        renderer
            .renderer_3d()
            .unwrap()
            .ray_tracing_stats()
            .instances as usize
    };
    let near = traced(&instances);
    assert!(
        near > 0 && near * 4 < instances.len(),
        "{near} objets sur {} dans la structure des rayons",
        instances.len()
    );
    // Le premier cube, dans un carré lointain, se met à bouger.
    instances[0].transform = Mat4::from_translation(Vec3::new(-300.0, 1.5, -300.0));
    let moving = traced(&instances);
    assert!(
        moving > near && moving < near + 300,
        "{near} puis {moving} objets"
    );
}

/// L'ombre d'un poteau plus fine qu'un pixel se voit encore (elle sortait en tirets ou se
/// perdait quand chaque pixel lançait ses rayons d'un seul point).
#[test]
fn a_shadow_thinner_than_a_pixel_is_not_lost() {
    let (w, h) = (480_u32, 270_u32);
    let Ok(mut renderer) = OffscreenRenderer::new(w, h) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return;
    }
    let ground = renderer
        .load_model(&ModelData::plane(200.0, [0.9, 0.9, 0.9, 1.0]))
        .unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [0.7; 4]))
        .unwrap();
    // Poteau de 5 cm à 15 m, hors champ à droite de son ombre.
    let instances = [
        ModelInstance::new(ground, Mat4::IDENTITY),
        ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::new(6.0, 3.0, -6.0))
                * Mat4::from_scale(Vec3::new(0.05, 6.0, 0.05)),
        ),
    ];
    let camera = Camera3d::look_at(Vec3::new(0.0, 5.0, 8.0), Vec3::new(0.0, 0.0, -6.0));
    let mut post = PostSettings::preset(Quality::High);
    post.exposure.auto = false;
    let mut shot = |instances: &[ModelInstance]| {
        let mut f = Frame3d {
            continuous: true,
            ..frame(instances, post.clone(), camera)
        };
        f.light.direction = Vec3::new(-1.0, -0.8, 0.1).normalize();
        settle(&mut renderer, &f, 12)
    };
    let empty = shot(&instances[..1]);
    let image = shot(&instances);
    save("poteau", &image);
    // Colonnes traversées par l'ombre, entre la base du poteau et la moitié de sa longueur.
    let column = |x: f32| {
        let p = camera.view_projection(w as f32 / h as f32) * Vec3::new(x, 0.0, -6.0).extend(1.0);
        ((p.x / p.w * 0.5 + 0.5) * w as f32) as u32
    };
    let (from, to) = (column(0.0), column(5.0));
    assert!(to > from + 30, "{from}..{to}");
    let level = |i: &ImageData, x: u32, y: u32| i32::from(i.rgba()[((y * w + x) * 4 + 1) as usize]);
    let depth: Vec<i32> = (from..to)
        .map(|x| {
            (h / 2 - 40..h / 2 + 40)
                .map(|y| level(&empty, x, y) - level(&image, x, y))
                .max()
                .unwrap()
        })
        .collect();
    println!("assombrissement par colonne : {depth:?}");
    // Un seul rayon par pixel, lancé d'un seul point : 1,0 en moyenne. Répartis : 3,0.
    let mean = depth.iter().sum::<i32>() as f32 / depth.len() as f32;
    assert!(mean > 2.0, "ombre perdue, moyenne {mean} : {depth:?}");
}

/// Grain d'un rectangle (pixels) : écart moyen de chaque pixel à ses quatre voisins.
fn grain(image: &ImageData, (x0, y0): (u32, u32), (x1, y1): (u32, u32)) -> f32 {
    let at = |x: u32, y: u32| {
        let i = ((y * image.width() + x) * 4) as usize;
        let p = &image.rgba()[i..i + 3];
        luma([f32::from(p[0]), f32::from(p[1]), f32::from(p[2])])
    };
    let mut sum = 0.0;
    for y in y0..y1 {
        for x in x0..x1 {
            let around = at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1);
            sum += (at(x, y) - 0.25 * around).abs();
        }
    }
    sum / ((x1 - x0) * (y1 - y0)) as f32
}

/// Une voiture brillante suivie par la caméra : sa carrosserie se couvrait de points, et un sol
/// coloré par une image s'y reflétait en blanc.
#[test]
fn a_glossy_object_on_the_move_keeps_a_clean_reflection() {
    let Ok(mut renderer) = OffscreenRenderer::new(320, 200) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return;
    }
    // Sol vert, par sa texture seulement.
    let mut ground = ModelData::plane(400.0, [1.0; 4]);
    ground.images = vec![ImageData::from_rgba(1, 1, vec![30, 130, 30, 255]).unwrap()];
    ground.materials[0].base_color_texture = Some(0);
    let ground = renderer.load_model(&ground).unwrap();
    let ball = renderer
        .load_model(&ModelData::sphere(2.0, [1.0; 4]))
        .unwrap();
    let post_box = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let paint = MaterialOverride {
        base_color: [0.9, 0.9, 0.9, 1.0],
        metallic: 1.0,
        roughness: 0.2,
        ..MaterialOverride::default()
    };
    let mut instances = vec![
        ModelInstance::new(ground, Mat4::IDENTITY),
        ModelInstance {
            material: Some(paint),
            ..ModelInstance::new(ball, Mat4::IDENTITY)
        },
    ];
    // Poteaux clairs et sombres le long de la route : un reflet très contrasté.
    for i in -30..60 {
        for side in [-3.0, 3.0] {
            let shade = if i % 2 == 0 { 1.0 } else { 0.02 };
            let at = Vec3::new(side, 1.5, i as f32 * -1.2);
            instances.push(ModelInstance {
                tint: [shade, shade, shade, 1.0],
                ..ModelInstance::new(
                    post_box,
                    Mat4::from_translation(at) * Mat4::from_scale(Vec3::new(0.6, 3.0, 0.6)),
                )
            });
        }
    }
    let movers = [Mover {
        instance: 1,
        key: 7,
    }];
    let mut post = PostSettings::preset(Quality::High);
    post.exposure.auto = false;
    post.vignette.enabled = false;
    // 25 m/s, 60 images par seconde.
    const FRAMES: u32 = 30;
    let mut drive = |renderer: &mut OffscreenRenderer, i: u32| {
        let z = -(i as f32) * 25.0 / 60.0;
        instances[1].transform = Mat4::from_translation(Vec3::new(0.0, 1.0, z));
        let camera = Camera3d::look_at(Vec3::new(0.0, 1.8, z + 4.0), Vec3::new(0.0, 0.9, z));
        let f = Frame3d {
            movers: &movers,
            dt: 1.0 / 60.0,
            clear_color: [0.35, 0.45, 0.6, 1.0],
            ..frame(&instances, post.clone(), camera)
        };
        if i + 1 < FRAMES {
            renderer.draw_3d(&f).unwrap();
            return None;
        }
        let moving = renderer.render_3d(&f).unwrap();
        let still = Frame3d {
            continuous: false,
            ..f
        };
        Some((moving, renderer.render_3d(&still).unwrap()))
    };
    let (moving, still) = (0..FRAMES).find_map(|i| drive(&mut renderer, i)).unwrap();
    save("mouvement", &moving);
    save("mouvement_isole", &still);
    // Sphère entière, contour exclu.
    let area = ((118, 55), (202, 135));
    let noise = grain(&moving, area.0, area.1);
    let low = mean(&moving, 0.44, 0.62, 0.56, 0.68);
    // Écart à la même vue calculée d'un coup, sans images précédentes.
    let mut gap = 0.0;
    for y in area.0.1..area.1.1 {
        for x in area.0.0..area.1.0 {
            let i = ((y * 320 + x) * 4) as usize;
            for c in i..i + 3 {
                gap += f32::from(moving.rgba()[c].abs_diff(still.rgba()[c]));
            }
        }
    }
    gap /= (3 * (area.1.0 - area.0.0) * (area.1.1 - area.0.1)) as f32;
    println!(
        "écart {gap:.2}, grain en mouvement {noise:.2}, image isolée {:.2} ; bas de la sphère {low:?}",
        grain(&still, area.0, area.1)
    );
    assert!(noise < 1.35, "reflet couvert de points : {noise}");
    assert!(gap < 9.0, "reflet traînant ou flou : {gap}");
    assert!(
        low[1] > 3.5 * low[0],
        "le sol vert se reflète vert : {low:?}"
    );
}

/// Un relief lointain est affiché simplifié, alors que les rayons voient le modèle complet : il ne
/// se couvre pas de points d'ombre.
#[test]
fn a_simplified_far_hill_does_not_shadow_itself() {
    let Ok(mut renderer) = OffscreenRenderer::new(320, 200) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return;
    }
    // Colline bosselée de 200 m, un sommet tous les 2 m.
    const SIDE: u32 = 101;
    let height = |x: f32, z: f32| {
        40.0 * (-(x * x + z * z) / 5000.0).exp()
            + 0.25 * (x * 0.9).sin() * (z * 0.7).cos()
            + 0.15 * (x * 0.37 + z * 1.3).sin()
    };
    let mut hill = ModelData::plane(200.0, [0.5, 0.5, 0.5, 1.0]);
    let mesh = &mut hill.meshes[0];
    let flat = mesh.vertices[0];
    mesh.vertices.clear();
    mesh.indices.clear();
    for k in 0..SIDE * SIDE {
        let (x, z) = (
            (k % SIDE) as f32 * 2.0 - 100.0,
            (k / SIDE) as f32 * 2.0 - 100.0,
        );
        let slope = Vec3::new(
            height(x - 0.1, z) - height(x + 0.1, z),
            0.2,
            height(x, z - 0.1) - height(x, z + 0.1),
        );
        let mut v = flat;
        v.position = [x, height(x, z), z];
        v.normal = slope.normalize().to_array();
        mesh.vertices.push(v);
        if k % SIDE + 1 < SIDE && k / SIDE + 1 < SIDE {
            mesh.indices
                .extend([k, k + SIDE, k + 1, k + 1, k + SIDE, k + SIDE + 1]);
        }
    }
    let hill = renderer.load_model(&hill).unwrap();
    let instances = [ModelInstance::new(hill, Mat4::IDENTITY)];
    let camera = Camera3d::look_at(Vec3::new(0.0, 45.0, 420.0), Vec3::new(0.0, 18.0, 0.0));
    let mut shot = |simplified: bool| {
        let mut post = PostSettings::preset(Quality::High);
        post.exposure.auto = false;
        post.culling.enabled = simplified;
        let mut f = frame(
            &instances,
            post,
            Camera3d {
                fov_y: 0.5,
                ..camera
            },
        );
        f.light.direction = Vec3::new(-0.8, -0.6, -0.3).normalize();
        settle(&mut renderer, &f, 12)
    };
    let (full, simple) = (shot(false), shot(true));
    save("colline", &full);
    save("colline_simplifiee", &simple);
    let area = ((100, 70), (220, 120));
    let (a, b) = (grain(&full, area.0, area.1), grain(&simple, area.0, area.1));
    println!("grain : modèle complet {a:.2}, simplifié {b:.2}");
    assert!(b < a + 0.3, "points d'ombre : {a} complet, {b} simplifié");
}

/// Phase 121 : une vitre reflète le mur rouge placé derrière la caméra, hors de l'écran, et pas
/// l'image d'ambiance prise ailleurs ; une seconde vitre derrière elle n'ajoute pas de ciel.
#[test]
fn a_window_reflects_what_really_stands_in_front_of_it() {
    let Ok(mut renderer) = OffscreenRenderer::new(W, H) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("pas de ray tracing : test ignoré");
        return;
    }
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0, 1.0, 1.0, 1.0]))
        .unwrap();
    let block = |center: Vec3, size: Vec3, material: MaterialOverride| ModelInstance {
        material: Some(material),
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(center) * Mat4::from_scale(size),
        )
    };
    let matte = |color: [f32; 3]| MaterialOverride {
        base_color: [color[0], color[1], color[2], 1.0],
        roughness: 1.0,
        ..MaterialOverride::default()
    };
    let glass = MaterialOverride {
        shading: ShadingModel::Glass,
        opacity: 0.0,
        roughness: 0.02,
        ..MaterialOverride::default()
    };
    let pane = |z: f32| block(Vec3::new(0.0, 1.5, z), Vec3::new(4.0, 3.0, 0.02), glass);
    let wall = |color| {
        block(
            Vec3::new(0.0, 5.0, 9.0),
            Vec3::new(60.0, 40.0, 0.3),
            matte(color),
        )
    };
    let dark = block(
        Vec3::new(0.0, 1.5, -4.0),
        Vec3::new(60.0, 10.0, 0.3),
        matte([0.01; 3]),
    );
    // Vue rasante : le verre y reflète le plus.
    let camera = Camera3d::look_at(Vec3::new(4.0, 1.5, 2.4), Vec3::new(0.0, 1.5, 0.0));
    let mut post = settings(true);
    post.exposure.auto = false;
    let mut shot = |name: &str, instances: &[ModelInstance]| {
        // Le rendu logiciel (lavapipe) tombe quand un rayon traverse deux vitres d'une même structure.
        // Dans une scène peuplée, la seconde vitre, qui vient d'arriver, reste dans celle des objets
        // qui bougent.
        let instances: Vec<_> = instances
            .iter()
            .cloned()
            .chain(hidden(cube, 2_001))
            .collect();
        let mut f = frame(&instances, post.clone(), camera);
        // Le soleil éclaire la face du mur tournée vers la vitre.
        f.light.direction = Vec3::new(0.1, -0.8, 1.0).normalize();
        let image = settle(&mut renderer, &f, 4);
        save(name, &image);
        mean(&image, 0.4, 0.4, 0.6, 0.6)
    };
    let red = shot("vitre_rouge", &[wall([0.9, 0.02, 0.02]), dark, pane(0.0)]);
    let green = shot("vitre_verte", &[wall([0.02, 0.9, 0.02]), dark, pane(0.0)]);
    let double = shot(
        "vitre_double",
        &[wall([0.9, 0.02, 0.02]), dark, pane(0.0), pane(-1.0)],
    );
    println!("vitre : rouge {red:?}, vert {green:?}, double {double:?}");
    assert!(red[0] > 1.5 * red[1], "le mur rouge se reflète : {red:?}");
    assert!(
        green[1] > 1.5 * green[0],
        "le mur vert se reflète : {green:?}"
    );
    assert!(
        double[2] < red[2] + 12.0,
        "la vitre du fond n'ajoute pas de ciel : {double:?}"
    );
}

/// Les rayons ne voient ni les squelettes ni les foules : en « ultra », un personnage au soleil
/// ne faisait aucune ombre au sol. Elle doit valoir celle du même corps sans squelette, que les
/// rayons voient, à l'arrêt comme en marchant.
#[test]
fn ultra_animated_bodies_cast_their_shadow() {
    const SIDE: u32 = 320;
    #[derive(Clone, Copy)]
    enum Body {
        Nobody,
        Alone(se_render::ModelId),
        Crowd,
    }
    let mut r = match OffscreenRenderer::new(SIDE, SIDE) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    if !r.gpu().ray_tracing().ray_query {
        println!("carte sans ray tracing : rien à vérifier");
        return;
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/personnage_lod0.glb"
    );
    let model = ModelData::from_glb_file(path).unwrap();
    let mut stiff = model.clone();
    stiff.skeleton = ModelData::cube(1.0, [1.0; 4]).skeleton;
    for mesh in &mut stiff.meshes {
        mesh.skin.clear();
        mesh.morph_targets.clear();
    }
    let animated = r.load_model(&model).unwrap();
    let known = r.load_model(&stiff).unwrap();
    let (gpu, three) = r.gpu_and_3d().unwrap();
    let crowd = three
        .load_crowd_model(gpu, "personnage", std::slice::from_ref(&model))
        .unwrap();
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.42, 0.4, 0.36, 1.0]))
        .unwrap();
    let wall = r
        .load_model(&ModelData::cube(1.0, [0.7, 0.68, 0.64, 1.0]))
        .unwrap();
    let mut post = PostSettings::preset(Quality::Ultra);
    post.exposure.auto = false;
    post.bloom.enabled = false;
    // Vue de dos : le corps cache peu l'ombre, qui part vers la droite sur le sol puis le mur.
    let camera = Camera3d::look_at(Vec3::new(0.6, 3.2, 5.0), Vec3::new(0.6, 0.6, 0.0));
    let mut shot = |body: Body, moving: bool, name: &str| {
        let frames = 24u32;
        let mut image = None;
        for i in 0..frames {
            // 6 m/s, arrivé au même endroit à la dernière image.
            let x = if moving {
                (i as f32 - (frames - 1) as f32) * 0.1
            } else {
                0.0
            };
            let mut scene = vec![
                ModelInstance::new(ground, Mat4::IDENTITY),
                ModelInstance::new(
                    wall,
                    Mat4::from_translation(Vec3::new(2.6, 1.0, -0.5))
                        * Mat4::from_scale(Vec3::new(0.4, 2.0, 4.0)),
                ),
            ];
            let place = Mat4::from_translation(Vec3::new(x, 0.0, 0.0));
            let mut agents = Vec::new();
            match body {
                Body::Nobody => {}
                Body::Alone(b) => scene.push(ModelInstance::new(b, place)),
                Body::Crowd => agents.push(CrowdAgent::new(crowd, 1, place)),
            }
            let movers = [Mover {
                instance: 2,
                key: 7,
            }];
            let frame = Frame3d {
                post: post.clone(),
                light: DirectionalLight {
                    direction: Vec3::new(0.8, -0.8, -0.25),
                    intensity: 3.0,
                    ..DirectionalLight::default()
                },
                continuous: i > 0,
                time: i as f32 / 60.0,
                movers: if matches!(body, Body::Alone(_)) {
                    &movers
                } else {
                    &[]
                },
                crowd: &agents,
                ..Frame3d::new(camera, &scene)
            };
            image = Some(r.render_3d(&frame).unwrap());
        }
        let image = image.unwrap();
        save(&format!("ombre_anime_{name}"), &image);
        image
    };
    let at = |image: &ImageData, i: usize| -> f32 {
        let p = &image.rgba()[i * 4..i * 4 + 3];
        p.iter().map(|v| f32::from(*v)).sum::<f32>() / 3.0
    };
    let mut seen = Vec::new();
    // Ombre vraie : celle du corps rigide à l'arrêt, sans le retard que garde la lumière des
    // rayons derrière un objet rapide.
    let empty = shot(Body::Nobody, false, "vide");
    let wanted = shot(Body::Alone(known), false, "rigide");
    // Sol au soleil, à plus d'un pixel de toute ombre et du corps : un contour en marche est
    // lissé sur un pixel, une traînée en couvrirait cinq par image.
    let clear_around = |i: usize| {
        let (x, y, side) = (i % SIDE as usize, i / SIDE as usize, SIDE as usize);
        (y.saturating_sub(1)..=(y + 1).min(side - 1)).all(|y| {
            (x.saturating_sub(1)..=(x + 1).min(side - 1))
                .all(|x| at(&wanted, y * side + x) > 0.97 * at(&empty, y * side + x))
        })
    };
    for moving in [false, true] {
        let word = if moving { "marche" } else { "arret" };
        for (body, kind) in [(Body::Alone(animated), "os"), (Body::Crowd, "foule")] {
            let word = format!("{word}, {kind}");
            let drawn = shot(body, moving, &word.replace(", ", "_"));
            // Ombre attendue : ce que le corps rigide assombrit nettement, hors de lui-même
            // (à droite).
            let cells = (0..(SIDE * SIDE) as usize).filter(|i| (i % SIDE as usize) > 150);
            let (mut count, mut full, mut got, mut extra) = (0, 0.0, 0.0, 0);
            for i in cells {
                let (e, w, d) = (at(&empty, i), at(&wanted, i), at(&drawn, i));
                if w < 0.85 * e {
                    count += 1;
                    full += e - w;
                    got += e - d;
                } else if d < 0.8 * e && clear_around(i) {
                    extra += 1;
                }
            }
            let share = got / full;
            println!("{word} : {count} pixels d'ombre, {share:.3} de l'attendue, {extra} en trop");
            seen.push((word, count, share, extra));
        }
    }
    for (word, count, share, extra) in seen {
        assert!(
            count > 400,
            "{word} : la scène ne montre pas l'ombre ({count})"
        );
        assert!((0.85..1.15).contains(&share), "{word} : {share} de l'ombre");
        assert!(
            extra * 50 < count,
            "{word} : {extra} pixels d'ombre en trop"
        );
    }
}

/// Un corps que les rayons ne voient pas garde son image tout près du sol : à 15 m, l'« ultra »
/// prenait pour le sol tout ce qui en était à moins de 32 cm (sabots d'un cerf, museau qui broute).
#[test]
fn ultra_keeps_animated_bodies_close_to_the_ground() {
    let mut r = match OffscreenRenderer::new(W, H) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    if !r.gpu().ray_tracing().ray_query {
        println!("carte sans ray tracing : rien à vérifier");
        return;
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/personnage_lod0.glb"
    );
    let model = ModelData::from_glb_file(path).unwrap();
    let alone = r.load_model(&model).unwrap();
    let (gpu, three) = r.gpu_and_3d().unwrap();
    let crowd = three
        .load_crowd_model(gpu, "personnage", std::slice::from_ref(&model))
        .unwrap();
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.1, 0.3, 0.05, 1.0]))
        .unwrap();
    // Couché sur l'herbe, à 15 m, et regardé à la longue-vue.
    let place = Mat4::from_translation(Vec3::new(0.0, 0.1, 1.0))
        * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
        * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.4));
    let camera = Camera3d {
        fov_y: 0.14,
        ..Camera3d::look_at(Vec3::new(0.0, 8.0, 12.7), Vec3::ZERO)
    };
    let mut post = PostSettings::off();
    post.ray_tracing.enabled = true;
    let mut shot = |ultra: bool, body: u32| {
        post.ray_tracing.path_lighting = ultra;
        let mut scene = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
        let mut agents = Vec::new();
        match body {
            0 => {}
            1 => scene.push(ModelInstance::new(alone, place)),
            _ => agents.push(CrowdAgent::new(crowd, 1, place)),
        }
        let mut image = None;
        for i in 0..4 {
            let frame = Frame3d {
                post: post.clone(),
                continuous: i > 0,
                crowd: &agents,
                ..Frame3d::new(camera, &scene)
            };
            image = Some(r.render_3d(&frame).unwrap());
        }
        let image = image.unwrap();
        save(&format!("pres_du_sol_{ultra}_{body}"), &image);
        image
    };
    let far = |a: &[u8], b: &[u8]| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap() > 24;
    let bare = [false, true].map(|ultra| shot(ultra, 0));
    for (body, kind) in [(1, "seul"), (2, "foule")] {
        let shots = [false, true].map(|ultra| shot(ultra, body));
        // Pixels où le corps se voit sans l'éclairage par rayons, et ce qu'il en reste avec.
        let (mut drawn, mut kept) = (0, 0);
        for i in (0..(W * H * 4) as usize).step_by(4) {
            let seen = |k: usize| far(&shots[k].rgba()[i..i + 3], &bare[k].rgba()[i..i + 3]);
            if seen(false.into()) {
                drawn += 1;
                kept += u32::from(seen(true.into()));
            }
        }
        println!("{kind} : {kept} pixels gardés sur {drawn}");
        assert!(drawn > 1500, "{kind} : le corps ne se voit pas ({drawn})");
        assert!(
            kept * 100 > drawn * 95,
            "{kind} : {kept} pixels sur {drawn}"
        );
    }
}

/// L'ombre d'un corps animé touche son contour : en « ultra », un liseré clair d'un pixel les
/// séparait.
#[test]
fn ultra_animated_shadow_touches_the_feet() {
    const SIDE: u32 = 256;
    let mut r = match OffscreenRenderer::new(SIDE, SIDE) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    if !r.gpu().ray_tracing().ray_query {
        println!("carte sans ray tracing : rien à vérifier");
        return;
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/personnage_lod0.glb"
    );
    let model = ModelData::from_glb_file(path).unwrap();
    let mut stiff = model.clone();
    stiff.skeleton = ModelData::cube(1.0, [1.0; 4]).skeleton;
    for mesh in &mut stiff.meshes {
        mesh.skin.clear();
        mesh.morph_targets.clear();
    }
    let bodies = [&stiff, &model].map(|m| r.load_model(m).unwrap());
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.42, 0.4, 0.36, 1.0]))
        .unwrap();
    // Les pieds et le début de l'ombre, à 15 m, à la longue-vue.
    let camera = Camera3d {
        fov_y: 0.05,
        ..Camera3d::look_at(Vec3::new(0.0, 6.0, 13.7), Vec3::new(0.2, 0.1, 0.0))
    };
    let mut post = PostSettings::preset(Quality::Ultra);
    post.exposure.auto = false;
    post.bloom.enabled = false;
    let mut shot = |body: Option<se_render::ModelId>, name: &str| {
        let mut scene = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
        scene.extend(body.map(|b| ModelInstance::new(b, Mat4::IDENTITY)));
        let mut image = None;
        for i in 0..12 {
            let frame = Frame3d {
                post: post.clone(),
                light: DirectionalLight {
                    direction: Vec3::new(0.8, -0.8, -0.25),
                    intensity: 3.0,
                    ..DirectionalLight::default()
                },
                continuous: i > 0,
                ..Frame3d::new(camera, &scene)
            };
            image = Some(r.render_3d(&frame).unwrap());
        }
        let image = image.unwrap();
        save(&format!("pieds_{name}"), &image);
        image
    };
    let empty = shot(None, "vide");
    let [wanted, drawn] =
        [(bodies[0], "rigide"), (bodies[1], "os")].map(|(b, name)| shot(Some(b), name));
    let at = |image: &ImageData, i: usize| -> f32 {
        let p = &image.rgba()[i * 4..i * 4 + 3];
        p.iter().map(|v| f32::from(*v)).sum::<f32>() / 3.0
    };
    // Au contour, un pixel vaut un mélange du corps et de l'ombre : plus clair que ses deux
    // voisins opposés, il laisse voir un sol en plein soleil.
    let side = SIDE as usize;
    let light = |i: usize| {
        let around = [(i - 1, i + 1), (i - side, i + side)];
        (around.iter()).any(|&(a, b)| at(&drawn, i) > at(&drawn, a).max(at(&drawn, b)) + 12.0)
    };
    let (mut dark, mut lit) = (0, 0);
    for i in (side..side * (side - 1)).filter(|i| (1..side - 1).contains(&(i % side))) {
        // Ombre nette du corps rigide, que les rayons voient, et tout autour d'elle.
        if [i, i - 1, i + 1, i - side, i + side]
            .iter()
            .all(|&k| at(&wanted, k) < 0.85 * at(&empty, k))
        {
            dark += 1;
            lit += u32::from(light(i));
        }
    }
    println!("{lit} pixels clairs sur {dark}");
    assert!(
        dark > 2000,
        "les pieds et l'ombre ne se voient pas ({dark})"
    );
    assert!(lit <= 3, "{lit} pixels clairs sur {dark}");
}

/// Phase 204 : rangés dans des tampons communs, les morceaux d'une casse donnent la même image
/// qu'avec chacun les siens, ombres et reflets par les rayons compris.
#[test]
fn shards_in_shared_buffers_give_the_same_image() {
    let mut images = Vec::new();
    for shared in [false, true] {
        let Ok(mut renderer) = OffscreenRenderer::new(W, H) else {
            println!("pas de GPU : test ignoré");
            return;
        };
        let mut scene = scene(&mut renderer);
        let (gpu, three) = renderer.gpu_and_renderer_3d().unwrap();
        let like = three
            .load_dynamic_model(gpu, &ModelData::cube(0.1, [1.0; 4]), None)
            .unwrap();
        if shared {
            three.open_parcel();
        }
        // Tailles mêlées, et plus d'octets que n'en tient un tampon commun.
        for i in 0..400u32 {
            let size = 0.1 + 0.02 * (i % 7) as f32;
            let model = if i % 3 == 0 {
                ModelData::sphere(size * 0.5, [1.0; 4])
            } else {
                ModelData::cube(size, [1.0; 4])
            };
            let id = if shared {
                three.load_shard_model(gpu, &model, None, like)
            } else {
                three.load_dynamic_model_like(gpu, &model, None, like)
            };
            let (x, z) = ((i % 25) as f32, (i / 25) as f32);
            let at = Vec3::new(x * 0.3 - 4.0, 0.1 + 0.05 * (i % 5) as f32, z * 0.35 - 2.0);
            let turn = Mat4::from_rotation_y(i as f32);
            scene.instances.push(ModelInstance::new(
                id.unwrap(),
                Mat4::from_translation(at) * turn,
            ));
        }
        three.send_parcel(gpu);
        let image = settle(
            &mut renderer,
            &frame(&scene.instances, settings(true), camera()),
            4,
        );
        save(&format!("morceaux_{shared}"), &image);
        images.push(image);
    }
    assert!(
        images[0].rgba() == images[1].rgba(),
        "les morceaux changent d'aspect"
    );
}

/// Vue fixe sous un soleil qui avance à chaque tick, comme dans un jeu : trois images par tick.
/// Prise pour une vue posée deux images sur trois, elle vibrait à chaque pas du soleil.
#[test]
fn ultra_stays_steady_under_a_moving_sun() {
    let mut r = match OffscreenRenderer::new(320, 180) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    if !r.gpu().ray_tracing().ray_query {
        println!("carte sans ray tracing : rien à vérifier");
        return;
    }
    let set = scene(&mut r);
    let mut post = PostSettings::preset(Quality::Ultra);
    post.exposure.auto = false;
    post.bloom.enabled = false;
    let mut shots = Vec::new();
    for i in 0..72u32 {
        // Un jour de 24 minutes : le soleil tourne de 0,0125 degré par tick.
        let turn = 0.0125f32.to_radians() * (i / 3) as f32;
        let sun = DirectionalLight {
            direction: Quat::from_rotation_z(turn) * light().direction,
            ..light()
        };
        let f = Frame3d {
            light: sun,
            continuous: i > 0,
            ..frame(&set.instances, post.clone(), camera())
        };
        let image = r.render_3d(&f).unwrap();
        if i >= 48 {
            shots.push(image);
        }
    }
    let stats = r.renderer_3d().unwrap().ray_tracing_stats();
    assert!(
        stats.path_lighting && !stats.bounce_light && !stats.reflections,
        "rayons de la qualité haute calculés sous la lumière ultra, qui les recouvre : {stats:?}"
    );
    let gap = |a: &ImageData, b: &ImageData| -> f32 {
        let all = a.rgba().iter().zip(b.rgba());
        let sum: u64 = all.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        sum as f32 / (a.rgba().len() as f32 * 0.75)
    };
    let steps: Vec<f32> = shots.windows(2).map(|w| gap(&w[0], &w[1])).collect();
    let mean = steps.iter().sum::<f32>() / steps.len() as f32;
    println!("d'une image à l'autre : {mean:.3} niveau en moyenne ; {steps:.3?}");
    save("soleil_mobile", &shots[23]);
    // Prise pour immobile entre deux ticks : 0,094 ; corrigée : 0,022.
    assert!(
        mean < 0.05,
        "l'image vibre : {mean} niveau d'une image à l'autre"
    );
}

/// Renderer et sol blanc mat, vus d'en haut ; `None` sans ray tracing.
fn sunlit_ground((w, h): (u32, u32)) -> Option<(OffscreenRenderer, ModelInstance)> {
    let Ok(mut renderer) = OffscreenRenderer::new(w, h) else {
        eprintln!("pas de GPU : test ignoré");
        return None;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return None;
    }
    let plane = renderer
        .load_model(&ModelData::plane(20.0, [1.0; 4]))
        .unwrap();
    let ground = ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.4, 0.4, 0.4, 1.0],
            roughness: 1.0,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    };
    Some((renderer, ground))
}

/// Seul le soleil éclaire, d'une force fixe : deux images se comparent niveau par niveau.
fn only_sun<'a>(
    instances: &'a [ModelInstance],
    camera: Camera3d,
    direction: Vec3,
    intensity: f32,
) -> Frame3d<'a> {
    let mut post = PostSettings::preset(Quality::Low);
    post.exposure.auto = false;
    post.bloom.enabled = false;
    let mut f = frame(instances, post, camera);
    f.light.direction = direction.normalize();
    f.light.intensity = intensity;
    f.light.ambient = Vec3::ZERO;
    f.light.shadows = true;
    f.ray_traced_shadows = true;
    f
}

/// Lot 33 : le rayon d'ombre partait de 2 à 10 cm au-dessus du sol. Un objet plus petit posé
/// dessus (paroi de bac, câble, pièce) ne faisait aucune ombre.
#[test]
fn a_small_object_shades_the_ground_it_stands_on() {
    let Some((mut renderer, ground)) = sunlit_ground((192, 192)) else {
        return;
    };
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    // Paroi de 14 mm de haut, 2 mm d'épaisseur ; le soleil l'étire de 14 mm vers +x.
    let wall = ModelInstance::new(
        cube,
        Mat4::from_translation(Vec3::new(0.0, 0.007, 0.0))
            * Mat4::from_scale(Vec3::new(0.002, 0.014, 0.2)),
    );
    let camera = Camera3d::look_at(Vec3::new(0.0, 0.25, 0.001), Vec3::ZERO);
    let instances = [ground, wall];
    let f = only_sun(&instances, camera, Vec3::new(1.0, -1.0, 0.0), 2.0);
    let image = settle(&mut renderer, &f, 4);
    save("petite_paroi", &image);
    let at = |x: f32| {
        let p = camera.view_projection(1.0) * Vec3::new(x, 0.0, 0.0).extend(1.0);
        let u = p.x / p.w * 0.5 + 0.5;
        luma(mean(&image, u - 0.01, 0.45, u + 0.01, 0.55))
    };
    let (shade, open) = (at(0.007), at(0.03));
    println!("à l'ombre {shade:.1}, au soleil {open:.1}");
    assert!(open > 60.0 && shade < 0.2 * open, "{shade} contre {open}");
}

/// Lot 33 : une vitre penchée vers le soleil en renvoie plus et en laisse moins (Fresnel). Le sol
/// derrière elle a la clarté d'un soleil affaibli d'autant, sans vitre.
#[test]
fn a_tilted_pane_lets_less_sun_through() {
    let Some((mut renderer, ground)) = sunlit_ground((128, 128)) else {
        return;
    };
    // Modèle déjà plat : aucun photon ne part, la lumière suit un trajet droit.
    let mut sheet = ModelData::cube(1.0, [1.0; 4]);
    for v in &mut sheet.meshes[0].vertices {
        v.position[1] *= 0.004;
    }
    let sheet = renderer.load_model(&sheet).unwrap();
    let pane = ModelInstance {
        material: Some(MaterialOverride {
            base_color: [1.0; 4],
            shading: ShadingModel::Glass,
            ior: 1.5,
            opacity: 0.0,
            roughness: 0.0,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(
            sheet,
            Mat4::from_translation(Vec3::Y * 0.4)
                * Mat4::from_rotation_y(0.6)
                * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.8)),
        )
    };
    for degrees in [0.0_f32, 60.0, 75.0] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let to_ground = Vec3::new(sin, -cos, 0.0);
        // Deux faces, chacune avec le reflet de Fresnel.
        let inside = (1.0 - sin * sin / 2.25).sqrt();
        let s = (cos - 1.5 * inside) / (cos + 1.5 * inside);
        let p = (1.5 * cos - inside) / (1.5 * cos + inside);
        let kept = (1.0 - 0.5 * (s * s + p * p)).powi(2);
        let spot = Vec3::X * (0.4 * sin / cos);
        // Vu par-dessous la vitre.
        let camera = Camera3d::look_at(spot + Vec3::new(0.0, 0.25, 0.6), spot);
        let instances = [ground, pane];
        let mut level = |all: &[ModelInstance], strength: f32| {
            let f = only_sun(all, camera, to_ground, strength / cos);
            let image = settle(&mut renderer, &f, 4);
            save(&format!("vitre_{degrees}_{}", all.len()), &image);
            luma(mean(&image, 0.45, 0.45, 0.55, 0.55))
        };
        let (seen, expected) = (level(&instances, 1.5), level(&instances[..1], 1.5 * kept));
        println!("{degrees}° : laisse {kept:.3}, {seen:.1} pour {expected:.1}");
        assert!(
            (seen - expected).abs() < 1.5,
            "{degrees}° : {seen} contre {expected}"
        );
    }
}
