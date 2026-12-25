//! Cordes et ponts suspendus (`se_rope`) face aux lois de la mécanique.

use se_ecs::{RopeKind, SuspensionBridge};
use se_rope::trials::{Trial, capstan, catenary, four_strands, pitch, rupture};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ropes;

/// Pont suspendu dont la charge de rupture se calcule à la main : portée 60 m, flèche 6 m, câbles
/// de 60 mm. Un câble parabolique uniformément chargé tire H = w L² / 8 f, et davantage à l'appui.
fn bridge() -> Result<Trial, String> {
    let bridge = SuspensionBridge {
        cable: Some(0.06),
        ..SuspensionBridge::default()
    };
    let plan = se_rope::bridge::plan(&bridge)?;
    let room = se_rope::bridge::queue(&plan).len() as f64;
    let found = se_rope::bridge::capacity(&bridge, 1500.0)?;
    let slope = (1.0 + 16.0 * (plan.sag / plan.span).powi(2)).sqrt();
    let per_meter = 2.0 * plan.strength * 8.0 * plan.sag / (9.81 * plan.span.powi(2) * slope);
    // Ce que pèsent déjà le tablier et les câbles.
    let own = plan.tension / plan.strength * per_meter;
    Ok(Trial {
        measured: found.heaviest * room / 1000.0,
        expected: (per_meter - own) * plan.span / 1000.0,
    })
}

impl Probe for Ropes {
    fn name(&self) -> &'static str {
        "rope"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/rope/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        let mut add = |name: &str, work: &dyn Fn() -> Result<Trial, String>| {
            if ask.wants(name) {
                let (trial, ms) = timed(work);
                let trial = trial.map_err(ProbeError::Failed)?;
                out.push(
                    Reading::new(name, trial.measured)
                        .expecting(trial.expected)
                        .costing(ms, "essai"),
                );
            }
            Ok::<(), ProbeError>(())
        };
        add("catenary_sag", &|| Ok(catenary(12)[0]))?;
        add("catenary_pull", &|| Ok(catenary(12)[2]))?;
        add("pitch", &|| Ok(pitch(12, 240.0)))?;
        add("capstan", &|| Ok(capstan(1.0, 0.1)))?;
        add("rupture", &|| rupture(RopeKind::SteelCable))?;
        add("four_strands", &|| Ok(four_strands(0.0)?[0]))?;
        add("bridge", &bridge)?;
        Ok(out)
    }
}
