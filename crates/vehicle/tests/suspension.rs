//! Suspension des voitures réalistes : la caisse penche comme le veulent ses ressorts.

use se_vehicle::real::bench::{Bench, Road};
use se_vehicle::real::{PRESETS, RealCarParams};

#[test]
fn the_body_leans_as_its_springs_say() {
    for (name, _) in PRESETS {
        // Un camion sur ses lames et une voiture de course sur ses ailerons sortent de la règle.
        if matches!(name, "camion" | "piste") {
            continue;
        }
        let car = RealCarParams::preset(name).unwrap();
        let bench = Bench::new(car, Road::default());
        let lean = bench.lean(100.0);
        let g = bench.corner(100.0).lateral_g * 9.81;
        let law = (g * car.body_springs().roll).to_degrees();
        println!("{name} : {lean:?}, loi du roulis {law:.2}°");
        assert!(lean.dive > 0.5 && lean.dive < 6.0, "{name} : {lean:?}");
        assert!(lean.squat > 0.2 && lean.squat < 4.0, "{name} : {lean:?}");
        assert!(
            (lean.roll / law - 1.0).abs() < 0.35,
            "{name} : {lean:?}, {law}"
        );
    }
}

#[test]
fn a_softer_suspension_leans_more_and_still_stops() {
    let normal = RealCarParams::default();
    let (mut soft, mut firm) = (normal, normal);
    soft.stiffen(0.62);
    firm.stiffen(1.7);
    let run = |car| {
        let bench = Bench::new(car, Road::default());
        (bench.lean(100.0), bench.brake(100.0).metres)
    };
    let (n, metres) = run(normal);
    for (car, more) in [(soft, true), (firm, false)] {
        let (lean, stop) = run(car);
        assert_eq!(lean.dive > n.dive, more, "{lean:?} / {n:?}");
        assert_eq!(lean.roll > n.roll, more, "{lean:?} / {n:?}");
        assert!((stop / metres - 1.0).abs() < 0.05, "{stop} m / {metres} m");
    }
}
