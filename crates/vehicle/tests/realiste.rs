//! Phase 118 : les voitures réalistes face aux lois du mouvement.

#![allow(clippy::unwrap_used)]

use glam::Vec2;
use se_vehicle::controls::{BUTTON_HANDBRAKE, drive_input};
use se_vehicle::real::bench::{Bench, Road, TICK};
use se_vehicle::{
    GRAVITY, Ground, PRESETS, RealCarParams, SimpleGround, Surface, VehicleParams, VehicleState,
    initial_state, step,
};

fn car(name: &str) -> RealCarParams {
    RealCarParams::preset(name).unwrap()
}

fn bench(name: &str, surface: Surface, wet: f32) -> Bench {
    let road = Road {
        surface,
        wet,
        snow: 0.0,
    };
    Bench::new(car(name), road)
}

fn near(measured: f32, law: f32, part: f32, what: &str) {
    assert!(
        (measured - law).abs() <= part * law.abs(),
        "{what} : {measured} mesuré, {law} attendu"
    );
}

#[test]
fn braking_follows_the_law_on_every_road() {
    let dry = bench("berline", Surface::Asphalt, 0.0);
    assert!((dry.grip() - 1.0).abs() < 1e-6);
    // De 100 km/h, adhérence 1 : 39,3 m.
    near(dry.brake(100.0).metres, 39.3, 0.1, "arrêt sur le sec");
    for (surface, wet) in [
        (Surface::Asphalt, 0.0),
        (Surface::Asphalt, 0.6),
        (Surface::Gravel, 0.0),
        (Surface::Snow, 0.0),
    ] {
        let b = bench("berline", surface, wet);
        let run = b.brake(100.0);
        near(run.metres, b.ideal_stop(100.0), 0.1, surface.name());
        // Toute la courbe, et pas seulement la fin : v² = v0² − 2 µ g d.
        for [_, metres, kmh] in &run.curve {
            let lost = (100.0f32 / 3.6).powi(2) - (kmh / 3.6).powi(2);
            let law = lost / (2.0 * b.grip() * GRAVITY);
            assert!(
                (metres - law).abs() < 0.1 * b.ideal_stop(100.0),
                "{} à {kmh} km/h : {metres} m, {law} attendus",
                surface.name()
            );
        }
    }
    let snow = bench("berline", Surface::Snow, 0.0).brake(100.0).metres;
    assert!(snow > 100.0, "sur la neige : {snow} m");
}

#[test]
fn cornering_follows_the_law() {
    for name in ["berline", "citadine", "muscle", "electrique"] {
        let b = bench(name, Surface::Asphalt, 0.0);
        for kmh in [60.0, 80.0, 100.0, 120.0] {
            let turn = b.corner(kmh);
            near(
                turn.lateral_g,
                b.ideal_corner(),
                0.1,
                &format!("{name} à {kmh} km/h"),
            );
        }
    }
}

/// Loin de la limite, la voiture tourne comme le modèle bicyclette : lacet = v δ / L.
#[test]
fn gentle_steering_follows_the_bicycle_model() {
    for kmh in [30.0, 50.0, 80.0] {
        let steer = 0.012;
        let params = RealCarParams {
            max_steer: steer,
            steer_help: 0.0,
            stability_control: 0.0,
            toe_front: 0.0,
            toe_rear: 0.0,
            ..car("berline")
        };
        let mut s = Bench::new(params, Road::default()).rolling(kmh);
        let wrapped = VehicleParams::RealCar(params);
        for _ in 0..60 {
            let throttle = i8::from(s.speed * 3.6 < kmh);
            let input = drive_input(throttle, -1, 0);
            s = step(&wrapped, &s, input, &SimpleGround::flat(), TICK);
        }
        let law = s.speed * steer / params.wheelbase;
        near(s.yaw_rate, law, 0.1, &format!("lacet à {kmh} km/h"));
    }
}

#[test]
fn ten_stops_in_a_row_heat_the_brakes_and_lengthen_the_stop() {
    let stops = bench("berline", Surface::Asphalt, 0.0).repeated_stops(100.0, 10);
    let (first, last) = (stops[0], stops[9]);
    assert!(last.disc > first.disc + 200.0, "{first:?} {last:?}");
    assert!(last.metres > first.metres * 1.1, "{first:?} {last:?}");
    assert!(last.brakes < 0.8, "{last:?}");
    // De plus gros disques tiennent mieux.
    let mut better = bench("berline", Surface::Asphalt, 0.0);
    better.params.disc_front = 11.0;
    better.params.brake_fade_temp = 450.0;
    let last = better.repeated_stops(100.0, 10)[9];
    assert!(last.metres < first.metres * 1.05, "{last:?}");
}

#[test]
fn weather_tyres_and_wear_change_the_grip() {
    let stop = |b: &Bench| b.brake(90.0).metres;
    let dry = bench("berline", Surface::Asphalt, 0.0);
    let wet = bench("berline", Surface::Asphalt, 1.0);
    assert!(stop(&wet) > 1.25 * stop(&dry));
    let summer = bench("berline", Surface::Snow, 0.0);
    let mut winter = summer.clone();
    winter.params.tyre_winter = 1.0;
    assert!(stop(&winter) < 0.85 * stop(&summer));
    let mut flat = dry.clone();
    flat.params.tyre_pressure = 0.8;
    assert!(stop(&flat) > 1.05 * stop(&dry));
}

fn settle(params: &VehicleParams, ground: &dyn Ground, yaw: f32) -> (VehicleState, VehicleState) {
    let mut s = initial_state(params, ground, Vec2::new(3.0, 4.0), None, yaw);
    let still = drive_input(0, 0, 0);
    for _ in 0..60 {
        s = step(params, &s, still, ground, TICK);
    }
    let before = s;
    for _ in 0..400 {
        s = step(params, &s, still, ground, TICK);
    }
    (before, s)
}

#[test]
fn every_car_rests_still_on_flat_ground_and_on_a_slope() {
    let hills = SimpleGround::flat().with_hills(3.0, 120.0);
    for (name, _) in PRESETS {
        let params = VehicleParams::RealCar(car(name));
        for ground in [&SimpleGround::flat(), &hills] {
            let (before, after) = settle(&params, ground, 0.4);
            let moved = (after.position - before.position).length();
            assert!(moved < 0.02, "{name} glisse de {moved} m : {after:?}");
            assert!((after.pitch - before.pitch).abs() < 0.01, "{name}");
            assert!(after.velocity.length() < 0.05, "{name}");
        }
    }
}

#[test]
fn every_car_drives_over_hills_without_breaking() {
    let ground = SimpleGround::flat().with_hills(4.0, 90.0);
    for (name, _) in PRESETS {
        let params = VehicleParams::RealCar(car(name));
        let mut s = initial_state(&params, &ground, Vec2::ZERO, None, 0.0);
        let mut far = 0.0f32;
        for tick in 0..1200u32 {
            let steer = [0, 1, 0, -1][(tick / 25 % 4) as usize];
            let throttle = if tick % 200 < 160 { 1 } else { -1 };
            let brake = if tick % 330 < 10 { BUTTON_HANDBRAKE } else { 0 };
            s = step(
                &params,
                &s,
                drive_input(throttle, steer, brake),
                &ground,
                TICK,
            );
            assert!(s.position.is_finite() && s.velocity.is_finite(), "{name}");
            let up = s.position.y - ground.height(s.position.x, s.position.z);
            assert!((-0.5..15.0).contains(&up), "{name} à {up} m du sol");
            assert!(s.velocity.length() < 90.0, "{name}");
            far = far.max(s.position.length());
        }
        assert!(far > 50.0, "{name} n'a pas avancé : {far} m");
    }
}

#[test]
fn a_car_on_its_roof_can_be_turned_back() {
    for (name, _) in PRESETS {
        let params = VehicleParams::RealCar(car(name));
        let ground = SimpleGround::flat();
        let mut s = initial_state(&params, &ground, Vec2::ZERO, None, 0.0);
        s.roll = 3.1;
        s.position.y += 1.0;
        for _ in 0..60 {
            s = step(&params, &s, drive_input(0, 0, 0), &ground, TICK);
        }
        assert!(s.roll.abs() > 1.2, "{name} reste sur le toit : {}", s.roll);
        assert!(s.position.y > 0.2, "{name} : {}", s.position.y);
        for _ in 0..100 {
            let steer = i8::from(s.roll.abs() > 0.8);
            s = step(&params, &s, drive_input(0, steer, 0), &ground, TICK);
        }
        assert!(s.roll.abs() < 0.3, "{name} : {}", s.roll);
    }
}

/// Du réaliste à l'arcade : chaque cran se conduit, et le mélange change la conduite.
#[test]
fn arcade_blends_from_real_to_easy() {
    let mut angles = Vec::new();
    for arcade in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let p = RealCarParams {
            arcade,
            ..car("berline")
        };
        let b = Bench::new(p, Road::default());
        let run = b.accelerate(100.0);
        assert!(run.seconds.is_some_and(|s| s < 15.0), "{arcade} : {run:?}");
        let turn = b.corner(80.0);
        assert!(turn.lateral_g > 0.6, "{arcade} : {turn:?}");
        // La carrosserie penche de moins en moins.
        let mut s = b.rolling(80.0);
        for _ in 0..30 {
            s = step(
                &VehicleParams::RealCar(p),
                &s,
                drive_input(0, 1, 0),
                &SimpleGround::flat(),
                TICK,
            );
        }
        angles.push(s.roll.abs());
    }
    assert!(
        angles[0] > 0.02 && angles[4] < 0.25 * angles[0],
        "{angles:?}"
    );
}

/// Même départ, mêmes entrées : même résultat au bit près, y compris après un envoi.
#[test]
fn prediction_is_bit_exact() {
    let ground = SimpleGround::flat().with_hills(2.0, 60.0);
    let params = VehicleParams::RealCar(car("rallye"));
    let mut server = initial_state(&params, &ground, Vec2::ZERO, None, 0.7);
    let mut client = server;
    for tick in 0..400u32 {
        let input = drive_input(
            if tick % 90 < 70 { 1 } else { -1 },
            [1, 0, -1][(tick / 30 % 3) as usize],
            0,
        );
        server = step(&params, &server, input, &ground, TICK);
        client = step(&params, &client, input, &ground, TICK);
        if tick % 7 == 0 {
            client = VehicleState::decode(&server.encode()).unwrap();
        }
        assert_eq!(client, server, "tick {tick}");
    }
}

/// Dégâts : une voiture accidentée est plus lente et tire d'un côté ; un pneu éclaté aussi.
#[test]
fn damage_changes_the_driving() {
    let params = VehicleParams::RealCar(car("berline"));
    let drive = |damage: [f32; 4], burst: u8| {
        let ground = SimpleGround::flat();
        let mut s = initial_state(&params, &ground, Vec2::ZERO, None, 0.0);
        s.car.damage = damage;
        s.car.burst = burst;
        for _ in 0..200 {
            s = step(&params, &s, drive_input(1, 0, 0), &ground, TICK);
        }
        s
    };
    let new = drive([0.0; 4], 0);
    assert!(new.position.x.abs() < 0.3);
    let crushed = drive([1.0, 0.0, 0.0, 0.0], 0);
    assert!(crushed.speed < 0.7 * new.speed);
    let bent = drive([0.0, 0.0, 0.8, 0.0], 0);
    assert!(bent.position.x.abs() > 3.0, "{}", bent.position.x);
    let flat = drive([0.0; 4], 0b0001);
    assert!(flat.position.x.abs() > 1.0, "{}", flat.position.x);
}

/// Pneu crevé : il se vide peu à peu, la voiture tire de son côté et finit par éclater le pneu
/// ou rouler sur la jante.
#[test]
fn a_puncture_slowly_changes_the_handling() {
    let params = VehicleParams::RealCar(car("berline"));
    let drive = |wheel: usize, hole: u8, ticks: u32| {
        let ground = SimpleGround::flat();
        let mut s = initial_state(&params, &ground, Vec2::ZERO, None, 0.0);
        s.car.tyre_hole[wheel] = hole;
        for _ in 0..ticks {
            s = step(&params, &s, drive_input(1, 0, 0), &ground, TICK);
        }
        s
    };
    let new = drive(0, 0, 400);
    assert_eq!(new.car.tyre_air, [1.0; 4]);
    let left = drive(0, 60, 400);
    let right = drive(1, 60, 400);
    println!(
        "droit : {} ; gauche : {} ; droite : {} ; air {:?}",
        new.position.x, left.position.x, right.position.x, left.car.tyre_air
    );
    assert!(left.car.tyre_air[0] < 0.5 && left.car.tyre_air[1] == 1.0);
    assert!(new.position.x.abs() < 0.5);
    assert!(left.position.x < -2.0 && right.position.x > 2.0);
    // Au début de la fuite, presque rien ne change.
    assert!(drive(0, 60, 20).position.x.abs() < 0.2);
}

/// Tourner le volant redresse une voiture couchée, mais ne la fait pas voler.
#[test]
fn steering_rights_a_car_on_the_ground_and_never_in_the_air() {
    let params = VehicleParams::RealCar(car("berline"));
    let run = |height: f32, pitch: f32, seconds: f32| {
        let mut s = initial_state(&params, &SimpleGround::flat(), Vec2::ZERO, None, 0.0);
        s.position.y = height;
        s.pitch = pitch;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        for _ in 0..(seconds / TICK) as u32 {
            s = step(
                &params,
                &s,
                drive_input(0, 1, 0),
                &SimpleGround::flat(),
                TICK,
            );
        }
        s
    };
    let falling = run(30.0, 1.45, 1.5);
    assert!(falling.position.y < 25.0, "{falling:?}");
    let standing = run(2.4, 1.45, 5.0);
    assert!(
        standing.pitch.abs() < 0.3 && standing.roll.abs() < 0.3,
        "{standing:?}"
    );
    assert!(standing.position.y < 1.5, "{standing:?}");
}
