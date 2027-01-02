//! Phase 124 : l'anticrénelage temporel et le flou de mouvement suivent les objets.
//!
//! Critère de la feuille de route : aucune traînée derrière une voiture à 100 km/h.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, CrowdAgent, DirectionalLight, Frame3d, ImageData, MaterialOverride,
    ModelData, ModelId, ModelInstance, Mover, OffscreenRenderer, PointLight, PostSettings,
    ShadingModel, UpscaleMode, Upscaling,
};

const SIZE: (u32, u32) = (640, 360);
/// 100 km/h à 60 images par seconde (m par image).
const STEP: f32 = 100.0 / 3.6 / 60.0;

fn renderer() -> Option<(OffscreenRenderer, ModelId)> {
    let mut r = match OffscreenRenderer::new(SIZE.0, SIZE.1) {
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

fn block(cube: ModelId, center: Vec3, size: Vec3, tint: [f32; 4]) -> ModelInstance {
    ModelInstance {
        tint,
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(center) * Mat4::from_scale(size),
        )
    }
}

/// Pièces de la voiture, dernières instances de la scène.
const CAR_PARTS: usize = 10;

/// Route, damier et façade détaillée, et la voiture.
fn street(cube: ModelId, car: Option<f32>) -> Vec<ModelInstance> {
    let mut out = vec![block(
        cube,
        Vec3::new(0.0, -0.05, 0.0),
        Vec3::new(60.0, 0.1, 30.0),
        [0.25, 0.25, 0.27, 1.0],
    )];
    for i in -20..20 {
        let light = if i % 2 == 0 { 0.85 } else { 0.35 };
        out.push(block(
            cube,
            Vec3::new(i as f32 * 1.0 + 0.5, 1.5, -4.0),
            Vec3::new(0.9, 3.0, 0.3),
            [light, light * 0.95, light * 0.85, 1.0],
        ));
        out.push(block(
            cube,
            Vec3::new(i as f32 * 1.0 + 0.5, 0.01, 2.2),
            Vec3::new(0.5, 0.02, 0.15),
            [0.9, 0.9, 0.9, 1.0],
        ));
    }
    if let Some(x) = car {
        out.push(block(
            cube,
            Vec3::new(x, 0.85, 0.0),
            Vec3::new(4.2, 1.3, 1.8),
            [0.8, 0.05, 0.04, 1.0],
        ));
        // Rayures fines : elles bavent si l'historique ne suit pas la voiture.
        for i in 0..CAR_PARTS - 1 {
            out.push(block(
                cube,
                Vec3::new(x - 1.8 + i as f32 * 0.4, 0.85, 0.91),
                Vec3::new(0.12, 0.9, 0.02),
                [0.95, 0.9, 0.2, 1.0],
            ));
        }
    }
    out
}

fn settings(aa: AntiAliasing) -> PostSettings {
    let mut post = PostSettings::off();
    post.anti_aliasing = aa;
    post
}

fn camera() -> Camera3d {
    Camera3d::look_at(Vec3::new(-0.5, 1.8, 7.0), Vec3::new(-0.5, 1.0, 0.0))
}

fn diff(a: &ImageData, b: &ImageData, x: u32, y: u32) -> i32 {
    let i = ((y * SIZE.0 + x) * 4) as usize;
    (0..3)
        .map(|c| (i32::from(a.rgba()[i + c]) - i32::from(b.rgba()[i + c])).abs())
        .max()
        .unwrap_or(0)
}

/// Fait rouler la voiture `frames` images et rend la dernière.
fn drive(
    r: &mut OffscreenRenderer,
    cube: ModelId,
    (post, upscaling): (&PostSettings, Upscaling),
    follow: bool,
) -> ImageData {
    let frames = 24;
    let mut image = None;
    for i in 0..frames {
        let x = (i - frames + 1) as f32 * STEP + 1.0;
        let scene = street(cube, Some(x));
        let movers: Vec<Mover> = (0..CAR_PARTS)
            .map(|part| Mover {
                instance: (scene.len() - 1 - part) as u32,
                key: part as u64,
            })
            .collect();
        let frame = Frame3d {
            post: post.clone(),
            continuous: true,
            time: i as f32 / 60.0,
            upscaling,
            movers: if follow { &movers } else { &[] },
            ..Frame3d::new(camera(), &scene)
        };
        image = Some(r.render_3d(&frame).unwrap());
    }
    image.unwrap()
}

type Pixels = Vec<(u32, u32)>;

/// Pixels juste derrière la voiture (elle roule vers la droite), et pixels de la voiture.
fn areas(r: &mut OffscreenRenderer, cube: ModelId) -> (Pixels, Pixels) {
    let post = settings(AntiAliasing::Smaa);
    let mut still = |car| {
        r.render_3d(&Frame3d {
            post: post.clone(),
            ..Frame3d::new(camera(), &street(cube, car))
        })
        .unwrap()
    };
    let (with, without) = (still(Some(1.0)), still(None));
    let (mut behind, mut car) = (Vec::new(), Vec::new());
    for y in 0..SIZE.1 {
        let red = |x: &u32| {
            let i = ((y * SIZE.0 + x) * 4) as usize;
            let p = &with.rgba()[i..i + 3];
            i32::from(p[0]) > 2 * i32::from(p[1]) + 20 && diff(&with, &without, *x, y) > 30
        };
        let Some(first) = (0..SIZE.0).find(red) else {
            continue;
        };
        let last = (0..SIZE.0).rev().find(red).unwrap_or(first);
        // 3 px de marge pour l'anticrénelage des bords.
        behind.extend((first.saturating_sub(120)..first.saturating_sub(3)).map(|x| (x, y)));
        car.extend((first + 4..last.saturating_sub(4)).map(|x| (x, y)));
    }
    assert!(behind.len() > 5000 && car.len() > 5000);
    (behind, car)
}

fn save(name: &str, image: &ImageData) {
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
}

/// Part des pixels nettement différents de l'image arrêtée, et plus grand écart.
fn trail(image: &ImageData, still: &ImageData, area: &[(u32, u32)]) -> (f32, i32) {
    let diffs: Vec<i32> = area
        .iter()
        .map(|&(x, y)| diff(image, still, x, y))
        .collect();
    let visible = diffs.iter().filter(|&&d| d > 24).count();
    (
        visible as f32 / diffs.len() as f32,
        diffs.iter().copied().max().unwrap_or(0),
    )
}

#[test]
fn no_trail_behind_a_car_at_100_kmh() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let post = settings(AntiAliasing::Taa);
    let (behind, car) = areas(&mut r, cube);
    let scene = street(cube, Some(1.0));
    // Référence : la même voiture arrêtée au même endroit, historique convergé.
    let mut still = None;
    for i in 0..24 {
        still = Some(
            r.render_3d(&Frame3d {
                post: post.clone(),
                continuous: i > 0,
                ..Frame3d::new(camera(), &scene)
            })
            .unwrap(),
        );
    }
    let still = still.unwrap();
    for (name, upscaling) in [
        ("taa", Upscaling::default()),
        (
            "taau",
            Upscaling {
                mode: UpscaleMode::Temporal,
                scale: 0.67,
                ..Upscaling::default()
            },
        ),
    ] {
        let followed = drive(&mut r, cube, (&post, upscaling), true);
        assert_eq!(r.renderer_3d().unwrap().profile().movers, CAR_PARTS as u32);
        let ignored = drive(&mut r, cube, (&post, upscaling), false);
        save(&format!("mouvement_{name}"), &followed);
        save(&format!("mouvement_{name}_sans"), &ignored);
        save("mouvement_arret", &still);
        let trailing = trail(&followed, &still, &behind);
        let stripes = trail(&followed, &still, &car);
        let smeared = trail(&ignored, &still, &car);
        println!("{name} : traînée {trailing:?}, rayures {stripes:?}, sans suivi {smeared:?}");
        // Le bord de l'ombre portée y compte pour l'essentiel : il change de quelques pixels avec la
        // place des texels de la carte d'ombre (1,18 % ou 1,30 %, sans rien garder d'une image à l'autre).
        assert!(trailing.0 < 0.014, "{name} : traînée {trailing:?}");
        assert!(
            stripes.0 * 3.0 < smeared.0,
            "{name} : la voiture bave, {stripes:?} contre {smeared:?} sans suivi"
        );
    }
}

#[test]
fn motion_blur_follows_the_car_and_spares_the_street() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let mut post = settings(AntiAliasing::None);
    let sharp = drive(&mut r, cube, (&post, Upscaling::default()), true);
    post.motion_blur.enabled = true;
    post.motion_blur.intensity = 1.0;
    let blurred = drive(&mut r, cube, (&post, Upscaling::default()), true);
    save("flou_voiture", &blurred);
    let changed: Vec<(u32, u32)> = (0..SIZE.1)
        .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
        .filter(|&(x, y)| diff(&sharp, &blurred, x, y) > 12)
        .collect();
    assert!(changed.len() > 5000, "voiture nette : {} px", changed.len());
    // Rien ne change loin de la voiture (rangée de 200 à 560 px) : le décor reste net.
    let spill = changed
        .iter()
        .filter(|&&(x, _)| !(200..620).contains(&x))
        .count();
    assert_eq!(spill, 0, "le décor immobile est flou");
}

/// Personnages qui courent de côté : `stable` = même identité à chaque image.
fn run(r: &mut OffscreenRenderer, crowd: bool, stable: bool, moving: bool) -> ImageData {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/personnage_lod0.glb");
    let model = ModelData::from_glb_file(path).unwrap();
    let cube = r.load_model(&ModelData::builtin("@cube").unwrap()).unwrap();
    let mut instances = street(cube, None);
    let mut agents = Vec::new();
    let start = if crowd {
        let (gpu, three) = r.gpu_and_3d().unwrap();
        let id = three
            .load_crowd_model(gpu, "personnage", std::slice::from_ref(&model))
            .unwrap();
        let clip = three.crowd().unwrap().clip_index(id, "marche").unwrap();
        for i in 0..3 {
            let mut agent = CrowdAgent::new(id, i, Mat4::IDENTITY);
            agent.clip = Some(clip);
            agents.push(agent);
        }
        0
    } else {
        let id = r.load_model(&model).unwrap();
        instances.extend((0..3).map(|_| ModelInstance::new(id, Mat4::IDENTITY)));
        instances.len() - 3
    };
    let camera = Camera3d::look_at(Vec3::new(0.0, 1.2, 4.0), Vec3::new(0.0, 1.0, 0.0));
    let post = settings(AntiAliasing::Taa);
    let frames = 8_u64;
    let mut image = None;
    for f in 0..frames {
        // 8 m/s, la pose arrêtée pour comparer à l'image fixe.
        let x = if moving {
            (f as f32 - (frames - 1) as f32) * 8.0 / 60.0
        } else {
            0.0
        };
        let place =
            |i: usize| Mat4::from_translation(Vec3::new(x + i as f32 * 1.2 - 1.2, 0.0, 0.0));
        let key = |i: usize| if stable { i as u64 } else { f * 10 + i as u64 };
        for (i, agent) in agents.iter_mut().enumerate() {
            agent.transform = place(i);
            agent.key = key(i);
        }
        let mut movers = Vec::new();
        if !crowd {
            for i in 0..3 {
                instances[start + i].transform = place(i);
                movers.push(Mover {
                    instance: (start + i) as u32,
                    key: key(i),
                });
            }
        }
        let frame = Frame3d {
            post: post.clone(),
            continuous: f > 0,
            crowd: &agents,
            movers: &movers,
            ..Frame3d::new(camera, &instances)
        };
        image = Some(r.render_3d(&frame).unwrap());
    }
    let expected = if stable && moving { 3 } else { 0 };
    let movers = r.renderer_3d().unwrap().profile().movers;
    // Un personnage animé compte même à l'arrêt : ses membres bougent.
    assert!(
        movers == expected || (!crowd && stable && movers == 3),
        "{movers}"
    );
    image.unwrap()
}

#[test]
fn running_characters_stay_sharp() {
    let everywhere: Vec<(u32, u32)> = (0..SIZE.1)
        .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
        .collect();
    for crowd in [false, true] {
        let Some((mut r, _)) = renderer() else {
            return;
        };
        let still = run(&mut r, crowd, true, false);
        let followed = run(&mut r, crowd, true, true);
        let ignored = run(&mut r, crowd, false, true);
        save(&format!("course_{crowd}"), &followed);
        save(&format!("course_{crowd}_sans"), &ignored);
        let good = trail(&followed, &still, &everywhere);
        let bad = trail(&ignored, &still, &everywhere);
        println!("foule {crowd} : suivi {good:?}, sans suivi {bad:?}");
        assert!(
            good.0 * 1.5 < bad.0,
            "foule {crowd} : {good:?} contre {bad:?}"
        );
    }
}

/// Pièces du mobile éclairé : un panneau et ses ailettes, qui lui font de l'ombre.
const FIN_PARTS: usize = 9;

fn finned(cube: ModelId, x: f32) -> Vec<ModelInstance> {
    let mut out = vec![block(
        cube,
        Vec3::new(0.0, -0.05, 0.0),
        Vec3::new(60.0, 0.1, 30.0),
        [0.25, 0.25, 0.27, 1.0],
    )];
    out.push(block(
        cube,
        Vec3::new(x, 1.2, 0.0),
        Vec3::new(5.0, 2.2, 0.4),
        [0.8, 0.8, 0.8, 1.0],
    ));
    for i in 0..FIN_PARTS - 1 {
        out.push(block(
            cube,
            Vec3::new(x - 2.1 + i as f32 * 0.6, 1.2, 0.35),
            Vec3::new(0.05, 2.0, 0.3),
            [0.8, 0.8, 0.8, 1.0],
        ));
    }
    out
}

/// Phase 151 : en « ultra », la lumière gardée d'une image à l'autre suit l'objet qui bouge. Les
/// ombres que ses ailettes lui font ne bavent pas.
#[test]
fn ultra_light_follows_a_moving_object() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let mut post = settings(AntiAliasing::Smaa);
    post.ray_tracing.enabled = true;
    post.ray_tracing.path_lighting = true;
    let mut run = |speed: f32, follow: bool| {
        let frames = 16;
        let mut image = None;
        for i in 0..frames {
            let scene = finned(cube, (i - frames + 1) as f32 * speed);
            let movers: Vec<Mover> = (0..FIN_PARTS)
                .map(|part| Mover {
                    instance: 1 + part as u32,
                    key: part as u64,
                })
                .collect();
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    time: i as f32 / 60.0,
                    light: DirectionalLight {
                        direction: Vec3::new(-0.7, -0.4, -0.7),
                        ..DirectionalLight::default()
                    },
                    movers: if follow { &movers } else { &[] },
                    ..Frame3d::new(camera(), &scene)
                })
                .unwrap(),
            );
        }
        image.unwrap()
    };
    let still = run(0.0, true);
    let followed = run(0.04, true);
    let ignored = run(0.04, false);
    if !r.renderer_3d().unwrap().ray_tracing_stats().supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    save("ultra_arret", &still);
    save("ultra_suivi", &followed);
    save("ultra_sans", &ignored);
    // Panneau, vu de face au milieu de l'image.
    let area: Vec<(u32, u32)> = (SIZE.1 * 3 / 10..SIZE.1 * 6 / 10)
        .flat_map(|y| (SIZE.0 * 3 / 10..SIZE.0 * 7 / 10).map(move |x| (x, y)))
        .collect();
    let mean = |image: &ImageData, area: &[(u32, u32)]| {
        area.iter()
            .map(|&(x, y)| diff(image, &still, x, y) as f32)
            .sum::<f32>()
            / area.len() as f32
    };
    let (good, bad) = (mean(&followed, &area), mean(&ignored, &area));
    println!("ultra : écart {good:.2} en suivant l'objet, {bad:.2} sans");
    // Sol immobile derrière l'objet : son ombre y passe sans traîner (6,0 quand la moyenne gardée
    // n'écoutait pas les tirages de l'image).
    let ground: Vec<(u32, u32)> = (190..234)
        .flat_map(|y| (64..198).map(move |x| (x, y)))
        .collect();
    let late = mean(&followed, &ground);
    println!("ultra : ombre au sol, écart {late:.2}");
    assert!(late < 5.6, "l'ombre traîne : {late:.2}");
    assert!(
        good * 2.5 < bad,
        "ombres qui bavent : {good:.2} contre {bad:.2}"
    );
}

/// Phase 121 : en « ultra », un reflet garde sa forme quand la caméra marche de côté, sur un sol
/// mouillé comme sur une boule de métal. Le débruitage le suivait comme un dessin posé sur la
/// surface : il s'étalait sur le chemin de la caméra.
#[test]
fn ultra_reflections_stay_sharp_when_the_camera_walks() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let mut ball = ModelData::sphere(1.6, [0.9, 0.9, 0.9, 1.0]);
    ball.materials[0].metallic = 1.0;
    ball.materials[0].roughness = 0.2;
    let ball = r.load_model(&ball).unwrap();
    let mut wet = ModelData::builtin("@cube").unwrap();
    wet.materials[0].roughness = 0.2;
    let wet = r.load_model(&wet).unwrap();
    let mut lamp = ModelData::builtin("@cube").unwrap();
    lamp.materials[0].emissive = [8.0, 7.0, 5.0];
    let lamp = r.load_model(&lamp).unwrap();
    let mut scene = vec![
        block(
            wet,
            Vec3::new(0.0, -0.05, 0.0),
            Vec3::new(60.0, 0.1, 30.0),
            [0.05, 0.05, 0.06, 1.0],
        ),
        block(
            cube,
            Vec3::new(0.0, 3.0, -6.0),
            Vec3::new(40.0, 6.0, 0.2),
            [0.3, 0.3, 0.3, 1.0],
        ),
        ModelInstance::new(ball, Mat4::from_translation(Vec3::new(1.2, 0.8, 1.0))),
    ];
    // Panneaux lumineux dressés, devant le mur et derrière la caméra.
    for i in -4..4 {
        for z in [-5.0, 12.0] {
            scene.push(block(
                lamp,
                Vec3::new(i as f32 * 2.0 + 1.0, 2.0, z),
                Vec3::new(0.4, 2.0, 0.1),
                [1.0, 1.0, 1.0, 1.0],
            ));
        }
    }
    let mut post = settings(AntiAliasing::None);
    post.ray_tracing.enabled = true;
    post.ray_tracing.path_lighting = true;
    let mut run = |step: f32| {
        let frames = 24;
        let mut image = None;
        for i in 0..frames {
            let aside = Vec3::X * (i - frames + 1) as f32 * step;
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    time: i as f32 / 60.0,
                    light: DirectionalLight {
                        intensity: 0.0,
                        ..DirectionalLight::default()
                    },
                    camera: Camera3d::look_at(
                        Vec3::new(0.0, 1.6, 7.0) + aside,
                        Vec3::new(0.0, 0.8, 0.0) + aside,
                    ),
                    ..Frame3d::new(camera(), &scene)
                })
                .unwrap(),
            );
        }
        image.unwrap()
    };
    let still = run(0.0);
    let walked = run(0.04);
    if !r.renderer_3d().unwrap().ray_tracing_stats().supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    save("reflets_arret", &still);
    save("reflets_marche", &walked);
    let mean = |(x0, y0): (u32, u32), (x1, y1): (u32, u32)| {
        let sum: i32 = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| diff(&still, &walked, x, y))
            .sum();
        sum as f32 / ((x1 - x0) * (y1 - y0)) as f32
    };
    let (floor, metal) = (mean((60, 230), (330, 350)), mean((385, 130), (445, 220)));
    println!("ultra : reflets en marchant, écart {floor:.2} au sol, {metal:.2} sur la boule");
    // 4,0 et 27,1 quand le reflet était suivi comme un dessin posé sur la surface.
    assert!(floor < 3.7, "reflets étalés au sol : {floor:.2}");
    assert!(metal < 8.0, "reflets étalés sur le métal : {metal:.2}");
}

/// Phase 151 : en « ultra », un cube vu dans un miroir ou à travers une vitre ne laisse pas de
/// traînée quand la caméra marche de côté. Sa distance était moyennée avec celle du fond : le
/// débruitage le cherchait au mauvais endroit et gardait son ancienne image.
#[test]
fn ultra_mirrors_and_glass_leave_no_trail() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let mut mirror = ModelData::builtin("@cube").unwrap();
    mirror.materials[0].metallic = 1.0;
    mirror.materials[0].roughness = 0.02;
    let mirror = r.load_model(&mirror).unwrap();
    let grey = [0.6, 0.6, 0.6, 1.0];
    let mut pane = block(
        cube,
        Vec3::new(1.2, 1.2, 1.0),
        Vec3::new(1.8, 1.8, 0.05),
        [0.9, 0.95, 0.95, 0.1],
    );
    pane.material = Some(MaterialOverride {
        base_color: [0.9, 0.95, 0.95, 1.0],
        roughness: 0.0,
        opacity: 0.0,
        shading: ShadingModel::Glass,
        ..MaterialOverride::default()
    });
    let scene = [
        block(
            cube,
            Vec3::new(0.0, -0.05, 0.0),
            Vec3::new(60.0, 0.1, 60.0),
            grey,
        ),
        block(
            cube,
            Vec3::new(0.0, 3.0, -8.0),
            Vec3::new(40.0, 6.0, 0.2),
            grey,
        ),
        block(
            mirror,
            Vec3::new(-1.6, 1.2, -1.0),
            Vec3::new(2.4, 2.0, 0.1),
            [0.95, 0.95, 0.95, 1.0],
        ),
        // Cube rouge entre la caméra et le miroir, plus bas que le regard.
        block(
            cube,
            Vec3::new(-2.6, 1.2, 9.0),
            Vec3::splat(0.9),
            [0.9, 0.05, 0.05, 1.0],
        ),
        block(
            cube,
            Vec3::new(2.2, 1.2, -4.0),
            Vec3::splat(0.9),
            [0.05, 0.7, 0.1, 1.0],
        ),
        pane,
    ];
    let mut post = settings(AntiAliasing::None);
    post.ray_tracing.enabled = true;
    post.ray_tracing.path_lighting = true;
    let mut run = |step: f32| {
        let frames = 24;
        let mut image = None;
        for i in 0..frames {
            let aside = Vec3::X * (i - frames + 1) as f32 * step;
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    time: i as f32 / 60.0,
                    camera: Camera3d::look_at(
                        Vec3::new(0.0, 1.4, 6.0) + aside,
                        Vec3::new(0.0, 1.2, 0.0) + aside,
                    ),
                    ..Frame3d::new(camera(), &scene)
                })
                .unwrap(),
            );
        }
        image.unwrap()
    };
    let still = run(0.0);
    let walked = run(0.04);
    if !r.renderer_3d().unwrap().ray_tracing_stats().supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    save("miroir_arret", &still);
    save("miroir_marche", &walked);
    let mut far = 0;
    let mut black = 0;
    for y in 118..250 {
        for x in 160..515 {
            let light = |image: &ImageData| {
                let i = ((y * SIZE.0 + x) * 4) as usize;
                image.rgba()[i..i + 3]
                    .iter()
                    .map(|c| i32::from(*c))
                    .sum::<i32>()
            };
            far += u32::from(diff(&still, &walked, x, y) > 90);
            black += u32::from(light(&walked) < 90 && light(&still) > 300);
        }
    }
    println!("ultra : miroir et vitre en marchant, {far} pixels faux, {black} noirs");
    // 520 quand l'objet reflété était cherché à une distance moyenne.
    assert!(far < 100, "traînées : {far} pixels");
    assert_eq!(black, 0, "pixels noirs au bord de la vitre");
}

/// Phases 121 et 151 : en « ultra », un sol mat au soleil garde sa luminosité quand la caméra marche
/// de côté, dans les deux sens. Il renvoie plus de soleil vers lui qu'à l'opposé, et la lumière
/// gardée des images d'avant restait celle d'un autre point de vue. L'ombre, elle, reste sombre.
#[test]
fn ultra_sunlit_ground_keeps_its_brightness_when_walking() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let mut mat = ModelData::builtin("@cube").unwrap();
    mat.materials[0].metallic = 0.0;
    mat.materials[0].roughness = 1.0;
    let mat = r.load_model(&mat).unwrap();
    let grey = [0.5, 0.5, 0.5, 1.0];
    let scene = [
        block(
            mat,
            Vec3::new(0.0, -0.05, 0.0),
            Vec3::new(80.0, 0.1, 80.0),
            grey,
        ),
        block(cube, Vec3::new(1.5, 1.0, 0.0), Vec3::splat(2.0), grey),
    ];
    let mut post = settings(AntiAliasing::None);
    post.ray_tracing.enabled = true;
    post.ray_tracing.path_lighting = true;
    let mut run = |step: f32| {
        let frames = 40;
        let mut image = None;
        for i in 0..frames {
            let aside = Vec3::X * (i - frames + 1) as f32 * step;
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    time: i as f32 / 60.0,
                    light: DirectionalLight {
                        direction: Vec3::new(1.0, -0.5, 0.0),
                        ..DirectionalLight::default()
                    },
                    camera: Camera3d::look_at(
                        Vec3::new(0.0, 1.7, 6.0) + aside,
                        Vec3::new(0.0, 0.5, 0.0) + aside,
                    ),
                    ..Frame3d::new(camera(), &scene)
                })
                .unwrap(),
            );
        }
        image.unwrap()
    };
    let (still, right, left) = (run(0.0), run(0.05), run(-0.05));
    if !r.renderer_3d().unwrap().ray_tracing_stats().supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    save("sol_arret", &still);
    save("sol_droite", &right);
    save("sol_gauche", &left);
    let mean = |image: &ImageData, (x0, y0): (u32, u32), (x1, y1): (u32, u32)| {
        let sum: u32 = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| u32::from(image.rgba()[((y * SIZE.0 + x) * 4 + 1) as usize]))
            .sum();
        sum as f32 / ((x1 - x0) * (y1 - y0)) as f32
    };
    let ground = |image: &ImageData| mean(image, (40, 270), (280, 350));
    let (at_rest, to_right, to_left) = (ground(&still), ground(&right), ground(&left));
    println!(
        "ultra : sol au soleil {at_rest:.2} à l'arrêt, {to_right:.2} et {to_left:.2} en marchant"
    );
    assert!(
        (to_right - at_rest).abs() < 1.0,
        "{to_right:.2} au lieu de {at_rest:.2}"
    );
    assert!(
        (to_left - at_rest).abs() < 1.0,
        "{to_left:.2} au lieu de {at_rest:.2}"
    );
}

/// Phase 173 : une vue immobile en « ultra » garde sa luminosité. L'anticrénelage y fait la moyenne
/// des images, et la carte graphique arrondissait chacune vers le bas : la pièce perdait 1,3 % de sa
/// lumière en une seconde.
#[test]
fn ultra_still_view_does_not_darken() {
    const SMALL: (u32, u32) = (160, 90);
    if renderer().is_none() {
        return;
    }
    let run = |aa: AntiAliasing| {
        let mut r = OffscreenRenderer::new(SMALL.0, SMALL.1).unwrap();
        let mut mat = ModelData::builtin("@cube").unwrap();
        mat.materials[0].metallic = 0.0;
        mat.materials[0].roughness = 1.0;
        let mat = r.load_model(&mat).unwrap();
        let scene = [block(
            mat,
            Vec3::new(0.0, -0.05, 0.0),
            Vec3::new(80.0, 0.1, 80.0),
            [0.5, 0.5, 0.5, 1.0],
        )];
        let mut post = settings(aa);
        post.ray_tracing.enabled = true;
        post.ray_tracing.path_lighting = true;
        let mut image = None;
        for i in 0..150 {
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    time: i as f32 / 60.0,
                    camera: Camera3d::look_at(Vec3::new(0.0, 1.7, 6.0), Vec3::ZERO),
                    ..Frame3d::new(camera(), &scene)
                })
                .unwrap(),
            );
        }
        let supported = r.renderer_3d().unwrap().ray_tracing_stats().supported;
        let image = image.unwrap();
        // Moitié basse : le sol seul.
        let ground = &image.rgba()[(SMALL.0 * SMALL.1 * 2) as usize..];
        let sum: u32 = ground
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[..3].iter().map(|c| u32::from(*c)).sum::<u32>())
            .sum();
        (supported, sum as f32 / (ground.len() / 4 * 3) as f32)
    };
    let (supported, plain) = run(AntiAliasing::None);
    if !supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    let (_, averaged) = run(AntiAliasing::Taa);
    println!("ultra : sol {plain:.2} sans anticrénelage, {averaged:.2} avec");
    assert!(
        (averaged - plain).abs() < 0.1,
        "{averaged:.2} au lieu de {plain:.2}"
    );
}

/// Phase 173 : le sol qui entre dans l'image n'a pas de lumière d'avant. Le bord de l'image
/// précédente, recopié à chaque pas, étirait vers l'intérieur la flaque d'une lampe.
#[test]
fn ultra_light_is_not_stretched_from_the_image_edge() {
    const SMALL: (u32, u32) = (160, 90);
    const STEPS: u16 = 40;
    if renderer().is_none() {
        return;
    }
    // Vue de dessus qui recule d'un demi-pixel par image, puis la même vue posée.
    let run = |walks: bool| {
        let mut r = OffscreenRenderer::new(SMALL.0, SMALL.1).unwrap();
        let mut mat = ModelData::builtin("@cube").unwrap();
        mat.materials[0].metallic = 0.0;
        mat.materials[0].roughness = 1.0;
        let mat = r.load_model(&mat).unwrap();
        let scene = [block(
            mat,
            Vec3::new(0.0, -0.05, 0.0),
            Vec3::new(80.0, 0.1, 80.0),
            [0.5, 0.5, 0.5, 1.0],
        )];
        let lamp = [PointLight {
            position: Vec3::new(0.0, 0.6, 2.0),
            color: Vec3::ONE,
            intensity: 3.0,
            range: 6.0,
            ..PointLight::default()
        }];
        let mut post = settings(AntiAliasing::None);
        post.ray_tracing.enabled = true;
        post.ray_tracing.path_lighting = true;
        let mut image = None;
        for i in 0..STEPS + 30 {
            let step = if walks {
                i.saturating_sub(30)
            } else {
                STEPS - 1
            };
            let z = f32::from(step) * 0.03;
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    time: f32::from(i) / 60.0,
                    point_lights: &lamp,
                    light: DirectionalLight {
                        intensity: 0.0,
                        ..DirectionalLight::default()
                    },
                    ..Frame3d::new(
                        Camera3d::look_at(Vec3::new(0.0, 5.0, z + 0.05), Vec3::new(0.0, 0.0, z)),
                        &scene,
                    )
                })
                .unwrap(),
            );
        }
        let supported = r.renderer_3d().unwrap().ray_tracing_stats().supported;
        let image = image.unwrap();
        save(if walks { "bord-marche" } else { "bord-pose" }, &image);
        // Les douze dernières lignes, au milieu.
        let mut sum = 0;
        for y in SMALL.1 - 12..SMALL.1 {
            for x in 60..100 {
                let at = ((y * SMALL.0 + x) * 4) as usize;
                sum += image.rgba()[at..at + 3]
                    .iter()
                    .map(|c| u32::from(*c))
                    .sum::<u32>();
            }
        }
        (supported, sum as f32 / (12 * 40 * 3) as f32)
    };
    let (supported, still) = run(false);
    if !supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    let (_, walked) = run(true);
    println!("ultra : bas de l'image {still:.1} posé, {walked:.1} en reculant");
    assert!(
        (walked - still).abs() < 0.04 * still,
        "{walked:.1} au lieu de {still:.1}"
    );
}

/// Phase 121 : en « ultra », au bord d'un objet, un rayon peut voir l'objet et la scène tramée ce
/// qui est derrière. Le pixel gardait alors la lumière de la scène tramée : des points clairs le
/// long des arêtes d'une pièce sombre.
#[test]
fn ultra_edges_have_no_bright_dots() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let ball = r
        .load_model(&ModelData::sphere(1.0, [0.8, 0.8, 0.8, 1.0]))
        .unwrap();
    // Boîte fermée autour de la caméra, éclairée par une petite lampe.
    let grey = [0.5, 0.5, 0.5, 1.0];
    let mut scene = Vec::new();
    for (axis, size) in [
        (Vec3::X, Vec3::new(0.2, 8.0, 12.0)),
        (Vec3::Y, Vec3::new(12.0, 0.2, 12.0)),
        (Vec3::Z, Vec3::new(12.0, 8.0, 0.2)),
    ] {
        let half = if axis == Vec3::Y { 3.0 } else { 5.0 };
        for side in [-1.0, 1.0] {
            scene.push(block(cube, axis * half * side, size, grey));
        }
    }
    for i in 0..5 {
        let x = i as f32 * 1.3 - 2.6;
        scene.push(ModelInstance::new(
            ball,
            Mat4::from_translation(Vec3::new(x, -1.0, -1.0)),
        ));
        scene.push(block(
            cube,
            Vec3::new(x, 1.0, -1.0),
            Vec3::new(0.5, 0.7, 0.5),
            grey,
        ));
    }
    let mut post = settings(AntiAliasing::None);
    post.ray_tracing.enabled = true;
    post.ray_tracing.path_lighting = true;
    let lamps = [PointLight {
        position: Vec3::new(0.0, 2.0, 3.0),
        color: Vec3::ONE,
        intensity: 6.0,
        range: 30.0,
        ..PointLight::default()
    }];
    let mut image = None;
    for i in 0..12 {
        image = Some(
            r.render_3d(&Frame3d {
                post: post.clone(),
                continuous: i > 0,
                time: i as f32 / 60.0,
                light: DirectionalLight {
                    intensity: 0.0,
                    ..DirectionalLight::default()
                },
                point_lights: &lamps,
                camera: Camera3d::look_at(Vec3::new(0.3, 0.4, 4.0), Vec3::new(0.0, 0.0, -1.0)),
                ..Frame3d::new(camera(), &scene)
            })
            .unwrap(),
        );
    }
    let image = image.unwrap();
    if !r.renderer_3d().unwrap().ray_tracing_stats().supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    save("aretes", &image);
    let light = |x: u32, y: u32| {
        let i = ((y * SIZE.0 + x) * 4) as usize;
        image.rgba()[i..i + 3]
            .iter()
            .map(|c| i32::from(*c))
            .sum::<i32>()
    };
    let mut dots = 0;
    for y in 1..SIZE.1 - 1 {
        for x in 1..SIZE.0 - 1 {
            let around = (0..9)
                .filter(|i| *i != 4)
                .map(|i| light(x + i % 3 - 1, y + i / 3 - 1))
                .max()
                .unwrap_or(0);
            dots += u32::from(light(x, y) > around + 45);
        }
    }
    println!("ultra : {dots} points clairs isolés");
    assert!(dots < 3, "points clairs sur les arêtes : {dots}");
}

/// Phase 173 : le programme de l'éclairage ultra taillé pour une scène rend exactement l'image du
/// programme général, avec chaque partie seule puis toutes ensemble.
#[test]
fn a_fitted_ultra_light_draws_the_same_image() {
    let Some((mut r, cube)) = renderer() else {
        return;
    };
    let mut post = settings(AntiAliasing::None);
    post.ray_tracing.enabled = true;
    post.ray_tracing.path_lighting = true;
    // Les cases du cache dépendent de l'ordre des fils : deux passages identiques diffèrent déjà.
    post.ray_tracing.path_cache = false;
    let ground = block(
        cube,
        Vec3::new(0.0, -0.05, 0.0),
        Vec3::new(20.0, 0.1, 20.0),
        [0.5, 0.45, 0.4, 1.0],
    );
    let dressed = |x: f32, material: MaterialOverride| ModelInstance {
        material: Some(material),
        ..block(cube, Vec3::new(x, 0.5, 0.0), Vec3::ONE, [1.0; 4])
    };
    let box_ = dressed(0.0, MaterialOverride::default());
    let glow = dressed(
        -2.0,
        MaterialOverride {
            emissive: [4.0, 2.0, 1.0],
            ..MaterialOverride::default()
        },
    );
    let glass = dressed(
        2.0,
        MaterialOverride {
            shading: ShadingModel::Glass,
            ..MaterialOverride::default()
        },
    );
    let lamp = [PointLight {
        position: Vec3::new(1.0, 3.0, 2.0),
        ..PointLight::default()
    }];
    let night = DirectionalLight {
        intensity: 0.0,
        ..DirectionalLight::default()
    };
    let scenes = [
        ("soleil", vec![ground, box_], &lamp[..0], false),
        ("lampe, la nuit", vec![ground, box_], &lamp[..], true),
        ("objet lumineux", vec![ground, box_, glow], &lamp[..0], true),
        ("verre", vec![ground, box_, glass], &lamp[..0], false),
        ("tout", vec![ground, box_, glow, glass], &lamp[..], false),
    ];
    for (name, scene, lamps, dark) in &scenes {
        let mut draw = |fitted: bool| {
            r.renderer_3d().unwrap().fit_light_now = fitted;
            let mut image = None;
            for i in 0..6 {
                let light = if *dark {
                    night
                } else {
                    DirectionalLight::default()
                };
                let frame = Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    light,
                    point_lights: lamps,
                    ..Frame3d::new(camera(), scene)
                };
                image = Some(r.render_3d(&frame).unwrap());
            }
            let stats = r.renderer_3d().unwrap().ray_tracing_stats();
            (image.unwrap(), stats.supported, stats.path_fitted)
        };
        let (general, supported, _) = draw(false);
        if !supported {
            eprintln!("pas de ray tracing, test ignoré");
            return;
        }
        let (fitted, _, used) = draw(true);
        assert!(used, "{name} : programme général");
        assert!(general.rgba() == fitted.rgba(), "{name} : l'image a changé");
        let lit = general.rgba().chunks(4).filter(|p| p[0] > 20).count();
        assert!(lit > 1000, "{name} : image noire");
    }
}

/// Qualité élevée : ce qui entre dans l'image n'a ni occlusion, ni rebonds, ni reflet d'avant. Le
/// bord de l'image précédente, recopié à chaque pas, étirait vers l'intérieur l'ombre au pied d'un
/// muret (1 % trop sombre).
#[test]
fn high_light_is_not_stretched_from_the_image_edge() {
    const SMALL: (u32, u32) = (160, 90);
    const STEPS: u16 = 40;
    if renderer().is_none() {
        return;
    }
    // Vue de dessus qui recule d'un demi-pixel par image, puis la même vue posée.
    let run = |walks: bool| {
        let mut r = OffscreenRenderer::new(SMALL.0, SMALL.1).unwrap();
        let mut mat = ModelData::builtin("@cube").unwrap();
        mat.materials[0].metallic = 0.0;
        mat.materials[0].roughness = 1.0;
        let mat = r.load_model(&mat).unwrap();
        let scene = [
            block(
                mat,
                Vec3::new(0.0, -0.05, 0.0),
                Vec3::new(80.0, 0.1, 80.0),
                [0.5, 0.5, 0.5, 1.0],
            ),
            block(
                mat,
                Vec3::new(0.0, 0.2, 2.75),
                Vec3::new(20.0, 0.4, 0.3),
                [0.9, 0.05, 0.05, 1.0],
            ),
        ];
        let mut post = PostSettings::preset(se_render::Quality::High);
        post.anti_aliasing = AntiAliasing::None;
        post.ray_tracing.enabled = true;
        post.ray_tracing.ao = true;
        post.ray_tracing.ao_radius = 3.0;
        post.exposure.auto = false;
        let lamp = [PointLight {
            position: Vec3::new(0.0, 0.6, 2.0),
            color: Vec3::ONE,
            intensity: 3.0,
            range: 6.0,
            ..PointLight::default()
        }];
        let mut image = None;
        for i in 0..STEPS + 30 {
            let step = if walks {
                i.saturating_sub(30)
            } else {
                STEPS - 1
            };
            let z = f32::from(step) * 0.03;
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    continuous: i > 0,
                    time: f32::from(i) / 60.0,
                    point_lights: &lamp,
                    light: DirectionalLight {
                        intensity: 0.0,
                        ..DirectionalLight::default()
                    },
                    ..Frame3d::new(
                        Camera3d::look_at(Vec3::new(0.0, 5.0, z + 0.05), Vec3::new(0.0, 0.0, z)),
                        &scene,
                    )
                })
                .unwrap(),
            );
        }
        let supported = r.renderer_3d().unwrap().ray_tracing_stats().supported;
        let image = image.unwrap();
        // Les sept dernières lignes, au milieu : le sol tout juste entré.
        let mut sum = 0;
        for y in SMALL.1 - 7..SMALL.1 {
            for x in 60..100 {
                let at = ((y * SMALL.0 + x) * 4) as usize;
                let pixel = &image.rgba()[at..at + 3];
                sum += pixel.iter().map(|c| u32::from(*c)).sum::<u32>();
            }
        }
        (supported, sum as f32 / (7 * 40 * 3) as f32)
    };
    let (supported, still) = run(false);
    if !supported {
        eprintln!("pas de ray tracing, test ignoré");
        return;
    }
    let (_, walked) = run(true);
    println!("élevée : bas de l'image {still:.2} posé, {walked:.2} en reculant");
    assert!(
        (walked - still).abs() < 0.6,
        "{walked:.2} au lieu de {still:.2}"
    );
}
