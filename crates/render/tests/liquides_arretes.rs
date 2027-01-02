//! Phase 185 : une flaque arrêtée garde sa couleur d'une image à l'autre. L'image finale est la même
//! qu'en la recalculant à chaque fois, et un liquide qui coule est toujours recalculé.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use se_render::{
    AntiAliasing, Camera3d, FlowMesh, FlowVertex, FlowingSurface, Frame3d, ImageData, LiquidLook,
    ModelData, ModelInstance, OffscreenRenderer, PostSettings, Sky, WaterSurface, fold_normal,
};

const DT: f32 = 1.0 / 60.0;
/// Assez pour que le liquide soit tenu pour arrêté, puis repris plusieurs fois.
const IMAGES: u32 = 36;
/// Passe faite seulement par une image qui recalcule les liquides.
const FULL: &str = "liquides (copie de l'image)";

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(320, 180) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Goutte aplatie posée sur le sol, d'un mètre de rayon.
fn puddle() -> Arc<FlowMesh> {
    let (rings, around) = (24_u16, 48_u16);
    let mut mesh = FlowMesh::default();
    let flat = Vec3::new(1.0, 0.3, 1.0);
    for i in 0..=rings {
        let tilt = std::f32::consts::PI * f32::from(i) / f32::from(rings);
        for k in 0..=around {
            let turn = std::f32::consts::TAU * f32::from(k) / f32::from(around);
            let n = Vec3::new(tilt.sin() * turn.cos(), tilt.cos(), tilt.sin() * turn.sin());
            mesh.vertices.push(FlowVertex {
                position: (n * flat + Vec3::Y * 0.3).to_array(),
                slope: fold_normal((n / flat).normalize()),
                depth: 0.6,
                ..FlowVertex::default()
            });
            if i < rings && k < around {
                let (a, b) = (i * (around + 1) + k, (i + 1) * (around + 1) + k);
                mesh.indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }
    Arc::new(mesh)
}

struct Film {
    /// Tourne autour de la flaque (degrés par seconde).
    turn: f32,
    /// Le maillage change à chaque image, comme un liquide qui coule.
    flows: bool,
    keep: bool,
}

/// Dernière image du film, et nombre d'images où les liquides ont été recalculés.
fn play(film: &Film) -> Option<(ImageData, u32)> {
    let mut r = renderer()?;
    r.renderer_3d().unwrap().keep_still_liquids(film.keep);
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.5, 0.3, 0.2, 1.0]))
        .unwrap();
    let still = puddle();
    let (mut image, mut full) = (None, 0);
    for at in 0..IMAGES {
        let time = at as f32 * DT;
        let mesh = if film.flows { puddle() } else { still.clone() };
        let water = [WaterSurface {
            center: Vec3::Y * 0.3,
            size: Vec2::ONE,
            river: false,
            wave_height: 0.0,
            flow: Vec2::ZERO,
            depth: 1.0,
            ice: 0.0,
            look: LiquidLook::painted(Vec3::new(0.02, 0.05, 0.06)),
            wakes: None,
            flowing: Some(FlowingSurface {
                drops: true,
                meshes: vec![mesh],
                lag: 0.0,
                foams: false,
            }),
            sea: None,
        }];
        let turn = (film.turn * time).to_radians();
        let eye = Vec3::new(3.5 * turn.sin(), 1.8, 3.5 * turn.cos());
        let at_ground = |at: Vec3, size: Vec3| {
            ModelInstance::new(cube, Mat4::from_translation(at) * Mat4::from_scale(size))
        };
        let scene = [
            at_ground(Vec3::Y * -0.5, Vec3::new(20.0, 1.0, 20.0)),
            at_ground(Vec3::new(-0.6, 0.5, -1.6), Vec3::splat(1.0)),
        ];
        let sky = Sky {
            time: 100.0 + time,
            ..Sky::default()
        };
        let frame = Frame3d {
            water: &water,
            light: sky.light(),
            sky: Some(sky),
            continuous: at > 0,
            dt: DT,
            time: sky.time,
            post: PostSettings {
                anti_aliasing: AntiAliasing::Taa,
                ..PostSettings::off()
            },
            ..Frame3d::new(Camera3d::look_at(eye, Vec3::Y * 0.2), &scene)
        };
        image = Some(r.render_3d(&frame).unwrap());
        let passes = &r.renderer_3d().unwrap().profile().passes;
        full += u32::from(passes.iter().any(|p| p.name == FULL));
    }
    Some((image.unwrap(), full))
}

/// Écart moyen, et écart que dépasse un pixel sur mille, en niveaux (0 à 255).
fn gap(a: &ImageData, b: &ImageData) -> (f32, f32) {
    let mut all: Vec<f32> = (a.rgba().iter().zip(b.rgba()))
        .map(|(a, b)| (f32::from(*a) - f32::from(*b)).abs())
        .collect();
    let mean = all.iter().sum::<f32>() / all.len() as f32;
    all.sort_by(f32::total_cmp);
    (mean, all[all.len() * 999 / 1000])
}

#[test]
fn a_still_puddle_keeps_its_color() {
    for (turn, most) in [(0.0, 20), (30.0, 28)] {
        let film = |keep| Film {
            turn,
            flows: false,
            keep,
        };
        let Some((truth, all)) = play(&film(false)) else {
            return;
        };
        let (kept, full) = play(&film(true)).unwrap();
        let apart = gap(&truth, &kept);
        println!("{turn} °/s : {full} images complètes sur {all}, écart {apart:?}");
        assert!(full <= most && full < all, "{turn} °/s : {full} sur {all}");
        assert!(apart.0 < 0.1 && apart.1 <= 4.0, "{turn} °/s : {apart:?}");
    }
}

#[test]
fn a_flowing_liquid_is_never_kept() {
    let film = |keep| Film {
        turn: 0.0,
        flows: true,
        keep,
    };
    let Some((truth, all)) = play(&film(false)) else {
        return;
    };
    let (image, full) = play(&film(true)).unwrap();
    assert_eq!(full, all);
    assert_eq!(gap(&truth, &image), (0.0, 0.0));
}
