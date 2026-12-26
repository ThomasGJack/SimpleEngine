//! Phase 181 : la chair dessinée par la carte graphique est celle que calcule le processeur.
//!
//! `SE_SHOT_DIR=<dossier>` garde les images.

#![allow(clippy::unwrap_used)]

use glam::{Mat3, Mat4, Quat, Vec3};
use se_anim::Skeleton;
use se_anim::flesh::field::{network, refined};
use se_anim::flesh::{Build, FleshBody};
use se_ecs::Transform3d;
use se_ecs::world::World;
use se_physics::{
    Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, QueryFilter3d, physics3d_step,
};
use se_render::{
    AntiAliasing, Camera3d, FleshCells, Frame3d, ImageData, ModelData, ModelId, ModelInstance,
    Mover, OffscreenRenderer, PostSettings, Quality,
};

const SIZE: (u32, u32) = (640, 360);

/// Corps couché sur le dos, enfoncé de quelques centimètres dans un sol plat.
struct Lying {
    root: Mat4,
    pose: Vec<Mat4>,
    flesh: FleshBody,
}

/// `level` : finesse des nappes ; `learned` : complétées par le réseau (phase 213).
fn lying(skeleton: &Skeleton, level: usize, learned: bool) -> Lying {
    let mut world = World::new();
    world.insert_resource(Physics3dConfig::default());
    world.insert_resource(Physics3d::default());
    world.spawn((
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(5.0, 0.5, 5.0),
        }),
    ));
    physics3d_step(&mut world);
    let body = skeleton.body.clone().unwrap();
    let mut pose = Vec::new();
    se_anim::palette(
        skeleton,
        &se_anim::LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY),
        &mut pose,
    );
    let root = Mat4::from_rotation_translation(
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
        Vec3::new(0.0, 0.07, 0.0),
    );
    let mut flesh = FleshBody::new(skeleton, Build::default()).unwrap();
    for i in 0..flesh.len() {
        flesh.set_level(&body, i, level);
    }
    if learned {
        flesh.aid(&body, network());
    }
    let physics = world.resource::<Physics3d>();
    for _ in 0..90 {
        flesh.look_around(
            &body,
            physics.rapier(),
            &QueryFilter3d::solid_ground(),
            &root,
            &pose,
        );
        flesh.step(&body, &root, &pose, 1.0 / 60.0);
    }
    Lying { root, pose, flesh }
}

/// Le modèle figé, chaque sommet placé par les os et la chair sur le processeur.
fn baked(model: &ModelData, l: &Lying) -> ModelData {
    let mut out = model.clone();
    out.skeleton = Skeleton::default();
    for mesh in &mut out.meshes {
        let skin = std::mem::take(&mut mesh.skin);
        for (v, s) in mesh.vertices.iter_mut().zip(&skin) {
            let at = Vec3::from(v.position);
            let bones = || s.joints.iter().zip(s.weights);
            let place: Vec3 = bones()
                .map(|(j, w)| l.pose[*j as usize].transform_point3(at) * w)
                .sum();
            let n: Vec3 = bones()
                .map(|(j, w)| Mat3::from_mat4(l.pose[*j as usize]) * Vec3::from(v.normal) * w)
                .sum();
            v.position = (place + l.flesh.displace(at, s.joints, s.weights, &l.pose)).into();
            v.normal = n.normalize().into();
        }
    }
    out
}

fn shoot(
    r: &mut OffscreenRenderer,
    ground: ModelId,
    body: ModelInstance,
    (palette, flesh): (&[Mat4], &[Mat4]),
    eye: Vec3,
    name: &str,
) -> ImageData {
    let instances = [ModelInstance::new(ground, Mat4::IDENTITY), body];
    let camera = Camera3d::look_at(eye, Vec3::new(0.0, 0.1, 1.0));
    let mut frame = Frame3d::new(camera, &instances);
    frame.joint_palette = palette;
    frame.flesh = flesh;
    let image = r.render_3d(&frame).unwrap();
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        let path = std::path::Path::new(&dir).join(format!("chair-{name}.png"));
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
    image
}

/// Part des pixels qui diffèrent nettement.
fn differing(a: &ImageData, b: &ImageData) -> f64 {
    let far = |(p, q): (&[u8], &[u8])| (0..3).any(|k| p[k].abs_diff(q[k]) > 24);
    let count = a
        .rgba()
        .chunks(4)
        .zip(b.rgba().chunks(4))
        .filter(|p| far(*p));
    count.count() as f64 / f64::from(a.width() * a.height())
}

#[test]
fn drawn_flesh_matches_the_computed_one() {
    let mut r = match OffscreenRenderer::new(SIZE.0, SIZE.1) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/corps_reference.glb"
    );
    let model = ModelData::from_glb_file(path).unwrap();
    let l = lying(&model.skeleton, 2, false);
    assert!(l.flesh.shows());
    let skinned = r.load_model(&model).unwrap();
    let still = r.load_model(&baked(&model, &l)).unwrap();
    let ground = r
        .load_model(&ModelData::plane(10.0, [0.3, 0.32, 0.35, 1.0]))
        .unwrap();
    let mut cells = Vec::new();
    l.flesh.pack(&mut cells);
    let bones = ModelInstance {
        joints: Some([0, l.pose.len() as u32]),
        ..ModelInstance::new(skinned, l.root)
    };
    let fleshy = ModelInstance {
        flesh: Some(FleshCells::new(0, cells.len() as u32)),
        ..bones
    };
    let eye = Vec3::new(1.6, 0.35, 1.0);
    let mut shot = |body, name| shoot(&mut r, ground, body, (&l.pose, &cells), eye, name);
    let wanted = shot(ModelInstance::new(still, l.root), "calculee");
    let drawn = shot(fleshy, "dessinee");
    let bare = shot(bones, "sans");
    // Calculée une fois pour toutes les passes : la même image, et une peau de même clé est
    // reprise sans relire ses cellules.
    let keyed = |key| ModelInstance {
        flesh: fleshy.flesh.map(|f| FleshCells { key, ..f }),
        ..fleshy
    };
    let once = shot(keyed(7), "une-fois");
    let blank = vec![Mat4::ZERO; cells.len()];
    let again = shoot(&mut r, ground, keyed(7), (&l.pose, &blank), eye, "reprise");
    let gaps = |a: &ImageData, b: &ImageData| {
        let gaps = a.rgba().chunks(4).zip(b.rgba().chunks(4));
        let gap = |(p, q): (&[u8], &[u8])| (0..3).map(|k| p[k].abs_diff(q[k])).max().unwrap();
        gaps.map(gap).filter(|g| *g > 4).count()
    };
    // Quelques bords tombent de l'autre côté d'un pixel : la peau est rangée sur 16 octets.
    let edges = gaps(&once, &drawn) as f64 / drawn.rgba().chunks(4).len() as f64;
    println!("calculée une fois : {edges:.5} des pixels changent");
    assert!(edges < 5e-4, "{edges}");
    assert_eq!(again.rgba(), once.rgba());
    // Un corps qui glisse et dont la chair change à chaque image a le même flou de mouvement.
    let mut post = PostSettings::preset(Quality::Medium);
    post.anti_aliasing = AntiAliasing::None;
    post.motion_blur.intensity = 1.0;
    let mut slide = |keys: [u64; 3], object: u64, blur: bool| {
        post.motion_blur.enabled = blur;
        let mut last = None;
        for (n, key) in keys.into_iter().enumerate() {
            let mut body = keyed(key);
            body.transform = Mat4::from_translation(Vec3::X * n as f32 * 0.12) * l.root;
            let instances = [ModelInstance::new(ground, Mat4::IDENTITY), body];
            let movers = [Mover {
                instance: 1,
                key: object,
            }];
            let mut frame = Frame3d::new(Camera3d::look_at(eye, Vec3::Z), &instances);
            frame.joint_palette = &l.pose;
            frame.flesh = &cells;
            frame.movers = &movers;
            frame.post = post.clone();
            frame.continuous = true;
            last = Some(r.render_3d(&frame).unwrap());
        }
        last.unwrap()
    };
    let plain = slide([0; 3], 1, true);
    let shared = slide([11, 12, 13], 2, true);
    let same_key = slide([14; 3], 3, true);
    let sharp = slide([14; 3], 3, false);
    let moved = gaps(&plain, &sharp);
    println!(
        "flou de {moved} pixels : {} et {} changent",
        gaps(&plain, &shared),
        gaps(&plain, &same_key)
    );
    assert!(moved > 1000, "{moved}");
    assert!(gaps(&plain, &shared) < 200 && gaps(&plain, &same_key) < 200);
    let (same, other) = (differing(&drawn, &wanted), differing(&bare, &wanted));
    println!("pixels différents : {same:.4} avec la chair, {other:.4} sans");
    assert!(same < other * 0.4, "{same} contre {other}");
    assert!(other > 0.01, "{other}");
}

/// Phase 213 : la carte graphique complète une nappe légère comme le processeur, et l'image
/// ressemble plus à la chair exacte.
#[test]
fn learned_flesh_is_the_same_on_the_card_and_on_the_processor() {
    let mut r = match OffscreenRenderer::new(SIZE.0, SIZE.1) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/corps_reference.glb"
    );
    let model = ModelData::from_glb_file(path).unwrap();
    let light = lying(&model.skeleton, 0, true);
    let exact = lying(&model.skeleton, 3, false);
    let learned = network().unwrap();
    let (shape, known) = refined(
        &light.flesh,
        model.skeleton.body.as_ref().unwrap(),
        &learned,
    );
    println!("cellules connues : {:.1} %", known * 100.0);
    let skinned = r.load_model(&model).unwrap();
    let ground = r
        .load_model(&ModelData::plane(10.0, [0.3, 0.32, 0.35, 1.0]))
        .unwrap();
    let eye = Vec3::new(1.6, 0.35, 1.0);
    let mut key = 20;
    let mut shot = |flesh: &FleshBody, helped: bool, name| {
        let mut cells = Vec::new();
        let count = flesh.pack(&mut cells) as u32;
        assert!(!helped || count > 5, "{count} nappes complétées");
        key += 1;
        let body = ModelInstance {
            joints: Some([0, light.pose.len() as u32]),
            flesh: Some(FleshCells {
                refined: if helped { count } else { 0 },
                key,
                ..FleshCells::new(0, cells.len() as u32)
            }),
            ..ModelInstance::new(skinned, light.root)
        };
        shoot(&mut r, ground, body, (&light.pose, &cells), eye, name)
    };
    let wanted = shot(&shape, false, "apprise-processeur");
    let drawn = shot(&light.flesh, true, "apprise-carte");
    let coarse = shot(&light.flesh, false, "legere");
    let truth = shot(&exact.flesh, false, "exacte");
    let gap = differing(&drawn, &wanted);
    let (before, after) = (differing(&coarse, &truth), differing(&drawn, &truth));
    println!(
        "carte et processeur : {gap:.5} ; à l'exacte : {before:.5} sans réseau, {after:.5} avec"
    );
    assert!(
        gap < 2e-4 && gap < 0.1 * differing(&coarse, &wanted),
        "{gap}"
    );
    assert!(after < before, "{after} {before}");
}
