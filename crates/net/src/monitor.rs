//! Santé de la connexion vue du client (phase 140) : mesures en continu pour le graphique
//! réseau à l'écran, l'essai `net_probe` et les journaux.

use std::collections::VecDeque;

use serde::Serialize;

/// Intervalle entre deux mesures (s).
pub const SAMPLE_SECONDS: f64 = 0.1;
/// Mesures gardées (12 s).
pub const HISTORY: usize = 120;

/// Mesure prise toutes les [`SAMPLE_SECONDS`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct NetSample {
    /// Aller-retour (ms).
    pub rtt_ms: f32,
    /// Retard d'affichage des autres entités (ms).
    pub delay_ms: f32,
    /// Variation du temps d'arrivée des instantanés (± ms).
    pub jitter_ms: f32,
    /// Instantanés attendus depuis la mesure précédente.
    pub expected: u32,
    /// Parmi eux, ceux qui manquaient à l'arrivée du suivant (perdus ou en retard).
    pub missing: u32,
    /// Instantanés arrivés après un plus récent : en retard, pas perdus.
    pub late: u32,
    /// Entités dont le mouvement est prolongé, faute de nouvelles.
    pub extended: u32,
    /// Débit reçu (octets/s).
    pub received: f32,
    /// Débit envoyé (octets/s).
    pub sent: f32,
}

/// État général de la connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetQuality {
    /// Rien à signaler.
    Good,
    /// Gigue ou pertes compensées, sans effet visible.
    Fair,
    /// Trop de pertes ou de latence : le jeu répond moins bien.
    Poor,
}

impl NetQuality {
    /// Mot affiché au joueur.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Good => "bonne",
            Self::Fair => "moyenne",
            Self::Poor => "mauvaise",
        }
    }
}

/// Bilan des [`HISTORY`] dernières mesures.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct NetHealth {
    /// État général.
    pub quality: NetQuality,
    /// Aller-retour (ms).
    pub rtt_ms: f32,
    /// Variation du temps d'arrivée (± ms).
    pub jitter_ms: f32,
    /// Retard d'affichage des autres entités (ms).
    pub delay_ms: f32,
    /// Instantanés perdus (%).
    pub loss_percent: f32,
    /// Instantanés arrivés trop tard pour servir (%).
    pub late_percent: f32,
    /// Part du temps où au moins une entité a son mouvement prolongé (%).
    pub extended_percent: f32,
    /// Débit reçu (Ko/s).
    pub received_kb: f32,
    /// Débit envoyé (Ko/s).
    pub sent_kb: f32,
}

/// Mesures d'une connexion.
#[derive(Debug, Clone, Default)]
pub struct ConnectionMonitor {
    samples: VecDeque<NetSample>,
    elapsed: f64,
    expected: u32,
    missing: u32,
    late: u32,
}

impl ConnectionMonitor {
    /// Un instantané est arrivé, `gap` ticks après le précédent (1 : aucun ne manque).
    pub fn received(&mut self, gap: u32) {
        self.expected += gap;
        self.missing += gap.saturating_sub(1);
    }

    /// Un instantané est arrivé après un plus récent.
    pub fn received_late(&mut self) {
        self.late += 1;
    }

    /// Avance de `dt` secondes ; `true` : c'est le moment de donner une mesure à [`Self::push`].
    pub fn advance(&mut self, dt: f64) -> bool {
        self.elapsed += dt;
        if self.elapsed < SAMPLE_SECONDS {
            return false;
        }
        self.elapsed = (self.elapsed - SAMPLE_SECONDS).min(SAMPLE_SECONDS);
        true
    }

    /// Range une mesure ; les instantanés comptés depuis la précédente y sont ajoutés.
    pub fn push(&mut self, mut sample: NetSample) {
        sample.expected = std::mem::take(&mut self.expected);
        sample.missing = std::mem::take(&mut self.missing);
        sample.late = std::mem::take(&mut self.late);
        self.samples.push_back(sample);
        while self.samples.len() > HISTORY {
            self.samples.pop_front();
        }
    }

    /// Mesures, de la plus ancienne à la plus récente.
    #[must_use]
    pub fn samples(&self) -> &VecDeque<NetSample> {
        &self.samples
    }

    /// Bilan, `None` avant la première mesure.
    #[must_use]
    pub fn health(&self) -> Option<NetHealth> {
        let last = self.samples.back()?;
        let sum = |f: fn(&NetSample) -> u32| self.samples.iter().map(f).sum::<u32>() as f32;
        let expected = sum(|s| s.expected).max(1.0);
        let late = sum(|s| s.late);
        let loss_percent = 100.0 * (sum(|s| s.missing) - late).max(0.0) / expected;
        let extended = sum(|s| u32::from(s.extended > 0));
        let quality = if loss_percent > 15.0 || last.rtt_ms > 250.0 || last.jitter_ms > 80.0 {
            NetQuality::Poor
        } else if loss_percent > 1.5 || last.rtt_ms > 120.0 || last.jitter_ms > 20.0 {
            NetQuality::Fair
        } else {
            NetQuality::Good
        };
        Some(NetHealth {
            quality,
            rtt_ms: last.rtt_ms,
            jitter_ms: last.jitter_ms,
            delay_ms: last.delay_ms,
            loss_percent,
            late_percent: 100.0 * late / expected,
            extended_percent: 100.0 * extended / self.samples.len() as f32,
            received_kb: last.received / 1000.0,
            sent_kb: last.sent / 1000.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_counts_missing_snapshots() {
        let mut monitor = ConnectionMonitor::default();
        assert!(monitor.health().is_none());
        for i in 0..200 {
            // Un instantané sur dix manque.
            if i % 10 != 9 {
                monitor.received(if i > 0 && i % 10 == 0 { 2 } else { 1 });
            }
            if monitor.advance(0.05) {
                monitor.push(NetSample {
                    rtt_ms: 50.0,
                    ..NetSample::default()
                });
            }
        }
        let health = monitor.health().unwrap();
        assert!((health.loss_percent - 10.0).abs() < 1.5, "{health:?}");
        assert_eq!(health.quality, NetQuality::Fair);
        assert!(monitor.samples().len() <= HISTORY);
        // En retard, mais arrivés : pas des pertes.
        for _ in 0..6 {
            monitor.received_late();
        }
        monitor.push(NetSample::default());
        let after = monitor.health().unwrap();
        assert!(after.late_percent > 1.0 && after.loss_percent < health.loss_percent - 1.0);
    }
}
