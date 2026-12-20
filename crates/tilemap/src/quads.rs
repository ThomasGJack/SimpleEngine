//! Construction des tuiles à dessiner et des rectangles qui bloquent la lumière.

use glam::Vec2;
use se_ecs::{TILE_FLIP_D, TILE_FLIP_H, TILE_FLIP_V, TILE_ID_MASK, TileShape, Tilemap};

use crate::geometry::cell_center;

/// Une tuile à dessiner (un quad texturé), prête pour un sprite de `se_render`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileQuad {
    /// Centre du quad en mètres (coordonnées de la carte).
    pub center: Vec2,
    /// Taille du quad **avant rotation**, en mètres.
    pub size: Vec2,
    /// Partie du tileset `[u0, v0, u1, v1]`, `v = 0` en haut (comme `Sprite::uv`). Les
    /// retournements sont déjà appliqués : `u0 > u1` = miroir horizontal, `v0 > v1` = miroir
    /// vertical.
    pub uv: [f32; 4],
    /// Rotation du quad en radians, sens anti-horaire : `π/2` si la tuile a le bit diagonal,
    /// 0 sinon.
    pub rotation: f32,
    /// Bit de retournement horizontal d'origine (information ; déjà dans `uv`).
    pub flip_h: bool,
    /// Bit de retournement vertical d'origine (information ; déjà dans `uv`).
    pub flip_v: bool,
    /// Bit diagonal d'origine (information ; déjà dans `uv` + `rotation`).
    pub flip_d: bool,
    /// Indice de la tuile dans le tileset (à partir de 0, sans les retournements).
    pub tile: u32,
    /// Cellule de la carte.
    pub cell: (u32, u32),
}

/// Quads à dessiner pour toutes les tuiles non vides, **de l'arrière vers l'avant** (centres
/// les plus hauts d'abord, puis de gauche à droite) : l'ordre correct pour l'isométrique et
/// les hexagones, sans effet pour une grille carrée.
///
/// - `tileset_px` : taille de l'image du tileset en pixels. Les tuiles dont l'indice sort du
///   tileset sont ignorées (voir [`crate::validate_tileset`] pour les signaler).
/// - Taille : la tuile prend la largeur de la cellule, sa hauteur suit les proportions de
///   `tile_px` ; elle est alignée **sur le bas de la cellule** (comme Tiled : une tuile plus
///   haute que la grille, un arbre en isométrique, déborde vers le haut). Si `tile_px` a les
///   proportions de `cell_size`, le quad couvre exactement la cellule.
/// - Retournements Tiled : H et V inversent `uv` ; D (échange diagonal, appliqué avant H et
///   V) devient une rotation de +90° avec `u` inversé si V est absent et `v` inversé si H est
///   présent. Avec D, `size` est échangée pour que la tuile affichée garde son emprise.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn tile_quads(map: &Tilemap, tileset_px: (u32, u32)) -> Vec<TileQuad> {
    let (tw, th) = (map.tile_px[0].max(1), map.tile_px[1].max(1));
    let (sw, sh) = (tileset_px.0.max(1) as f32, tileset_px.1.max(1) as f32);
    let columns = map.columns.max(1);
    let rows = tileset_px.1 / th;
    let cell_w = map.cell_size[0];
    let cell_h = map.cell_size[1];
    let size = Vec2::new(cell_w, cell_w * th as f32 / tw as f32);
    let mut out = Vec::new();
    let expected = map.width as usize * map.height as usize;
    for (i, &raw) in map.tiles.iter().enumerate().take(expected) {
        let id = raw & TILE_ID_MASK;
        if id == 0 {
            continue;
        }
        let tile = id - 1;
        let (col, row) = (tile % columns, tile / columns);
        if row >= rows {
            continue;
        }
        let x = u32::try_from(i % map.width as usize).unwrap_or(0);
        let y = u32::try_from(i / map.width as usize).unwrap_or(0);
        let (flip_h, flip_v, flip_d) = (
            raw & TILE_FLIP_H != 0,
            raw & TILE_FLIP_V != 0,
            raw & TILE_FLIP_D != 0,
        );
        let u0 = (col * tw) as f32 / sw;
        let v0 = (row * th) as f32 / sh;
        let u1 = u0 + tw as f32 / sw;
        let v1 = v0 + th as f32 / sh;
        let (mirror_u, mirror_v, rotation) = if flip_d {
            (!flip_v, flip_h, std::f32::consts::FRAC_PI_2)
        } else {
            (flip_h, flip_v, 0.0)
        };
        let (u0, u1) = if mirror_u { (u1, u0) } else { (u0, u1) };
        let (v0, v1) = if mirror_v { (v1, v0) } else { (v0, v1) };
        let cell = cell_center(map, x, y);
        let center = Vec2::new(cell.x, cell.y - cell_h * 0.5 + size.y * 0.5);
        let quad_size = if flip_d {
            Vec2::new(size.y, size.x)
        } else {
            size
        };
        out.push(TileQuad {
            center,
            size: quad_size,
            uv: [u0, v0, u1, v1],
            rotation,
            flip_h,
            flip_v,
            flip_d,
            tile,
            cell: (x, y),
        });
    }
    out.sort_by(|a, b| {
        b.center
            .y
            .total_cmp(&a.center.y)
            .then(a.center.x.total_cmp(&b.center.x))
    });
    out
}

/// Rectangles `(centre, taille)` en mètres qui bloquent la lumière 2D : vide si
/// `occludes_light` est faux.
///
/// Grille carrée : les tuiles non vides adjacentes d'une même ligne sont fusionnées en un
/// seul rectangle. Autres formes : un rectangle par tuile, de la taille de la cellule
/// (approximation du losange / de l'hexagone par son rectangle englobant).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn occluder_rects(map: &Tilemap) -> Vec<(Vec2, Vec2)> {
    if !map.occludes_light {
        return Vec::new();
    }
    let (w, h) = (map.cell_size[0], map.cell_size[1]);
    let solid = |x: u32, y: u32| {
        map.tiles
            .get(y as usize * map.width as usize + x as usize)
            .is_some_and(|t| t & TILE_ID_MASK != 0)
    };
    let mut out = Vec::new();
    for y in 0..map.height {
        let mut x = 0;
        while x < map.width {
            if !solid(x, y) {
                x += 1;
                continue;
            }
            if map.shape != TileShape::Square {
                out.push((cell_center(map, x, y), Vec2::new(w, h)));
                x += 1;
                continue;
            }
            let start = x;
            while x < map.width && solid(x, y) {
                x += 1;
            }
            let len = (x - start) as f32;
            let center = Vec2::new((start as f32 + len * 0.5) * w, (y as f32 + 0.5) * h);
            out.push((center, Vec2::new(len * w, h)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_map;

    fn square_map() -> Tilemap {
        let mut m = new_map(TileShape::Square, 3, 2, [1.0, 1.0]);
        m.tile_px = [16, 16];
        m.columns = 4;
        m
    }

    /// Échantillonne la texture (coordonnées locales y vers le bas, centrées) vue à travers
    /// un quad : renvoie le point du tileset (relatif à la tuile, centré, y vers le bas).
    fn sample(q: &TileQuad, p: (f32, f32), tile_uv: [f32; 4]) -> (f32, f32) {
        // Point d'écran (y vers le bas) → repère du quad (rotation inverse).
        let (c, s) = (q.rotation.cos(), q.rotation.sin());
        let lx = c * p.0 - s * p.1;
        let ly = s * p.0 + c * p.1;
        let u = q.uv[0] + (lx + 0.5) * (q.uv[2] - q.uv[0]);
        let v = q.uv[1] + (ly + 0.5) * (q.uv[3] - q.uv[1]);
        let du = tile_uv[2] - tile_uv[0];
        let dv = tile_uv[3] - tile_uv[1];
        ((u - tile_uv[0]) / du - 0.5, (v - tile_uv[1]) / dv - 0.5)
    }

    #[test]
    fn uv_and_flips_match_tiled() {
        let mut m = square_map();
        m.tiles[0] = 6; // tuile 5 → colonne 1, ligne 1.
        let quads = tile_quads(&m, (64, 32));
        assert_eq!(quads.len(), 1);
        let base = quads[0].uv;
        assert_eq!(base, [0.25, 0.5, 0.5, 1.0]);
        assert_eq!(quads[0].tile, 5);
        assert_eq!(quads[0].center, Vec2::new(0.5, 0.5));
        let p = (0.3, -0.2);
        for bits in 0..8u32 {
            let (h, v, d) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            let mut raw = 6;
            if h {
                raw |= TILE_FLIP_H;
            }
            if v {
                raw |= TILE_FLIP_V;
            }
            if d {
                raw |= TILE_FLIP_D;
            }
            m.tiles[0] = raw;
            let q = tile_quads(&m, (64, 32))[0];
            // Attendu (Tiled) : q = p ; V : y = −y ; H : x = −x ; D : échange.
            let mut e = p;
            if v {
                e.1 = -e.1;
            }
            if h {
                e.0 = -e.0;
            }
            if d {
                e = (e.1, e.0);
            }
            let got = sample(&q, p, base);
            assert!(
                (got.0 - e.0).abs() < 1e-5 && (got.1 - e.1).abs() < 1e-5,
                "h{h} v{v} d{d}: {got:?} ≠ {e:?}"
            );
        }
    }

    #[test]
    fn draw_order_back_to_front() {
        let mut m = new_map(TileShape::Isometric, 3, 3, [2.0, 1.0]);
        m.tiles = vec![1; 9];
        let quads = tile_quads(&m, (16, 16));
        assert_eq!(quads.len(), 9);
        assert!(quads.windows(2).all(|w| w[0].center.y >= w[1].center.y));
        // Le plus en arrière : coin haut, cellule (0, 2) ; le plus devant : (2, 0).
        assert_eq!(quads[0].cell, (0, 2));
        assert_eq!(quads[8].cell, (2, 0));
    }

    #[test]
    fn tall_tiles_are_bottom_aligned_and_out_of_tileset_skipped() {
        let mut m = new_map(TileShape::Isometric, 1, 1, [2.0, 1.0]);
        m.tile_px = [32, 32];
        m.tiles = vec![1];
        let q = tile_quads(&m, (32, 32))[0];
        assert_eq!(q.size, Vec2::new(2.0, 2.0));
        let c = cell_center(&m, 0, 0);
        assert!((q.center.y - (c.y + 0.5)).abs() < 1e-6);
        m.tiles = vec![2];
        assert!(tile_quads(&m, (32, 32)).is_empty());
    }

    #[test]
    fn occluders_merge_runs() {
        let mut m = square_map();
        m.occludes_light = true;
        m.tiles = vec![1, 1, 0, 0, 1, 1];
        let rects = occluder_rects(&m);
        assert_eq!(
            rects,
            vec![
                (Vec2::new(1.0, 0.5), Vec2::new(2.0, 1.0)),
                (Vec2::new(2.0, 1.5), Vec2::new(2.0, 1.0)),
            ]
        );
        m.occludes_light = false;
        assert!(occluder_rects(&m).is_empty());
    }
}
