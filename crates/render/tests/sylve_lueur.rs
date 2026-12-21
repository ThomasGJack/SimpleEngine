//! Maille Sylve et Lueur (phase 73) sur GPU réel : les modèles Maille reçoivent la lumière
//! indirecte de Lueur, la bloquent et la renvoient, en champ de distance comme en RT matériel.
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR` : captures.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, ImageData, LueurMode, MailleInstance, MailleMesh,
    MailleSettings, ModelData, ModelId, ModelInstance, OffscreenRenderer, PostSettings, Quality,
    TreeSettings, rock_mesh, tree_mesh,
};

const W: u32 = 192;
const H: u32 = 128;

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(W, H) {
        Ok(mut r) => r
            .gpu_and_renderer_3d()
            .unwrap()
            .1
            .maille()
            .is_supported()
            .then_some(r),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

fn settings(lueur: bool, mode: LueurMode) -> PostSettings {
    let mut s = PostSettings::preset(Quality::Medium);
    s.exposure.auto = false;
    s.vignette.enabled = false;
    s.ssao.enabled = false;
    s.contact_shadows.enabled = false;
    s.gi.enabled = false;
    s.reflections.enabled = false;
    s.lueur.enabled = lueur;
    s.lueur.mode = mode;
    s
}

fn modes(r: &mut OffscreenRenderer) -> Vec<LueurMode> {
    let mut modes = vec![LueurMode::Software];
    if r.gpu_and_renderer_3d()
        .unwrap()
        .1
        .lueur_hardware_available()
    {
        modes.push(LueurMode::Hardware);
    }
    modes
}

fn block(cube: ModelId, center: Vec3, size: Vec3, tint: [f32; 4]) -> ModelInstance {
    ModelInstance {
        tint,
        ..ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center),
        )
    }
}

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/{name}.png"), image.to_png().unwrap()).unwrap();
    }
}

/// Couleur moyenne d'un rectangle de l'image (0 à 1 sur chaque axe).
fn mean(image: &ImageData, x: (f32, f32), y: (f32, f32)) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut n = 0.0;
    for py in (y.0 * H as f32) as u32..(y.1 * H as f32) as u32 {
        for px in (x.0 * W as f32) as u32..(x.1 * W as f32) as u32 {
            let at = ((py * W + px) * 4) as usize;
            for (s, v) in sum.iter_mut().zip(&image.rgba()[at..at + 3]) {
                *s += f32::from(*v);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

/// Un rocher Maille gris à l'ombre, face à un mur rouge en plein soleil : avec Lueur, il
/// rougit (lumière reçue du mur) ; sans, il garde la couleur de l'ambiante.
#[test]
fn maille_receives_the_light_bounced_by_a_wall() {
    let Some(mut r) = renderer() else {
        return;
    };
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    let cube = r3.load_model(gpu, &ModelData::cube(1.0, [1.0; 4])).unwrap();
    let mesh = Arc::new(MailleMesh::from_lod_mesh(&rock_mesh(5, 3), "rocher").unwrap());
    let scale = 1.0 / mesh.bounds.1;
    r3.maille_mut()
        .add_model(
            gpu,
            mesh,
            vec![MailleInstance::new(Vec3::new(0.0, 1.2, 0.0), 0.0, scale)],
            MailleSettings::default(),
        )
        .unwrap();
    let scene = [
        block(
            cube,
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(12.0, 0.2, 12.0),
            [0.5, 0.5, 0.5, 1.0],
        ),
        block(
            cube,
            Vec3::new(0.0, 2.0, -3.0),
            Vec3::new(8.0, 4.0, 0.3),
            [0.9, 0.05, 0.05, 1.0],
        ),
    ];
    let shot = |r: &mut OffscreenRenderer, lueur: bool, mode: LueurMode| {
        // Soleil dans le dos du rocher vu du mur : la face visible (côté mur) est à l'ombre.
        let frame = Frame3d {
            light: DirectionalLight {
                direction: Vec3::new(0.0, -0.5, -1.0).normalize(),
                ambient: Vec3::splat(0.08),
                ..DirectionalLight::default()
            },
            post: settings(lueur, mode),
            ..Frame3d::new(
                Camera3d::look_at(Vec3::new(1.6, 1.6, -2.5), Vec3::new(0.0, 1.2, 0.0)),
                &scene,
            )
        };
        r.render_3d(&frame).unwrap()
    };
    let redness = |image: &ImageData| {
        let c = mean(image, (0.42, 0.58), (0.4, 0.6));
        c[0] / c[1].max(1.0)
    };
    let off = shot(&mut r, false, LueurMode::Software);
    save("maille_mur_sans_lueur", &off);
    for mode in modes(&mut r) {
        let on = shot(&mut r, true, mode);
        save(&format!("maille_mur_lueur_{mode:?}"), &on);
        let (a, b) = (redness(&off), redness(&on));
        eprintln!("{mode:?} : rouge / vert {a:.2} sans Lueur, {b:.2} avec");
        assert!(
            b > a * 1.3,
            "le rocher ne reçoit pas la lumière du mur : {a} {b}"
        );
    }
}

/// Un bosquet serré assombrit le sol sous ses feuilles (lumière du ciel bloquée), même sans
/// soleil donc sans carte d'ombre ; Lueur tourne aussi quand la scène n'a que du Maille.
#[test]
fn forest_blocks_the_sky_light() {
    let Some(mut r) = renderer() else {
        return;
    };
    let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
    let cube = r3.load_model(gpu, &ModelData::cube(1.0, [1.0; 4])).unwrap();
    let ground = [block(
        cube,
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(60.0, 0.2, 60.0),
        [0.6, 0.6, 0.6, 1.0],
    )];
    let mesh = Arc::new(
        MailleMesh::from_lod_mesh_with_volume(&tree_mesh(&TreeSettings::default()), "feuillu")
            .unwrap(),
    );
    let trees: Vec<MailleInstance> = (0..81)
        .map(|i| {
            let p = Vec3::new((i % 9 - 4) as f32 * 3.0, 0.0, (i / 9 - 4) as f32 * 3.0);
            MailleInstance::new(p, i as f32, 1.0)
        })
        .collect();
    let frame = |scene: &'static [ModelInstance], mode| Frame3d {
        light: DirectionalLight {
            intensity: 0.0,
            ambient: Vec3::splat(0.5),
            ..DirectionalLight::default()
        },
        post: settings(true, mode),
        ..Frame3d::new(
            // Entre quatre arbres, vers le sol.
            Camera3d::look_at(Vec3::new(1.5, 1.7, 1.5), Vec3::new(1.5, 0.0, 0.9)),
            scene,
        )
    };
    let ground: &'static [ModelInstance] = Box::leak(Box::new(ground));
    for mode in modes(&mut r) {
        let open = r.render_3d(&frame(ground, mode)).unwrap();
        let (gpu, r3) = r.gpu_and_renderer_3d().unwrap();
        let id = r3
            .maille_mut()
            .add_model(
                gpu,
                mesh.clone(),
                trees.clone(),
                MailleSettings {
                    double_sided: true,
                    ..MailleSettings::default()
                },
            )
            .unwrap();
        let under = r.render_3d(&frame(ground, mode)).unwrap();
        save(&format!("sylve_sol_libre_{mode:?}"), &open);
        save(&format!("sylve_sol_couvert_{mode:?}"), &under);
        let stats = r.gpu_and_renderer_3d().unwrap().1.lueur_stats().clone();
        assert!(stats.instances > 40, "{stats:?}");
        let zone = |i| mean(i, (0.4, 0.6), (0.4, 0.6))[1];
        let (a, b) = (zone(&open), zone(&under));
        eprintln!("{mode:?} : sol {a:.1} à découvert, {b:.1} sous les arbres");
        assert!(
            a > 20.0 && b < a * 0.8,
            "la forêt ne bloque pas le ciel : {a} {b}"
        );

        // Rien que du Maille : Lueur reste actif.
        r.render_3d(&frame(&[], mode)).unwrap();
        let (_, r3) = r.gpu_and_renderer_3d().unwrap();
        assert!(r3.lueur_stats().active, "{:?}", r3.lueur_stats());
        // Modèle retiré : son champ l'est aussi.
        r3.maille_mut().remove_model(id);
        let again = r.render_3d(&frame(ground, mode)).unwrap();
        assert!((zone(&again) - a).abs() < 2.0, "{} {a}", zone(&again));
    }
}
