//! Plantes et animaux intégrés (phase 162) : ils existent, leur taille est la vraie, et le
//! rendu massif fait tomber leurs feuilles. `SE_SHOT_DIR=dossier` enregistre les planches.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, FieldLook, FieldSettings, Frame3d, ImageData, ModelData, ModelInstance,
    OffscreenRenderer, PostSettings, Quality, ScatterInstance, SwarmBody, SwarmKind, WILDLIFE,
};

fn renderer(w: u32, h: u32) -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(w, h) {
        Ok(r) => Some(r),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/{name}.png"), image.to_png().unwrap()).unwrap();
    }
}

#[test]
fn sizes_are_real() {
    for (name, low, high) in [
        ("@ble", 0.7, 1.0),
        ("@mais", 2.0, 2.5),
        ("@tournesol", 1.5, 1.95),
        ("@cerf", 1.8, 2.8),
        ("@vache", 1.5, 2.2),
        ("@lapin", 0.25, 0.5),
        ("@oie", 0.6, 0.8),
        ("@pommier", 2.5, 5.0),
        ("@bouleau", 6.0, 10.0),
        ("@palmier", 6.0, 8.5),
    ] {
        let (lo, hi) = ModelData::builtin(name).unwrap().bounds().unwrap();
        eprintln!("{name} : {lo} → {hi}");
        assert!(lo.y > -0.25, "{name} s'enfonce : {lo}");
        assert!((low..=high).contains(&hi.y), "{name} : {} m", hi.y);
    }
}

#[test]
fn every_model_is_seen() {
    let Some(mut r) = renderer(1600, 900) else {
        return;
    };
    let mut items = Vec::new();
    for (i, (name, ..)) in WILDLIFE.iter().enumerate() {
        let model = ModelData::builtin(name).unwrap();
        let (lo, hi) = model.bounds().unwrap();
        let size = (hi - lo).max_element();
        let id = r.load_model(&model).unwrap();
        let (x, z) = ((i % 6) as f32 * 1.5 - 3.75, (i / 6) as f32 * 1.6);
        let transform = Mat4::from_translation(Vec3::new(x, 0.0, z))
            * Mat4::from_rotation_y(2.4)
            * Mat4::from_scale(Vec3::splat(1.2 / size));
        items.push(ModelInstance::new(id, transform));
    }
    let camera = Camera3d::look_at(Vec3::new(0.0, 3.6, 7.6), Vec3::new(0.0, 0.5, 1.8));
    let image = r.render_3d(&Frame3d::new(camera, &items)).unwrap();
    save("modeles", &image);
}

/// Un pommier au fil de l'année : hiver nu, printemps en fleurs, été chargé, automne roux.
#[test]
fn a_field_changes_look_without_new_instances() {
    let Some(mut r) = renderer(1600, 500) else {
        return;
    };
    let place = |i: usize| ScatterInstance {
        position: Vec3::new(i as f32 * 4.6 - 9.2, 0.0, 0.0),
        look: i as u32,
        rank: 0.5,
        ..ScatterInstance::default()
    };
    let near = FieldSettings {
        looks: 5,
        lod1_distance: Some(100.0),
        ..FieldSettings::default()
    };
    let model = ModelData::builtin("@pommier").unwrap();
    let id = r
        .add_field(&model, (0..5).map(place).collect(), near)
        .unwrap();
    let base = FieldLook {
        living: 1.0,
        turned: [0.62, 0.32, 0.04],
        ..FieldLook::default()
    };
    let looks = vec![
        FieldLook {
            leaves: 0.0,
            ..base
        },
        FieldLook {
            leaves: 0.4,
            bloom: 1.0,
            fresh: 0.6,
            ..base
        },
        FieldLook { fruit: 1.0, ..base },
        FieldLook { turn: 0.8, ..base },
        FieldLook {
            present: 0.2,
            ..base
        },
    ];
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.6, 14.0), Vec3::new(0.0, 2.0, 0.0));
    r.renderer_3d()
        .unwrap()
        .massive_mut()
        .set_looks(id, looks.clone());
    let image = r.render_3d(&Frame3d::new(camera, &[])).unwrap();
    save("pommier", &image);
    // Le même champ en imposteurs.
    r.renderer_3d().unwrap().massive_mut().remove_field(id);
    let far = FieldSettings {
        lod1_distance: Some(1.0),
        impostor_distance: Some(1.0),
        thin_distance: Some(0.0),
        ..near
    };
    let id = r
        .add_field(&model, (0..5).map(place).collect(), far)
        .unwrap();
    r.renderer_3d().unwrap().massive_mut().set_looks(id, looks);
    let distant = r.render_3d(&Frame3d::new(camera, &[])).unwrap();
    save("pommier_loin", &distant);
    // Pixels d'arbre dans la colonne de chaque pommier, par rapport à la dernière (vide).
    for image in [&image, &distant] {
        // Tout sauf le bleu gris du fond.
        let sky = |x: usize, y: usize| {
            let p = &image.rgba()[(y * 1600 + x) * 4..][..3];
            p[2] < p[1].saturating_add(4)
        };
        let count = |i: usize| {
            let mid = 800 + (i as i32 - 2) * 176;
            (mid - 85..mid + 85)
                .flat_map(|x| (60..380).map(move |y| (x as usize, y)))
                .filter(|&(x, y)| sky(x, y))
                .count()
        };
        let seen: Vec<usize> = (0..4).map(count).collect();
        eprintln!("{seen:?}");
        assert!(seen[0] > 200, "le bois reste en hiver : {seen:?}");
        assert!(seen[2] > seen[0] * 2, "l'été est touffu : {seen:?}");
    }
}

/// Une nuée est dessinée à part, en un seul lot : chaque oiseau y a la place, le cap, la pose et
/// la couleur du modèle ordinaire.
#[test]
fn a_swarm_bird_looks_like_its_model() {
    let Some(mut r) = renderer(480, 360) else {
        return;
    };
    let camera = Camera3d::look_at(Vec3::new(0.0, 0.0, 0.9), Vec3::ZERO);
    let kind = SwarmKind::named("@etourneau").unwrap();
    let id = r
        .load_model(&ModelData::builtin("@etourneau2").unwrap())
        .unwrap();
    // Ni reflets ni lumière indirecte tracés : la nuée n'est pas un objet pour eux.
    let mut post = PostSettings::preset(Quality::Low);
    post.anti_aliasing = AntiAliasing::None;
    for ahead in [Vec3::NEG_Z, Vec3::new(1.0, 0.4, 0.3), Vec3::Y] {
        let at = Vec3::new(0.05, 0.02, 0.0);
        let back = -ahead.normalize();
        let right = Vec3::Y.cross(back).normalize_or(Vec3::X);
        let turn = glam::Mat3::from_cols(right, back.cross(right), back);
        let model = [ModelInstance::new(
            id,
            Mat4::from_mat3_translation(turn, at),
        )];
        let mut frame = Frame3d::new(camera, &model);
        frame.post = post.clone();
        let expected = r.render_3d(&frame).unwrap();
        // La troisième pose de huit.
        let swarm = [SwarmBody::new(kind, at, ahead, 2.0 / 8.0)];
        let mut frame = Frame3d::new(camera, &[]);
        frame.post = post.clone();
        let empty = r.render_3d(&frame).unwrap();
        frame.swarms = &swarm;
        let image = r.render_3d(&frame).unwrap();
        let far = |a: &[u8], b: &[u8]| (0..3).any(|i| a[i].abs_diff(b[i]) > 6);
        let apart = |a: &ImageData, b: &ImageData| {
            let (a, b) = (a.rgba().as_chunks::<4>().0, b.rgba().as_chunks::<4>().0);
            a.iter().zip(b).filter(|(a, b)| far(*a, *b)).count()
        };
        save("nuee", &image);
        save("nuee_modele", &expected);
        let (bird, gap) = (apart(&empty, &expected), apart(&image, &expected));
        assert!(bird > 500, "l'oiseau se voit : {bird} pixels");
        assert!(gap * 50 < bird, "cap {ahead} : {gap} pixels sur {bird}");
    }
}
