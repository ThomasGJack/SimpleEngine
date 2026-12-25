//! Critère de la phase 211 : cent lieux et dates de 1950 à 2100, comparés à l'éphéméride DE423 du
//! JPL (`tools/ciel/ephemerides.py`), et des éclipses connues.

#![allow(clippy::unwrap_used)]

use glam::DVec3;
use se_astro::{Date, EPOCH, Ephemeris, PLANETS, Place, Seen, SkyView, rise_and_set};
use serde_json::Value;

fn cases() -> Vec<Value> {
    serde_json::from_str(include_str!("reference.json")).unwrap()
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn place(case: &Value) -> Place {
    Place {
        latitude: number(&case["latitude"]),
        longitude: number(&case["longitude"]),
    }
}

/// Angle (degrés) entre l'astre et sa hauteur et son azimut de référence.
fn gap(seen: &Seen, reference: &Value) -> f64 {
    let (h, a) = (
        number(&reference[0]).to_radians(),
        number(&reference[1]).to_radians(),
    );
    let there = DVec3::new(h.cos() * a.sin(), h.sin(), -h.cos() * a.cos());
    2.0 * ((seen.direction - there).length() * 0.5)
        .asin()
        .to_degrees()
}

#[test]
fn bodies_are_where_the_jpl_puts_them() {
    let mut worst = [0f64; 7];
    let mut lit = 0f64;
    for case in cases() {
        let ut = number(&case["ut"]);
        let view = SkyView::new(&Ephemeris::at(ut), place(&case), ut);
        let bodies = &case["bodies"];
        let names = [
            "sun", "moon", "mercury", "venus", "mars", "jupiter", "saturn",
        ];
        let seen = [view.sun, view.moon].into_iter().chain(view.planets);
        for ((seen, name), worst) in seen.zip(names).zip(&mut worst) {
            *worst = worst.max(gap(&seen, &bodies[name]));
        }
        lit = lit.max((view.moon_lit - number(&case["moon_lit"])).abs());
    }
    println!("écarts (°) : {worst:.4?} ; part éclairée {lit:.5}");
    assert!(worst[0] < 0.02 && worst[1] < 0.03, "{worst:?}");
    assert!(worst[2..].iter().all(|w| *w < 0.1), "{worst:?}");
    assert_eq!(PLANETS.len(), 5);
    assert!(lit < 0.002, "{lit}");
}

#[test]
fn rise_and_set_are_right_to_the_minute() {
    let mut worst = 0f64;
    let mut count = 0;
    for case in cases() {
        for (key, pick) in [
            ("sun_events", (|v| v.sun) as fn(&SkyView) -> Seen),
            ("moon_events", |v| v.moon),
        ] {
            let Some(events) = case.get(key) else {
                continue;
            };
            let found = rise_and_set(place(&case), number(&case["ut"]), pick);
            for (kind, ours) in [("rise", found.rise), ("set", found.set)] {
                let theirs = events[kind].as_f64();
                assert_eq!(ours.time().is_some(), theirs.is_some(), "{case}");
                if let (Some(a), Some(b)) = (ours.time(), theirs) {
                    worst = worst.max((a - b).abs() * 1440.0);
                    count += 1;
                }
            }
        }
    }
    println!("{count} levers et couchers, pire écart {worst:.3} min");
    assert!(count > 200 && worst < 1.0, "{worst}");
}

fn at(date: &str, hour: f64) -> f64 {
    Date::parse(date).unwrap().number() as f64 + EPOCH + hour / 24.0
}

#[test]
fn known_eclipses_happen() {
    let shown = |date, hour, latitude, longitude| {
        let ut = at(date, hour);
        let place = Place {
            latitude,
            longitude,
        };
        SkyView::new(&Ephemeris::at(ut), place, ut)
    };
    // 11 août 1999, totale à Reims à 10 h 26 TU.
    assert!(shown("1999-08-11", 10.43, 49.25, 4.03).sun_shown < 0.005);
    // 12 août 2026, totale à Burgos à 18 h 29 TU ; très partielle à Lyon.
    assert!(shown("2026-08-12", 18.49, 42.34, -3.70).sun_shown < 0.005);
    let lyon = shown("2026-08-12", 18.3, 45.76, 4.84).sun_shown;
    assert!((0.02..0.25).contains(&lyon), "{lyon}");
    // La veille, rien.
    assert_eq!(shown("2026-08-11", 18.3, 45.76, 4.84).sun_shown, 1.0);
    // 7 septembre 2025 : lune entièrement dans l'ombre à 18 h 12 TU.
    assert!(shown("2025-09-07", 18.2, 45.76, 4.84).moon_shaded() > 0.999);
    assert_eq!(shown("2025-09-08", 18.2, 45.76, 4.84).moon_shaded(), 0.0);
}
