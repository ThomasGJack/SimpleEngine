//! `se_proc` — **Semis**, la génération procédurale par graphes (phase 82).
//!
//! Un graphe [`ProcGraph`] (fichier `.seproc`, JSON) enchaîne des nœuds : terrain (île,
//! montagnes, canyon, plaines), forêt (essences, clairières, lisières), labyrinthe 2D ou 3D,
//! donjon (salles, couloirs, étages, portes et clés), grottes, rivières et routes, village,
//! niveau 2D en tilemap. [`run_graph`] l'exécute de façon **déterministe** (même graine,
//! même monde : [`ProcWorld::fingerprint`]) et rend un [`ProcWorld`] : terrain modifié,
//! plantes, modèles `.glb` des structures, entités du village, tilemaps, repères nommés et un
//! compte rendu par nœud. [`preview_png`] en dessine un aperçu de dessus.
//!
//! [`graph_from_text`] transforme une phrase (« île avec forêt, un labyrinthe et un donjon
//! sous la montagne ») en graphe. Les outils MCP `proc_*` (crate `se_mcp`) posent le résultat
//! dans l'ECS par `Command` (un seul undo par appel). S'appuie sur `se_terrain` (phase 26)
//! et `se_populate` (phase 28).

mod caves;
mod dungeon;
mod forest;
mod graph;
mod grid;
mod level2d;
mod maze;
mod mesh;
mod preview;
mod rivers;
mod rng;
mod shape;
mod text;
mod village;

pub use caves::{CaveMapParams, CaveNetworkParams, cave_map, cave_network};
pub use dungeon::{
    Dungeon, DungeonParams, KeyItem, LockedDoor, Room, RoomKind, Tile, generate_dungeon,
};
pub use forest::{Essence, Forest, ForestParams, forest_species, generate_forest};
pub use graph::{
    GRAPH_EXTENSION, GRAPH_VERSION, LevelOut, Marker, NodeReport, ProcGraph, ProcNode, ProcOp,
    ProcWorld, Structure, StructurePlan, VillageOut, highest_point, run_graph,
};
pub use grid::{DIRS4, Grid};
pub use level2d::{
    Level2d, Level2dKind, Level2dParams, Tile2d, generate_level2d, tile_color, tileset_png,
};
pub use maze::{
    Cell, Maze, MazeParams, OPEN_DOWN, OPEN_E, OPEN_N, OPEN_S, OPEN_UP, OPEN_W, generate_maze,
};
pub use mesh::{DungeonDims, KEY_COLORS, MazeDims, MazeStyle, dungeon_glb, maze_glb};
pub use preview::{level_png, preview_png};
pub use rivers::{
    RiversRoadsParams, river_path, river_sources, river_spline, road_path, road_spline,
};
pub use rng::{ProcRng, sub_seed};
pub use shape::{TerrainKind, TerrainShapeParams, shape_recipe};
pub use text::{TextGraph, graph_from_text};
pub use village::{VillageParams, village_city_params};

/// Erreur lisible d'un générateur (ce qui ne va pas et ce qui est permis).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProcError {
    /// Réglage invalide ou génération impossible.
    #[error("{0}")]
    Invalid(String),
}
