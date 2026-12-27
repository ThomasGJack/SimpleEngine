//! Avions et navires face aux essais réels (phase 208) : vols publiés par la NASA, profils NACA
//! en soufflerie, giration du KVLCC2 en bassin.
//!
//! Les mesures portent les noms de `vehicle_compare` : « flights/turn/position »,
//! « sections/naca0012/lift », « tanker/advance »…

use se_vehicle::machine::reference::{Comparison, Subject};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Crafts;

impl Probe for Crafts {
    fn name(&self) -> &'static str {
        "craft"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/vehicle"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for subject in Subject::ALL {
            let prefix = format!("{}/", subject.name());
            if !ask.wants(&prefix) {
                continue;
            }
            let mut result = Comparison::default();
            let (done, ms) = timed(|| subject.compare(&mut result));
            done.map_err(ProbeError::Failed)?;
            out.extend(
                (result.lines.into_iter()).map(|line| {
                    Reading::new(line.id, f64::from(line.measured)).costing(ms, "essai")
                }),
            );
        }
        Ok(out)
    }
}
