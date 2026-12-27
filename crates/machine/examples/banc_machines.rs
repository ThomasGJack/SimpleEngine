//! Coût de cent machines de vingt pièces : en marche, chargées, puis arrêtées.
//!
//! `cargo run --release -p se_machine --example banc_machines`

use anyhow::{Context, Result, anyhow};
use glam::DVec3;
use se_core::Engine;
use se_ecs::{EntityId, LinkKind, MachinePart, Name, PartKind, PartLink, ToolKind, Transform3d};
use se_machine::{Machines, install_machines};

/// Vingt pièces : moteur, huit étages de roues sur leurs arbres, volant, scie.
fn machine(engine: &mut Engine, first: u64, at: DVec3) {
    let gear = |teeth| PartKind::Gear {
        teeth,
        module: 0.02,
        width: 0.08,
        bevel: 0.0,
        ring: false,
    };
    let motor = PartKind::Motor {
        watts: 4000.0,
        rpm: 600.0,
        on: 1.0,
    };
    let mut parts = vec![(motor, at - DVec3::Z * 0.3, None)];
    let mut place = at;
    let mut on = first;
    for stage in 0..8 {
        let (a, b) = if stage % 2 == 0 { (20, 40) } else { (40, 20) };
        let id = first + parts.len() as u64;
        parts.push((gear(a), place, Some(on)));
        place += DVec3::X * 0.6;
        parts.push((gear(b), place, None));
        on = id + 1;
        place += DVec3::Z * 0.2;
    }
    let brake = PartKind::Brake {
        radius: 0.2,
        torque: 500.0,
        on: 0.0,
    };
    let saw = PartKind::Tool {
        kind: ToolKind::Saw,
        radius: 0.4,
        watts: 2000.0,
        rpm: 600.0,
        load: 1.0,
    };
    let fly = PartKind::Flywheel {
        radius: 0.4,
        width: 0.05,
    };
    for (k, part) in [fly, brake, saw].into_iter().enumerate() {
        parts.push((part, place + DVec3::Z * 0.2 * (1 + k) as f64, Some(on)));
    }
    for (k, (part, at, shaft)) in parts.into_iter().enumerate() {
        let mut part = MachinePart::new(part);
        part.links
            .extend(shaft.map(|to| PartLink::new(EntityId(to), LinkKind::Shaft)));
        let id = EntityId(first + k as u64);
        engine.world.spawn((
            id,
            Name::new(format!("pièce {k}")),
            Transform3d::at(at),
            part,
        ));
    }
}

fn measure(engine: &mut Engine, ticks: usize) -> [f32; 3] {
    let mut times: Vec<f32> = (0..ticks)
        .map(|_| {
            engine.tick();
            engine.world.resource::<Machines>().spent_ms
        })
        .collect();
    times.sort_by(f32::total_cmp);
    [times[ticks / 2], times[ticks * 95 / 100], times[ticks - 1]]
}

fn main() -> Result<()> {
    let mut engine = Engine::new(20.0).map_err(|e| anyhow!("{e}"))?;
    install_machines(&mut engine);
    for i in 0..100_u64 {
        let at = DVec3::new((i % 10) as f64 * 12.0, 2.0, (i / 10) as f64 * 6.0);
        machine(&mut engine, 1 + i * 100, at);
    }
    engine.tick();
    let machines = engine.world.resource::<Machines>();
    let parts: usize = machines.all().iter().map(|m| m.pieces().len()).sum();
    if let Some(fault) = machines.faults().first() {
        return Err(anyhow!("{}", fault.text));
    }
    println!(
        "{} machines, {parts} pièces ; montage {:.2} ms",
        machines.all().len(),
        machines.spent_ms
    );
    let show = |what: &str, [mid, high, most]: [f32; 3]| {
        println!("{what} : médiane {mid:.3} ms, 95 % {high:.3} ms, pire {most:.3} ms");
    };
    show("en marche", measure(&mut engine, 2000));
    let machines = engine.world.resource::<Machines>();
    let first = machines.all().first().context("aucune machine")?;
    println!("{} en mouvement ; {}", machines.awake(), first.why());
    let world = &mut engine.world;
    for mut part in world.query::<&mut MachinePart>().iter_mut(world) {
        match &mut part.part {
            PartKind::Motor { on, .. } => *on = 0.0,
            PartKind::Brake { on, .. } => *on = 1.0,
            _ => {}
        }
    }
    for _ in 0..1200 {
        engine.tick();
    }
    let awake = engine.world.resource::<Machines>().awake();
    println!("après l'arrêt : {awake} machines encore en mouvement");
    show("arrêtées", measure(&mut engine, 2000));
    Ok(())
}
