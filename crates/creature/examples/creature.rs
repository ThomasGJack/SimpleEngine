//! D'une phrase à une créature qui marche : corps, leçon, examen.
//!
//! `cargo run --release -p se_creature --example creature -- "une araignée à six pattes" 5`
//! (phrase, puis minutes d'entraînement ; 0 : l'examen seul ; `zero` à la fin : sans partir de ce
//! que savent déjà les corps proches). Les fichiers vont dans
//! `SE_CREATURES` (par défaut `target/creatures`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use se_creature::school::{Desk, Lesson, Report, exam};
use se_creature::{describe, innate, skin, untaught};

fn show(what: &str, r: &Report) {
    println!(
        "{what} : 20 m de bosses {}/{} ({:.1} m en moyenne, {:.2} m/s), choc de côté debout {}/{} dont {} sans tomber, promenades {}/{}, relevés {}/{}, cerveau {:.1} µs par tick",
        r.crossed,
        r.tries,
        r.distance,
        r.speed,
        r.recovered,
        r.tries,
        r.steady,
        r.strolls,
        r.tries,
        r.rises,
        r.tries,
        r.brain_us
    );
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let text = args.next().unwrap_or_else(|| "un chien".to_owned());
    let minutes: f32 = args.next().and_then(|m| m.parse().ok()).unwrap_or(4.0);
    let root = std::env::var_os("SE_CREATURES")
        .map_or_else(|| PathBuf::from("target/creatures"), PathBuf::from);
    let plan = Arc::new(describe(&text).map_err(|e| e.to_string())?.plan);
    println!(
        "« {text} » : {} pattes, {:.1} kg, hanches à {:.2} m",
        plan.legs.len(),
        plan.mass,
        plan.leg_length()
    );
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let model = root.join(format!("{}.glb", plan.name));
    std::fs::write(&model, skin::glb(&plan)).map_err(|e| e.to_string())?;
    let brains = if args.next().as_deref() == Some("zero") {
        untaught()
    } else {
        innate(&plan)
    };
    if minutes <= 0.0 {
        show("sans apprendre", &exam(&plan, &brains)?);
        return Ok(());
    }
    let desk = Desk {
        root,
        walk: format!("{}.marche.sebrain", plan.name),
        rise: format!("{}.releve.sebrain", plan.name),
    };
    desk.write(&brains)?;
    let lesson = Lesson::start(plan, brains, minutes, desk)?;
    while !lesson.over() {
        std::thread::sleep(Duration::from_millis(200));
    }
    let p = lesson.progress();
    if let Some(e) = p.error {
        return Err(e);
    }
    if let Some(r) = p.before {
        show("avant", &r);
    }
    if let Some(r) = p.report {
        show("après", &r);
        println!(
            "{} en {:.0} s",
            if r.passed() { "reçue" } else { "à revoir" },
            p.elapsed_s
        );
    }
    println!(
        "relevé : {:?}",
        p.rise
            .iter()
            .map(|(t, m)| (t.round(), (m * 100.0).round()))
            .collect::<Vec<_>>()
    );
    println!(
        "marche : {:?}",
        p.walk
            .iter()
            .map(|(t, m)| (t.round(), (m * 100.0).round()))
            .collect::<Vec<_>>()
    );
    Ok(())
}
