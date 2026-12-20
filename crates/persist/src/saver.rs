//! Sauvegarde par lots sur un fil dédié.
//!
//! La boucle du serveur appelle [`BatchSaver::queue`] (non bloquant) à chaque tick ou
//! presque ; le fil regroupe les enregistrements par jeton (le plus récent gagne) et les
//! écrit toutes les `interval`. [`BatchSaver::save_now`] (déconnexion) passe devant.
//! En cas d'échec, les enregistrements restent en attente et sont retentés au lot suivant.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{PersistError, PlayerRecord, PlayerStore, PostgresStore};

/// Intervalle par défaut entre deux lots.
pub const DEFAULT_BATCH_INTERVAL: Duration = Duration::from_secs(5);

/// Compteurs du fil de sauvegarde (métriques serveur, tests).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaverStats {
    /// Écritures réussies (lots + sauvegardes immédiates).
    pub writes: u64,
    /// Enregistrements écrits au total.
    pub records_written: u64,
    /// Enregistrements en attente du prochain lot.
    pub pending: usize,
    /// Écritures échouées.
    pub failures: u64,
    /// Dernière erreur, effacée à la prochaine écriture réussie.
    pub last_error: Option<String>,
}

enum Msg {
    Queue(PlayerRecord),
    SaveNow(PlayerRecord),
    Load(String, Sender<Result<Option<PlayerRecord>, PersistError>>),
    Delete(String, Sender<Result<bool, PersistError>>),
    Flush(Sender<Result<(), PersistError>>),
    Shutdown(Sender<Result<(), PersistError>>),
}

/// Fil de sauvegarde par lots devant un [`PlayerStore`].
pub struct BatchSaver {
    tx: Sender<Msg>,
    stats: Arc<Mutex<SaverStats>>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for BatchSaver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BatchSaver")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

fn stopped() -> PersistError {
    PersistError::SaverStopped(
        "redémarre le serveur ; les données non écrites depuis le dernier lot sont perdues"
            .to_owned(),
    )
}

impl BatchSaver {
    /// Démarre le fil avec un stockage déjà construit.
    ///
    /// # Errors
    /// [`PersistError::SaverStopped`] si le fil ne peut pas être créé.
    pub fn new<S: PlayerStore>(store: S, interval: Duration) -> Result<Self, PersistError> {
        Self::spawn_with(move || Ok(store), interval)
    }

    /// Se connecte à PostgreSQL **depuis le fil de sauvegarde** (le runtime `tokio` y reste
    /// confiné) et attend le résultat de la connexion.
    ///
    /// # Errors
    /// Voir [`PostgresStore::connect`].
    pub fn connect_postgres(url: &str, interval: Duration) -> Result<Self, PersistError> {
        let url = url.to_owned();
        Self::spawn_with(move || PostgresStore::connect(&url), interval)
    }

    /// Démarre le fil ; `make_store` y est appelé et son erreur éventuelle est renvoyée ici.
    ///
    /// # Errors
    /// Erreur de `make_store`, ou fil impossible à créer.
    pub fn spawn_with<S, F>(make_store: F, interval: Duration) -> Result<Self, PersistError>
    where
        S: PlayerStore,
        F: FnOnce() -> Result<S, PersistError> + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let stats = Arc::new(Mutex::new(SaverStats::default()));
        let thread_stats = Arc::clone(&stats);
        let interval = interval.max(Duration::from_millis(10));
        let handle = std::thread::Builder::new()
            .name("se-persist".to_owned())
            .spawn(move || match make_store() {
                Ok(store) => {
                    let _ = ready_tx.send(Ok(()));
                    Worker {
                        store,
                        pending: BTreeMap::new(),
                        stats: thread_stats,
                    }
                    .run(&rx, interval);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| PersistError::SaverStopped(format!("création du fil impossible : {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx,
                stats,
                handle: Some(handle),
            }),
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = handle.join();
                Err(stopped())
            }
        }
    }

    /// Met un joueur en attente du prochain lot (non bloquant).
    pub fn queue(&self, record: PlayerRecord) {
        let _ = self.tx.send(Msg::Queue(record));
    }

    /// Demande l'écriture immédiate d'un joueur (déconnexion), sans attendre (non bloquant).
    pub fn save_now(&self, record: PlayerRecord) {
        let _ = self.tx.send(Msg::SaveNow(record));
    }

    /// Charge un joueur (bloquant). Voit les enregistrements encore en attente.
    ///
    /// # Errors
    /// Erreur du stockage ou fil arrêté.
    pub fn load(&self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(Msg::Load(token.to_owned(), reply))
            .map_err(|_| stopped())?;
        rx.recv().map_err(|_| stopped())?
    }

    /// Supprime un joueur (bloquant), y compris son enregistrement encore en attente
    /// (RGPD, phase 41). Renvoie `true` s'il existait.
    ///
    /// # Errors
    /// Erreur du stockage ou fil arrêté.
    pub fn delete(&self, token: &str) -> Result<bool, PersistError> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(Msg::Delete(token.to_owned(), reply))
            .map_err(|_| stopped())?;
        rx.recv().map_err(|_| stopped())?
    }

    /// Écrit tout ce qui est en attente et attend la fin (arrêt propre, tests).
    ///
    /// # Errors
    /// Erreur du stockage (les enregistrements restent en attente) ou fil arrêté.
    pub fn flush(&self) -> Result<(), PersistError> {
        let (reply, rx) = mpsc::channel();
        self.tx.send(Msg::Flush(reply)).map_err(|_| stopped())?;
        rx.recv().map_err(|_| stopped())?
    }

    /// Écrit ce qui reste puis arrête le fil.
    ///
    /// # Errors
    /// Erreur de la dernière écriture.
    pub fn shutdown(mut self) -> Result<(), PersistError> {
        self.stop()
    }

    /// Compteurs actuels.
    #[must_use]
    pub fn stats(&self) -> SaverStats {
        self.stats.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn stop(&mut self) -> Result<(), PersistError> {
        let Some(handle) = self.handle.take() else {
            return Ok(());
        };
        let (reply, rx) = mpsc::channel();
        let result = if self.tx.send(Msg::Shutdown(reply)).is_ok() {
            rx.recv().unwrap_or_else(|_| Err(stopped()))
        } else {
            Err(stopped())
        };
        let _ = handle.join();
        result
    }
}

impl Drop for BatchSaver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

struct Worker<S> {
    store: S,
    pending: BTreeMap<String, PlayerRecord>,
    stats: Arc<Mutex<SaverStats>>,
}

impl<S: PlayerStore> Worker<S> {
    fn run(mut self, rx: &Receiver<Msg>, interval: Duration) {
        let mut deadline = Instant::now() + interval;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(Msg::Queue(record)) => {
                    self.pending.insert(record.token.clone(), record);
                    self.update_pending();
                }
                Ok(Msg::SaveNow(record)) => {
                    self.pending.remove(&record.token);
                    let result = self.store.save_now(&record);
                    if result.is_err() {
                        // Retenté au prochain lot.
                        self.pending.insert(record.token.clone(), record);
                    }
                    self.record_result(result, 1);
                }
                Ok(Msg::Load(token, reply)) => {
                    let result = match self.pending.get(&token) {
                        Some(record) => Ok(Some(record.clone())),
                        None => self.store.load(&token),
                    };
                    let _ = reply.send(result);
                }
                Ok(Msg::Delete(token, reply)) => {
                    let pending = self.pending.remove(&token).is_some();
                    let result = self.store.delete(&token).map(|found| found || pending);
                    let _ = reply.send(result);
                }
                Ok(Msg::Flush(reply)) => {
                    let _ = reply.send(self.write_pending());
                    deadline = Instant::now() + interval;
                }
                Ok(Msg::Shutdown(reply)) => {
                    let _ = reply.send(self.write_pending());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {
                    let _ = self.write_pending();
                    deadline = Instant::now() + interval;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = self.write_pending();
                    return;
                }
            }
        }
    }

    fn write_pending(&mut self) -> Result<(), PersistError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let batch: Vec<PlayerRecord> = self.pending.values().cloned().collect();
        let result = self.store.save_batch(&batch);
        if result.is_ok() {
            self.pending.clear();
        }
        self.record_result(result.clone(), batch.len());
        result
    }

    fn update_pending(&self) {
        if let Ok(mut stats) = self.stats.lock() {
            stats.pending = self.pending.len();
        }
    }

    fn record_result(&self, result: Result<(), PersistError>, count: usize) {
        if let Ok(mut stats) = self.stats.lock() {
            match result {
                Ok(()) => {
                    stats.writes += 1;
                    stats.records_written += count as u64;
                    stats.last_error = None;
                }
                Err(e) => {
                    stats.failures += 1;
                    stats.last_error = Some(e.to_string());
                }
            }
            stats.pending = self.pending.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::*;
    use crate::MemoryStore;

    #[test]
    fn queued_records_are_coalesced_and_flushed() {
        let store = MemoryStore::new();
        let saver = BatchSaver::new(store.clone(), Duration::from_secs(3600)).unwrap();
        for i in 0..10 {
            saver.queue(PlayerRecord::new("a", "Alice", Vec2::new(i as f32, 0.0)));
            saver.queue(PlayerRecord::new("b", "Bob", Vec2::new(0.0, i as f32)));
        }
        // Rien n'est encore écrit, mais load voit l'attente.
        assert_eq!(saver.load("a").unwrap().unwrap().position.x, 9.0);
        assert_eq!(store.batches_written(), 0);
        saver.flush().unwrap();
        assert_eq!(
            store.batches_written(),
            1,
            "un seul lot pour 20 mises à jour"
        );
        let all = store.snapshot();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].position, Vec2::new(0.0, 9.0));
        let stats = saver.stats();
        assert_eq!(
            (stats.writes, stats.records_written, stats.pending),
            (1, 2, 0)
        );
    }

    #[test]
    fn batches_are_written_on_interval() {
        let store = MemoryStore::new();
        let saver = BatchSaver::new(store.clone(), Duration::from_millis(50)).unwrap();
        saver.queue(PlayerRecord::new("a", "A", Vec2::ONE));
        let start = Instant::now();
        while store.batches_written() == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "lot jamais écrit");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(store.snapshot()[0].position, Vec2::ONE);
    }

    #[test]
    fn save_now_writes_immediately_and_shutdown_flushes() {
        let store = MemoryStore::new();
        let saver = BatchSaver::new(store.clone(), Duration::from_secs(3600)).unwrap();
        saver.queue(PlayerRecord::new("q", "Q", Vec2::ZERO));
        saver.save_now(PlayerRecord::new("d", "Déconnecté", Vec2::new(3.0, 4.0)));
        // load passe après save_now dans la file : l'écriture est faite.
        let _ = saver.load("x").unwrap();
        assert_eq!(store.snapshot().len(), 1);
        saver.shutdown().unwrap();
        assert_eq!(store.snapshot().len(), 2, "l'arrêt écrit ce qui reste");
    }

    /// Stockage qui échoue N fois puis réussit.
    struct Flaky {
        inner: MemoryStore,
        failures_left: u32,
    }

    impl PlayerStore for Flaky {
        fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
            self.inner.load(token)
        }
        fn save_batch(&mut self, records: &[PlayerRecord]) -> Result<(), PersistError> {
            if self.failures_left > 0 {
                self.failures_left -= 1;
                return Err(PersistError::Query {
                    query: "test".into(),
                    reason: "base indisponible".into(),
                });
            }
            self.inner.save_batch(records)
        }
        fn count(&mut self) -> Result<u64, PersistError> {
            self.inner.count()
        }
    }

    #[test]
    fn failed_batch_is_retried() {
        let inner = MemoryStore::new();
        let store = Flaky {
            inner: inner.clone(),
            failures_left: 1,
        };
        let saver = BatchSaver::new(store, Duration::from_secs(3600)).unwrap();
        saver.queue(PlayerRecord::new("a", "A", Vec2::ONE));
        let err = saver.flush().unwrap_err();
        assert!(err.to_string().contains("base indisponible"));
        let stats = saver.stats();
        assert_eq!((stats.failures, stats.pending), (1, 1));
        assert!(stats.last_error.is_some());
        saver.flush().unwrap();
        assert_eq!(inner.snapshot().len(), 1);
        assert_eq!(saver.stats().last_error, None);
    }

    #[test]
    fn store_creation_error_is_returned() {
        let err = BatchSaver::spawn_with(
            || -> Result<MemoryStore, PersistError> { Err(PersistError::Schema("boum".into())) },
            DEFAULT_BATCH_INTERVAL,
        )
        .unwrap_err();
        assert_eq!(err, PersistError::Schema("boum".into()));
    }
}
