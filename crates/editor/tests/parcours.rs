//! Phase 146 : parcours complets de l'éditeur, rejoués avec une vraie souris et un vrai clavier
//! simulés (`crates/editor/parcours/*.sejourney`). Un test par parcours : ils tournent en parallèle.
//!
//! Mettre au point un parcours : `SE_PARCOURS=chemin.sejourney cargo test -p editor --test parcours
//! essai -- --nocapture` affiche le résultat et les éléments à l'écran.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use editor::journey::{BUILTIN, Journey};

/// Rejoue un parcours fourni ; en cas d'échec, l'image de l'éditeur reste dans le dossier
/// temporaire.
fn replay(name: &str) {
    let journey = Journey::builtin(name).unwrap();
    let dir = folder(name);
    let (report, mut editor) = journey.play(&dir).unwrap();
    let image = dir.with_extension("png");
    if !report.ok {
        editor.save_screenshot(&image).unwrap();
    }
    assert!(
        report.ok,
        "{} étapes sur {} : {}\nimage : {}",
        report.done,
        report.total,
        report.error.unwrap_or_default(),
        image.display()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dossier vide à `name`, propre à ce test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_parcours_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

macro_rules! journeys {
    ($($test:ident => $name:literal),* $(,)?) => {
        const TESTED: &[&str] = &[$($name),*];
        $(
            #[test]
            fn $test() {
                replay($name);
            }
        )*
    };
}

journeys! {
    arbre => "arbre",
    builder => "builder",
    composants => "composants",
    creer_annuler_retablir => "creer-annuler-retablir",
    deplacer_a_la_souris => "deplacer-a-la-souris",
    dupliquer_supprimer => "dupliquer-supprimer",
    erreur_de_script => "erreur-de-script",
    ia_et_humain => "ia-et-humain",
    inspecteur => "inspecteur",
    jouer_arreter => "jouer-arreter",
    jouer_en_3d => "jouer-en-3d",
    ne_rien_perdre => "ne-rien-perdre",
    nouveau_projet => "nouveau-projet",
    objets_3d => "objets-3d",
    outils_au_clavier => "outils-au-clavier",
    ouvrir_un_exemple => "ouvrir-un-exemple",
    palette => "palette",
    pause_et_pas_a_pas => "pause-et-pas-a-pas",
    piece_meublee => "piece-meublee",
    reglages_du_jeu => "reglages-du-jeu",
    sauver_rouvrir => "sauver-rouvrir",
    selection_multiple => "selection-multiple",
    tous_les_panneaux => "tous-les-panneaux",
    vue_3d => "vue-3d",
}

#[test]
fn every_journey_is_tested() {
    let shipped: Vec<&str> = BUILTIN.iter().map(|(name, _)| *name).collect();
    assert_eq!(shipped, TESTED);
    assert!(shipped.len() >= 20, "la phase 146 demande 20 parcours");
}

/// Essai d'un fichier en cours d'écriture (sans `SE_PARCOURS`, ne fait rien).
#[test]
fn essai() {
    let Ok(file) = std::env::var("SE_PARCOURS") else {
        return;
    };
    let journey = Journey::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let dir = folder("essai");
    let (report, mut editor) = journey.play(&dir).unwrap();
    for w in editor.widgets() {
        println!(
            "{:?} « {} » {:?} actif : {} coché : {:?} valeur : {:?}",
            w.role, w.label, w.rect, w.enabled, w.on, w.value
        );
    }
    println!("{report:?}");
    // L'image à regarder est nette, les étapes ne le sont pas (rendu 3D sans carte graphique).
    editor.set_render_scale(1.0);
    editor.frames(12).unwrap();
    editor.save_screenshot(&dir.with_extension("png")).unwrap();
    println!("image : {}", dir.with_extension("png").display());
}
