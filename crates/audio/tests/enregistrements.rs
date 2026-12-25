//! Phase 195 : fiches d'enregistrement, comparaison et essai à l'aveugle. Les « vrais » sons
//! sont ici calculés, avec un écart connu à retrouver.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_audio::real::{BlindTrial, Recording, Side, check_recording, find_pairs};
use se_audio::write_wav;

const RATE: f32 = 48_000.0;

fn folder(name: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("se_enregistrements_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Pose une fiche et le son que son propre calcul donne, déformé par `change`.
fn record(folder: &Path, name: &str, card: &str, change: impl Fn(&mut Vec<f32>)) -> PathBuf {
    let path = folder.join(format!("{name}.toml"));
    let text = format!("name = \"{name}\"\nsound = \"{name}.wav\"\nsource = \"essai\"\n{card}");
    std::fs::write(&path, text).unwrap();
    let mut samples = Recording::load(&path).unwrap().compute().unwrap().samples;
    change(&mut samples);
    let full = Recording::load(&path).unwrap().full_scale.unwrap_or(50.0);
    for s in &mut samples {
        *s /= full;
    }
    write_wav(
        &folder.join(format!("{name}.wav")),
        &[samples.clone(), samples],
    )
    .unwrap();
    path
}

const GLASS: &str = "full_scale = 50.0
kind = \"impact\"
floor = \"concrete\"
drop = 0.1
[object]
material = \"glass\"
radius = 0.035
height = 0.1
wall = 0.0015
";

#[test]
fn un_ecart_connu_est_retrouve() {
    let dir = folder("ecart");
    let same = record(&dir, "verre", GLASS, |_| {});
    let (check, [real, _]) = check_recording(&same).unwrap();
    let c = &check.comparison;
    assert_eq!(c.notes.len(), 3, "{:?}", c.notes);
    println!("{} dB, crête {}", c.spectral_db, real.peak());
    assert!(c.spectral_db < 0.5, "{}", c.spectral_db);
    assert!(c.level_db.abs() < 0.1, "{}", c.level_db);

    // Même son, moitié moins fort et 3 % plus aigu.
    let changed = record(&dir, "verre_change", GLASS, |s| {
        let old = s.clone();
        for (i, v) in s.iter_mut().enumerate() {
            let at = i as f32 * 1.03;
            let (k, t) = (at as usize, at.fract());
            let get = |k: usize| old.get(k).copied().unwrap_or(0.0);
            *v = 0.5 * (get(k) * (1.0 - t) + get(k + 1) * t);
        }
    });
    let (check, _) = check_recording(&changed).unwrap();
    let c = &check.comparison;
    assert!((c.level_db - 6.0).abs() < 1.0, "{}", c.level_db);
    for n in &c.notes {
        assert!((n.pitch_percent + 2.9).abs() < 0.5, "{n:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn un_moteur_se_compare_rapport_par_rapport() {
    let dir = folder("moteur");
    let card = "kind = \"engine\"\npreset = \"PRESET\"\nrpm = 3000.0\nload = 1.0\n"
        .replace("PRESET", se_audio::ENGINE_SOUND_PRESETS[0].0);
    let same = record(&dir, "moteur", &card, |_| {});
    let (check, _) = check_recording(&same).unwrap();
    assert!(!check.orders.is_empty());
    assert!(check.orders_db.unwrap() < 0.5, "{:?}", check.orders_db);

    // Un silencieux étouffe les aigus : les rapports le montrent.
    let muffled = record(&dir, "etouffe", &card, |s| {
        let (mut low, a) = (0.0, 1.0 - (-std::f32::consts::TAU * 80.0 / RATE).exp());
        for v in s {
            low += a * (*v - low);
            *v = low;
        }
    });
    let (check, _) = check_recording(&muffled).unwrap();
    assert!(check.orders_db.unwrap() > 1.5, "{:?}", check.orders_db);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn l_essai_a_l_aveugle_compte_les_bonnes_reponses() {
    let dir = folder("aveugle");
    assert!(BlindTrial::draw(&find_pairs(&dir), 10, 1).is_err());
    for i in 0..4 {
        record(&dir, &format!("verre_{i}"), GLASS, |_| {});
    }
    std::fs::write(dir.join("vide.toml"), "name = \"x\"").unwrap();
    let (trial, problems) = BlindTrial::draw(&find_pairs(&dir), 10, 7).unwrap();
    assert_eq!((trial.pairs.len(), problems.len()), (4, 1));
    let run = |right: usize| {
        let mut t = trial.clone();
        for (i, pair) in trial.pairs.iter().enumerate() {
            assert!(t.passed().is_none());
            let wrong = if pair.real == Side::A {
                Side::B
            } else {
                Side::A
            };
            t.answer(if i < right { pair.real } else { wrong });
        }
        (t.recognized(), t.passed())
    };
    assert_eq!(run(4), (4, Some(false)));
    assert_eq!(run(2), (2, Some(true)));
    // Même niveau et même durée : le volume ne trahit pas le vrai.
    for pair in &trial.pairs {
        let [a, b] = &pair.sounds;
        assert_eq!(a.samples.len(), b.samples.len());
        assert!((a.level_db() - b.level_db()).abs() < 0.1);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn une_fiche_sans_licence_est_refusee() {
    let dir = folder("licence");
    let path = record(&dir, "verre", GLASS, |_| {});
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("source = \"essai\"", "source = \" \"")).unwrap();
    let err = check_recording(&path).unwrap_err().to_string();
    assert!(err.contains("licence"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Un rebond ne compte pas : `keep` coupe les deux sons au même endroit.
#[test]
fn un_rebond_est_ecarte() {
    let dir = folder("rebond");
    let bounce = |s: &mut Vec<f32>| {
        let late = RATE as usize * 3 / 10;
        let first = s.clone();
        s.resize(first.len().max(late) + late, 0.0);
        for (o, v) in s[late..].iter_mut().zip(&first) {
            *o += 0.7 * v;
        }
    };
    let gap = |name: &str, card: &str| {
        let path = record(&dir, name, card, bounce);
        check_recording(&path).unwrap().0.comparison.spectral_db
    };
    let whole = gap("entier", GLASS);
    let cut = gap("coupe", &format!("keep = 0.25\n{GLASS}"));
    assert!(cut < 0.5 && whole > 2.0 * cut, "{cut} dB contre {whole}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Les fiches prêtes à remplir se lisent et donnent toutes un son.
#[test]
fn les_fiches_fournies_sont_justes() {
    let cards = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/sons-a-enregistrer");
    let found = find_pairs(&cards);
    assert_eq!(found.len(), 10);
    for path in found {
        let sound = Recording::load(&path).unwrap().compute().unwrap();
        let peak = sound.peak();
        println!("{} : {peak} Pa", path.display());
        assert!(
            peak.is_finite() && peak > 1e-3,
            "{} : {peak}",
            path.display()
        );
    }
}
