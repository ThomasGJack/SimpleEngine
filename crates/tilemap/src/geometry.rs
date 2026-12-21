//! Géométrie des grilles : centre d'une cellule, cellule sous un point, voisins, bornes.
//!
//! Toutes les positions sont en mètres, relatives au coin bas gauche de la carte
//! (l'origine du `Transform` de l'entité), Y vers le haut, ligne 0 en bas.
//!
//! Conventions par forme (`w`, `h` = `cell_size`) :
//!
//! - **Square** : cellule `(x, y)` = rectangle `[x·w, (x+1)·w] × [y·h, (y+1)·h]`.
//! - **Isometric** (losange façon Tiled) : losange de `w × h`. La colonne `x` monte vers la
//!   droite et descend, la ligne `y` monte vers la droite : centre
//!   `((x + y + 1)·w/2, (width − x + y)·h/2)`. La cellule `(0, 0)` est le coin gauche de la
//!   carte, `(width−1, height−1)` le coin droit (même image que dans Tiled une fois les lignes
//!   retournées).
//! - **HexPointy** (pointe en haut) : hexagone de `w × h`, lignes espacées de `3h/4`, les
//!   lignes **impaires** décalées de `w/2` vers la droite.
//! - **HexFlat** (côté plat en haut) : hexagone de `w × h`, colonnes espacées de `3w/4`, les
//!   colonnes **paires** relevées de `h/2` (donc les colonnes impaires plus basses, comme
//!   Tiled « staggeraxis x, staggerindex odd » une fois les lignes retournées).
//!
//! Les hexagones peuvent être étirés (`w`, `h` quelconques) : ce sont des hexagones
//! réguliers mis à l'échelle, qui pavent toujours le plan.

use glam::Vec2;
use se_ecs::{TileShape, Tilemap};

fn cell_wh(map: &Tilemap) -> (f32, f32) {
    (map.cell_size[0], map.cell_size[1])
}

/// Centre de la cellule `(x, y)` en mètres (coordonnées de la carte, voir le module).
///
/// Ne vérifie pas que la cellule est dans la carte (les cellules hors carte ont aussi un
/// centre, utile pour les aperçus).
#[must_use]
pub fn cell_center(map: &Tilemap, x: u32, y: u32) -> Vec2 {
    cell_center_i(map, i64::from(x), i64::from(y))
}

#[allow(clippy::cast_precision_loss)]
pub(crate) fn cell_center_i(map: &Tilemap, x: i64, y: i64) -> Vec2 {
    let (w, h) = cell_wh(map);
    let (xf, yf) = (x as f32, y as f32);
    match map.shape {
        TileShape::Square => Vec2::new((xf + 0.5) * w, (yf + 0.5) * h),
        TileShape::Isometric => Vec2::new(
            (xf + yf + 1.0) * w * 0.5,
            (map.width as f32 - xf + yf) * h * 0.5,
        ),
        TileShape::HexPointy => {
            let shift = if y.rem_euclid(2) == 1 { 0.5 * w } else { 0.0 };
            Vec2::new(xf * w + 0.5 * w + shift, yf * 0.75 * h + 0.5 * h)
        }
        TileShape::HexFlat => {
            let raise = if x.rem_euclid(2) == 0 { 0.5 * h } else { 0.0 };
            Vec2::new(xf * 0.75 * w + 0.5 * w, yf * h + 0.5 * h + raise)
        }
    }
}

/// Rectangle englobant de la carte : `(min, max)` en mètres. `min` vaut toujours `(0, 0)`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn map_bounds(map: &Tilemap) -> (Vec2, Vec2) {
    let (w, h) = cell_wh(map);
    let (cw, ch) = (map.width as f32, map.height as f32);
    let max = if map.width == 0 || map.height == 0 {
        Vec2::ZERO
    } else {
        match map.shape {
            TileShape::Square => Vec2::new(cw * w, ch * h),
            TileShape::Isometric => Vec2::new((cw + ch) * w * 0.5, (cw + ch) * h * 0.5),
            TileShape::HexPointy => Vec2::new(cw * w + 0.5 * w, (ch - 1.0) * 0.75 * h + h),
            TileShape::HexFlat => Vec2::new((cw - 1.0) * 0.75 * w + w, ch * h + 0.5 * h),
        }
    };
    (Vec2::ZERO, max)
}

/// « Distance normalisée » d'un point au centre d'une cellule : ≤ 1 si le point est dans la
/// cellule, 1 sur son bord.
fn shape_metric(shape: TileShape, d: Vec2, w: f32, h: f32) -> f32 {
    let (ax, ay) = (d.x.abs(), d.y.abs());
    match shape {
        TileShape::Square => (2.0 * ax / w).max(2.0 * ay / h),
        TileShape::Isometric => 2.0 * ax / w + 2.0 * ay / h,
        TileShape::HexPointy => (2.0 * ax / w).max(2.0 * ay / h + ax / w),
        TileShape::HexFlat => (2.0 * ay / h).max(2.0 * ax / w + ay / h),
    }
}

/// Cellule qui contient `point` (en mètres, coordonnées de la carte), ou `None` hors carte.
///
/// Exact pour toutes les formes (losanges et hexagones compris). Un point pile sur une
/// frontière est attribué à l'une des deux cellules de façon déterministe.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn world_to_cell(map: &Tilemap, point: Vec2) -> Option<(u32, u32)> {
    let (w, h) = cell_wh(map);
    if map.width == 0 || map.height == 0 || !(w > 0.0 && h > 0.0) || !point.is_finite() {
        return None;
    }
    // Cellule approximative, puis on teste ses voisines avec la forme exacte.
    let (gx, gy) = match map.shape {
        TileShape::Square => ((point.x / w).floor(), (point.y / h).floor()),
        TileShape::Isometric => {
            let u = point.x / (0.5 * w);
            let v = point.y / (0.5 * h);
            #[allow(clippy::cast_precision_loss)]
            let wf = map.width as f32;
            (((u - v + wf) * 0.5).floor(), ((u + v - wf) * 0.5).floor())
        }
        TileShape::HexPointy => {
            let gy = ((point.y - 0.5 * h) / (0.75 * h)).round();
            (((point.x - 0.5 * w) / w).round(), gy)
        }
        TileShape::HexFlat => {
            let gx = ((point.x - 0.5 * w) / (0.75 * w)).round();
            (gx, ((point.y - 0.5 * h) / h).round())
        }
    };
    if !gx.is_finite() || !gy.is_finite() || gx.abs() > 1.0e9 || gy.abs() > 1.0e9 {
        return None;
    }
    let (gx, gy) = (gx as i64, gy as i64);
    let mut best: Option<(f32, i64, i64)> = None;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (gx + dx, gy + dy);
            let m = shape_metric(map.shape, point - cell_center_i(map, cx, cy), w, h);
            if best.is_none_or(|(bm, _, _)| m < bm - 1.0e-6) {
                best = Some((m, cx, cy));
            }
        }
    }
    let (m, cx, cy) = best?;
    let inside = m <= 1.0 + 1.0e-4;
    let in_map = cx >= 0 && cy >= 0 && cx < i64::from(map.width) && cy < i64::from(map.height);
    if inside && in_map {
        Some((u32::try_from(cx).ok()?, u32::try_from(cy).ok()?))
    } else {
        None
    }
}

/// Voisins de la cellule `(x, y)`, **sans** filtrer les bornes de la carte.
///
/// - Square / Isometric : 4 voisins `N, E, S, W` (`diagonals = false`) ou 8 voisins
///   `N, NE, E, SE, S, SW, W, NW` (`diagonals = true`). « N » = ligne `y + 1`. En
///   isométrique, ce sont les voisins logiques de la grille.
/// - HexPointy : toujours 6 voisins `NE, E, SE, SW, W, NW` (`diagonals` ignoré).
/// - HexFlat : toujours 6 voisins `N, NE, SE, S, SW, NW` (`diagonals` ignoré).
///
/// L'ordre est celui des bits de l'auto-tiling (bit 0 = premier voisin).
#[must_use]
pub fn neighbors(shape: TileShape, x: i64, y: i64, diagonals: bool) -> Vec<(i64, i64)> {
    match shape {
        TileShape::Square | TileShape::Isometric => {
            if diagonals {
                vec![
                    (x, y + 1),
                    (x + 1, y + 1),
                    (x + 1, y),
                    (x + 1, y - 1),
                    (x, y - 1),
                    (x - 1, y - 1),
                    (x - 1, y),
                    (x - 1, y + 1),
                ]
            } else {
                vec![(x, y + 1), (x + 1, y), (x, y - 1), (x - 1, y)]
            }
        }
        TileShape::HexPointy => {
            // Lignes impaires décalées vers la droite.
            let o = if y.rem_euclid(2) == 1 { 1 } else { 0 };
            vec![
                (x + o, y + 1),
                (x + 1, y),
                (x + o, y - 1),
                (x + o - 1, y - 1),
                (x - 1, y),
                (x + o - 1, y + 1),
            ]
        }
        TileShape::HexFlat => {
            // Colonnes paires relevées.
            let up = if x.rem_euclid(2) == 0 { 1 } else { 0 };
            vec![
                (x, y + 1),
                (x + 1, y + up),
                (x + 1, y + up - 1),
                (x, y - 1),
                (x - 1, y + up - 1),
                (x - 1, y + up),
            ]
        }
    }
}

/// Voisins dans la carte uniquement (même ordre que [`neighbors`]).
#[must_use]
pub fn neighbors_in_map(map: &Tilemap, x: u32, y: u32, diagonals: bool) -> Vec<(u32, u32)> {
    neighbors(map.shape, i64::from(x), i64::from(y), diagonals)
        .into_iter()
        .filter_map(|(nx, ny)| {
            let (nx, ny) = (u32::try_from(nx).ok()?, u32::try_from(ny).ok()?);
            (nx < map.width && ny < map.height).then_some((nx, ny))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(shape: TileShape, w: u32, h: u32, cell: [f32; 2]) -> Tilemap {
        Tilemap {
            shape,
            width: w,
            height: h,
            cell_size: cell,
            ..Tilemap::default()
        }
    }

    const SHAPES: [TileShape; 4] = [
        TileShape::Square,
        TileShape::Isometric,
        TileShape::HexPointy,
        TileShape::HexFlat,
    ];

    #[test]
    fn round_trip_every_shape() {
        for shape in SHAPES {
            let m = map(shape, 7, 5, [2.0, 1.5]);
            for y in 0..5 {
                for x in 0..7 {
                    let c = cell_center(&m, x, y);
                    assert_eq!(world_to_cell(&m, c), Some((x, y)), "{shape:?} ({x},{y})");
                    // Points proches du centre : même cellule.
                    for d in [
                        Vec2::new(0.2, 0.1),
                        Vec2::new(-0.3, 0.2),
                        Vec2::new(0.1, -0.25),
                    ] {
                        assert_eq!(world_to_cell(&m, c + d), Some((x, y)), "{shape:?} {d}");
                    }
                    let (min, max) = map_bounds(&m);
                    assert!(c.cmpge(min).all() && c.cmple(max).all(), "{shape:?} {c}");
                }
            }
        }
    }

    #[test]
    fn exact_cells_near_edges() {
        // Losange : un point juste à l'intérieur du coin droit de (0,0) et juste au-delà.
        let m = map(TileShape::Isometric, 3, 3, [2.0, 1.0]);
        let c = cell_center(&m, 0, 0);
        assert_eq!(world_to_cell(&m, c + Vec2::new(0.95, 0.0)), Some((0, 0)));
        // Juste au-delà du coin droit : losange (1, 1) ; au-dessus du bord haut droit : (0, 1) ;
        // sous le bord bas droit : (1, 0).
        assert_eq!(world_to_cell(&m, c + Vec2::new(1.05, 0.01)), Some((1, 1)));
        assert_eq!(world_to_cell(&m, c + Vec2::new(0.5, 0.3)), Some((0, 1)));
        assert_eq!(world_to_cell(&m, c + Vec2::new(0.5, -0.3)), Some((1, 0)));
        // Coin gauche de la carte : hors carte.
        assert_eq!(world_to_cell(&m, Vec2::new(0.01, 0.0)), None);

        // Hexagone pointu : coin haut gauche vide d'une ligne impaire décalée.
        let m = map(TileShape::HexPointy, 3, 3, [1.0, 1.0]);
        assert_eq!(world_to_cell(&m, Vec2::new(0.05, 0.85)), None);
        // Pointe du haut de (0,0) : dans (0,0) juste sous la pointe.
        assert_eq!(world_to_cell(&m, Vec2::new(0.5, 0.98)), Some((0, 0)));
        // Juste à droite de la pointe, plus haut que le bord oblique : (0,1).
        assert_eq!(world_to_cell(&m, Vec2::new(0.6, 0.98)), Some((0, 1)));
        assert_eq!(world_to_cell(&m, Vec2::new(-0.1, 0.5)), None);
    }

    #[test]
    fn neighbors_are_mutual_and_adjacent() {
        for shape in SHAPES {
            let m = map(shape, 8, 8, [1.0, 1.0]);
            for y in 1..7 {
                for x in 1..7 {
                    let n = neighbors(shape, x, y, true);
                    let expected = match shape {
                        TileShape::HexPointy | TileShape::HexFlat => 6,
                        _ => 8,
                    };
                    assert_eq!(n.len(), expected);
                    for (nx, ny) in n {
                        assert!(
                            neighbors(shape, nx, ny, true).contains(&(x, y)),
                            "{shape:?} ({x},{y}) ↔ ({nx},{ny})"
                        );
                        if matches!(shape, TileShape::HexPointy | TileShape::HexFlat) {
                            let a = cell_center_i(&m, x, y);
                            let b = cell_center_i(&m, nx, ny);
                            let d = a.distance(b);
                            assert!(d < 1.01 && d > 0.7, "{shape:?} distance {d}");
                        }
                    }
                }
            }
        }
        assert_eq!(neighbors(TileShape::Square, 0, 0, false).len(), 4);
        let m = map(TileShape::Square, 2, 2, [1.0, 1.0]);
        assert_eq!(
            neighbors_in_map(&m, 0, 0, true),
            vec![(0, 1), (1, 1), (1, 0)]
        );
    }

    #[test]
    fn empty_map_has_no_cells() {
        let m = map(TileShape::Square, 0, 0, [1.0, 1.0]);
        assert_eq!(world_to_cell(&m, Vec2::ZERO), None);
        assert_eq!(map_bounds(&m), (Vec2::ZERO, Vec2::ZERO));
    }
}
