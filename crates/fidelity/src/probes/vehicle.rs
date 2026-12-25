//! Banc d'essai des voitures (phase 118) : mêmes valeurs que `vehicle_bench`.
//! Mesures : « préréglage/grandeur », par exemple « berline/stop ».

use se_vehicle::real::bench::{Bench, Compared, Road};
use se_vehicle::{PRESETS, RealCarParams};

use super::timed;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Vitesse d'essai de `vehicle_bench` (km/h), et freinages de suite.
const SPEED: f32 = 100.0;
const STOPS: usize = 10;

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Vehicles;

impl Probe for Vehicles {
    fn name(&self) -> &'static str {
        "vehicle"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/vehicle"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for (name, _) in PRESETS {
            if !ask.wants(&format!("{name}/")) {
                continue;
            }
            let params = RealCarParams::preset(name).map_err(ProbeError::Failed)?;
            let bench = Bench::new(params, Road::default());
            let (report, ms) = timed(|| bench.report(SPEED, STOPS));
            let mut push = |what: &str, value: Option<f32>, law: Option<f32>| {
                let mut reading =
                    Reading::new(format!("{name}/{what}"), value.map_or(f64::NAN, f64::from))
                        .costing(ms, "essai");
                reading.expected = law.map(f64::from);
                out.push(reading);
            };
            let compared = |c: Compared| (Some(c.measured), Some(c.law));
            let (m, l) = compared(report.stop_m);
            push("stop", m, l);
            let (m, l) = compared(report.corner_g);
            push("corner", m, l);
            let (m, l) = compared(report.corner_radius_m);
            push("radius", m, l);
            push("acceleration", report.acceleration_s, None);
            push("top_speed", Some(report.top_speed_kmh), None);
            push("dive", Some(report.body_deg.dive), None);
            push("squat", Some(report.body_deg.squat), None);
            push("roll", Some(report.body_deg.roll), None);
            if let Some(stop) = out.iter_mut().find(|r| r.measure == format!("{name}/stop")) {
                // Freinage à force constante : v² = v0² − 2 µ g d.
                let law = f64::from(report.stop_m.law);
                let top = f64::from(SPEED);
                stop.curve = Some(Curve {
                    x: "distance (m)".to_owned(),
                    y: "vitesse (km/h)".to_owned(),
                    measured: report
                        .brake_curve
                        .iter()
                        .map(|s| [f64::from(s[1]), f64::from(s[2])])
                        .collect(),
                    expected: (0..=40)
                        .map(|i| {
                            let part = f64::from(i) / 40.0;
                            [part * law, top * (1.0 - part).sqrt()]
                        })
                        .collect(),
                });
            }
        }
        Ok(out)
    }
}
