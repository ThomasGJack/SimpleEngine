//! Pluie, éclairs et sols mouillés (phase 194), face aux valeurs publiées.
//!
//! Mesures : « drops/pluie/diamètre », « fall/diamètre », « albedo/matière », « float/pression »,
//! « flash/… », « thunder/1000 », « balance/… » et « drying/temps ».

use glam::{DVec2, Vec3};
use se_ecs::world::World;
use se_ecs::{Environment, LivingSky, WeatherSystem, WeatherSystemKind};
use se_sky::{Budget, DropField, FILM, GroundKind, SkyNow, Soil, Strike, evaporation};
use se_vehicle::real::RealCarParams;
use se_vehicle::real::tyre::{floating_speed, tread_depth};
use se_vehicle::{RainTrial, rain_trial};

use super::timed;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rain;

impl Probe for Rain {
    fn name(&self) -> &'static str {
        "rain"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/sky", "crates/vehicle", "crates/ecs"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        if ask.wants("drops/") {
            drops(&mut out);
        }
        for d in [1.0f32, 1.2, 1.8, 2.0] {
            let (v, ms) = timed(|| f64::from(se_sky::fall_speed(d)));
            out.push(Reading::new(format!("fall/{d}"), v).costing(ms, "essai"));
        }
        for (name, dry) in [("sable", 0.182), ("terreau", 0.141)] {
            let (wet, ms) = timed(|| f64::from(se_sky::wet_color(dry)));
            out.push(Reading::new(format!("albedo/{name}"), wet).costing(ms, "essai"));
        }
        // Pneu usé, eau plus haute que ses sculptures : le cas de la relation de Horne.
        let (deep, ms) = timed(|| 3.6 * floating_speed(2.3, 10.0, tread_depth(1.0)));
        out.push(Reading::new("float/2.3", f64::from(deep)).costing(ms, "essai"));
        if ask.wants("flash/") || ask.wants("thunder/") {
            storm(&mut out);
        }
        if ask.wants("balance/") {
            balance(&mut out);
        }
        if ask.wants("drying/") {
            drying(&mut out);
        }
        Ok(out)
    }
}

/// Gouttes tirées une à une comme à l'écran, comptées par taille.
fn drops(out: &mut Vec<Reading>) {
    const DRAWN: u32 = 20_000;
    for rate in [1.0f32, 10.0, 50.0] {
        let field = DropField::new(rate);
        // Gouttes par mètre cube et par millimètre, de `least` à un dixième de plus.
        let near = |least: f32| {
            let few = (0..DRAWN)
                .filter(|i| field.draw(least, (*i as f32 + 0.5) / DRAWN as f32) < least + 0.1)
                .count();
            f64::from(field.count(least, 6.0)) * few as f64 / f64::from(DRAWN) / 0.1
        };
        let law = |d: f64| 8000.0 * (-4.1 * f64::from(rate).powf(-0.21) * d).exp();
        let (measured, ms) = timed(|| {
            (5..40u8)
                .map(|k| f32::from(k) * 0.1)
                .map(|d| [f64::from(d) + 0.05, near(d)])
                .collect::<Vec<_>>()
        });
        for (k, name) in [(5, "1"), (15, "2"), (25, "3")] {
            let Some(point) = measured.get(k) else {
                continue;
            };
            out.push(
                Reading::new(format!("drops/{rate}/{name}"), point[1])
                    .expecting(law(point[0]))
                    .drawn(Curve {
                        x: "diamètre (mm)".to_owned(),
                        y: "gouttes par m³ et par mm".to_owned(),
                        measured: measured.clone(),
                        expected: measured.iter().map(|p| [p[0], law(p[0])]).collect(),
                    })
                    .costing(ms, "essai"),
            );
        }
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_unstable_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

/// Un orage immobile, regardé longtemps.
fn storm(out: &mut Vec<Reading>) {
    let env = Environment::default();
    let mut sky = LivingSky::default();
    sky.add(WeatherSystem {
        life: 0.0,
        lightning: 60.0,
        velocity: Some([0.0, 0.0]),
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [0.0, 0.0])
    });
    sky.clock = 7200.0;
    let (all, ms) = timed(|| SkyNow::new(&sky, &env).strikes(1200.0, 7200.0));
    let ground: Vec<&Strike> = all.iter().filter(|s| s.ground).collect();
    let strokes: Vec<_> = ground.iter().map(|s| s.strokes()).collect();
    let gaps = strokes.iter().flat_map(|s| {
        s.windows(2)
            .map(|w| 1000.0 * f64::from(w[1].after - w[0].after))
    });
    let long = strokes
        .iter()
        .filter(|s| s.len() > 1)
        .filter_map(|s| s.last().map(|l| 1000.0 * f64::from(l.after)));
    let first = strokes
        .iter()
        .filter_map(|s| s.first().map(|l| f64::from(l.kiloamps)));
    for (name, value) in [
        (
            "flash/strokes",
            median(strokes.iter().map(|s| s.len() as f64).collect()),
        ),
        ("flash/gap", median(gaps.collect())),
        ("flash/total", median(long.collect())),
        ("flash/current", median(first.collect())),
    ] {
        out.push(Reading::new(name, value).costing(ms, "essai"));
    }
    // Une oreille à 1 000 m du point le plus proche d'un éclair au sol.
    if let Some(strike) = ground.first() {
        let foot = Vec3::new(strike.position.x as f32, 1.7, strike.position.y as f32);
        let mut away = 1000.0;
        for _ in 0..20 {
            let ear = foot + Vec3::X * away;
            away += 1000.0 - strike.nearest_point(ear).distance(ear);
        }
        let ear = foot + Vec3::X * away;
        let (delay, ms) = timed(|| strike.thunder_delay(ear, 15.0));
        out.push(Reading::new("thunder/1000", f64::from(delay)).costing(ms, "essai"));
    }
}

/// Une averse d'une heure à 10 mm/h, puis une heure de séchage.
fn balance(out: &mut Vec<Reading>) {
    let env = Environment {
        time_of_day: 13.0,
        wind: [3.0, 0.0],
        ..Environment::default()
    };
    let trial = RainTrial {
        at: DVec2::new(8.0, 8.0),
        rain: 10.0,
        minutes: 60.0,
        dry_minutes: 60.0,
        kmh: 90.0,
        cover: 0.0,
    };
    let car = RealCarParams::default();
    let sky = LivingSky::default();
    let (report, ms) = timed(|| rain_trial(&World::new(), (&sky, &env), &car, &trial));
    out.push(Reading::new("balance/flat", 100.0 * report.gap()).costing(ms, "essai"));
}

/// Évaporation (mm/h) de Penman, dans la forme de Shuttleworth (1993), écrite à part du moteur.
/// `net` : rayonnement net (W/m²).
fn penman(celsius: f64, humidity: f64, wind: f64, net: f64) -> f64 {
    let full = 0.6108 * (17.27 * celsius / (celsius + 237.3)).exp();
    let slope = 4098.0 * full / (celsius + 237.3).powi(2);
    let gamma = 0.0665;
    let sun = net * 86_400.0 / 1e6;
    let air = gamma * 6.43 * (1.0 + 0.536 * wind) * full * (1.0 - humidity);
    (slope * sun + air) / (2.45 * (slope + gamma)) / 24.0
}

/// Temps que met un film de pluie à sécher sur du bitume, sous trois temps.
fn drying(out: &mut Vec<Reading>) {
    for (name, celsius, humidity, wind, cover) in [
        ("été", 28.0f32, 0.40f32, 3.0f32, 0.0f32),
        ("vent", 15.0, 0.55, 8.0, 0.5),
        ("gris", 10.0, 0.80, 2.0, 1.0),
    ] {
        let env = Environment {
            time_of_day: 12.0,
            wind: [wind, 0.0],
            ..Environment::default()
        };
        let sky = LivingSky {
            temperature: celsius,
            humidity,
            ..LivingSky::default()
        };
        let rate = evaporation(&sky, &env, cover);
        let mut budget = Budget::default();
        let mut wet = Soil::new(GroundKind::Hard);
        wet.step(6.0, 0.0, FILM * 600.0, &mut budget);
        let film = wet.film;
        let ((minutes, soil), ms) = timed(|| {
            let (mut soil, mut minutes) = (wet, 0.0);
            while soil.film > 0.0 && minutes < 3000.0 {
                soil.step(0.0, rate, 6.0, &mut budget);
                minutes += 0.1;
            }
            (minutes, soil)
        });
        // Midi : 700 W/m² de rayonnement net par ciel clair, le quart sous une couche grise.
        let net = 700.0 * (1.0 - 0.75 * f64::from(cover));
        let law = penman(celsius.into(), humidity.into(), wind.into(), net);
        // Le film sèche là où aucune flaque ne le couvre.
        let expected = 60.0 * film / law / (1.0 - soil.flooded()).max(0.1);
        out.push(
            Reading::new(format!("drying/{name}"), minutes)
                .expecting(expected)
                .costing(ms, "essai"),
        );
    }
}
