//! Sauvegarde par lots des objets du monde sur un fil dédié (comme [`crate::BatchSaver`]
//! pour les joueurs) : la boucle du serveur ne bloque jamais sur la base pendant un tick.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{PersistError, PostgresWorldStore, SaverStats, WorldObjectRecord, WorldStore};

enum Msg {
    Upsert(WorldObjectRecord),
    Delete(u64),
    LoadAll(Sender<Result<Vec<WorldObjectRecord>, PersistError>>),
    Flush(Sender<Result<(), PersistError>>),
    Shutdown(Sender<Result<(), PersistError>>),
}

/// Fil de sauvegarde par lots devant un [`WorldStore`]. Les modifications d'un même objet
/// sont regroupées (la dernière gagne, une suppression annule une écriture en attente).
pub struct WorldSaver {
    tx: Sender<Msg>,
    stats: Arc<Mutex<SaverStats>>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for WorldSaver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorldSaver")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

fn stopped() -> PersistError {
    PersistError::SaverStopped(
        "redémarre le serveur ; les objets du monde modifiés depuis le dernier lot sont perdus"
            .to_owned(),
    )
}

impl WorldSaver {
    /// Démarre le fil avec un stockage déjà construit.
    ///
    /// # Errors
    /// [`PersistError::SaverStopped`] si le fil ne peut pas être créé.
    pub fn new<S: WorldStore>(store: S, interval: Duration) -> Result<Self, PersistError> {
        Self::spawn_with(move || Ok(store), interval)
    }

    /// Se connecte à PostgreSQL depuis le fil de sauvegarde, sur le monde `world`.
    ///
    /// # Errors
    /// Voir [`PostgresWorldStore::connect`].
    pub fn connect_postgres(
        url: &str,
        world: &str,
        interval: Duration,
    ) -> Result<Self, PersistError> {
        let (url, world) = (url.to_owned(), world.to_owned());
        Self::spawn_with(move || PostgresWorldStore::connect(&url, &world), interval)
    }

    /// Démarre le fil ; `make_store` y est appelé et son erreur éventuelle est renvoyée ici.
    ///
    /// # Errors
    /// Erreur de `make_store`, ou fil impossible à créer.
    pub fn spawn_with<S, F>(make_store: F, interval: Duration) -> Result<Self, PersistError>
    where
        S: WorldStore,
        F: FnOnce() -> Result<S, PersistError> + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let stats = Arc::new(Mutex::new(SaverStats::default()));
        let thread_stats = Arc::clone(&stats);
        let interval = interval.max(Duration::from_millis(10));
        let handle = std::thread::Builder::new()
            .name("se-persist-world".to_owned())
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

    /// Met un objet en attente d'écriture (non bloquant).
    pub fn queue_upsert(&self, record: WorldObjectRecord) {
        let _ = self.tx.send(Msg::Upsert(record));
    }

    /// Met une suppression en attente (non bloquant).
    pub fn queue_delete(&self, uid: u64) {
        let _ = self.tx.send(Msg::Delete(uid));
    }

    /// Charge tout le monde (bloquant, démarrage du serveur), attente comprise.
    ///
    /// # Errors
    /// Erreur du stockage ou fil arrêté.
    pub fn load_all(&self) -> Result<Vec<WorldObjectRecord>, PersistError> {
        let (reply, rx) = mpsc::channel();
        self.tx.send(Msg::LoadAll(reply)).map_err(|_| stopped())?;
        rx.recv().map_err(|_| stopped())?
    }

    /// Écrit tout ce qui est en attente et attend la fin (arrêt propre, tests).
    ///
    /// # Errors
    /// Erreur du stockage (les modifications restent en attente) ou fil arrêté.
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

    /// Compteurs actuels (`pending` = objets modifiés pas encore écrits).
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

impl Drop for WorldSaver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

struct Worker<S> {
    store: S,
    /// `None` = suppression en attente.
    pending: BTreeMap<u64, Option<WorldObjectRecord>>,
    stats: Arc<Mutex<SaverStats>>,
}

impl<S: WorldStore> Worker<S> {
    fn run(mut self, rx: &Receiver<Msg>, interval: Duration) {
        let mut deadline = Instant::now() + interval;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(Msg::Upsert(record)) => {
                    self.pending.insert(record.uid, Some(record));
                    self.update_pending();
                }
                Ok(Msg::Delete(uid)) => {
                    self.pending.insert(uid, None);
                    self.update_pending();
                }
                Ok(Msg::LoadAll(reply)) => {
                    let result = self.store.load_all().map(|stored| {
                        let mut all: BTreeMap<u64, WorldObjectRecord> =
                            stored.into_iter().map(|r| (r.uid, r)).collect();
                        for (uid, change) in &self.pending {
                            match change {
                                Some(record) => {
                                    all.insert(*uid, record.clone());
                                }
                                None => {
                                    all.remove(uid);
                                }
                            }
                        }
                        all.into_values().collect()
                    });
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
        // Un objet illisible empêcherait tous les autres d'être sauvegardés : il est écarté.
        let mut rejected = 0;
        self.pending.retain(|_, change| {
            let error = change.as_ref().and_then(|r| r.validate().err());
            if let Some(e) = &error {
                eprintln!("persistance : objet écarté de la sauvegarde : {e}");
                rejected += 1;
            }
            error.is_none()
        });
        if rejected > 0
            && let Ok(mut stats) = self.stats.lock()
        {
            stats.rejected += rejected;
        }
        if self.pending.is_empty() {
            return Ok(());
        }
        let mut upserts = Vec::new();
        let mut deletes = Vec::new();
        for (uid, change) in &self.pending {
            match change {
                Some(record) => upserts.push(record.clone()),
                None => deletes.push(*uid),
            }
        }
        let count = self.pending.len();
        let result = self.store.apply_batch(&upserts, &deletes);
        if result.is_ok() {
            self.pending.clear();
        }
        self.record_result(result.clone(), count);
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
    use serde_json::json;

    use super::*;
    use crate::MemoryWorldStore;

    fn rec(uid: u64, n: i64) -> WorldObjectRecord {
        WorldObjectRecord::new(uid, "piece", json!({ "n": n }))
    }

    #[test]
    fn coalesced_batches_and_deletes() {
        let store = MemoryWorldStore::new();
        let saver = WorldSaver::new(store.clone(), Duration::from_secs(3600)).unwrap();
        for n in 0..10 {
            saver.queue_upsert(rec(1, n));
            saver.queue_upsert(rec(2, n));
        }
        saver.queue_upsert(rec(3, 0));
        saver.queue_delete(3);
        // load_all voit l'attente.
        let seen = saver.load_all().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].data["n"], 9);
        assert_eq!(store.batches_written(), 0);
        saver.flush().unwrap();
        assert_eq!(store.batches_written(), 1, "un seul lot");
        assert_eq!(store.snapshot().len(), 2);
        saver.queue_delete(1);
        saver.shutdown().unwrap();
        assert_eq!(store.snapshot().len(), 1, "l'arrêt écrit ce qui reste");
    }

    #[test]
    fn interval_writes() {
        let store = MemoryWorldStore::new();
        let saver = WorldSaver::new(store.clone(), Duration::from_millis(30)).unwrap();
        saver.queue_upsert(rec(5, 1));
        let start = Instant::now();
        while store.batches_written() == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "lot jamais écrit");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(saver.stats().pending, 0);
    }
}
