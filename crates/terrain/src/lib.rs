//! Terrain de SimpleEngine (phase 26) : heightmap sculptable, peinture de couches, bruit
//! procédural et érosion, génération depuis une recette JSON ou une description en texte
//! libre, routes et rivières par splines, grottes, fichier `.seterrain`, cuisson en
//! morceaux `.glb` (avec niveaux de détail) affichables par le rendu existant.
//!
//! Pur CPU, sans GPU. Repère : x = est, z = sud (nord = -z), y = haut, 1 unité = 1 m.
//!
//! API pour les autres systèmes : [`Terrain::height_at`], [`Terrain::normal_at`],
//! [`Terrain::is_cave`], [`Terrain::ground_below`], [`Terrain::sample`],
//! [`Terrain::apply_dig`], [`Terrain::chunk_grid`], [`Terrain::chunk_rect`],
//! [`Terrain::chunk_at`], [`mesh::chunk_mesh`].
//!
//! Phase 83 : [`relief`] (**Relief**), terrain volumique en maillage (surplombs, arches,
//! falaises, tunnels), converti depuis la heightmap et streamé par tuiles.

pub mod bake;
pub mod brush;
pub mod cave;
pub mod component;
pub mod describe;
pub mod erosion;
pub mod error;
pub mod exact;
pub mod file;
pub mod glb;
pub mod heightmap;
pub mod layers;
pub mod mesh;
pub mod noise;
pub mod recipe;
pub mod relief;
pub mod river;
pub mod rock;
pub mod solid;
pub mod spline;
pub mod stream;
pub mod terrain;
pub mod wear;

pub use bake::{BakeOptions, BakeOutput, BakedChunk, bake, bake_color};
pub use brush::{Brush, BrushKind, Falloff};
pub use cave::Cave;
pub use component::{TERRAIN_COMPONENT, TerrainComponent, register_terrain_components};
pub use describe::{Interpretation, recipe_from_text};
pub use erosion::ErosionSettings;
pub use error::TerrainError;
pub use file::{TERRAIN_EXTENSION, TERRAIN_VERSION, TerrainFile, stem_of};
pub use heightmap::Heightmap;
pub use layers::{LayerDef, Layers, PaintRules, default_layers};
pub use mesh::{TerrainMesh, chunk_mesh, chunk_mesh_skirted, river_mesh, water_mesh};
pub use recipe::{Feature, RECIPE_VERSION, Side, TerrainRecipe};
pub use relief::{
    ChunkKey, RELIEF_EXTENSION, RELIEF_VERSION, Relief, ReliefBase, ReliefView, SculptMode,
    SculptOp, Shape, bake_relief, bake_relief_columns, relief_chunk_mesh, relief_column_mesh,
};
pub use solid::{TerrainSolids, install_terrain_solids, terrain_colliders, terrain_solids_system};
pub use spline::{SplineKind, TerrainSpline};
pub use stream::TerrainTileLoader;
pub use terrain::{ChunkCoord, SurfaceSample, Terrain};
pub use wear::{TERRAIN_WEAR, TerrainWear, WEAR_SIDE, WearKey, WearTile, is_terrain_piece};
