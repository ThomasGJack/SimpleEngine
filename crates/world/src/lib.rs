//! Streaming de monde (World Partition) de SimpleEngine — phase 27.
//!
//! - **Partition** : une carte (`.seworld`) = une grille de tuiles, chacune un fragment de
//!   scène `.sescene` ([`partition_scene`] découpe une grande scène).
//! - **Chargement asynchrone** : des fils d'arrière-plan lisent et valident les tuiles ; le
//!   fil du moteur ne fait que créer les entités, avec un budget de temps par image, par
//!   ordre de priorité (distance et sens du déplacement, préchargement devant), avec des
//!   rayons charger / décharger à hystérésis et plusieurs sources ([`WorldStreamer`]).
//! - **État jamais perdu** : IDs stables (`WorldId` → `EntityId`), état modifié gardé au
//!   déchargement et réécrit par [`WorldStreamer::write_back`].
//! - **Intérieurs sans chargement** : préchargés à l'approche de la porte, actifs à l'entrée.
//! - **Instances** : copies isolées d'un modèle de carte (`InstanceId`).
//! - **Plusieurs cartes par serveur** : `MapId` ; filtre [`Space::sees`] /
//!   [`entities_in_space`].
//! - **Extension** : [`TileContentLoader`] pour brancher d'autres contenus de tuile (terrain).

mod components;
mod error;
mod format;
mod loader;
mod partition;
mod preview;
mod streamer;

pub use components::{
    Dormant, InstanceId, InteriorId, MapId, Space, StreamingSource, TileMember, WorldId,
    WorldInstance, entities_in_space, ground_position, ground_position_of,
    register_world_components,
};
pub use error::WorldError;
pub use format::{
    InstanceTemplate, InteriorDef, TileCoord, TileEntry, TileExtent, WORLD_EXTENSION,
    WORLD_VERSION, WorldFile, parse_tile_scene, tile_scene_text,
};
pub use loader::{CellKey, CustomPiece, TileContentLoader, TileLoadRequest, TilePiece};
pub use partition::{GLOBAL_SCENE_FILE, Partition, PartitionOptions, partition_scene};
pub use preview::{render_preview, state_color};
pub use streamer::{
    CellState, FrameStats, MapSummary, Source, SpaceKey, SpaceSummary, StreamingConfig,
    WorldStatus, WorldStreamer, entity_ground_position, stream_world,
};
