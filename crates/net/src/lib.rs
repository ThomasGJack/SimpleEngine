//! Réseau SimpleEngine (phase 8) : serveur autoritaire, clients qui prédisent leur propre
//! déplacement et interpolent les autres.
//!
//! - [`protocol`] : version de protocole, canaux, messages (handshake JSON, instantanés binaires).
//! - [`server`] : [`NetServer`], handshake, jetons de session, réplication des composants marqués.
//! - [`client`] : [`NetClient`], prédiction du joueur local, interpolation des autres.
//! - [`lag`] : [`LaggySocket`], latence / gigue / pertes simulées pour les tests.
//! - [`aoi`] : zone d'intérêt par grille ; [`bots`] : joueurs simulés pour la montée en charge.
//! - Phase 35 : [`bitpack`] (bits, rotations « smallest three »), [`packed`] (instantané
//!   compact), [`compress`] (zstd + dictionnaire), [`priority`] (importance),
//!   [`bandwidth`] (budget par client et mesures).
//!
//! Tout le réseau tourne sur le fil du moteur (sockets UDP non bloquantes) : pas de `tokio`.

pub mod aoi;
pub mod attach;
pub mod bandwidth;
pub mod bitpack;
pub mod bots;
#[cfg(feature = "native")]
pub mod client;
pub mod codec;
pub mod compress;
#[cfg(feature = "native")]
pub mod config;
pub mod delta;
pub mod environment;
pub mod error;
pub mod idhash;
pub mod interest;
pub mod interpolation;
#[cfg(feature = "native")]
pub mod lag;
pub mod layer;
pub mod monitor;
pub mod movement;
#[cfg(feature = "native")]
pub mod outbox;
pub mod packed;
pub mod patch;
pub mod priority;
#[cfg(feature = "native")]
pub mod probe;
pub mod protocol;
pub mod replication;
pub mod roster;
#[cfg(feature = "native")]
pub mod server;
#[cfg(feature = "native")]
pub mod snapshot;
pub mod tilt;
pub mod walk;
#[cfg(feature = "native")]
pub mod world_ids;

pub use aoi::{AoiGrid, DEFAULT_CELL_SIZE};
pub use bandwidth::{
    BandwidthBudget, BandwidthStats, BandwidthSummary, CongestionControl, DEFAULT_CLIENT_BUDGET,
    DetailSummary, TickDetail,
};
pub use bots::BotBrain;
#[cfg(feature = "native")]
pub use client::{
    ClientOptions, ClientState, ControlUpdate, NetClient, PredictionStats, QueueStatus,
    RemoteEntity, RemoteMotion, UpdateNotice,
};
pub use compress::PacketCodec;
#[cfg(feature = "native")]
pub use config::{
    BrainLearningConfig, ModsServerConfig, PlayerSave, RespawnMode, SERVER_CONFIG_EXTENSION,
    SERVER_CONFIG_NAMES, SERVER_CONFIG_VERSION, ServerConfig, WebConfig,
};
pub use environment::{EnvironmentState, EnvironmentWatch, environment_of, write_environment};
pub use error::NetError;
pub use interest::{AutoReach, InterestLayer, NetAudible, NetReach, ViewPoint, reach_cells};
pub use interpolation::{InterpolationBuffer, NetPose, ServerClock, SmoothingSettings};
#[cfg(feature = "native")]
pub use lag::{LagSettings, LaggySocket, LinkSwitch};
pub use layer::{DEFAULT_LAYER, Layer};
pub use monitor::{ConnectionMonitor, NetHealth, NetQuality, NetSample};
pub use movement::{
    AlsoSees, DEFAULT_PLAYER_SPEED, Everywhere, MoveInput, NetId, Player, Replicated,
    add_session_hooks, apply_input, apply_input_facing, from_plane, plane_of, player_color,
    walk_freely, yaw_towards,
};
pub use priority::NetImportance;
pub use protocol::{
    BodyPart, CONTROL_STATE_MAX, ClientMessage, CombatEvent, ControlState, FLAG_AVATAR,
    FLAG_MOVING, HelloMod, InputFrame, MAX_EXTENSION_BYTES, NETCODE_PROTOCOL_ID, NoticeKind,
    POSITION_STEP, PROTOCOL_VERSION, RejectReason, SNAPSHOT_DIMENSION_2D, SNAPSHOT_DIMENSION_3D,
    ServerMessage, Snapshot, SnapshotEntity, connection_config, dequantize_angle, quantize_angle,
};
pub use replication::{LOCAL_FIELDS, ReplicationRegistry, TRANSFORM3D};
#[cfg(feature = "native")]
pub use server::handoff::{Arrival, ExportedKind, ExportedViewer, NET_ID_STRIDE, OwnedViewer};
#[cfg(feature = "native")]
pub use server::{
    Admission, Bot, CONNECT_TOKEN_SECONDS, ControlHook, ExtensionMessage, FireRequest, JoinFilter,
    JoinReport, LobbyEvent, MOVING_HOLD_TICKS, ModCheck, NET_KEY_BYTES, NET_KEY_ENV, NetServer,
    PACKET_OVERHEAD, PlayerSession, PlayerStateKeeper, QueueMember, QueueRow, ServerEvent,
    SessionLoader, SessionLookup, SessionToken, ViewerInfo, ViewerStats, WebAccess,
    WebTransportKind, clean_line, lan_address, new_net_key, parse_net_key, random_client_id,
    spawn_point,
};
#[cfg(feature = "native")]
pub use snapshot::{
    WORLD_IDS_FILE, WORLD_SAVE_FILE, WORLD_TICK_FILE, load_world_snapshot, save_world_snapshot,
};
pub use walk::{
    BUTTON_WALK_CROUCH, BUTTON_WALK_JUMP, BUTTON_WALK_SPRINT, ClientWalker, Ride, RideView,
    ServerWalker, WalkClimb, WalkMove, WalkState,
};
#[cfg(feature = "native")]
pub use world_ids::{WorldIds, give_back_id, remember_id};
