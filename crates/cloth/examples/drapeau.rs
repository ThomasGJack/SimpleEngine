//! Drapeau de 1,5 × 1 m dans le vent du moteur, comparé à la fiche `14_tissu.md`.
//!
//! `cargo run --release -p se_cloth --example drapeau [-- secondes [finesse]]`

use se_cloth::living::trial::flag;

fn wind(speed: f32, gusts: f32) -> se_wind::WindField {
    let mut world = se_ecs::world::World::new();
    // 87 % du vent à 10 m reste au milieu du drapeau, à 5,1 m du sol.
    world.spawn(se_ecs::Environment {
        wind: [speed / 0.874, 0.0],
        gusts,
        roughness: 0.05,
        ..Default::default()
    });
    se_wind::refresh_field(&mut world);
    world.resource::<se_wind::WindField>().clone()
}

fn main() -> anyhow::Result<()> {
    let args: Vec<f32> = (std::env::args().skip(1))
        .filter_map(|a| a.parse().ok())
        .collect();
    let seconds = args.first().copied().unwrap_or(130.0);
    let level = args.get(1).map_or(2, |l| *l as usize);
    let runs = [(3.0, 2.0), (7.0, 1.3), (14.0, 1.3)].map(|(speed, gusts)| {
        std::thread::spawn(move || {
            let field = wind(speed, gusts);
            let clock = std::time::Instant::now();
            let found = flag(seconds, level, |time, at| {
                let now = field.later(time);
                at.map(|p| now.at(p))
            });
            (speed, found, clock.elapsed().as_secs_f32())
        })
    });
    for run in runs {
        let (speed, found, spent) = run
            .join()
            .map_err(|_| anyhow::anyhow!("le calcul s'est arrêté"))?;
        let f = found?;
        println!(
            "{speed:>4} m/s : hauteur {:.3} m, portée {:.3} m, débattement {:.2} m, allongement {:.1} % au milieu, {:.1} % (99 %), {:.1} % au plus, vitesse {:.1} m/s, {spent:.1} s de calcul",
            f.height,
            f.reach,
            f.swing,
            f.stretch[0] * 100.0,
            f.stretch[1] * 100.0,
            f.stretch[2] * 100.0,
            f.speed,
        );
    }
    Ok(())
}
