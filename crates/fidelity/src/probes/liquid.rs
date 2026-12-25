//! Écoulement complet des liquides face aux lois de `se_liquid::bulk::laws`. La valeur rendue
//! est celle du point le plus loin de sa loi ; la courbe montre les autres.

use se_liquid::bulk::laws::{LAWS, LawPoint, run};

use super::timed;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Liquids;

impl Probe for Liquids {
    fn name(&self) -> &'static str {
        "liquid"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/liquid/src/bulk"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for law in LAWS.into_iter().filter(|l| ask.wants(l)) {
            let (done, ms) = timed(|| run(law));
            let done = done.ok_or_else(|| ProbeError::Failed(format!("essai « {law} » absent")))?;
            let worst = done
                .worst()
                .ok_or_else(|| ProbeError::Failed(format!("essai « {law} » sans mesure")))?;
            let points = |value: fn(&LawPoint) -> f32| {
                done.points
                    .iter()
                    .map(|p| [f64::from(p.at), f64::from(value(p))])
                    .collect()
            };
            let (x, y) = match law {
                "dam" => ("temps sans dimension", "front (largeurs)"),
                "slope" => ("hauteur dans la nappe", "vitesse (m/s)"),
                "puddle" => ("temps (s)", "rayon (m)"),
                _ => ("périodes", "temps (s)"),
            };
            let mut reading = Reading::new(law, f64::from(worst.measured))
                .expecting(f64::from(worst.expected))
                .costing(ms / f64::from(done.simulated), "seconde simulée");
            if done.points.len() > 1 {
                reading = reading.drawn(Curve {
                    x: x.to_owned(),
                    y: y.to_owned(),
                    measured: points(|p| p.measured),
                    expected: points(|p| p.expected),
                });
            }
            out.push(reading);
        }
        Ok(out)
    }
}
