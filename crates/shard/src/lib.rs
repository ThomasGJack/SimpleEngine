//! Sharding SimpleEngine (phase 34) : un monde réparti sur plusieurs serveurs.
//!
//! - [`map`] : carte des zones (`.secluster`, TOML versionné), propriété d'une position,
//!   hystérésis des transferts, marges des fantômes.
//! - [`message`] : messages entre shards (transfert, fantômes, état, fermeture).
//! - [`link`] : lien entre shards ([`ShardLink`], [`MemoryHub`] pour les shards d'un même
//!   processus).
//! - [`node`] : [`ShardNode`], la partie sharding d'un serveur de jeu : transferts aux
//!   frontières, fantômes, instances.
//!
//! Le client passe d'un shard à l'autre grâce au message réseau `Transfer` de `se_net` :
//! même partie, même monde miroir, même prédiction, aucun écran de chargement.

pub mod error;
pub mod link;
pub mod map;
pub mod message;
pub mod node;
pub mod weather;

pub use error::ShardError;
pub use link::{MemoryHub, MemoryLink, ShardLink};
pub use map::{
    CLUSTER_EXTENSION, CLUSTER_MAP_VERSION, ClusterMap, InstanceSettings, Rect, ZoneDef,
    is_valid_shard_name,
};
pub use message::{GhostState, ShardKind, ShardMessage, ShardStatus};
pub use node::{
    Ghost, InstanceInfo, InstanceRequest, InstanceSpawner, ShardNode, ShardStats, TransferReport,
    spawn_travelers,
};
pub use weather::ZoneWeather;
