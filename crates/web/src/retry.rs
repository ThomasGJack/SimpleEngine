//! Quand retenter une connexion perdue ou refusée : même durée que le client PC, et en
//! alternant les transports (un réseau d'entreprise bloque souvent l'UDP de WebTransport, et un
//! serveur redémarré change son certificat).

/// Durée pendant laquelle on retente (ms), la même que sur PC.
const WINDOW_MS: f64 = 120_000.0;
/// Attente entre deux tentatives (ms).
const DELAY_MS: f64 = 1_000.0;
/// Une tentative sans réponse est abandonnée après ce délai (ms).
const PATIENCE_MS: f64 = 8_000.0;

/// Tentatives de reconnexion.
#[derive(Debug, Clone, Default)]
pub struct Retry {
    /// Coupure (ms).
    since: Option<f64>,
    /// Tentatives déjà faites.
    attempts: u32,
    /// Moment (ms) de la prochaine tentative, ou de l'abandon de celle en cours.
    next: f64,
}

impl Retry {
    /// La connexion est coupée : numéro (dès 1) de la tentative à lancer maintenant, s'il y a
    /// lieu.
    pub fn due(&mut self, now: f64) -> Option<u32> {
        if self.since.is_none() {
            self.since = Some(now);
            self.next = now + DELAY_MS;
            return None;
        }
        if now < self.next || self.gave_up(now) {
            return None;
        }
        self.attempts += 1;
        self.next = now + PATIENCE_MS;
        Some(self.attempts)
    }

    /// La tentative en cours a échoué : la suivante n'attend pas la fin du délai.
    pub fn failed(&mut self, now: f64) {
        self.next = self.next.min(now + DELAY_MS);
    }

    /// Le serveur a répondu (file d'attente, accueil en cours) : on lui laisse le temps.
    pub fn answered(&mut self, now: f64) {
        self.next = now + PATIENCE_MS;
        self.since = Some(now);
    }

    /// Reconnecté.
    pub fn done(&mut self) {
        *self = Self::default();
    }

    /// Plus aucune tentative.
    #[must_use]
    pub fn gave_up(&self, now: f64) -> bool {
        self.since.is_some_and(|since| now - since > WINDOW_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_then_gives_up() {
        let mut retry = Retry::default();
        assert_eq!(retry.due(0.0), None);
        assert_eq!(retry.due(500.0), None);
        assert_eq!(retry.due(1_000.0), Some(1));
        assert_eq!(retry.due(1_100.0), None, "tentative en cours");
        retry.failed(1_200.0);
        assert_eq!(retry.due(2_200.0), Some(2));
        assert_eq!(retry.due(10_200.0), Some(3), "sans réponse : abandonnée");
        assert_eq!(retry.due(130_000.0), None);
        assert!(retry.gave_up(130_000.0));
        retry.done();
        assert!(!retry.gave_up(130_000.0));
    }

    #[test]
    fn a_queue_is_not_abandoned() {
        let mut retry = Retry::default();
        retry.due(0.0);
        assert_eq!(retry.due(1_000.0), Some(1));
        for t in 0..300 {
            let now = 1_000.0 + f64::from(t) * 1_000.0;
            retry.answered(now);
            assert_eq!(retry.due(now + 500.0), None);
        }
    }
}
