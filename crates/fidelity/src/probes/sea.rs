//! Mer, houle et rouleaux (phase 196), face aux lois publiées et à une vraie bouée.
//!
//! Mesures : « height/vent », « period/vent », « buoy/relevé », « speed/période-fond » et
//! « breaking/pente ». Tout est lu sur la surface, celle des bateaux et de l'image.

use std::sync::Arc;

use glam::{DVec2, Vec2};
use se_sea::coast::{Coast, CoastPlan, Ground};
use se_sea::{Limits, SeaNow, Spread, Train, WindSea, breaker_index, iribarren, wave_speed};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sea;

/// Relevés de la bouée 45007 : nom, vent à 10 m (m/s) des douze heures d'avant, distance à la
/// côte au vent (m).
const RECORDS: [(&str, f32, f32); 3] = [
    ("sud", 14.24, 117_000.0),
    ("nord", 15.80, 190_000.0),
    ("ouest", 13.35, 73_000.0),
];

impl Probe for Sea {
    fn name(&self) -> &'static str {
        "sea"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/sea"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for u in [10.0f32, 15.0, 20.0] {
            let (sea, ms) = timed(|| WindSea::settled(Vec2::new(u, 0.0), Limits::default()));
            let period = f64::from(sea.train().period);
            out.push(Reading::new(format!("period/{u}"), period).costing(ms, "essai"));
            if ask.wants(&format!("height/{u}")) {
                let (height, ms) = timed(|| buoy(&sea));
                out.push(Reading::new(format!("height/{u}"), height).costing(ms, "essai"));
            }
        }
        for (name, wind, fetch) in RECORDS {
            if !ask.wants(&format!("buoy/{name}")) {
                continue;
            }
            let limits = Limits {
                fetch: Some(fetch),
                duration: Some(12.0 * 3600.0),
            };
            let sea = WindSea::settled(Vec2::new(0.0, -wind), limits);
            let (height, ms) = timed(|| buoy(&sea));
            out.push(Reading::new(format!("buoy/{name}"), height).costing(ms, "essai"));
        }
        for (period, depth) in [(6.0f32, 200.0f32), (8.0, 12.0), (12.0, 6.0)] {
            let name = format!("speed/{period}-{depth}");
            if ask.wants(&name) {
                let ((speed, expected), ms) = timed(|| crest_speed(period, depth));
                out.push(
                    Reading::new(name, speed)
                        .expecting(expected)
                        .costing(ms, "essai"),
                );
            }
        }
        for (slope, height, period) in [
            (0.02f32, 1.0f32, 8.0f32),
            (0.05, 2.0, 10.0),
            (0.1, 1.0, 6.0),
        ] {
            let name = format!("breaking/{slope}");
            if ask.wants(&name) {
                let ((index, expected), ms) = timed(|| breaking(slope, height, period));
                out.push(
                    Reading::new(name, index)
                        .expecting(expected)
                        .costing(ms, "essai"),
                );
            }
        }
        Ok(out)
    }
}

/// Hauteur significative d'une bouée immobile, une heure durant.
fn buoy(sea: &WindSea) -> f64 {
    let spread = Spread::of_wind(sea);
    let at = DVec2::new(12.0, -7.0);
    let heights: Vec<f64> = (0..7200)
        .map(|i| SeaNow::new(&spread, sea.wind, f64::from(i) * 0.5, None))
        .map(|now| f64::from(now.at(at).rise))
        .collect();
    let mean = heights.iter().sum::<f64>() / heights.len() as f64;
    4.0 * (heights.iter().map(|h| (h - mean).powi(2)).sum::<f64>() / heights.len() as f64).sqrt()
}

fn coast_of(ground: Ground) -> Option<Arc<Coast>> {
    CoastPlan::new(ground).map(|p| Arc::new(p.solve()))
}

/// Vitesse d'une crête au-dessus d'un plateau, et celle que veut la loi.
fn crest_speed(period: f32, depth: f32) -> (f64, f64) {
    let coast = coast_of(Ground::new(DVec2::splat(-600.0), 10.0, [241, 121], |p| {
        // Une rampe mène du large au plateau.
        let t = ((p.x + 500.0) / 500.0).clamp(0.0, 1.0) as f32;
        200.0 + (depth - 200.0) * t
    }));
    let train = Train {
        height: 0.05,
        period,
        toward: Vec2::X,
    };
    let now = SeaNow::regular(train, 0.0, coast);
    // Passages à zéro en montant : leur écart est la longueur de la vague.
    let step = 0.25;
    let mut zeros = Vec::new();
    let mut last = 0.0f32;
    for i in 0..3000 {
        let x = 400.0 + f64::from(i) * step;
        let h = now.at(DVec2::new(x, 0.0)).rise;
        if i > 0 && last < 0.0 && h >= 0.0 {
            zeros.push(x - step * f64::from(h / (h - last)));
        }
        last = h;
    }
    let (Some(first), Some(end)) = (zeros.first(), zeros.last()) else {
        return (f64::NAN, f64::NAN);
    };
    let length = (end - first) / (zeros.len().max(2) - 1) as f64;
    (
        length / f64::from(period),
        wave_speed(length, f64::from(depth)),
    )
}

/// Hauteur sur profondeur là où une vague régulière est la plus haute, et la valeur de Battjes.
fn breaking(slope: f32, height: f32, period: f32) -> (f64, f64) {
    const DEEP: f32 = 60.0;
    const STEPS: u32 = 40;
    let cell = (0.3 / slope).min(4.0);
    let long = DEEP / slope + 200.0;
    let corner = DVec2::new(-f64::from(long), -20.0 * f64::from(cell));
    let size = [((long + 120.0) / cell) as u32, 40];
    let coast = coast_of(Ground::new(corner, cell, size, |p| {
        (-p.x as f32 * slope).min(DEEP)
    }));
    let train = Train {
        height,
        period,
        toward: Vec2::X,
    };
    let seas: Vec<SeaNow> = (0..STEPS)
        .map(|i| f64::from(period) * f64::from(i) / f64::from(STEPS))
        .map(|t| SeaNow::regular(train, t, coast.clone()))
        .collect();
    let (depth, tall) = (1..400)
        .map(|i| {
            let depth = i as f32 * 0.02 * height;
            let p = DVec2::new(f64::from(-depth / slope), 0.0);
            let all = seas.iter().map(|s| s.at(p).rise);
            let (low, high) = all.fold((f32::MAX, f32::MIN), |m, h| (m.0.min(h), m.1.max(h)));
            (depth, high - low)
        })
        .fold(
            (1.0, 0.0),
            |best, now| if now.1 > best.1 { now } else { best },
        );
    let length = se_sea::GRAVITY * period * period / std::f32::consts::TAU;
    let expected = breaker_index(iribarren(slope, height, length));
    (f64::from(tall / depth), f64::from(expected))
}
