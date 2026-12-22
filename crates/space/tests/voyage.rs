//! Critère de la phase, sans moteur de jeu : une fusée décolle, s'amarre à une station à 400 km
//! et revient se poser, en continu.

#![allow(clippy::unwrap_used)]

use glam::DVec3;
use se_space::homing::{on_ground, overhead};
use se_space::pilot::{latches, longest_step, port};
use se_space::{
    Goal, Orbit, Phase, Pilot, Piloting, ShipPlan, ShipState, Sky, Stage, Target, earth, on_pad,
    step,
};

fn station() -> ShipPlan {
    ShipPlan {
        stages: vec![Stage {
            mass: 100_000.0,
            fuel: 0.0,
            thrust: 0.0,
            length: 30.0,
            ..Stage::default()
        }],
        ..ShipPlan::default()
    }
}

#[test]
fn launch_dock_and_come_back() {
    round_trip(&ShipPlan::default(), 100.0);
}

/// Même voyage pour la navette de science-fiction, confiée à l'ordinateur de bord.
#[test]
fn the_easy_shuttle_makes_the_trip_too() {
    let plan = ShipPlan {
        stages: vec![Stage {
            mass: 30_000.0,
            fuel: 8_000.0,
            thrust: 900_000.0,
            exhaust: 3_100.0,
            length: 12.0,
        }],
        width: 8.0,
        piloting: Piloting::Arcade,
        turning: 60.0,
        ..ShipPlan::default()
    };
    // Son moteur puissant freine très bas : moins de temps pour rattraper l'écart.
    round_trip(&plan, 200.0);
}

fn round_trip(plan: &ShipPlan, near: f64) {
    let sky = Sky::new(vec![earth()]).unwrap();
    let body = &sky.bodies()[0];
    let base = station();
    let mut ship = on_pad(plan, body, (0.0, 0.0));
    let pad = ship.motion.position;
    let mut hub = ShipState {
        body: "Terre".into(),
        ..base.fuelled()
    };
    hub.motion = Orbit {
        mean_anomaly: 40.0,
        ..Orbit::circular(body.radius + 400_000.0, 0.0)
    }
    .at(body.mu(), 0.0);
    let mut pilot = Pilot::new(Goal::Dock { target: 2 });
    let mut now = 0.0;
    let mut phase = pilot.phase;
    let (mut hottest, mut strongest) = (0.0f64, 0.0f64);
    let docked = loop {
        let dt = longest_step(&pilot, now);
        let (at, facing) = port(&base, &hub);
        let target = Target {
            motion: hub.motion,
            port: at,
            facing,
        };
        let controls = pilot.fly(&sky, plan, &ship, Some(&target), 0.0, (now, dt));
        let before = ship.motion;
        let r = step(&sky, plan, &mut ship, &controls, 0.0, (now, dt));
        // Sans saut : jamais plus loin que la vitesse ne le permet (et le largage d'un étage).
        let jump = ship.motion.position.distance(before.position) - before.velocity.length() * dt;
        assert!(jump < 25.0, "saut de {jump} m");
        step(
            &sky,
            &base,
            &mut hub,
            &se_space::Controls::default(),
            0.0,
            (now, dt),
        );
        now += dt;
        strongest = strongest.max(r.felt.length());
        assert!(
            ship.destroyed.is_none(),
            "{:?} à {now:.0} s",
            ship.destroyed
        );
        if std::mem::discriminant(&phase) != std::mem::discriminant(&pilot.phase) {
            phase = pilot.phase;
            println!(
                "{now:7.0} s {phase:?} : altitude {:.1} km, reste {:.0} m/s, {:?}",
                (ship.motion.position.length() - body.radius) / 1e3,
                plan.delta_v(&ship),
                pilot.trouble
            );
        }
        assert!(!pilot.is_idle(), "{pilot:?}");
        let ((a, na), (b, nb)) = (port(plan, &ship), port(&base, &hub));
        let speed = ship.motion.velocity.distance(hub.motion.velocity);
        if latches(a.distance(b), na.angle_between(-nb).to_degrees(), speed) {
            break true;
        }
        if now > 60_000.0 {
            let gap = a - b;
            println!("écart {gap} vitesse {speed}");
            break false;
        }
    };
    assert!(docked);
    println!(
        "amarré après {:.1} h, au plus {:.1} g",
        now / 3600.0,
        strongest / 9.81
    );
    // Retour au pas de tir : ce lieu a tourné avec la Terre.
    let mut pilot = Pilot {
        site: Some(on_ground(body, pad, 0.0)),
        ..Pilot::new(Goal::Land)
    };
    let away = ship.attitude * DVec3::Y * -1.0;
    ship.motion.velocity += away * 0.5;
    while !pilot.is_idle() {
        let dt = longest_step(&pilot, now);
        let controls = pilot.fly(&sky, plan, &ship, None, 0.0, (now, dt));
        step(&sky, plan, &mut ship, &controls, 0.0, (now, dt));
        now += dt;
        hottest = hottest.max(ship.temperature);
        if std::mem::discriminant(&phase) != std::mem::discriminant(&pilot.phase) {
            phase = pilot.phase;
            let m = ship.motion;
            let gap = overhead(body, on_ground(body, pad, 0.0), now) * m.position.length();
            println!(
                "{now:7.0} s {phase:?} : altitude {:.1} km, à {:.1} km du but, reste {:.0} m/s",
                (m.position.length() - body.radius) / 1e3,
                gap.distance(m.position) / 1e3,
                plan.delta_v(&ship)
            );
        }
        assert!(ship.destroyed.is_none(), "{:?} {pilot:?}", ship.destroyed);
        assert!(now < 90_000.0, "{pilot:?} {:?}", ship.motion);
    }
    println!(
        "posé après {:.1} h, coque à {hottest:.0} K au plus",
        now / 3600.0
    );
    assert!(
        ship.landed && pilot.phase == Phase::Done,
        "{pilot:?} {ship:?}"
    );
    let there = overhead(body, on_ground(body, pad, 0.0), now) * body.radius;
    let off = there.distance(ship.motion.position.normalize() * body.radius);
    println!("à {off:.0} m du pas de tir");
    assert!(off < near, "posé à {off} m du pas de tir");
}
