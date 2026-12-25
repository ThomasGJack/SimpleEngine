//! Ce qu'on mesure d'un son, et l'écart entre deux sons.

use std::f32::consts::{PI, TAU};
use std::path::Path;

use serde::Serialize;

use crate::AudioError;
use crate::spectrum;

/// Notes gardées, des plus fortes aux plus faibles.
const NOTES: usize = 12;
/// Une note doit dépasser celle-ci de tant (dB), et s'écarter d'autant de ses voisines.
const FAINT: f32 = 50.0;
const APART: f32 = 0.03;
/// Points du spectre des notes : 1,4 s à 48 kHz.
const POINTS: usize = 65_536;
/// Pas de l'enveloppe et du spectre dans le temps (s).
const ENVELOPE: f32 = 0.005;
const FRAME: f32 = 0.05;
const FRAMES: usize = 10;
/// Bandes d'un tiers d'octave, de 50 Hz à 16 kHz.
const BANDS: usize = 26;
const FIRST_BAND: f32 = 50.0;
/// Sous cet écart avec le plus fort, on n'entend plus rien (dB).
const FLOOR: f32 = 60.0;

/// Son mono.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// Échantillons par seconde.
    pub rate: u32,
    /// Échantillons.
    pub samples: Vec<f32>,
}

impl Clip {
    /// Lit un fichier WAV ou OGG ; les deux côtés d'un son stéréo sont moyennés.
    ///
    /// # Errors
    /// Fichier absent ou illisible.
    pub fn load(path: &Path) -> Result<Self, AudioError> {
        let (samples, rate) = crate::sound_samples(path)?;
        Ok(Self { rate, samples })
    }

    /// Le son à partir de son attaque : premier instant à 5 % de la crête.
    fn onward(&self) -> &[f32] {
        let peak = self.peak();
        let start = self
            .samples
            .iter()
            .position(|s| s.abs() > 0.05 * peak)
            .unwrap_or(0);
        &self.samples[start..]
    }

    /// Ne garde que `secs` secondes à partir de l'attaque, finies en fondu de 10 ms.
    pub(super) fn keep(&mut self, secs: f32) {
        let start = self.samples.len() - self.onward().len();
        self.samples.drain(..start);
        self.samples.truncate((secs * self.rate as f32) as usize);
        let end = self.samples.len();
        let fade = end.min(self.rate as usize / 100);
        for (i, s) in self.samples[end - fade..].iter_mut().enumerate() {
            *s *= 1.0 - i as f32 / fade as f32;
        }
    }

    /// Plus grande valeur.
    #[must_use]
    pub fn peak(&self) -> f32 {
        self.samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    /// Niveau efficace sur les 125 ms qui suivent l'attaque (dB, 0 = pleine échelle).
    #[must_use]
    pub fn level_db(&self) -> f32 {
        let start = self.onward();
        let n = ((0.125 * self.rate as f32) as usize).max(1);
        let sum: f32 = start.iter().take(n).map(|s| s * s).sum();
        db(sum / n as f32)
    }
}

/// Une note du son.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Note {
    /// Hauteur (Hz).
    pub hz: f32,
    /// Niveau par rapport à la plus forte (dB).
    pub db: f32,
    /// Temps mis pour perdre 60 dB (s) ; 0 si le bruit de fond l'a couverte trop tôt.
    pub t60: f32,
}

/// Mesures d'un son.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    /// Notes, de la plus forte à la plus faible.
    pub notes: Vec<Note>,
    /// Niveau des 125 premières millisecondes (dB, 0 = pleine échelle).
    pub level_db: f32,
    /// De 10 % à 90 % de la crête (ms).
    pub attack_ms: f32,
    /// Niveau toutes les 5 ms, 0 dB = le plus fort.
    pub envelope_db: Vec<f32>,
    /// Niveau par tiers d'octave : fréquence (Hz), dB sous la bande la plus forte.
    pub spectrum: Vec<[f32; 2]>,
}

/// Une note du vrai son et celle du calcul qui lui répond.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct NotePair {
    /// Note enregistrée.
    pub real: Note,
    /// Note calculée la plus proche.
    pub computed: Note,
    /// Écart de hauteur (%).
    pub pitch_percent: f32,
    /// Écart de durée (%) ; absent si l'une des deux n'a pas pu être mesurée.
    pub duration_percent: Option<f32>,
}

/// Écart entre un vrai son et le son calculé.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    /// Mesures du vrai son.
    pub real: Analysis,
    /// Mesures du son calculé.
    pub computed: Analysis,
    /// Les trois notes les plus fortes du vrai son.
    pub notes: Vec<NotePair>,
    /// Niveau calculé moins niveau réel (dB). Il n'a de sens que si le micro est étalonné.
    pub level_db: f32,
    /// Attaque calculée moins attaque réelle (ms).
    pub attack_ms: f32,
    /// Écart moyen entre les deux enveloppes (dB).
    pub envelope_db: f32,
    /// Distance spectrale : écart moyen par tiers d'octave et par tranche de 50 ms, à niveau
    /// égal (dB).
    pub spectral_db: f32,
}

pub(crate) fn db(power: f32) -> f32 {
    10.0 * power.max(1e-14).log10()
}

/// Mesure un son.
#[must_use]
pub fn analyse(clip: &Clip) -> Analysis {
    let start = clip.onward();
    let rate = clip.rate as f32;
    let step = ((ENVELOPE * rate) as usize).max(1);
    let mut envelope: Vec<f32> = start
        .chunks(step)
        .take(400)
        .map(|c| db(c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32))
        .collect();
    let top = envelope.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    for e in &mut envelope {
        *e = (*e - top).max(-FLOOR);
    }
    let bands = bands(start, clip.rate);
    let loudest = bands.iter().copied().fold(0.0_f32, f32::max);
    Analysis {
        notes: notes(start, clip.rate),
        level_db: clip.level_db(),
        attack_ms: attack(clip),
        envelope_db: envelope,
        spectrum: bands
            .iter()
            .enumerate()
            .map(|(i, p)| [band_hz(i), (db(*p) - db(loudest)).max(-FLOOR)])
            .collect(),
    }
}

/// Compare un vrai son au son calculé.
#[must_use]
pub fn compare(real: &Clip, computed: &Clip) -> Comparison {
    let (a, b) = (analyse(real), analyse(computed));
    let percent = |x: f32, y: f32| 100.0 * (y / x - 1.0);
    let notes = a
        .notes
        .iter()
        .take(3)
        .filter_map(|r| {
            let near = |n: &Note| (n.hz / r.hz).ln().abs();
            let c = b.notes.iter().min_by(|x, y| near(x).total_cmp(&near(y)))?;
            Some(NotePair {
                real: *r,
                computed: *c,
                pitch_percent: percent(r.hz, c.hz),
                duration_percent: (r.t60 > 0.0 && c.t60 > 0.0).then(|| percent(r.t60, c.t60)),
            })
        })
        .collect();
    let long = a.envelope_db.len().max(b.envelope_db.len()).max(1);
    let at = |e: &[f32], i: usize| e.get(i).copied().unwrap_or(-FLOOR);
    let envelope_db = (0..long)
        .map(|i| (at(&a.envelope_db, i) - at(&b.envelope_db, i)).abs())
        .sum::<f32>()
        / long as f32;
    Comparison {
        level_db: b.level_db - a.level_db,
        attack_ms: b.attack_ms - a.attack_ms,
        envelope_db,
        spectral_db: spectral_distance(real, computed),
        notes,
        real: a,
        computed: b,
    }
}

fn attack(clip: &Clip) -> f32 {
    let peak = clip.peak();
    let first = |share: f32| {
        clip.samples
            .iter()
            .position(|s| s.abs() >= share * peak)
            .unwrap_or(0)
    };
    1000.0 * (first(0.9) - first(0.1)) as f32 / clip.rate as f32
}

/// Notes d'un son, de la plus forte à la plus faible.
fn notes(samples: &[f32], rate: u32) -> Vec<Note> {
    // Une suite de zéros au bout : les raies d'un son court se lisent aussi finement.
    let mut padded = samples[..samples.len().min(POINTS)].to_vec();
    let used = padded.len().max(1);
    // Fenêtre qui part de l'attaque : les notes brèves y ont tout leur poids.
    for (i, s) in padded.iter_mut().enumerate() {
        *s *= 0.5 + 0.5 * (PI * i as f32 / used as f32).cos();
    }
    let power = spectrum::plain(&padded, POINTS);
    let hz = rate as f32 / POINTS as f32;
    let low = (20.0 / hz) as usize;
    let mut peaks: Vec<(f32, f32)> = (low.max(1)..power.len().max(1) - 1)
        .filter(|&i| power[i] > power[i - 1] && power[i] >= power[i + 1])
        .map(|i| {
            // Sommet de la parabole passant par les trois points.
            let [a, b, c] = [power[i - 1], power[i], power[i + 1]].map(db);
            let shift = 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-6);
            ((i as f32 + shift.clamp(-0.5, 0.5)) * hz, power[i])
        })
        .collect();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let Some(&(_, loudest)) = peaks.first() else {
        return Vec::new();
    };
    let mut kept: Vec<(f32, f32)> = Vec::new();
    for (f, p) in peaks {
        if kept.len() == NOTES || db(p) < db(loudest) - FAINT || p <= 0.0 {
            break;
        }
        if kept.iter().all(|(k, _)| (f / k).ln().abs() > APART) {
            kept.push((f, p));
        }
    }
    kept.iter()
        .map(|&(f, p)| Note {
            hz: f,
            db: db(p) - db(loudest),
            t60: duration(samples, rate, f),
        })
        .collect()
}

/// Temps mis par la note `hz` pour perdre 60 dB (s) : pente de son niveau, de −3 à −25 dB.
fn duration(samples: &[f32], rate: u32, hz: f32) -> f32 {
    let rate = rate as f32;
    // Assez long pour séparer des notes distantes de 3 %, assez court pour les brèves.
    let window = ((2.0 / (APART * hz)).clamp(0.008, 0.08) * rate) as usize;
    let hop = (window / 4).max(1);
    let turn = TAU * hz / rate;
    let mut levels = Vec::new();
    for start in (0..samples.len().saturating_sub(window))
        .step_by(hop)
        .take(600)
    {
        let (mut re, mut im) = (0.0_f32, 0.0_f32);
        for (i, s) in samples[start..start + window].iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f32 / window as f32).cos();
            let (sin, cos) = (turn * i as f32).sin_cos();
            re += s * w * cos;
            im += s * w * sin;
        }
        levels.push(db(re * re + im * im));
    }
    let Some((top, peak)) = levels
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return 0.0;
    };
    let line: Vec<(f32, f32)> = levels[top..]
        .iter()
        .enumerate()
        .skip_while(|(_, l)| **l > peak - 3.0)
        .take_while(|(_, l)| **l > peak - 25.0)
        .map(|(i, l)| (i as f32 * hop as f32 / rate, *l))
        .collect();
    if line.len() < 4 {
        return 0.0;
    }
    let n = line.len() as f32;
    let (mx, my) = (
        line.iter().map(|p| p.0).sum::<f32>() / n,
        line.iter().map(|p| p.1).sum::<f32>() / n,
    );
    let top: f32 = line.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let bottom: f32 = line.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let slope = top / bottom.max(1e-12);
    if slope < -1.0 { -60.0 / slope } else { 0.0 }
}

fn band_hz(i: usize) -> f32 {
    FIRST_BAND * 2.0_f32.powf(i as f32 / 3.0)
}

/// Énergie par tiers d'octave.
fn bands(samples: &[f32], rate: u32) -> [f32; BANDS] {
    let points = samples.len().clamp(1, POINTS).next_power_of_two();
    let power = spectrum::plain(&samples[..samples.len().min(points)], points);
    let hz = rate as f32 / points as f32;
    let mut out = [0.0; BANDS];
    for (i, p) in power.iter().enumerate().skip(1) {
        let place = (3.0 * (i as f32 * hz / FIRST_BAND).log2()).round();
        if place >= 0.0 && (place as usize) < BANDS {
            out[place as usize] += p;
        }
    }
    out
}

fn spectral_distance(a: &Clip, b: &Clip) -> f32 {
    let table = |clip: &Clip| -> Vec<f32> {
        let start = clip.onward();
        let step = (FRAME * clip.rate as f32) as usize;
        let raw: Vec<f32> = (0..FRAMES)
            .flat_map(|k| {
                let from = (k * step).min(start.len());
                bands(&start[from..(from + step).min(start.len())], clip.rate)
            })
            .collect();
        let total: f32 = raw.iter().sum::<f32>().max(1e-20);
        raw.iter().map(|p| db(p / total).max(-FLOOR)).collect()
    };
    let (a, b) = (table(a), table(b));
    // Là où les deux se taisent, il n'y a rien à comparer.
    let heard: Vec<f32> = a
        .iter()
        .zip(&b)
        .filter(|(x, y)| **x > -FLOOR || **y > -FLOOR)
        .map(|(x, y)| (x - y).abs())
        .collect();
    heard.iter().sum::<f32>() / heard.len().max(1) as f32
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ringing(notes: &[(f32, f32, f32)], gain: f32) -> Clip {
        let rate = 48_000;
        let samples = (0..rate * 2)
            .map(|i| {
                let t = i as f32 / rate as f32;
                gain * notes
                    .iter()
                    .map(|(hz, t60, a)| a * (TAU * hz * t).sin() * 10.0_f32.powf(-3.0 * t / t60))
                    .sum::<f32>()
            })
            .collect();
        Clip { rate, samples }
    }

    #[test]
    fn notes_and_durations_are_read_back() {
        let made = [(440.0, 1.2, 1.0), (1233.0, 0.6, 0.5), (3210.0, 0.25, 0.4)];
        let found = analyse(&ringing(&made, 0.3)).notes;
        for (hz, t60, _) in made {
            let note = found
                .iter()
                .find(|n| (n.hz / hz - 1.0).abs() < 0.002)
                .unwrap();
            assert!((note.t60 / t60 - 1.0).abs() < 0.03, "{hz} Hz : {note:?}");
        }
    }

    #[test]
    fn a_sound_is_at_no_distance_from_itself_and_level_is_told_apart() {
        let notes = [(500.0, 0.8, 1.0), (1700.0, 0.4, 0.6)];
        let (one, two) = (ringing(&notes, 0.2), ringing(&notes, 0.4));
        let same = compare(&one, &one);
        assert!(same.spectral_db < 1e-3 && same.envelope_db < 1e-3);
        let louder = compare(&one, &two);
        assert!((louder.level_db - 6.02).abs() < 0.05, "{}", louder.level_db);
        assert!(louder.spectral_db < 0.1, "{}", louder.spectral_db);
        let other = compare(&one, &ringing(&[(700.0, 0.2, 1.0)], 0.2));
        assert!(other.spectral_db > 5.0, "{}", other.spectral_db);
    }

    #[test]
    fn silence_and_tiny_clips_do_not_panic() {
        for samples in [vec![], vec![0.0; 3], vec![0.0; 9000], vec![1.0]] {
            let clip = Clip {
                rate: 48_000,
                samples,
            };
            let c = compare(&clip, &clip);
            assert!(c.spectral_db.is_finite() && c.level_db.is_finite());
        }
    }
}
