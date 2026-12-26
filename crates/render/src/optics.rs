//! Essais d'optique (phase 210) : flou d'un point, flou d'un objet qui bouge et flou d'une scène,
//! mesurés sur l'image du moteur et comparés aux lentilles minces, au temps de pose et à l'image
//! calculée rayon par rayon. Servent aux tests et au tableau de fidélité.

use glam::{Mat4, Vec3};

use crate::{
    AntiAliasing, Camera3d, Frame3d, GpuContext, ImageData, LightScale, MaterialOverride,
    ModelData, ModelId, ModelInstance, Mover, OffscreenRenderer, PathTraceSettings, PhysicalCamera,
    PostSettings, Quality, RenderError, Tonemap, blur_diameter, exact_aperture,
};

/// Taille des images d'essai.
pub const SIZE: (u32, u32) = (640, 360);
/// Distances (m) du point flou ; le net est à 3 m.
pub const POINTS: [f32; 3] = [1.7, 6.0, 25.0];
/// Vitesses (m/s) et temps de pose (s) de l'objet qui bouge.
pub const MOVES: [(f32, f32); 3] = [(6.0, 1.0 / 60.0), (12.0, 1.0 / 60.0), (12.0, 1.0 / 125.0)];
/// Largeur du capteur (mm).
const SENSOR: f32 = 36.0;

/// Image brute de `camera` : ni courbe, ni lissage, vraie échelle de lumière.
#[must_use]
pub fn raw(camera: PhysicalCamera) -> PostSettings {
    let mut post = PostSettings::off();
    post.anti_aliasing = AntiAliasing::None;
    post.tonemap = Tonemap::None;
    post.light_scale = LightScale::Real;
    post.quality = Quality::Ultra;
    post.camera = Some(camera);
    post
}

/// Vue depuis l'origine vers −Z, avec le champ d'un capteur 24 × 36 et de `focal` mm.
#[must_use]
pub fn view(focal: f32) -> Camera3d {
    let height = SENSOR * SIZE.1 as f32 / SIZE.0 as f32;
    Camera3d {
        fov_y: 2.0 * (height / 2.0 / focal).atan(),
        near: 0.05,
        ..Camera3d::look_at(Vec3::ZERO, Vec3::NEG_Z)
    }
}

/// Image de `scene` sur fond noir, sans autre lumière que celle des objets.
#[must_use]
pub fn frame<'a>(camera: Camera3d, scene: &'a [ModelInstance], post: &PostSettings) -> Frame3d<'a> {
    let mut frame = Frame3d {
        post: post.clone(),
        clear_color: [0.0, 0.0, 0.0, 1.0],
        ..Frame3d::new(camera, scene)
    };
    frame.light.intensity = 0.0;
    frame.light.ambient = Vec3::ZERO;
    frame
}

/// Appareil en mode manuel, net à 5 m.
#[must_use]
pub fn manual(aperture: f32, shutter: f32, iso: f32) -> PhysicalCamera {
    PhysicalCamera {
        aperture: Some(aperture),
        shutter: Some(shutter),
        iso: Some(iso),
        focus: Some(5.0),
        ..PhysicalCamera::default()
    }
}

/// Valeur (0 à 1, linéaire) d'un pixel gris.
#[must_use]
pub fn linear(image: &ImageData, x: u32, y: u32) -> f32 {
    let i = ((y * image.width() + x) * 4) as usize;
    let v = f32::from(image.rgba().get(i).copied().unwrap_or_default()) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Objet qui brille de `light` unités, sans autre lumière.
fn glowing(model: ModelId, at: Vec3, size: Vec3, light: f32) -> ModelInstance {
    ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [light; 3],
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(model, Mat4::from_translation(at) * Mat4::from_scale(size))
    }
}

fn cube(r: &mut OffscreenRenderer) -> Result<ModelId, RenderError> {
    let model = ModelData::builtin("@cube").ok_or_else(|| RenderError::Model {
        origin: "@cube".to_owned(),
        message: "modèle fourni introuvable".to_owned(),
    })?;
    r.load_model(&model)
}

/// Étalement horizontal (pixels carrés) de la lumière d'un point. Un disque uniforme de rayon R a
/// une variance de R² / 4 par axe.
fn spread(image: &ImageData) -> f32 {
    let (mut sum, mut x1, mut x2) = (0.0f64, 0.0f64, 0.0f64);
    for y in 0..image.height() {
        for x in 0..image.width() {
            let l = f64::from(linear(image, x, y));
            sum += l;
            x1 += l * f64::from(x);
            x2 += l * f64::from(x) * f64::from(x);
        }
    }
    if sum <= 0.0 {
        return 0.0;
    }
    let mean = x1 / sum;
    (x2 / sum - mean * mean) as f32
}

/// Une mesure et ce que dit la loi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trial {
    /// Mesuré sur l'image (pixels).
    pub measured: f32,
    /// Prévu par la loi (pixels).
    pub law: f32,
}

impl Trial {
    /// Écart relatif : 0,03 pour 3 %.
    #[must_use]
    pub fn gap(&self) -> f32 {
        (self.measured / self.law - 1.0).abs()
    }
}

/// Diamètre du flou d'un point à chaque distance de [`POINTS`] : 85 mm, f/1,8, net à 3 m.
///
/// # Errors
/// Rendu impossible.
pub fn point_blur(gpu: &GpuContext) -> Result<[Trial; 3], RenderError> {
    let width = 1280.0;
    let mut r = OffscreenRenderer::with_gpu(gpu.clone(), 1280, 720)?;
    let cube = cube(&mut r)?;
    let (focal, stop, focus) = (85.0, 1.8, 3.0);
    let camera = PhysicalCamera {
        focus: Some(focus),
        depth_blur: true,
        blades: 0,
        ..manual(stop, 0.01, 100.0)
    };
    // Le point lui-même a une taille : son étalement, sans flou, est retiré.
    let sharp = PhysicalCamera {
        depth_blur: false,
        iso: Some(25.0),
        ..camera
    };
    let mut trial = |distance: f32| -> Result<Trial, RenderError> {
        // Un petit carré lumineux de 2 pixels, réglé pour ne pas saturer une fois étalé.
        let side = 2.0 * distance * SENSOR / focal / width;
        let law = blur_diameter(focal, exact_aperture(stop), focus, distance) / SENSOR * width;
        let at = Vec3::new(0.0, 0.0, -distance - side * 0.5);
        let scene = [glowing(cube, at, Vec3::splat(side), 0.2 * law * law)];
        let mut spread_of = |c| -> Result<f32, RenderError> {
            Ok(spread(&r.render_3d(&frame(
                view(focal),
                &scene,
                &raw(c),
            ))?))
        };
        let measured = 4.0 * (spread_of(camera)? - spread_of(sharp)?).max(0.0).sqrt();
        Ok(Trial { measured, law })
    };
    let [a, b, c] = POINTS;
    Ok([trial(a)?, trial(b)?, trial(c)?])
}

/// Longueur du flou d'un carré de 60 cm à 5 m, pour chaque essai de [`MOVES`], au 50 mm.
///
/// # Errors
/// Rendu impossible.
pub fn motion_blur(gpu: &GpuContext) -> Result<[Trial; 3], RenderError> {
    let mut r = OffscreenRenderer::with_gpu(gpu.clone(), SIZE.0, SIZE.1)?;
    let cube = cube(&mut r)?;
    let pixels_per_meter = 50.0 / 5.0 / SENSOR * SIZE.0 as f32;
    let dt = 1.0 / 60.0;
    let mut trial = |(speed, pose): (f32, f32)| -> Result<Trial, RenderError> {
        let post = raw(PhysicalCamera {
            motion_blur: true,
            ..manual(4.0, pose, 100.0 / 60.0 / pose)
        });
        let movers = [Mover {
            instance: 0,
            key: 1,
        }];
        let mut shot = |step: i32| {
            let at = Vec3::new((step - 2) as f32 * speed * dt, 0.0, -5.3);
            let scene = [glowing(cube, at, Vec3::splat(0.6), 1.5)];
            r.render_3d(&Frame3d {
                continuous: step > 0,
                dt,
                movers: &movers,
                ..frame(view(50.0), &scene, &post)
            })
        };
        shot(0)?;
        shot(1)?;
        let image = shot(2)?;
        // Longueur de chaque rampe : de 10 % à 90 % de la lumière, soit 80 % du flou.
        let middle = SIZE.1 / 2;
        let mut row: Vec<f32> = (0..SIZE.0)
            .map(|x| (middle - 4..middle + 4).map(|y| linear(&image, x, y)).sum())
            .collect();
        let left = ramp(&row);
        row.reverse();
        Ok(Trial {
            measured: 0.5 * (left + ramp(&row)),
            law: speed * pose * pixels_per_meter,
        })
    };
    let [a, b, c] = MOVES;
    Ok([trial(a)?, trial(b)?, trial(c)?])
}

/// Longueur de la montée de `row`.
fn ramp(row: &[f32]) -> f32 {
    let top = row.iter().copied().fold(0.0, f32::max);
    let cross = |level: f32| {
        let level = level * top;
        row.windows(2).position(|w| w[1] >= level).map_or(0.0, |i| {
            (i + 1) as f32 - (row[i + 1] - level) / (row[i + 1] - row[i]).max(1e-6)
        })
    };
    (cross(0.9) - cross(0.1)) / 0.8
}

/// Un sujet net sur fond rayé, une barrière floue au premier plan et de petites lumières au loin.
#[must_use]
pub fn still_life(cube: ModelId) -> Vec<ModelInstance> {
    let mut scene = Vec::new();
    let mut add = |at: [f32; 3], size: [f32; 3], light: f32| {
        scene.push(glowing(cube, at.into(), size.into(), light));
    };
    for i in 0..8 {
        let light = if i % 2 == 0 { 0.12 } else { 0.4 };
        add([i as f32 * 0.6 - 2.1, 0.0, -9.0], [0.6, 5.0, 0.1], light);
        let y = if i % 2 == 0 { 0.4 } else { -0.3 };
        add([i as f32 * 0.42 - 1.5, y, -7.5], [0.05, 0.05, 0.05], 12.0);
    }
    add([0.1, 0.0, -3.1], [0.35, 0.5, 0.2], 0.9);
    add([0.1, 0.05, -2.99], [0.2, 0.04, 0.02], 0.2);
    add([-0.2, -0.1, -1.75], [0.06, 0.8, 0.03], 0.6);
    add([0.3, -0.12, -1.75], [0.4, 0.03, 0.03], 0.3);
    scene
}

/// Flou d'une nature morte à 85 mm et f/1,4, en temps réel et calculé rayon par rayon.
#[derive(Debug, Clone)]
pub struct TracedBlur {
    /// Image calculée rayon par rayon, à travers le même objectif.
    pub traced: ImageData,
    /// Image du jeu.
    pub real_time: ImageData,
    /// Écart moyen, en part de la lumière de l'image.
    pub gap: f32,
}

/// Compare le flou temps réel à l'image de référence.
///
/// # Errors
/// Rendu impossible, ou carte graphique sans ray tracing.
pub fn blur_against_traced(gpu: &GpuContext) -> Result<TracedBlur, RenderError> {
    let mut r = OffscreenRenderer::with_gpu(gpu.clone(), SIZE.0, SIZE.1)?;
    let cube = cube(&mut r)?;
    let scene = still_life(cube);
    let post = raw(PhysicalCamera {
        focus: Some(3.0),
        depth_blur: true,
        ..manual(1.4, 0.001, 100.0)
    });
    let f = frame(view(85.0), &scene, &post);
    let settings = PathTraceSettings {
        samples: 256,
        ..PathTraceSettings::default()
    };
    let traced = r.render_reference(&f, settings)?.image;
    let real_time = r.render_3d(&f)?;
    let (mut off, mut all) = (0.0, 0.0);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let truth = linear(&traced, x, y);
            off += (truth - linear(&real_time, x, y)).abs();
            all += truth;
        }
    }
    Ok(TracedBlur {
        traced,
        real_time,
        gap: off / all.max(1e-6),
    })
}
