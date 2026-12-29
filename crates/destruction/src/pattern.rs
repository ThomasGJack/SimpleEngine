//! Découpe d'un objet en morceaux (diagramme de Voronoï), identique sur toutes les machines.

use std::cell::RefCell;

use glam::Vec3;
use se_physics::ColliderShape3d;

use crate::components::{Anchors, Cut, Grain, Rubble};
use crate::geometry::{Convex, OUTER, Scratch};

/// Part des morceaux resserrés autour du point d'impact.
const NEAR_SHARE: f32 = 0.4;
/// Morceaux d'un objet au plus : la découpe compare les morceaux deux à deux, et une scène ou un
/// serveur modifié peut en demander 65 535.
pub const MAX_PIECES: u16 = 1000;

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

impl Shard {
    /// Distance (m) de `p` (repère de l'objet entier) au morceau, 0 à l'intérieur : minorant,
    /// exact devant une face.
    #[must_use]
    pub fn distance(&self, p: Vec3) -> f32 {
        let p = p - self.center;
        let faces = self.shape.faces.iter();
        faces
            .map(|f| f.normal().normalize_or_zero().dot(p - f.points[0]))
            .fold(0.0, f32::max)
    }
}

/// Masse volumique de l'air (kg/m³) et traînée d'un morceau anguleux qui tournoie.
const AIR: (f32, f32) = (1.2, 1.1);

impl Shard {
    /// Freinage de l'air (1/m) : à la vitesse `v`, le morceau perd `v² × drag` par seconde. Une
    /// écharde s'arrête en quelques mètres, un moellon ne sent rien.
    #[must_use]
    pub fn drag(&self, density: f32) -> f32 {
        let (lo, hi) = self.shape.bounds();
        let size = hi - lo;
        // Un corps convexe qui tournoie montre en moyenne le quart de sa surface (Cauchy).
        let area = 0.5 * (size.x * size.y + size.y * size.z + size.z * size.x);
        0.5 * AIR.0 * AIR.1 * area / (density * self.volume).max(1e-4)
    }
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

/// Mesure des distances : une matière à fibres est « plus courte » le long de ses fibres, ce
/// qui allonge ses morceaux.
pub(crate) fn metric((cut, grain): (Cut, Option<Grain>), size: Vec3) -> Vec3 {
    let mut m = Vec3::ONE;
    if cut == Cut::Splinters {
        let grain = if let Some(grain) = grain {
            grain as usize
        } else if size.x >= size.y && size.x >= size.z {
            0
        } else if size.y >= size.z {
            1
        } else {
            2
        };
        m[grain] = GRAIN;
    }
    m
}

/// Un éclat de bois est à peu près sept fois plus long que large.
const GRAIN: f32 = 0.15;

/// Germes des morceaux : une part près de l'impact, le reste réparti au mieux.
fn sites(
    solid: &Convex,
    count: usize,
    origin: Vec3,
    (cut, metric): (Cut, Vec3),
    random: &mut Random,
) -> Vec<Vec3> {
    let (lo, hi) = solid.bounds();
    let size = hi - lo;
    let (volume, center) = solid.volume();
    // Taille d'un morceau moyen ; une paroi plus mince que cela se casse sans se dédoubler.
    let spacing = cube_root(volume * metric.x * metric.y * metric.z / count as f32);
    let thin = (0..3).find(|&a| size[a] * metric[a] < 0.8 * spacing);
    let flatten = |mut p: Vec3| {
        if let Some(axis) = thin {
            p[axis] = center[axis];
        }
        p
    };
    let origin = flatten(origin.clamp(lo, hi));
    let mut out: Vec<Vec3> = Vec::with_capacity(count);
    if let (Cut::Radial, Some(axis)) = (cut, thin) {
        star(solid, count, (origin, axis), random, &mut out);
    }
    let reach = 0.35 * size.max_element();
    // La trempe se relâche partout à la fois : les dés sont aussi gros loin du choc.
    let share = if matches!(cut, Cut::Dice(_)) {
        0.0
    } else {
        NEAR_SHARE
    };
    let near = (share * count as f32) as usize;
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
                .map(|q| ((*q - p) * metric).length_squared())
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

/// Sinus et cosinus par leur série : mêmes bits sur toutes les machines.
fn sin_cos(turns: f32) -> (f32, f32) {
    let x = (turns - (turns + 0.5).floor()) * std::f32::consts::TAU;
    // Quart d'angle, puis deux doublements : la série courte y est exacte à 1e-7.
    let q = 0.25 * x;
    let q2 = q * q;
    let mut s = q * (1.0 - q2 / 6.0 * (1.0 - q2 / 20.0 * (1.0 - q2 / 42.0)));
    let mut c = 1.0 - q2 / 2.0 * (1.0 - q2 / 12.0 * (1.0 - q2 / 30.0 * (1.0 - q2 / 56.0)));
    for _ in 0..2 {
        (s, c) = (2.0 * s * c, c * c - s * s);
    }
    (s, c)
}

/// Fissures du verre : des rayons partent du choc, des cercles les recoupent.
fn star(
    solid: &Convex,
    count: usize,
    (origin, axis): (Vec3, usize),
    random: &mut Random,
    out: &mut Vec<Vec3>,
) {
    let (lo, hi) = solid.bounds();
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let far = [
        (lo[u], lo[v]),
        (hi[u], lo[v]),
        (lo[u], hi[v]),
        (hi[u], hi[v]),
    ]
    .into_iter()
    .map(|(a, b)| {
        let (a, b) = (a - origin[u], b - origin[v]);
        (a * a + b * b).sqrt()
    })
    .fold(0.0, f32::max);
    // De longs éclats pointus : peu de cercles pour beaucoup de rayons.
    let rays = ((7.0 * count as f32).sqrt() as usize).clamp(7, 48);
    let rings = (2 * count / rays).max(1);
    let first = random.unit();
    let angles: Vec<f32> = (0..rays)
        .map(|i| (i as f32 + random.between(-0.25, 0.25)) / rays as f32 + first)
        .collect();
    for ring in 0..rings {
        let t = (ring as f32 + 0.6) / rings as f32;
        for angle in &angles {
            if out.len() >= count {
                return;
            }
            let r = far * t * t * random.between(0.85, 1.15);
            let (s, c) = sin_cos(*angle);
            let mut p = origin;
            p[u] += r * c;
            p[v] += r * s;
            if inside(solid, p) {
                out.push(p);
            }
        }
    }
}

/// Centres des tronçons d'une barre rompue, dans l'ordre des cellules de la structure.
fn slices(solid: &Convex, grid: [u8; 3]) -> Vec<Vec3> {
    let (lo, hi) = solid.bounds();
    let n = Vec3::new(f32::from(grid[0]), f32::from(grid[1]), f32::from(grid[2])).max(Vec3::ONE);
    let mut out = Vec::new();
    for z in 0..n.z as usize {
        for y in 0..n.y as usize {
            for x in 0..n.x as usize {
                let t = (Vec3::new(x as f32, y as f32, z as f32) + 0.5) / n;
                out.push(lo + (hi - lo) * t);
            }
        }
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

thread_local! {
    /// Tampons d'une découpe, gardés d'un morceau et d'une casse à l'autre.
    static CARVING: RefCell<(Vec<(f32, u32)>, Scratch)> = RefCell::default();
}

/// Une paroi à découper et ses germes.
struct Part {
    solid: Convex,
    sites: Vec<Vec3>,
    /// Numéro du premier morceau.
    first: u32,
    metric: Vec3,
}

/// Cellule de Voronoï du germe `i` de `part`.
fn cell(part: &Part, i: usize) -> Convex {
    let Part {
        solid,
        sites,
        first,
        metric,
    } = part;
    let (metric, site) = (*metric, sites[i]);
    let reach = |cell: &Convex| {
        cell.faces
            .iter()
            .flat_map(|f| &f.points)
            .map(|p| ((*p - site) * metric).length_squared())
            .fold(0.0, f32::max)
            .sqrt()
    };
    CARVING.with_borrow_mut(|(order, scratch)| {
        order.clear();
        order.extend(
            sites
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(j, q)| (((*q - site) * metric).length_squared(), j as u32)),
        );
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut cell = solid.to_carve();
        let mut radius = reach(&cell);
        for &(d2, j) in &*order {
            // Plus loin que deux rayons, un germe ne coupe plus rien.
            if d2 > 4.0 * radius * radius {
                break;
            }
            let other = sites[j as usize];
            let normal = (other - site) * metric * metric;
            let offset = normal.dot((other + site) * 0.5);
            if cell.clip_with(normal, offset, first + j, scratch) {
                radius = reach(&cell);
            }
        }
        cell
    })
}

fn anchored(cell: &Convex, boxy: bool, (half, foot): (Vec3, f32), anchors: Anchors) -> bool {
    let eps = 1e-3 * half.max_element();
    let low = foot + eps.max(0.02 * half.y);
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
            boxy && cell.faces.iter().any(|f| {
                f.tag >= OUTER && f.tag < OUTER + 6 && (f.tag - OUTER) as usize / 2 != thin
            }) || !boxy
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
    shape.half_size()
}

/// En dessous, un seul fil taille tous les morceaux.
const ALONE: usize = 24;
/// Morceaux pris d'un coup par un fil, et fils qui viennent aider l'appelant.
const BLOCK: usize = 3;
/// Essai : aides, réglées par le banc.
pub static AIDES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(3);

impl Shard {
    fn of(mut shape: Convex, boxy: bool, size: (Vec3, f32), anchors: Anchors) -> Self {
        let (volume, center) = shape.volume();
        let anchored = anchored(&shape, boxy, size, anchors);
        let mut neighbors: Vec<u16> = shape
            .faces
            .iter()
            .filter(|f| f.tag < OUTER)
            .map(|f| f.tag as u16)
            .collect();
        neighbors.sort_unstable();
        neighbors.dedup();
        shape.recenter(center);
        Self {
            radius: shape.radius_from(Vec3::ZERO),
            shape,
            center,
            volume,
            neighbors,
            anchored,
        }
    }
}

impl Pattern {
    /// Découpe `rubble`. Coûteux (quelques millisecondes pour 200 morceaux) : à garder.
    #[must_use]
    pub fn new(rubble: &Rubble) -> Self {
        Self::shaped(rubble, |_| ()).0
    }

    /// Comme [`Pattern::new`], avec `shape` appliqué à chaque morceau dès qu'il est taillé, par
    /// le même fil.
    pub(crate) fn shaped<T: Send + Sync>(
        rubble: &Rubble,
        shape: impl Fn(&Shard) -> T + Sync,
    ) -> (Self, Vec<T>) {
        let mut parts = Convex::parts_of(&rubble.shape);
        let half = half_extents(&rubble.shape);
        let origin = Vec3::from(rubble.origin);
        let count = usize::from(rubble.pieces.clamp(1, MAX_PIECES));
        let mut random = Random(u64::from(rubble.seed) ^ 0x5e5e_1190_0000_0000);
        let mut cuts: Vec<Part> = Vec::new();
        let mut joined = false;
        if let (Cut::Slices(grid), 1) = (rubble.cut, parts.len()) {
            cuts.extend(parts.into_iter().map(|solid| Part {
                sites: slices(&solid, grid),
                solid,
                first: 0,
                metric: Vec3::ONE,
            }));
        } else {
            if let (Some(t), [solid]) = (rubble.shell, parts.as_slice())
                && t < 0.95 * half.min_element()
            {
                parts = solid.walls(t);
            }
            joined = parts.len() > 1;
            if parts.len() >= count {
                // Plus de parois que de morceaux demandés : une paroi par morceau.
                cuts.extend(parts.into_iter().enumerate().map(|(i, solid)| Part {
                    solid,
                    sites: vec![Vec3::ZERO],
                    first: i as u32,
                    metric: Vec3::ONE,
                }));
            } else {
                let volumes: Vec<f32> = parts.iter().map(|p| p.volume().0).collect();
                let total: f32 = volumes.iter().sum();
                let (mut done, mut seen, mut first) = (0, 0.0, 0);
                for (part, volume) in parts.into_iter().zip(&volumes) {
                    seen += volume;
                    // Partage au prorata du volume, somme exacte.
                    let target = ((seen / total) * count as f32 + 0.5) as usize;
                    let share = target.min(count).saturating_sub(done).max(1);
                    done += share;
                    let (lo, hi) = part.bounds();
                    let metric = metric((rubble.cut, rubble.grain), hi - lo);
                    let sites = sites(&part, share, origin, (rubble.cut, metric), &mut random);
                    let next = first + sites.len() as u32;
                    cuts.push(Part {
                        solid: part,
                        sites,
                        first,
                        metric,
                    });
                    first = next;
                }
            }
        }
        let order: Vec<(u32, u32)> = (0u32..)
            .zip(&cuts)
            .flat_map(|(p, part)| (0..part.sites.len() as u32).map(move |i| (p, i)))
            .collect();
        let boxy = matches!(rubble.shape, ColliderShape3d::Box { .. });
        let foot = rubble.shape.bounds().0.y;
        // Réveiller un fil coûte autant que tailler une dizaine de morceaux.
        let helpers = if order.len() < ALONE { 0 } else { AIDES.load(std::sync::atomic::Ordering::Relaxed) };
        let made = se_core::par_map_with_help(order.len(), BLOCK, helpers, |k| {
            let (part, i) = order[k];
            let raw = cell(&cuts[part as usize], i as usize);
            let shard = Shard::of(raw, boxy, (half, foot), rubble.anchors);
            let shaped = shape(&shard);
            (shard, shaped)
        });
        let (shards, shaped) = made.into_iter().unzip();
        let mut pattern = Self { shards, half };
        if joined {
            pattern.join_walls();
        }
        (pattern, shaped)
    }

    /// Relie les morceaux de deux parois voisines d'un objet creux ou composé (ils se touchent sans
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

    /// Aire (m²) des fissures qui séparent les morceaux.
    #[must_use]
    pub fn crack_area(&self) -> f32 {
        let faces = self.shards.iter().flat_map(|s| &s.shape.faces);
        // Chaque fissure a deux lèvres.
        0.5 * faces
            .filter(|f| f.tag < OUTER)
            .map(|f| f.normal().length() * 0.5)
            .sum::<f32>()
    }

    /// Morceaux encore en place qui ne tiennent plus à rien. `held(i)` : le morceau `i` est en
    /// place.
    #[must_use]
    pub fn unsupported(&self, held: impl Fn(usize) -> bool) -> Vec<usize> {
        self.unsupported_from(held, |i| self.shards[i].anchored)
    }

    /// Comme [`Pattern::unsupported`], les appuis étant donnés par `anchored`.
    #[must_use]
    pub fn unsupported_from(
        &self,
        held: impl Fn(usize) -> bool,
        anchored: impl Fn(usize) -> bool,
    ) -> Vec<usize> {
        let mut safe = vec![false; self.shards.len()];
        let mut stack: Vec<usize> = (0..self.shards.len())
            .filter(|&i| held(i) && anchored(i))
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
pub(crate) mod tests {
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
            cut: Cut::Blocks,
            grain: None,
            rebar: 0.0,
        }
    }

    #[test]
    fn the_air_stops_a_splinter_and_not_a_stone() {
        let drag = |half_extents: Vec3, density: f32| {
            let mut one = wall(2);
            one.shape = ColliderShape3d::Box { half_extents };
            Pattern::new(&one).shards[0].drag(density)
        };
        let splinter = drag(Vec3::new(0.1, 0.01, 0.01), 400.0);
        let stone = drag(Vec3::splat(0.15), 2500.0);
        // En 100 ms à 30 m/s : l'écharde perd un dixième de sa vitesse, pas la pierre.
        assert!(splinter * 30.0 * 0.1 > 0.1, "{splinter}");
        assert!(stone * 30.0 * 0.1 < 0.02, "{stone}");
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

    #[test]
    fn each_matter_breaks_its_own_way() {
        // Allongement moyen d'un morceau : plus grand côté sur plus petit, hors épaisseur.
        let long = |p: &Pattern, u: usize, v: usize| {
            let all: Vec<f32> = p
                .shards
                .iter()
                .map(|s| {
                    let (lo, hi) = s.shape.bounds();
                    (hi - lo)[u] / (hi - lo)[v]
                })
                .collect();
            all.iter().sum::<f32>() / all.len() as f32
        };
        let mut beam = wall(60);
        beam.shape = ColliderShape3d::Box {
            half_extents: Vec3::new(2.0, 0.15, 0.1),
        };
        let blocks = Pattern::new(&beam);
        beam.cut = Cut::Splinters;
        let wood = Pattern::new(&beam);
        assert_eq!(wood.shards.len(), 60);
        assert!(long(&wood, 0, 1) > 2.0 * long(&blocks, 0, 1));
        let v: f32 = wood.shards.iter().map(|s| s.volume).sum();
        assert!((v / 0.24 - 1.0).abs() < 1e-3, "{v}");

        let mut pane = wall(80);
        pane.shape = ColliderShape3d::Box {
            half_extents: Vec3::new(0.7, 0.7, 0.003),
        };
        pane.origin = [0.0; 3];
        pane.cut = Cut::Radial;
        let glass = Pattern::new(&pane);
        assert_eq!(glass.shards.len(), 80);
        // Les éclats du bord s'allongent vers le point d'impact.
        let (mut along, mut across) = (0.0, 0.0);
        for s in glass.shards.iter().filter(|s| s.center.length() > 0.3) {
            let out = Vec3::new(s.center.x, s.center.y, 0.0).normalize();
            let side = Vec3::new(-out.y, out.x, 0.0);
            let spread = |d: Vec3| {
                let all = s.shape.points().into_iter().map(|p| p.dot(d));
                let (lo, hi) = all.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
                hi - lo
            };
            along += spread(out);
            across += spread(side);
        }
        assert!(along > 1.3 * across, "{along} contre {across}");

        beam.cut = Cut::Slices([4, 1, 1]);
        let steel = Pattern::new(&beam);
        assert_eq!(steel.shards.len(), 4);
        assert!(
            steel
                .shards
                .windows(2)
                .all(|w| w[0].center.x < w[1].center.x)
        );
    }

    #[test]
    fn the_series_gives_the_sine() {
        for i in 0..100 {
            let t = i as f32 * 0.037 - 1.2;
            let (s, c) = sin_cos(t);
            let x = t * std::f32::consts::TAU;
            assert!(
                (s - x.sin()).abs() < 2e-6 && (c - x.cos()).abs() < 2e-6,
                "{t}"
            );
        }
    }
}
