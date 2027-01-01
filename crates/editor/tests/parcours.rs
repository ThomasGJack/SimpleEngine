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
    aide => "aide",
    arbre => "arbre",
    builder => "builder",
    composants => "composants",
    creer_annuler_retablir => "creer-annuler-retablir",
    deplacer_a_la_souris => "deplacer-a-la-souris",
    dossiers => "dossiers",
    dupliquer_supprimer => "dupliquer-supprimer",
    erreur_de_script => "erreur-de-script",
    guide_creer_avec_une_ia => "guide-creer-avec-une-ia",
    guide_jeu_de_voiture => "guide-jeu-de-voiture",
    guide_jeu_en_ligne => "guide-jeu-en-ligne",
    guide_monde_3d => "guide-monde-3d",
    guide_premier_jeu_2d => "guide-premier-jeu-2d",
    ia_et_humain => "ia-et-humain",
    inspecteur => "inspecteur",
    jouer_arreter => "jouer-arreter",
    jouer_en_3d => "jouer-en-3d",
    luxmetre => "luxmetre",
    machine_a_la_souris => "machine-a-la-souris",
    machine_dessai => "machine-dessai",
    matiere_par_phrase => "matiere-par-phrase",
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
    se_promener_3d => "se-promener-3d",
    selection_multiple => "selection-multiple",
    tous_les_panneaux => "tous-les-panneaux",
    vetements => "vetements",
    vue_3d => "vue-3d",
}

#[test]
fn every_journey_is_tested() {
    let shipped: Vec<&str> = BUILTIN.iter().map(|(name, _)| *name).collect();
    assert_eq!(shipped, TESTED);
    assert!(shipped.len() >= 20, "la phase 146 demande 20 parcours");
}

/// À la taille d'ouverture de la fenêtre, le tutoriel et le dernier bouton de la barre d'outils
/// sont entièrement visibles.
#[test]
fn nothing_is_cut_at_the_starting_size() {
    for (name, labels) in [
        (
            "accueil",
            &["Faire mon premier jeu", "Ouvrir un projet…"][..],
        ),
        ("barre", &["Jouer", "Exporter", "IA : accès coupé"][..]),
    ] {
        let steps = if name == "accueil" {
            r#"{"wait": 3}"#
        } else {
            r#"{"click": "Nouveau jeu"}, {"click": "Créer le projet"}, {"wait": 5}"#
        };
        let journey = Journey::parse(&format!(
            r#"{{"version": 1, "description": "{name}", "steps": [{steps}]}}"#
        ))
        .unwrap();
        let dir = folder(name);
        let (report, editor) = journey.play(&dir).unwrap();
        assert!(report.ok, "{:?}", report.error);
        for label in labels {
            let widget = editor
                .widgets()
                .iter()
                .find(|w| w.label == *label)
                .unwrap_or_else(|| panic!("« {label} » hors de l'écran"));
            assert!(
                widget.rect.right() <= editor::journey::WINDOW.0 as f32,
                "« {label} » coupé : {:?}",
                widget.rect
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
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
