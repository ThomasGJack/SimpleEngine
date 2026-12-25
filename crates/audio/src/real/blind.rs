//! « Lequel est le vrai ? » : le vrai son et le calcul, dans un ordre tiré au hasard.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::analysis::Clip;
use super::recording::check_recording;
use crate::AudioError;

/// Dossier des enregistrements d'un projet, sous ses assets.
pub const REFERENCE_FOLDER: &str = "references/sons";
/// Durée jouée (s) : la même pour les deux sons.
const SECS: f32 = 2.0;
/// Bonnes réponses au-delà desquelles le vrai est reconnu : 7 sur 10.
const RECOGNIZED: f32 = 0.7;

/// Un des deux sons d'une paire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Le premier.
    A,
    /// Le second.
    B,
}

/// Deux sons au même niveau et de même durée.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    /// Nom de l'enregistrement, à ne montrer qu'à la fin.
    pub name: String,
    /// Sons A et B.
    pub sounds: [Clip; 2],
    /// Le vrai.
    pub real: Side,
}

/// Un essai en cours.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlindTrial {
    /// Paires tirées.
    pub pairs: Vec<Pair>,
    /// Réponses données, dans l'ordre.
    pub answers: Vec<Side>,
}

/// Fiches du dossier `folder`, par ordre de nom.
#[must_use]
pub fn find_pairs(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    found.sort();
    found
}

/// Les deux sons ramenés à la même durée et au même niveau : on juge le timbre, pas le volume.
fn level(sounds: [Clip; 2]) -> [Clip; 2] {
    let longest = sounds
        .iter()
        .map(|c| c.samples.len() as f32 / c.rate.max(1) as f32)
        .fold(0.0, f32::max)
        .min(SECS);
    let mut sounds = sounds.map(|mut c| {
        let start = {
            let peak = c.peak();
            c.samples.iter().position(|s| s.abs() > 0.05 * peak)
        };
        c.samples.drain(..start.unwrap_or(0));
        c.samples.resize((longest * c.rate as f32) as usize, 0.0);
        let fade = c.samples.len().min(c.rate as usize / 20);
        let end = c.samples.len();
        for (i, s) in c.samples[end - fade..].iter_mut().enumerate() {
            *s *= 1.0 - i as f32 / fade as f32;
        }
        let gain = 10.0_f32.powf(-c.level_db() / 20.0);
        for s in &mut c.samples {
            *s *= gain;
        }
        c
    });
    let peak = sounds.iter().map(Clip::peak).fold(1e-9, f32::max);
    for c in &mut sounds {
        for s in &mut c.samples {
            *s *= 0.8 / peak;
        }
    }
    sounds
}

impl BlindTrial {
    /// Tire au plus `count` paires parmi les fiches `records`. Les fiches illisibles sont
    /// rendues à part, avec leur raison.
    ///
    /// # Errors
    /// Aucun enregistrement utilisable.
    pub fn draw(
        records: &[PathBuf],
        count: usize,
        seed: u32,
    ) -> Result<(Self, Vec<String>), AudioError> {
        let mut dice = seed.wrapping_mul(0x9E37_79B9) | 1;
        let mut next = || {
            dice ^= dice << 13;
            dice ^= dice >> 17;
            dice ^= dice << 5;
            dice
        };
        let mut order: Vec<&PathBuf> = records.iter().collect();
        for i in (1..order.len()).rev() {
            order.swap(i, next() as usize % (i + 1));
        }
        let (mut pairs, mut problems) = (Vec::new(), Vec::new());
        for path in order {
            if pairs.len() == count {
                break;
            }
            match check_recording(path) {
                Ok((check, sounds)) => {
                    let [real, computed] = level(sounds);
                    let first = next() >> 16 & 1 == 0;
                    pairs.push(Pair {
                        name: check.recording.name,
                        sounds: if first {
                            [real, computed]
                        } else {
                            [computed, real]
                        },
                        real: if first { Side::A } else { Side::B },
                    });
                }
                Err(e) => problems.push(e.to_string()),
            }
        }
        if pairs.is_empty() {
            return Err(AudioError::Limit(format!(
                "aucun enregistrement utilisable dans {REFERENCE_FOLDER} ({} fiche(s)){}",
                records.len(),
                problems
                    .first()
                    .map_or(String::new(), |p| format!(" : {p}"))
            )));
        }
        Ok((
            Self {
                pairs,
                answers: Vec::new(),
            },
            problems,
        ))
    }

    /// Paire à écouter ; `None` quand tout est répondu.
    #[must_use]
    pub fn current(&self) -> Option<&Pair> {
        self.pairs.get(self.answers.len())
    }

    /// Répond à la paire en cours.
    pub fn answer(&mut self, side: Side) {
        if self.current().is_some() {
            self.answers.push(side);
        }
    }

    /// Fois où le vrai a été reconnu.
    #[must_use]
    pub fn recognized(&self) -> usize {
        self.answers
            .iter()
            .zip(&self.pairs)
            .filter(|(a, p)| **a == p.real)
            .count()
    }

    /// Le calcul passe pour vrai : le vrai n'est pas reconnu plus de 7 fois sur 10. `None`
    /// tant qu'il reste des paires.
    #[must_use]
    pub fn passed(&self) -> Option<bool> {
        self.current()
            .is_none()
            .then(|| self.recognized() as f32 <= RECOGNIZED * self.pairs.len() as f32)
    }
}
