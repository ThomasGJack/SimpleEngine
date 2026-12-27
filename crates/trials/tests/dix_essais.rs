//! Phase 179 : les dix essais de référence, rejoués par le moteur.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_core::{Engine, scene_to_string};
use se_physics::{Physics3dConfig, SolverKind};
use se_trials::{GAME_RATE, Kind, REFERENCE_RATE, TRIAL_WATER, TRIALS, run, spawn, table};

#[test]
fn les_dix_essais_sont_dans_leur_marge() {
    let reports = run("all", REFERENCE_RATE, &Physics3dConfig::default()).unwrap();
    let table = table(&reports);
    println!("{table}");
    assert_eq!(reports.len(), TRIALS.len());
    assert!(reports.iter().all(|r| r.ok), "{table}");
}

#[test]
fn les_dix_essais_a_la_cadence_d_un_jeu() {
    let reports = run("all", GAME_RATE, &Physics3dConfig::default()).unwrap();
    let table = table(&reports);
    println!("{table}");
    assert!(reports.iter().all(|r| r.ok), "{table}");
}

/// Phase 174 : le solveur maison passe les mêmes essais, aux mêmes marges.
#[test]
fn les_dix_essais_avec_le_solveur_maison() {
    let config = Physics3dConfig {
        solver: SolverKind::Simple,
        ..Physics3dConfig::default()
    };
    for rate in [REFERENCE_RATE, GAME_RATE] {
        let reports = run("all", rate, &config).unwrap();
        let table = table(&reports);
        println!("{table}");
        assert!(reports.iter().all(|r| r.ok), "{rate} Hz\n{table}");
    }
}

#[test]
fn un_essai_inconnu_donne_la_liste() {
    let error = run("11", REFERENCE_RATE, &Physics3dConfig::default()).unwrap_err();
    assert!(error.contains("04 (Poids et frottement)"), "{error}");
    assert!(run("4", 30, &Physics3dConfig::default()).is_err());
    let one = run("4", REFERENCE_RATE, &Physics3dConfig::default()).unwrap();
    assert_eq!(one[0].trial, "04");
    assert_eq!(one[0].lines[2].kind, Kind::Behaviour);
}

/// Même texte, aux derniers chiffres des nombres près : le sinus d'une pente n'est pas arrondi
/// pareil par tous les systèmes.
fn same_text(a: &str, b: &str) -> bool {
    let split = |c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
    let (mut a, mut b) = (a.split_inclusive(split), b.split_inclusive(split));
    loop {
        let (x, y) = match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => (x, y),
            _ => return false,
        };
        if x == y {
            continue;
        }
        let (u, v) = (x.trim_end_matches(split), y.trim_end_matches(split));
        let (Ok(p), Ok(q)) = (u.parse::<f64>(), v.parse::<f64>()) else {
            return false;
        };
        if x[u.len()..] != y[v.len()..] || (p - q).abs() > 1e-6 * p.abs().max(1.0) {
            return false;
        }
    }
}

/// Le projet `demos/essais-physique` contient les scènes du banc, aux arrondis près.
/// `SE_ECRIRE=1` les réécrit.
#[test]
fn le_projet_contient_les_memes_scenes() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/essais-physique/assets");
    let write = std::env::var_os("SE_ECRIRE").is_some();
    let check = |file: PathBuf, text: &str| {
        if write {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
        }
        let found = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(
            same_text(&found, text),
            "{} : relancer avec SE_ECRIRE=1",
            file.display()
        );
    };
    check(assets.join("materials/eau_essai.semat"), TRIAL_WATER);
    for trial in TRIALS {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        spawn(&mut engine.world, trial.id).unwrap();
        let text = scene_to_string(&mut engine.world, &engine.registry).unwrap();
        check(assets.join(format!("scenes/{}.sescene", trial.file)), &text);
    }
}
