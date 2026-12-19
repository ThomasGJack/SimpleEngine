//! Mode sans fenêtre : serveur, tests, IA.

use std::time::{Duration, Instant};

use crate::Engine;

/// Réglages de [`run_headless`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeadlessOptions {
    /// S'arrête après ce nombre de ticks ; `None` = sans fin.
    pub max_ticks: Option<u64>,
    /// `true` : enchaîne les ticks sans attendre (tests, simulation accélérée).
    /// `false` : respecte la fréquence réelle (serveur).
    pub fast: bool,
}

/// Bilan d'une exécution headless.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadlessReport {
    /// Ticks exécutés.
    pub ticks: u64,
    /// Temps réel écoulé.
    pub elapsed: Duration,
}

/// Fait tourner la logique sans fenêtre ni GPU, puis rend la main.
///
/// En mode temps réel, chaque tick a une échéance absolue (`début + n × pas`) : les petits
/// retards ne s'accumulent pas.
pub fn run_headless(engine: &mut Engine, options: HeadlessOptions) -> HeadlessReport {
    let started = Instant::now();
    let step = engine.step();
    let mut ticks: u64 = 0;
    while options.max_ticks.is_none_or(|max| ticks < max) {
        engine.tick();
        ticks += 1;
        if !options.fast {
            let deadline = step.saturating_mul(u32::try_from(ticks).unwrap_or(u32::MAX));
            if let Some(wait) = deadline.checked_sub(started.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }
    HeadlessReport {
        ticks,
        elapsed: started.elapsed(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_mode_runs_exact_ticks() {
        let mut engine = Engine::new(20.0).unwrap();
        let report = run_headless(
            &mut engine,
            HeadlessOptions {
                max_ticks: Some(600),
                fast: true,
            },
        );
        assert_eq!(report.ticks, 600);
        assert_eq!(engine.tick_count(), 600);
    }

    #[test]
    fn realtime_mode_respects_rate() {
        let mut engine = Engine::new(200.0).unwrap();
        let report = run_headless(
            &mut engine,
            HeadlessOptions {
                max_ticks: Some(20),
                fast: false,
            },
        );
        // 20 ticks à 200 Hz = 100 ms au minimum.
        assert!(report.elapsed >= Duration::from_millis(95), "{report:?}");
    }
}
