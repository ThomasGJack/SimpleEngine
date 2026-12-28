//! Critères de la phase 192 sur les sondes sans carte graphique.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::Path;

use se_fidelity::{
    Ask, Board, Cost, Defect, History, Mode, Options, Probe, ProbeError, Reading, Report, Status,
    Subject, Verdict, page,
};

fn run(options: &Options) -> Report {
    Board::builtin().unwrap().run(options, |_| {}).unwrap()
}

/// Plusieurs tableaux entiers en même temps : l'un après l'autre, ils dépassaient dix minutes sur
/// une machine chargée. Aucun résultat comparé ici ne dépend du temps qui passe.
fn run_all<const N: usize>(defects: [Option<Defect>; N]) -> [Report; N] {
    std::thread::scope(|scope| {
        defects
            .map(|defect| {
                scope.spawn(move || {
                    run(&Options {
                        defect,
                        ..Options::default()
                    })
                })
            })
            .map(|board| board.join().unwrap())
    })
}

fn red(report: &Report) -> BTreeSet<String> {
    report.red().map(|r| r.id.clone()).collect()
}

#[test]
fn every_wired_line_is_measured_and_faithful() {
    let report = run(&Options::default());
    for row in report.rows() {
        println!(
            "{:<34} {:?} {:?} {:?}",
            row.id, row.status, row.measured, row.used
        );
        assert!(!row.source.is_empty());
        if row.status.measured() {
            assert!(row.cost.is_some(), "{} : coût absent", row.id);
        } else {
            // Lumière, visages, images, vitesse, photo et feu : leurs sondes sont dans le client, qui a
            // ses tests.
            let in_client = [
                "lumiere/",
                "images/",
                "vitesse/",
                "photo/",
                "feu/",
                "visage/visage-",
            ]
            .iter()
            .any(|s| row.id.starts_with(s));
            assert!(
                matches!(row.status, Status::Pending | Status::Skipped)
                    || (in_client && row.status == Status::Unavailable),
                "{} : {:?}",
                row.id,
                row.note
            );
        }
    }
    assert!(report.red().next().is_none(), "{:?}", red(&report));
    assert!(report.rows().filter(|r| r.status.measured()).count() > 40);
}

/// Deux objets connus photographiés sous vingt angles (phase 216). Plusieurs minutes : en release,
/// `cargo test --release -p se_fidelity --test board -- --ignored photographed`.
#[test]
#[ignore = "plusieurs minutes, en release"]
fn photographed_objects_keep_their_size() {
    let report = run(&Options {
        mode: Mode::Full,
        subject: Some("photo-objet".to_owned()),
        ..Options::default()
    });
    for row in report.rows() {
        println!(
            "{:<34} {:?} {:?} {:?}",
            row.id, row.status, row.measured, row.used
        );
    }
    assert_eq!(
        report.subjects[0].verdict,
        Verdict::Faithful,
        "{:?}",
        red(&report)
    );
}

#[test]
fn liquids_follow_their_laws_in_full_mode() {
    let report = run(&Options {
        mode: Mode::Full,
        subject: Some("liquides".to_owned()),
        ..Options::default()
    });
    assert_eq!(report.subjects.len(), 1);
    assert_eq!(
        report.subjects[0].verdict,
        Verdict::Faithful,
        "{:?}",
        report.subjects[0].rows
    );
    // La courbe complète est là pour qui veut voir.
    assert!(
        report
            .rows()
            .any(|r| r.curve.as_ref().is_some_and(|c| c.expected.len() > 5))
    );
}

#[test]
fn the_board_shows_what_the_physics_bench_says_alone() {
    use se_physics::reference::{ReferenceMatter, run as bench};
    let alone = bench("all", &ReferenceMatter::default(), &Default::default()).unwrap();
    let report = run(&Options {
        subject: Some("physique".to_owned()),
        ..Options::default()
    });
    let board: Vec<_> = report.rows().map(|r| (r.measured, r.expected)).collect();
    for m in &alone {
        assert!(
            board.contains(&(Some(m.measured), Some(m.expected))),
            "{} / {} absent du tableau",
            m.scene,
            m.quantity
        );
    }
    assert_eq!(alone.len(), board.len());
}

#[test]
fn two_runs_give_the_same_gaps() {
    let gaps = |r: &Report| r.rows().map(|r| (r.id.clone(), r.gap)).collect::<Vec<_>>();
    let [first, second] = run_all([None, None]);
    assert_eq!(gaps(&first), gaps(&second));
}

#[test]
fn a_defect_only_reddens_its_own_lines() {
    let [healthy, friction_seen, sound_seen] =
        run_all([None, Some(Defect::Friction), Some(Defect::Sound)]);
    let changed = |seen: &Report| {
        let moved: BTreeSet<String> = healthy
            .rows()
            .zip(seen.rows())
            // Un frottement plus fort change aussi la pile de quelques microns : « ne bouge pas »
            // veut dire moins d'un centième de la tolérance.
            .filter(|(a, b)| {
                let step = a.used.zip(b.used).map_or(0.0, |(a, b)| (a - b).abs());
                a.status != b.status || step > 0.01
            })
            .map(|(a, _)| a.id.clone())
            .collect();
        (red(seen), moved)
    };
    let set = |ids: &[&str]| ids.iter().map(|i| (*i).to_owned()).collect::<BTreeSet<_>>();
    let friction = set(&["physique/pente-angle", "physique/pente-frottement"]);
    assert_eq!(changed(&friction_seen), (friction.clone(), friction));
    let sound = set(&[
        "moteur/explosions-850",
        "moteur/explosions-3000",
        "moteur/explosions-6000",
        "moteur/explosions-1-a-16",
        "moteur/tuyau-resonance",
        "moteur/silencieux-chambre",
    ]);
    assert_eq!(changed(&sound_seen), (sound.clone(), sound));
}

/// Sonde dont on choisit la valeur.
struct Fake(f64);

impl Probe for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn sources(&self) -> &'static [&'static str] {
        &["crates/fake"]
    }
    fn measure(&mut self, _: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        Ok(vec![Reading::new("value", self.0).costing(1.0, "essai")])
    }
}

const FAKE: &str = r#"
version = 1
id = "faux"
title = "Faux"

[[line]]
id = "valeur"
title = "Valeur"
expected = 10.0
unit = "m"
tolerance = "10 %"
source = "essai"
probe = "fake"
measure = "value"
"#;

fn fake(value: f64) -> Report {
    Board::new(
        vec![Subject::parse("faux", FAKE).unwrap()],
        vec![Box::new(Fake(value))],
    )
    .unwrap()
    .run(&Options::default(), |_| {})
    .unwrap()
}

#[test]
fn a_growing_gap_turns_red_until_it_is_repaired() {
    let mut history = History::new("essai");
    let mut report = fake(10.1);
    history.compare(&mut report, |_, _| Vec::new());
    history.record(&report, "aaa");
    // Toujours dans la tolérance, mais l'écart est six fois plus grand.
    let mut worse = fake(10.6);
    history.compare(&mut worse, |from, sources| {
        assert_eq!((from, sources), ("aaa", &["crates/fake".to_owned()][..]));
        vec!["bbb Accélère le faux".to_owned()]
    });
    history.record(&worse, "bbb");
    let row = worse.rows().next().unwrap();
    assert_eq!(row.status, Status::Worse);
    assert_eq!(
        row.change.as_ref().unwrap().commits,
        ["bbb Accélère le faux"]
    );
    assert_eq!(worse.subjects[0].verdict, Verdict::Close);
    // L'alerte ne s'éteint pas d'elle-même au passage suivant.
    let mut again = fake(10.6);
    history.compare(&mut again, |_, _| Vec::new());
    assert_eq!(again.rows().next().unwrap().status, Status::Worse);
    let mut fixed = fake(10.1);
    history.compare(&mut fixed, |_, _| Vec::new());
    assert_eq!(fixed.rows().next().unwrap().status, Status::Within);
    // Un écart voulu se garde exprès.
    assert!(history.accept("faux/valeur"));
    let mut kept = fake(10.6);
    history.compare(&mut kept, |_, _| Vec::new());
    assert_eq!(kept.rows().next().unwrap().status, Status::Within);
}

#[test]
fn verdicts_go_from_faithful_to_review() {
    for (value, verdict, word) in [
        (10.5, Verdict::Faithful, "Fidèle"),
        (11.5, Verdict::Close, "Proche"),
        (15.0, Verdict::Review, "À revoir"),
        (f64::NAN, Verdict::Review, "À revoir"),
    ] {
        let report = fake(value);
        assert_eq!(report.subjects[0].verdict, verdict, "{value}");
        assert!(
            report.subjects[0].sentence.starts_with(word),
            "{}",
            report.subjects[0].sentence
        );
    }
    assert!(page(&fake(15.0), "PC", "abc").contains("à revoir"));
}

#[test]
fn a_reference_needs_no_code() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let mut board = Board::new(Vec::new(), se_fidelity::probes::all()).unwrap();
    assert_eq!(board.add_folder(&folder).unwrap(), 1);
    let report = board
        .run(
            &Options {
                assets: Some(folder),
                ..Options::default()
            },
            |_| {},
        )
        .unwrap();
    for row in report.rows() {
        println!(
            "{} {:?} {:?} {:?}",
            row.id, row.status, row.measured, row.note
        );
        assert_eq!(row.status, Status::Within);
        assert!(matches!(row.cost, Some(Cost { per: "tick", .. })));
    }
    assert_eq!(report.rows().count(), 2);
}

#[test]
fn a_wrong_file_says_what_is_missing() {
    for (from, to, hint) in [
        ("tolerance = \"10 %\"\n", "", "tolerance"),
        ("source = \"essai\"", "source = \"\"", "source"),
        ("\"10 %\"", "\"10 kg\"", "même unité"),
        ("probe = \"fake\"\n", "", "`probe` et `measure`"),
        ("version = 1", "version = 9", "version"),
        ("unit = \"m\"", "unité = \"m\"", "unité"),
    ] {
        let error = Subject::parse("faux.seref", &FAKE.replace(from, to))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(hint) && error.contains("faux.seref"),
            "{error}"
        );
    }
    let unknown = Board::builtin().unwrap().run(
        &Options {
            subject: Some("lune".to_owned()),
            ..Options::default()
        },
        |_| {},
    );
    assert!(unknown.unwrap_err().to_string().contains("physique"));
}

#[test]
fn a_soft_body_with_variable_detail_ends_where_the_full_one_does() {
    let mut board = Board::builtin().unwrap();
    let report = board
        .run(
            &Options {
                subject: Some("detail".to_owned()),
                ..Options::default()
            },
            |_| {},
        )
        .unwrap();
    for row in report.rows() {
        println!(
            "{} {:?} {:?} {:?}",
            row.id, row.status, row.measured, row.cost
        );
        assert_eq!(row.status, Status::Within);
    }
    assert_eq!(report.rows().count(), 12);
}

#[test]
fn the_engine_follows_its_sheet() {
    let mut board = Board::builtin().unwrap();
    let options = Options {
        subject: Some("moteur".to_owned()),
        ..Options::default()
    };
    let report = board.run(&options, |_| {}).unwrap();
    let own: Vec<_> = (report.rows())
        .filter(|r| {
            ["ralenti", "demarreur", "coup", "retour"]
                .iter()
                .any(|k| r.id.contains(k))
        })
        .collect();
    assert_eq!(own.len(), 8);
    for row in own {
        println!("{} {:?} {:?}", row.id, row.status, row.measured);
        assert_eq!(row.status, Status::Within, "{}", row.id);
    }
}
