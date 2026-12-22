//! Déroulé d'un essai d'endurance : durée, joueurs, coupures.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Coupure provoquée pendant l'essai.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// Réseau des joueurs coupé 1 s : personne ne doit être déconnecté.
    NetworkBlink,
    /// Réseau coupé 6 s : les joueurs reviennent avant que le serveur les croie partis.
    NetworkShort,
    /// Réseau coupé 25 s : les joueurs sont partis pour le serveur, puis reviennent.
    NetworkLong,
    /// La base ferme ses connexions et les refuse pendant 20 s.
    DatabaseClosed,
    /// La base ne répond plus pendant 25 s, connexions ouvertes.
    DatabaseFrozen,
    /// Serveur tué net, puis relancé.
    ServerKilled,
    /// Serveur redémarré par une mise à jour annoncée.
    ServerUpdated,
    /// Base coupée, serveur tué pendant la coupure : le cas le plus dur.
    ServerKilledWithoutDatabase,
}

impl Cut {
    const LIGHT: [Self; 5] = [
        Self::NetworkShort,
        Self::DatabaseClosed,
        Self::NetworkLong,
        Self::DatabaseFrozen,
        Self::NetworkBlink,
    ];
    const RESTARTS: [Self; 3] = [
        Self::ServerKilled,
        Self::ServerKilledWithoutDatabase,
        Self::ServerUpdated,
    ];

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::NetworkBlink => "réseau coupé 1 s",
            Self::NetworkShort => "réseau coupé 6 s",
            Self::NetworkLong => "réseau coupé 25 s",
            Self::DatabaseClosed => "base coupée 20 s",
            Self::DatabaseFrozen => "base figée 25 s",
            Self::ServerKilled => "serveur tué",
            Self::ServerUpdated => "serveur mis à jour",
            Self::ServerKilledWithoutDatabase => "serveur tué, base coupée",
        }
    }

    /// Durée de la coupure elle-même (un serveur tué est relancé aussitôt).
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::NetworkBlink => 1,
            Self::NetworkShort => 6,
            Self::NetworkLong => 25,
            Self::DatabaseClosed | Self::ServerKilledWithoutDatabase => 20,
            Self::DatabaseFrozen => 25,
            Self::ServerKilled | Self::ServerUpdated => 0,
        })
    }

    /// Les joueurs peuvent-ils être déconnectés un instant ?
    #[must_use]
    pub fn may_disconnect(self) -> bool {
        !matches!(
            self,
            Self::NetworkBlink | Self::DatabaseClosed | Self::DatabaseFrozen
        )
    }
}

/// Réglages d'un essai.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndurancePlan {
    /// Durée (s).
    pub seconds: u64,
    /// Bots qui marchent en permanence.
    pub bots: usize,
    /// Joueurs témoins : vrais clients UDP qui gagnent un objet par seconde.
    pub players: usize,
    /// Temps entre deux coupures du réseau ou de la base (s).
    pub cut_every: u64,
    /// Redémarrages du serveur, répartis sur la durée.
    pub restarts: usize,
    /// Dossier de l'essai : serveur témoin, journaux, rapport.
    pub dir: PathBuf,
    /// Binaire du serveur à lancer.
    pub server: PathBuf,
}

impl EndurancePlan {
    /// Durée par défaut (24 h).
    pub const DAY: u64 = 24 * 3600;
    /// Durée la plus courte : une coupure de chaque sorte doit y tenir.
    pub const MIN_SECONDS: u64 = 60;
    /// Entre deux coupures, tout le monde doit avoir eu le temps de revenir.
    pub const MIN_CUT_EVERY: u64 = 40;

    /// Essai de `seconds` secondes dans `dir`, avec le serveur `server`.
    #[must_use]
    pub fn new(seconds: u64, dir: PathBuf, server: PathBuf) -> Self {
        Self {
            seconds,
            bots: 1000,
            players: 50,
            cut_every: (seconds / 96).max(Self::MIN_CUT_EVERY),
            restarts: 3,
            dir,
            server,
        }
    }

    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Phrase qui dit quelle valeur est fausse et ce qui est attendu.
    pub fn check(&self) -> Result<(), String> {
        let within = |name: &str, value: u64, min: u64, max: u64| {
            if (min..=max).contains(&value) {
                Ok(())
            } else {
                Err(format!("{name} = {value} : entre {min} et {max} attendu"))
            }
        };
        within("durée (s)", self.seconds, Self::MIN_SECONDS, 31 * Self::DAY)?;
        within("bots", self.bots as u64, 0, 5000)?;
        within("joueurs", self.players as u64, 1, 500)?;
        within(
            "temps entre deux coupures (s)",
            self.cut_every,
            Self::MIN_CUT_EVERY,
            Self::DAY,
        )?;
        within("redémarrages", self.restarts as u64, 0, 1000)
    }

    /// Coupures dans l'ordre. Les redémarrages sont répartis sur la durée ; une coupure légère
    /// trop proche de l'un d'eux est sautée, pour que chaque retour soit mesuré à part.
    #[must_use]
    pub fn schedule(&self) -> Vec<(Duration, Cut)> {
        let at = Duration::from_secs;
        let mut cuts: Vec<(Duration, Cut)> = (1..=self.restarts as u64)
            .map(|i| {
                let when = self.seconds * i / (self.restarts as u64 + 1);
                (
                    at(when),
                    Cut::RESTARTS[(i as usize - 1) % Cut::RESTARTS.len()],
                )
            })
            .collect();
        let restarts: Vec<Duration> = cuts.iter().map(|(t, _)| *t).collect();
        let margin = at(Self::MIN_CUT_EVERY);
        let last = at(self.seconds.saturating_sub(Self::MIN_CUT_EVERY));
        let mut kinds = Cut::LIGHT.iter().cycle();
        let mut when = at(self.cut_every.min(self.seconds / 4));
        while when < last {
            let crowded = restarts
                .iter()
                .any(|r| when + margin > *r && when < *r + margin);
            if !crowded && let Some(kind) = kinds.next() {
                cuts.push((when, *kind));
            }
            when += at(self.cut_every);
        }
        cuts.sort_by_key(|(t, _)| *t);
        cuts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(seconds: u64) -> EndurancePlan {
        EndurancePlan::new(seconds, "essai".into(), "server".into())
    }

    #[test]
    fn a_day_has_every_cut_and_long_server_lives() {
        let plan = plan(EndurancePlan::DAY);
        plan.check().unwrap();
        let cuts = plan.schedule();
        assert!(cuts.len() > 80, "{}", cuts.len());
        for kind in Cut::LIGHT.iter().chain(&Cut::RESTARTS) {
            assert!(cuts.iter().any(|(_, c)| c == kind), "{kind:?}");
        }
        for pair in cuts.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= Duration::from_secs(EndurancePlan::MIN_CUT_EVERY));
        }
        // La mémoire se juge sur des vies longues : 6 h entre deux redémarrages.
        let restarts: Vec<Duration> = cuts
            .iter()
            .filter(|(_, c)| Cut::RESTARTS.contains(c))
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(restarts[1] - restarts[0], Duration::from_secs(6 * 3600));
    }

    #[test]
    fn limits_are_explained() {
        let error = plan(5).check().unwrap_err();
        assert!(error.contains("durée") && error.contains("60"), "{error}");
    }
}
