//! Pause entre deux images lentes, sur téléphone, pour écouter le système.
//!
//! winit ne lit qu'une commande d'Android par tour de boucle, et chaque tour dessine une image.
//! Quitter le jeu puis y revenir en envoie une douzaine : à 2 images par seconde, elles
//! attendent plus de 5 s, et Android déclare le jeu bloqué puis le ferme. Après une image lente,
//! la boucle tourne donc quelques millisecondes sans dessiner et vide toute la file.

use std::time::{Duration, Instant};

/// Au-dessous de cette durée, les commandes passent assez vite entre les images : pas de pause.
const SLOW_FRAME: Duration = Duration::from_millis(50);
/// Pause après une image lente : moins d'un dixième de sa durée.
const PAUSE: Duration = Duration::from_millis(5);

/// Moment où l'image suivante peut être dessinée.
#[derive(Debug)]
pub(crate) struct FrameGap {
    enabled: bool,
    last_frame: Option<Instant>,
    until: Option<Instant>,
}

impl FrameGap {
    /// Active sur téléphone seulement : ailleurs, le système ne ferme pas un jeu lent.
    pub(crate) const fn new() -> Self {
        Self {
            enabled: cfg!(target_os = "android"),
            last_frame: None,
            until: None,
        }
    }

    /// Une image vient d'être dessinée ; sa durée se compte depuis la fin de la précédente.
    pub(crate) fn frame_done(&mut self, now: Instant) {
        let slow = self
            .last_frame
            .is_some_and(|last| now.duration_since(last) >= SLOW_FRAME);
        self.last_frame = Some(now);
        self.until = (self.enabled && slow).then(|| now + PAUSE);
    }

    /// Fin de la pause en cours, `None` si l'image suivante peut être demandée.
    pub(crate) fn wait_until(&mut self, now: Instant) -> Option<Instant> {
        self.until = self.until.filter(|until| now < *until);
        self.until
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boucle de winit : une commande par tour, puis une image si elle est demandée. Renvoie
    /// l'attente de la dernière commande.
    fn last_command_waits(mut gap: FrameGap, commands: u32, frame: Duration) -> Duration {
        let start = Instant::now();
        let mut now = start;
        gap.frame_done(now);
        now += frame;
        gap.frame_done(now);
        for _ in 0..commands {
            now += Duration::from_micros(100);
            if gap.wait_until(now).is_none() {
                now += frame;
                gap.frame_done(now);
            }
        }
        now - start
    }

    fn on_a_phone() -> FrameGap {
        FrameGap {
            enabled: true,
            ..FrameGap::new()
        }
    }

    #[test]
    fn a_slow_game_still_answers_the_system_in_time() {
        let frame = Duration::from_millis(500);
        let without = FrameGap {
            enabled: false,
            ..FrameGap::new()
        };
        assert!(last_command_waits(without, 12, frame) > Duration::from_secs(5));
        assert!(last_command_waits(on_a_phone(), 12, frame) < Duration::from_millis(600));
    }

    #[test]
    fn a_fluid_game_never_pauses() {
        let mut gap = on_a_phone();
        let mut now = Instant::now();
        for _ in 0..100 {
            now += Duration::from_millis(16);
            gap.frame_done(now);
            assert_eq!(gap.wait_until(now), None);
        }
    }

    #[test]
    fn the_pause_ends_and_the_next_frame_is_drawn() {
        let mut gap = on_a_phone();
        let start = Instant::now();
        gap.frame_done(start);
        let end = start + Duration::from_millis(300);
        gap.frame_done(end);
        assert_eq!(gap.wait_until(end), Some(end + PAUSE));
        assert_eq!(gap.wait_until(end + PAUSE), None);
        assert_eq!(gap.wait_until(end), None, "une seule pause par image");
    }
}
