//! Vol d'un vaisseau comparé aux formules : fusée de Tsiolkovski, chute, freinage par l'air,
//! échauffement, contact au sol, pilotage de science-fiction.

#![allow(clippy::unwrap_used)]

use glam::DVec3;
use se_space::{
    Air, Body, Controls, Hold, Motion, Piloting, ShipPlan, ShipState, Sky, Stage,
    balance_temperature, earth, entry_heat, lambert, on_pad, propagate, step,
};

const DT: f64 = 0.05;

fn bare() -> Body {
    Body {
        air: None,
        day: 0.0,
        ..earth()
    }
}

fn capsule() -> ShipPlan {
    let plan = ShipPlan::default();
    ShipPlan {
        stages: vec![plan.stages[2].clone()],
        ..plan
    }
}

fn floating(plan: &ShipPlan, body: &Body, altitude: f64, velocity: DVec3) -> ShipState {
    let mut s = on_pad(plan, body, (0.0, 0.0));
    s.landed = false;
    s.motion = Motion {
        position: DVec3::X * (body.radius + altitude),
        velocity,
    };
    s
}

/// Dans le vide, loin de tout : la vitesse gagnée suit `u ln(m₀ / m₁)`, étage après étage.
#[test]
fn burning_everything_gives_the_rocket_equation() {
    let far = Body {
        gravity: 1e-9,
        ..bare()
    };
    let sky = Sky::new(vec![far.clone()]).unwrap();
    let plan = ShipPlan {
        thrusters: 0.0,
        ..ShipPlan::default()
    };
    let mut s = floating(&plan, &far, 1e6, DVec3::ZERO);
    let nose = s.attitude * DVec3::Y;
    let promised = plan.delta_v(&s);
    let (mut now, mut peak) = (0.0, 0.0f64);
    for tick in 0..60_000 {
        let empty = s.fuel[s.dropped] <= 0.0;
        let controls = Controls {
            throttle: 1.0,
            separate: empty && tick % 2 == 0,
            ..Controls::default()
        };
        let r = step(&sky, &plan, &mut s, &controls, 0.0, (now, DT));
        peak = peak.max(r.felt.length());
        now += DT;
    }
    let gained = s.motion.velocity.dot(nose);
    println!(
        "Δv prévu {promised:.1}, obtenu {gained:.1} m/s, pic {:.1} g",
        peak / 9.81
    );
    assert!((gained / promised - 1.0).abs() < 1e-3);
    assert_eq!(s.dropped, 2);
    // Vide, le deuxième étage pousse 980 kN pour 12,5 t : la masse perdue compte.
    assert!((peak / (980_000.0 / 12_500.0) - 1.0).abs() < 0.02, "{peak}");
}

#[test]
fn air_brakes_down_to_the_terminal_speed_and_heats_as_computed() {
    let body = Body {
        day: 0.0,
        ..earth()
    };
    let sky = Sky::new(vec![body.clone()]).unwrap();
    let plan = capsule();
    let mut s = floating(&plan, &body, 6_000.0, DVec3::X * -50.0);
    let mut now = 0.0;
    let controls = Controls {
        hold: Hold::Up,
        ..Controls::default()
    };
    let mut last = 0.0;
    while s.motion.position.length() - body.radius > 100.0 {
        step(&sky, &plan, &mut s, &controls, 0.0, (now, DT));
        last = s.motion.velocity.length();
        now += DT;
    }
    // Équilibre : m (g + a) = ½ ρ C S v², l'air de plus en plus dense freinant de a = v² / 2H.
    let area = std::f64::consts::PI * plan.width.powi(2) / 4.0;
    let air = Air::default();
    let per_mass = 0.5 * air.density_at(100.0) * plan.blunt * area / 8_000.0;
    let exact = (9.82 / (per_mass - 0.5 / air.scale)).sqrt();
    println!("vitesse limite {last:.1} m/s, formule {exact:.1}");
    assert!((last / exact - 1.0).abs() < 0.02);

    // Flux connu et face à l'équilibre : q = ε σ (T⁴ − T₀⁴).
    let q = entry_heat(3e-4, 1.8, 7_500.0);
    assert!((q / (1.741_5e-4 * (3e-4f64 / 1.8).sqrt() * 7_500f64.powi(3)) - 1.0).abs() < 1e-12);
    let t = balance_temperature(q);
    assert!((0.85 * 5.670_374e-8 * (t.powi(4) - 290f64.powi(4)) / q - 1.0).abs() < 1e-9);
    // Trop raide, la capsule brûle et le dit.
    let mut s = floating(&plan, &body, 130_000.0, DVec3::new(-9_000.0, 0.0, -3_000.0));
    let mut now = 0.0;
    while s.destroyed.is_none() && now < 60.0 {
        step(&sky, &plan, &mut s, &controls, 0.0, (now, DT));
        now += DT;
    }
    let why = s.destroyed.unwrap();
    assert!(why.contains("limite"), "{why}");
}

#[test]
fn a_ship_stands_on_a_turning_planet_and_breaks_when_it_falls() {
    let sky = Sky::new(vec![earth()]).unwrap();
    let plan = ShipPlan::default();
    let body = &sky.bodies()[0];
    let mut s = on_pad(&plan, body, (5.2, -52.8));
    let still = Controls::default();
    for tick in 0..20 * 60 {
        step(&sky, &plan, &mut s, &still, 0.0, (f64::from(tick) * DT, DT));
    }
    // Une minute : l'équateur a tourné de 465 m/s × 60 s.
    let latitude = s.motion.position.normalize().y.asin().to_degrees();
    assert!((latitude - 5.2).abs() < 1e-9 && s.landed);
    let speed = s.motion.velocity.length();
    assert!(
        (speed - 464.6 * 5.2f64.to_radians().cos()).abs() < 1.0,
        "{speed}"
    );
    // Un moteur trop faible ne décolle pas.
    let weak = Controls {
        throttle: 0.5,
        ..Controls::default()
    };
    step(&sky, &plan, &mut s, &weak, 0.0, (60.0, DT));
    assert!(s.landed);
    for (drop, breaks) in [(1.0, false), (40.0, true)] {
        let plan = capsule();
        let mut s = on_pad(&plan, body, (0.0, 0.0));
        s.landed = false;
        s.motion.position += s.motion.position.normalize() * drop;
        for tick in 0..200 {
            step(&sky, &plan, &mut s, &still, 0.0, (f64::from(tick) * DT, DT));
        }
        assert!(s.landed);
        assert_eq!(
            s.destroyed.is_some(),
            breaks,
            "{drop} m : {:?}",
            s.destroyed
        );
    }
}

#[test]
fn it_turns_to_a_heading_and_stops_on_it() {
    let sky = Sky::new(vec![bare()]).unwrap();
    let plan = capsule();
    let mut s = floating(&plan, &sky.bodies()[0], 400_000.0, DVec3::Z * -7_670.0);
    for (hold, aim) in [(Hold::Prograde, 1.0), (Hold::Retrograde, -1.0)] {
        let controls = Controls {
            hold,
            ..Controls::default()
        };
        for tick in 0..20 * 40 {
            step(
                &sky,
                &plan,
                &mut s,
                &controls,
                0.0,
                (f64::from(tick) * DT, DT),
            );
        }
        let nose = s.attitude * DVec3::Y;
        let off = nose.angle_between(s.motion.velocity * aim).to_degrees();
        println!(
            "{hold:?} : écart {off:.3}°, rotation {:.4} rad/s",
            s.spin.length()
        );
        assert!(off < 0.5 && s.spin.length() < 0.01);
    }
}

/// Science-fiction : on va où l'on pousse, on s'arrête en lâchant, même au-dessus du sol.
#[test]
fn arcade_goes_where_you_push_and_stops() {
    let body = earth();
    let sky = Sky::new(vec![body.clone()]).unwrap();
    let plan = ShipPlan {
        piloting: Piloting::Arcade,
        ..capsule()
    };
    let mut s = on_pad(&plan, &body, (0.0, 0.0));
    let up = |s: &ShipState| s.motion.position.length() - body.radius;
    let go = Controls {
        throttle: 1.0,
        hold: Hold::Steady,
        ..Controls::default()
    };
    let mut now = 0.0;
    for _ in 0..200 {
        step(&sky, &plan, &mut s, &go, 0.0, (now, DT));
        now += DT;
    }
    assert!(up(&s) > 1_000.0, "{}", up(&s));
    let still = Controls {
        hold: Hold::Steady,
        ..Controls::default()
    };
    for _ in 0..400 {
        step(&sky, &plan, &mut s, &still, 0.0, (now, DT));
        now += DT;
    }
    let high = up(&s);
    for _ in 0..200 {
        step(&sky, &plan, &mut s, &still, 0.0, (now, DT));
        now += DT;
    }
    assert!((up(&s) - high).abs() < 0.5, "{} {high}", up(&s));
    assert_eq!(s.fuel, plan.fuelled().fuel);
}

#[test]
fn lambert_hits_the_target() {
    let mu = earth().mu();
    let start = DVec3::new(6.8e6, 0.0, 0.0);
    for (to, time) in [
        (DVec3::new(-2.0e6, 1.0e6, -7.5e6), 2_400.0),
        (DVec3::new(5.0e6, 0.0, 6.0e6), 5_000.0),
        (DVec3::new(-9.0e6, 0.5e6, -1.0e6), 3_600.0),
    ] {
        let v = lambert(mu, start, to, time, DVec3::Y).unwrap();
        let end = propagate(
            mu,
            Motion {
                position: start,
                velocity: v,
            },
            time,
        );
        assert!(
            end.position.distance(to) < 100.0,
            "{}",
            end.position.distance(to)
        );
        assert!(start.cross(v).y > 0.0, "mauvais sens");
    }
}

#[test]
fn a_wrong_plan_is_refused_with_its_reason() {
    let plan = ShipPlan {
        stages: vec![Stage {
            exhaust: 0.0,
            ..Stage::default()
        }],
        ..ShipPlan::default()
    };
    assert!(plan.validate().unwrap_err().contains("exhaust"));
    assert!(
        ShipPlan {
            stages: vec![],
            ..ShipPlan::default()
        }
        .validate()
        .is_err()
    );
    ShipPlan::default().validate().unwrap();
}
