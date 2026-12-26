//! Foule serrée (phase 203) : soixante personnes passent une porte, comme dans l'expérience de
//! Seyfried et al. (2007). Mesures : « door/0.8 », « door/1.0 » et « door/1.2 » (débit par mètre
//! de porte, moyenne de quatre tirages) et « door/overlap » (pire enfoncement, corps ou mur, en
//! centimètres).

use se_nav::press_door;

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

const PEOPLE: usize = 60;
const DRAWS: u64 = 4;

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Press;

impl Probe for Press {
    fn name(&self) -> &'static str {
        "press"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/nav/src/press"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        if !ask.wants("door/") {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let (mut worst, mut spent) = (0.0_f32, 0.0);
        for (name, width) in [("0.8", 0.8), ("1.0", 1.0), ("1.2", 1.2)] {
            let (doors, ms) = timed(|| {
                (0..DRAWS)
                    .map(|seed| press_door(width, PEOPLE, seed))
                    .collect::<Option<Vec<_>>>()
            });
            let doors = doors.ok_or_else(|| {
                ProbeError::Failed(format!("porte de {name} m : tout le monde n'est pas passé"))
            })?;
            spent += ms;
            let flow = doors.iter().map(|d| d.flow).sum::<f32>() / DRAWS as f32;
            for d in &doors {
                worst = worst.max(d.overlap.0).max(d.overlap.1);
            }
            out.push(
                Reading::new(format!("door/{name}"), f64::from(flow))
                    .costing(ms, "quatre passages"),
            );
        }
        out.push(
            Reading::new("door/overlap", f64::from(worst * 100.0)).costing(spent, "douze passages"),
        );
        Ok(out)
    }
}
