//! Stockage PostgreSQL (`sqlx`).
//!
//! `sqlx` est asynchrone : chaque [`PostgresStore`] possède un petit runtime `tokio`
//! mono-fil et attend ses requêtes avec `block_on`. Il est fait pour vivre dans le fil de
//! [`crate::BatchSaver`] ; `tokio` ne touche donc jamais la boucle du moteur.

use std::time::Duration;

use sqlx::Row;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use tokio::runtime::Runtime;

use crate::{PersistError, PlayerRecord, PlayerStore};

/// Version du schéma créé par ce moteur (table `se_schema_version`).
pub const SCHEMA_VERSION: i32 = 1;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Une requête sans réponse après ce délai est abandonnée : câble débranché, base figée…
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);

/// Stockage des joueurs dans PostgreSQL.
pub struct PostgresStore {
    pub(crate) runtime: Runtime,
    pub(crate) pool: PgPool,
    options: PgConnectOptions,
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

/// JSON accepté par PostgreSQL : le caractère nul, refusé par `jsonb`, est retiré. Un seul
/// texte qui en contient ferait sinon échouer la sauvegarde de tous les joueurs du lot.
pub(crate) fn json_text(value: &serde_json::Value) -> String {
    fn clean(value: &serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match value {
            Value::String(s) => Value::String(s.replace('\0', "")),
            Value::Array(items) => Value::Array(items.iter().map(clean).collect()),
            Value::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(k, v)| (k.replace('\0', ""), clean(v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    let text = value.to_string();
    if text.contains("\\u0000") {
        clean(value).to_string()
    } else {
        text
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
        let unreachable = |e: sqlx::Error| PersistError::Connect {
            url: redact_url(url),
            reason: e.to_string(),
        };
        let options: PgConnectOptions = url.parse().map_err(unreachable)?;
        let pool = runtime
            .block_on(Self::pool_options().connect_with(options.clone()))
            .map_err(unreachable)?;
        let store = Self {
            runtime,
            pool,
            options,
            url: redact_url(url),
        };
        store.ensure_schema()?;
        Ok(store)
    }

    fn pool_options() -> PgPoolOptions {
        PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(CONNECT_TIMEOUT)
    }

    /// Exécute une requête sans jamais attendre plus de `QUERY_TIMEOUT`. Après un silence de
    /// la base, les connexions sont jetées : elles ne répondraient plus.
    pub(crate) fn run<T>(
        &mut self,
        query: &str,
        work: impl AsyncFnOnce(PgPool) -> Result<T, sqlx::Error>,
    ) -> Result<T, PersistError> {
        let pool = self.pool.clone();
        let answer = self
            .runtime
            .block_on(async { tokio::time::timeout(QUERY_TIMEOUT, work(pool)).await });
        match answer {
            Ok(result) => result.map_err(|e| query_error(query, &e)),
            Err(_) => {
                let _context = self.runtime.enter();
                self.pool = Self::pool_options().connect_lazy_with(self.options.clone());
                Err(PersistError::Query {
                    query: query.to_owned(),
                    reason: format!("aucune réponse en {} s", QUERY_TIMEOUT.as_secs()),
                })
            }
        }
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
        let done = self.run("supprimer le joueur", async |pool| {
            sqlx::query("DELETE FROM players WHERE token = $1")
                .bind(token)
                .execute(&pool)
                .await
        })?;
        Ok(done.rows_affected() > 0)
    }
}

impl PlayerStore for PostgresStore {
    fn delete(&mut self, token: &str) -> Result<bool, PersistError> {
        PostgresStore::delete(self, token)
    }

    fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
        let row = self.run("charger le joueur", async |pool| {
            sqlx::query(
                "SELECT token, name, x, y, data::text AS data, updated_at \
                 FROM players WHERE token = $1",
            )
            .bind(token)
            .fetch_optional(&pool)
            .await
        })?;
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
            names.push(record.name.replace('\0', ""));
            xs.push(record.position.x);
            ys.push(record.position.y);
            datas.push(json_text(&record.data));
            times.push(record.updated_at);
        }
        self.run("sauvegarder les joueurs", async |pool| {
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
                .execute(&pool)
                .await
        })?;
        Ok(())
    }

    fn count(&mut self) -> Result<u64, PersistError> {
        let n: i64 = self.run("compter les joueurs", async |pool| {
            sqlx::query("SELECT count(*) FROM players")
                .fetch_one(&pool)
                .await
                .and_then(|row| row.try_get(0))
        })?;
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
    fn null_characters_are_removed_and_backslashes_kept() {
        let value = serde_json::json!({ "a\0": ["x\0y", "\\u0000"] });
        let back: serde_json::Value = serde_json::from_str(&json_text(&value)).unwrap();
        assert_eq!(back, serde_json::json!({ "a": ["xy", "\\u0000"] }));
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
