//! Relief creusé des matières : une surface plate qui a une carte de hauteur est comparée à la
//! même surface vraiment sculptée, en polygones.
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test -p se_render --test relief`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Mat4, Vec2, Vec3};
use se_render::{
    AntiAliasing, Camera3d, DirectionalLight, Frame3d, ImageData, ModelData, ModelId,
    ModelInstance, OffscreenRenderer, PostSettings, Quality, SurfaceImages, SurfacePlacement,
    Tonemap, Vertex3d,
};

/// Côté des images de matière.
const SIZE: u32 = 256;
/// Côté du sol, en mètres : une image par mètre.
const SIDE: f32 = 1.0;
/// Creux des joints, en mètres.
const DEPTH: f32 = 0.04;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = PathBuf::from(dir).join(format!("relief_{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
}

/// Hauteur des pavés (0 au fond des joints, 1 au ras du sol) : 4 par mètre, bords biseautés.
fn height(at: Vec2) -> f32 {
    let p = at * 4.0;
    let p = Vec2::new(
        p.x + if p.y.floor().rem_euclid(2.0) < 1.0 {
            0.0
        } else {
            0.5
        },
        p.y,
    );
    let edge = (Vec2::splat(0.5) - (p - p.floor() - Vec2::splat(0.5)).abs()).min_element();
    let t = ((edge - 0.05) / 0.09).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Normale du relief ; x et y de la surface.
fn slope(at: Vec2) -> Vec3 {
    let e = 1.0 / 512.0;
    let d = |v: Vec2| (height(at + v) - height(at - v)) * DEPTH / (2.0 * e);
    Vec3::new(-d(Vec2::X * e), -d(Vec2::Y * e), 1.0).normalize()
}

fn image(pixel: impl Fn(Vec2) -> [f32; 4]) -> ImageData {
    let mut rgba = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let at = (Vec2::new(x as f32, y as f32) + 0.5) / SIZE as f32;
            rgba.extend(pixel(at).map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    ImageData::from_rgba(SIZE, SIZE, rgba).unwrap()
}

fn paving(relief: f32) -> SurfaceImages {
    SurfaceImages {
        color: image(|at| {
            let h = height(at);
            [0.32 + 0.4 * h, 0.3 + 0.28 * h, 0.27 + 0.2 * h, 1.0]
        }),
        normal: Some(image(|at| {
            // Vert vers le haut de l'image.
            let n = slope(at);
            [n.x * 0.5 + 0.5, -n.y * 0.5 + 0.5, n.z * 0.5 + 0.5, 1.0]
        })),
        surface: Some(image(|at| [1.0, 0.85, 0.0, height(at)])),
        emission: None,
        emission_strength: 0.0,
        normal_strength: 1.0,
        transparent: false,
        relief,
    }
}

/// Sol de `cells` cases par côté ; `sculpted` : sommets descendus dans les joints.
fn ground(cells: u32, sculpted: bool, relief: f32) -> ModelData {
    let mut model = ModelData::cube(1.0, [1.0; 4]);
    model.meshes.truncate(1);
    let mesh = &mut model.meshes[0];
    mesh.vertices.clear();
    mesh.indices.clear();
    for z in 0..=cells {
        for x in 0..=cells {
            let uv = Vec2::new(x as f32, z as f32) / cells as f32 * SIDE;
            let n = slope(uv);
            let (y, normal) = if sculpted {
                ((height(uv) - 1.0) * DEPTH, Vec3::new(n.x, n.z, n.y))
            } else {
                (0.0, Vec3::Y)
            };
            mesh.vertices.push(Vertex3d {
                position: [uv.x - SIDE / 2.0, y, uv.y - SIDE / 2.0],
                normal: normal.to_array(),
                uv: uv.to_array(),
            });
            if x < cells && z < cells {
                let i = z * (cells + 1) + x;
                let below = i + cells + 1;
                mesh.indices
                    .extend([i, below, i + 1, i + 1, below, below + 1]);
            }
        }
    }
    let mut look = paving(relief);
    if sculpted {
        // La pente est déjà dans les polygones.
        look.normal = None;
    }
    model.dress(&look, SurfacePlacement::Model, "").unwrap();
    model
}

/// Soleil et ombres seuls : les effets lus dans la profondeur, plate sous le relief, ne
/// compareraient pas la même chose.
fn sober() -> PostSettings {
    let mut post = PostSettings::preset(Quality::High);
    post.tonemap = Tonemap::None;
    post.exposure.auto = false;
    post.exposure.compensation = 0.0;
    post.bloom.enabled = false;
    post.vignette.enabled = false;
    post.anti_aliasing = AntiAliasing::None;
    // Toujours tous les polygones.
    post.culling.lod_error_px = 0.0;
    post.ssao.enabled = false;
    post.contact_shadows.enabled = false;
    post.lueur.enabled = false;
    post.gi.enabled = false;
    post.ssr.enabled = false;
    post
}

struct View {
    /// Place du sol ; l'œil, la cible et le soleil la suivent.
    place: Mat4,
    eye: Vec3,
    target: Vec3,
    sun: Vec3,
}

/// Vue rasante, soleil bas de côté.
const GRAZING: View = View {
    place: Mat4::IDENTITY,
    eye: Vec3::new(0.1, 0.3, 0.85),
    target: Vec3::new(0.0, 0.0, 0.15),
    sun: Vec3::new(-0.75, -0.55, -0.2),
};

fn shot(
    renderer: &mut OffscreenRenderer,
    id: ModelId,
    view: &View,
    tune: impl Fn(&mut PostSettings),
) -> ImageData {
    let instances = [ModelInstance::new(id, view.place)];
    let at = |p: Vec3| view.place.transform_point3(p);
    let along = |v: Vec3| view.place.transform_vector3(v).normalize();
    let mut camera = Camera3d::look_at(at(view.eye), at(view.target));
    camera.up = along(Vec3::Y);
    camera.fov_y = 45.0_f32.to_radians();
    let mut post = sober();
    tune(&mut post);
    let frame = Frame3d {
        light: DirectionalLight {
            direction: along(view.sun),
            intensity: 2.0,
            color: Vec3::ONE,
            ambient: Vec3::splat(0.35),
            ..DirectionalLight::default()
        },
        clear_color: [0.35, 0.45, 0.6, 1.0],
        post,
        ..Frame3d::new(camera, &instances)
    };
    renderer.render_3d(&frame).unwrap()
}

/// Écart moyen par canal, de 0 à 255, au milieu de l'image : le contour de l'objet reste plat.
fn gap(a: &ImageData, b: &ImageData) -> f32 {
    let (w, h) = (a.width(), a.height());
    let mut sum = (0_u32, 0_u32);
    for y in h * 2 / 5..h * 4 / 5 {
        for x in w / 4..w * 3 / 4 {
            let (p, q) = (a.pixel(x, y).unwrap(), b.pixel(x, y).unwrap());
            sum.0 += (0..3).map(|c| u32::from(p[c].abs_diff(q[c]))).sum::<u32>();
            sum.1 += 3;
        }
    }
    sum.0 as f32 / sum.1 as f32
}

#[test]
fn hollows_match_the_same_ground_in_polygons() {
    let mut renderer = OffscreenRenderer::new(480, 270).unwrap();
    let mut load = |model: ModelData| renderer.load_model(&model).unwrap();
    let real = load(ground(320, true, 0.0));
    let flat = load(ground(1, false, 0.0));
    let hollow = load(ground(1, false, DEPTH));
    let above = View {
        eye: Vec3::new(0.05, 0.7, 0.55),
        ..GRAZING
    };
    let mut results = Vec::new();
    // Un mur, tourné et deux fois plus grand : le relief grandit avec lui.
    let wall = View {
        place: Mat4::from_translation(Vec3::new(3.0, 5.0, -2.0))
            * Mat4::from_rotation_y(0.7)
            * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(Vec3::splat(2.0)),
        ..GRAZING
    };
    for (name, view) in [("rasant", GRAZING), ("dessus", above), ("mur", wall)] {
        let mut shoot = |id| shot(&mut renderer, id, &view, |_| {});
        let (real, flat, hollow) = (shoot(real), shoot(flat), shoot(hollow));
        save(&format!("{name}_polygones"), &real);
        save(&format!("{name}_plat"), &flat);
        save(&format!("{name}_creuse"), &hollow);
        let (before, after) = (gap(&flat, &real), gap(&hollow, &real));
        eprintln!("{name} : écart {before:.2} sans relief, {after:.2} avec");
        results.push((name, before, after));
    }
    for (name, before, after) in results {
        assert!(
            after < before * 0.4,
            "{name} : écart {after:.2} avec relief, {before:.2} sans"
        );
    }
}

#[test]
fn switched_off_or_far_the_image_is_the_flat_one() {
    let mut renderer = OffscreenRenderer::new(240, 136).unwrap();
    let mut load = |model: ModelData| renderer.load_model(&model).unwrap();
    let flat = load(ground(1, false, 0.0));
    let hollow = load(ground(1, false, DEPTH));
    let off = |post: &mut PostSettings| post.relief.enabled = false;
    let before = shot(&mut renderer, flat, &GRAZING, |_| {});
    let near = shot(&mut renderer, hollow, &GRAZING, |_| {});
    assert!(gap(&before, &near) > 1.0, "relief invisible de près");
    let without = shot(&mut renderer, hollow, &GRAZING, off);
    assert!(before.rgba() == without.rgba(), "relief coupé mais visible");
    let far = View {
        eye: GRAZING.eye * 100.0,
        ..GRAZING
    };
    let before = shot(&mut renderer, flat, &far, |_| {});
    let hollow = shot(&mut renderer, hollow, &far, |_| {});
    assert!(before.rgba() == hollow.rgba(), "relief calculé au loin");
}
