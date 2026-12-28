//! Essais publiés, refaits par le laboratoire avec les grandeurs de l'article : ce que le
//! tableau de fidélité (phase 192) compare.

use se_matter::Library;

use super::bench::{Matter, TestRequest, run};
use super::dice;
use super::fibre::Behaviour;
use super::trial::{Specimen, Trial};

/// Hoover et Bažant (2013), poutres de 4 cm de large, portée 2,176·H : hauteur (m), puis
/// contrainte nominale `3PL/(2bH²)` (MPa) pour des entailles de 0,3, 0,15 et 0,075·H.
const HOOVER: [(f64, [f64; 3]); 4] = [
    (0.040, [3.68, 5.38, 6.69]),
    (0.093, [3.04, 4.54, 5.49]),
    (0.215, [2.55, 3.68, 4.59]),
    (0.500, [1.88, 2.93, 3.63]),
];
/// Énergie de fissuration de ce béton (J/m²).
const HOOVER_ENERGY: f64 = 72.5;
/// García-Álvarez, Gettu et Carol (2012), entaille au quart, portée 2,5·H : hauteur (m),
/// contrainte nominale (MPa).
const GARCIA: [(f64, f64); 3] = [(0.080, 3.61), (0.160, 2.66), (0.320, 2.36)];
/// ConcreteTBF (El-Tohfa et Aljamaan, 2024, Mendeley Data, `10.17632/d3f74x9yry.1`, CC BY 4.0) :
/// hauteur, portée, largeur, entaille (mm), énergie (N/mm), traction (MPa), module (GPa), force
/// maximale (kN). Choix des lignes : `docs/decisions.md`, « Casser comme en laboratoire ».
const CONCRETE_TBF: [[f64; 8]; 24] = [
    [50.0, 125.0, 50.0, 10.0, 0.0426, 4.34, 37.0, 2.7],
    [50.0, 125.0, 50.0, 25.0, 0.0426, 4.34, 37.0, 1.2],
    [60.0, 250.0, 80.0, 20.0, 0.0566, 4.15, 32.0, 2.1],
    [75.0, 150.0, 30.0, 10.0, 0.06, 3.0, 35.0, 2.988],
    [75.0, 150.0, 30.0, 20.0, 0.06, 3.0, 35.0, 2.171],
    [75.0, 150.0, 30.0, 30.0, 0.06, 3.0, 35.0, 1.484],
    [75.0, 150.0, 30.0, 40.0, 0.06, 3.0, 35.0, 0.922],
    [100.0, 250.0, 50.0, 20.0, 0.0426, 4.34, 37.0, 4.7],
    [100.0, 250.0, 50.0, 50.0, 0.0426, 4.34, 37.0, 2.0],
    [100.0, 400.0, 100.0, 40.0, 0.097, 2.4, 28.0, 2.776],
    [100.0, 400.0, 100.0, 40.0, 0.097, 2.4, 28.0, 2.9],
    [150.0, 600.0, 40.0, 30.0, 0.096, 2.3, 24.0, 2.5],
    [150.0, 600.0, 40.0, 45.0, 0.098, 2.3, 24.0, 2.1],
    [150.0, 600.0, 40.0, 60.0, 0.093, 2.3, 24.0, 1.5],
    [150.0, 600.0, 80.0, 50.0, 0.0566, 4.15, 32.0, 4.2],
    [200.0, 500.0, 50.0, 40.0, 0.0426, 4.34, 37.0, 7.8],
    [200.0, 500.0, 50.0, 100.0, 0.0426, 4.34, 37.0, 3.3],
    [250.0, 800.0, 100.0, 60.0, 0.041, 3.1, 25.0, 9.589],
    [250.0, 1000.0, 80.0, 83.0, 0.0566, 4.15, 32.0, 6.225],
    [300.0, 900.0, 150.0, 20.0, 0.09, 2.9, 25.9566, 31.6012],
    [300.0, 1200.0, 100.0, 120.0, 0.141, 2.4, 28.0, 6.9],
    [300.0, 1300.0, 100.0, 120.0, 0.141, 2.4, 28.0, 6.946],
    [360.0, 900.0, 250.0, 140.0, 0.06, 3.29, 27.7658, 30.0677],
    [400.0, 1000.0, 50.0, 80.0, 0.0426, 4.34, 37.0, 12.1],
];
/// Wood Handbook, tableau 5-3a, 12 % d'humidité : travail à la charge maximale (kJ/m³). Cette
/// mesure varie de 34 % d'un arbre à l'autre (tableau 5-6).
const WOOD_WORK: [(&str, f64); 6] = [
    ("wood_pine_loblolly", 72.0),
    ("wood_pine_longleaf", 81.0),
    ("wood_pine_ponderosa", 49.0),
    ("wood_pine_eastern_white", 47.0),
    ("wood_oak_red_northern", 100.0),
    ("wood_spruce_sitka", 65.0),
];

/// Une valeur calculée face à une valeur publiée.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// Nom court, stable.
    pub name: String,
    /// Calculée.
    pub found: f64,
    /// Publiée.
    pub known: f64,
    /// Unité des deux.
    pub unit: &'static str,
    /// Écart permis (%).
    pub tolerance: f64,
    /// Courbe calculée : course (mm), force (N).
    pub curve: Vec<[f64; 2]>,
}

/// Béton d'un article : module (Pa), traction (Pa), énergie (J/m²).
fn concrete(
    (young, tension, energy): (f64, f64, f64),
    [span, width, height]: [f64; 3],
) -> Specimen {
    Specimen {
        behaviour: Behaviour::Cracking {
            young,
            tension,
            energy,
            compression: 50e6,
            packs: None,
        },
        width,
        height,
        span,
        notch: 0.0,
        temper: 0.0,
        bars: Vec::new(),
        poisson: 0.2,
    }
}

fn check_beam(name: String, beam: &Specimen, known: f64) -> Check {
    let curve = beam.bend();
    let section = beam.width * beam.height * beam.height;
    Check {
        name,
        found: 1.5 * curve.peak().force * beam.span / section / 1e6,
        known,
        unit: "MPa",
        tolerance: 15.0,
        curve: curve
            .points
            .iter()
            .map(|p| [p.travel * 1e3, p.force])
            .collect(),
    }
}

/// Poutres de béton entaillées, en flexion trois points.
#[must_use]
pub fn concrete_beams() -> Vec<Check> {
    let hoover = HOOVER.into_iter().flat_map(|(h, all)| {
        [30, 15, 7]
            .into_iter()
            .zip([0.3, 0.15, 0.075])
            .zip(all)
            .map(move |((label, a), known)| {
                let mut beam = concrete((41.24e9, 4.1e6, HOOVER_ENERGY), [2.176 * h, 0.04, h]);
                beam.notch = a * h;
                check_beam(format!("hoover-{:.0}-{label}", h * 1e3), &beam, known)
            })
    });
    let pooled = CONCRETE_TBF.into_iter().enumerate().map(|(i, row)| {
        let [h, span, width, notch, energy, tension, young, known] = row;
        let mut beam = concrete(
            (young * 1e9, tension * 1e6, energy * 1e3),
            [span / 1e3, width / 1e3, h / 1e3],
        );
        beam.notch = notch / 1e3;
        let curve = beam.bend();
        Check {
            name: format!("concretetbf-{:02}", i + 1),
            found: curve.peak().force / 1e3,
            known,
            unit: "kN",
            tolerance: 15.0,
            curve: curve
                .points
                .iter()
                .map(|p| [p.travel * 1e3, p.force])
                .collect(),
        }
    });
    let garcia = GARCIA.into_iter().map(|(h, known)| {
        let mut beam = concrete((33.8e9, 3.5e6, 80.0), [2.5 * h, 0.05, h]);
        beam.notch = 0.25 * h;
        check_beam(format!("garcia-{:.0}", h * 1e3), &beam, known)
    });
    hoover.chain(garcia).chain(pooled).collect()
}

/// Travail pris par une poutre fissurée, face à l'énergie de fissuration du béton.
#[must_use]
pub fn crack_energy() -> Check {
    let h = 0.093;
    let mut beam = concrete((41.24e9, 4.1e6, HOOVER_ENERGY), [2.176 * h, 0.04, h]);
    beam.notch = 0.3 * h;
    Check {
        name: "energie-fissure".to_owned(),
        found: beam.bend().work() / (0.04 * h * 0.7),
        known: HOOVER_ENERGY,
        unit: "J/m²",
        tolerance: 10.0,
        curve: Vec::new(),
    }
}

/// Travail que des bois prennent avant leur charge maximale.
///
/// # Errors
/// Bois absent de la bibliothèque.
pub fn wood_work(library: &Library) -> Result<Vec<Check>, String> {
    WOOD_WORK
        .into_iter()
        .map(|(id, known)| {
            let matter = Matter::of(library, id, 0.0)?;
            let bar = matter.specimen(matter.usual(Trial::Bending), 0.0, 0.0);
            let volume = bar.span * bar.width * bar.height;
            Ok(Check {
                name: format!("travail-{id}"),
                found: bar.bend().work_to_peak() / volume / 1e3,
                known,
                unit: "kJ/m³",
                tolerance: 34.0,
                curve: Vec::new(),
            })
        })
        .collect()
}

/// Résistance de matières courantes dans les essais classiques, face à leur valeur mesurée.
///
/// # Errors
/// Matière absente de la bibliothèque.
pub fn strengths(library: &Library) -> Result<Vec<Check>, String> {
    let mut out = Vec::new();
    for material in [
        "pine",
        "concrete",
        "glass",
        "glass_tempered",
        "brick",
        "steel",
    ] {
        for (trial, label) in [
            (Trial::Tension, "traction"),
            (Trial::Compression, "compression"),
            (Trial::Bending, "flexion"),
        ] {
            let report = run(
                library,
                &TestRequest {
                    material: material.to_owned(),
                    trial,
                    ..TestRequest::default()
                },
            )?;
            let Some(expected) = report.expected else {
                continue;
            };
            out.push(Check {
                name: format!("{material}-{label}"),
                found: report.stress,
                known: expected.stress,
                unit: "MPa",
                tolerance: match material {
                    // Mognato : nuage de points à ± 20 %.
                    "glass_tempered" => 20.0,
                    // La règle des petites poutres est donnée à 15 % près.
                    "concrete" => 15.0,
                    _ => 10.0,
                },
                curve: report.curve.iter().map(|p| [p[0], p[1]]).collect(),
            });
        }
    }
    Ok(out)
}

/// Morceaux de verre trempé dans un carré de 50 mm, pour 100 MPa en surface : `4,5·σ − 357`
/// (Mognato et al., 2011).
#[must_use]
pub fn tempered_pieces() -> Check {
    Check {
        name: "morceaux-trempe".to_owned(),
        found: dice::counted(100e6, 70e9, 0.22),
        known: 4.5 * 100.0 - 357.0,
        unit: "morceaux",
        tolerance: 20.0,
        curve: Vec::new(),
    }
}

/// Tout ce qui précède.
///
/// # Errors
/// Matière absente de la bibliothèque.
pub fn all(library: &Library) -> Result<Vec<Check>, String> {
    let mut out = concrete_beams();
    out.push(crack_energy());
    out.extend(wood_work(library)?);
    out.extend(strengths(library)?);
    out.push(tempered_pieces());
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn every_published_test_is_found_again() {
        let all = all(Library::builtin().unwrap()).unwrap();
        for c in &all {
            let gap = 100.0 * (c.found / c.known - 1.0);
            println!(
                "{} : {:.2} / {:.2} {} ({gap:+.1} %)",
                c.name, c.found, c.known, c.unit
            );
            assert!(gap.abs() < c.tolerance, "{} : {gap:+.1} %", c.name);
        }
        // Pas d'écart toujours du même côté sur les douze poutres.
        let mean: f64 = all[..12]
            .iter()
            .map(|c| c.found / c.known - 1.0)
            .sum::<f64>()
            / 12.0;
        assert!(mean.abs() < 0.06, "{mean}");
    }
}
