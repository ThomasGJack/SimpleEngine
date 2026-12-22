//! Persistance du serveur (phase 10) : enregistrements des joueurs dans PostgreSQL.
//!
//! - [`PlayerRecord`] : ce qui survit à une déconnexion ou à un redémarrage du serveur
//!   (jeton de session, nom, dernière position, composants persistés en JSON).
//! - [`PlayerStore`] : stockage synchrone ; [`MemoryStore`] (tests, serveur sans base) et
//!   [`PostgresStore`] (`sqlx`, schéma créé au démarrage).
//! - [`BatchSaver`] : fil dédié qui écrit par lots, pour que la boucle du serveur ne bloque
//!   jamais sur la base pendant un tick.
//! - Phase 142 : les changements d'inventaire passent d'abord par un journal local, relu au
//!   démarrage ([`BatchSaver::open_journal`]) : ni un serveur tué ni une base coupée ne fait
//!   perdre un objet.
//! - Phase 29 : objets du monde modifiable ([`WorldObjectRecord`], [`WorldStore`],
//!   [`MemoryWorldStore`], [`PostgresWorldStore`], [`WorldSaver`]).

mod error;
mod journal;
mod memory;
mod postgres;
mod record;
mod saver;
mod store;
mod world;
mod world_postgres;
mod world_saver;

pub use error::PersistError;
pub use memory::MemoryStore;
pub use postgres::{PostgresStore, SCHEMA_VERSION, redact_url};
pub use record::{PlayerRecord, now_millis};
pub use saver::{BatchSaver, DEFAULT_BATCH_INTERVAL, PendingLoad, SaverStats};
pub use store::PlayerStore;
pub use world::{MemoryWorldStore, WORLD_RECORD_VERSION, WorldObjectRecord, WorldStore};
pub use world_postgres::{PostgresWorldStore, WORLD_TABLE_VERSION};
pub use world_saver::WorldSaver;

/// Variable d'environnement lue par le serveur pour l'URL PostgreSQL.
pub const DATABASE_URL_ENV: &str = "SE_DATABASE_URL";
