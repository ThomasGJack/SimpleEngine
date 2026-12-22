//! Découpe d'un objet en morceaux (diagramme de Voronoï), identique sur toutes les machines.

use glam::Vec3;
use se_physics::ColliderShape3d;

use crate::components::{Anchors, Rubble};
use crate::geometry::{Convex, OUTER};

/// Part des morceaux resserrés autour du point d'impact.
const NEAR_SHARE: f32 = 0.4;

/// Un morceau, dans le repère de l'objet.
#[derive(Debug, Clone, PartialEq)]
pub struct Shard {
    /// Polyèdre centré sur son centre de masse.
    pub shape: Convex,
    /// Centre de masse dans l'objet entier.
    pub center: Vec3,
    /// Volume (m³).
    pub volume: f32,
    /// Rayon autour du centre de masse (m).
    pub radius: f32,
    /// Morceaux collés à celui-ci.
    pub neighbors: Vec<u16>,
    /// Tient au support de l'objet (voir [`Anchors`]).
    pub anchored: bool,
}

/// Tous les morceaux d'un objet.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pattern {
    /// Morceaux, dans un ordre fixe.
    pub shards: Vec<Shard>,
    /// Demi-tailles de l'objet entier.
    pub half: Vec3,
}

/// Générateur pseudo-aléatoire (SplitMix64) : même graine, mêmes morceaux.
struct Random(u64);

impl Random {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        // 24 bits : représentables exactement en `f32`.
        ((z ^ (z >> 31)) >> 40) as f32 / 16_777_216.0
    }

    fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

fn inside(solid: &Convex, p: Vec3) -> bool {
    solid
        .faces
        .iter()
        .all(|f| f.normal().dot(p - f.points[0]) <= 0.0)
}

/// Germes des morceaux : une part près de l'impact, le reste réparti au mieux.
fn sites(solid: &Convex, count: usize, origin: Vec3, random: &mut Random) -> Vec<Vec3> {
    let (lo, hi) = solid.bounds();
    let size = hi - lo;
    let (volume, center) = solid.volume();
    // Taille d'un morceau moyen ; une paroi plus mince que cela se casse sans se dédoubler.
    let spacing = cube_root(volume / count as f32);
    let thin = (0..3).find(|&a| size[a] < 0.8 * spacing);
    let flatten = |mut p: Vec3| {
        if let Some(axis) = thin {
            p[axis] = center[axis];
        }
        p
    };
    let origin = flatten(origin.clamp(lo, hi));
    let reach = 0.35 * size.max_element();
    let near = (NEAR_SHARE * count as f32) as usize;
    let mut out: Vec<Vec3> = Vec::with_capacity(count);
    let min_gap = 0.05 * spacing;
    let mut tries = 0;
    while out.len() < count && tries < 400 * count {
        tries += 1;
        let clustered = out.len() < near;
        let mut best: Option<(f32, Vec3)> = None;
        for _ in 0..if clustered { 1 } else { 6 } {
            let p = if clustered {
                let d = Vec3::new(
                    random.between(-1.0, 1.0),
                    random.between(-1.0, 1.0),
                    random.between(-1.0, 1.0),
                );
                // Densité qui croît vers l'impact.
                origin + d * (reach * random.unit())
            } else {
                Vec3::new(
                    random.between(lo.x, hi.x),
                    random.between(lo.y, hi.y),
                    random.between(lo.z, hi.z),
                )
            };
            let p = flatten(p);
            if !inside(solid, p) {
                continue;
            }
            let gap = out
                .iter()
                .map(|q| q.distance_squared(p))
                .fold(f32::MAX, f32::min);
            if gap > min_gap * min_gap && best.is_none_or(|(g, _)| gap > g) {
                best = Some((gap, p));
            }
        }
        out.extend(best.map(|(_, p)| p));
    }
    if out.is_empty() {
        out.push(center);
    }
    out
}

/// Racine cubique par la méthode de Newton (la fonction système varie d'une machine à
/// l'autre).
fn cube_root(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    let mut r = x.max(1.0);
    for _ in 0..80 {
        let next = r - (r - x / (r * r)) / 3.0;
        if next >= r {
            break;
        }
        r = next;
    }
    r
}

/// Cellules de Voronoï de `solid` : `(forme, numéro du germe)`.
fn cells(solid: &Convex, sites: &[Vec3], first: u32) -> Vec<Convex> {
    let mut order: Vec<(f32, u32)> = Vec::with_capacity(sites.len());
    sites
        .iter()
        .enumerate()
        .map(|(i, &site)| {
            order.clear();
            order.extend(
                sites
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(j, q)| (q.distance_squared(site), j as u32)),
            );
            order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut cell = solid.clone();
            let mut radius = cell.radius_from(site);
            for &(d2, j) in &order {
                // Plus loin que deux rayons, un germe ne coupe plus rien.
                if d2 > 4.0 * radius * radius {
                    break;
                }
                let other = sites[j as usize];
                let normal = other - site;
                let offset = normal.dot((other + site) * 0.5);
                cell.clip(normal, offset, first + j);
                radius = cell.radius_from(site);
            }
            cell
        })
        .collect()
}

fn anchored(cell: &Convex, solid: &Convex, half: Vec3, anchors: Anchors) -> bool {
    let eps = 1e-3 * half.max_element();
    let low = -half.y + eps.max(0.02 * half.y);
    match anchors {
        Anchors::None => false,
        Anchors::Bottom => cell
            .faces
            .iter()
            .flat_map(|f| &f.points)
            .any(|p| p.y <= low),
        Anchors::Edges => {
            // Tranches de la plaque : toutes les faces sauf les deux grandes.
            let thin = thinnest(half);
            solid.faces.len() == 6
                && cell.faces.iter().any(|f| {
                    f.tag >= OUTER && f.tag < OUTER + 6 && (f.tag - OUTER) as usize / 2 != thin
                })
                || solid.faces.len() != 6
                    && cell
                        .faces
                        .iter()
                        .flat_map(|f| &f.points)
                        .any(|p| p.y <= low)
        }
    }
}

/// Axe le plus mince (0, 1 ou 2).
#[must_use]
pub fn thinnest(half: Vec3) -> usize {
    if half.x <= half.y && half.x <= half.z {
        0
    } else if half.y <= half.z {
        1
    } else {
        2
    }
}

/// Demi-tailles de la boîte englobante d'une forme.
#[must_use]
pub fn half_extents(shape: &ColliderShape3d) -> Vec3 {
    match *shape {
        ColliderShape3d::Box { half_extents } => half_extents,
        ColliderShape3d::Sphere { radius } => Vec3::splat(radius),
        ColliderShape3d::Capsule {
            half_height,
            radius,
        } => Vec3::new(radius, half_height + radius, radius),
    }
}

impl Pattern {
    /// Découpe `rubble`. Coûteux (quelques millisecondes pour 200 morceaux) : à garder.
    #[must_use]
    pub fn new(rubble: &Rubble) -> Self {
        let solid = Convex::of_shape(&rubble.shape);
        let half = half_extents(&rubble.shape);
        let origin = Vec3::from(rubble.origin);
        let count = usize::from(rubble.pieces).max(1);
        let mut random = Random(u64::from(rubble.seed) ^ 0x5e5e_1190_0000_0000);
        let parts = match rubble.shell {
            Some(t) if t < 0.95 * half.min_element() => solid.walls(t),
            _ => vec![solid.clone()],
        };
        let mut raw: Vec<Convex> = Vec::with_capacity(count);
        if parts.len() >= count {
            // Plus de parois que de morceaux demandés : une paroi par morceau.
            raw = parts;
        } else {
            let volumes: Vec<f32> = parts.iter().map(|p| p.volume().0).collect();
            let total: f32 = volumes.iter().sum();
            let (mut done, mut seen) = (0, 0.0);
            for (part, volume) in parts.iter().zip(&volumes) {
                seen += volume;
                // Partage au prorata du volume, somme exacte.
                let target = ((seen / total) * count as f32 + 0.5) as usize;
                let share = target.min(count).saturating_sub(done).max(1);
                done += share;
                let sites = sites(part, share, origin, &mut random);
                let first = raw.len() as u32;
                raw.extend(cells(part, &sites, first));
            }
        }
        let shards = raw
            .into_iter()
            .map(|mut shape| {
                let (volume, center) = shape.volume();
                let anchored = anchored(&shape, &solid, half, rubble.anchors);
                let mut neighbors: Vec<u16> = shape
                    .faces
                    .iter()
                    .filter(|f| f.tag < OUTER)
                    .map(|f| f.tag as u16)
                    .collect();
                neighbors.sort_unstable();
                neighbors.dedup();
                shape.recenter(center);
                Shard {
                    radius: shape.radius_from(Vec3::ZERO),
                    shape,
                    center,
                    volume,
                    neighbors,
                    anchored,
                }
            })
            .collect();
        let mut pattern = Self { shards, half };
        if rubble.shell.is_some() {
            pattern.join_walls();
        }
        pattern
    }

    /// Relie les morceaux de deux parois voisines d'un objet creux (ils se touchent sans
    /// partager de face de découpe).
    fn join_walls(&mut self) {
        let n = self.shards.len();
        for i in 0..n {
            for j in i + 1..n {
                let (a, b) = (&self.shards[i], &self.shards[j]);
                let gap = a.center.distance(b.center);
                if gap < 0.7 * (a.radius + b.radius) && !a.neighbors.contains(&(j as u16)) {
                    self.shards[i].neighbors.push(j as u16);
                    self.shards[j].neighbors.push(i as u16);
                }
            }
        }
    }

    /// Morceaux encore en place qui ne tiennent plus à rien. `held(i)` : le morceau `i` est en
    /// place.
    #[must_use]
    pub fn unsupported(&self, held: impl Fn(usize) -> bool) -> Vec<usize> {
        let mut safe = vec![false; self.shards.len()];
        let mut stack: Vec<usize> = (0..self.shards.len())
            .filter(|&i| held(i) && self.shards[i].anchored)
            .collect();
        for &i in &stack {
            safe[i] = true;
        }
        while let Some(i) = stack.pop() {
            for &j in &self.shards[i].neighbors {
                let j = usize::from(j);
                if held(j) && !safe[j] {
                    safe[j] = true;
                    stack.push(j);
                }
            }
        }
        (0..self.shards.len())
            .filter(|&i| held(i) && !safe[i])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn wall(pieces: u16) -> Rubble {
        Rubble {
            shape: ColliderShape3d::Box {
                half_extents: Vec3::new(2.0, 1.25, 0.1),
            },
            offset: Vec3::ZERO,
            pieces,
            origin: [0.3, 0.2, 0.1],
            seed: 7,
            shell: None,
            anchors: Anchors::Bottom,
            strength: 1.0,
            joint: None,
            density: 1800.0,
            friction: 0.6,
            broken_at: 0,
            tint: [1.0; 4],
            model: None,
            movable: false,
        }
    }

    #[test]
    fn a_wall_gives_the_exact_count_and_keeps_its_volume() {
        let p = Pattern::new(&wall(200));
        assert_eq!(p.shards.len(), 200);
        let v: f32 = p.shards.iter().map(|s| s.volume).sum();
        assert!((v / 2.0 - 1.0).abs() < 1e-3, "{v}");
        assert_eq!(p, Pattern::new(&wall(200)));
        for (i, s) in p.shards.iter().enumerate() {
            assert!(s.volume > 0.0 && !s.neighbors.is_empty(), "morceau {i}");
            for &n in &s.neighbors {
                assert!(p.shards[usize::from(n)].neighbors.contains(&(i as u16)));
            }
        }
        assert!(p.shards.iter().any(|s| s.anchored));
        assert!(p.unsupported(|_| true).is_empty());
        // Sans le rang du bas, tout le reste tombe.
        let rest = p.unsupported(|i| !p.shards[i].anchored);
        assert_eq!(rest.len(), p.shards.iter().filter(|s| !s.anchored).count());
    }

    #[test]
    fn hollow_and_round_objects_break_too() {
        let mut crate_box = wall(60);
        crate_box.shape = ColliderShape3d::Box {
            half_extents: Vec3::splat(0.5),
        };
        crate_box.shell = Some(0.03);
        crate_box.anchors = Anchors::None;
        let p = Pattern::new(&crate_box);
        assert_eq!(p.shards.len(), 60);
        let v: f32 = p.shards.iter().map(|s| s.volume).sum();
        assert!((v - (1.0 - 0.94_f32.powi(3))).abs() < 1e-3, "{v}");
        let mut vase = wall(40);
        vase.shape = ColliderShape3d::Sphere { radius: 0.3 };
        let p = Pattern::new(&vase);
        assert_eq!(p.shards.len(), 40);
    }
}
