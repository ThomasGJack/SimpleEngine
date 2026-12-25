//! Cordes et ponts suspendus (`se_rope`) face aux lois de la mécanique.

use se_ecs::{RopeKind, SuspensionBridge};
use se_rope::matter::RopeMatter;
use se_rope::trials::{Trial, capstan, catenary, four_strands, pitch, rupture};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ropes;

/// Pont suspendu dont la charge de rupture se calcule à la main : portée 60 m, flèche 6 m, câbles
/// de 60 mm. Un câble parabolique uniformément chargé tire T = w L² / 8 f × √(1 + 16 (f / L)²). Près
/// de sa rupture, il s'est allongé : sa flèche `f` a grandi, et il porte davantage.
fn bridge() -> Result<Trial, String> {
    let bridge = SuspensionBridge {
        cable: Some(0.06),
        ..SuspensionBridge::default()
    };
    let plan = se_rope::bridge::plan(&bridge)?;
    let law = RopeKind::SteelCable.law(plan.cable, None)?;
    let queue = se_rope::bridge::queue(&plan);
    let room = queue.len() as f64;
    let found = se_rope::bridge::capacity(&bridge, 1500.0)?;
    let span = plan.span;
    let arc = |sag: f64| {
        let k = 4.0 * sag / span;
        0.5 * span * ((1.0 + k * k).sqrt() + k.asinh() / k)
    };
    let stretched = arc(plan.sag) * (1.0 + (plan.strength - plan.tension) / law.stretch);
    let (mut low, mut high) = (plan.sag, 0.5 * span);
    for _ in 0..60 {
        let middle = 0.5 * (low + high);
        if arc(middle) < stretched {
            low = middle;
        } else {
            high = middle;
        }
    }
    let carried = |pull: f64, sag: f64| {
        let slope = (1.0 + 16.0 * (sag / span).powi(2)).sqrt();
        2.0 * pull * 8.0 * sag / (9.81 * span * slope)
    };
    // La file s'arrête avant les pylônes : le même poids, plus au milieu, tire davantage.
    let covered = se_rope::bridge::CAR[0] + 2.0 * queue.iter().fold(0.0, |m: f64, p| m.max(p[0]));
    let gathered = 0.125 * span / (0.25 * span - 0.125 * covered);
    let spare = carried(plan.strength, low) - carried(plan.tension, plan.sag);
    // Le tablier, poutre sur deux appuis, descend d'autant et porte sa part.
    let girder = 384.0 * plan.stiffness * (low - plan.sag) / (5.0 * span.powi(3) * 9.81);
    Ok(Trial {
        measured: found.heaviest * room / 1000.0,
        expected: gathered * (spare + girder) / 1000.0,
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
