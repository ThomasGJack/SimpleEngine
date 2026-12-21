//! Cuisson d'un relief en `.glb` par colonne de morceaux, au format des morceaux de la
//! phase 26 ([`BakedChunk`]) : le streaming par tuiles ([`crate::TerrainTileLoader`]) les
//! sert tels quels. Après une sculpture, [`bake_relief_columns`] ne recuit que les colonnes
//! touchées.

use crate::TerrainError;
use crate::bake::{BakeOutput, BakedChunk};
use crate::glb::{GlbMaterial, GlbPart, write_glb};
use crate::terrain::ChunkCoord;

use super::{ChunkKey, Relief, relief_column_mesh};

/// Couleur de la roche cuite (RVBA linéaire).
pub const RELIEF_MATERIAL_COLOR: [f32; 4] = [0.46, 0.42, 0.37, 1.0];

/// Cuit les colonnes indiquées. `prefix` = dossier relatif des `.glb` (ex.
/// `models/relief/falaises`). Les colonnes sans surface sont omises.
///
/// # Errors
/// Base non chargée, colonne hors de la grille, encodage impossible.
pub fn bake_relief_columns(
    relief: &Relief,
    prefix: &str,
    columns: &[ChunkCoord],
) -> Result<BakeOutput, TerrainError> {
    relief.validate_loaded()?;
    let grid = relief.chunk_grid();
    let material = GlbMaterial {
        name: "roche".to_owned(),
        base_color: RELIEF_MATERIAL_COLOR,
        metallic: 0.0,
        roughness: 0.95,
        texture_png: None,
    };
    let mut out = BakeOutput::default();
    for coord in columns {
        if coord.x >= grid[0] || coord.z >= grid[2] {
            return Err(TerrainError::Invalid(format!(
                "colonne ({}, {}) hors du relief « {} » (grille {} × {})",
                coord.x, coord.z, relief.name, grid[0], grid[2]
            )));
        }
        let mesh = relief_column_mesh(relief, coord.x, coord.z);
        if mesh.indices.is_empty() {
            continue;
        }
        let path = format!("{prefix}/{}_{}_{}.glb", relief.name, coord.x, coord.z);
        let glb = write_glb(
            &[GlbPart {
                name: format!("{}_{}_{}", relief.name, coord.x, coord.z),
                mesh: &mesh,
                material: 0,
            }],
            std::slice::from_ref(&material),
        )?;
        let (lo, _) = relief.chunk_bounds(ChunkKey {
            x: coord.x,
            y: 0,
            z: coord.z,
        });
        let cs = relief.chunk_size();
        out.chunks.push(BakedChunk {
            coord: *coord,
            origin: [0.0; 3],
            min: [lo.x, lo.z],
            max: [lo.x + cs, lo.z + cs],
            lods: vec![path.clone()],
            triangles: mesh.triangle_count(),
        });
        out.files.push((path, glb));
    }
    Ok(out)
}

/// Cuit tout le relief (une entrée par colonne qui a de la surface).
///
/// # Errors
/// Voir [`bake_relief_columns`].
pub fn bake_relief(relief: &Relief, prefix: &str) -> Result<BakeOutput, TerrainError> {
    let g = relief.chunk_grid();
    let columns: Vec<ChunkCoord> = (0..g[2])
        .flat_map(|z| (0..g[0]).map(move |x| ChunkCoord { x, z }))
        .collect();
    bake_relief_columns(relief, prefix, &columns)
}

#[cfg(test)]
mod tests {
    use super::super::{SculptMode, SculptOp, Shape};
    use super::*;
    use crate::TerrainTileLoader;
    use glam::{Vec2, Vec3};
    use se_world::{CellKey, TileContentLoader, TileCoord, TileLoadRequest};
    use std::path::Path;

    #[test]
    fn baked_relief_streams_by_tile() {
        let mut r = Relief::flat(
            "falaise",
            Vec3::new(0.0, -8.0, 0.0),
            Vec3::new(64.0, 24.0, 64.0),
            1.0,
            16,
            0.0,
        )
        .expect("relief");
        r.sculpt(SculptOp {
            mode: SculptMode::Add,
            shape: Shape::Box {
                center: [32.0, 6.0, 32.0],
                half_size: [4.0, 6.0, 20.0],
                yaw_degrees: 0.0,
            },
            smooth: 0.0,
        })
        .expect("falaise");
        let out = bake_relief(&r, "models/relief").expect("cuisson");
        assert_eq!(out.chunks.len(), 16, "4 × 4 colonnes de 16 m");
        assert_eq!(out.files.len(), 16);
        assert!(out.files.iter().all(|(_, b)| b.starts_with(b"glTF")));
        let loader = TerrainTileLoader::new("falaise", out.chunks);
        let request = TileLoadRequest {
            map_name: "falaise",
            map_id: 1,
            instance: 0,
            cell: CellKey::Tile(TileCoord { x: 0, z: 0 }),
            tile_size: 32.0,
            bounds: Some((Vec2::ZERO, Vec2::splat(32.0))),
            map_dir: Path::new("."),
        };
        assert_eq!(loader.load(&request).expect("tuile").len(), 4);
        let err = bake_relief_columns(&r, "m", &[ChunkCoord { x: 9, z: 0 }]).expect_err("hors");
        assert!(err.to_string().contains("grille 4 × 4"), "{err}");
    }
}
