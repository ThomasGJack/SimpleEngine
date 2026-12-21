//! Grottes : réseau de tunnels 3D sous un terrain, ou carte 2D par automate cellulaire.
//!
//! - [`cave_network`] : tunnels ramifiés (marche aléatoire lissée) qui partent d'entrées
//!   dans les pentes et restent sous la surface ; chaque tunnel est une `se_terrain::Cave`
//!   (maillage en tube à la cuisson, trou percé à l'entrée).
//! - [`cave_map`] : grille 2D (automate « 4-5 »), seule la plus grande région est gardée
//!   pour que tout soit accessible ; sert aux niveaux 2D.

use glam::{Vec2, Vec3};
use se_terrain::{Cave, Terrain};
use serde::{Deserialize, Serialize};

use crate::ProcError;
use crate::grid::{DIRS4, Grid};
use crate::rng::ProcRng;

fn d_count() -> usize {
    3
}
fn d_branches() -> usize {
    2
}
fn d_length() -> f32 {
    140.0
}
fn d_radius() -> f32 {
    4.0
}
fn d_depth() -> f32 {
    12.0
}

/// Réglages d'un réseau de grottes 3D.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveNetworkParams {
    /// Entrées (tunnels principaux, 1 à 12).
    #[serde(default = "d_count")]
    pub count: usize,
    /// Ramifications par tunnel principal (0 à 6).
    #[serde(default = "d_branches")]
    pub branches: usize,
    /// Longueur d'un tunnel principal (m).
    #[serde(default = "d_length")]
    pub length: f32,
    /// Rayon des tunnels (1 à 20 m).
    #[serde(default = "d_radius")]
    pub radius: f32,
    /// Profondeur visée sous la surface (m).
    #[serde(default = "d_depth")]
    pub depth: f32,
    /// Centre de la zone (x, z) ; absent = centre du terrain.
    #[serde(default)]
    pub near: Option<[f32; 2]>,
}

impl Default for CaveNetworkParams {
    fn default() -> Self {
        Self {
            count: d_count(),
            branches: d_branches(),
            length: d_length(),
            radius: d_radius(),
            depth: d_depth(),
            near: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
/// Tunnel qui s'enfonce depuis `start` (dans la direction `dir`) en restant sous la surface.
fn tunnel(
    terrain: &Terrain,
    rng: &mut ProcRng,
    start: Vec3,
    dir: Vec2,
    length: f32,
    radius: f32,
    depth: f32,
    from_surface: bool,
) -> Vec<[f32; 3]> {
    let step = (radius * 3.0).max(8.0);
    let n = (length / step).ceil().max(2.0) as usize;
    let mut pts = vec![start];
    let mut p = start;
    let mut heading = dir.normalize_or(Vec2::X);
    let (lo, hi) = (
        terrain.heights.origin() + Vec2::splat(radius * 2.0),
        terrain.heights.origin() + terrain.heights.size() - Vec2::splat(radius * 2.0),
    );
    for k in 1..=n {
        let turn = rng.range_f32(-0.5, 0.5);
        heading = Vec2::from_angle(turn).rotate(heading);
        let mut xz = Vec2::new(p.x, p.z) + heading * step;
        xz = xz.clamp(lo, hi);
        let surface = terrain.height_at(xz.x, xz.y);
        // Descente progressive depuis l'entrée, puis profondeur visée avec un peu de relief.
        let target = surface
            - depth
                * if from_surface {
                    (k as f32 / 2.0).min(1.0)
                } else {
                    1.0
                }
            + rng.range_f32(-1.5, 1.5);
        let y = target
            .min(surface - radius * 1.5)
            .max(terrain.water_level - 40.0);
        p = Vec3::new(xz.x, y, xz.y);
        pts.push(p);
    }
    pts.iter().map(Vec3::to_array).collect()
}

/// Réseau de grottes sous `terrain` (tunnels à ajouter avec `Terrain::add_cave`).
///
/// # Errors
/// Réglages hors limites.
pub fn cave_network(
    terrain: &Terrain,
    params: &CaveNetworkParams,
    seed: u64,
) -> Result<Vec<Cave>, ProcError> {
    if !(1..=12).contains(&params.count) || params.branches > 6 {
        return Err(ProcError::Invalid(format!(
            "grottes : count {} (1 à 12) / branches {} (0 à 6) hors limites",
            params.count, params.branches
        )));
    }
    if !(1.0..=20.0).contains(&params.radius) || !(params.length >= 20.0 && params.length <= 2000.0)
    {
        return Err(ProcError::Invalid(format!(
            "grottes : radius {} (1 à 20 m) / length {} (20 à 2000 m) hors limites",
            params.radius, params.length
        )));
    }
    let mut rng = ProcRng::new(seed);
    let size = terrain.heights.size();
    let center = params
        .near
        .map_or(terrain.heights.origin() + size * 0.5, Vec2::from);
    let mut out = Vec::new();
    for i in 0..params.count {
        let angle = std::f32::consts::TAU * (i as f32 + rng.f32() * 0.5) / params.count as f32;
        let near = center + Vec2::from_angle(angle) * size.min_element() * 0.12;
        // Entrée dans la pente la plus raide ; en terrain plat, puits en pente douce.
        let (first, second) = match Cave::auto_place(
            &terrain.heights,
            near,
            size.min_element() * 0.25,
            params.length.min(60.0),
            params.radius,
        ) {
            Ok(entry) => {
                let first = entry
                    .points
                    .first()
                    .copied()
                    .unwrap_or([near.x, 0.0, near.y]);
                (first, entry.points.get(1).copied().unwrap_or(first))
            }
            Err(_) => {
                let d = Vec2::from_angle(angle);
                let a = near;
                let b = near + d * params.radius * 4.0;
                let first = [a.x, terrain.height_at(a.x, a.y), a.y];
                let second = [b.x, terrain.height_at(b.x, b.y) - params.radius * 1.6, b.y];
                (first, second)
            }
        };
        let dir = Vec2::new(second[0] - first[0], second[2] - first[2]);
        let mut pts = vec![first];
        pts.extend(tunnel(
            terrain,
            &mut rng,
            Vec3::from(second),
            dir,
            params.length,
            params.radius,
            params.depth,
            true,
        ));
        let main = Cave {
            points: pts.clone(),
            radius: params.radius,
        };
        for b in 0..params.branches {
            let from = pts[(pts.len() * (b + 1) / (params.branches + 1)).clamp(1, pts.len() - 1)];
            let side = if rng.chance(0.5) { 1.0 } else { -1.0 };
            let bdir = Vec2::from_angle(side * rng.range_f32(0.8, 1.6)).rotate(dir);
            let radius = (params.radius * 0.75).max(1.0);
            let branch = tunnel(
                terrain,
                &mut rng,
                Vec3::from(from),
                bdir,
                params.length * 0.5,
                radius,
                params.depth,
                false,
            );
            out.push(Cave {
                points: branch,
                radius,
            });
        }
        out.insert(out.len() - params.branches, main);
    }
    for c in &out {
        c.validate()
            .map_err(|e| ProcError::Invalid(format!("grottes : {e}")))?;
    }
    Ok(out)
}

fn d_fill() -> f32 {
    0.46
}
fn d_steps() -> usize {
    5
}

/// Réglages d'une carte de grottes 2D.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveMapParams {
    /// Largeur (tuiles, 8 à 400).
    pub width: usize,
    /// Hauteur (tuiles, 8 à 400).
    pub height: usize,
    /// Part initiale de roche (0,3 à 0,7).
    #[serde(default = "d_fill")]
    pub fill: f32,
    /// Itérations de l'automate.
    #[serde(default = "d_steps")]
    pub steps: usize,
}

/// Carte 2D : `true` = roche. Bords toujours en roche, une seule région ouverte.
///
/// # Errors
/// Taille ou remplissage hors limites.
pub fn cave_map(p: &CaveMapParams, seed: u64) -> Result<Grid<bool>, ProcError> {
    if !(8..=400).contains(&p.width) || !(8..=400).contains(&p.height) {
        return Err(ProcError::Invalid(format!(
            "grottes 2D : {} × {} hors limites (8 à 400 tuiles)",
            p.width, p.height
        )));
    }
    if !(0.3..=0.7).contains(&p.fill) {
        return Err(ProcError::Invalid(format!(
            "grottes 2D : fill = {} hors limites (0,3 à 0,7)",
            p.fill
        )));
    }
    let mut rng = ProcRng::new(seed);
    let (w, h) = (p.width as i64, p.height as i64);
    let border = |x: i64, y: i64| x == 0 || y == 0 || x == w - 1 || y == h - 1;
    let mut g = Grid::new(p.width, p.height, true);
    for y in 0..h {
        for x in 0..w {
            g.set(x, y, border(x, y) || rng.chance(p.fill));
        }
    }
    for _ in 0..p.steps.min(20) {
        let mut next = g.clone();
        for y in 0..h {
            for x in 0..w {
                let mut walls = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if (dx, dy) != (0, 0) && *g.get(x + dx, y + dy).unwrap_or(&true) {
                            walls += 1;
                        }
                    }
                }
                let rock = *g.get(x, y).unwrap_or(&true);
                next.set(x, y, border(x, y) || walls >= 5 || (rock && walls >= 4));
            }
        }
        g = next;
    }
    // Garde la plus grande région ouverte.
    let mut label = Grid::new(p.width, p.height, usize::MAX);
    let mut sizes = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if *g.get(x, y).unwrap_or(&true) || *label.get(x, y).unwrap_or(&0) != usize::MAX {
                continue;
            }
            let id = sizes.len();
            let mut stack = vec![(x, y)];
            label.set(x, y, id);
            let mut n = 0;
            while let Some((cx, cy)) = stack.pop() {
                n += 1;
                for (dx, dy) in DIRS4 {
                    let (nx, ny) = (cx + dx, cy + dy);
                    if g.get(nx, ny) == Some(&false) && label.get(nx, ny) == Some(&usize::MAX) {
                        label.set(nx, ny, id);
                        stack.push((nx, ny));
                    }
                }
            }
            sizes.push(n);
        }
    }
    let best = (0..sizes.len()).max_by_key(|i| (sizes[*i], usize::MAX - i));
    for y in 0..h {
        for x in 0..w {
            if Some(*label.get(x, y).unwrap_or(&usize::MAX)) != best {
                g.set(x, y, true);
            }
        }
    }
    if best.is_none() {
        return Err(ProcError::Invalid(
            "grottes 2D : tout est roche ; baissez « fill »".to_owned(),
        ));
    }
    Ok(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cave_map_is_one_region() {
        let p = CaveMapParams {
            width: 60,
            height: 40,
            fill: 0.46,
            steps: 5,
        };
        let g = cave_map(&p, 3).unwrap();
        let open: Vec<(i64, i64)> = (0..40)
            .flat_map(|y| (0..60).map(move |x| (x, y)))
            .filter(|(x, y)| g.get(*x, *y) == Some(&false))
            .collect();
        assert!(open.len() > 400, "{} cases ouvertes", open.len());
        // Une seule région : remplissage depuis la première case.
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![open[0]];
        seen.insert(open[0]);
        while let Some((x, y)) = stack.pop() {
            for (dx, dy) in DIRS4 {
                let n = (x + dx, y + dy);
                if g.get(n.0, n.1) == Some(&false) && seen.insert(n) {
                    stack.push(n);
                }
            }
        }
        assert_eq!(seen.len(), open.len());
        assert_eq!(g, cave_map(&p, 3).unwrap());
    }
}
