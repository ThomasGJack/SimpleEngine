//! Phase 122 : le rendu continue sur son propre fil pendant qu'un tick est en cours.
//!
//! Le monde ECS et les scripts restent sur le fil principal (l'hôte Luau n'en change pas).
//! Quand un tick démarre, le moteur de rendu est prêté à un second fil : si le tick n'a pas
//! fini à l'heure de l'image suivante, ce fil dessine des images intermédiaires à partir de
//! l'état déjà extrait. Un tick court ne change donc rien ; un tick de 40 ms ne fait sauter
//! aucune image.
//!
//! Pour que le mouvement reste régulier et pas seulement la cadence, [`DisplayClock`] montre
//! le jeu avec un retard égal à la durée des ticks quand ils sont longs : l'état suivant est
//! prêt au moment où l'écran en a besoin. Sans fil (navigateur), tout se fait à la suite.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Attente la plus longue du fil de rendu avant de regarder si le tick est fini.
const NAP: Duration = Duration::from_micros(500);
/// Ticks plus courts : aucun retard d'affichage.
const LIGHT: Duration = Duration::from_millis(4);
/// Baisse la plus petite du retard à chaque tick plus court que prévu (l'accélération ne se
/// voit pas) ; très au-dessus de la durée utile, il baisse d'un vingtième de l'écart.
const EASE: Duration = Duration::from_micros(500);
const EASE_PART: u32 = 20;

/// Exécute `logic` sur ce fil et, tant qu'elle n'a pas fini, `draw` sur un autre à partir de
/// `due`, puis tous les `gap`. `draw` renvoie `true` si l'image a été montrée. Renvoie le
/// résultat de `logic` et l'instant de chaque image montrée.
pub fn run_beside<R>(
    due: Instant,
    gap: Duration,
    logic: impl FnOnce() -> R,
    draw: impl FnMut(Instant) -> bool + Send,
) -> (R, Vec<Instant>) {
    if cfg!(target_arch = "wasm32") {
        return (logic(), Vec::new());
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("rendu".to_owned())
            .spawn_scoped(scope, || draw_until(&done, due, gap, draw));
        // Dans tous les cas, même une panique de la logique : le fil de rendu s'arrête.
        let stop = StopOnDrop(&done);
        let result = logic();
        drop(stop);
        let shown = match worker.map(std::thread::ScopedJoinHandle::join) {
            Ok(Ok(shown)) => shown,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            // Pas de fil disponible : la logique s'est exécutée seule.
            Err(_) => Vec::new(),
        };
        (result, shown)
    })
}

struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn draw_until(
    done: &AtomicBool,
    mut due: Instant,
    gap: Duration,
    mut draw: impl FnMut(Instant) -> bool,
) -> Vec<Instant> {
    se_threads::game();
    let mut shown = Vec::new();
    while !done.load(Ordering::Acquire) {
        let now = Instant::now();
        if now < due {
            std::thread::sleep((due - now).min(NAP));
            continue;
        }
        if draw(now) {
            shown.push(Instant::now());
        }
        due = now + gap;
    }
    shown
}

/// Horloge de l'affichage : quelle position entre deux ticks montrer à un instant donné.
///
/// Une position compte en ticks : `n - 1 + alpha` pour un monde au tick `n`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DisplayClock {
    lag: Duration,
}

impl DisplayClock {
    /// Retard de l'affichage sur la logique.
    #[must_use]
    pub fn lag(&self) -> Duration {
        self.lag
    }

    /// Un tick (et la préparation de l'image qui suit) a pris `spent`, pour un pas de `step`.
    pub fn ticked(&mut self, spent: Duration, step: Duration) {
        let wanted = if spent < LIGHT { Duration::ZERO } else { spent };
        let ease = EASE.max(self.lag.saturating_sub(wanted) / EASE_PART);
        self.lag = wanted.max(self.lag.saturating_sub(ease)).min(step);
        if self.lag < LIGHT {
            self.lag = Duration::ZERO;
        }
    }

    /// Position à montrer : `position` est celle de la logique au début de l'image, `since`
    /// le temps passé depuis, `speed` la vitesse du jeu (1 : temps réel). Au ralenti, le retard
    /// en temps réel ne vaut qu'une petite part de tick.
    #[must_use]
    pub fn shown(&self, position: f64, since: Duration, step: Duration, speed: f64) -> f64 {
        if self.lag.is_zero() {
            return position;
        }
        position
            + speed * (since.as_secs_f64() - self.lag.as_secs_f64()) / step.as_secs_f64().max(1e-6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_tick_does_not_stop_the_images() {
        let start = Instant::now();
        let gap = Duration::from_millis(10);
        let (value, shown) = run_beside(
            start + gap,
            gap,
            || {
                std::thread::sleep(Duration::from_millis(100));
                42
            },
            |_| true,
        );
        assert_eq!(value, 42);
        assert!((5..=10).contains(&shown.len()), "{} images", shown.len());
    }

    #[test]
    fn a_short_tick_draws_nothing_and_a_panic_does_not_block() {
        let due = Instant::now() + Duration::from_millis(500);
        let gap = Duration::from_millis(10);
        let start = Instant::now();
        let ((), shown) = run_beside(due, gap, || {}, |_| true);
        assert!(shown.is_empty());
        assert!(start.elapsed() < Duration::from_millis(300));
        let caught = std::panic::catch_unwind(|| {
            run_beside(due, gap, || panic!("tick"), |_| true);
        });
        assert!(caught.is_err());
    }

    /// Ticks de 40 ms toutes les 50 ms, image toutes les 16,7 ms : le mouvement avance à la
    /// même vitesse à chaque image, sans arrêt ni retour en arrière.
    #[test]
    fn heavy_ticks_keep_a_steady_motion() {
        let step = Duration::from_millis(50);
        let heavy = Duration::from_millis(40);
        let mut clock = DisplayClock::default();
        clock.ticked(heavy, step);
        let mut last: Option<f64> = None;
        for image in 0..200u32 {
            let t = Duration::from_micros(16_667) * image;
            // Tick lancé à chaque multiple de 50 ms, résultat 40 ms plus tard.
            let ready = (t.saturating_sub(heavy).as_secs_f64() / 0.05).floor();
            let logic = t.as_secs_f64() / 0.05;
            let shown = clock.shown(logic, Duration::ZERO, step, 1.0);
            if t > step {
                assert!(shown <= ready + 1.0 + 1e-6 && shown >= ready - 1e-6);
            }
            if let Some(last) = last {
                assert!((shown - last - 1.0 / 3.0).abs() < 1e-3, "{last} → {shown}");
            }
            last = Some(shown);
        }
    }

    /// Au ralenti ×100, un tick dure cinq secondes à l'écran : le retard n'en fige pas l'image.
    #[test]
    fn slow_motion_is_not_frozen_by_the_lag() {
        let step = Duration::from_millis(50);
        let mut clock = DisplayClock::default();
        clock.ticked(step, step);
        for alpha in [0.1, 0.5, 0.9] {
            let shown = clock.shown(alpha, Duration::ZERO, step, 0.01);
            assert!((shown - (alpha - 0.01)).abs() < 1e-9, "{alpha} → {shown}");
        }
    }

    #[test]
    fn the_lag_follows_the_ticks_and_goes_away() {
        let step = Duration::from_millis(50);
        let mut clock = DisplayClock::default();
        clock.ticked(Duration::from_millis(2), step);
        assert!(
            clock.lag().is_zero(),
            "un tick court n'ajoute pas de retard"
        );
        clock.ticked(Duration::from_millis(40), step);
        assert_eq!(clock.lag(), Duration::from_millis(40));
        clock.ticked(Duration::from_millis(500), step);
        assert_eq!(clock.lag(), step, "au plus un tick");
        for _ in 0..100 {
            clock.ticked(Duration::from_millis(1), step);
        }
        assert!(clock.lag().is_zero());
    }

    /// Un pic de chargement ne laisse pas un long retard : il a disparu en deux secondes.
    #[test]
    fn a_loading_spike_is_soon_forgotten() {
        let (turn, most) = (Duration::from_millis(45), Duration::from_millis(250));
        let mut clock = DisplayClock::default();
        clock.ticked(most, most);
        for _ in 0..45 {
            clock.ticked(turn, most);
        }
        assert!(clock.lag() < Duration::from_millis(70), "{:?}", clock.lag());
    }
}
