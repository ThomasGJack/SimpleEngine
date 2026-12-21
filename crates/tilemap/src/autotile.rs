//! Auto-tiling : la tuile d'une cellule de terrain dépend de ses voisins de même terrain.
//!
//! ## Masques
//!
//! Un voisin « compte » s'il porte le **même terrain** ; un voisin **hors de la carte compte
//! aussi** (un terrain qui touche le bord continue au-delà, sans bordure).
//!
//! - **`simple16`** (carré / isométrique) : 4 bits `N = 1, E = 2, S = 4, W = 8`
//!   (« N » = ligne `y + 1`). Tuile = `first_tile + masque` (16 variantes consécutives).
//! - **`blob47`** (carré / isométrique) : 8 bits dans le sens horaire
//!   `N = 1, NE = 2, E = 4, SE = 8, S = 16, SW = 32, W = 64, NW = 128`. Un coin (NE, SE, SW,
//!   NW) ne compte que si ses **deux côtés adjacents** sont présents (NE exige N et E…). Il
//!   reste exactement 47 masques réduits possibles ; la variante est la **position du masque
//!   réduit dans la liste de ces 47 masques triés par valeur croissante** (voir
//!   [`BLOB47_MASKS`] : 0 → masque 0, 1 → masque 1 (N seul), 2 → 4 (E seul), 3 → 5 (N+E),
//!   4 → 7 (N+NE+E), …, 46 → 255 (entouré)). Tuile = `first_tile + position`.
//! - **Hexagones** : la disposition est ignorée ; masque de 6 bits dans l'ordre de
//!   [`crate::neighbors`] — pointe en haut : `NE = 1, E = 2, SE = 4, SW = 8, W = 16, NW = 32` ;
//!   à plat : `N = 1, NE = 2, SE = 4, S = 8, SW = 16, NW = 32`. Tuile = `first_tile + masque`
//!   (64 variantes consécutives).
//!
//! Dans [`Tilemap::tiles`], la valeur stockée est `tuile + 1` (0 = vide).

use se_ecs::{TileShape, Tilemap};

use crate::error::format_list;
use crate::geometry::neighbors;
use crate::{TilemapError, validate};

/// Disposition des variantes d'auto-tiling dans le tileset (champ `AutoTileRule::layout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AutoTileLayout {
    /// 4 voisins, 16 variantes (`"simple16"`).
    Simple16,
    /// 8 voisins avec coins, 47 variantes (`"blob47"`).
    Blob47,
}

impl AutoTileLayout {
    /// Lit `"simple16"` ou `"blob47"` (casse et espaces ignorés).
    ///
    /// # Errors
    /// [`TilemapError::UnknownLayout`] avec la liste des valeurs valides.
    pub fn parse(text: &str) -> Result<Self, TilemapError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "simple16" => Ok(Self::Simple16),
            "blob47" => Ok(Self::Blob47),
            _ => Err(TilemapError::UnknownLayout(text.to_owned())),
        }
    }

    /// Nom dans les fichiers.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Simple16 => "simple16",
            Self::Blob47 => "blob47",
        }
    }

    /// Nombre de variantes à prévoir dans le tileset pour cette forme de grille.
    #[must_use]
    pub const fn variant_count(self, shape: TileShape) -> u32 {
        match (shape, self) {
            (TileShape::HexPointy | TileShape::HexFlat, _) => 64,
            (_, Self::Simple16) => 16,
            (_, Self::Blob47) => 47,
        }
    }
}

impl std::str::FromStr for AutoTileLayout {
    type Err = TilemapError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

const N: u8 = 1;
const NE: u8 = 2;
const E: u8 = 4;
const SE: u8 = 8;
const S: u8 = 16;
const SW: u8 = 32;
const W: u8 = 64;
const NW: u8 = 128;

/// Réduit un masque 8 voisins : retire chaque coin dont un des deux côtés manque.
#[must_use]
pub const fn blob_reduce(mask: u8) -> u8 {
    let mut m = mask;
    if mask & (N | E) != (N | E) {
        m &= !NE;
    }
    if mask & (S | E) != (S | E) {
        m &= !SE;
    }
    if mask & (S | W) != (S | W) {
        m &= !SW;
    }
    if mask & (N | W) != (N | W) {
        m &= !NW;
    }
    m
}

const fn build_blob47() -> [u8; 47] {
    let mut out = [0u8; 47];
    let mut n = 0;
    let mut m: u16 = 0;
    while m < 256 {
        #[allow(clippy::cast_possible_truncation)]
        let mb = m as u8;
        if blob_reduce(mb) == mb {
            out[n] = mb;
            n += 1;
        }
        m += 1;
    }
    out
}

/// Les 47 masques réduits de `blob47`, triés par valeur croissante : la variante `i` du
/// tileset correspond au masque `BLOB47_MASKS[i]`.
pub const BLOB47_MASKS: [u8; 47] = build_blob47();

const fn build_blob_index() -> [u8; 256] {
    let mut out = [0u8; 256];
    let mut m: u16 = 0;
    while m < 256 {
        #[allow(clippy::cast_possible_truncation)]
        let reduced = blob_reduce(m as u8);
        let mut i = 0;
        while i < 47 {
            if BLOB47_MASKS[i] == reduced {
                #[allow(clippy::cast_possible_truncation)]
                {
                    out[m as usize] = i as u8;
                }
            }
            i += 1;
        }
        m += 1;
    }
    out
}

const BLOB47_INDEX: [u8; 256] = build_blob_index();

/// Variante `blob47` (0..47) d'un masque 8 voisins brut (réduit automatiquement).
#[must_use]
pub const fn blob47_index(mask: u8) -> u8 {
    BLOB47_INDEX[mask as usize]
}

/// Masque de voisins de même terrain pour la cellule `(x, y)`.
fn neighbor_mask(map: &Tilemap, x: u32, y: u32, diagonals: bool) -> u8 {
    let here = map.terrain[cell_index(map, x, y)];
    let mut mask = 0u8;
    for (bit, (nx, ny)) in neighbors(map.shape, i64::from(x), i64::from(y), diagonals)
        .into_iter()
        .enumerate()
    {
        let same = match (u32::try_from(nx), u32::try_from(ny)) {
            (Ok(nx), Ok(ny)) if nx < map.width && ny < map.height => {
                map.terrain[cell_index(map, nx, ny)] == here
            }
            _ => true,
        };
        if same {
            mask |= 1 << bit;
        }
    }
    mask
}

pub(crate) fn cell_index(map: &Tilemap, x: u32, y: u32) -> usize {
    y as usize * map.width as usize + x as usize
}

/// Variante (0..) choisie pour une cellule de terrain, selon la forme et la disposition.
#[must_use]
pub fn autotile_variant(map: &Tilemap, x: u32, y: u32, layout: AutoTileLayout) -> u32 {
    match (map.shape, layout) {
        (TileShape::HexPointy | TileShape::HexFlat, _) => u32::from(neighbor_mask(map, x, y, true)),
        (_, AutoTileLayout::Simple16) => u32::from(neighbor_mask(map, x, y, false)),
        (_, AutoTileLayout::Blob47) => u32::from(blob47_index(neighbor_mask(map, x, y, true))),
    }
}

/// Recalcule [`Tilemap::tiles`] à partir de [`Tilemap::terrain`] et des règles
/// [`Tilemap::autotile`]. Renvoie le nombre de cellules dont la tuile a changé.
///
/// - `terrain` vide : rien à faire (`Ok(0)`).
/// - cellule de terrain 0 : sa tuile est laissée telle quelle (tuile posée à la main).
/// - retournements des tuiles auto-tilées : remis à zéro.
///
/// # Errors
/// Carte invalide ([`validate`]), terrain sans règle ([`TilemapError::MissingRule`]),
/// disposition inconnue ([`TilemapError::UnknownLayout`]).
pub fn apply_autotile(map: &mut Tilemap) -> Result<usize, TilemapError> {
    validate(map)?;
    if map.terrain.is_empty() {
        return Ok(0);
    }
    let mut rules: [Option<(AutoTileLayout, u32)>; 256] = [None; 256];
    for rule in &map.autotile {
        rules[usize::from(rule.terrain)] =
            Some((AutoTileLayout::parse(&rule.layout)?, rule.first_tile));
    }
    let mut changed = 0;
    for y in 0..map.height {
        for x in 0..map.width {
            let i = cell_index(map, x, y);
            let t = map.terrain[i];
            if t == 0 {
                continue;
            }
            let Some((layout, first)) = rules[usize::from(t)] else {
                let mut existing: Vec<u8> = map.autotile.iter().map(|r| r.terrain).collect();
                existing.sort_unstable();
                existing.dedup();
                return Err(TilemapError::MissingRule {
                    terrain: t,
                    x,
                    y,
                    existing: format_list(existing),
                });
            };
            let value = first
                .saturating_add(autotile_variant(map, x, y, layout))
                .saturating_add(1);
            if map.tiles[i] != value {
                map.tiles[i] = value;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// Ce que [`paint`] pose dans les cellules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintValue {
    /// Tuile brute, même encodage que [`Tilemap::tiles`] (0 = vide, `n` = tuile `n − 1`,
    /// bits de retournement autorisés). Efface le terrain de la cellule.
    Tile(u32),
    /// Terrain auto-tilé (1..=255) ; 0 retire le terrain mais garde la tuile actuelle.
    Terrain(u8),
    /// Vide la cellule (tuile et terrain).
    Erase,
}

/// Peint des cellules puis relance l'auto-tiling (sur toute la carte). Renvoie le nombre de
/// tuiles modifiées par l'auto-tiling.
///
/// `terrain` est créé (rempli de 0) au premier terrain peint. Aucune cellule n'est modifiée
/// si l'une d'elles est hors carte.
///
/// # Errors
/// [`TilemapError::CellOutOfBounds`], carte invalide, ou erreur d'auto-tiling (la peinture
/// est alors déjà appliquée ; ajoute la règle manquante puis relance [`apply_autotile`]).
pub fn paint(
    map: &mut Tilemap,
    cells: &[(u32, u32)],
    value: PaintValue,
) -> Result<usize, TilemapError> {
    validate(map)?;
    if let Some(&(x, y)) = cells
        .iter()
        .find(|&&(x, y)| x >= map.width || y >= map.height)
    {
        return Err(crate::out_of_bounds(map, x, y));
    }
    let len = map.tiles.len();
    if matches!(value, PaintValue::Terrain(t) if t != 0) && map.terrain.is_empty() {
        map.terrain = vec![0; len];
    }
    for &(x, y) in cells {
        let i = cell_index(map, x, y);
        match value {
            PaintValue::Tile(t) => {
                map.tiles[i] = t;
                if let Some(slot) = map.terrain.get_mut(i) {
                    *slot = 0;
                }
            }
            PaintValue::Terrain(t) => {
                if let Some(slot) = map.terrain.get_mut(i) {
                    *slot = t;
                }
            }
            PaintValue::Erase => {
                map.tiles[i] = 0;
                if let Some(slot) = map.terrain.get_mut(i) {
                    *slot = 0;
                }
            }
        }
    }
    apply_autotile(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_map;
    use se_ecs::AutoTileRule;

    fn rule(terrain: u8, layout: &str, first_tile: u32) -> AutoTileRule {
        AutoTileRule {
            terrain,
            layout: layout.to_owned(),
            first_tile,
        }
    }

    #[test]
    fn blob47_has_exactly_47_distinct_masks() {
        let mut seen = std::collections::BTreeSet::new();
        for m in 0..=255u8 {
            seen.insert(blob_reduce(m));
            assert!(blob47_index(m) < 47);
            assert_eq!(BLOB47_MASKS[usize::from(blob47_index(m))], blob_reduce(m));
        }
        assert_eq!(seen.len(), 47);
        assert!(BLOB47_MASKS.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(&BLOB47_MASKS[..5], &[0, 1, 4, 5, 7]);
        assert_eq!(BLOB47_MASKS[46], 255);
        // Coin sans ses côtés : ignoré.
        assert_eq!(blob47_index(NE), 0);
    }

    #[test]
    fn layout_parse_lists_valid_values() {
        assert_eq!(
            AutoTileLayout::parse(" Blob47 "),
            Ok(AutoTileLayout::Blob47)
        );
        let err = AutoTileLayout::parse("wang").unwrap_err().to_string();
        assert!(err.contains("simple16") && err.contains("blob47"), "{err}");
    }

    #[test]
    fn simple16_masks() {
        let mut map = new_map(TileShape::Square, 3, 3, [1.0, 1.0]);
        map.autotile.push(rule(1, "simple16", 100));
        // Croix au centre : centre = N+E+S+W.
        paint(
            &mut map,
            &[(1, 1), (1, 2), (2, 1), (1, 0), (0, 1)],
            PaintValue::Terrain(1),
        )
        .unwrap();
        let at = |m: &Tilemap, x, y| m.tiles[cell_index(m, x, y)];
        assert_eq!(at(&map, 1, 1), 100 + 15 + 1);
        // (1,2) : bord haut (N hors carte compte) + S ; E et W sont vides.
        assert_eq!(at(&map, 1, 2), 100 + (1 | 4) + 1);
        // (0,1) : W hors carte + E.
        assert_eq!(at(&map, 0, 1), 100 + (2 | 8) + 1);
        // Coin vide : intact.
        assert_eq!(at(&map, 0, 0), 0);
        // Effacer le centre change les voisins.
        paint(&mut map, &[(1, 1)], PaintValue::Erase).unwrap();
        assert_eq!(at(&map, 1, 1), 0);
        assert_eq!(at(&map, 1, 2), 100 + 1 + 1);
    }

    #[test]
    fn blob47_full_block_and_missing_rule() {
        let mut map = new_map(TileShape::Square, 4, 4, [1.0, 1.0]);
        map.autotile.push(rule(2, "blob47", 10));
        let all: Vec<(u32, u32)> = (0..4).flat_map(|y| (0..4).map(move |x| (x, y))).collect();
        paint(&mut map, &all, PaintValue::Terrain(2)).unwrap();
        assert!(map.tiles.iter().all(|&t| t == 10 + 46 + 1));
        // Trou au milieu : (1,1) voit son coin NE (2,2) disparaître.
        paint(&mut map, &[(2, 2)], PaintValue::Terrain(0)).unwrap();
        let expected = blob47_index(!NE);
        assert_eq!(
            map.tiles[cell_index(&map, 1, 1)],
            10 + u32::from(expected) + 1
        );
        let err = paint(&mut map, &[(0, 0)], PaintValue::Terrain(3)).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("terrain 3") && text.contains("2"), "{text}");
    }

    #[test]
    fn hex_uses_six_bits() {
        let mut map = new_map(TileShape::HexPointy, 3, 3, [1.0, 1.0]);
        map.autotile.push(rule(1, "simple16", 0));
        paint(&mut map, &[(1, 1)], PaintValue::Terrain(1)).unwrap();
        // Tous les voisins sont dans la carte et vides.
        assert_eq!(map.tiles[cell_index(&map, 1, 1)], 1);
        paint(&mut map, &[(2, 1)], PaintValue::Terrain(1)).unwrap();
        // E = bit 1.
        assert_eq!(map.tiles[cell_index(&map, 1, 1)], 2 + 1);
    }

    #[test]
    fn paint_out_of_bounds_changes_nothing() {
        let mut map = new_map(TileShape::Square, 2, 2, [1.0, 1.0]);
        let err = paint(&mut map, &[(0, 0), (5, 1)], PaintValue::Tile(3)).unwrap_err();
        assert!(err.to_string().contains("colonnes 0 à 1"), "{err}");
        assert!(map.tiles.iter().all(|&t| t == 0));
        paint(&mut map, &[(0, 0)], PaintValue::Tile(3)).unwrap();
        assert_eq!(map.tiles[0], 3);
        assert!(map.terrain.is_empty());
    }
}
