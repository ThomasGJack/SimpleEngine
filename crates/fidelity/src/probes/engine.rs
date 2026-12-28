//! Moteur de la berline `propulsion` au point mort, avec les coups de gaz de la fiche 17a
//! (phase 183). Mesures : `starter`, `idle`, `peak/1` à `peak/3` (tr/min) et `back/1` à `back/3`
//! (temps de retour sous 950 tr/min, s).

use se_vehicle::real::corner::rev;
use se_vehicle::{CarState, RealCarParams};

use super::timed;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

const SHEET: &str = include_str!(
    "../../../../docs/references-calculees/csv/17a_demarrage_ralenti_coups_de_gaz.csv"
);

/// Contact mis (s).
const KEY: f32 = 0.3;

/// Régime où le moteur prend : avant, le démarreur l'entraîne (tr/min).
const CAUGHT: f32 = 400.0;

/// Début et fin de chaque coup de gaz (s).
const BLIPS: [(f32, f32); 3] = [(6.6, 9.3), (9.4, 12.5), (13.2, 16.5)];

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Engines;

/// Temps, régime de référence et course de pédale (0 à 1) relevés soixante fois par seconde.
fn sheet() -> Result<Vec<[f32; 3]>, ProbeError> {
    let mut lines = SHEET.lines();
    let head: Vec<&str> = lines.next().unwrap_or_default().split(',').collect();
    let at = |name: &str| {
        (head.iter().position(|h| *h == name))
            .ok_or_else(|| ProbeError::Failed(format!("fiche 17a : colonne « {name} » absente")))
    };
    let (t, rpm, foot) = (at("t_s")?, at("regime_tr_min")?, at("pedale_deg")?);
    let cell = |cells: &[&str], i: usize| cells.get(i).and_then(|c| c.parse().ok()).unwrap_or(0.0);
    Ok(lines
        .map(|l| {
            let cells: Vec<&str> = l.split(',').collect();
            [
                cell(&cells, t),
                cell(&cells, rpm),
                cell(&cells, foot) / 84.0,
            ]
        })
        .take_while(|r| r[0] < BLIPS[2].1)
        .collect())
}

/// Temps et régime du moteur du jeu, la pédale suivant la fiche.
fn play(p: &RealCarParams, sheet: &[[f32; 3]]) -> Vec<[f32; 2]> {
    let mut car = CarState {
        gear: 0,
        ..CarState::default()
    };
    (sheet.iter())
        .map(|[t, _, foot]| {
            car.gas = *foot;
            rev(p, &mut car, *t > KEY, 1.0 / 60.0);
            [*t, car.rpm]
        })
        .collect()
}

fn mean(rows: impl Iterator<Item = f32>) -> f32 {
    let (sum, n) = rows.fold((0.0, 0.0_f32), |(s, n), r| (s + r, n + 1.0));
    sum / n.max(1.0)
}

impl Probe for Engines {
    fn name(&self) -> &'static str {
        "engine"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/vehicle/src/real"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let sheet = sheet()?;
        let p = RealCarParams::preset("propulsion").map_err(ProbeError::Failed)?;
        let (shown, ms) = timed(|| play(&p, &sheet));
        let within =
            |from: f32, to: f32| (shown.iter().copied()).filter(move |r| r[0] >= from && r[0] < to);
        let mut all = vec![
            (
                "starter".to_owned(),
                mean((within(KEY, 3.0).map(|r| r[1])).take_while(|r| *r < CAUGHT)),
            ),
            ("idle".to_owned(), mean(within(5.0, 6.5).map(|r| r[1]))),
        ];
        for (i, (from, to)) in BLIPS.into_iter().enumerate() {
            let top = within(from, to).fold([0.0; 2], |m, r| if r[1] > m[1] { r } else { m });
            let back = within(top[0], to).find(|r| r[1] < 950.0);
            all.push((format!("peak/{}", i + 1), top[1]));
            all.push((
                format!("back/{}", i + 1),
                back.map_or(f32::NAN, |r| r[0] - top[0]),
            ));
        }
        let line = |of: &mut dyn Iterator<Item = [f32; 2]>| -> Vec<[f64; 2]> {
            of.step_by(6).map(|r| r.map(f64::from)).collect()
        };
        let curve = Curve {
            x: "temps (s)".to_owned(),
            y: "régime (tr/min)".to_owned(),
            measured: line(&mut shown.iter().copied()),
            expected: line(&mut sheet.iter().map(|r| [r[0], r[1]])),
        };
        Ok((all.into_iter())
            .filter(|(name, _)| ask.wants(name))
            .map(|(name, value)| {
                let mut reading = Reading::new(name, f64::from(value)).costing(ms, "essai");
                if reading.measure == "peak/3" {
                    reading.curve = Some(curve.clone());
                }
                reading
            })
            .collect())
    }
}
