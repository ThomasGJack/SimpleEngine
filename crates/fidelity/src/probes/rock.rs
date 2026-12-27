//! Pays de roche (phase 198) face aux relevés d'altitude réels : `peaks.*`, `canyon.*`, `dunes.*`
//! (`slope`, `steep`, `hollow`, `rough`), en moyenne sur quatre pays de 4 km nés d'une phrase.

use se_terrain::recipe_from_text;
use se_terrain::rock::surveys::measure;

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rocks;

/// Pays dont on moyenne les mesures.
const COUNTRIES: u32 = 4;
/// Début des mesures, et la phrase dite.
const SAID: [(&str, &str); 3] = [
    (
        "peaks",
        "une vallée de montagne avec une falaise en strates",
    ),
    ("canyon", "un canyon"),
    ("dunes", "des dunes de sable"),
];

impl Probe for Rocks {
    fn name(&self) -> &'static str {
        "rock"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/terrain/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for (kind, said) in SAID {
            if !ask.wants(&format!("{kind}.")) {
                continue;
            }
            let mut mean = [0.0; 4];
            let (done, ms) = timed(|| {
                for seed in 1..=COUNTRIES {
                    let text = format!("{said}. Région de 4000 m x 4000 m. graine {seed}");
                    let mut recipe = recipe_from_text(&text).recipe;
                    recipe.resolution = 8.0;
                    let land = recipe.rockland().ok_or_else(|| {
                        ProbeError::Failed(format!("« {said} » ne donne pas de roche"))
                    })?;
                    let (map, _) = land
                        .shape()
                        .map_err(|e| ProbeError::Failed(e.to_string()))?;
                    let seen = measure(&map);
                    for (sum, value) in
                        (mean.iter_mut()).zip([seen.slope, seen.steep, seen.hollow, seen.rough])
                    {
                        *sum += f64::from(value) / f64::from(COUNTRIES);
                    }
                }
                Ok::<_, ProbeError>(())
            });
            done?;
            for (name, value) in ["slope", "steep", "hollow", "rough"].into_iter().zip(mean) {
                out.push(Reading::new(format!("{kind}.{name}"), value).costing(ms, "essai"));
            }
        }
        Ok(out)
    }
}
