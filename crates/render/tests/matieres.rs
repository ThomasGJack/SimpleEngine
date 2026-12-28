//! Cartes des matières glTF : relief, rugosité, métal, occlusion, émission, couleurs de
//! sommets, vernis, verre et découpe, lues dans un `.glb` et montrées par le moteur.
//!
//! `matieres/voiture.glb` vient de Blender (`tools/blender/voiture_cartes.py`), qui en rend aussi
//! l'image de comparaison.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test -p se_render --test matieres`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Mat4, Vec3};
use se_render::{
    AnimationPose, AntiAliasing, Camera3d, DirectionalLight, Frame3d, ImageData, MaterialOverride,
    ModelData, ModelInstance, OffscreenRenderer, PathTraceSettings, PostSettings, Quality,
    RenderError, SurfaceLayer, SurfaceLayerKind, SurfaceLayerMask, Tonemap,
};

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = PathBuf::from(dir).join(format!("matieres_{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
}

fn fixture(name: &str) -> ModelData {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/matieres");
    ModelData::from_glb_file(folder.join(name)).unwrap()
}

/// Part des pixels nettement différents.
fn changed(a: &ImageData, b: &ImageData) -> f32 {
    let (a, b) = (a.rgba().as_chunks::<4>().0, b.rgba().as_chunks::<4>().0);
    let far = |(p, q): &(&[u8; 4], &[u8; 4])| (0..3).any(|k| p[k].abs_diff(q[k]) > 8);
    a.iter().zip(b).filter(far).count() as f32 / a.len() as f32
}

/// Mêmes caméra, soleil, ciel uni et absence de retouche que dans Blender.
fn blender_view(instances: &[ModelInstance]) -> Frame3d<'_> {
    let mut camera = Camera3d::look_at(Vec3::new(4.2, 2.0, 4.6), Vec3::new(0.0, 0.6, 0.2));
    camera.fov_y = 38.0_f32.to_radians();
    let sky = Vec3::new(0.35, 0.45, 0.6);
    let mut post = PostSettings::preset(Quality::High);
    post.tonemap = Tonemap::None;
    post.exposure.auto = false;
    post.exposure.compensation = 0.0;
    post.bloom.enabled = false;
    post.vignette.enabled = false;
    post.anti_aliasing = AntiAliasing::None;
    Frame3d {
        light: DirectionalLight {
            direction: Vec3::new(-0.5, -0.8, -0.45).normalize(),
            intensity: 3.0,
            color: Vec3::ONE,
            ambient: sky,
            ..DirectionalLight::default()
        },
        clear_color: [0.35, 0.45, 0.6, 1.0],
        post,
        ..Frame3d::new(camera, instances)
    }
}

#[test]
fn a_blender_car_is_read_whole() {
    let model = fixture("voiture.glb");
    assert_eq!(model.notes, Vec::<String>::new());
    let find = |name: &str| {
        let m = model.materials.iter().find(|m| m.name == name);
        m.unwrap_or_else(|| panic!("matière {name}"))
    };
    assert!(find("Pneu").maps.normal.is_some());
    assert!(find("Jante").maps.has_roughness);
    let paint = &find("Peinture").maps;
    assert!(
        (paint.coat, paint.coat_roughness) == (1.0, 0.03),
        "{paint:?}"
    );
    let glass = &find("Vitre").maps;
    assert!(glass.transmission == 1.0 && (glass.ior - 1.45).abs() < 1e-3);
    let lamp = find("Feux");
    assert!(lamp.maps.emissive.is_some() && lamp.emissive[0] > 3.9);
    let ground = find("Sol");
    assert!(ground.base_color_texture.is_some() && ground.maps.occlusion == 1.0);
    // Couleurs de sommets de la boule ; pas d'attributs en plus là où rien n'en a besoin.
    let ball = model.meshes.iter().find(|m| m.name.contains("Boule"));
    let tones = ball.unwrap().detail.iter().map(|d| d.color);
    assert!(tones.collect::<std::collections::HashSet<_>>().len() > 10);
}

#[test]
fn every_map_shows_on_screen() {
    let mut renderer = OffscreenRenderer::new(240, 136).unwrap();
    let model = fixture("voiture.glb");
    let mut shot = |model: &ModelData| {
        let id = renderer.load_model(model).unwrap();
        let instances = [ModelInstance::new(id, Mat4::IDENTITY)];
        renderer.render_3d(&blender_view(&instances)).unwrap()
    };
    let whole = shot(&model);
    save("moteur", &whole);
    type Strip = fn(&mut ModelData);
    let cases: [(&str, f32, Strip); 6] = [
        ("relief", 0.015, |m| {
            for m in &mut m.materials {
                m.maps.normal = None;
            }
        }),
        ("rugosité", 0.02, |m| {
            for m in &mut m.materials {
                m.maps.surface = None;
                m.maps.has_roughness = false;
                m.maps.occlusion = 0.0;
            }
        }),
        ("émission", 0.001, |m| {
            for m in &mut m.materials {
                m.maps.emissive = None;
            }
        }),
        ("vernis", 0.02, |m| {
            for m in &mut m.materials {
                m.maps.coat = 0.0;
            }
        }),
        ("verre", 0.005, |m| {
            for m in &mut m.materials {
                m.maps.transmission = 0.0;
            }
        }),
        ("couleurs de sommets", 0.01, |m| {
            for d in m.meshes.iter_mut().flat_map(|m| &mut m.detail) {
                d.color = u32::MAX;
            }
        }),
    ];
    for (what, least, strip) in cases {
        let mut without = model.clone();
        strip(&mut without);
        let part = changed(&whole, &shot(&without));
        println!("{what} : {part:.4}");
        assert!(part > least, "{what} ne se voit pas : {part}");
    }
}

/// Des éclaboussures salissent le bas d'une caisse vernie et laissent le haut.
#[test]
fn mud_splashes_stay_low_and_hide_the_varnish() {
    let mut renderer = OffscreenRenderer::new(240, 136).unwrap();
    let mut varnished = ModelData::cube(2.0, [0.6, 0.1, 0.1, 1.0]);
    for m in &mut varnished.materials {
        m.maps.coat = 1.0;
    }
    let id = renderer.load_model(&varnished).unwrap();
    let mut shot = |mud: f32| {
        let mut dirty = MaterialOverride {
            keep_model_color: true,
            base_color: [1.0; 4],
            ..MaterialOverride::default()
        };
        dirty.layers[0] = Some(SurfaceLayer {
            kind: SurfaceLayerKind::Dirt,
            color: [0.07, 0.045, 0.026],
            amount: mud,
            mask: SurfaceLayerMask::Splash,
            scale: 0.8,
            softness: 0.25,
        });
        let mut case = ModelInstance::new(id, Mat4::IDENTITY);
        case.material = Some(dirty);
        renderer.render_3d(&blender_view(&[case])).unwrap()
    };
    let (clean, muddy) = (shot(0.0), shot(1.0));
    save("boue", &muddy);
    let rows = |image: &ImageData, from: usize, to: usize| -> ImageData {
        let row = 240 * 4;
        ImageData::from_rgba(
            240,
            (to - from) as u32,
            image.rgba()[from * row..to * row].to_vec(),
        )
        .unwrap()
    };
    let part = |from, to| changed(&rows(&clean, from, to), &rows(&muddy, from, to));
    let (high, low) = (part(0, 45), part(68, 136));
    println!("haut {high:.4}, bas {low:.4}");
    assert!(low > 0.03 && high < low * 0.2, "haut {high}, bas {low}");
}

/// Le relief suit les os : plié, le bras montre encore ses bosses, éclairées par le même côté.
#[test]
fn relief_follows_a_bent_arm() {
    let mut renderer = OffscreenRenderer::new(240, 240).unwrap();
    let model = fixture("bras.glb");
    assert!(model.meshes[0].skin.len() == model.meshes[0].vertices.len());
    let mut flat = model.clone();
    for m in &mut flat.materials {
        m.maps.normal = None;
    }
    let (bumpy, flat) = (
        renderer.load_model(&model).unwrap(),
        renderer.load_model(&flat).unwrap(),
    );
    let mut shot = |id, time| {
        let mut instance = ModelInstance::new(id, Mat4::IDENTITY);
        instance.pose = Some(AnimationPose {
            clip: Some(0),
            time,
            looping: false,
        });
        let instances = [instance];
        let mut frame = blender_view(&instances);
        frame.camera = Camera3d::look_at(Vec3::new(2.2, 1.4, 2.6), Vec3::new(0.0, 1.0, 0.0));
        renderer.render_3d(&frame).unwrap()
    };
    let bent = shot(bumpy, 1.0);
    save("bras_plie", &bent);
    let (straight_part, bent_part) = (
        changed(&shot(bumpy, 0.0), &shot(flat, 0.0)),
        changed(&bent, &shot(flat, 1.0)),
    );
    println!("{straight_part} {bent_part}");
    assert!(
        changed(&shot(bumpy, 0.0), &bent) > 0.02,
        "le bras ne plie pas"
    );
    assert!(straight_part > 0.005 && bent_part > 0.5 * straight_part);
}

/// Le rendu de référence montre les mêmes cartes : les deux images restent proches.
#[test]
fn the_reference_shows_the_same_maps() {
    let mut renderer = OffscreenRenderer::new(240, 136).unwrap();
    let id = renderer.load_model(&fixture("voiture.glb")).unwrap();
    let instances = [ModelInstance::new(id, Mat4::IDENTITY)];
    let frame = blender_view(&instances);
    let image = renderer.render_3d(&frame).unwrap();
    let settings = PathTraceSettings {
        samples: 24,
        bounces: 6,
    };
    let reference = match renderer.render_reference(&frame, settings) {
        Ok(r) => r.image,
        Err(RenderError::RayTracingUnavailable(reason)) => return println!("{reason}"),
        Err(e) => panic!("{e}"),
    };
    save("reference", &reference);
    let sum: u64 = (image.rgba().iter().zip(reference.rgba()))
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    let mean = sum as f32 / image.rgba().len() as f32;
    println!("écart moyen {mean}");
    assert!(mean < 5.0, "écart moyen {mean} / 255");
}

/// Capture d'un fichier au choix : `SE_GLB=modele.glb SE_SHOT_DIR=dossier`.
#[test]
fn show_a_chosen_file() {
    let Ok(path) = std::env::var("SE_GLB") else {
        return;
    };
    let model = ModelData::from_glb_file(path).unwrap();
    println!("{:#?}\n{:#?}", model.notes, model.materials);
    let mut renderer = OffscreenRenderer::new(1280, 720).unwrap();
    let id = renderer.load_model(&model).unwrap();
    let turned = |x: f32, angle: f32| {
        let place = Mat4::from_translation(Vec3::new(x, 0.0, 0.0)) * Mat4::from_rotation_y(angle);
        ModelInstance::new(id, place)
    };
    let instances = [turned(-0.6, std::f32::consts::PI), turned(0.6, 2.2)];
    let mut frame = blender_view(&instances);
    frame.camera = Camera3d::look_at(Vec3::new(0.0, 1.2, 3.0), Vec3::new(0.0, 0.95, 0.0));
    save("fichier", &renderer.render_3d(&frame).unwrap());
    frame.camera = Camera3d::look_at(Vec3::new(-0.45, 1.6, 0.9), Vec3::new(-0.6, 1.5, 0.0));
    save("fichier_pres", &renderer.render_3d(&frame).unwrap());
}
