//! Phase 207 : la voiture entière sur ses pneus mesurés.

#![allow(clippy::unwrap_used)]

use se_vehicle::controls::{BUTTON_HANDBRAKE, drive_input};
use se_vehicle::real::bench::{Bench, Road, TICK};
use se_vehicle::{
    PRESETS, RealCarParams, SimpleGround, Surface, VehicleParams, VehicleState, step,
};

const DRY: Road = Road {
    surface: Surface::Asphalt,
    wet: 0.0,
    snow: 0.0,
};

fn measured(name: &str) -> RealCarParams {
    RealCarParams {
        tyre_measured: 1.0,
        ..RealCarParams::preset(name).unwrap()
    }
}

fn drive(p: &RealCarParams, s: &VehicleState, throttle: i8, buttons: u8) -> VehicleState {
    let input = drive_input(throttle, 0, buttons);
    let ground = SimpleGround::flat().with_surface(Surface::Asphalt);
    step(&VehicleParams::RealCar(*p), s, input, &ground, TICK)
}

#[test]
fn every_catalogue_car_drives_on_measured_tyres() {
    for (name, _) in PRESETS {
        let Ok(p) = RealCarParams::preset(name) else {
            continue;
        };
        let p = RealCarParams {
            tyre_measured: 1.0,
            ..p
        };
        let b = Bench::new(p, DRY);
        let old = Bench::new(
            RealCarParams {
                tyre_measured: 0.0,
                ..p
            },
            DRY,
        );
        let (stop, before) = (b.brake(80.0), old.brake(80.0));
        println!(
            "{name:12} arrêt {:.1} m ({:.1}), virage {:.2} g ({:.2}), 0-80 {:?} s ({:?})",
            stop.metres,
            before.metres,
            b.corner(70.0).lateral_g,
            old.corner(70.0).lateral_g,
            b.accelerate(80.0).seconds,
            old.accelerate(80.0).seconds,
        );
        assert!(stop.seconds.is_some(), "{name}");
        let ratio = stop.metres / before.metres;
        assert!((0.8..1.35).contains(&ratio), "{name} : {ratio}");
    }
}

#[test]
fn a_cold_tyre_stops_later_than_a_warm_one() {
    let p = measured("berline");
    let b = Bench::new(p, DRY);
    let stop = |skin: f32| {
        let mut s = b.rolling(100.0);
        s.car.tyre_temp = [skin; 4];
        let from = s.position;
        while s.speed > 0.3 {
            s = drive(&p, &s, -1, 0);
        }
        (s.position - from).length()
    };
    let (cold, warm) = (stop(5.0), stop(85.0));
    println!("arrêt froid {cold} m, chaud {warm} m");
    assert!(cold > warm + 2.0 && cold < 52.0, "{cold} contre {warm}");
}

#[test]
fn driving_wears_microns_and_locking_leaves_a_flat_spot() {
    let p = measured("berline");
    let mut s = Bench::new(p, DRY).rolling(70.0);
    for tick in 0..1200 {
        s = drive(
            &p,
            &s,
            i8::from(s.speed < 19.0 + f32::from(tick % 400 < 200)),
            0,
        );
    }
    let lost = s.car.rubber.lost_mm(0);
    assert!(lost[1] > 0.0 && lost[1] < 0.01, "{lost:?}");
    assert_eq!(s.car.rubber.flat_mm(2), 0.0);
    while s.speed > 0.5 {
        s = drive(&p, &s, 0, BUTTON_HANDBRAKE);
    }
    let r = &s.car.rubber;
    println!("méplat {} mm, sculpture {:?}", r.flat_mm(2), r.lost_mm(2));
    assert!(
        r.flat_mm(2) > 0.02 && r.flat_mm(2) < 2.0,
        "{}",
        r.flat_mm(2)
    );
    assert!(r.flat_mm(2) > 5.0 * r.lost_mm(2)[1]);
    assert_eq!(r.flat_mm(0), 0.0);
    // Il cogne à chaque tour, et ne s'en va pas.
    assert!(r.shake(2, 50.0).1 > 7.0);
}

#[test]
fn a_flat_tyre_shreds_then_the_car_rides_on_its_rim() {
    let p = measured("berline");
    let mut s = Bench::new(p, DRY).rolling(80.0);
    s.car.burst = 1;
    let mut seconds = 0.0;
    while !s.car.rubber.on_rim(0) {
        s = drive(&p, &s, i8::from(s.speed < 22.0), 0);
        seconds += TICK;
        assert!(seconds < 1200.0, "cœur à {} °C", s.car.rubber.core[0]);
    }
    println!("jante nue après {seconds} s");
    assert!(seconds > 30.0);
    let kept = VehicleState::decode(&s.encode()).unwrap();
    assert!(kept.car.rubber.on_rim(0));
}

/// Le client rejoue le serveur : mêmes octets, même suite.
#[test]
fn the_state_sent_replays_exactly() {
    let p = measured("sportive");
    let mut a = Bench::new(p, DRY).rolling(90.0);
    a.car.rubber.ambient = 7.5;
    for _ in 0..40 {
        a = drive(&p, &a, 1, 0);
    }
    let mut b = VehicleState::decode(&a.encode()).unwrap();
    for k in 0..200 {
        let (throttle, buttons) = if k > 120 {
            (-1, 0)
        } else {
            (1, BUTTON_HANDBRAKE)
        };
        a = drive(&p, &a, throttle, buttons);
        b = drive(&p, &b, throttle, buttons);
    }
    assert_eq!(a.encode(), b.encode());
}
