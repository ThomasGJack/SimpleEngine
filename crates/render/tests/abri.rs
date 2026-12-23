//! Un toit abrite de la pluie et de la neige : ni goutte, ni flaque, ni neige dans une maison.
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Camera3d, CloudMap, CloudScene, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance,
    Mover, OffscreenRenderer, PostSettings, Quality, Sky,
};

const W: u32 = 480;
const H: u32 = 270;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join(format!("{name}.png")),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

struct Scene {
    renderer: OffscreenRenderer,
    parts: Vec<ModelInstance>,
}

impl Scene {
    fn new() -> Self {
        let mut renderer = OffscreenRenderer::new(W, H).unwrap();
        let cube = renderer
            .load_model(&ModelData::cube(1.0, [1.0; 4]))
            .unwrap();
        let part = |at: Vec3, size: Vec3| {
            let mut i =
                ModelInstance::new(cube, Mat4::from_translation(at) * Mat4::from_scale(size));
            i.material = Some(MaterialOverride {
                base_color: [0.45, 0.42, 0.38, 1.0],
                roughness: 0.9,
                ..MaterialOverride::default()
            });
            i
        };
        // Sol, trois murs et un toit de 8 m sur 8 m ; la maison est ouverte vers +Z.
        let parts = vec![
            part(Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 1.0, 200.0)),
            part(Vec3::new(0.0, 1.5, -4.0), Vec3::new(8.0, 3.0, 0.2)),
            part(Vec3::new(-4.0, 1.5, 0.0), Vec3::new(0.2, 3.0, 8.0)),
            part(Vec3::new(4.0, 1.5, 0.0), Vec3::new(0.2, 3.0, 8.0)),
            part(Vec3::new(0.0, 3.1, 0.0), Vec3::new(8.4, 0.2, 8.4)),
        ];
        Self { renderer, parts }
    }

    /// `wet` : part du film d'eau que la pluie a laissé partout.
    fn shot(
        &mut self,
        name: &str,
        (eye, look): (Vec3, Vec3),
        (sky, wet): (Sky, f32),
        movers: &[Mover],
    ) -> ImageData {
        let film = CloudMap {
            half: 1000.0,
            side: 2,
            texels: Arc::new(vec![[wet, 0.0, 0.0, 0.0]; 4]),
            revision: 1 + wet as u64,
            ..CloudMap::default()
        };
        let empty = CloudMap {
            half: 1000.0,
            side: 2,
            texels: Arc::new(vec![[0.0; 4]; 4]),
            revision: 1,
            ..CloudMap::default()
        };
        let clouds = CloudScene {
            base: 1000.0,
            freezing: 3000.0,
            top: 3000.0,
            near: empty.clone(),
            far: empty,
            wet: film,
            ..CloudScene::default()
        };
        let frame = Frame3d {
            light: sky.light(),
            sky: Some(sky),
            clouds: Some(&clouds),
            movers,
            post: PostSettings::preset(Quality::Medium),
            ..Frame3d::new(Camera3d::look_at(eye, look), &self.parts)
        };
        let image = self.renderer.render_3d(&frame).unwrap();
        save(name, &image);
        image
    }
}

fn weather() -> Sky {
    Sky {
        sun_direction: Vec3::new(-0.3, -0.8, -0.4).normalize(),
        cloud_cover: 0.9,
        fog_density: 0.0,
        wind: Vec2::ZERO,
        living: true,
        time: 3.0,
        ..Sky::default()
    }
}

/// Intensité lumineuse d'un niveau de l'image (sRGB).
fn linear(level: u8) -> f32 {
    let c = f32::from(level) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `image` ramenée à la clarté moyenne de `like`. Sous la pluie, le ciel est plus sombre, donc
/// la pièce aussi, partout pareil : ce n'est pas de l'eau qui entre.
fn as_bright_as(image: &ImageData, like: &ImageData) -> ImageData {
    let light = |i: &ImageData| -> f32 {
        let texels = i.rgba().as_chunks::<4>().0.iter();
        texels.flat_map(|t| &t[..3]).map(|&c| linear(c)).sum()
    };
    let gain = light(like) / light(image);
    let mut texels = image.rgba().to_vec();
    for t in texels.as_chunks_mut::<4>().0 {
        for c in &mut t[..3] {
            let l = linear(*c) * gain;
            let s = if l <= 0.003_130_8 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            *c = (s * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    ImageData::from_rgba(W, H, texels).unwrap()
}

/// Points différents entre deux images, dans le rectangle `(x, y)` (parts de l'image).
fn changed(a: &ImageData, b: &ImageData, x: (f32, f32), y: (f32, f32)) -> f32 {
    let (w, h) = (W as f32, H as f32);
    let (mut n, mut total) = (0u32, 0u32);
    for j in (y.0 * h) as u32..(y.1 * h) as u32 {
        for i in (x.0 * w) as u32..(x.1 * w) as u32 {
            let k = ((j * W + i) * 4) as usize;
            let gap = (0..3)
                .map(|c| a.rgba()[k + c].abs_diff(b.rgba()[k + c]))
                .max()
                .unwrap();
            n += u32::from(gap > 6);
            total += 1;
        }
    }
    n as f32 / total as f32
}

const INSIDE: (Vec3, Vec3) = (Vec3::new(0.0, 1.7, 2.5), Vec3::new(0.0, 0.8, -4.0));
const PORCH: (Vec3, Vec3) = (Vec3::new(9.0, 3.0, 14.0), Vec3::new(0.0, 1.0, 0.0));
const OUTSIDE: (Vec3, Vec3) = (Vec3::new(0.0, 1.7, 12.0), Vec3::new(0.0, 0.8, 18.0));

#[test]
fn a_roof_keeps_the_rain_and_the_snow_out() {
    let mut s = Scene::new();
    let calm = weather();
    let rain = Sky {
        precipitation: 1.0,
        ..calm
    };
    let plain = Sky {
        living: false,
        ..calm
    };
    let snow = Sky {
        precipitation: 1.0,
        snowing: true,
        snow_cover: 1.0,
        ..plain
    };
    let mut gap = |name: &str, view, before, after| {
        let a = s.shot(&format!("{name}-avant"), view, before, &[]);
        let b = s.shot(name, view, after, &[]);
        let b = if name.starts_with("dedans") {
            as_bright_as(&b, &a)
        } else {
            b
        };
        let part = changed(&a, &b, (0.0, 1.0), (0.0, 1.0));
        println!("{name} : {part:.3}");
        part
    };
    assert!(gap("dedans-pluie", INSIDE, (calm, 0.0), (rain, 1.0)) < 0.002);
    assert!(gap("dedans-neige", INSIDE, (plain, 0.0), (snow, 0.0)) < 0.002);
    assert!(gap("dehors-pluie", OUTSIDE, (calm, 0.0), (rain, 1.0)) > 0.3);
    assert!(gap("dehors-neige", OUTSIDE, (plain, 0.0), (snow, 0.0)) > 0.4);
    gap("porche-pluie", PORCH, (calm, 0.0), (rain, 1.0));
    gap("porche-neige", PORCH, (plain, 0.0), (snow, 0.0));
}

/// Un camion à l'arrêt garde le sol sec sous lui ; en marche, la route reste mouillée.
#[test]
fn a_passing_truck_does_not_dry_the_road() {
    let mut s = Scene::new();
    let mut truck = s.parts[4];
    truck.transform = Mat4::from_translation(Vec3::new(0.0, 3.0, 20.0))
        * Mat4::from_scale(Vec3::new(3.0, 0.5, 8.0));
    s.parts.push(truck);
    let view = (Vec3::new(8.0, 1.7, 20.0), Vec3::new(0.0, 0.0, 20.0));
    let wet = (weather(), 1.0);
    let parked = s.shot("camion-gare", view, wet, &[]);
    let mover = Mover {
        instance: 5,
        key: 1,
    };
    let moving = s.shot("camion-roule", view, wet, &[mover]);
    let part = changed(&parked, &moving, (0.0, 1.0), (0.5, 1.0));
    println!("sous le camion : {part:.3}");
    assert!(part > 0.05, "{part}");
}
