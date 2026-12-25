//! Phase 70 — validation de Lueur (éclairage global dynamique), sur un vrai GPU (lavapipe en
//! CI) :
//!
//! - une pièce éclairée seulement par une fenêtre suit le cycle jour / nuit **sans
//!   précalcul** (rien n'est cuit : chaque heure est rendue de zéro) ;
//! - un volet (la « porte » de la fenêtre) qui s'ouvre ou se ferme change la lumière de la
//!   pièce en **moins d'une seconde** (images à 60 Hz simulées, historique conservé) ;
//! - le même rendu marche en traçage logiciel (champ de distance, sans carte RT) et en RT
//!   matériel quand le GPU en a.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test --release -p se_render --test lueur -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, ImageData, LueurMode, ModelData, ModelId, ModelInstance,
    OffscreenRenderer, Panel3d, PanelFeed, PathTraceSettings, PostSettings, Quality, Sky, Tonemap,
};

const W: u32 = 192;
const H: u32 = 128;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = PathBuf::from(dir).join(format!("{name}.png"));
        let buffer =
            image::RgbaImage::from_raw(image.width(), image.height(), image.rgba().to_vec())
                .unwrap();
        buffer.save(path).unwrap();
    }
}

/// Direction du soleil à l'heure `hour` (même formule que `Environment::sun_direction` de
/// se_ecs, été) : lever à l'est (+X) à 6 h, coucher à l'ouest à 18 h.
fn sun_direction(hour: f32) -> Vec3 {
    let angle = (hour - 6.0) / 12.0 * std::f32::consts::PI;
    let elevation = angle.sin() * 65f32.to_radians();
    let to_sun = Vec3::new(angle.cos(), elevation.sin().max(-0.4), -0.35);
    -to_sun.normalize()
}

/// Pièce de 6 × 3 × 6 m (murs de 20 cm) ; une fenêtre dans le mur est (+X) ; `shutter` :
/// volet fermé dans la fenêtre.
fn room(cube: ModelId, shutter: bool) -> Vec<ModelInstance> {
    let block = |center: Vec3, size: Vec3, tint: [f32; 4]| ModelInstance {
        tint,
        ..ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center),
        )
    };
    let wall = [0.85, 0.82, 0.78, 1.0];
    let floor = [0.75, 0.55, 0.35, 1.0];
    let red = [0.85, 0.2, 0.15, 1.0];
    let mut v = vec![
        // Sol, plafond.
        block(Vec3::new(0.0, -0.1, 0.0), Vec3::new(6.4, 0.2, 6.4), floor),
        block(Vec3::new(0.0, 3.1, 0.0), Vec3::new(6.4, 0.2, 6.4), wall),
        // Murs ouest (rouge), nord, sud.
        block(Vec3::new(-3.1, 1.5, 0.0), Vec3::new(0.2, 3.0, 6.4), red),
        block(Vec3::new(0.0, 1.5, -3.1), Vec3::new(6.4, 3.0, 0.2), wall),
        block(Vec3::new(0.0, 1.5, 3.1), Vec3::new(6.4, 3.0, 0.2), wall),
        // Mur est autour de la fenêtre (z de −1 à 1, y de 1 à 2,2).
        block(Vec3::new(3.1, 0.5, 0.0), Vec3::new(0.2, 1.0, 6.4), wall),
        block(Vec3::new(3.1, 2.6, 0.0), Vec3::new(0.2, 0.8, 6.4), wall),
        block(Vec3::new(3.1, 1.6, -2.1), Vec3::new(0.2, 1.2, 2.2), wall),
        block(Vec3::new(3.1, 1.6, 2.1), Vec3::new(0.2, 1.2, 2.2), wall),
        // Sol extérieur (le soleil s'y reflète aussi).
        block(
            Vec3::new(10.0, -0.15, 0.0),
            Vec3::new(13.0, 0.1, 20.0),
            [0.3, 0.45, 0.2, 1.0],
        ),
    ];
    if shutter {
        v.push(block(
            Vec3::new(3.1, 1.6, 0.0),
            Vec3::new(0.12, 1.2, 2.0),
            [0.4, 0.3, 0.2, 1.0],
        ));
    }
    v
}

fn camera() -> Camera3d {
    Camera3d {
        fov_y: 75f32.to_radians(),
        ..Camera3d::look_at(Vec3::new(2.4, 1.7, 2.4), Vec3::new(-3.0, 1.0, -3.0))
    }
}

fn settings(lueur: bool, mode: LueurMode) -> PostSettings {
    let mut s = PostSettings::preset(Quality::Medium);
    s.exposure.auto = false;
    s.exposure.compensation = 4.0;
    s.vignette.enabled = false;
    s.ssao.enabled = false;
    s.contact_shadows.enabled = false;
    // Référence « avant » : ni Lueur ni sondes de la phase 20.
    s.gi.enabled = false;
    s.reflections.enabled = false;
    s.lueur.enabled = lueur;
    s.lueur.mode = mode;
    s
}

fn sky_at(hour: f32) -> Sky {
    Sky {
        sun_direction: sun_direction(hour),
        cloud_cover: 0.0,
        fog_density: 0.0,
        ..Sky::default()
    }
}

fn frame<'a>(
    instances: &'a [ModelInstance],
    hour: f32,
    post: PostSettings,
    continuous: bool,
) -> Frame3d<'a> {
    let sky = sky_at(hour);
    let light = DirectionalLight {
        // Pas d'ambiante : seule la fenêtre éclaire la pièce.
        ambient: Vec3::ZERO,
        ..sky.light()
    };
    Frame3d {
        light,
        post,
        sky: Some(sky),
        continuous,
        dt: 1.0 / 60.0,
        ..Frame3d::new(camera(), instances)
    }
}

/// Luminance moyenne (0..1, LDR) du mur ouest, que le soleil n'atteint jamais directement.
fn west_wall(image: &ImageData) -> f32 {
    let (w, h) = (image.width(), image.height());
    let mut sum = 0.0;
    let mut n = 0.0;
    for y in h * 30 / 100..h * 45 / 100 {
        for x in w * 8 / 100..w * 30 / 100 {
            let i = ((y * w + x) * 4) as usize;
            let p = &image.rgba()[i..i + 3];
            sum += 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
            n += 1.0;
        }
    }
    sum / n / 255.0
}

fn setup() -> (OffscreenRenderer, ModelId) {
    let mut renderer = OffscreenRenderer::new(W, H).expect("GPU (lavapipe en CI)");
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0, 1.0, 1.0, 1.0]))
        .unwrap();
    (renderer, cube)
}

#[test]
fn window_room_follows_day_and_night_without_baking() {
    let (mut renderer, cube) = setup();
    let instances = room(cube, false);
    let hardware = renderer.renderer_3d().unwrap().lueur_hardware_available();
    let mut modes = vec![LueurMode::Software];
    if hardware {
        modes.push(LueurMode::Hardware);
    }
    let before = renderer
        .render_3d(&frame(
            &instances,
            9.0,
            settings(false, LueurMode::Auto),
            false,
        ))
        .unwrap();
    save("lueur_avant_9h", &before);
    let dark = west_wall(&before);
    for mode in modes {
        let name = if mode == LueurMode::Software {
            "logiciel"
        } else {
            "materiel"
        };
        let mut lum = Vec::new();
        for hour in [0.0, 7.0, 9.0, 12.0, 16.0, 21.0] {
            let image = renderer
                .render_3d(&frame(&instances, hour, settings(true, mode), false))
                .unwrap();
            save(&format!("lueur_{name}_{hour:02}h"), &image);
            let stats = renderer.renderer_3d().unwrap().lueur_stats().clone();
            assert!(stats.active, "{stats:?}");
            assert_eq!(
                stats.tracing,
                if mode == LueurMode::Software {
                    "logiciel"
                } else {
                    "matériel"
                }
            );
            lum.push((hour, west_wall(&image)));
        }
        println!("[{name}] mur ouest (sans GI à 9 h : {dark:.3}) : {lum:?}");
        let at = |h: f32| lum.iter().find(|(x, _)| *x == h).map_or(0.0, |(_, l)| *l);
        // Le jour, la lumière rebondie éclaire le mur que le soleil ne touche pas.
        // (Référence path tracing à 9 h, `debug_path_trace_room` : ≈ 0,06.)
        assert!(
            at(9.0) > dark * 3.0 + 0.03,
            "9 h : {} contre {dark}",
            at(9.0)
        );
        assert!(
            at(7.0) > 0.02 && at(12.0) > 0.02 && at(16.0) > 0.02,
            "matin, midi, après-midi : {lum:?}"
        );
        // La nuit, la pièce retombe dans le noir.
        assert!(at(0.0) < at(9.0) * 0.25, "minuit : {}", at(0.0));
        assert!(at(21.0) < at(9.0) * 0.25, "21 h : {}", at(21.0));
    }
}

/// Images continues à 60 Hz jusqu'à ce que le mur ouest arrive à 90 % du chemin vers
/// `target` ; renvoie le temps simulé (s).
fn settle_time(
    renderer: &mut OffscreenRenderer,
    instances: &[ModelInstance],
    post: &PostSettings,
    start: f32,
    target: f32,
) -> (f32, Vec<f32>) {
    let mut trace = Vec::new();
    for i in 1..=90 {
        let image = renderer
            .render_3d(&frame(instances, 9.0, post.clone(), true))
            .unwrap();
        let l = west_wall(&image);
        trace.push(l);
        if (l - start).abs() >= 0.9 * (target - start).abs() {
            return (i as f32 / 60.0, trace);
        }
    }
    (f32::INFINITY, trace)
}

#[test]
fn opening_the_shutter_changes_light_in_under_a_second() {
    let (mut renderer, cube) = setup();
    let closed = room(cube, true);
    let open = room(cube, false);
    let post = settings(true, LueurMode::Software);
    // États stables (captures isolées, convergées).
    let closed_still = renderer
        .render_3d(&frame(&closed, 9.0, post.clone(), false))
        .unwrap();
    let open_still = renderer
        .render_3d(&frame(&open, 9.0, post.clone(), false))
        .unwrap();
    save("lueur_volet_ferme", &closed_still);
    save("lueur_volet_ouvert", &open_still);
    let (dark, bright) = (west_wall(&closed_still), west_wall(&open_still));
    assert!(bright > dark * 2.0 + 0.05, "ouvert {bright} / fermé {dark}");

    // En continu : quelques images volet fermé, puis on l'ouvre.
    for _ in 0..30 {
        renderer
            .render_3d(&frame(&closed, 9.0, post.clone(), true))
            .unwrap();
    }
    let (t_open, trace) = settle_time(&mut renderer, &open, &post, dark, bright);
    println!("ouverture : {t_open:.3} s, mur ouest {trace:?}");
    assert!(t_open < 1.0, "ouverture trop lente : {t_open} s");
    let rebuilds = renderer.renderer_3d().unwrap().lueur_stats().rebuilds;
    // Et on le referme.
    let (t_close, trace) = settle_time(&mut renderer, &closed, &post, bright, dark);
    println!("fermeture : {t_close:.3} s, mur ouest {trace:?}");
    assert!(t_close < 1.0, "fermeture trop lente : {t_close} s");
    let stats = renderer.renderer_3d().unwrap().lueur_stats().clone();
    // Le champ de la scène n'est refait que quand la scène change (pas à chaque image).
    assert_eq!(stats.rebuilds, rebuilds + 1, "{stats:?}");
}

/// Une caméra montrée dans un panneau (écran de recul) profite de la lumière déjà calculée : elle
/// ne la fait pas recommencer pour l'image principale, ce qui coûtait 150 ms par image.
#[test]
fn a_camera_on_a_panel_reuses_the_light_of_the_main_view() {
    let (mut renderer, cube) = setup();
    let open = room(cube, false);
    let mut post = settings(true, LueurMode::Software);
    post.gi.enabled = true;
    let mut lit = 0.0;
    for _ in 0..90 {
        let image = renderer.render_3d(&frame(&open, 9.0, post.clone(), true));
        lit = west_wall(&image.unwrap());
    }
    let rebuilds = renderer.renderer_3d().unwrap().lueur_stats().rebuilds;
    let white = se_render::Camera2d::default();
    let id = renderer.update_panel(None, (W, H), (&white, &[])).unwrap();
    // Le panneau remplit l'image, et montre ce que voit la même caméra.
    let eye = camera();
    let near = 0.5;
    let height = 2.0 * near * (eye.fov_y * 0.5).tan();
    let size = Vec3::new(height * W as f32 / H as f32, height, 1.0);
    let panels = [Panel3d {
        id,
        transform: eye.view().inverse()
            * Mat4::from_translation(Vec3::NEG_Z * near)
            * Mat4::from_scale(size),
        opacity: 1.0,
        feed: Some(PanelFeed {
            camera: eye,
            mirror: false,
        }),
    }];
    let mut shown = 0.0;
    for _ in 0..12 {
        let view = Frame3d {
            panels: &panels,
            ..frame(&open, 9.0, post.clone(), true)
        };
        shown = west_wall(&renderer.render_3d(&view).unwrap());
    }
    let stats = renderer.renderer_3d().unwrap().lueur_stats().clone();
    assert!(stats.active, "{stats:?}");
    assert_eq!(stats.rebuilds, rebuilds, "lumière recommencée : {stats:?}");
    assert!(
        (shown - lit).abs() < 0.15 * lit,
        "panneau {shown}, image {lit}"
    );
    // Le panneau fermé, l'image principale n'a pas changé.
    let image = renderer.render_3d(&frame(&open, 9.0, post, true)).unwrap();
    let after = west_wall(&image);
    assert!((after - lit).abs() < 0.12 * lit, "{lit} puis {after}");
}

/// Une voiture qui roule sans arrêt ne garde pas Lueur dans sa convergence rapide, la plus chère ;
/// la lumière de la pièce reste la même, et un changement après le calme la relance.
#[test]
fn a_scene_that_never_stops_moving_settles_into_the_cheap_pace() {
    let (mut renderer, cube) = setup();
    let post = settings(true, LueurMode::Software);
    let mut instances = room(cube, false);
    let moving = instances.len();
    instances.push(ModelInstance::new(cube, Mat4::IDENTITY));
    let mut step = |i: u32| {
        let x = (i as f32 * 0.1).sin();
        instances[moving].transform = Mat4::from_scale_rotation_translation(
            Vec3::splat(0.4),
            glam::Quat::IDENTITY,
            Vec3::new(x, 0.3, 1.0),
        );
        let image = renderer
            .render_3d(&frame(&instances, 9.0, post.clone(), true))
            .unwrap();
        let blend = renderer.renderer_3d().unwrap().lueur_stats().blend;
        (blend, west_wall(&image))
    };
    let runs: Vec<(f32, f32)> = (0..200).map(&mut step).collect();
    let mean = |part: &[(f32, f32)]| part.iter().map(|r| r.1).sum::<f32>() / part.len() as f32;
    let (early, late) = (runs[60], runs[199]);
    let (fast, calm) = (mean(&runs[60..100]), mean(&runs[180..]));
    println!(
        "mélange {} puis {}, mur ouest {fast} puis {calm}",
        early.0, late.0
    );
    assert!(late.0 < early.0 * 0.5, "{early:?} puis {late:?}");
    assert!((calm - fast).abs() < 0.05 * fast, "{fast} puis {calm}");
    // Deux secondes sans mouvement, puis un nouveau départ : la lumière suit vite.
    for _ in 0..90 {
        step(200);
    }
    assert!(step(210).0 > late.0 * 2.0);
}

/// Lumière moyenne (linéaire) d'un morceau de l'image, en parts de sa largeur et de sa hauteur.
fn patch(image: &ImageData, [x0, y0, x1, y1]: [f32; 4]) -> Vec3 {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (mut sum, mut count) = (Vec3::ZERO, 0.0);
    for y in (y0 * h) as usize..(y1 * h) as usize {
        for x in (x0 * w) as usize..(x1 * w) as usize {
            let i = (y * image.width() as usize + x) * 4;
            let p = &image.rgba()[i..i + 3];
            sum += Vec3::new(linear(p[0]), linear(p[1]), linear(p[2]));
            count += 1.0;
        }
    }
    sum / count
}

/// Phase 121 : dans la pièce éclairée par sa fenêtre, les rebonds sont calculés pour chaque pixel.
/// Leur force et leur couleur sont celles de l'image de référence, sur les murs, le plafond et le
/// sol, sans les taches que laissent les sondes ; et la pièce ne bat pas d'une image à l'autre.
#[test]
fn bounced_light_matches_the_reference_and_stays_steady() {
    let mut renderer = OffscreenRenderer::new(192, 108).unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0, 1.0, 1.0, 1.0]))
        .unwrap();
    let instances = room(cube, false);
    let mut post = settings(true, LueurMode::Auto);
    post.tonemap = Tonemap::None;
    post.bloom.enabled = false;
    post.exposure.compensation = 2.0;
    post.ray_tracing = PostSettings::preset(Quality::High).ray_tracing;
    // Loin de la tache de soleil : rien que des rebonds.
    let places = [
        ("mur rouge, à gauche", [0.06, 0.35, 0.16, 0.6]),
        ("mur rouge, au centre", [0.2, 0.35, 0.3, 0.55]),
        ("mur clair, à gauche", [0.54, 0.35, 0.64, 0.5]),
        ("mur clair, à droite", [0.76, 0.35, 0.86, 0.55]),
        ("plafond", [0.35, 0.02, 0.6, 0.12]),
        ("sol", [0.2, 0.75, 0.4, 0.9]),
    ];
    let mut f = frame(&instances, 9.0, post, false);
    let truth = PathTraceSettings {
        samples: 256,
        ..PathTraceSettings::default()
    };
    let reference = renderer.render_reference(&f, truth).ok();
    renderer.render_3d(&f).unwrap();
    f.continuous = true;
    let mut seen: Vec<Vec<Vec3>> = vec![Vec::new(); places.len()];
    let mut image = None;
    for i in 0..60 {
        let shot = renderer.render_3d(&f).unwrap();
        if i >= 30 {
            for (values, (_, place)) in seen.iter_mut().zip(places) {
                values.push(patch(&shot, place));
            }
        }
        image = Some(shot);
    }
    save("rebonds", &image.unwrap());
    let mut wrong = Vec::new();
    for (values, (name, place)) in seen.iter().zip(places) {
        let mean = values.iter().sum::<Vec3>() / values.len() as f32;
        let swing = values
            .iter()
            .map(|v| (v.element_sum() / mean.element_sum() - 1.0).abs())
            .fold(0.0, f32::max);
        println!("{name} : {mean:.4}, varie de {:.1} %", swing * 100.0);
        if swing > 0.04 {
            wrong.push(format!("{name} varie de {:.0} %", swing * 100.0));
        }
        if let Some(reference) = &reference {
            let truth = patch(&reference.image, place);
            let ratio = mean / truth;
            println!("    référence {truth:.4}, rapport {ratio:.2}");
            if ratio.min_element() < 0.8 || ratio.max_element() > 1.2 {
                wrong.push(format!("{name} : {ratio:.2} fois la référence"));
            }
        }
    }
    if let Some(reference) = &reference {
        save("rebonds_reference", &reference.image);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[ignore = "diagnostic"]
fn debug_path_trace_room() {
    let (mut renderer, cube) = setup();
    let instances = room(cube, false);
    let f = frame(&instances, 9.0, settings(false, LueurMode::Auto), false);
    let img = renderer
        .render_3d_path_traced(
            &f,
            se_render::PathTraceSettings {
                samples: 256,
                bounces: 3,
            },
        )
        .unwrap();
    save("debug_pt", &img);
    println!("mur ouest (référence path tracing) : {}", west_wall(&img));
    // Même image avec Lueur (ratio mur / tache de soleil comparable à la référence).
    let mut linear = settings(true, LueurMode::Software);
    linear.tonemap = se_render::Tonemap::Reinhard;
    linear.exposure.compensation = 0.0;
    linear.bloom.enabled = false;
    let lit = renderer
        .render_3d(&frame(&instances, 9.0, linear, false))
        .unwrap();
    save("debug_lueur", &lit);
    println!("mur ouest (Lueur) : {}", west_wall(&lit));
    let f = Frame3d {
        ray_traced_shadows: true,
        ..frame(&instances, 9.0, settings(false, LueurMode::Auto), false)
    };
    let img = renderer.render_3d(&f).unwrap();
    save("debug_rt_shadows", &img);
    println!(
        "rt utilisé : {}",
        renderer.renderer_3d().unwrap().ray_traced_last_frame()
    );
}

#[test]
#[ignore = "diagnostic"]
fn debug_rays() {
    let (mut renderer, cube) = setup();
    let instances = room(cube, std::env::var("SE_SHUTTER").is_ok());
    for mode in [LueurMode::Software, LueurMode::Hardware] {
        renderer
            .render_3d(&frame(&instances, 9.0, settings(true, mode), false))
            .unwrap();
        let (gpu, three) = renderer.gpu_and_3d().unwrap();
        for p in [Vec3::new(0.0, 1.5, 0.0), Vec3::new(-2.5, -0.5, 0.0)] {
            let rays = three.lueur_debug_rays(gpu, p);
            let t: Vec<String> = rays
                .iter()
                .take(32)
                .map(|r| format!("{:.2}/{:.3}", r[3], r[0] + r[1] + r[2]))
                .collect();
            println!("{mode:?} {p} : {}", t.join(" "));
            let v: Vec<String> = rays[64..]
                .iter()
                .map(|r| format!("({},{}):{:.2}/{:.2}", r[2], r[3], r[0], r[1]))
                .collect();
            println!("   vis : {}", v.join(" "));
        }
    }
}

/// Captures en pleine résolution (1280 × 720) : avant / Lueur logiciel / Lueur RT, à 9 h.
/// `SE_SHOT_DIR=dossier cargo test --release -p se_render --test lueur hd -- --ignored`.
#[test]
#[ignore = "captures"]
fn hd_captures() {
    let mut renderer = OffscreenRenderer::new(1280, 720).unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0, 1.0, 1.0, 1.0]))
        .unwrap();
    let instances = room(cube, false);
    for (name, on, mode) in [
        ("hd_avant", false, LueurMode::Software),
        ("hd_lueur_logiciel", true, LueurMode::Software),
        ("hd_lueur_materiel", true, LueurMode::Hardware),
    ] {
        let img = renderer
            .render_3d(&frame(&instances, 9.0, settings(on, mode), false))
            .unwrap();
        save(name, &img);
    }
}
