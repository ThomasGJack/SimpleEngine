//! Rivières (phase 197) face aux relevés de vraies rivières. Mesures : `meander.length`,
//! `meander.length_on_radius`, `meander.radius`, `meander.usual`, `streams.hack`,
//! `millennium.lost`.

use se_terrain::Terrain;
use se_terrain::recipe_from_text;
use se_terrain::river::drain::Drainage;
use se_terrain::river::meander::plain_trial;

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rivers;

/// Rivières de l'échantillon, comme celui de Leopold et Wolman.
const SAMPLE: u32 = 50;
/// Pays dont on moyenne l'exposant de Hack.
const COUNTRIES: u32 = 4;
/// Bassin (m²) à partir duquel l'eau fait un ruisseau.
const STREAM: f32 = 8000.0;

fn country(seed: u32) -> Result<Terrain, ProbeError> {
    let mut recipe = recipe_from_text("une rivière qui descend de la montagne à la mer").recipe;
    recipe.seed = seed;
    recipe
        .generate()
        .map_err(|e| ProbeError::Failed(e.to_string()))
}

impl Probe for Rivers {
    fn name(&self) -> &'static str {
        "river"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/terrain/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        if ask.wants("meander.") {
            let (laws, ms) = timed(|| plain_trial(SAMPLE, 7));
            for (name, value) in [
                ("meander.length", laws.length_on_width),
                ("meander.length_on_radius", laws.length_on_radius),
                ("meander.radius", laws.radius_on_width),
                ("meander.usual", laws.usual),
            ] {
                out.push(Reading::new(name, f64::from(value)).costing(ms, "essai"));
            }
        }
        if ask.wants("streams.") {
            let mut sum = 0.0;
            let (done, ms) = timed(|| {
                for seed in 1..=COUNTRIES {
                    let land = country(seed)?;
                    let sea = land.water_level;
                    let net = Drainage::new(&land.heights, |at| land.heights.data()[at] <= sea);
                    let found = net.hack_exponent(STREAM).ok_or_else(|| {
                        ProbeError::Failed(format!("pays {seed} : aucun ruisseau mesurable"))
                    })?;
                    sum += f64::from(found);
                }
                Ok::<_, ProbeError>(sum / f64::from(COUNTRIES))
            });
            out.push(Reading::new("streams.hack", done?).costing(ms, "essai"));
        }
        if ask.wants("millennium.") {
            let mut land = country(5)?;
            let (ledger, ms) = timed(|| land.age(1000.0));
            let ledger = ledger.map_err(|e| ProbeError::Failed(e.to_string()))?;
            out.push(Reading::new("millennium.lost", ledger.lost() * 100.0).costing(ms, "essai"));
        }
        Ok(out)
    }
}
