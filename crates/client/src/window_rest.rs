//! Repos d'un jeu que personne ne voit : fenêtre réduite, ou entièrement cachée quand le système
//! le dit.
//!
//! Une fenêtre réduite n'attend plus l'écran : sans ce repos, la boucle tournait à vide aussi vite
//! que possible et occupait un cœur entier. Au repos, rien n'est dessiné et la boucle ne tourne
//! que toutes les [`REST_PERIOD`]. La partie continue au même rythme (ticks, sons, voix, réseau) :
//! un joueur en ligne reste connecté.

use std::time::{Duration, Instant};

use winit::event::WindowEvent;
use winit::window::Window;

/// Temps entre deux tours au repos : celui d'un paquet de voix, et moins qu'un tick.
pub const REST_PERIOD: Duration = Duration::from_millis(20);
/// Sous X11, demander si la fenêtre est réduite est une question au serveur d'affichage.
const ASK_EVERY: Duration = Duration::from_millis(250);

/// Dit si la fenêtre se voit, et quand jouer le tour suivant sinon.
#[derive(Debug, Default)]
pub struct WindowRest {
    minimized: bool,
    occluded: bool,
    asked: Option<Instant>,
    next: Option<Instant>,
}

impl WindowRest {
    /// À appeler pour chaque événement de la fenêtre.
    pub fn event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::Occluded(occluded) => self.occluded = *occluded,
            // La fenêtre change peut-être d'état : la réponse gardée ne vaut plus.
            WindowEvent::Focused(_) | WindowEvent::Resized(_) => self.asked = None,
            _ => {}
        }
    }

    /// À appeler à chaque tour de boucle. `true` quand personne ne voit la fenêtre.
    pub fn update(&mut self, window: &Window, now: Instant) -> bool {
        // Dans une page ou sur téléphone, le navigateur et le système arrêtent déjà le jeu.
        if cfg!(any(target_family = "wasm", target_os = "android")) {
            return false;
        }
        if self.must_ask(now) {
            self.asked = Some(now);
            self.minimized = window.is_minimized().unwrap_or(false);
        }
        self.resting()
    }

    fn must_ask(&self, now: Instant) -> bool {
        // Réduite, on guette son retour à chaque tour : il y en a peu.
        self.minimized
            || self
                .asked
                .is_none_or(|asked| now.duration_since(asked) >= ASK_EVERY)
    }

    /// Personne ne voit la fenêtre.
    #[must_use]
    pub const fn resting(&self) -> bool {
        self.minimized || self.occluded
    }

    /// Au repos, `true` si un tour est à jouer maintenant.
    pub fn due(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|next| now < next) {
            return false;
        }
        // Cadence tenue à partir du tour prévu ; après un retard, elle repart de maintenant.
        let next = self.next.map_or(now, |next| next) + REST_PERIOD;
        self.next = Some(if next <= now { now + REST_PERIOD } else { next });
        true
    }

    /// Moment du tour suivant.
    #[must_use]
    pub fn wake_at(&self, now: Instant) -> Instant {
        self.next.unwrap_or(now)
    }

    /// La fenêtre se voit : `true` la première fois après un repos.
    pub fn woke(&mut self) -> bool {
        self.next.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_window_rests_until_it_is_seen_again() {
        let mut rest = WindowRest::default();
        assert!(!rest.resting());
        rest.event(&WindowEvent::Occluded(true));
        assert!(rest.resting());
        assert!(rest.due(Instant::now()));
        rest.event(&WindowEvent::Occluded(false));
        assert!(!rest.resting());
        assert!(rest.woke());
        assert!(!rest.woke());
    }

    /// 50 tours par seconde, même réveillé entre-temps par des événements.
    #[test]
    fn a_resting_game_runs_fifty_times_a_second() {
        let mut rest = WindowRest::default();
        let start = Instant::now();
        let turns = (0..1000)
            .filter(|ms| rest.due(start + Duration::from_millis(*ms)))
            .count();
        assert_eq!(turns, 50);
    }

    /// Un long arrêt ne déclenche pas une rafale de tours.
    #[test]
    fn a_late_turn_is_not_followed_by_a_burst() {
        let mut rest = WindowRest::default();
        let start = Instant::now();
        assert!(rest.due(start));
        let late = start + Duration::from_secs(3);
        assert!(rest.due(late));
        assert!(!rest.due(late));
        assert_eq!(rest.wake_at(late), late + REST_PERIOD);
    }

    #[test]
    fn a_change_of_the_window_is_checked_at_once() {
        let now = Instant::now();
        let mut rest = WindowRest {
            asked: Some(now),
            ..WindowRest::default()
        };
        assert!(!rest.must_ask(now));
        rest.event(&WindowEvent::Focused(false));
        assert!(rest.must_ask(now));
    }
}
