//! T-shirt ample et short sur un coureur, comparés à la fiche `14_tissu.md` (14b).
//!
//! `cargo run --release -p se_cloth --example coureur [-- foulées]`

use se_cloth::living::trial::{Air, Measures, Runner};

fn main() -> anyhow::Result<()> {
    let strides = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(8);
    let level: usize = std::env::var("LEVEL")
        .ok()
        .and_then(|l| l.parse().ok())
        .unwrap_or(0);
    let data = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/course.bin"
    ))?;
    let runner = Runner::read(&data)?;
    let out = std::env::var("SORTIE").ok();
    let clock = std::time::Instant::now();
    let runner = &runner;
    let runs = std::thread::scope(|s| {
        [Air::Headwind, Air::Calm]
            .map(|air| {
                let out = out.clone();
                s.spawn(move || {
                    let mut bytes: Vec<u8> = Vec::new();
                    let found =
                        runner.run(air, strides, [level, level], |loom, wears, steps, bones| {
                            loom.follow(wears, steps, bones);
                            if out.is_some() && air == Air::Headwind {
                                let (skin, _) = runner.body().posed(bones);
                                for p in skin
                                    .iter()
                                    .chain(&loom.pieces[0].x)
                                    .chain(&loom.pieces[1].x)
                                {
                                    bytes.extend(p.to_array().iter().flat_map(|c| c.to_le_bytes()));
                                }
                            }
                        });
                    if let Some(out) = out.filter(|_| !bytes.is_empty()) {
                        let _ = std::fs::write(out, bytes);
                    }
                    found
                })
            })
            .map(|run| run.join())
    });
    println!("{:.1} s de calcul", clock.elapsed().as_secs_f32());
    let mut found = Vec::new();
    for run in runs {
        found.push(run.map_err(|_| anyhow::anyhow!("le calcul s'est arrêté"))??);
    }
    let line = |name: &str, unit: f32, aim: f32, f: &dyn Fn(&Measures) -> f32| {
        println!(
            "{name:<34}{:>8.2}{:>8.2}   attendu {aim:.2}",
            f(&found[0]) * unit,
            f(&found[1]) * unit
        );
    };
    println!("{:<34}{:>8}{:>8}", "", "vent", "calme");
    line("ourlet du dos (cm)", 100.0, 88.6, &|m| m.back_hem[0]);
    line("  montée et descente (cm)", 100.0, 12.1, &|m| {
        m.back_hem[1]
    });
    line("  battements par foulée", 1.0, 2.0, &|m| m.beats);
    line("  retard sur la taille (ms)", 1000.0, 11.0, &|m| m.lag[0]);
    line("  va-et-vient sur la taille (cm)", 100.0, 3.0, &|m| {
        m.lag[1]
    });
    line("ourlet de devant (cm)", 100.0, 85.4, &|m| m.front_hem[0]);
    line("  montée et descente (cm)", 100.0, 11.9, &|m| {
        m.front_hem[1]
    });
    line("écart du t-shirt (cm)", 100.0, 2.1, &|m| m.gaps[0]);
    line("écart du dos (cm)", 100.0, 3.3, &|m| m.gaps[1]);
    line("écart du bas du dos (cm)", 100.0, 7.1, &|m| m.low_back);
    line("écart du ventre (cm)", 100.0, 0.3, &|m| m.belly);
    line("écart du short (cm)", 100.0, 1.1, &|m| m.gaps[2]);
    line("vitesse du t-shirt (m/s)", 1.0, 0.65, &|m| m.speed);
    line("point le plus rapide (m/s)", 1.0, 2.7, &|m| m.fastest);
    line("allongement, 99 % (%)", 100.0, 15.0, &|m| m.stretch);
    line("d'une foulée à l'autre (mm)", 1000.0, 7.0, &|m| m.repeat);
    line("point le plus enfoncé (mm)", 1000.0, 0.0, &|m| m.deepest);
    line("  entre deux membres (mm)", 1000.0, 0.0, &|m| m.pinched);
    Ok(())
}
