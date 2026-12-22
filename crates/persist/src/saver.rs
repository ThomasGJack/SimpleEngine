//! Sauvegarde par lots sur un fil dédié.
//!
//! La boucle du serveur appelle [`BatchSaver::queue`] (non bloquant) à chaque tick ou
//! presque ; le fil regroupe les enregistrements par jeton (le plus récent gagne) et les
//! écrit toutes les `interval`. [`BatchSaver::save_now`] (déconnexion) passe devant.
//! En cas d'échec, les enregistrements restent en attente et sont retentés chaque seconde.
//!
//! Phase 142 : avec un journal local ([`BatchSaver::open_journal`]), un changement confié à
//! [`BatchSaver::commit`] est à l'abri dès le retour de l'appel, base coupée ou non.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::journal::Journal;
use crate::{PersistError, PlayerRecord, PlayerStore, PostgresStore};

/// Intervalle par défaut entre deux lots.
pub const DEFAULT_BATCH_INTERVAL: Duration = Duration::from_secs(5);

/// Attente avant de réessayer quand la base ne répond plus.
const RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// Le journal est forcé sur le disque à ce rythme.
const SYNC_INTERVAL: Duration = Duration::from_secs(1);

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
    /// Enregistrements refusés par la base (illisibles), écartés pour ne pas bloquer les autres.
    pub rejected: u64,
    /// Changements gardés dans le journal local, pas encore confirmés par la base.
    pub journaled: usize,
    /// Dernière erreur, effacée à la prochaine écriture réussie.
    pub last_error: Option<String>,
}

enum Msg {
    Queue(PlayerRecord, u64),
    SaveNow(PlayerRecord, u64),
    Load(String, Sender<Result<Option<PlayerRecord>, PersistError>>),
    Delete(String, Sender<Result<bool, PersistError>>),
    Flush(Sender<Result<(), PersistError>>),
    Shutdown(Sender<Result<(), PersistError>>),
}

/// Fil de sauvegarde par lots devant un [`PlayerStore`].
pub struct BatchSaver {
    tx: Sender<Msg>,
    stats: Arc<Mutex<SaverStats>>,
    journal: SharedJournal,
    handle: Option<JoinHandle<()>>,
}

type SharedJournal = Arc<Mutex<Option<Journal>>>;

/// Lecture d'un joueur en cours, voir [`BatchSaver::load_later`].
#[derive(Debug)]
pub struct PendingLoad(Receiver<Result<Option<PlayerRecord>, PersistError>>);

impl PendingLoad {
    /// Résultat, ou `None` si la base n'a pas encore répondu.
    #[must_use]
    pub fn poll(&self) -> Option<Result<Option<PlayerRecord>, PersistError>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(stopped())),
        }
    }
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
        let journal = SharedJournal::default();
        let thread_journal = Arc::clone(&journal);
        let interval = interval.max(Duration::from_millis(10));
        let handle = std::thread::Builder::new()
            .name("se-persist".to_owned())
            .spawn(move || match make_store() {
                Ok(store) => {
                    let _ = ready_tx.send(Ok(()));
                    Worker {
                        store,
                        pending: BTreeMap::new(),
                        refused: BTreeMap::new(),
                        stats: thread_stats,
                        journal: thread_journal,
                        retry_at: None,
                        synced: Instant::now(),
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
                journal,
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

    /// Ouvre le journal local `path` et remet en attente les joueurs qu'il contient et que la
    /// base n'a pas reçus (serveur tué, base coupée). Renvoie leur nombre.
    ///
    /// # Errors
    /// [`PersistError::Journal`] si le fichier est inutilisable, ou base injoignable.
    pub fn open_journal(&self, path: &Path) -> Result<usize, PersistError> {
        let mut journal = Journal::open(path)?;
        let mut recovered = 0;
        for (seq, record) in journal.unconfirmed() {
            // Un autre serveur a pu sauvegarder ce joueur depuis.
            let newer = self
                .load(&record.token)?
                .is_some_and(|stored| stored.updated_at > record.updated_at);
            if newer {
                journal.confirm(&record.token, seq);
            } else {
                let _ = self.tx.send(Msg::Queue(record, seq));
                recovered += 1;
            }
        }
        journal.tidy()?;
        *self.lock_journal() = Some(journal);
        Ok(recovered)
    }

    fn lock_journal(&self) -> MutexGuard<'_, Option<Journal>> {
        self.journal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Numéro du dernier changement de ce joueur au journal (0 : tout est confirmé).
    fn seq_of(&self, token: &str) -> u64 {
        self.lock_journal().as_ref().map_or(0, |j| j.seq_of(token))
    }

    /// Met des changements à l'abri dans le journal local, puis en attente du prochain lot.
    /// Au retour, ils survivent à la mort du serveur. Sans journal : comme
    /// [`BatchSaver::queue`].
    ///
    /// # Errors
    /// Journal impossible à écrire (disque plein) ; les changements restent en attente en
    /// mémoire.
    pub fn commit(&self, records: Vec<PlayerRecord>) -> Result<(), PersistError> {
        let (seqs, result) = match self.lock_journal().as_mut() {
            None => (Vec::new(), Ok(())),
            Some(journal) => match journal.append(&records) {
                Ok(seqs) => (seqs, Ok(())),
                // Le journal les garde en mémoire : la base doit pouvoir les confirmer.
                Err(e) => (
                    records.iter().map(|r| journal.seq_of(&r.token)).collect(),
                    Err(e),
                ),
            },
        };
        for (i, record) in records.into_iter().enumerate() {
            let seq = seqs.get(i).copied().unwrap_or(0);
            let _ = self.tx.send(Msg::Queue(record, seq));
        }
        result
    }

    /// Met un joueur en attente du prochain lot (non bloquant). Ses changements confiés à
    /// [`BatchSaver::commit`] doivent s'y trouver.
    pub fn queue(&self, record: PlayerRecord) {
        let seq = self.seq_of(&record.token);
        let _ = self.tx.send(Msg::Queue(record, seq));
    }

    /// Demande l'écriture immédiate d'un joueur (déconnexion), sans attendre (non bloquant).
    pub fn save_now(&self, record: PlayerRecord) {
        let seq = self.seq_of(&record.token);
        let _ = self.tx.send(Msg::SaveNow(record, seq));
    }

    /// Charge un joueur (bloquant). Voit les enregistrements encore en attente.
    ///
    /// # Errors
    /// Erreur du stockage ou fil arrêté.
    pub fn load(&self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
        self.load_later(token).0.recv().map_err(|_| stopped())?
    }

    /// Demande un joueur sans attendre la base : la boucle du serveur ne bloque jamais.
    #[must_use]
    pub fn load_later(&self, token: &str) -> PendingLoad {
        let (reply, rx) = mpsc::channel();
        // Fil arrêté : `reply` est perdu et `poll` renvoie l'erreur.
        let _ = self.tx.send(Msg::Load(token.to_owned(), reply));
        PendingLoad(rx)
    }

    /// Supprime un joueur (bloquant), y compris son enregistrement encore en attente
    /// (RGPD, phase 41). Renvoie `true` s'il existait.
    ///
    /// # Errors
    /// Erreur du stockage ou fil arrêté.
    pub fn delete(&self, token: &str) -> Result<bool, PersistError> {
        if let Some(journal) = self.lock_journal().as_mut() {
            journal.forget(token)?;
        }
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
        let mut stats = self.stats.lock().map(|s| s.clone()).unwrap_or_default();
        stats.journaled = self.lock_journal().as_ref().map_or(0, Journal::len);
        stats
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
    /// Dernier état de chaque joueur et son numéro au journal.
    pending: BTreeMap<String, (PlayerRecord, u64)>,
    /// Joueurs que la base a refusés seuls alors qu'elle répondait : gardés à part pour ne pas
    /// bloquer les autres, relus à leur retour et retentés. Le refus peut n'être que passager
    /// (base qui redémarre, connexion coupée entre deux requêtes).
    refused: BTreeMap<String, (PlayerRecord, u64)>,
    stats: Arc<Mutex<SaverStats>>,
    journal: SharedJournal,
    /// Base coupée : rien n'est tenté avant cet instant.
    retry_at: Option<Instant>,
    synced: Instant,
}

impl<S: PlayerStore> Worker<S> {
    fn run(mut self, rx: &Receiver<Msg>, interval: Duration) {
        let mut deadline = Instant::now() + interval;
        loop {
            let wake = deadline.min(self.synced + SYNC_INTERVAL);
            let message = rx.recv_timeout(wake.saturating_duration_since(Instant::now()));
            match message {
                Ok(Msg::Queue(record, seq)) => {
                    self.refused.remove(&record.token);
                    self.pending.insert(record.token.clone(), (record, seq));
                    self.update_pending();
                }
                Ok(Msg::SaveNow(record, seq)) => {
                    let token = record.token.clone();
                    self.refused.remove(&token);
                    self.pending.insert(token.clone(), (record, seq));
                    self.update_pending();
                    if !self.is_down() {
                        let _ = self.write(vec![token]);
                    }
                }
                Ok(Msg::Load(token, reply)) => {
                    let _ = reply.send(self.load(&token));
                }
                Ok(Msg::Delete(token, reply)) => {
                    let pending = self.pending.remove(&token).is_some()
                        | self.refused.remove(&token).is_some();
                    let result = self.store.delete(&token).map(|found| found || pending);
                    let _ = reply.send(result);
                }
                Ok(Msg::Flush(reply)) => {
                    let _ = reply.send(self.write_pending());
                    deadline = Instant::now() + interval;
                }
                Ok(Msg::Shutdown(reply)) => {
                    let _ = reply.send(self.write_pending());
                    self.sync_journal();
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = self.write_pending();
                    self.sync_journal();
                    return;
                }
            }
            // Vérifié aussi après un message : une file toujours pleine ne repousse rien.
            if Instant::now() >= deadline {
                let failed = self.write_pending().is_err();
                let pause = if failed {
                    interval.min(RETRY_INTERVAL)
                } else {
                    interval
                };
                deadline = Instant::now() + pause;
            }
            if self.synced.elapsed() >= SYNC_INTERVAL {
                self.sync_journal();
            }
        }
    }

    fn is_down(&self) -> bool {
        self.retry_at.is_some_and(|at| Instant::now() < at)
    }

    fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
        if let Some((record, _)) = self.pending.get(token).or_else(|| self.refused.get(token)) {
            return Ok(Some(record.clone()));
        }
        if self.is_down()
            && let Some(e) = self.last_failure()
        {
            // Répondre tout de suite : chaque essai sur une base coupée coûte des secondes.
            return Err(e);
        }
        let result = self.store.load(token);
        self.note_health(&result);
        result
    }

    fn last_failure(&self) -> Option<PersistError> {
        let reason = self.stats.lock().ok()?.last_error.clone()?;
        Some(PersistError::Query {
            query: "charger le joueur".to_owned(),
            reason,
        })
    }

    fn note_health<T>(&mut self, result: &Result<T, PersistError>) {
        match result {
            Ok(_) => self.retry_at = None,
            Err(e) => {
                self.retry_at = Some(Instant::now() + RETRY_INTERVAL);
                if let Ok(mut stats) = self.stats.lock() {
                    stats.last_error = Some(e.to_string());
                }
            }
        }
    }

    fn write_pending(&mut self) -> Result<(), PersistError> {
        let tokens: Vec<String> = self.pending.keys().cloned().collect();
        let result = self.write(tokens);
        if result.is_ok() {
            self.retry_refused();
        }
        result
    }

    /// Retente les joueurs refusés, un par un ; un nouvel échec les laisse de côté.
    fn retry_refused(&mut self) {
        for (token, (record, seq)) in std::mem::take(&mut self.refused) {
            if self.store.save_batch(std::slice::from_ref(&record)).is_ok() {
                self.pending.insert(token, (record.clone(), seq));
                self.confirm(&[record]);
            } else {
                self.refused.insert(token, (record, seq));
            }
        }
    }

    /// Écrit ces joueurs en un lot. Un enregistrement que la base refuse est écarté : il
    /// empêcherait sinon tous les autres d'être sauvegardés, pour toujours.
    fn write(&mut self, tokens: Vec<String>) -> Result<(), PersistError> {
        let mut batch = Vec::with_capacity(tokens.len());
        for token in tokens {
            let Some((record, _)) = self.pending.get(&token) else {
                continue;
            };
            match record.validate() {
                Ok(()) => batch.push(record.clone()),
                Err(e) => self.reject(&token, &e),
            }
        }
        if batch.is_empty() {
            return Ok(());
        }
        let mut result = self.store.save_batch(&batch);
        self.note_health(&result);
        if result.is_err() && batch.len() > 1 && self.store.count().is_ok() {
            // La base répond : un des joueurs du lot pose problème, on les écrit un par un.
            result = Ok(());
            let mut written = Vec::with_capacity(batch.len());
            for record in batch {
                match self.store.save_batch(std::slice::from_ref(&record)) {
                    Ok(()) => written.push(record),
                    Err(e) if self.store.count().is_ok() => {
                        let kept = self.pending.get(&record.token).cloned();
                        self.reject(&record.token, &e);
                        if let Some(kept) = kept {
                            self.refused.insert(record.token, kept);
                        }
                    }
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            batch = written;
            self.note_health(&result);
            self.confirm(&batch);
        } else if result.is_ok() {
            self.confirm(&batch);
        }
        self.record_result(result.clone(), batch.len());
        result
    }

    fn reject(&mut self, token: &str, error: &PersistError) {
        eprintln!("persistance : joueur écarté de la sauvegarde : {error}");
        self.pending.remove(token);
        if let Ok(mut stats) = self.stats.lock() {
            stats.rejected += 1;
        }
    }

    /// Ces joueurs sont en base : ils quittent l'attente et le journal.
    fn confirm(&mut self, written: &[PlayerRecord]) {
        let mut journal = self.journal.lock().unwrap_or_else(PoisonError::into_inner);
        for record in written {
            if let Some((_, seq)) = self.pending.remove(&record.token)
                && let Some(journal) = journal.as_mut()
            {
                journal.confirm(&record.token, seq);
            }
        }
        if let Some(journal) = journal.as_mut()
            && let Err(e) = journal.tidy()
        {
            eprintln!("persistance : {e}");
        }
    }

    fn sync_journal(&mut self) {
        self.synced = Instant::now();
        let file = self
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .and_then(Journal::take_sync);
        if let Some(file) = file
            && let Err(e) = file.sync_data()
        {
            eprintln!("persistance : journal non forcé sur le disque : {e}");
        }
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

    /// Stockage qui refuse un joueur précis, ou tout quand la base est « coupée ».
    #[derive(Clone)]
    struct Picky {
        inner: MemoryStore,
        down: Arc<Mutex<bool>>,
    }

    impl Picky {
        fn new() -> Self {
            Self {
                inner: MemoryStore::new(),
                down: Arc::default(),
            }
        }

        fn check(&self) -> Result<(), PersistError> {
            if *self.down.lock().unwrap() {
                return Err(PersistError::Query {
                    query: "test".into(),
                    reason: "base coupée".into(),
                });
            }
            Ok(())
        }
    }

    impl PlayerStore for Picky {
        fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
            self.check()?;
            self.inner.load(token)
        }
        fn save_batch(&mut self, records: &[PlayerRecord]) -> Result<(), PersistError> {
            self.check()?;
            if records.iter().any(|r| r.name == "refusé") {
                return Err(PersistError::Query {
                    query: "test".into(),
                    reason: "valeur refusée".into(),
                });
            }
            self.inner.save_batch(records)
        }
        fn count(&mut self) -> Result<u64, PersistError> {
            self.check()?;
            self.inner.count()
        }
    }

    fn journal_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("se-saver-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("players.journal")
    }

    #[test]
    fn one_refused_player_does_not_block_the_others() {
        let store = Picky::new();
        let saver = BatchSaver::new(store.clone(), Duration::from_secs(3600)).unwrap();
        saver.queue(PlayerRecord::new("a", "Ana", Vec2::ONE));
        saver.queue(PlayerRecord::new("b", "refusé", Vec2::ONE));
        saver.queue(PlayerRecord::new("c", "Cléo", Vec2::new(f32::NAN, 0.0)));
        saver.queue(PlayerRecord::new("d", "Dan", Vec2::ONE));
        saver.flush().unwrap();
        let tokens: Vec<String> = store
            .inner
            .snapshot()
            .into_iter()
            .map(|r| r.token)
            .collect();
        assert_eq!(tokens, ["a", "d"]);
        let stats = saver.stats();
        assert_eq!((stats.rejected, stats.pending), (2, 0), "{stats:?}");
    }

    /// Base qui répond mais refuse d'écrire un moment : redémarrage, connexion coupée entre
    /// deux requêtes.
    #[derive(Clone, Default)]
    struct Hiccup {
        inner: MemoryStore,
        refuses: Arc<std::sync::atomic::AtomicBool>,
    }

    impl PlayerStore for Hiccup {
        fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
            self.inner.load(token)
        }

        fn save_batch(&mut self, records: &[PlayerRecord]) -> Result<(), PersistError> {
            if self.refuses.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(PersistError::Query {
                    query: "sauver les joueurs".to_owned(),
                    reason: "connexion fermée".to_owned(),
                });
            }
            self.inner.save_batch(records)
        }

        fn count(&mut self) -> Result<u64, PersistError> {
            self.inner.count()
        }
    }

    #[test]
    fn a_passing_refusal_loses_nobody() {
        use std::sync::atomic::Ordering;
        let store = Hiccup::default();
        let saver = BatchSaver::new(store.clone(), Duration::from_secs(3600)).unwrap();
        for x in [1.0, 2.0] {
            saver.queue(PlayerRecord::new("a", "Ana", Vec2::new(x, 0.0)));
            saver.queue(PlayerRecord::new("b", "Bob", Vec2::new(x, 0.0)));
            store.refuses.store(x > 1.5, Ordering::Relaxed);
            saver.flush().unwrap();
        }
        // Le joueur revient pendant le refus : sa dernière position, pas celle de la base.
        assert_eq!(saver.load("a").unwrap().unwrap().position.x, 2.0);
        store.refuses.store(false, Ordering::Relaxed);
        saver.flush().unwrap();
        let saved = store.inner.snapshot();
        assert!(saved.iter().all(|r| r.position.x == 2.0), "{saved:?}");
    }

    #[test]
    fn committed_changes_survive_a_cut_database_and_a_killed_server() {
        let path = journal_path("killed");
        let store = Picky::new();
        let saver = BatchSaver::new(store.clone(), Duration::from_millis(20)).unwrap();
        assert_eq!(saver.open_journal(&path).unwrap(), 0);
        *store.down.lock().unwrap() = true;
        let mut record = PlayerRecord::new("a", "Ana", Vec2::ONE);
        record.data = serde_json::json!({ "Wallet": { "coins": 12 } });
        saver.commit(vec![record.clone()]).unwrap();
        // Une base coupée répond vite, sans inventer un joueur inconnu.
        let start = Instant::now();
        while saver.stats().failures == 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(saver.load("inconnu").is_err());
        assert_eq!(saver.load("a").unwrap().unwrap().data, record.data);
        assert_eq!(saver.stats().journaled, 1);
        // Serveur tué pendant la coupure : ce fil n'écrira plus jamais rien en base.
        // Le système rend ses fichiers et leur verrou.
        *saver.lock_journal() = None;
        std::mem::forget(saver);

        let fresh = Picky::new();
        let saver = BatchSaver::new(fresh.clone(), Duration::from_secs(3600)).unwrap();
        assert_eq!(saver.open_journal(&path).unwrap(), 1);
        saver.flush().unwrap();
        assert_eq!(fresh.inner.snapshot()[0].data, record.data);
        assert_eq!(saver.stats().journaled, 0);
        // Relu une seconde fois : plus rien à reprendre.
        drop(saver);
        let saver = BatchSaver::new(fresh, Duration::from_secs(3600)).unwrap();
        assert_eq!(saver.open_journal(&path).unwrap(), 0);
    }
}
