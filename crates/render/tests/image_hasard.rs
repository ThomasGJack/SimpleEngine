//! Scènes tirées au hasard : ce qui ne doit rien changer à l'image n'y change rien. Chaque scène est
//! dessinée telle quelle, sans la profondeur d'abord, sans l'élimination des objets cachés, puis une
//! seconde fois après les autres. Puis des objets bougent, partent, arrivent et changent d'aspect pendant
//! que l'image se suit : elle doit finir comme si la scène venait d'être ouverte.
//!
//! `SE_GRAINE=<n>` rejoue une scène, `SE_SUITES=<n>` en tire plus (à partir de
//! `SE_DEPART`), `SE_SHOT_DIR=<dossier>` garde les
//! images qui diffèrent.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    AlphaMode, Camera3d, DetailVertex, Frame3d, ImageData, MaterialOverride, MeshData, ModelData,
    ModelId, ModelInstance, OffscreenRenderer, PointLight, PostSettings, Quality, ShadingModel,
    Sky, SurfaceLayer, SurfaceLayerKind, SurfaceLayerMask, UvPlace,
};

const W: u32 = 160;
const H: u32 = 100;

/// Tirages qui se rejouent.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1_u64 << 24) as f32
    }

    fn within(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.next().is_multiple_of(n)
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.next() as usize % from.len()]
    }
}

/// Damier percé, 8 × 8 points.
fn pierced() -> ImageData {
    let pixels = (0..64).flat_map(|i| {
        let solid = (i % 8 / 2 + i / 16) % 2 == 0;
        [90, 200, 60, if solid { 255 } else { 40 }]
    });
    ImageData::from_rgba(8, 8, pixels.collect()).unwrap()
}

/// Les modèles : ce qui cache, ce qui se découpe, ce qui laisse voir.
fn models() -> Vec<ModelData> {
    let cube = ModelData::builtin("@cube").unwrap();
    let with = |change: &dyn Fn(&mut ModelData)| {
        let mut m = cube.clone();
        m.images = vec![pierced()];
        m.materials[0].base_color_texture = Some(0);
        for mesh in &mut m.meshes {
            let detail = DetailVertex::new(Vec3::X, 1.0, [1.0; 4], [0.3, 0.7]);
            mesh.detail = vec![detail; mesh.vertices.len()];
        }
        change(&mut m);
        m
    };
    let cut = |m: &mut ModelData| m.materials[0].maps.alpha = AlphaMode::Cut(0.5);
    let leaves = with(&cut);
    let moved = with(&|m| {
        cut(m);
        m.materials[0].maps.color_place = UvPlace::new(0, [0.3, 0.1], 0.4, [1.5, 0.5]);
    });
    let worn = with(&|m| {
        cut(m);
        for mesh in &mut m.meshes {
            for (k, d) in mesh.detail.iter_mut().enumerate() {
                let alpha = (k % 3) as f32 * 0.5;
                *d = DetailVertex::new(Vec3::X, 1.0, [1.0, 1.0, 1.0, alpha], [0.0; 2]);
            }
        }
    });
    // Tronc plein et feuilles dans un même modèle.
    let tree = with(&|m| {
        cut(m);
        let mut trunk: MeshData = cube.meshes[0].clone();
        for v in &mut trunk.vertices {
            v.position = [
                v.position[0] * 0.2,
                v.position[1] * 2.0,
                v.position[2] * 0.2,
            ];
        }
        trunk.material = 1;
        m.materials.push(cube.materials[0].clone());
        m.meshes.push(trunk);
    });
    let window = with(&|m| m.materials[0].maps.alpha = AlphaMode::Blend);
    let pane = with(&|m| m.materials[0].maps.transmission = 0.9);
    let plain = with(&|_| ());
    let sphere = ModelData::builtin("@sphere").unwrap();
    vec![cube, sphere, leaves, moved, worn, tree, window, pane, plain]
}

fn look(dice: &mut Dice) -> MaterialOverride {
    let mut m = MaterialOverride {
        base_color: [dice.unit(), dice.unit(), dice.unit(), 1.0],
        roughness: dice.unit(),
        // Sans la profondeur d'abord, un métal garde un centième de ce qui est derrière lui.
        metallic: 0.0,
        keep_model_color: dice.one_in(2),
        toon: dice.one_in(6),
        outline: dice.pick(&[0.0, 0.0, 0.0, 0.03]),
        ..MaterialOverride::default()
    };
    if dice.one_in(4) {
        m.shading = dice.pick(&[
            ShadingModel::Glass,
            ShadingModel::Subsurface,
            ShadingModel::Cloth,
        ]);
        m.opacity = 0.3;
    }
    if dice.one_in(5) {
        m.emissive = [2.0, 0.5, 0.1];
    }
    if dice.one_in(4) {
        m.layers[0] = Some(SurfaceLayer {
            kind: SurfaceLayerKind::Snow,
            color: [0.9; 3],
            amount: dice.unit(),
            mask: dice.pick(&[SurfaceLayerMask::Uniform, SurfaceLayerMask::Top]),
            scale: 1.0,
            softness: 0.3,
        });
    }
    m
}

struct Scene {
    objects: Vec<ModelInstance>,
    lamps: Vec<PointLight>,
    camera: Camera3d,
    post: PostSettings,
    sky: bool,
    rays: bool,
}

fn scene(seed: u64, models: &[ModelId], can_trace: bool) -> Scene {
    let mut dice = Dice(seed.wrapping_mul(7919));
    let mut objects = vec![ModelInstance::new(
        models[0],
        Mat4::from_translation(Vec3::NEG_Y * 0.1) * Mat4::from_scale(Vec3::new(30.0, 0.2, 30.0)),
    )];
    for _ in 0..3 + dice.next() % 20 {
        let at = Vec3::new(
            dice.within(-6.0, 6.0),
            dice.within(0.0, 3.0),
            dice.within(-8.0, 5.0),
        );
        let turn = Quat::from_rotation_y(dice.within(0.0, 6.0))
            * Quat::from_rotation_x(dice.pick(&[0.0, 0.0, 0.7]));
        let size = match dice.next() % 4 {
            0 => Vec3::new(4.0, 3.0, 0.1),
            1 => Vec3::splat(0.4),
            _ => Vec3::splat(dice.within(0.5, 2.0)),
        };
        let mut object = ModelInstance::new(
            dice.pick(models),
            Mat4::from_scale_rotation_translation(size, turn, at),
        );
        if dice.one_in(3) {
            let alpha = dice.pick(&[1.0, 1.0, 0.8, 0.4, 0.0]);
            object.tint = [dice.unit(), dice.unit(), dice.unit(), alpha];
        }
        if dice.one_in(3) {
            object.material = Some(look(&mut dice));
        }
        objects.push(object);
    }
    let lamps = (0..dice.next() % 4)
        .map(|_| PointLight {
            position: Vec3::new(dice.within(-4.0, 4.0), 2.5, dice.within(-4.0, 4.0)),
            shadows: dice.one_in(2),
            ..PointLight::default()
        })
        .collect();
    let eye = Vec3::new(
        dice.within(-5.0, 5.0),
        dice.within(0.5, 5.0),
        dice.within(5.0, 9.0),
    );
    let mut post = PostSettings::preset(dice.pick(&[Quality::Low, Quality::Medium, Quality::High]));
    post.budget.enabled = false;
    post.msaa = dice.pick(&[1, 4]);
    let rays = can_trace && dice.one_in(2);
    post.ray_tracing.enabled &= rays;
    Scene {
        objects,
        lamps,
        camera: Camera3d::look_at(eye, Vec3::Y),
        post,
        sky: dice.one_in(2),
        rays,
    }
}

fn draw(
    renderer: &mut OffscreenRenderer,
    s: &Scene,
    change: impl Fn(&mut PostSettings),
) -> ImageData {
    let mut post = s.post.clone();
    change(&mut post);
    let frame = Frame3d {
        post,
        point_lights: &s.lamps,
        sky: s.sky.then(Sky::default),
        ray_traced_shadows: s.rays,
        ..Frame3d::new(s.camera, &s.objects)
    };
    renderer.render_3d(&frame).unwrap()
}

/// Valeurs qui s'écartent de plus de 6 sur 255.
fn apart(a: &ImageData, b: &ImageData) -> usize {
    (a.rgba().iter().zip(b.rgba()))
        .filter(|(a, b)| a.abs_diff(**b) > 6)
        .count()
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn seeds(few: u64) -> std::ops::Range<u64> {
    if let Some(seed) = number("SE_GRAINE") {
        return seed..seed + 1;
    }
    let first = number("SE_DEPART").unwrap_or(0);
    first..first + number("SE_SUITES").unwrap_or(few)
}

/// Images qui n'auraient pas dû différer.
#[derive(Default)]
struct Wrong(Vec<String>);

impl Wrong {
    fn compare(&mut self, what: &str, seed: u64, a: &ImageData, b: &ImageData) {
        let gap = apart(a, b);
        if gap <= 30 {
            return;
        }
        let line = format!("graine {seed}, {what} : {gap} valeurs");
        eprintln!("{line}");
        self.0.push(line);
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            for (name, image) in [("a", a), ("b", b)] {
                let file = format!("{dir}/{seed}_{}_{name}.png", what.replace(' ', "_"));
                std::fs::write(file, image.to_png().unwrap()).unwrap();
            }
        }
    }
}

/// Un moteur de rendu et les modèles ; `None` sans carte graphique.
fn ready() -> Option<(OffscreenRenderer, Vec<ModelId>)> {
    let Ok(mut renderer) = OffscreenRenderer::new(W, H) else {
        eprintln!("pas de GPU : test ignoré");
        return None;
    };
    let ids = models()
        .iter()
        .map(|m| renderer.load_model(m).unwrap())
        .collect();
    Some((renderer, ids))
}

#[test]
fn what_must_not_change_the_image_does_not() {
    let Some((mut renderer, models)) = ready() else {
        return;
    };
    let can_trace = renderer.gpu().ray_tracing().ray_query;
    let mut wrong = Wrong::default();
    let mut before: Option<(u64, Scene, ImageData)> = None;
    for seed in seeds(4) {
        let s = scene(seed, &models, can_trace);
        let image = draw(&mut renderer, &s, |_| ());
        let plain = draw(&mut renderer, &s, |p| p.culling.depth_first = false);
        wrong.compare("sans profondeur d'abord", seed, &image, &plain);
        let all = draw(&mut renderer, &s, |p| p.culling.occlusion = false);
        wrong.compare("sans élimination des cachés", seed, &image, &all);
        if let Some((old, s, image)) = &before {
            let again = draw(&mut renderer, s, |_| ());
            wrong.compare("redessinée plus tard", *old, image, &again);
        }
        before = Some((seed, s, image));
    }
    assert!(wrong.0.is_empty(), "{:#?}", wrong.0);
}

/// Un geste de jeu sur la scène.
fn shake(s: &mut Scene, dice: &mut Dice, models: &[ModelId]) {
    let count = s.objects.len();
    let at = 1 + dice.next() as usize % (count - 1);
    match dice.next() % 7 {
        0 | 1 => {
            let step = Vec3::new(dice.within(-2.0, 2.0), 0.0, dice.within(-2.0, 2.0));
            s.objects[at].transform = Mat4::from_translation(step) * s.objects[at].transform;
        }
        2 if count > 3 => {
            s.objects.remove(at);
        }
        3 => {
            let place = Vec3::new(dice.within(-4.0, 4.0), 1.0, dice.within(-4.0, 4.0));
            let new = ModelInstance::new(dice.pick(models), Mat4::from_translation(place));
            s.objects.insert(at, new);
        }
        4 => s.objects[at].tint[3] = dice.pick(&[1.0, 0.5, 0.0]),
        5 => s.objects[at].material = dice.one_in(2).then(|| look(dice)),
        _ => s.objects[at].model = dice.pick(models),
    }
}

#[test]
fn a_scene_that_changed_looks_like_a_fresh_one() {
    let Some((mut renderer, models)) = ready() else {
        return;
    };
    let mut wrong = Wrong::default();
    for seed in seeds(4) {
        let mut s = scene(seed, &models, false);
        let mut dice = Dice(seed ^ 0xABCD);
        // Ce préréglage n'étale rien sur plusieurs images.
        s.post = PostSettings::preset(Quality::Low);
        s.post.exposure.auto = false;
        s.post.budget.enabled = false;
        let mut follow = |s: &Scene, continuous: bool| {
            let frame = Frame3d {
                post: s.post.clone(),
                point_lights: &s.lamps,
                // Les nuages se calculent en plusieurs images.
                sky: s.sky.then(|| Sky {
                    cloud_cover: 0.0,
                    ..Sky::default()
                }),
                continuous,
                ..Frame3d::new(s.camera, &s.objects)
            };
            renderer.render_3d(&frame).unwrap()
        };
        for _ in 0..8 {
            follow(&s, true);
            let was = s.objects.clone();
            shake(&mut s, &mut dice, &models);
            if number("SE_GRAINE").is_some() {
                for o in s.objects.iter().filter(|o| !was.contains(o)) {
                    eprintln!("change : {:?} {:?} {:?}", o.model, o.tint, o.material);
                }
            }
        }
        if number("SE_GRAINE").is_some() {
            for o in &s.objects {
                let p = s.camera.view_projection(W as f32 / H as f32) * o.transform.w_axis;
                let at = (p.x / p.w * 0.5 + 0.5, 0.5 - p.y / p.w * 0.5);
                eprintln!(
                    "{at:.2?} {:?} teinte {:?} {:?}",
                    o.model, o.tint, o.material
                );
            }
        }
        // Une image de plus : ce qui vient de changer est à l'écran.
        follow(&s, true);
        let followed = follow(&s, true);
        let fresh = follow(&s, false);
        wrong.compare("après des gestes", seed, &followed, &fresh);
    }
    assert!(wrong.0.is_empty(), "{:#?}", wrong.0);
}
