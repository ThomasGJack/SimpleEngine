//! Banc de physique de référence (phase 150) : mêmes scènes et mêmes valeurs que
//! `physics_reference`. Mesures : « scène/grandeur », par exemple « fall/distance ».

use se_physics::Physics3dConfig;
use se_physics::reference::{ReferenceMatter, SCENES, run};

use super::{timed, tolerance};
use crate::defect::Defect;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Physics;

impl Probe for Physics {
    fn name(&self) -> &'static str {
        "physics"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/physics", "vendor/rapier"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let config = Physics3dConfig::default();
        let matter = ReferenceMatter::default();
        let mut out = Vec::new();
        // Une scène à la fois : lancées ensemble, leur durée ne voudrait plus rien dire.
        for scene in SCENES.into_iter().filter(|s| ask.wants(&format!("{s}/"))) {
            let bench =
                |matter: &ReferenceMatter| run(scene, matter, &config).map_err(ProbeError::Failed);
            let (truth, ms) = timed(|| bench(&matter));
            let truth = truth?;
            let seen = if ask.defect == Some(Defect::Friction) {
                bench(&ReferenceMatter {
                    friction: matter.friction * 1.1,
                    ..matter
                })?
            } else {
                truth.clone()
            };
            for (t, s) in truth.iter().zip(&seen) {
                out.push(
                    Reading::new(format!("{scene}/{}", t.quantity), s.measured)
                        .expecting(t.expected)
                        .within(tolerance(t.tolerance, t.error_unit, t.unit))
                        .costing(ms, "essai")
                        .faulty(t.measured.to_bits() != s.measured.to_bits()),
                );
            }
        }
        Ok(out)
    }
}
