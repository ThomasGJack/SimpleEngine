//! Mains qui saisissent (`se_hands`) : trente objets sur la vraie peau, et la force qui les tient.

use std::path::Path;

use se_hands::force::skin_friction;
use se_hands::trials::{grasp_all, thresholds};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct HandGrasps;

/// Corps de référence, dans les assets du projet ou dans ceux du moteur.
const BODY: &str = "models/corps_reference.glb";

impl Probe for HandGrasps {
    fn name(&self) -> &'static str {
        "hands"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/hands/src", "crates/anim/src/fingers.rs"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        if ["expected", "depth", "gap"].iter().any(|m| ask.wants(m)) {
            let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
            let body = ask
                .assets
                .map(|a| a.join(BODY))
                .filter(|p| p.exists())
                .unwrap_or_else(|| engine.join(BODY));
            let (both, ms) = timed(|| {
                let mut both = grasp_all(&body, true)?;
                both.extend(grasp_all(&body, false)?);
                Ok::<_, String>(both)
            });
            let both = both.map_err(ProbeError::Failed)?;
            let worst = |of: fn(&se_hands::trials::Grasped) -> f32| {
                1e3 * f64::from(both.iter().map(of).fold(0.0, f32::max))
            };
            // La moins bonne des deux mains.
            let right = |list: &[se_hands::trials::Grasped]| {
                list.iter().filter(|g| g.grip == Some(g.expected)).count()
            };
            let half = both.len() / 2;
            let expected = right(&both[..half]).min(right(&both[half..]));
            for (name, value) in [
                ("expected", expected as f64),
                ("depth", worst(|g| g.depth)),
                ("gap", worst(|g| g.gap)),
            ] {
                out.push(Reading::new(name, value).costing(ms, "soixante prises"));
            }
        }
        for (name, wet) in [("dry_glass", false), ("wet_glass", true)] {
            if !ask.wants(name) {
                continue;
            }
            let (found, ms) = timed(|| thresholds(0.4, skin_friction(Some("glass"), wet)));
            let (engine, hand) = found.map_err(ProbeError::Failed)?;
            out.push(
                Reading::new(name, f64::from(hand))
                    .expecting(f64::from(engine))
                    .costing(ms, "essai"),
            );
        }
        Ok(out)
    }
}
