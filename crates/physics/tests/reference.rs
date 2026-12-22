//! Phase 150 : le banc de référence, avec les réglages d'origine du moteur.

#![allow(clippy::unwrap_used)]

use se_physics::Physics3dConfig;
use se_physics::reference::{Measure, ReferenceMatter, SCENES, run};

fn check(measures: &[Measure]) {
    for m in measures {
        println!(
            "{} {:<12} {:<46} {:>12.5} attendu {:>12.5} {:<8} écart {:.4} {} (marge {})",
            if m.ok { "ok   " } else { "ÉCHEC" },
            m.scene,
            m.quantity,
            m.measured,
            m.expected,
            m.unit,
            m.error,
            m.error_unit,
            m.tolerance
        );
    }
    let wrong: Vec<&Measure> = measures.iter().filter(|m| !m.ok).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn le_moteur_suit_les_formules() {
    let measures = run(
        "all",
        &ReferenceMatter::default(),
        &Physics3dConfig::default(),
    )
    .unwrap();
    for scene in SCENES {
        assert!(measures.iter().any(|m| m.scene == scene), "{scene}");
    }
    check(&measures);
}

/// Du caoutchouc léger à l'acier : la densité ne change rien, frottement et rebond suivent.
#[test]
fn les_formules_tiennent_pour_toutes_les_matieres() {
    for (density, friction, restitution) in
        [(7850.0, 0.2, 0.6), (1100.0, 1.0, 0.9), (50.0, 0.35, 0.3)]
    {
        println!("densité {density}, frottement {friction}, rebond {restitution}");
        let matter = ReferenceMatter {
            density,
            friction,
            restitution,
        };
        check(&run("all", &matter, &Physics3dConfig::default()).unwrap());
    }
}

#[test]
fn une_scene_inconnue_liste_les_scenes() {
    let e = run(
        "tour",
        &ReferenceMatter::default(),
        &Physics3dConfig::default(),
    )
    .unwrap_err();
    assert!(e.contains("pendulum") && e.contains("tour"), "{e}");
}
