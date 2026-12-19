//! Réseau SimpleEngine (phase 8) : serveur autoritaire, clients qui prédisent leur propre
//! déplacement et interpolent les autres.
//!
//! - [`protocol`] : version de protocole, canaux, messages (handshake JSON, instantanés binaires).
//! - [`server`] : [`NetServer`], handshake, jetons de session, réplication des composants marqués.
//! - [`client`] : [`NetClient`], prédiction du joueur local, interpolation des autres.
//! - [`lag`] : [`LaggySocket`], latence / gigue / pertes simulées pour les tests.
//!
//! Tout le réseau tourne sur le fil du moteur (sockets UDP non bloquantes) : pas de `tokio`.

pub mod client;
pub mod codec;
pub mod config;
pub mod error;
pub mod interpolation;
pub mod lag;
pub mod movement;
pub mod protocol;
pub mod replication;
pub mod server;
pub mod snapshot;

pub use client::{ClientOptions, ClientState, NetClient, RemoteEntity, UpdateNotice};
pub use config::{SERVER_CONFIG_EXTENSION, SERVER_CONFIG_VERSION, ServerConfig};
pub use error::NetError;
pub use interpolation::{InterpolationBuffer, ServerClock};
pub use lag::{LagSettings, LaggySocket};
pub use movement::{
    DEFAULT_PLAYER_SPEED, MoveInput, NetId, Player, Replicated, apply_input, player_color,
};
pub use protocol::{
    ClientMessage, InputFrame, NETCODE_PROTOCOL_ID, PROTOCOL_VERSION, RejectReason, ServerMessage,
    Snapshot, SnapshotEntity, connection_config,
};
pub use replication::ReplicationRegistry;
pub use server::{NetServer, ServerEvent, SessionToken};
pub use snapshot::{WORLD_SAVE_FILE, load_world_snapshot, save_world_snapshot};
