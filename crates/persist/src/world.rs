//! Objets du monde modifiable (phase 29) : constructions, meubles, sol creusé, plantes,
//! arbres, propriétés, clés… Chaque objet est un enregistrement JSON identifié par un
//! `uid` stable, rangé dans un « monde » nommé (plusieurs cartes par base).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::{PersistError, now_millis};

/// Version du format d'un enregistrement d'objet (colonne `version`).
pub const WORLD_RECORD_VERSION: u32 = 1;

/// Ce qui est conservé d'un objet du monde entre deux démarrages du serveur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldObjectRecord {
    /// Identifiant stable de l'objet (clé primaire dans son monde).
    pub uid: u64,
    /// Nature de l'objet (`piece`, `furniture`, `plant`…), pour les requêtes et les outils.
    pub kind: String,
    /// Version du format de `data` ([`WORLD_RECORD_VERSION`]).
    pub version: u32,
    /// Composants de l'objet (objet JSON `{"BuildPiece": {...}, ...}`).
    pub data: serde_json::Value,
    /// Dernière modification, en millisecondes depuis l'époque Unix.
    pub updated_at: i64,
}

impl WorldObjectRecord {
    /// Nouvel enregistrement daté de maintenant.
    #[must_use]
    pub fn new(uid: u64, kind: impl Into<String>, data: serde_json::Value) -> Self {
        Self {
            uid,
            kind: kind.into(),
            version: WORLD_RECORD_VERSION,
            data,
            updated_at: now_millis(),
        }
    }

    /// Vérifie que l'enregistrement peut être écrit.
    ///
    /// # Errors
    /// [`PersistError::InvalidWorldObject`] si la nature est vide, `data` n'est pas un objet
    /// JSON ou l'`uid` dépasse ce que PostgreSQL sait stocker (`BIGINT`).
    pub fn validate(&self) -> Result<(), PersistError> {
        let invalid = |reason: &str| PersistError::InvalidWorldObject {
            uid: self.uid,
            reason: reason.to_owned(),
        };
        if self.kind.trim().is_empty() {
            return Err(invalid("nature (kind) vide"));
        }
        if !self.data.is_object() {
            return Err(invalid(
                "data doit être un objet JSON {\"Composant\": valeur}",
            ));
        }
        if i64::try_from(self.uid).is_err() {
            return Err(invalid("uid trop grand (max 2^63 - 1)"));
        }
        Ok(())
    }
}

/// Stockage synchrone des objets du monde. Comme [`crate::PlayerStore`], les appels peuvent
/// bloquer : le serveur passe par [`crate::WorldSaver`] (fil dédié).
pub trait WorldStore: Send + 'static {
    /// Tous les objets du monde, triés par `uid`.
    ///
    /// # Errors
    /// Erreur d'accès au stockage ou enregistrement illisible.
    fn load_all(&mut self) -> Result<Vec<WorldObjectRecord>, PersistError>;

    /// Écrit des objets (insertion ou mise à jour) et en supprime d'autres, tout ou rien.
    ///
    /// # Errors
    /// Erreur d'accès au stockage ou enregistrement invalide ; rien n'est écrit.
    fn apply_batch(
        &mut self,
        upserts: &[WorldObjectRecord],
        deletes: &[u64],
    ) -> Result<(), PersistError>;

    /// Nombre d'objets enregistrés.
    ///
    /// # Errors
    /// Erreur d'accès au stockage.
    fn count(&mut self) -> Result<u64, PersistError>;
}

/// Stockage en mémoire des objets du monde (tests, serveur sans base). Les clones partagent
/// les mêmes données : un serveur redémarré dans un test retrouve son monde.
#[derive(Debug, Clone, Default)]
pub struct MemoryWorldStore {
    objects: Arc<Mutex<BTreeMap<u64, WorldObjectRecord>>>,
    batches: Arc<Mutex<u64>>,
}

impl MemoryWorldStore {
    /// Stockage vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Copie de tous les objets, triés par `uid`.
    #[must_use]
    pub fn snapshot(&self) -> Vec<WorldObjectRecord> {
        self.objects
            .lock()
            .map(|o| o.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Nombre de lots reçus.
    #[must_use]
    pub fn batches_written(&self) -> u64 {
        self.batches.lock().map_or(0, |b| *b)
    }

    fn poisoned() -> PersistError {
        PersistError::Query {
            query: "stockage mémoire du monde".to_owned(),
            reason: "verrou empoisonné par une panique précédente".to_owned(),
        }
    }
}

impl WorldStore for MemoryWorldStore {
    fn load_all(&mut self) -> Result<Vec<WorldObjectRecord>, PersistError> {
        let objects = self.objects.lock().map_err(|_| Self::poisoned())?;
        Ok(objects.values().cloned().collect())
    }

    fn apply_batch(
        &mut self,
        upserts: &[WorldObjectRecord],
        deletes: &[u64],
    ) -> Result<(), PersistError> {
        for record in upserts {
            record.validate()?;
        }
        let mut objects = self.objects.lock().map_err(|_| Self::poisoned())?;
        for uid in deletes {
            objects.remove(uid);
        }
        for record in upserts {
            objects.insert(record.uid, record.clone());
        }
        if let Ok(mut b) = self.batches.lock() {
            *b += 1;
        }
        Ok(())
    }

    fn count(&mut self) -> Result<u64, PersistError> {
        let objects = self.objects.lock().map_err(|_| Self::poisoned())?;
        Ok(objects.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn upsert_delete_and_reload() {
        let mut store = MemoryWorldStore::new();
        let a = WorldObjectRecord::new(1, "piece", json!({"BuildPiece": {"kind": "wall"}}));
        let b = WorldObjectRecord::new(2, "plant", json!({"Plant": {"stage": "seed"}}));
        store.apply_batch(&[a.clone(), b], &[]).unwrap();
        store.apply_batch(&[], &[2]).unwrap();
        assert_eq!(store.load_all().unwrap(), vec![a]);
        assert_eq!(store.count().unwrap(), 1);
        assert_eq!(store.batches_written(), 2);
    }

    #[test]
    fn invalid_record_writes_nothing() {
        let mut store = MemoryWorldStore::new();
        let good = WorldObjectRecord::new(1, "piece", json!({}));
        let bad = WorldObjectRecord::new(2, " ", json!({}));
        let err = store.apply_batch(&[good, bad], &[]).unwrap_err();
        assert!(err.to_string().contains("objet du monde 2"), "{err}");
        assert!(err.to_string().contains("nature"), "{err}");
        assert_eq!(store.count().unwrap(), 0);
        let not_object = WorldObjectRecord::new(3, "piece", json!([1]));
        assert!(not_object.validate().is_err());
    }
}
