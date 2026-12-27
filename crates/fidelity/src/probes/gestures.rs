//! Corps en mouvement (`se_physics::body_trials`) : saut, marche chargée, flottaison.

use se_physics::body_trials::{floating, jump, loaded_walk};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct BodyGestures;

impl Probe for BodyGestures {
    fn name(&self) -> &'static str {
        "gestures"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/physics/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        if ask.wants("jump/height") || ask.wants("jump/speed") {
            let (jumped, ms) = timed(|| jump(0.36, 0.0));
            let jumped = jumped.map_err(ProbeError::Failed)?;
            out.push(Reading::new("jump/height", f64::from(jumped.top)).costing(ms, "saut"));
            out.push(
                Reading::new("jump/speed", f64::from(jumped.flight))
                    .expecting(f64::from(jumped.push))
                    .costing(ms, "saut"),
            );
        }
        for (name, load) in [("walk/20kg", 20.0), ("walk/40kg", 40.0)] {
            if ask.wants(name) {
                let ((speed, expected), ms) = timed(|| loaded_walk(load));
                out.push(
                    Reading::new(name, f64::from(speed))
                        .expecting(f64::from(expected))
                        .costing(ms, "marche"),
                );
            }
        }
        for (name, density) in [("float/fresh", 1000.0), ("float/sea", 1025.0)] {
            if ask.wants(name) {
                let ((sunk, ratio), ms) = timed(|| floating(density, 0.0, 0.0));
                let sunk = sunk.ok_or_else(|| ProbeError::Failed("le corps a coulé".to_owned()))?;
                out.push(
                    Reading::new(name, f64::from(sunk))
                        .expecting(f64::from(ratio))
                        .costing(ms, "minute dans l'eau"),
                );
            }
        }
        Ok(out)
    }
}
