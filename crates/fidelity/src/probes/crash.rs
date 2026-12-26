//! Chocs normalisés des voitures (phase 187) : mêmes valeurs que `vehicle_crash` avec `trial`.
//! Mesures : « préréglage/essai/grandeur », par exemple « berline/wall_50/peak_deceleration ».

use se_vehicle::damage::black_box::CURVE_STEP_MS;
use se_vehicle::damage::tools::try_out;
use se_vehicle::damage::trials::Trial;
use se_vehicle::{PRESETS, RealCarParams, VehicleParams};

use super::timed;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Crashes;

impl Probe for Crashes {
    fn name(&self) -> &'static str {
        "crash"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/vehicle"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for (preset, _) in PRESETS {
            for trial in Trial::ALL {
                let prefix = format!("{preset}/{}/", trial.name());
                if !ask.wants(&prefix) {
                    continue;
                }
                let car = RealCarParams::preset(preset).map_err(ProbeError::Failed)?;
                let params = VehicleParams::RealCar(car);
                let (report, ms) = timed(|| try_out(&params, trial));
                let report = report.map_err(ProbeError::Failed)?;
                for row in report.trial.iter().flat_map(|t| &t.rows) {
                    let name = format!("{prefix}{}", row.name);
                    let mut reading = Reading::new(name, f64::from(row.value)).costing(ms, "essai");
                    if row.name == "peak_deceleration"
                        && let Some(shock) = &report.black_box
                    {
                        reading = reading.drawn(Curve {
                            x: "temps (ms)".to_owned(),
                            y: "décélération (g)".to_owned(),
                            measured: (shock.decel_g.iter().enumerate())
                                .map(|(i, g)| [i as f64 * f64::from(CURVE_STEP_MS), f64::from(*g)])
                                .collect(),
                            expected: Vec::new(),
                        });
                    }
                    out.push(reading);
                }
            }
        }
        Ok(out)
    }
}
