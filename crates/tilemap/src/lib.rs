//! `se_tilemap` — logique des tilemaps 2D (phase 25), sans GPU.
//!
//! Le composant [`se_ecs::Tilemap`] ne contient que des données ; ce crate fournit :
//!
//! - la géométrie des grilles carrées, isométriques et hexagonales ([`cell_center`],
//!   [`world_to_cell`], [`neighbors`], [`map_bounds`]) ;
//! - les quads à dessiner, retournements Tiled compris ([`tile_quads`]), et les rectangles
//!   qui bloquent la lumière ([`occluder_rects`]) ;
//! - l'auto-tiling `simple16` / `blob47` / hexagonal ([`apply_autotile`], [`paint`]) ;
//! - l'import de cartes Tiled `.tmx` / `.tsx` ([`import_tmx`]) ;
//! - la validation avec des erreurs lisibles par une IA ([`validate`], [`TilemapError`]).

mod autotile;
mod error;
mod geometry;
mod quads;
mod tmx;
mod xml;

use se_ecs::{TILE_ID_MASK, TileShape, Tilemap};

pub use autotile::{
    AutoTileLayout, BLOB47_MASKS, PaintValue, apply_autotile, autotile_variant, blob_reduce,
    blob47_index, paint,
};
pub use error::TilemapError;
pub use geometry::{cell_center, map_bounds, neighbors, neighbors_in_map, world_to_cell};
pub use quads::{TileQuad, occluder_rects, tile_quads};
pub use tmx::{DEFAULT_PIXELS_PER_METER, TmxImport, TmxOptions, import_tmx, import_tmx_str};

/// Tilemap vide (toutes les cellules à 0) de `width × height` cellules de `cell_size` mètres.
///
/// Les champs du tileset (`tileset`, `tile_px`, `columns`) gardent leurs valeurs par défaut.
#[must_use]
pub fn new_map(shape: TileShape, width: u32, height: u32, cell_size: [f32; 2]) -> Tilemap {
    Tilemap {
        shape,
        width,
        height,
        cell_size,
        tiles: vec![0; width as usize * height as usize],
        ..Tilemap::default()
    }
}

pub(crate) fn out_of_bounds(map: &Tilemap, x: u32, y: u32) -> TilemapError {
    TilemapError::CellOutOfBounds {
        x,
        y,
        width: map.width,
        height: map.height,
        max_x: map.width.saturating_sub(1),
        max_y: map.height.saturating_sub(1),
    }
}

/// Vérifie la cohérence d'une tilemap : tailles de `tiles` / `terrain`, taille des cellules,
/// tuiles du tileset, règles d'auto-tiling.
///
/// # Errors
/// La première incohérence trouvée, avec ce qui est attendu.
pub fn validate(map: &Tilemap) -> Result<(), TilemapError> {
    let expected = map.width as usize * map.height as usize;
    if map.tiles.len() != expected {
        return Err(TilemapError::SizeMismatch {
            field: "tiles",
            len: map.tiles.len(),
            expected,
            width: map.width,
            height: map.height,
            hint: "",
        });
    }
    if !map.terrain.is_empty() && map.terrain.len() != expected {
        return Err(TilemapError::SizeMismatch {
            field: "terrain",
            len: map.terrain.len(),
            expected,
            width: map.width,
            height: map.height,
            hint: " ; laisse `terrain` vide pour désactiver l'auto-tiling",
        });
    }
    let [cw, ch] = map.cell_size;
    if !(cw.is_finite() && ch.is_finite() && cw > 0.0 && ch > 0.0) {
        return Err(TilemapError::InvalidMap(format!(
            "cell_size [{cw}, {ch}] : les deux valeurs doivent être des mètres > 0"
        )));
    }
    if map.tile_px[0] == 0 || map.tile_px[1] == 0 {
        return Err(TilemapError::InvalidMap(format!(
            "tile_px [{}, {}] : la taille d'une tuile du tileset doit être > 0 pixel",
            map.tile_px[0], map.tile_px[1]
        )));
    }
    if map.columns == 0 {
        return Err(TilemapError::InvalidMap(
            "columns = 0 : indique le nombre de tuiles par ligne du tileset (≥ 1)".to_owned(),
        ));
    }
    let mut seen = [false; 256];
    for rule in &map.autotile {
        if rule.terrain == 0 {
            return Err(TilemapError::InvalidMap(
                "règle d'auto-tiling pour le terrain 0 : 0 signifie « pas de terrain », \
                 utilise 1 à 255"
                    .to_owned(),
            ));
        }
        if std::mem::replace(&mut seen[usize::from(rule.terrain)], true) {
            return Err(TilemapError::InvalidMap(format!(
                "deux règles d'auto-tiling pour le terrain {} : garde-en une seule",
                rule.terrain
            )));
        }
        AutoTileLayout::parse(&rule.layout)?;
    }
    Ok(())
}

/// [`validate`], puis vérifie que chaque tuile existe dans un tileset de `tileset_px`
/// pixels (largeur, hauteur).
///
/// # Errors
/// Incohérence de la carte, tileset trop étroit pour `columns`, ou tuile hors du tileset.
pub fn validate_tileset(map: &Tilemap, tileset_px: (u32, u32)) -> Result<(), TilemapError> {
    validate(map)?;
    let [tw, th] = map.tile_px;
    let fit_columns = tileset_px.0 / tw;
    if fit_columns < map.columns {
        return Err(TilemapError::InvalidMap(format!(
            "columns = {} mais le tileset de {}×{} px ne contient que {fit_columns} colonnes \
             de {tw} px",
            map.columns, tileset_px.0, tileset_px.1
        )));
    }
    let rows = tileset_px.1 / th;
    let count = rows.saturating_mul(map.columns);
    for (i, &raw) in map.tiles.iter().enumerate() {
        let id = raw & TILE_ID_MASK;
        if id != 0 && id > count {
            let x = u32::try_from(i % map.width as usize).unwrap_or(0);
            let y = u32::try_from(i / map.width as usize).unwrap_or(0);
            return Err(TilemapError::TileOutOfTileset {
                x,
                y,
                tile: id - 1,
                count,
                columns: map.columns,
                rows,
                last: count.saturating_sub(1),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_reports_sizes() {
        let mut m = new_map(TileShape::Square, 3, 2, [1.0, 1.0]);
        assert!(validate(&m).is_ok());
        m.tiles.pop();
        let e = validate(&m).unwrap_err().to_string();
        assert!(e.contains("5 valeurs, attendu 6"), "{e}");
        m.tiles.push(0);
        m.terrain = vec![0; 2];
        assert!(validate(&m).unwrap_err().to_string().contains("terrain"));
        m.terrain.clear();
        m.cell_size = [0.0, 1.0];
        assert!(validate(&m).is_err());
    }

    #[test]
    fn validate_tileset_reports_bad_tile() {
        let mut m = new_map(TileShape::Square, 2, 1, [1.0, 1.0]);
        m.columns = 2;
        m.tiles = vec![4, 5];
        let e = validate_tileset(&m, (32, 32)).unwrap_err().to_string();
        assert!(
            e.contains("tuile 4 en (1, 0)") && e.contains("indices 0 à 3"),
            "{e}"
        );
        assert!(validate_tileset(&m, (32, 48)).is_ok());
    }
}
