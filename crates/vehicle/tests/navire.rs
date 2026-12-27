//! Navires face aux essais réels (phase 208).

#![allow(clippy::unwrap_used)]

use se_vehicle::machine::reference::{Comparison, Subject};
use se_vehicle::machine::sea_trials::Basin;
use se_vehicle::workshop::example;

/// Pétrolier KVLCC2, giration à 35° : essais en bassin de Hiroshima, moyenne des deux bords.
const ADVANCE: f32 = (3.08 + 2.97) / 2.0;
const DIAMETER: f32 = (3.25 + 3.10) / 2.0;

#[test]
fn the_kvlcc2_turns_like_its_model_in_the_tank() {
    let tanker = example("petrolier")
        .unwrap()
        .scaled(1.0 / (110.0 * 110.0 * 110.0))
        .assemble()
        .unwrap();
    // 15,5 nœuds à l'échelle de la maquette, qui tourne sa barre à 15,8° par seconde.
    let mut basin = Basin::new(&tanker, 0.76).unwrap();
    basin.rate = 15.8f32.to_radians();
    println!("vitesse {} gaz {}", basin.speed, basin.gas);
    let turn = basin.turning(35f32.to_radians());
    let zigzag = basin.zigzag(10f32.to_radians());
    let stop = basin.stopping();
    println!(
        "avance {} diamètre {} vitesse {} gîte {} ; dépassements {:?} ; arrêt {stop}",
        turn.advance, turn.diameter, turn.speed_left, turn.heel, zigzag.overshoots
    );
    assert!((turn.advance / ADVANCE - 1.0).abs() < 0.1);
    assert!((turn.diameter / DIAMETER - 1.0).abs() < 0.1);
}

#[test]
fn a_cargo_ship_meets_the_maritime_rules() {
    let cargo = example("cargo").unwrap().assemble().unwrap();
    let basin = Basin::new(&cargo, 7.2).unwrap();
    println!("vitesse {} gaz {}", basin.speed, basin.gas);
    let turn = basin.turning(35f32.to_radians());
    let zigzag = basin.zigzag(10f32.to_radians());
    let stop = basin.stopping();
    println!(
        "avance {} diamètre {} vitesse {} gîte {} ; dépassements {:?} ; arrêt {stop}",
        turn.advance, turn.diameter, turn.speed_left, turn.heel, zigzag.overshoots
    );
    // Résolution MSC.137(76).
    assert!(turn.advance < 4.5 && turn.diameter < 5.0);
    assert!(zigzag.overshoots[0] < 15.0 && stop < 15.0);
}

#[test]
fn a_trainer_flies_like_its_manual() {
    let built = example("avion-ecole").unwrap().assemble().unwrap();
    println!(
        "{} kg, traînée {:?}, centre {:?}",
        built.mass(),
        match &built.core {
            se_vehicle::machine::Core::Machine(m) => m.drag_area(),
            se_vehicle::machine::Core::Car(_) => 0.0,
        },
        built.center()
    );
    judge(Subject::Light);
}

fn judge(subject: Subject) {
    let mut out = Comparison::default();
    subject.compare(&mut out).unwrap();
    for l in &out.lines {
        println!(
            "{} : {:.2} pour {:.2} {} (écart permis {:.2})",
            l.name, l.measured, l.expected, l.unit, l.allowed
        );
    }
    assert!(out.ok());
}

/// Vitesses du certificat de jauge d'un Finngulf 28.
#[test]
fn a_yacht_keeps_the_speeds_of_its_rating() {
    judge(Subject::Yacht);
}
