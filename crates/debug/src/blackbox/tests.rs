//! Boîte noire : enregistrer, relire, diagnostiquer.

use std::time::Duration;

use super::*;
use crate::profiler::ScopeSample;

fn image(logic: f64, render: f64, gpu: Option<f64>) -> FrameProfile {
    let scope = |name: &str, ms: f64| ScopeSample {
        name: name.to_owned(),
        depth: 0,
        start_us: 0.0,
        duration_us: ms * 1000.0,
    };
    FrameProfile {
        index: 0,
        start_us: 0.0,
        duration_us: (logic + render) * 1000.0,
        gpu_ms: gpu,
        scopes: vec![scope("logique", logic), scope("rendu", render)],
    }
}

/// Un moment inventé de 0,5 s.
fn moment(i: u32, frame_ms: f64, values: &[(Metric, f64)]) -> Moment {
    let mut v = Values::default();
    v.set(Metric::Fps, 1000.0 / frame_ms);
    v.set(Metric::FrameMs, frame_ms);
    for (metric, value) in values {
        v.set(*metric, *value);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let frames = (500.0 / frame_ms) as u32;
    Moment {
        t: f64::from(i + 1) * 0.5,
        seconds: 0.5,
        frames,
        spread: vec![(bucket_of(frame_ms), frames)],
        values: v,
        ..Moment::default()
    }
}

fn recording(moments: Vec<Moment>) -> Recording {
    Recording {
        moments,
        ..Recording::default()
    }
}

#[test]
fn off_it_asks_for_nothing() {
    let b = BlackBox::default();
    b.begin(Activity::Playing, None);
    assert_eq!(b.frame(&image(1.0, 1.0, None), 0.0, None), Need::default());
    assert!(!b.is_on() && b.live().is_none());
}

#[test]
fn a_game_is_measured_written_and_read_back() {
    let dir = std::env::temp_dir().join(format!("se-boite-noire-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let b = BlackBox::default();
    b.start(Some(dir.clone()));
    b.set_gpu(
        "Carte d'essai",
        Arc::new(|| {
            vec![Holder {
                name: "textures".into(),
                mb: 12.0,
                largest: Vec::new(),
            }]
        }),
    );
    b.begin(Activity::Playing, Some("scenes/ville.sescene"));
    b.event("partie lancée");
    // Temps réel court : une seconde et demie d'images de 10 ms, dont une longue.
    let start = Instant::now();
    let mut now = start;
    let mut inner_frames = 0;
    for i in 0..150 {
        now += Duration::from_millis(if i == 120 { 200 } else { 10 });
        let need = b.lock().frame(now, &image(3.0, 4.0, Some(6.0)), 0.0, None);
        inner_frames += 1;
        if need.hitch {
            b.explain_hitch([("run_scripts".to_owned(), 180.0)]);
        }
        if need.facts {
            let mut values = Values::default();
            values.set(Metric::Entities, 42.0);
            let facts = Facts {
                values,
                systems: vec![("run_scripts".into(), 2.5)],
                ram: need.memory.then(|| {
                    vec![Holder {
                        name: "modèles".into(),
                        mb: 300.0,
                        largest: vec![("voiture.glb".into(), 250.0)],
                    }]
                }),
                ..Facts::default()
            };
            b.lock().complete(now, facts);
        }
    }
    assert_eq!(inner_frames, 150);
    let live = b.live().unwrap();
    assert_eq!(live.moments.len(), 3, "{:?}", live.moments);
    let first = &live.moments[0];
    assert_eq!(first.values.get(Metric::Entities), Some(42.0));
    assert!((first.values.get(Metric::Fps).unwrap() - 100.0).abs() < 1.0);
    assert!((first.values.get(Metric::LogicMs).unwrap() - 3.0).abs() < 0.01);
    assert!((first.values.get(Metric::WaitMs).unwrap() - 3.0).abs() < 0.01);
    assert_eq!(live.hitches.len(), 1);
    assert!(
        (live.hitches[0].ms - 200.0).abs() < 0.1,
        "{:?}",
        live.hitches
    );
    assert!(
        live.hitches[0]
            .parts
            .iter()
            .any(|(n, _)| n == "run_scripts")
    );
    assert_eq!(live.memory[0].ram[0].largest[0].0, "voiture.glb");

    b.begin(Activity::Editing, None);
    b.flush();
    let names = list(&dir);
    assert_eq!(names.len(), 1, "l'édition reste en mémoire : {names:?}");
    let mut read = load(&dir, &names[0]).unwrap();
    assert!(read.header.hardware.ram_mb > 0.0, "{:?}", read.header);
    let last = b.last_game().unwrap();
    read.header.hardware = last.header.hardware.clone();
    assert_eq!(read, *last, "le fichier dit la même chose que la mémoire");

    // Fichier coupé par un plantage, et ligne d'une version future.
    let path = dir.join(format!("{}.{BLACKBOX_EXTENSION}", names[0]));
    let text = std::fs::read_to_string(&path).unwrap();
    let cut = format!("{}{{\"nouveau\":1}}\n{{\"moment\":{{\"t\":9", text);
    assert_eq!(Recording::parse(&cut).unwrap().moments.len(), 3);
    assert!(Recording::parse("{\"moment\":1}").is_err());
    let future = text.replacen("\"version\":1", "\"version\":99", 1);
    assert!(Recording::parse(&future).unwrap_err().contains("99"));
    assert!(load(&dir, "../secret").is_err());
    let missing = load(&dir, "absent").unwrap_err().to_string();
    assert!(missing.contains(&names[0]), "{missing}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_last_games_stay_on_disk() {
    let dir = std::env::temp_dir().join(format!("se-boite-noire-menage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..30 {
        let name = format!("2020-01-01_00-00-{i:02}.{BLACKBOX_EXTENSION}");
        std::fs::write(dir.join(name), "x").unwrap();
    }
    std::fs::write(dir.join("notes.txt"), "à moi").unwrap();
    let b = BlackBox::default();
    b.start(Some(dir.clone()));
    b.begin(Activity::Playing, None);
    b.flush();
    let names = list(&dir);
    assert_eq!(names.len(), KEPT_FILES);
    assert!(names[0].as_str() > "2020-01-01_00-00-29");
    assert!(names.contains(&"2020-01-01_00-00-29".to_owned()));
    assert!(dir.join("notes.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unnamed_memory_is_sorted_by_when_it_came() {
    let mut u = Unnamed::default();
    let mut mb = |rest: f64, compiling: bool| {
        u.compiling = compiling;
        u.split(rest).map(|(_, mb)| mb)
    };
    // Tout ce qui est là au premier relevé appartient à l'ouverture, compilations comprises.
    assert_eq!(mb(500.0, true), [500.0, 0.0, 0.0]);
    assert_eq!(mb(700.0, true), [500.0, 200.0, 0.0]);
    assert_eq!(mb(750.0, false), [500.0, 200.0, 50.0]);
    // Rendue, elle quitte l'inconnu, puis les compilations, puis l'ouverture.
    assert_eq!(mb(600.0, false), [500.0, 100.0, 0.0]);
    assert_eq!(mb(400.0, false), [400.0, 0.0, 0.0]);
}

#[test]
fn full_memory_is_named_with_what_fills_it() {
    let rec = Recording {
        moments: (0..40)
            .map(|i| {
                let full = i >= 30;
                moment(
                    i,
                    if full { 80.0 } else { 10.0 },
                    &[
                        (Metric::RamPct, if full { 99.0 } else { 60.0 }),
                        (Metric::RamProgramMb, if full { 12_000.0 } else { 6_000.0 }),
                        (Metric::RamUsedMb, if full { 16_000.0 } else { 10_000.0 }),
                    ],
                )
            })
            .collect(),
        memory: vec![MemoryContent {
            t: 18.0,
            ram: vec![Holder {
                name: "modèles".into(),
                mb: 9_000.0,
                largest: Vec::new(),
            }],
            ..MemoryContent::default()
        }],
        events: vec![Event {
            t: 14.9,
            text: "scène ville chargée".into(),
        }],
        ..Recording::default()
    };
    let d = diagnose(&rec);
    let first = &d.findings[0];
    assert_eq!(first.level, Level::Problem, "{d:#?}");
    for part in [
        "Mémoire vive pleine à 99 %",
        "surtout par le moteur",
        "modèles 8,8 Go",
        "12 images/s à ce moment-là, 100 le reste du temps",
    ] {
        assert!(
            first.text.contains(part),
            "« {part} » absent : {}",
            first.text
        );
    }
    assert_eq!(first.when, Some((15.5, 20.0)));
    assert!(
        d.findings
            .iter()
            .any(|f| f.text.contains("5,9 Go d'un coup") && f.text.contains("scène ville chargée")),
        "{d:#?}"
    );
    assert!(d.slow_moments.iter().any(|c| c.metric == "ram_pct"));
    assert_eq!(d.moves_with_frame_time[0].1, 1.0);
}

#[test]
fn the_limiting_work_is_found() {
    let text = |rec: &Recording| diagnose(rec).findings[0].text.clone();
    let mut gpu: Vec<Moment> = (0..20)
        .map(|i| moment(i, 30.0, &[(Metric::GpuMs, 28.0), (Metric::LogicMs, 2.0)]))
        .collect();
    for m in &mut gpu {
        m.passes = vec![("ombres".into(), 14.0), ("scène".into(), 9.0)];
    }
    let found = text(&recording(gpu));
    assert!(
        found.contains("carte graphique limite") && found.contains("ombres 14 ms"),
        "{found}"
    );
    let mut logic: Vec<Moment> = (0..20)
        .map(|i| moment(i, 40.0, &[(Metric::GpuMs, 5.0), (Metric::LogicMs, 35.0)]))
        .collect();
    for m in &mut logic {
        m.systems = vec![("run_scripts".into(), 30.0)];
    }
    let found = text(&recording(logic));
    assert!(
        found.contains("logique du jeu") && found.contains("run_scripts 30 ms"),
        "{found}"
    );
    // Un jeu calé sur l'écran n'a pas de problème.
    let calm: Vec<Moment> = (0..20)
        .map(|i| {
            moment(
                i,
                16.67,
                &[
                    (Metric::GpuMs, 3.0),
                    (Metric::LogicMs, 1.0),
                    (Metric::WaitMs, 14.0),
                ],
            )
        })
        .collect();
    let d = diagnose(&recording(calm));
    assert_eq!(d.findings.len(), 1, "{d:#?}");
    assert_eq!(d.findings[0].level, Level::Info);
    assert!(d.findings[0].text.contains("60 images/s avec de la marge"));
    assert!(d.slow_moments.is_empty() && d.moves_with_frame_time.is_empty());
}

#[test]
fn a_leak_is_told_from_a_loading() {
    let run = |ram: fn(f64) -> f64| {
        recording(
            (0..400)
                .map(|i| moment(i, 10.0, &[(Metric::RamProgramMb, ram(f64::from(i) * 0.5))]))
                .collect(),
        )
    };
    let leaking = |rec: &Recording| {
        diagnose(rec).findings.iter().any(|f| {
            f.text
                .contains("monte sans redescendre : environ 60 Mo par minute")
        })
    };
    assert!(leaking(&run(|t| 500.0 + t)));
    // Tout se charge au début, puis plus rien ne bouge.
    let loaded = run(|t| 500.0 + t.min(60.0) * 20.0);
    assert!(
        !diagnose(&loaded)
            .findings
            .iter()
            .any(|f| f.text.contains("monte sans redescendre"))
    );
}

#[test]
fn summary_and_comparison() {
    let before = recording(
        (0..20)
            .map(|i| moment(i, 20.0, &[(Metric::GpuMs, 15.0)]))
            .collect(),
    );
    let mut moments: Vec<Moment> = (0..20)
        .map(|i| moment(i, 10.0, &[(Metric::GpuMs, 6.0)]))
        .collect();
    moments[7] = moment(7, 50.0, &[(Metric::GpuMs, 6.0)]);
    let after = recording(moments);
    let s = summary(&after);
    assert_eq!(
        s["fps"]["lowest"],
        serde_json::json!({ "fps": 20.0, "at": 4.0 })
    );
    assert!(
        (s["fps"]["median"].as_f64().unwrap() - 100.0).abs() < 3.0,
        "{s}"
    );
    assert!(
        (s["fps"]["low_1_pct"].as_f64().unwrap() - 20.0).abs() < 1.0,
        "{s}"
    );
    let changes = compare(&before, &after);
    let gpu = changes.iter().find(|c| c.metric == "gpu_ms").unwrap();
    assert_eq!((gpu.before, gpu.after), (15.0, 6.0));
    assert!(compare(&before, &recording(Vec::new())).is_empty());
}
