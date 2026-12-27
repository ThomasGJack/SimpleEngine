//! Phase 32 : créateur de personnage en jeu piloté sans fenêtre (mêmes actions que le
//! clavier / la manette). `SE_SHOT_DIR=d` écrit `phase32_createur.png`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::creator::{CharacterCreator, CreatorAction};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

#[test]
fn creator_changes_parts_undoes_speaks_and_renders() {
    let mut creator = CharacterCreator::new(&assets(), 5).unwrap();
    let start = creator.character().unwrap();
    assert!(creator.focused_label().unwrap().starts_with("Corps"));
    // Cheveux : flèche droite = pièce suivante, passe par l'historique des commandes.
    assert!(creator.focus("Cheveux"));
    creator.apply(CreatorAction::Right);
    let changed = creator.character().unwrap();
    assert_ne!(changed.parts.get("cheveux"), start.parts.get("cheveux"));
    assert!(creator.focused_label().unwrap().starts_with("Cheveux"));
    creator.apply(CreatorAction::Undo);
    assert_eq!(creator.character().unwrap(), start);
    // Navigation au clavier jusqu'à « Couleur haut », puis valeur suivante.
    creator.focus("Corps");
    for _ in 0..11 {
        creator.apply(CreatorAction::Down);
    }
    assert!(
        creator.focused_label().unwrap().starts_with("Couleur haut"),
        "{:?}",
        creator.focused_label()
    );
    creator.apply(CreatorAction::Right);
    assert_ne!(
        creator.character().unwrap().colors.get("haut"),
        start.colors.get("haut")
    );
    // Erreur lisible au lieu d'un plantage : proportion au-delà des bornes.
    assert!(creator.focus("Proportion taille"));
    for _ in 0..12 {
        creator.apply(CreatorAction::Right);
    }
    assert!(creator.character().unwrap().proportions.taille <= se_character::PROPORTION_RANGE.1);
    // Parler : un LipSync est posé, la bouche bouge quand le temps avance.
    assert!(creator.focus("Parler"));
    creator.apply(CreatorAction::Accept);
    assert!(creator.status().contains("Bonjour"), "{}", creator.status());
    creator.update(0.35);
    let id = creator.entity();
    let entity = se_command::entity_by_id(&mut creator.engine.world, id).unwrap();
    let lip = creator
        .engine
        .world
        .get::<se_character::LipSync>(entity)
        .unwrap()
        .clone();
    assert!(lip.time > 0.3);
    assert!(lip.current_weights().iter().any(|(_, w)| *w > 0.05));
    // Aléatoire.
    assert!(creator.focus("Aléatoire"));
    creator.apply(CreatorAction::Accept);
    assert_ne!(creator.character().unwrap(), start);
    // Rendu hors écran (GPU).
    let mut renderer = match se_render::OffscreenRenderer::new(1280, 720) {
        Ok(r) => r,
        Err(e) => {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis : {e}"
            );
            return;
        }
    };
    creator.focus("Haut");
    let mut ui = se_ui::UiRenderer::new(assets());
    let image = creator.render(&mut renderer, &mut ui, (1280, 720)).unwrap();
    // Le panneau (gauche) et le personnage (droite) sont dessinés.
    let bg = image.pixel(1270, 10).unwrap();
    let busy = |x0: u32, x1: u32| {
        (x0..x1)
            .step_by(4)
            .flat_map(|x| (60..700).step_by(4).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                image
                    .pixel(x, y)
                    .unwrap()
                    .iter()
                    .zip(bg)
                    .any(|(a, b)| a.abs_diff(b) > 20)
            })
            .count()
    };
    assert!(busy(20, 370) > 2000, "panneau absent");
    assert!(busy(700, 1000) > 1000, "personnage absent");
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join("phase32_createur.png"),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn blend_shapes_are_read_and_applied_on_gpu() {
    let catalog = se_character::Catalog::load(&assets()).unwrap();
    // Noms des blend shapes lus dans le .glb = ceux du catalogue, plus les muscles du visage, que
    // l'émotion commande et que personne ne choisit.
    for part in &catalog.parts {
        let model = se_render::ModelData::from_glb_file(assets().join(part.model_path())).unwrap();
        let muscle = |name: &String| !se_character::face::Muscle::named(name).is_empty();
        let traits: Vec<String> = (model.morph_names().iter())
            .filter(|n| part.morphs.contains(n) || !muscle(n))
            .cloned()
            .collect();
        assert_eq!(traits, part.morphs, "{}", part.id);
    }
    let mut renderer = client::character_view::CharacterRenderer::new(assets());
    let base = se_character::Character::random(&catalog, 21)
        .patched(
            &serde_json::json!({"parts": {"chapeau": null, "cheveux": null}}),
            &catalog,
        )
        .unwrap();
    let render = |r: &mut client::character_view::CharacterRenderer,
                  lip: Option<se_character::LipSync>| {
        let y = 1.64 * base.proportions.taille;
        let camera = se_render::Camera3d {
            fov_y: 30f32.to_radians(),
            ..se_render::Camera3d::look_at(
                glam::Vec3::new(0.2, y + 0.03, 0.8),
                glam::Vec3::new(0.0, y, 0.0),
            )
        };
        r.render(
            (240, 240),
            &[(base.clone(), glam::Mat4::IDENTITY, lip)],
            None,
            None,
            Some(camera),
        )
    };
    let closed = match render(&mut renderer, None) {
        Ok(img) => img,
        Err(e) => {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis : {e}"
            );
            return;
        }
    };
    // Bouche grande ouverte (visème « a » au milieu de la phrase).
    let mut lip = se_character::LipSync::from_text("aaaa", 1.0);
    lip.time = lip.duration() * 0.5;
    assert!(lip.current_weights()[0].1 > 0.5);
    let open = render(&mut renderer, Some(lip)).unwrap();
    let diff = closed
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(open.rgba().as_chunks::<4>().0.iter())
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 10))
        .count();
    assert!(
        diff > 20,
        "la bouche ne bouge pas ({diff} pixels différents)"
    );
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (closed.width(), closed.height());
        let mut both = vec![0u8; (w * h * 8) as usize];
        for y in 0..h {
            for (k, img) in [&closed, &open].iter().enumerate() {
                let src = (y * w * 4) as usize;
                let dst = ((y * w * 2 + k as u32 * w) * 4) as usize;
                both[dst..dst + (w * 4) as usize]
                    .copy_from_slice(&img.rgba()[src..src + (w * 4) as usize]);
            }
        }
        let image = se_render::ImageData::from_rgba(w * 2, h, both).unwrap();
        std::fs::write(
            PathBuf::from(dir).join("phase32_lipsync.png"),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}
