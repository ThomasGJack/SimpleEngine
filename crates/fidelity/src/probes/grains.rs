//! Sable, neige et boue en grains (`se_grains`) face aux lois et aux mesures publiées. Une ligne
//! cite « essai.valeur » : `column.radius`, `step_sand.heel`.

use se_grains::laws::{LAWS, run};

use super::timed;
use crate::file::Tolerance;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Grains;

impl Probe for Grains {
    fn name(&self) -> &'static str {
        "grains"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/grains/src", "crates/grains/data"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for law in LAWS {
            if !ask.wants(&format!("{law}.")) {
                continue;
            }
            let (points, ms) = timed(|| run(law));
            let points =
                points.ok_or_else(|| ProbeError::Failed(format!("essai « {law} » absent")))?;
            out.extend(points.iter().map(|p| {
                Reading::new(format!("{law}.{}", p.key), f64::from(p.measured))
                    .expecting(f64::from(p.expected))
                    .within(Tolerance::Absolute(f64::from(p.tolerance)))
                    .costing(ms, "essai")
            }));
        }
        Ok(out)
    }
}
