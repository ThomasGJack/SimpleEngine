//! Dix essais de physique (phase 179), image par image : mêmes valeurs que `physics_trials`.
//! Mesures : « essai/objet/grandeur », par exemple « 01/plume (vide)/arrivée au sol ».

use se_physics::Physics3dConfig;
use se_trials::{Kind, REFERENCE_RATE, TRIALS, TrialLine, run};

use super::{timed, tolerance};
use crate::file::Tolerance;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Trials;

fn curve(line: &TrialLine) -> Option<Curve> {
    let gap = line.gap.as_ref()?;
    let column = |k: usize| line.curve.iter().map(|p| [p[0], p[k]]).collect();
    Some(Curve {
        x: "temps (s)".to_owned(),
        y: format!("{} ({})", gap.quantity, gap.unit),
        measured: column(1),
        expected: column(2),
    })
}

impl Probe for Trials {
    fn name(&self) -> &'static str {
        "trials"
    }

    fn sources(&self) -> &'static [&'static str] {
        &[
            "crates/physics",
            "crates/liquid",
            "crates/wind",
            "crates/vehicle/src/flight",
            "vendor/rapier",
        ]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let config = Physics3dConfig::default();
        let mut out = Vec::new();
        // Un essai à la fois : lancés ensemble, leur durée ne voudrait plus rien dire.
        for trial in TRIALS.iter().filter(|t| ask.wants(&format!("{}/", t.id))) {
            let (reports, ms) = timed(|| run(trial.id, REFERENCE_RATE, &config));
            for line in reports
                .map_err(ProbeError::Failed)?
                .iter()
                .flat_map(|r| &r.lines)
            {
                // Sans verdict : la référence elle-même est indicative.
                if line.kind == Kind::Indicative {
                    continue;
                }
                let mut reading = Reading::new(
                    format!("{}/{}/{}", trial.id, line.object, line.quantity),
                    line.measured,
                )
                .expecting(line.expected)
                .within(match line.error_unit {
                    // Écart en images de référence, valeur en secondes.
                    "images" => Tolerance::Absolute(line.tolerance / f64::from(REFERENCE_RATE)),
                    unit => tolerance(line.tolerance, unit, line.unit),
                })
                .costing(ms, "essai");
                reading.curve = curve(line);
                out.push(reading);
            }
        }
        Ok(out)
    }
}
