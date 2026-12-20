//! Stockage PostgreSQL (`sqlx`).
//!
//! `sqlx` est asynchrone : chaque [`PostgresStore`] possède un petit runtime `tokio`
//! mono-fil et attend ses requêtes avec `block_on`. Il est fait pour vivre dans le fil de
//! [`crate::BatchSaver`] ; `tokio` ne touche donc jamais la boucle du moteur.

use std::time::Duration;

use sqlx::Row;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::runtime::Runtime;

use crate::{PersistError, PlayerRecord, PlayerStore};

/// Version du schéma créé par ce moteur (table `se_schema_version`).
pub const SCHEMA_VERSION: i32 = 1;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Stockage des joueurs dans PostgreSQL.
pub struct PostgresStore {
    pub(crate) runtime: Runtime,
    pub(crate) pool: PgPool,
    url: String,
}

impl std::fmt::Debug for PostgresStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgresStore")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// URL sans mot de passe, pour les messages et les journaux.
#[must_use]
pub fn redact_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_owned();
    };
    let rest = &url[scheme_end + 3..];
    let Some(at) = rest.find('@') else {
        return url.to_owned();
    };
    let userinfo = &rest[..at];
    match userinfo.find(':') {
        Some(colon) => format!(
            "{}://{}:***@{}",
            &url[..scheme_end],
            &userinfo[..colon],
            &rest[at + 1..]
        ),
        None => url.to_owned(),
    }
}

pub(crate) fn query_error(query: &str, err: &sqlx::Error) -> PersistError {
    PersistError::Query {
        query: query.to_owned(),
        reason: err.to_string(),
    }
}

impl PostgresStore {
    /// Se connecte à `url` (`postgres://utilisateur:motdepasse@hôte:port/base`) et crée le
    /// schéma s'il n'existe pas. Bloque au plus quelques secondes.
    ///
    /// # Errors
    /// [`PersistError::Connect`] si la base est injoignable, [`PersistError::Schema`] ou
    /// [`PersistError::SchemaTooNew`] si le schéma ne convient pas.
    pub fn connect(url: &str) -> Result<Self, PersistError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| PersistError::Runtime(e.to_string()))?;
        let pool = runtime
            .block_on(
                PgPoolOptions::new()
                    .max_connections(2)
                    .acquire_timeout(CONNECT_TIMEOUT)
                    .connect(url),
            )
            .map_err(|e| PersistError::Connect {
                url: redact_url(url),
                reason: e.to_string(),
            })?;
        let store = Self {
            runtime,
            pool,
            url: redact_url(url),
        };
        store.ensure_schema()?;
        Ok(store)
    }

    /// URL de la base, sans mot de passe.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    fn ensure_schema(&self) -> Result<(), PersistError> {
        let schema = |e: sqlx::Error| PersistError::Schema(e.to_string());
        self.runtime.block_on(async {
            let mut tx = self.pool.begin().await.map_err(schema)?;
            // Sérialise les créations concurrentes (deux serveurs sur la même base).
            sqlx::query("SELECT pg_advisory_xact_lock(7310045)")
                .execute(&mut *tx)
                .await
                .map_err(schema)?;
            sqlx::query("CREATE TABLE IF NOT EXISTS se_schema_version (version INTEGER NOT NULL)")
                .execute(&mut *tx)
                .await
                .map_err(schema)?;
            let found: Option<i32> = sqlx::query("SELECT max(version) FROM se_schema_version")
                .fetch_one(&mut *tx)
                .await
                .and_then(|row| row.try_get(0))
                .map_err(schema)?;
            if let Some(found) = found
                && found > SCHEMA_VERSION
            {
                return Err(PersistError::SchemaTooNew {
                    found,
                    supported: SCHEMA_VERSION,
                });
            }
            sqlx::query(
                "CREATE TABLE IF NOT EXISTS players (
                    token TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    x REAL NOT NULL,
                    y REAL NOT NULL,
                    data JSONB NOT NULL DEFAULT 'null',
                    updated_at BIGINT NOT NULL
                )",
            )
            .execute(&mut *tx)
            .await
            .map_err(schema)?;
            if found.is_none() {
                sqlx::query("INSERT INTO se_schema_version (version) VALUES ($1)")
                    .bind(SCHEMA_VERSION)
                    .execute(&mut *tx)
                    .await
                    .map_err(schema)?;
            }
            tx.commit().await.map_err(schema)
        })
    }

    /// Supprime un joueur (outils, tests). Renvoie `true` s'il existait.
    ///
    /// # Errors
    /// [`PersistError::Query`].
    pub fn delete(&mut self, token: &str) -> Result<bool, PersistError> {
        let done = self
            .runtime
            .block_on(
                sqlx::query("DELETE FROM players WHERE token = $1")
                    .bind(token)
                    .execute(&self.pool),
            )
            .map_err(|e| query_error("supprimer le joueur", &e))?;
        Ok(done.rows_affected() > 0)
    }
}

impl PlayerStore for PostgresStore {
    fn delete(&mut self, token: &str) -> Result<bool, PersistError> {
        PostgresStore::delete(self, token)
    }

    fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
        let row = self
            .runtime
            .block_on(
                sqlx::query(
                    "SELECT token, name, x, y, data::text AS data, updated_at \
                     FROM players WHERE token = $1",
                )
                .bind(token)
                .fetch_optional(&self.pool),
            )
            .map_err(|e| query_error("charger le joueur", &e))?;
        let Some(row) = row else {
            return Ok(None);
        };
        let get = |e: sqlx::Error| query_error("lire le joueur", &e);
        let data: String = row.try_get("data").map_err(get)?;
        let data = serde_json::from_str(&data).map_err(|e| PersistError::InvalidRecord {
            token: token.to_owned(),
            reason: format!("colonne data illisible : {e}"),
        })?;
        Ok(Some(PlayerRecord {
            token: row.try_get("token").map_err(get)?,
            name: row.try_get("name").map_err(get)?,
            position: glam::Vec2::new(
                row.try_get("x").map_err(get)?,
                row.try_get("y").map_err(get)?,
            ),
            data,
            updated_at: row.try_get("updated_at").map_err(get)?,
        }))
    }

    fn save_batch(&mut self, records: &[PlayerRecord]) -> Result<(), PersistError> {
        if records.is_empty() {
            return Ok(());
        }
        for record in records {
            record.validate()?;
        }
        // Un même jeton deux fois ferait échouer l'upsert : on garde le dernier.
        let mut latest: std::collections::BTreeMap<&str, &PlayerRecord> =
            std::collections::BTreeMap::new();
        for record in records {
            latest.insert(record.token.as_str(), record);
        }
        let n = latest.len();
        let (mut tokens, mut names) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let (mut xs, mut ys) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let (mut datas, mut times) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for record in latest.values() {
            tokens.push(record.token.clone());
            names.push(record.name.clone());
            xs.push(record.position.x);
            ys.push(record.position.y);
            datas.push(record.data.to_string());
            times.push(record.updated_at);
        }
        self.runtime
            .block_on(
                sqlx::query(
                    "INSERT INTO players (token, name, x, y, data, updated_at)
                     SELECT t.token, t.name, t.x, t.y, t.data::jsonb, t.updated_at
                     FROM UNNEST($1::text[], $2::text[], $3::real[], $4::real[], $5::text[], $6::bigint[])
                          AS t(token, name, x, y, data, updated_at)
                     ON CONFLICT (token) DO UPDATE SET
                         name = EXCLUDED.name, x = EXCLUDED.x, y = EXCLUDED.y,
                         data = EXCLUDED.data, updated_at = EXCLUDED.updated_at",
                )
                .bind(tokens)
                .bind(names)
                .bind(xs)
                .bind(ys)
                .bind(datas)
                .bind(times)
                .execute(&self.pool),
            )
            .map_err(|e| query_error("sauvegarder les joueurs", &e))?;
        Ok(())
    }

    fn count(&mut self) -> Result<u64, PersistError> {
        let n: i64 = self
            .runtime
            .block_on(sqlx::query("SELECT count(*) FROM players").fetch_one(&self.pool))
            .and_then(|row| row.try_get(0))
            .map_err(|e| query_error("compter les joueurs", &e))?;
        Ok(u64::try_from(n).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_is_hidden() {
        assert_eq!(
            redact_url("postgres://se:secret@127.0.0.1:5432/se"),
            "postgres://se:***@127.0.0.1:5432/se"
        );
        assert_eq!(redact_url("postgres://se@h/db"), "postgres://se@h/db");
        assert_eq!(redact_url("pas une url"), "pas une url");
    }

    #[test]
    fn unreachable_database_gives_readable_error() {
        // Port 1 : rien n'y écoute.
        let err = PostgresStore::connect("postgres://se:secret@127.0.0.1:1/se").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("connexion PostgreSQL impossible"), "{msg}");
        assert!(msg.contains("SE_DATABASE_URL"), "{msg}");
        assert!(
            !msg.contains("secret"),
            "le mot de passe ne doit pas fuiter : {msg}"
        );
    }
}
