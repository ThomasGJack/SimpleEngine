//! Démarche (phase 190) : la personne des captures de la fiche 15, conduite par `Stride` comme en
//! jeu et mesurée par les essais de `gait_check`.
//!
//! Mesures : « walk/… » et « run/… » (`speed`, `cadence`, `stride`, `stance`, `knee`, `force`),
//! « stop/… » (`time`, `length`, `slip`), « corner/… » (`speed`, `rate`), « stairs/… » (`up`,
//! `down`, `landing`) et « stairs/climb » : les trois marches de la capture.

use glam::DVec3;
use se_anim::gait::{Subject, Trial};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Hauteurs des trois marches de la capture, et leur giron (m).
const RISES: [f64; 3] = [0.204, 0.191, 0.223];
const TREAD: f64 = 0.242;
/// Nez de la première marche, et arrêt sur le palier (m depuis le départ).
const NOSE: f64 = 1.5;
const END: f64 = 3.5;

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Gait;

impl Probe for Gait {
    fn name(&self) -> &'static str {
        "gait"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/anim", "crates/physics/src/momentum.rs"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let person = Subject::reference().map_err(ProbeError::Failed)?;
        let mut out = Vec::new();
        for (trial, prefix, names) in [
            (
                Trial::Walk,
                "walk/",
                &[
                    ("vitesse", "speed"),
                    ("cadence", "cadence"),
                    ("foulée", "stride"),
                    ("appui", "stance"),
                    ("genou", "knee"),
                    ("force moyenne", "force"),
                ][..],
            ),
            (
                Trial::Run,
                "run/",
                &[
                    ("vitesse", "speed"),
                    ("cadence", "cadence"),
                    ("foulée", "stride"),
                    ("appui", "stance"),
                    ("temps en l'air", "flight"),
                    ("pic de force", "force"),
                    ("genou", "knee"),
                ],
            ),
            (
                Trial::Stop,
                "stop/",
                &[
                    ("durée", "time"),
                    ("distance", "length"),
                    ("pied qui glisse", "slip"),
                ],
            ),
            (
                Trial::Corner,
                "corner/",
                &[("allure", "speed"), ("rotation", "rate")],
            ),
            (
                Trial::Stairs,
                "stairs/",
                &[
                    ("montée", "up"),
                    ("descente", "down"),
                    ("réception", "landing"),
                ],
            ),
        ] {
            if !ask.wants(prefix) {
                continue;
            }
            let (result, ms) = timed(|| person.run(trial, &mut |_, _, _| {}));
            let result = result.ok_or_else(|| {
                ProbeError::Failed(format!("{} : le modèle n'a pas de jambes", trial.label()))
            })?;
            for (french, name) in names {
                if let Some(check) = result.checks.iter().find(|c| c.name.starts_with(french)) {
                    out.push(
                        Reading::new(format!("{prefix}{name}"), f64::from(check.value))
                            .costing(ms, "essai"),
                    );
                }
            }
        }
        if ask.wants("stairs/climb") {
            out.push(climb(&person)?);
        }
        Ok(out)
    }
}

/// Hauteur du sol des trois marches.
fn ground(_: f64, z: f64) -> f64 {
    RISES
        .iter()
        .enumerate()
        .filter(|(i, _)| -z >= NOSE + *i as f64 * TREAD)
        .map(|(_, rise)| rise)
        .sum()
}

/// Debout au pied des marches, puis debout sur le palier : ce que le centre de masse a monté.
fn climb(person: &Subject) -> Result<Reading, ProbeError> {
    let path = |t: f32| {
        let z = -(f64::from(t - 1.0).max(0.0) * 0.6).min(END);
        (DVec3::new(0.0, ground(0.0, z), z), 0.0)
    };
    let (recorder, ms) = timed(|| person.drive(&path, &ground, (0.5, 10.0), &mut |_, _, _| {}));
    let report = recorder
        .and_then(|r| r.report())
        .ok_or_else(|| ProbeError::Failed("escalier : aucune mesure".to_owned()))?;
    Ok(Reading::new("stairs/climb", f64::from(report.climb_m)).costing(ms, "essai"))
}
