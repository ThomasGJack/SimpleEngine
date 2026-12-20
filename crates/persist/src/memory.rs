//! Stockage en mémoire (tests, serveur lancé sans base).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::{PersistError, PlayerRecord, PlayerStore};

/// Stockage en mémoire. Les clones partagent les mêmes données (pratique pour vérifier
/// dans un test ce qu'un [`crate::BatchSaver`] a écrit).
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    records: Arc<Mutex<BTreeMap<String, PlayerRecord>>>,
    batches: Arc<Mutex<u64>>,
}

impl MemoryStore {
    /// Stockage vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Copie de tous les enregistrements, triés par jeton.
    #[must_use]
    pub fn snapshot(&self) -> Vec<PlayerRecord> {
        self.records
            .lock()
            .map(|r| r.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Nombre d'écritures (`save_batch` / `save_now`) reçues.
    #[must_use]
    pub fn batches_written(&self) -> u64 {
        self.batches.lock().map_or(0, |b| *b)
    }

    fn poisoned() -> PersistError {
        PersistError::Query {
            query: "stockage mémoire".to_owned(),
            reason: "verrou empoisonné par une panique précédente".to_owned(),
        }
    }
}

impl PlayerStore for MemoryStore {
    fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
        let records = self.records.lock().map_err(|_| Self::poisoned())?;
        Ok(records.get(token).cloned())
    }

    fn save_batch(&mut self, records: &[PlayerRecord]) -> Result<(), PersistError> {
        for record in records {
            record.validate()?;
        }
        let mut stored = self.records.lock().map_err(|_| Self::poisoned())?;
        for record in records {
            stored.insert(record.token.clone(), record.clone());
        }
        if let Ok(mut b) = self.batches.lock() {
            *b += 1;
        }
        Ok(())
    }

    fn count(&mut self) -> Result<u64, PersistError> {
        let records = self.records.lock().map_err(|_| Self::poisoned())?;
        Ok(records.len() as u64)
    }

    fn delete(&mut self, token: &str) -> Result<bool, PersistError> {
        let mut records = self.records.lock().map_err(|_| Self::poisoned())?;
        Ok(records.remove(token).is_some())
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::*;

    #[test]
    fn save_then_load_and_update() {
        let mut store = MemoryStore::new();
        assert_eq!(store.load("a").unwrap(), None);
        let mut rec = PlayerRecord::new("a", "Alice", Vec2::new(1.0, 2.0));
        store.save_now(&rec).unwrap();
        rec.position = Vec2::new(5.0, -3.0);
        store.save_batch(&[rec.clone()]).unwrap();
        assert_eq!(store.load("a").unwrap(), Some(rec));
        assert_eq!(store.count().unwrap(), 1);
        assert_eq!(store.batches_written(), 2);
    }

    #[test]
    fn invalid_batch_writes_nothing() {
        let mut store = MemoryStore::new();
        let good = PlayerRecord::new("a", "A", Vec2::ZERO);
        let bad = PlayerRecord::new(" ", "B", Vec2::ZERO);
        let err = store.save_batch(&[good, bad]).unwrap_err();
        assert!(err.to_string().contains("jeton vide"), "{err}");
        assert_eq!(store.count().unwrap(), 0);
    }

    #[test]
    fn nan_position_is_rejected() {
        let rec = PlayerRecord::new("a", "A", Vec2::new(f32::NAN, 0.0));
        assert!(
            rec.validate()
                .unwrap_err()
                .to_string()
                .contains("non finie")
        );
    }
}
