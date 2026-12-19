//! Interpolation des entités distantes : on affiche le passé récent (≈ 2 ticks) en
//! mélangeant les deux instantanés qui l'encadrent, d'où un mouvement fluide malgré la
//! latence, la gigue et les pertes.

use std::collections::VecDeque;

use se_ecs::Transform;

/// Nombre d'échantillons gardés par entité (≈ 1,6 s à 20 Hz).
const MAX_SAMPLES: usize = 32;
/// Écart (ticks) au-delà duquel l'entité est considérée immobile entre deux échantillons :
/// le serveur n'envoie que les changements (delta), et au loin un tick sur deux.
const MAX_GAP_TICKS: f64 = 3.0;

/// Positions reçues d'une entité, indexées par tick serveur.
#[derive(Debug, Clone, Default)]
pub struct InterpolationBuffer {
    samples: VecDeque<(f64, Transform)>,
}

impl InterpolationBuffer {
    /// Ajoute l'état au tick `tick` (ignoré s'il est plus ancien que le dernier reçu).
    pub fn push(&mut self, tick: f64, transform: Transform) {
        let Some(&(last_tick, last)) = self.samples.back() else {
            self.samples.push_back((tick, transform));
            return;
        };
        if last_tick >= tick {
            return;
        }
        if tick - last_tick > MAX_GAP_TICKS {
            // Immobile jusqu'au tick précédent : sans ce point, l'interpolation étalerait
            // le nouveau mouvement sur toute la durée d'immobilité.
            self.samples.push_back((tick - 2.0, last));
        }
        self.samples.push_back((tick, transform));
        while self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
    }

    /// État à afficher au tick (fractionnaire) `render_tick`.
    ///
    /// Avant le premier échantillon : le premier ; après le dernier : le dernier (pas
    /// d'extrapolation, un arrêt est plus agréable qu'un saut en arrière).
    #[must_use]
    pub fn sample(&self, render_tick: f64) -> Option<Transform> {
        let (first_tick, first) = self.samples.front()?;
        if render_tick <= *first_tick {
            return Some(*first);
        }
        for pair in self.samples.iter().zip(self.samples.iter().skip(1)) {
            let ((t0, a), (t1, b)) = pair;
            if render_tick <= *t1 {
                let alpha = ((render_tick - t0) / (t1 - t0)) as f32;
                return Some(a.lerp(b, alpha));
            }
        }
        self.samples.back().map(|(_, t)| *t)
    }

    /// Dernier tick reçu.
    #[must_use]
    pub fn latest_tick(&self) -> Option<f64> {
        self.samples.back().map(|(t, _)| *t)
    }

    /// Nombre d'échantillons.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// `true` si aucun échantillon.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// Estimation du tick serveur courant, lissée pour absorber la gigue.
#[derive(Debug, Clone, Default)]
pub struct ServerClock {
    estimate: Option<f64>,
}

impl ServerClock {
    /// Écart (ticks) au-delà duquel l'horloge est recalée d'un coup.
    const SNAP_TICKS: f64 = 10.0;

    /// Fait avancer l'horloge de `ticks` (temps réel écoulé × fréquence).
    pub fn advance(&mut self, ticks: f64) {
        if let Some(estimate) = &mut self.estimate {
            *estimate += ticks;
        }
    }

    /// Un instantané du tick `tick` vient d'arriver.
    pub fn observe(&mut self, tick: f64) {
        match &mut self.estimate {
            Some(estimate) if (tick - *estimate).abs() < Self::SNAP_TICKS => {
                // Correction douce : les instantanés en avance tirent l'horloge un peu
                // plus vite que ceux en retard ne la freinent (on suit le plus récent).
                let error = tick - *estimate;
                let gain = if error > 0.0 { 0.1 } else { 0.02 };
                *estimate += error * gain;
            }
            _ => self.estimate = Some(tick),
        }
    }

    /// Tick serveur estimé, `None` avant le premier instantané.
    #[must_use]
    pub fn now(&self) -> Option<f64> {
        self.estimate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_between_ticks() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        buffer.push(11.0, Transform::from_xy(1.0, 0.0));
        buffer.push(10.5, Transform::from_xy(9.0, 9.0)); // en retard : ignoré
        let mid = buffer.sample(10.25).unwrap();
        assert!((mid.translation.x - 0.25).abs() < 1e-5);
        assert_eq!(buffer.sample(5.0).unwrap().translation.x, 0.0);
        assert_eq!(buffer.sample(50.0).unwrap().translation.x, 1.0);
        assert_eq!(buffer.len(), 2);
    }

    #[test]
    fn long_gap_means_the_entity_was_still() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        buffer.push(30.0, Transform::from_xy(1.0, 0.0));
        assert_eq!(buffer.sample(20.0).unwrap().translation.x, 0.0);
        assert!((buffer.sample(29.0).unwrap().translation.x - 0.5).abs() < 1e-5);
    }

    #[test]
    fn clock_snaps_then_smooths() {
        let mut clock = ServerClock::default();
        assert!(clock.now().is_none());
        clock.observe(100.0);
        clock.advance(1.0);
        clock.observe(101.5);
        let now = clock.now().unwrap();
        assert!(now > 101.0 && now < 101.5, "{now}");
        clock.observe(500.0);
        assert_eq!(clock.now().unwrap(), 500.0);
    }
}
