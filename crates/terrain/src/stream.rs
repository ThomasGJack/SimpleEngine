//! Terrain streamé : [`TerrainTileLoader`] branche les morceaux cuits ([`BakedChunk`]) dans
//! le streaming de monde de la phase 27 (`se_world`). Chaque tuile chargée reçoit les
//! morceaux dont le centre tombe dans son rectangle, sous forme d'entités régénérables
//! (`Name` + `Transform3d` + `Model3d`), supprimées au déchargement et jamais sauvegardées.

use glam::Vec2;
use se_world::{CellKey, TileContentLoader, TileLoadRequest, TilePiece};
use serde_json::json;

use crate::bake::BakedChunk;

/// Chargeur de tuiles qui sert les morceaux d'un terrain cuit.
#[derive(Debug, Clone)]
pub struct TerrainTileLoader {
    /// Nom du terrain (préfixe des entités, journal).
    pub terrain: String,
    /// Morceaux cuits (sortie de [`crate::bake`]).
    pub chunks: Vec<BakedChunk>,
    /// Niveau de détail utilisé (0 = le plus détaillé ; borné au dernier disponible).
    pub lod: usize,
}

impl TerrainTileLoader {
    /// Chargeur au niveau de détail 0.
    #[must_use]
    pub fn new(terrain: &str, chunks: Vec<BakedChunk>) -> Self {
        Self {
            terrain: terrain.to_owned(),
            chunks,
            lod: 0,
        }
    }

    /// Morceaux dont le centre est dans `[min, max)` (bornes d'une tuile).
    #[must_use]
    pub fn chunks_in(&self, min: Vec2, max: Vec2) -> Vec<&BakedChunk> {
        self.chunks
            .iter()
            .filter(|c| {
                let center = (Vec2::from(c.min) + Vec2::from(c.max)) * 0.5;
                center.x >= min.x && center.x < max.x && center.y >= min.y && center.y < max.y
            })
            .collect()
    }
}

impl TileContentLoader for TerrainTileLoader {
    fn name(&self) -> &str {
        "terrain"
    }

    fn load(&self, request: &TileLoadRequest<'_>) -> Result<Vec<TilePiece>, String> {
        let (CellKey::Tile(_), Some((min, max))) = (request.cell, request.bounds) else {
            // Les intérieurs n'ont pas de terrain.
            return Ok(Vec::new());
        };
        let mut pieces = Vec::new();
        for chunk in self.chunks_in(min, max) {
            let Some(model) = chunk
                .lods
                .get(self.lod.min(chunk.lods.len().saturating_sub(1)))
            else {
                return Err(format!(
                    "morceau ({}, {}) du terrain « {} » sans fichier .glb (lods vide) : \
                     recuire le terrain (terrain_bake)",
                    chunk.coord.x, chunk.coord.z, self.terrain
                ));
            };
            let components = json!({
                "Name": format!("{}_{}_{}", self.terrain, chunk.coord.x, chunk.coord.z),
                "Transform3d": { "translation": chunk.origin },
                "Model3d": { "model": model },
            });
            pieces.push(TilePiece::Entity(
                serde_json::from_value(components).map_err(|e| e.to_string())?,
            ));
        }
        Ok(pieces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BakeOptions, Terrain, bake};
    use se_world::TileCoord;
    use std::path::Path;

    #[test]
    fn tiles_get_their_baked_chunks() {
        let terrain = Terrain::flat("ile", Vec2::splat(512.0), 4.0, 0.0).expect("terrain");
        let out = bake(
            &terrain,
            "models/terrain/ile",
            &BakeOptions {
                chunk_size: 128.0,
                texture_size: 16,
                lods: 2,
                sea: false,
            },
        )
        .expect("cuisson");
        let loader = TerrainTileLoader::new("ile", out.chunks.clone());
        assert_eq!(loader.chunks.len(), 16);
        let request = TileLoadRequest {
            map_name: "ile",
            map_id: 1,
            instance: 0,
            cell: CellKey::Tile(TileCoord { x: 0, z: 0 }),
            tile_size: 256.0,
            bounds: Some((Vec2::ZERO, Vec2::splat(256.0))),
            map_dir: Path::new("."),
        };
        let pieces = loader.load(&request).expect("chargement");
        assert_eq!(pieces.len(), 4, "4 morceaux de 128 m par tuile de 256 m");
        let TilePiece::Entity(first) = &pieces[0] else {
            panic!("entité attendue");
        };
        let model = first["Model3d"]["model"].as_str().expect("modèle");
        assert!(model.ends_with("_lod0.glb"), "{model}");
        // Un intérieur ne reçoit rien.
        let interior = TileLoadRequest {
            cell: CellKey::Interior(3),
            bounds: None,
            ..request
        };
        assert!(loader.load(&interior).expect("intérieur").is_empty());
    }
}
