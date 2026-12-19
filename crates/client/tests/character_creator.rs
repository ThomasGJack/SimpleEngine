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
