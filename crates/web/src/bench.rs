//! Mesure de fluidité dans la page (`&bench=SECONDES`) : la partie se prépare, puis chaque image
//! est chronométrée. Lancée par l'exemple `mesure_navigateur`.

use serde::Serialize;

/// Temps laissé aux shaders, images et modèles pour se préparer une fois tout affiché (ms).
const WARM_UP_MS: f64 = 5_000.0;

/// Résultat d'une mesure.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BenchResult {
    /// De l'ouverture de la page à la première image de la partie (ms).
    pub first_image_ms: f64,
    /// De l'ouverture de la page à la carte complète, sans fichier en attente (ms).
    pub complete_ms: f64,
    /// Images mesurées.
    pub frames: usize,
    /// Images par seconde, en moyenne.
    pub fps: f64,
    /// Durée d'image médiane (ms).
    pub median_ms: f64,
    /// 99 images sur 100 durent moins que cela (ms).
    pub p99_ms: f64,
    /// Image la plus longue (ms).
    pub longest_ms: f64,
    /// Temps moyen passé par le processeur dans une image (ms).
    pub cpu_ms: f64,
}

/// Mesure en cours.
#[derive(Debug, Clone)]
pub struct Bench {
    length_ms: f64,
    first: Option<f64>,
    complete: Option<f64>,
    last: Option<f64>,
    frames: Vec<f64>,
    cpu: f64,
    done: bool,
}

impl Bench {
    /// Mesure de `seconds` secondes.
    #[must_use]
    pub fn new(seconds: f64) -> Self {
        Self {
            length_ms: seconds.clamp(1.0, 600.0) * 1_000.0,
            first: None,
            complete: None,
            last: None,
            frames: Vec::new(),
            cpu: 0.0,
            done: false,
        }
    }

    /// Une image dessinée à `now` (ms depuis l'ouverture de la page), en `cpu` ms de calcul.
    /// `playing` : la partie est à l'écran ; `loading` : fichiers attendus. Rend le résultat une
    /// seule fois, à la fin.
    pub fn frame(
        &mut self,
        now: f64,
        cpu: f64,
        playing: bool,
        loading: bool,
    ) -> Option<BenchResult> {
        if self.done || !playing {
            return None;
        }
        let first = *self.first.get_or_insert(now);
        if loading {
            self.complete = None;
            return None;
        }
        let complete = *self.complete.get_or_insert(now);
        if now - complete < WARM_UP_MS {
            return None;
        }
        if let Some(last) = self.last.replace(now) {
            self.frames.push(now - last);
            self.cpu += cpu;
        }
        let total: f64 = self.frames.iter().sum();
        if total < self.length_ms {
            return None;
        }
        self.done = true;
        let mut sorted = self.frames.clone();
        sorted.sort_by(f64::total_cmp);
        let at = |part: f64| {
            let rank = (sorted.len() as f64 * part) as usize;
            sorted
                .get(rank.min(sorted.len() - 1))
                .copied()
                .unwrap_or(0.0)
        };
        let count = sorted.len() as f64;
        Some(BenchResult {
            first_image_ms: first,
            complete_ms: complete,
            frames: sorted.len(),
            fps: count * 1_000.0 / total,
            median_ms: at(0.5),
            p99_ms: at(0.99),
            longest_ms: at(1.0),
            cpu_ms: self.cpu / count,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn measures_only_the_settled_game() {
        let mut bench = Bench::new(2.0);
        let (mut now, mut result) = (0.0, None);
        assert!(bench.frame(500.0, 1.0, false, false).is_none());
        while result.is_none() {
            now += if now < 4_000.0 { 100.0 } else { 10.0 };
            // Les fichiers finissent d'arriver à 3 s.
            result = bench.frame(now, 2.0, now > 900.0, now < 3_000.0);
        }
        let r = result.unwrap();
        assert_eq!((r.first_image_ms, r.complete_ms), (1_000.0, 3_000.0));
        assert!(
            (r.fps - 100.0).abs() < 0.01 && (r.cpu_ms - 2.0).abs() < 1e-9,
            "{r:?}"
        );
        assert_eq!((r.frames, r.median_ms, r.longest_ms), (200, 10.0, 10.0));
        assert!((now - 10_000.0).abs() < 11.0, "{now}");
        assert!(
            bench.frame(now + 10.0, 2.0, true, false).is_none(),
            "une seule fois"
        );
    }
}
