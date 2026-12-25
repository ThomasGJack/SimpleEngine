//! Laboratoire de casse (phase 204) : traction, compression, flexion, énergie et morceaux, face
//! aux essais publiés. Mesures : noms de [`se_destruction::lab::published`], par exemple
//! « concrete-flexion ».

use se_destruction::lab::published::{Check, all};
use se_matter::Library;

use super::timed;
use crate::file::Tolerance;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lab;

impl Probe for Lab {
    fn name(&self) -> &'static str {
        "lab"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/destruction", "crates/matter"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let library = Library::builtin().map_err(|e| ProbeError::Failed(e.to_string()))?;
        let (checks, ms) = timed(|| all(library));
        let checks = checks.map_err(ProbeError::Failed)?;
        let each = ms / checks.len().max(1) as f64;
        Ok(checks
            .into_iter()
            .filter(|c| ask.wants(&c.name))
            .map(|c| reading(c, each))
            .collect())
    }
}

fn reading(check: Check, ms: f64) -> Reading {
    let out = Reading::new(check.name, check.found)
        .expecting(check.known)
        .within(Tolerance::Percent(check.tolerance))
        .costing(ms, "essai");
    if check.curve.is_empty() {
        return out;
    }
    let end = check.curve.last().map_or(0.0, |p| p[0]);
    let peak = check.curve.iter().map(|p| p[1]).fold(0.0, f64::max);
    // Force qui donnerait la contrainte publiée.
    let known = peak * check.known / check.found.max(1e-12);
    out.drawn(Curve {
        x: "course (mm)".to_owned(),
        y: "force (N)".to_owned(),
        measured: check.curve,
        expected: vec![[0.0, known], [end, known]],
    })
}
