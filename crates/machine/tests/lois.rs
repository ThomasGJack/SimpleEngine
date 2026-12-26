//! Les chiffres promis par la phase 209, un par un, sur des machines sans décor.
#![allow(clippy::unwrap_used)]

use std::f64::consts::TAU;

use se_ecs::{EntityId, LinkKind, MachinePart, PartKind, ToolKind};
use se_machine::build::Loose;
use se_machine::laws::{self, G};
use se_machine::{Feed, Machine, Piece, Plant};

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

fn generator(watts: f32, rpm: f32) -> PartKind {
    PartKind::Tool {
        kind: ToolKind::Generator,
        radius: 0.2,
        watts,
        rpm,
        load: 1.0,
    }
}

/// Pièces numérotées à partir de 1, chacune liée à la précédente.
fn chain(parts: &[(PartKind, LinkKind)]) -> Vec<Piece> {
    (parts.iter().enumerate())
        .map(|(i, (part, by))| {
            let mut spec = MachinePart::new(part.clone());
            if i > 0 {
                spec = spec.linked(EntityId(i as u64), *by);
            }
            Piece::new(i as u64 + 1, spec)
        })
        .collect()
}

fn one(pieces: Vec<Piece>) -> Machine {
    let mut plant = Plant::build(pieces, &Loose::new());
    assert!(plant.faults.is_empty(), "{:?}", plant.faults);
    assert_eq!(plant.machines.len(), 1);
    plant.machines.remove(0)
}

fn run(m: &mut Machine, seconds: f64) {
    for _ in 0..(seconds / H) as usize {
        m.step(H);
    }
}

#[test]
fn twelve_thirty_six_sixty_divides_speed_by_five() {
    use LinkKind::{Mesh, Shaft};
    let mut m = one(chain(&[
        (motor(3000.0, 1500.0), Shaft),
        (gear(12), Shaft),
        (gear(36), Mesh),
        (gear(60), Mesh),
        (generator(3000.0, 300.0), Shaft),
    ]));
    run(&mut m, 20.0);
    assert!((m.speed(1) / m.speed(3) - 5.0).abs() < 1e-9);
    let kept = laws::mesh(12, 36, false) * laws::mesh(36, 60, false);
    let gain = m.effort(4) / m.effort(0);
    println!("pertes : {:.3} %, couple x{gain:.4}", 100.0 * (1.0 - kept));
    assert!((gain / (5.0 * kept) - 1.0).abs() < 0.01, "{gain} {kept}");
    assert!((0.95..0.999).contains(&kept));
    assert!(m.ledger.missing().abs() < 0.01, "{:?}", m.ledger);
}

#[test]
fn five_falls_and_seven_sheaves_pull_two_tons_seven() {
    // Le treuil remonte lentement 10 tonnes.
    let drum = PartKind::Drum {
        radius: 0.2,
        width: 0.6,
        rope: None,
        lines: 5,
        sheaves: 7,
        sheave_loss: 0.05,
    };
    let mut m = one(chain(&[
        (motor(30_000.0, 30.0), LinkKind::Shaft),
        (drum, LinkKind::Shaft),
    ]));
    let drum = 1;
    m.feed(
        drum,
        Feed {
            load: 10_000.0 * G,
            mass: 10_000.0,
            ..Feed::default()
        },
    );
    run(&mut m, 10.0);
    let tons = m.effort(0) / 0.2 / G / 1000.0;
    println!("traction au treuil : {tons:.3} t");
    assert!(m.speed(0) > 0.0);
    assert!((tons / 2.7 - 1.0).abs() < 0.02, "{tons}");
    assert!(m.ledger.missing().abs() < 0.01, "{:?}", m.ledger);
}

fn jack(load: f64, open: f32) -> Machine {
    let mut pieces = chain(&[
        (motor(4000.0, 1500.0), LinkKind::Shaft),
        (
            PartKind::Pump {
                displacement: 10.0,
                max_bar: 100.0,
            },
            LinkKind::Shaft,
        ),
        (PartKind::Valve { open, check: true }, LinkKind::Hose),
        (
            PartKind::Cylinder {
                bore: 0.05,
                rod: 0.028,
                stroke: 0.4,
                leak: 0.0,
            },
            LinkKind::Hose,
        ),
    ]);
    pieces[3].state.store = 0.0;
    let mut m = one(pieces);
    m.feed(
        3,
        Feed {
            load,
            mass: load.abs() / G,
            ..Feed::default()
        },
    );
    m
}

#[test]
fn a_fifty_millimetre_jack_pushes_two_tons() {
    // Trop lourd : la soupape s'ouvre à 100 bar, et le vérin pousse tout ce qu'il peut.
    let mut m = jack(30_000.0, 1.0);
    run(&mut m, 2.0);
    let force = m.thrust(3);
    println!("{force:.0} N à {:?}", m.oil(3));
    assert!((force / 19_635.0 - 1.0).abs() < 0.02, "{force}");
    assert!(m.oil(3).unwrap()[2] > 1.0, "la soupape devrait s'ouvrir");
    assert!(m.place(3) < 1e-3);
    // Plus léger, il monte à la vitesse que donne le débit.
    let mut m = jack(15_000.0, 1.0);
    run(&mut m, 1.0);
    let flow = 10e-6 * m.speed(1) / TAU;
    assert!(
        (m.speed(3) / (flow / 1.9635e-3) - 1.0).abs() < 0.06,
        "{}",
        m.speed(3)
    );
    run(&mut m, 5.0);
    assert!((m.place(3) - 0.4).abs() < 1e-5, "{}", m.place(3));
    assert!(m.ledger.missing().abs() < 0.01, "{:?}", m.ledger);
}

#[test]
fn a_closed_valve_holds_and_an_open_one_lowers_gently() {
    let mut m = jack(15_000.0, 1.0);
    run(&mut m, 1.0);
    let up = m.place(3);
    assert!(m.tune(
        2,
        &PartKind::Valve {
            open: 0.0,
            check: true
        }
    ));
    run(&mut m, 20.0);
    assert!((m.place(3) - up).abs() < 0.02, "{} {up}", m.place(3));
    assert!(m.tune(
        2,
        &PartKind::Valve {
            open: -1.0,
            check: true
        }
    ));
    m.step(H);
    m.step(H);
    // La charge pousse vers le bas : elle descend au débit de la pompe, sans tomber.
    assert!(m.speed(3) < 0.0 && m.speed(3) > -0.25, "{}", m.speed(3));
    run(&mut m, 10.0);
    assert!(m.place(3).abs() < 1e-5);
    assert!(m.ledger.missing().abs() < 0.01, "{:?}", m.ledger);
}

#[test]
fn a_belt_slips_and_a_brake_stops() {
    let wheel = |radius| PartKind::Wheel {
        radius,
        width: 0.004,
    };
    let mut m = one(chain(&[
        (motor(2000.0, 1500.0), LinkKind::Shaft),
        (wheel(0.05), LinkKind::Shaft),
        (wheel(0.1), LinkKind::Belt),
        (
            PartKind::Brake {
                radius: 0.1,
                torque: 50.0,
                on: 0.0,
            },
            LinkKind::Shaft,
        ),
    ]));
    run(&mut m, 5.0);
    assert!((m.speed(1) / m.speed(2) - 2.0).abs() < 1e-3);
    assert!(m.tune(
        3,
        &PartKind::Brake {
            radius: 0.1,
            torque: 50.0,
            on: 1.0
        }
    ));
    run(&mut m, 3.0);
    // La courroie patine sur la poulie arrêtée.
    assert!(m.speed(2).abs() < 1e-6 && m.speed(1) > 100.0);
    let why = m.why();
    println!("{why}");
    assert!(why.contains("patine") || why.contains("serré"));
    assert!(m.ledger.missing().abs() < 0.01, "{:?}", m.ledger);
}

#[test]
fn a_crank_saw_keeps_the_books() {
    let mut m = one(chain(&[
        (motor(1500.0, 120.0), LinkKind::Shaft),
        (
            PartKind::Flywheel {
                radius: 0.4,
                width: 0.06,
            },
            LinkKind::Shaft,
        ),
        (
            PartKind::Crank {
                radius: 0.2,
                rod: 1.0,
            },
            LinkKind::Shaft,
        ),
        (
            PartKind::Slider {
                stroke: 0.4,
                mass: 20.0,
            },
            LinkKind::Rod,
        ),
        (
            PartKind::Tool {
                kind: ToolKind::Saw,
                radius: 0.4,
                watts: 1000.0,
                rpm: 120.0,
                load: 1.0,
            },
            LinkKind::Shaft,
        ),
    ]));
    run(&mut m, 30.0);
    let rpm = m.speed(0) * 60.0 / TAU;
    println!("{rpm} tr/min, {:?} W, {:?}", m.watts, m.ledger);
    assert!((110.0..130.0).contains(&rpm));
    assert!(m.place(3).abs() <= 0.21);
    assert!((m.watts[1] / 1000.0 - 1.0).abs() < 0.1, "{:?}", m.watts);
    assert!(m.ledger.missing().abs() < 0.01, "{:?}", m.ledger);
}

#[test]
fn a_shallow_worm_holds_its_load() {
    let mut pieces = chain(&[
        (motor(500.0, 1500.0), LinkKind::Shaft),
        (
            PartKind::Worm {
                starts: 1,
                module: 0.005,
                radius: 0.05,
            },
            LinkKind::Shaft,
        ),
        (gear(40), LinkKind::Mesh),
    ]);
    pieces[2].spec.part = PartKind::Gear {
        teeth: 40,
        module: 0.005,
        width: 0.04,
        bevel: 0.0,
        ring: false,
    };
    let mut m = one(pieces);
    m.feed(
        2,
        Feed {
            load: 30.0,
            ..Feed::default()
        },
    );
    run(&mut m, 5.0);
    assert!((m.speed(0) / m.speed(2) - 40.0).abs() < 1e-6 && m.speed(2) > 0.0);
    // Moteur coupé, la charge ne redescend pas.
    assert!(m.tune(
        0,
        &PartKind::Motor {
            watts: 500.0,
            rpm: 1500.0,
            on: 0.0
        }
    ));
    run(&mut m, 5.0);
    assert!(m.speed(2).abs() < 1e-9 && m.asleep(), "{}", m.speed(2));
    assert!(m.ledger.missing().abs() < 0.01, "{:?}", m.ledger);
}

#[test]
fn three_wheels_in_a_ring_block_and_say_why() {
    let mut pieces = chain(&[
        (gear(20), LinkKind::Mesh),
        (gear(20), LinkKind::Mesh),
        (gear(20), LinkKind::Mesh),
    ]);
    pieces[2].spec = pieces[2].spec.clone().linked(EntityId(1), LinkKind::Mesh);
    let plant = Plant::build(pieces, &Loose::new());
    assert_eq!(plant.faults.len(), 1, "{:?}", plant.faults);
    assert!(
        plant.faults[0]
            .text
            .contains("tournent dans le même sens et se bloquent"),
        "{}",
        plant.faults[0].text
    );
}

#[test]
fn too_much_torque_strips_the_teeth() {
    // Un moteur de 200 kW sur des dents de 5 mm de large.
    let thin = |teeth| PartKind::Gear {
        teeth,
        module: 0.004,
        width: 0.005,
        bevel: 0.0,
        ring: false,
    };
    let pieces = chain(&[
        (motor(200_000.0, 1500.0), LinkKind::Shaft),
        (thin(12), LinkKind::Shaft),
        (thin(60), LinkKind::Mesh),
        (generator(200_000.0, 300.0), LinkKind::Shaft),
    ]);
    let mut loose = Loose::new();
    let mut m = one(pieces.clone());
    m.step(H);
    assert!(
        m.verdict(&mut loose).is_empty() && loose.len() == 1,
        "{:?}",
        m.events
    );
    let mut plant = Plant::build(pieces, &loose);
    let m = &mut plant.machines[0];
    let mut broken = Vec::new();
    for _ in 0..200 {
        m.step(H);
        broken = m.verdict(&mut loose);
        if !broken.is_empty() {
            break;
        }
    }
    assert_eq!(broken, vec![EntityId(2)]);
}

#[test]
fn a_heavier_cut_is_named() {
    let saw = |load| PartKind::Tool {
        kind: ToolKind::Saw,
        radius: 0.4,
        watts: 1500.0,
        rpm: 100.0,
        load,
    };
    let wheel = PartKind::WaterWheel {
        radius: 2.0,
        width: 1.0,
        flow: Some(0.1),
    };
    let mut m = one(chain(&[
        (wheel, LinkKind::Shaft),
        (gear(90), LinkKind::Shaft),
        (gear(10), LinkKind::Mesh),
        (saw(1.0), LinkKind::Shaft),
    ]));
    run(&mut m, 60.0);
    println!("{}", m.why());
    assert!(m.speed(0) > 0.3);
    assert!(m.tune(3, &saw(1.8)));
    run(&mut m, 20.0);
    let why = m.why();
    println!("{why}");
    assert!(why.contains("scie 4 résiste davantage"), "{why}");
}
