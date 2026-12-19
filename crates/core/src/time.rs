//! Horloge à pas fixe : accumule le temps réel et dit combien de ticks logiques exécuter.

use std::time::Duration;

use crate::CoreError;

/// Accumulateur de temps pour une logique à pas fixe.
///
/// À chaque image, [`FixedClock::accumulate`] reçoit le temps écoulé et renvoie le nombre de
/// ticks à exécuter ; [`FixedClock::alpha`] donne ensuite la fraction de tick restante, qui
/// sert à interpoler le rendu entre l'état précédent et l'état courant.
#[derive(Debug, Clone, PartialEq)]
pub struct FixedClock {
    step: Duration,
    accumulator: Duration,
    max_ticks_per_update: u32,
}

impl FixedClock {
    /// Nombre maximal de ticks rattrapés en une fois (évite la « spirale de la mort »
    /// si une image prend trop de temps : le retard au-delà est abandonné).
    pub const DEFAULT_MAX_TICKS_PER_UPDATE: u32 = 5;

    /// Horloge à `rate_hz` ticks par seconde.
    ///
    /// # Errors
    /// [`CoreError::InvalidTickRate`] si la fréquence n'est pas entre 1 et 1000 Hz.
    pub fn from_hz(rate_hz: f64) -> Result<Self, CoreError> {
        if !(1.0..=1000.0).contains(&rate_hz) {
            return Err(CoreError::InvalidTickRate(rate_hz));
        }
        Ok(Self {
            step: Duration::from_secs_f64(1.0 / rate_hz),
            accumulator: Duration::ZERO,
            max_ticks_per_update: Self::DEFAULT_MAX_TICKS_PER_UPDATE,
        })
    }

    /// Durée d'un tick.
    #[must_use]
    pub fn step(&self) -> Duration {
        self.step
    }

    /// Ajoute `elapsed` et renvoie le nombre de ticks à exécuter maintenant.
    pub fn accumulate(&mut self, elapsed: Duration) -> u32 {
        self.accumulator += elapsed;
        let mut ticks = 0;
        while self.accumulator >= self.step {
            self.accumulator -= self.step;
            ticks += 1;
            if ticks == self.max_ticks_per_update {
                // Retard trop grand : on garde seulement la fraction de tick en cours.
                self.accumulator = Duration::from_nanos(
                    (self.accumulator.as_nanos() % self.step.as_nanos().max(1)) as u64,
                );
                break;
            }
        }
        ticks
    }

    /// Fraction du tick suivant déjà écoulée, dans `[0, 1)`.
    #[must_use]
    pub fn alpha(&self) -> f32 {
        (self.accumulator.as_secs_f64() / self.step.as_secs_f64()) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_hz_runs_one_tick_per_50_ms() {
        let mut clock = FixedClock::from_hz(20.0).unwrap();
        assert_eq!(clock.accumulate(Duration::from_millis(30)), 0);
        assert!((clock.alpha() - 0.6).abs() < 1e-4);
        assert_eq!(clock.accumulate(Duration::from_millis(30)), 1);
        assert!((clock.alpha() - 0.2).abs() < 1e-4);
        assert_eq!(clock.accumulate(Duration::from_millis(100)), 2);
    }

    #[test]
    fn long_frame_is_capped() {
        let mut clock = FixedClock::from_hz(20.0).unwrap();
        assert_eq!(
            clock.accumulate(Duration::from_secs(10)),
            FixedClock::DEFAULT_MAX_TICKS_PER_UPDATE
        );
        assert!(clock.alpha() < 1.0);
        assert_eq!(clock.accumulate(Duration::ZERO), 0);
    }

    #[test]
    fn invalid_rates_are_refused() {
        assert!(FixedClock::from_hz(0.0).is_err());
        assert!(FixedClock::from_hz(f64::NAN).is_err());
        let err = FixedClock::from_hz(5000.0).unwrap_err().to_string();
        assert!(err.contains("5000") && err.contains("1 et 1000"), "{err}");
    }
}
