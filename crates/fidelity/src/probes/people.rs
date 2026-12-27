//! Peau, cheveux et pupille (`se_living`) face aux mesures publiées (phase 193).

use se_living::hair::{Fiber, measure_highlight};
use se_living::{eye, skin};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Mesures : « jensen/claire/rouge », « etalement/rouge » (mm), « cheveu/decalage » (degrés),
/// « pupille/100 » (mm).
#[derive(Debug, Clone, Copy, Default)]
pub struct People;

const COLORS: [&str; 3] = ["rouge", "vert", "bleu"];
/// Marches au hasard d'un étalement.
const WALKS: u32 = 100_000;

/// Distance de diffusion 1/σtr (mm) relevée sur une marche au hasard : la lumière ressort en
/// moyenne à 2,5 fois la distance `d` de la forme de Burley.
fn spread(color: usize) -> f64 {
    let albedo = [0.63, 0.44, 0.34][color];
    let [_, _, reach] = skin::walk_slab(albedo, skin::SPREAD_MM[color], 1e6, WALKS, 7);
    f64::from(reach / 2.5 * skin::burley_shape(albedo))
}

impl Probe for People {
    fn name(&self) -> &'static str {
        "people"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/living"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        if ask.wants("jensen/") {
            for (name, optics) in [
                ("claire", skin::JENSEN_LIGHT),
                ("foncée", skin::JENSEN_DARK),
            ] {
                let (kept, ms) = timed(|| optics.reflectance(skin::JENSEN_IOR));
                for (color, value) in COLORS.iter().zip(kept) {
                    let name = format!("jensen/{name}/{color}");
                    out.push(Reading::new(name, value.into()).costing(ms, "essai"));
                }
            }
        }
        if ask.wants("etalement/") {
            for (k, color) in COLORS.iter().enumerate() {
                let (value, ms) = timed(|| spread(k));
                out.push(Reading::new(format!("etalement/{color}"), value).costing(ms, "essai"));
            }
        }
        if ask.wants("cheveu/") {
            let fiber = Fiber::from_color([0.35, 0.2, 0.1]);
            let ((first, second), ms) =
                timed(|| (measure_highlight(&fiber, 0), measure_highlight(&fiber, 2)));
            for (name, value) in [
                ("decalage", first.shift),
                ("largeur", first.width),
                ("second-decalage", second.shift / first.shift),
                ("second-largeur", second.width / first.width),
            ] {
                let name = format!("cheveu/{name}");
                out.push(Reading::new(name, value.into()).costing(ms, "essai"));
            }
        }
        if ask.wants("pupille/") {
            for light in [1.0f32, 100.0, 1000.0] {
                let (size, ms) =
                    timed(|| eye::pupil_diameter_mm(light, 100.0, 2, eye::REFERENCE_AGE));
                let name = format!("pupille/{light}");
                out.push(Reading::new(name, size.into()).costing(ms, "essai"));
            }
        }
        Ok(out)
    }
}
