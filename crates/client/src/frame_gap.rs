//! Pause entre deux images lentes, sur téléphone, pour écouter le système.
//!
//! winit ne lit qu'une commande d'Android par tour de boucle, et chaque tour dessine une image.
//! Quitter le jeu puis y revenir en envoie une douzaine : à 2 images par seconde, elles
//! attendent plus de 5 s, et Android déclare le jeu bloqué puis le ferme. Après une image lente,
//! la boucle tourne donc quelques millisecondes sans dessiner et vide toute la file.
//!
//! Android n'envoie souvent la commande suivante qu'une fois la précédente lue. Sur une machine
//! surchargée, elle arrive après ces quelques millisecondes, et chacune attend encore une image
//! entière. Après une image très lente, la pause est donc plus longue, et une commande reçue la
//! prolonge.

use std::time::{Duration, Instant};

/// Au-dessous de cette durée, les commandes passent assez vite entre les images : pas de pause.
const SLOW_FRAME: Duration = Duration::from_millis(50);
/// Pause après une image lente : moins d'un dixième de sa durée.
const PAUSE: Duration = Duration::from_millis(5);
/// À partir de cette durée, une douzaine de commandes lues une par une dépasseraient le délai
/// d'Android : la pause suit la durée de l'image.
const VERY_SLOW_FRAME: Duration = Duration::from_millis(250);
/// Part d'une image très lente, puis durée la plus longue, d'une pause.
const PAUSE_PART: u32 = 10;
const LONGEST_PAUSE: Duration = Duration::from_millis(200);
/// Une pause prolongée par des commandes dure au plus ce nombre de pauses.
const EXTENSIONS: u32 = 3;
/// Images signalées dans le journal du téléphone, avec ce qui les a retardées.
const REPORTED_FRAME: Duration = Duration::from_secs(2);

/// Moment où l'image suivante peut être dessinée.
#[derive(Debug)]
pub(crate) struct FrameGap {
    enabled: bool,
    last_frame: Option<Instant>,
    until: Option<Instant>,
    /// Durée de la pause, et moment qu'elle ne dépasse pas même prolongée.
    rest: Duration,
    limit: Option<Instant>,
    /// Étapes finies de l'image en cours, et début de la suivante.
    steps: Vec<(&'static str, Duration)>,
    step_started: Option<Instant>,
}

impl FrameGap {
    /// Active sur téléphone seulement : ailleurs, le système ne ferme pas un jeu lent.
    pub(crate) const fn new() -> Self {
        Self {
            enabled: cfg!(target_os = "android"),
            last_frame: None,
            until: None,
            rest: PAUSE,
            limit: None,
            steps: Vec::new(),
            step_started: None,
        }
    }

    /// Une image commence.
    pub(crate) fn frame_started(&mut self, now: Instant) {
        self.steps.clear();
        self.step_started = Some(now);
    }

    /// L'étape `name` de l'image en cours est finie.
    pub(crate) fn step_done(&mut self, name: &'static str, now: Instant) {
        if let Some(started) = self.step_started.replace(now) {
            self.steps.push((name, now.duration_since(started)));
        }
    }

    /// Une image vient d'être dessinée ; sa durée se compte depuis la fin de la précédente.
    pub(crate) fn frame_done(&mut self, now: Instant) {
        self.step_done("reste", now);
        if self.enabled
            && let Some(report) = self.report()
        {
            println!("{report}");
        }
        let took = self
            .last_frame
            .map_or(Duration::ZERO, |last| now.duration_since(last));
        self.last_frame = Some(now);
        self.rest = if took < VERY_SLOW_FRAME {
            PAUSE
        } else {
            (took / PAUSE_PART).min(LONGEST_PAUSE)
        };
        let slow = self.enabled && took >= SLOW_FRAME;
        self.until = slow.then(|| now + self.rest);
        self.limit = (took >= VERY_SLOW_FRAME).then(|| now + self.rest * EXTENSIONS);
    }

    /// Fin de la pause en cours, `None` si l'image suivante peut être demandée. Appelé avant la
    /// fin, c'est que le système vient de parler : il a peut-être autre chose à dire.
    pub(crate) fn wait_until(&mut self, now: Instant) -> Option<Instant> {
        self.until = self.until.filter(|until| now < *until);
        if let (Some(until), Some(limit)) = (&mut self.until, self.limit) {
            *until = (now + self.rest).min(limit).max(*until);
        }
        self.until
    }

    /// Durée et étapes de l'image finie, si elle a duré assez pour qu'Android s'impatiente.
    fn report(&self) -> Option<String> {
        let total: Duration = self.steps.iter().map(|(_, time)| *time).sum();
        (total >= REPORTED_FRAME).then(|| {
            let steps: Vec<_> = self
                .steps
                .iter()
                .map(|(name, time)| format!("{name} {:.1} s", time.as_secs_f32()))
                .collect();
            format!(
                "image très lente : {:.1} s ({})",
                total.as_secs_f32(),
                steps.join(", ")
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boucle de winit : une commande par tour, puis une image si elle est demandée. Renvoie
    /// l'attente de la dernière commande. `every` : temps qu'Android met à envoyer la suivante.
    fn last_command_waits(
        mut gap: FrameGap,
        commands: u32,
        frame: Duration,
        every: Duration,
    ) -> Duration {
        let start = Instant::now();
        let mut now = start;
        gap.frame_done(now);
        now += frame;
        gap.frame_done(now);
        for _ in 0..commands {
            now += every;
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
        let every = Duration::from_micros(100);
        let without = FrameGap {
            enabled: false,
            ..FrameGap::new()
        };
        assert!(last_command_waits(without, 12, frame, every) > Duration::from_secs(5));
        assert!(last_command_waits(on_a_phone(), 12, frame, every) < Duration::from_millis(600));
    }

    /// Émulateur surchargé : 1,5 s par image, et 40 ms avant chaque nouvelle commande.
    #[test]
    fn commands_that_come_one_by_one_do_not_wait_for_a_frame_each() {
        let waited = last_command_waits(
            on_a_phone(),
            12,
            Duration::from_millis(1500),
            Duration::from_millis(40),
        );
        assert!(waited < Duration::from_secs(4), "{waited:?}");
    }

    /// Un doigt qui bouge réveille la boucle sans arrêt : l'image suivante vient quand même.
    #[test]
    fn endless_events_do_not_stop_the_game() {
        let mut gap = on_a_phone();
        let start = Instant::now();
        gap.frame_done(start);
        let end = start + Duration::from_secs(1);
        gap.frame_done(end);
        let mut now = end;
        while gap.wait_until(now).is_some() {
            now += Duration::from_millis(8);
        }
        assert!(now - end < Duration::from_millis(320), "{:?}", now - end);
    }

    #[test]
    fn a_very_slow_frame_says_what_took_time() {
        let mut gap = FrameGap::new();
        let start = Instant::now();
        gap.frame_started(start);
        gap.step_done("logique", start + Duration::from_millis(500));
        gap.step_done("dessin", start + Duration::from_millis(3500));
        assert_eq!(
            gap.report().as_deref(),
            Some("image très lente : 3.5 s (logique 0.5 s, dessin 3.0 s)")
        );
        gap.frame_started(start);
        gap.step_done("logique", start + Duration::from_millis(500));
        assert_eq!(gap.report(), None);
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
        let end = start + Duration::from_millis(100);
        gap.frame_done(end);
        assert_eq!(gap.wait_until(end), Some(end + PAUSE));
        assert_eq!(gap.wait_until(end + PAUSE), None);
        assert_eq!(gap.wait_until(end), None, "une seule pause par image");
    }
}
