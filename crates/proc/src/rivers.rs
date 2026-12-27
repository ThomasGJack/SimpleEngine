//! Rivières (descente de la pente depuis les hauteurs jusqu'à l'eau) et routes (plus court
//! chemin sur une grille grossière, pénalisant la pente et interdisant l'eau), converties en
//! splines `se_terrain` (lit creusé ou chaussée aplanie et peinte).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::Vec2;
use se_terrain::{SplineKind, Terrain, TerrainSpline};
use serde::{Deserialize, Serialize};

use crate::ProcError;
use crate::rng::ProcRng;

fn d_river_width() -> f32 {
    10.0
}
fn d_road_width() -> f32 {
    6.0
}

/// Réglages des rivières et routes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiversRoadsParams {
    /// Rivières à tracer depuis les hauteurs (0 à 8).
    #[serde(default)]
    pub rivers: usize,
    /// Largeur des rivières (m).
    #[serde(default = "d_river_width")]
    pub river_width: f32,
    /// Routes : chaque entrée relie ses points dans l'ordre. Un point est `[x, z]` ou le nom
    /// d'un repère posé par un nœud précédent (`"maze.entrance"`, `"dungeon.entrance"`,
    /// `"village.center"`, `"coast"`…).
    #[serde(default)]
    pub roads: Vec<Vec<serde_json::Value>>,
    /// Largeur des routes (m).
    #[serde(default = "d_road_width")]
    pub road_width: f32,
}

impl Default for RiversRoadsParams {
    fn default() -> Self {
        Self {
            rivers: 0,
            river_width: d_river_width(),
            roads: Vec::new(),
            road_width: d_road_width(),
        }
    }
}

/// Tracé d'une rivière depuis `source` en suivant la plus forte pente (avec un peu
/// d'inertie) jusqu'à l'eau, au bord ou dans un creux. Points espacés d'environ `step` m.
#[must_use]
pub fn river_path(terrain: &Terrain, source: Vec2, step: f32) -> Vec<[f32; 2]> {
    let mut pts = vec![source.to_array()];
    let mut p = source;
    let mut dir = Vec2::ZERO;
    let lo = terrain.heights.origin();
    let hi = lo + terrain.heights.size();
    for _ in 0..400 {
        let h = terrain.height_at(p.x, p.y);
        if h <= terrain.water_level {
            break;
        }
        // Gradient par différences finies.
        let e = step * 0.5;
        let g = Vec2::new(
            terrain.height_at(p.x + e, p.y) - terrain.height_at(p.x - e, p.y),
            terrain.height_at(p.x, p.y + e) - terrain.height_at(p.x, p.y - e),
        );
        let down = (-g).normalize_or(dir);
        dir = (dir * 0.45 + down).normalize_or(Vec2::X);
        if dir == Vec2::ZERO {
            break;
        }
        let next = p + dir * step;
        if next.x <= lo.x || next.y <= lo.y || next.x >= hi.x || next.y >= hi.y {
            pts.push(next.clamp(lo, hi).to_array());
            break;
        }
        // Creux : on pousse un peu plus loin dans la même direction, sinon on s'arrête.
        if terrain.height_at(next.x, next.y) > h + 1.0 {
            break;
        }
        p = next;
        pts.push(p.to_array());
    }
    pts
}

/// Sources de rivières : points hauts (au-dessus de 55 % de l'amplitude), espacés.
#[must_use]
pub fn river_sources(terrain: &Terrain, count: usize, seed: u64) -> Vec<Vec2> {
    let mut rng = ProcRng::new(seed);
    let (lo, hi) = terrain.heights.min_max();
    let threshold = terrain.water_level.max(lo) + (hi - terrain.water_level.max(lo)) * 0.55;
    let origin = terrain.heights.origin();
    let size = terrain.heights.size();
    let mut out: Vec<Vec2> = Vec::new();
    let spacing = size.min_element() * 0.15;
    for _ in 0..count * 200 {
        if out.len() >= count {
            break;
        }
        let p = origin + Vec2::new(rng.f32(), rng.f32()) * size;
        let h = terrain.height_at(p.x, p.y);
        if h > threshold && h < hi - (hi - lo) * 0.05 && out.iter().all(|o| o.distance(p) > spacing)
        {
            out.push(p);
        }
    }
    out
}

/// Plus court chemin (A*) d'une route entre `a` et `b` : coût = distance × (1 + pente²),
/// eau interdite. Grille de `cell` m. Renvoie des points (x, z) lissés.
///
/// # Errors
/// Point hors du terrain ou dans l'eau, ou aucun chemin à pied sec.
pub fn road_path(
    terrain: &Terrain,
    a: Vec2,
    b: Vec2,
    cell: f32,
) -> Result<Vec<[f32; 2]>, ProcError> {
    let origin = terrain.heights.origin();
    let size = terrain.heights.size();
    let cols = (size.x / cell).floor() as i64;
    let rows = (size.y / cell).floor() as i64;
    let to_cell = |p: Vec2| {
        let c = ((p - origin) / cell).floor();
        (c.x as i64).clamp(0, cols - 1) + (c.y as i64).clamp(0, rows - 1) * cols
    };
    let pos = |i: i64| origin + (Vec2::new((i % cols) as f32, (i / cols) as f32) + 0.5) * cell;
    let wet = |p: Vec2| terrain.height_at(p.x, p.y) < terrain.water_level + 0.5;
    for (name, p) in [("départ", a), ("arrivée", b)] {
        if !terrain.heights.contains(p.x, p.y) {
            return Err(ProcError::Invalid(format!(
                "route : {name} {:?} hors du terrain (x {:.0}..{:.0}, z {:.0}..{:.0})",
                p.to_array(),
                origin.x,
                origin.x + size.x,
                origin.y,
                origin.y + size.y
            )));
        }
    }
    let (start, goal) = (to_cell(a), to_cell(b));
    let n = (cols * rows) as usize;
    let mut cost = vec![f32::INFINITY; n];
    let mut from = vec![-1i64; n];
    let mut heap = BinaryHeap::new();
    cost[start as usize] = 0.0;
    let key = |f: f32| Reverse((f * 100.0) as u64);
    heap.push((key(0.0), start));
    while let Some((_, c)) = heap.pop() {
        if c == goal {
            break;
        }
        let pc = pos(c);
        let hc = terrain.height_at(pc.x, pc.y);
        let (cx, cy) = (c % cols, c / cols);
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let (nx, ny) = (cx + dx, cy + dy);
            if nx < 0 || ny < 0 || nx >= cols || ny >= rows {
                continue;
            }
            let ni = nx + ny * cols;
            let pn = pos(ni);
            if wet(pn) && ni != goal {
                continue;
            }
            let d = pc.distance(pn);
            let slope = (terrain.height_at(pn.x, pn.y) - hc).abs() / d;
            let c2 = cost[c as usize] + d * (1.0 + 40.0 * slope * slope);
            if c2 < cost[ni as usize] {
                cost[ni as usize] = c2;
                from[ni as usize] = c;
                heap.push((key(c2 + pn.distance(pos(goal))), ni));
            }
        }
    }
    if !cost[goal as usize].is_finite() {
        return Err(ProcError::Invalid(format!(
            "route : aucun chemin à pied sec entre {:?} et {:?}",
            a.to_array(),
            b.to_array()
        )));
    }
    let mut cells = vec![goal];
    let mut c = goal;
    while c != start {
        c = from[c as usize];
        if c < 0 {
            break;
        }
        cells.push(c);
    }
    cells.reverse();
    // Un point toutes les ~4 cellules, extrémités exactes.
    let mut pts = vec![a.to_array()];
    for (k, c) in cells.iter().enumerate() {
        if k > 0 && k + 1 < cells.len() && k % 4 == 0 {
            pts.push(pos(*c).to_array());
        }
    }
    pts.push(b.to_array());
    Ok(pts)
}

/// Spline de rivière prête pour `Terrain::add_spline`.
#[must_use]
pub fn river_spline(points: Vec<[f32; 2]>, width: f32) -> TerrainSpline {
    TerrainSpline {
        kind: SplineKind::River,
        points,
        width,
        depth: (width * 0.3).clamp(1.5, 6.0),
        water_levels: Vec::new(),
        bed: None,
    }
}

/// Spline de route prête pour `Terrain::add_spline`.
#[must_use]
pub fn road_spline(points: Vec<[f32; 2]>, width: f32) -> TerrainSpline {
    TerrainSpline {
        kind: SplineKind::Road,
        points,
        width,
        depth: 0.0,
        water_levels: Vec::new(),
        bed: None,
    }
}
