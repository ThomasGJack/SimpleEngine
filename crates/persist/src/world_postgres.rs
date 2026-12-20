//! Objets du monde dans PostgreSQL (phase 29) : table `world_objects`, versionnée dans
//! `se_table_versions`, une ligne par objet et par monde.

use sqlx::Row;

use crate::postgres::query_error;
use crate::{PersistError, PostgresStore, WorldObjectRecord, WorldStore};

/// Version de la table `world_objects` créée par ce moteur.
pub const WORLD_TABLE_VERSION: i32 = 1;

/// Objets d'un monde nommé, stockés dans PostgreSQL.
#[derive(Debug)]
pub struct PostgresWorldStore {
    store: PostgresStore,
    world: String,
}

impl PostgresWorldStore {
    /// Se connecte à `url`, crée les tables si besoin et travaille sur le monde `world`
    /// (ex. `main` ; un nom par carte ou par test).
    ///
    /// # Errors
    /// Voir [`PostgresStore::connect`] ; [`PersistError::SchemaTooNew`] si la table a été
    /// créée par un moteur plus récent ; [`PersistError::InvalidWorldObject`] si `world`
    /// est vide.
    pub fn connect(url: &str, world: &str) -> Result<Self, PersistError> {
        if world.trim().is_empty() {
            return Err(PersistError::InvalidWorldObject {
                uid: 0,
                reason: "nom de monde vide (ex. « main »)".to_owned(),
            });
        }
        let store = PostgresStore::connect(url)?;
        let this = Self {
            store,
            world: world.to_owned(),
        };
        this.ensure_schema()?;
        Ok(this)
    }

    /// Nom du monde.
    #[must_use]
    pub fn world(&self) -> &str {
        &self.world
    }

    /// URL de la base, sans mot de passe.
    #[must_use]
    pub fn url(&self) -> &str {
        self.store.url()
    }

    /// Supprime tous les objets du monde (outils, tests). Renvoie le nombre supprimé.
    ///
    /// # Errors
    /// [`PersistError::Query`].
    pub fn clear(&mut self) -> Result<u64, PersistError> {
        let done = self
            .store
            .runtime
            .block_on(
                sqlx::query("DELETE FROM world_objects WHERE world = $1")
                    .bind(&self.world)
                    .execute(&self.store.pool),
            )
            .map_err(|e| query_error("vider le monde", &e))?;
        Ok(done.rows_affected())
    }

    fn ensure_schema(&self) -> Result<(), PersistError> {
        let schema = |e: sqlx::Error| PersistError::Schema(e.to_string());
        self.store.runtime.block_on(async {
            let mut tx = self.store.pool.begin().await.map_err(schema)?;
            sqlx::query("SELECT pg_advisory_xact_lock(7310046)")
                .execute(&mut *tx)
                .await
                .map_err(schema)?;
            sqlx::query(
                "CREATE TABLE IF NOT EXISTS se_table_versions (
                    name TEXT PRIMARY KEY,
                    version INTEGER NOT NULL
                )",
            )
            .execute(&mut *tx)
            .await
            .map_err(schema)?;
            let found: Option<i32> =
                sqlx::query("SELECT version FROM se_table_versions WHERE name = 'world_objects'")
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(schema)?
                    .map(|row| row.try_get(0))
                    .transpose()
                    .map_err(schema)?;
            if let Some(found) = found
                && found > WORLD_TABLE_VERSION
            {
                return Err(PersistError::SchemaTooNew {
                    found,
                    supported: WORLD_TABLE_VERSION,
                });
            }
            sqlx::query(
                "CREATE TABLE IF NOT EXISTS world_objects (
                    world TEXT NOT NULL,
                    uid BIGINT NOT NULL,
                    kind TEXT NOT NULL,
                    version INTEGER NOT NULL,
                    data JSONB NOT NULL,
                    updated_at BIGINT NOT NULL,
                    PRIMARY KEY (world, uid)
                )",
            )
            .execute(&mut *tx)
            .await
            .map_err(schema)?;
            if found.is_none() {
                sqlx::query(
                    "INSERT INTO se_table_versions (name, version) VALUES ('world_objects', $1)",
                )
                .bind(WORLD_TABLE_VERSION)
                .execute(&mut *tx)
                .await
                .map_err(schema)?;
            }
            tx.commit().await.map_err(schema)
        })
    }
}

impl WorldStore for PostgresWorldStore {
    fn load_all(&mut self) -> Result<Vec<WorldObjectRecord>, PersistError> {
        let rows = self
            .store
            .runtime
            .block_on(
                sqlx::query(
                    "SELECT uid, kind, version, data::text AS data, updated_at \
                     FROM world_objects WHERE world = $1 ORDER BY uid",
                )
                .bind(&self.world)
                .fetch_all(&self.store.pool),
            )
            .map_err(|e| query_error("charger les objets du monde", &e))?;
        let get = |e: sqlx::Error| query_error("lire un objet du monde", &e);
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let uid: i64 = row.try_get("uid").map_err(get)?;
            let uid = u64::try_from(uid).map_err(|_| PersistError::InvalidWorldObject {
                uid: 0,
                reason: format!("uid négatif en base : {uid}"),
            })?;
            let version: i32 = row.try_get("version").map_err(get)?;
            let data: String = row.try_get("data").map_err(get)?;
            let data =
                serde_json::from_str(&data).map_err(|e| PersistError::InvalidWorldObject {
                    uid,
                    reason: format!("colonne data illisible : {e}"),
                })?;
            out.push(WorldObjectRecord {
                uid,
                kind: row.try_get("kind").map_err(get)?,
                version: u32::try_from(version).unwrap_or(0),
                data,
                updated_at: row.try_get("updated_at").map_err(get)?,
            });
        }
        Ok(out)
    }

    fn apply_batch(
        &mut self,
        upserts: &[WorldObjectRecord],
        deletes: &[u64],
    ) -> Result<(), PersistError> {
        if upserts.is_empty() && deletes.is_empty() {
            return Ok(());
        }
        for record in upserts {
            record.validate()?;
        }
        // Un même uid deux fois ferait échouer l'upsert : on garde le dernier.
        let mut latest = std::collections::BTreeMap::new();
        for record in upserts {
            latest.insert(record.uid, record);
        }
        let n = latest.len();
        let (mut uids, mut kinds) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let (mut versions, mut datas) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let mut times = Vec::with_capacity(n);
        for record in latest.values() {
            uids.push(i64::try_from(record.uid).unwrap_or(i64::MAX));
            kinds.push(record.kind.clone());
            versions.push(i32::try_from(record.version).unwrap_or(i32::MAX));
            datas.push(record.data.to_string());
            times.push(record.updated_at);
        }
        let deleted: Vec<i64> = deletes
            .iter()
            .filter(|uid| !latest.contains_key(uid))
            .map(|uid| i64::try_from(*uid).unwrap_or(i64::MAX))
            .collect();
        let world = self.world.clone();
        let pool = &self.store.pool;
        self.store
            .runtime
            .block_on(async move {
                let mut tx = pool.begin().await?;
                if !deleted.is_empty() {
                    sqlx::query("DELETE FROM world_objects WHERE world = $1 AND uid = ANY($2)")
                        .bind(&world)
                        .bind(deleted)
                        .execute(&mut *tx)
                        .await?;
                }
                if !uids.is_empty() {
                    sqlx::query(
                        "INSERT INTO world_objects (world, uid, kind, version, data, updated_at)
                         SELECT $1, t.uid, t.kind, t.version, t.data::jsonb, t.updated_at
                         FROM UNNEST($2::bigint[], $3::text[], $4::int[], $5::text[], $6::bigint[])
                              AS t(uid, kind, version, data, updated_at)
                         ON CONFLICT (world, uid) DO UPDATE SET
                             kind = EXCLUDED.kind, version = EXCLUDED.version,
                             data = EXCLUDED.data, updated_at = EXCLUDED.updated_at",
                    )
                    .bind(&world)
                    .bind(uids)
                    .bind(kinds)
                    .bind(versions)
                    .bind(datas)
                    .bind(times)
                    .execute(&mut *tx)
                    .await?;
                }
                tx.commit().await
            })
            .map_err(|e| query_error("sauvegarder les objets du monde", &e))
    }

    fn count(&mut self) -> Result<u64, PersistError> {
        let n: i64 = self
            .store
            .runtime
            .block_on(
                sqlx::query("SELECT count(*) FROM world_objects WHERE world = $1")
                    .bind(&self.world)
                    .fetch_one(&self.store.pool),
            )
            .and_then(|row| row.try_get(0))
            .map_err(|e| query_error("compter les objets du monde", &e))?;
        Ok(u64::try_from(n).unwrap_or(0))
    }
}
