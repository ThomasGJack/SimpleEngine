//! Orbites et gravité de plusieurs astres, comparées aux formules et à un calcul de référence.

#![allow(clippy::unwrap_used)]

use glam::DVec3;
use se_space::{
    Body, Motion, Orbit, Sky, circular_speed, earth, escape_speed, moon, period, propagate,
};

const ALTITUDE: f64 = 400_000.0;

fn low_orbit(sky: &Sky) -> Motion {
    let earth = &sky.bodies()[0];
    Orbit::circular(earth.radius + ALTITUDE, 51.6).at(earth.mu(), 0.0)
}

/// Critère de la phase : 92 minutes à 1 % près, aucune dérive après 100 tours, au pas du jeu.
#[test]
fn a_station_400_km_up_turns_in_92_minutes_without_drifting() {
    let sky = Sky::new(vec![earth()]).unwrap();
    let mu = sky.bodies()[0].mu();
    let start = low_orbit(&sky);
    let expected = period(mu, start.position.length());
    println!("tour calculé : {:.2} min", expected / 60.0);
    assert!((expected / 60.0 / 92.0 - 1.0).abs() < 0.01);
    // Tour mesuré : passage du plan de l'équateur vers le nord.
    let (dt, mut now, mut m) = (0.05, 0.0, start);
    let mut crossings = Vec::new();
    while crossings.len() < 3 {
        let next = sky.drift(0, m, DVec3::ZERO, now, dt);
        if m.position.y < 0.0 && next.position.y >= 0.0 {
            crossings.push(now + dt * m.position.y / (m.position.y - next.position.y));
        }
        now += dt;
        m = next;
    }
    let measured = crossings[2] - crossings[1];
    println!("tour mesuré : {:.4} min", measured / 60.0);
    assert!((measured / expected - 1.0).abs() < 1e-6);
    // 100 tours au pas du jeu : 11 millions de pas.
    let (mut m, mut now) = (start, 0.0);
    let steps = (100.0 * expected / dt).round() as u64;
    let (mut low, mut high) = (f64::MAX, 0.0f64);
    for _ in 0..steps {
        m = sky.drift(0, m, DVec3::ZERO, now, dt);
        now += dt;
        let r = m.position.length();
        (low, high) = (low.min(r), high.max(r));
    }
    let exact = propagate(mu, start, now);
    let off = m.position.distance(exact.position);
    println!(
        "après 100 tours : altitude de {:.4} à {:.4} km, écart {off:.4} m",
        (low - 6_371_000.0) / 1e3,
        (high - 6_371_000.0) / 1e3
    );
    assert!(high - low < 0.1, "l'orbite dérive de {} m", high - low);
    // Arrondis de 11 millions de pas : quelques mètres sur 4,2 millions de kilomètres.
    assert!(off < 50.0, "{off}");
}

/// Accélérer le temps ne change pas l'orbite.
#[test]
fn a_thousand_times_faster_gives_the_same_place() {
    let sky = Sky::new(vec![earth()]).unwrap();
    let start = Motion {
        position: DVec3::X * 7_000_000.0,
        velocity: DVec3::new(300.0, 2_000.0, -9_000.0),
    };
    let run = |dt: f64| {
        let (mut m, mut t) = (start, 0.0);
        while t < 86_400.0 - 1e-6 {
            m = sky.drift(0, m, DVec3::ZERO, t, dt);
            t += dt;
        }
        m.position
    };
    assert!(run(0.1).distance(run(100.0)) < 0.01);
}

#[test]
fn elements_describe_the_motion_they_came_from() {
    let mu = earth().mu();
    for (e, tilt, node, low, mean) in [
        (0.0, 0.0, 0.0, 0.0, 40.0),
        (0.3, 28.5, 120.0, 45.0, 200.0),
        (0.85, 98.0, 300.0, 270.0, 10.0),
        (0.1, 175.0, 10.0, 80.0, 350.0),
        (1.6, 40.0, 75.0, 15.0, 90.0),
    ] {
        let orbit = Orbit {
            semi_major_axis: if e < 1.0 { 2.4e7 } else { -2.4e7 },
            eccentricity: e,
            inclination: tilt,
            ascending_node: node,
            periapsis: low,
            mean_anomaly: mean,
        };
        orbit.validate().unwrap();
        for time in [0.0, 1234.5] {
            let motion = orbit.at(mu, time);
            let back = Orbit::of(mu, &motion, time).at(mu, time);
            let off = back.position.distance(motion.position);
            assert!(off < 1.0, "{orbit:?} à {time} s : {off} m");
            assert!((Orbit::of(mu, &motion, time).inclination - tilt).abs() < 1e-6);
            // Équation de la vitesse (« vis-viva ») : v² = µ (2/r − 1/a).
            let r = motion.position.length();
            let v = (mu * (2.0 / r - 1.0 / orbit.semi_major_axis)).sqrt();
            assert!((motion.velocity.length() / v - 1.0).abs() < 1e-9);
        }
    }
    let r = 6_771_000.0;
    // Orbite dans le sens de la Terre, vers l'est : de X vers −Z.
    assert!(Orbit::circular(r, 0.0).at(mu, 0.0).velocity.z < 0.0);
    // Un cheveu sous la vitesse de libération, on revient ; au-dessus, non.
    for (factor, returns) in [(0.999, true), (1.001, false)] {
        let m = Motion {
            position: DVec3::X * r,
            velocity: DVec3::Y * escape_speed(mu, r) * factor,
        };
        assert_eq!(Orbit::of(mu, &m, 0.0).period(mu).is_some(), returns);
    }
    assert!((circular_speed(mu, r) - 7_672.6).abs() < 1.0);
}

/// Référence : tous les astres et le vaisseau attirés par leur somme, Runge-Kutta d'ordre 4.
fn reference(sky: &Sky, start: Motion, end: f64, dt: f64) -> DVec3 {
    let pull = |p: DVec3, t: f64| sky.gravity(0, &sky.motions(t), p);
    let (mut p, mut v, mut t) = (start.position, start.velocity, 0.0);
    while t < end - 1e-9 {
        let k1 = (v, pull(p, t));
        let k2 = (v + k1.1 * dt / 2.0, pull(p + k1.0 * dt / 2.0, t + dt / 2.0));
        let k3 = (v + k2.1 * dt / 2.0, pull(p + k2.0 * dt / 2.0, t + dt / 2.0));
        let k4 = (v + k3.1 * dt, pull(p + k3.0 * dt, t + dt));
        p += (k1.0 + 2.0 * k2.0 + 2.0 * k3.0 + k4.0) * dt / 6.0;
        v += (k1.1 + 2.0 * k2.1 + 2.0 * k3.1 + k4.1) * dt / 6.0;
        t += dt;
    }
    p
}

#[test]
fn the_moon_pulls_too() {
    let sky = Sky::new(vec![moon(), earth()]).unwrap();
    assert_eq!(sky.bodies()[0].name, "Terre");
    // Sphère d'influence de la Lune : environ 66 000 km.
    assert!(
        (sky.reach(1) / 6.6e7 - 1.0).abs() < 0.02,
        "{}",
        sky.reach(1)
    );
    // Entre la Terre et la Lune, un point où les deux attractions s'annulent.
    let motions = sky.motions(0.0);
    let (d, to_moon) = (
        motions[1].position.length(),
        motions[1].position.normalize(),
    );
    let ratio = (sky.bodies()[1].mu() / sky.bodies()[0].mu()).sqrt();
    let neutral = d / (1.0 + ratio);
    let own = |b: usize, p: DVec3| {
        let s = p - motions[b].position;
        -s * (sky.bodies()[b].mu() / s.length().powi(3))
    };
    let there = to_moon * neutral;
    assert!((own(0, there) + own(1, there)).length() < 1e-9);
    // La forme sans perte de chiffres est bien la somme des deux, moins la chute de la Terre.
    let direct = own(0, there) + own(1, there) - own(1, DVec3::ZERO);
    assert!(sky.gravity(0, &motions, there).distance(direct) < 1e-9);

    // Un satellite haut, trois jours, contre la référence.
    let start = Orbit::circular(1.5e8, 20.0).at(sky.bodies()[0].mu(), 0.0);
    let end = 3.0 * 86_400.0;
    let exact = reference(&sky, start, end, 30.0);
    let (mut m, mut t) = (start, 0.0);
    while t < end - 1e-9 {
        m = sky.drift(0, m, DVec3::ZERO, t, 30.0);
        t += 30.0;
    }
    let alone = propagate(sky.bodies()[0].mu(), start, end).position;
    println!(
        "écart à la référence {:.3} m ; la Lune déplace le satellite de {:.0} km",
        m.position.distance(exact),
        alone.distance(exact) / 1e3
    );
    assert!(m.position.distance(exact) < 5.0);
    assert!(alone.distance(exact) > 1e5);
}

/// Un voyage vers la Lune change d'astre de référence sans saut.
#[test]
fn a_ship_reaches_the_moon_without_a_jump() {
    let sky = Sky::new(vec![earth(), moon()]).unwrap();
    // Il part de la limite de la sphère d'influence, vers la Lune.
    let motions = sky.motions(0.0);
    let to_moon = motions[1].position.normalize();
    let mut m = Motion {
        position: motions[1].position - to_moon * sky.reach(1) * 1.02,
        velocity: motions[1].velocity + to_moon * 900.0,
    };
    let (mut body, mut t, dt) = (0, 0.0, 10.0);
    let mut switched = false;
    for _ in 0..4000 {
        let motions = sky.motions(t);
        let before = (
            m.position + motions[body].position,
            m.velocity + motions[body].velocity,
        );
        if let Some((next, seen)) = sky.handover(body, &motions, &m) {
            let after = (
                seen.position + motions[next].position,
                seen.velocity + motions[next].velocity,
            );
            assert!(before.0.distance(after.0) < 1e-6 && before.1.distance(after.1) < 1e-9);
            (body, m, switched) = (next, seen, true);
        }
        m = sky.drift(body, m, DVec3::ZERO, t, dt);
        t += dt;
    }
    assert!(switched && body == 1);
    assert!(m.position.length() < 6.0e7);
}

#[test]
fn mistakes_are_explained() {
    let orphan = Body {
        around: Some("Mars".to_owned()),
        ..moon()
    };
    let e = Sky::new(vec![earth(), orphan]).unwrap_err();
    assert!(e.contains("Lune") && e.contains("Terre"), "{e}");
    let e = Sky::new(vec![earth(), earth()]).unwrap_err();
    assert!(e.contains("Terre"), "{e}");
    let bad = Orbit {
        eccentricity: 1.5,
        semi_major_axis: 7e6,
        ..Orbit::default()
    };
    assert!(bad.validate().unwrap_err().contains("négatif"));
}
