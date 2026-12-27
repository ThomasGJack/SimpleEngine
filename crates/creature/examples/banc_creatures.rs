//! Ce que coûtent des créatures figées : temps de cerveau et temps de physique par tick.
//!
//! `cargo run --release -p se_creature --example banc_creatures -- [nombre]` (50 par défaut).

use glam::Vec3;
use se_core::Engine;
use se_creature::{
    CreatureBody, CreatureLife, CreatureWalk, Creatures, describe, install_creatures,
};
use se_ecs::Transform3d;
use se_physics::{Collider3d, Physics3dConfig, install_physics3d};
use web_time::Instant;

/// Corps mélangés : de deux à huit pattes.
const KINDS: [&str; 5] = [
    "une autruche",
    "un chien à trois pattes",
    "un chien",
    "un insecte à six pattes",
    "une araignée",
];
/// Ticks avant de mesurer, puis mesurés.
const WARM: usize = 40;
const TICKS: usize = 200;

fn main() -> Result<(), String> {
    let count: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(50);
    let fail = |e: se_ecs::EcsError| e.to_string();
    let mut engine = Engine::new(20.0).map_err(|e| e.to_string())?;
    install_physics3d(&mut engine, Physics3dConfig::default()).map_err(fail)?;
    install_creatures(&mut engine, "target/creatures").map_err(fail)?;
    let ground = serde_json::json!({ "shape": { "box": { "half_extents": [200.0, 0.5, 200.0] } } });
    let ground: Collider3d = serde_json::from_value(ground).map_err(|e| e.to_string())?;
    engine
        .world
        .spawn((Transform3d::from_xyz(0.0, -0.5, 0.0), ground));
    let plans = KINDS
        .iter()
        .map(|k| describe(k).map(|d| d.plan).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    for i in 0..count {
        let plan = plans[i % plans.len()].clone();
        let (x, z) = ((i % 10) as f32 * 4.0, (i / 10) as f32 * 5.0);
        engine.world.spawn((
            Transform3d::from_xyz(x, plan.stand_height() + 0.02, z),
            CreatureWalk {
                goal: Some(Vec3::new(x, 0.0, z - 150.0)),
                ..CreatureWalk::default()
            },
            CreatureBody {
                plan,
                walk: None,
                rise: None,
            },
        ));
    }
    let (mut ticks, mut brains) = (Vec::new(), Vec::new());
    for i in 0..WARM + TICKS {
        let start = Instant::now();
        engine.tick();
        if i >= WARM {
            ticks.push(start.elapsed().as_secs_f64() * 1000.0);
            brains.push(f64::from(engine.world.resource::<Creatures>().brain_ms));
        }
    }
    let show = |what: &str, list: &mut Vec<f64>| {
        list.sort_by(f64::total_cmp);
        println!(
            "{what} : {:.2} ms par tick (médiane), {:.2} ms au 95e centile",
            list[list.len() / 2],
            list[list.len() * 95 / 100]
        );
    };
    println!("{count} créatures, {TICKS} ticks de 50 ms");
    show("cerveaux, sur un fil", &mut brains);
    show("tick entier", &mut ticks);
    let mut lives = engine.world.query::<(&CreatureBody, &CreatureLife)>();
    for kind in &plans {
        let same = lives
            .iter(&engine.world)
            .filter(|(b, _)| b.plan.name == kind.name);
        let (mut falls, mut walked, mut all) = (0, 0.0, 0.0_f32);
        for (_, life) in same {
            falls += life.falls;
            walked += life.walked;
            all += 1.0;
        }
        println!(
            "{} : {falls} chute(s), {:.1} m en moyenne",
            kind.name,
            walked / all.max(1.0)
        );
    }
    Ok(())
}
