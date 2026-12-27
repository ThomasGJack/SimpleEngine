//! Engrenages, moufles et vérins (`se_machine`) face aux lois de la mécanique.

use std::f64::consts::{PI, TAU};

use se_ecs::{EntityId, LinkKind, MachinePart, PartKind, ToolKind};
use se_machine::build::Loose;
use se_machine::laws::{self, G};
use se_machine::{Feed, Machine, Piece, Plant};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Gears;

/// Durée d'un tick (s).
const H: f64 = 0.05;

fn gear(teeth: u32) -> PartKind {
    PartKind::Gear {
        teeth,
        module: 0.01,
        width: 0.05,
        bevel: 0.0,
        ring: false,
    }
}

fn motor(watts: f32, rpm: f32) -> PartKind {
    PartKind::Motor {
        watts,
        rpm,
        on: 1.0,
    }
}

/// Machine dont chaque pièce est liée à la précédente.
fn chain(parts: Vec<(PartKind, LinkKind)>) -> Result<Machine, String> {
    let pieces = (parts.into_iter().zip(1_u64..))
        .map(|((part, by), id)| {
            let mut spec = MachinePart::new(part);
            if id > 1 {
                spec = spec.linked(EntityId(id - 1), by);
            }
            Piece::new(id, spec)
        })
        .collect();
    let plant = Plant::build(pieces, &Loose::new());
    if let Some(fault) = plant.faults.first() {
        return Err(fault.text.clone());
    }
    (plant.machines.into_iter().next()).ok_or_else(|| "aucune machine montée".to_owned())
}

fn run(m: &mut Machine, seconds: f64) {
    for _ in 0..(seconds / H).round() as usize {
        m.step(H);
    }
}

/// Moteur, 12, 36, 60 dents, générateur : ce que devient la vitesse, puis le couple.
fn train() -> Result<[(f64, f64); 2], String> {
    use LinkKind::{Mesh, Shaft};
    let load = PartKind::Tool {
        kind: ToolKind::Generator,
        radius: 0.2,
        watts: 3000.0,
        rpm: 300.0,
        load: 1.0,
    };
    let mut m = chain(vec![
        (motor(3000.0, 1500.0), Shaft),
        (gear(12), Shaft),
        (gear(36), Mesh),
        (gear(60), Mesh),
        (load, Shaft),
    ])?;
    run(&mut m, 20.0);
    let kept = laws::mesh(12, 36, false) * laws::mesh(36, 60, false);
    Ok([
        (m.speed(1) / m.speed(3), 5.0),
        (m.effort(4) / m.effort(0), 5.0 * kept),
    ])
}

/// Dix tonnes sur cinq brins : traction au treuil (t).
fn five_falls() -> Result<(f64, f64), String> {
    let drum = PartKind::Drum {
        radius: 0.2,
        width: 0.6,
        rope: None,
        lines: 5,
        sheaves: 7,
        sheave_loss: 0.05,
    };
    let mut m = chain(vec![
        (motor(30_000.0, 30.0), LinkKind::Shaft),
        (drum, LinkKind::Shaft),
    ])?;
    let feed = Feed {
        load: 10_000.0 * G,
        mass: 10_000.0,
        ..Feed::default()
    };
    m.feed(1, feed);
    run(&mut m, 10.0);
    Ok((m.effort(0) / 0.2 / G / 1000.0, 2.7))
}

/// Vérin de 50 mm sous `load` newtons, soupape à 100 bar.
fn jack(load: f64, seconds: f64) -> Result<Machine, String> {
    let mut m = chain(vec![
        (motor(4000.0, 1500.0), LinkKind::Shaft),
        (
            PartKind::Pump {
                displacement: 10.0,
                max_bar: 100.0,
            },
            LinkKind::Shaft,
        ),
        (
            PartKind::Valve {
                open: 1.0,
                check: true,
            },
            LinkKind::Hose,
        ),
        (
            PartKind::Cylinder {
                bore: 0.05,
                rod: 0.028,
                stroke: 0.4,
                leak: 0.0,
            },
            LinkKind::Hose,
        ),
    ])?;
    let feed = Feed {
        load,
        mass: load / G,
        ..Feed::default()
    };
    m.feed(3, feed);
    run(&mut m, seconds);
    Ok(m)
}

/// Dix fois une roue de 12 dents qui en mène une de 24, chacune sur l'arbre de la précédente.
fn twenty_wheels() -> Result<(f64, f64), String> {
    let mut parts = vec![(motor(50.0, 60.0), LinkKind::Shaft)];
    for _ in 0..10 {
        parts.push((gear(12), LinkKind::Shaft));
        parts.push((gear(24), LinkKind::Mesh));
    }
    let mut m = chain(parts)?;
    run(&mut m, 3600.0);
    let turns = |i: usize| m.place(i).abs() / TAU;
    Ok((turns(20), turns(0) / 1024.0))
}

impl Probe for Gears {
    fn name(&self) -> &'static str {
        "machine"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/machine/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        let mut add = |name: &str, work: &dyn Fn() -> Result<(f64, f64), String>| {
            if ask.wants(name) {
                let (trial, ms) = timed(work);
                let (measured, expected) = trial.map_err(ProbeError::Failed)?;
                out.push(
                    Reading::new(name, measured)
                        .expecting(expected)
                        .costing(ms, "essai"),
                );
            }
            Ok::<(), ProbeError>(())
        };
        add("train_speed", &|| Ok(train()?[0]))?;
        add("train_torque", &|| Ok(train()?[1]))?;
        add("five_falls", &five_falls)?;
        add("cylinder", &|| {
            Ok((jack(30_000.0, 2.0)?.thrust(3), 1e7 * PI * 0.05 * 0.05 / 4.0))
        })?;
        add("energy", &|| {
            Ok((1.0 - jack(15_000.0, 6.0)?.ledger.missing(), 1.0))
        })?;
        add("twenty_wheels", &twenty_wheels)?;
        Ok(out)
    }
}
