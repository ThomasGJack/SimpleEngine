//! Persistance des joueurs (phase 10) : sessions sauvegardées par lots dans PostgreSQL
//! (ou en mémoire), relues quand un client revient avec son jeton.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use se_net::{PlayerSession, SessionLoader, SessionLookup};
use se_persist::{BatchSaver, PendingLoad, PlayerRecord};
use serde::Serialize;

/// Fréquence à laquelle les positions des joueurs en jeu sont confiées au fil de
/// sauvegarde (qui, lui, écrit par lots, voir [`se_persist::DEFAULT_BATCH_INTERVAL`]).
pub const QUEUE_INTERVAL: Duration = Duration::from_secs(1);

/// Journal local des joueurs, dans le dossier de sauvegarde (phase 142).
pub const PLAYER_JOURNAL: &str = "players.journal";
/// Attente avant de redemander à la base un joueur qu'elle n'a pas pu lire.
const LOAD_RETRY: Duration = Duration::from_secs(1);

/// Sauvegarde des joueurs branchée sur le serveur.
pub struct Persistence {
    saver: Arc<BatchSaver>,
    backend: String,
    last_queue: Instant,
}

/// État de la persistance pour `server_metrics`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PersistMetrics {
    /// `postgres` ou `memory`.
    pub backend: String,
    /// Écritures réussies (lots + déconnexions).
    pub writes: u64,
    /// Joueurs écrits au total.
    pub records_written: u64,
    /// Joueurs en attente du prochain lot.
    pub pending: usize,
    /// Écritures échouées (retentées au lot suivant).
    pub failures: u64,
    /// Joueurs dont le dernier changement n'est encore que dans le journal local.
    pub journaled: usize,
    /// Joueurs écartés car la base les refuse.
    pub rejected: u64,
    /// Dernière erreur, s'il y en a une en cours.
    pub last_error: Option<String>,
}

impl Persistence {
    /// Branche `saver` ; `backend` est affiché dans les mesures (`postgres`, `memory`).
    #[must_use]
    pub fn new(saver: BatchSaver, backend: impl Into<String>) -> Self {
        Self {
            saver: Arc::new(saver),
            backend: backend.into(),
            last_queue: Instant::now(),
        }
    }

    /// Ouvre le journal local du dossier `dir` : les changements des joueurs y sont à l'abri
    /// d'un serveur tué et d'une base coupée. Renvoie le nombre de joueurs repris.
    ///
    /// # Errors
    /// Dossier impossible à écrire ou base injoignable.
    pub fn open_journal(&self, dir: &Path) -> Result<usize> {
        Ok(self.saver.open_journal(&dir.join(PLAYER_JOURNAL))?)
    }

    /// Recherche des sessions par jeton, pour [`se_net::NetServer::set_session_loader`]. Ne
    /// bloque jamais. Base coupée : le joueur patiente et la lecture est retentée ; il n'entre
    /// pas avec un inventaire vide qui remplacerait ensuite le vrai.
    pub fn loader(&self) -> SessionLoader {
        enum Load {
            Running(PendingLoad),
            Failed(Instant),
        }
        let saver = Arc::clone(&self.saver);
        let mut loads: HashMap<String, (Load, Instant)> = HashMap::new();
        Box::new(move |token| {
            let now = Instant::now();
            // Joueurs partis pendant la lecture.
            loads.retain(|t, (_, asked)| t == token || now - *asked < Duration::from_secs(60));
            let (load, asked) = loads
                .entry(token.to_owned())
                .or_insert_with(|| (Load::Running(saver.load_later(token)), now));
            *asked = now;
            match load {
                Load::Failed(at) if now - *at < LOAD_RETRY => return SessionLookup::Later,
                Load::Failed(_) => *load = Load::Running(saver.load_later(token)),
                Load::Running(_) => {}
            }
            let Load::Running(pending) = load else {
                return SessionLookup::Later;
            };
            match pending.poll() {
                None => SessionLookup::Later,
                Some(Ok(record)) => {
                    loads.remove(token);
                    record.map_or(SessionLookup::Unknown, |r| {
                        SessionLookup::Found(session_of(r))
                    })
                }
                Some(Err(e)) => {
                    eprintln!("persistance : lecture du joueur impossible, nouvel essai : {e}");
                    *load = Load::Failed(now);
                    SessionLookup::Later
                }
            }
        })
    }

    /// Lit un joueur en attendant la base (outils). `None` : inconnu, ou base injoignable.
    #[must_use]
    pub fn read(&self, token: &str) -> Option<PlayerSession> {
        match self.saver.load(token) {
            Ok(record) => record.map(session_of),
            Err(e) => {
                eprintln!("persistance : lecture du joueur impossible : {e}");
                None
            }
        }
    }

    /// Met à l'abri les changements de ces joueurs avant qu'ils ne les voient.
    pub fn commit(&self, sessions: &[PlayerSession]) {
        if sessions.is_empty() {
            return;
        }
        if let Err(e) = self.saver.commit(sessions.iter().map(record_of).collect()) {
            eprintln!("persistance : {e}");
        }
    }

    /// `true` si c'est le moment de confier les positions au fil de sauvegarde.
    pub fn queue_due(&mut self) -> bool {
        let due = self.last_queue.elapsed() >= QUEUE_INTERVAL;
        if due {
            self.last_queue = Instant::now();
        }
        due
    }

    /// Met des joueurs en attente du prochain lot (non bloquant).
    pub fn queue(&self, sessions: &[PlayerSession]) {
        for session in sessions {
            self.saver.queue(record_of(session));
        }
    }

    /// Écrit un joueur qui vient de partir, sans attendre le lot (non bloquant).
    pub fn save_now(&self, session: &PlayerSession) {
        self.saver.save_now(record_of(session));
    }

    /// Supprime un joueur de la base (RGPD, phase 41). Renvoie `true` s'il existait.
    ///
    /// # Errors
    /// Base injoignable.
    pub fn delete(&self, token: &str) -> Result<bool> {
        Ok(self.saver.delete(token)?)
    }

    /// Écrit tout ce qui est en attente et attend la fin (arrêt du serveur).
    ///
    /// # Errors
    /// Base injoignable : les joueurs restent en attente.
    pub fn flush(&self) -> Result<()> {
        self.saver.flush()?;
        Ok(())
    }

    /// Mesures actuelles.
    #[must_use]
    pub fn metrics(&self) -> PersistMetrics {
        let stats = self.saver.stats();
        PersistMetrics {
            backend: self.backend.clone(),
            writes: stats.writes,
            records_written: stats.records_written,
            pending: stats.pending,
            failures: stats.failures,
            journaled: stats.journaled,
            rejected: stats.rejected,
            last_error: stats.last_error,
        }
    }
}

/// Session réseau → enregistrement persistant (`data` garde l'indice de couleur et l'état de
/// jeu de l'avatar).
#[must_use]
pub fn record_of(session: &PlayerSession) -> PlayerRecord {
    let mut record = PlayerRecord::new(
        session.token.clone(),
        session.name.clone(),
        session.position,
    );
    record.data = serde_json::json!({
        "color_index": session.color_index,
        "state": session.state,
    });
    record
}

/// Enregistrement persistant → session réseau.
#[must_use]
pub fn session_of(mut record: PlayerRecord) -> PlayerSession {
    let state = record
        .data
        .get_mut("state")
        .map(serde_json::Value::take)
        .unwrap_or_default();
    let color_index = record
        .data
        .get("color_index")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    PlayerSession {
        token: record.token,
        name: record.name,
        position: record.position,
        color_index,
        state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    #[test]
    fn round_trip() {
        let session = PlayerSession {
            token: "abc".into(),
            name: "Alice".into(),
            position: Vec2::new(3.0, -2.5),
            color_index: 7,
            state: serde_json::json!({ "Wallet": { "coins": 3 } }),
        };
        assert_eq!(session_of(record_of(&session)), session);
    }
}
